//! Solidity (`*.sol`) Tree-sitter query adapter and Foundry/Hardhat import resolver.

mod foundry;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Node, Query, Tree};

use ael_ast::RepoPath;
use ael_ast::core::{
    self, CoreLanguageConventions, LanguageMeta, ProjectModel, ProjectModelId, SyntaxRules,
};
use ael_ast::model::{
    DeclKind, ImportDestination, ImportRef, ImportResolution, LanguageCapabilities,
    LanguageMaturity, LineSpan, SymbolDetails, SymbolSpan,
};
use ael_ast::paths::{
    dir_of, enclosing_dirs, nearest_ancestor, normalize_rel_path, slash_prefix_matches,
};
use ael_ast::query::{DeclSpec, NodeExt, SpanBuilder, compile_query, path_module_parts};
use ael_ast::resolve::{ResolutionIssue, ResolutionOutcome};
use ael_project_npm::{self as shared_npm, NPM_MODEL_ID, NpmModel};

use foundry::FoundryManifest;
pub use foundry::{FOUNDRY_MODEL_ID, FoundryData, FoundryModel};

pub struct SolidityModels<'a> {
    pub foundry: &'a ael_ast::core::ModelLoad<FoundryData>,
    pub npm: &'a ael_ast::core::ModelLoad<shared_npm::NpmData>,
}

const SYMBOLS_SCM: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_solidity::LANGUAGE.into(), SYMBOLS_SCM));

/// Tree-sitter language adapter for Solidity (`*.sol`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SolidityLang;

/// Solidity encodes byte escapes in UTF-8 module paths. Interpreting
/// each escaped byte as a character corrupts multi-byte file names.
fn byte_string_path(token: &str) -> Option<String> {
    let raw = ael_ast::query::strip_quotes(token);
    let mut bytes = Vec::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(mut ch) = chars.next() {
        if ch == '\\' {
            ch = match chars.next()? {
                'x' => {
                    let byte = chars.next()?.to_digit(16)? * 16 + chars.next()?.to_digit(16)?;
                    bytes.push(byte as u8);
                    continue;
                }
                'u' => {
                    let braced = chars.next_if_eq(&'{').is_some();
                    let mut value = 0u32;
                    for _ in 0..if braced { 8 } else { 4 } {
                        value = value
                            .checked_mul(16)?
                            .checked_add(chars.next()?.to_digit(16)?)?;
                        if braced && chars.peek() == Some(&'}') {
                            break;
                        }
                    }
                    if braced {
                        chars.next_if_eq(&'}')?;
                    }
                    char::from_u32(value)?
                }
                '\n' => continue,
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'a' => '\x07',
                'b' => '\x08',
                'f' => '\x0c',
                'v' => '\x0b',
                c => c,
            };
        }
        bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
    }
    String::from_utf8(bytes).ok()
}

fn extract_symbols(
    path: &Path,
    source: &str,
    tree: &Tree,
    syntax: &'static SyntaxRules,
) -> Vec<SymbolSpan> {
    let module = path_module_parts(path, META.extensions).join("::");
    let mut out = SpanBuilder::new(syntax, path, module, source);

    let path_is_test = META.is_test_path(path);

    tree.root_node()
        .for_each_match(&QUERY, source, |tag, captures| {
            let node = captures[0].node;
            let operand = captures.get(1).map(|cap| cap.node);
            if tag == "import" {
                if node.parent().is_some_and(|p| p.kind() == "source_file")
                    && let Some(raw) = operand.and_then(|n| byte_string_path(n.text(source)))
                {
                    let specifier = raw.replace('\\', "/");
                    if !specifier.is_empty() {
                        out.push_import(node, specifier.clone(), core_import(specifier));
                    }
                }
                return;
            }

            let Some(scope) = solidity_scope(node) else {
                return;
            };

            use DeclKind::*;
            use SolidityScope::{Container, File};
            let keyword = |word| node.has_child_eq(source, word, word);
            let name = match tag {
                "constructor" => "constructor",
                "fallback_receive" if keyword("receive") => "receive",
                "fallback_receive" => "fallback",
                _ => {
                    let Some(name) = operand.map(|n| n.text(source)) else {
                        return;
                    };
                    name
                }
            };
            let kind = match (scope, tag) {
                (File, "contract" | "library") => Class,
                (File, "interface") => Interface,
                (_, "struct") => Struct,
                (_, "enum") => Enum,
                (_, "type_alias") => TypeAlias,
                (File, "function") => Function,
                (Container(_), "function" | "constructor" | "fallback_receive" | "modifier") => {
                    Method
                }
                (_, "event" | "error") | (File, "constant_var") => Const,
                (Container(_), "state_var") if keyword("constant") => Const,
                (Container(_), "state_var") => Static,
                _ => return,
            };
            let mut decl = DeclSpec::new(node, kind, name).public(!path_is_test);
            if let Container(owner) = scope {
                if let Some(parent) = owner.field_str("name", source) {
                    decl = decl.qualified(format!("{parent}::{name}"));
                }
                let visibility = |word| node.has_child_eq(source, "visibility", word);
                decl = match tag {
                    "function" => {
                        let api = owner.kind() == "interface_declaration"
                            || visibility("public")
                            || visibility("external");
                        let test = api
                            && owner.kind() == "contract_declaration"
                            && is_foundry_test_name(name)
                            && (path_is_test || is_foundry_test_contract(owner, source));
                        decl.public(api && !path_is_test)
                            .restricted(visibility("internal"))
                            .test(test)
                    }
                    "constructor" => {
                        let internal = keyword("internal");
                        let abstract_owner = owner.has_child_eq(source, "abstract", "abstract");
                        decl.public(!path_is_test && !internal && !abstract_owner)
                            .restricted(internal)
                    }
                    "modifier" => decl.public(false),
                    "state_var" => decl
                        .public(!path_is_test && visibility("public"))
                        .restricted(visibility("internal")),
                    _ => decl,
                };
            }
            let body = match kind {
                Const | Static | TypeAlias => None,
                _ => node.body(),
            };
            out.push_decl(decl.signature(node.brace_or_semi_signature(source, body)));
        });

    let mut spans = out.finish();
    merge_overloads(&mut spans);
    spans
}

/// An overload set has one anchor. Only its declarations contribute to its
/// signature, body hash and changed-line coverage, even when interleaved.
fn merge_overloads(spans: &mut Vec<SymbolSpan>) {
    let mut groups = BTreeMap::<_, Vec<usize>>::new();
    for (index, span) in spans.iter().enumerate() {
        if let Some(decl) = span.as_decl() {
            groups
                .entry((
                    span.qualified.clone(),
                    decl.kind,
                    span.signature().is_some_and(|s| s.starts_with("event ")),
                ))
                .or_default()
                .push(index);
        }
    }

    let mut keep = vec![true; spans.len()];
    for mut indices in groups.into_values().filter(|group| group.len() > 1) {
        indices.sort_by_key(|&i| spans[i].start_line());
        let members = indices.iter().map(|&i| &spans[i]);
        let mut merged = spans[indices[0]].clone();
        merged.span = LineSpan::new(
            merged.start_line(),
            members.clone().map(SymbolSpan::end_line).max().unwrap(),
        );
        let SymbolDetails::Decl(decl) = &mut merged.details else {
            unreachable!()
        };
        decl.parts = members.clone().map(|span| span.span).collect();
        decl.is_public = members.clone().any(SymbolSpan::is_public);
        decl.is_test = members.clone().any(SymbolSpan::is_test);
        decl.is_definition = members.clone().any(SymbolSpan::is_definition);
        decl.restricted_visibility = members.clone().any(SymbolSpan::is_restricted);

        let mut seen = BTreeSet::new();
        let mut signatures = Vec::new();
        let mut hasher = blake3::Hasher::new();
        for member in members {
            if let Some(sig) = member.signature()
                && !sig.is_empty()
                && seen.insert(sig)
            {
                signatures.push(sig);
            }
            ael_ast::query::hash_token(&mut hasher, member.body_hash().unwrap().as_bytes());
        }
        decl.replace_header((!signatures.is_empty()).then(|| signatures.join(" | ")));
        decl.body_hash = Some(hasher.finalize().to_hex().to_string());
        spans[indices[0]] = merged;
        for &i in &indices[1..] {
            keep[i] = false;
        }
    }
    let mut keep = keep.into_iter();
    spans.retain(|_| keep.next().unwrap());
}

#[derive(Clone, Copy)]
enum SolidityScope<'a> {
    File,
    Container(Node<'a>),
}

fn solidity_scope(node: Node<'_>) -> Option<SolidityScope<'_>> {
    let parent = node.parent()?;
    match parent.kind() {
        "source_file" => Some(SolidityScope::File),
        "contract_body" => {
            let container = parent.parent()?;
            matches!(
                container.kind(),
                "contract_declaration" | "interface_declaration" | "library_declaration"
            )
            .then_some(SolidityScope::Container(container))
        }
        _ => None,
    }
}

fn is_foundry_test_contract(contract: Node<'_>, source: &str) -> bool {
    let named_like_test = contract
        .field_str("name", source)
        .is_some_and(|name| name.ends_with("Test") || name.ends_with("Tests"));
    if named_like_test {
        return true;
    }
    contract
        .named_child_iter()
        .filter(|child| child.kind() == "inheritance_specifier")
        .filter_map(|spec| spec.field_str("ancestor", source))
        .any(|ancestor| {
            let trimmed = ancestor.trim();
            let base = trimmed.rsplit('.').next().unwrap_or(trimmed);
            matches!(
                base,
                "Test" | "DSTest" | "TestBase" | "StdCheats" | "StdInvariant"
            )
        })
}

fn is_foundry_test_name(name: &str) -> bool {
    ["test", "invariant", "statefulFuzz", "table"]
        .iter()
        .any(|prefix| {
            name == *prefix
                || name
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.as_bytes().first())
                    .is_some_and(|b| *b == b'_' || b.is_ascii_uppercase() || b.is_ascii_digit())
        })
}

type Cx<'a> = core::ResolveCx<'a, SolidityLang, SolidityModels<'a>>;

fn incomplete_manifest() -> ResolutionOutcome {
    ResolutionOutcome::unresolved()
}

fn destination(dest: ImportDestination) -> ResolutionOutcome {
    let mut resolution = ImportResolution::default();
    resolution.add(dest, None);
    resolution.into()
}

fn claimed(target: Option<ImportDestination>) -> ControlFlow<ResolutionOutcome> {
    ControlFlow::Break(target.map_or_else(
        || ResolutionOutcome {
            issues: vec![ResolutionIssue::ClaimedLocalMiss { mapping: None }],
            ..Default::default()
        },
        destination,
    ))
}

fn external(spec: &str, package: Option<String>) -> ImportDestination {
    let ext = core::ExternalImport::new(ID, spec, |ext, name| {
        slash_prefix_matches(ext.specifier(), name)
            || ext
                .resolved_package()
                .is_some_and(|p| slash_prefix_matches(p, name))
    })
    .with_resolved_package(package.filter(|p| p != spec).map(Into::into));
    ImportDestination::External(ext)
}
fn absolute(path: &str) -> bool {
    path.starts_with('/') || matches!(path.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'/', ..])
}

pub(crate) fn join(dir: &str, path: &str) -> Option<String> {
    if absolute(path) {
        return None;
    }
    normalize_rel_path(dir, path).filter(|s| !s.is_empty())
}

struct SolidityResolver<'a> {
    cx: &'a Cx<'a>,
    manifest: &'a FoundryManifest,
    prefixes: &'a [String],
}

impl SolidityResolver<'_> {
    fn resolve(cx: &Cx<'_>, file: &str, raw: &str) -> ResolutionOutcome {
        let foundry = cx.models.foundry;
        let root = foundry.data.active_project(file);
        let defaults = FoundryManifest::default();
        let manifest = root
            .and_then(|dir| foundry.data.projects.get(dir))
            .unwrap_or(&defaults);
        let prefixes = foundry.data.enclosing_lib_prefixes(file, root);
        let rejected_profile = root.is_some_and(|dir| foundry.is_rejected(dir, "foundry.toml"));
        let resolver = SolidityResolver {
            cx,
            manifest,
            prefixes: &prefixes,
        };
        let spec = raw.trim();
        if spec.is_empty() || absolute(spec) {
            return ResolutionOutcome::default();
        }
        if matches!(spec.split('/').next(), Some("." | "..")) {
            let Some(path) = normalize_rel_path(dir_of(file), spec) else {
                return ResolutionOutcome::default();
            };
            if !cx.files.contains_production(&path)
                && let Some(pkg) = dependency_path(&path, &prefixes)
            {
                if rejected_profile && !path.split('/').any(|part| part == "node_modules") {
                    return incomplete_manifest();
                }
                return destination(external(&pkg, None));
            }
            return resolver.indexed(path).map(destination).unwrap_or_default();
        }
        if rejected_profile || root.is_some_and(|dir| foundry.is_rejected(dir, "remappings.txt")) {
            return incomplete_manifest();
        }
        if let Some(dir) = root
            && let ControlFlow::Break(result) = resolver.remap(
                dir,
                ael_ast::paths::strip_repo_prefix(file, dir).unwrap(),
                spec,
            )
        {
            return result;
        }
        let Some(spec) = normalize_rel_path(".", spec).filter(|s| !s.is_empty() && !absolute(s))
        else {
            return ResolutionOutcome::default();
        };
        if let Some(dir) = root
            && manifest.auto_detect_remappings
            && let ControlFlow::Break(result) = resolver.library(dir, &spec)
        {
            return result;
        }
        let npm = &cx.models.npm.data;
        let package = nearest_ancestor(&npm.ts_package_manifests, file).map(|(dir, _)| dir);
        let includes = root.into_iter().flat_map(|dir| {
            manifest
                .include_paths
                .iter()
                .filter_map(move |inc| join(dir, inc))
        });
        let pkg = package.filter(|pkg| root.is_none_or(|dir| is_dir_inside(pkg, dir)));
        let base = root.or(package).unwrap_or("");
        let roots = root
            .or_else(|| package.is_none().then_some(""))
            .into_iter()
            .map(str::to_owned)
            .chain(includes)
            .chain(pkg.map(str::to_owned));
        for dir in roots {
            if let Some(path) = join(&dir, &spec)
                && cx.files.has_indexed(&path)
            {
                return destination(resolver.local(path, &spec));
            }
        }
        if let ControlFlow::Break(result) = resolver.workspace(package, &spec) {
            return result;
        }
        let Some((first, _)) = spec.split_once('/') else {
            return ResolutionOutcome::default();
        };
        let resolved = dependency_path(&spec, &prefixes).or_else(|| {
            manifest
                .libs
                .iter()
                .filter_map(|lib| spec.strip_prefix(lib.as_str())?.strip_prefix('/'))
                .min_by_key(|rest| rest.len())
                .map(str::to_owned)
        });
        if manifest.is_conventional_local_dir(first)
            || (resolved.is_none() && resolver.has_prefix(&join(base, first).unwrap()))
        {
            return ResolutionOutcome::default();
        }
        destination(external(&spec, resolved))
    }

    fn indexed(&self, path: String) -> Option<ImportDestination> {
        self.cx
            .files
            .has_indexed(&path)
            .then_some(ImportDestination::File(path))
    }

    fn has_prefix(&self, dir: &str) -> bool {
        let prefix = format!("{dir}/");
        self.cx
            .slot_files()
            .any(|(path, _, _)| path.starts_with(&prefix))
    }

    fn local(&self, path: String, spec: &str) -> ImportDestination {
        if !self.cx.files.contains_production(&path)
            && let Some(pkg) = dependency_path(&path, self.prefixes)
        {
            return external(spec, Some(pkg));
        }
        ImportDestination::File(path)
    }

    fn remap(&self, dir: &str, importer: &str, spec: &str) -> ControlFlow<ResolutionOutcome> {
        let txt = self.cx.models.foundry.data.remappings.get(dir);
        let best = self
            .manifest
            .remappings
            .iter()
            .map(|r| (r, false))
            .chain(txt.into_iter().flatten().map(|r| (r, true)))
            .filter_map(|(rule, text)| {
                let rest = spec.strip_prefix(&rule.prefix)?;
                let context = remapping_context_matches(rule.context.as_deref(), importer)?;
                Some(((context, rule.prefix.len(), text), rule, rest))
            })
            .min_by_key(|(rank, _, _)| std::cmp::Reverse(*rank));
        let Some((_, rule, rest)) = best else {
            return ControlFlow::Continue(());
        };
        let Some(path) = join(dir, &format!("{}{rest}", rule.target)) else {
            return claimed(None);
        };
        let normalized = normalize_rel_path(".", spec);
        if self.cx.files.has_indexed(&path) {
            return claimed(Some(
                self.local(path, normalized.as_deref().unwrap_or(spec)),
            ));
        }
        // Uninstalled dependency checkouts retain their package identity. A local
        // mapping owns the request even when its destination does not exist.
        let package = dependency_path(&path, self.prefixes).or_else(|| {
            let modules = join(dir, "modules")?;
            if self.has_prefix(&modules) {
                return None;
            }
            path.strip_prefix(&format!("{modules}/")).map(str::to_owned)
        });
        claimed(package.map(|pkg| match normalized {
            Some(spec) => external(&spec, Some(pkg)),
            None => external(&pkg, None),
        }))
    }

    fn library(&self, root: &str, spec: &str) -> ControlFlow<ResolutionOutcome> {
        let foundry = self.cx.models.foundry;
        let Some((dep, rest)) = spec.split_once('/') else {
            return ControlFlow::Continue(());
        };
        for lib in &self.manifest.libs {
            let Some(dir) = join(root, lib).and_then(|lib| join(&lib, dep)) else {
                continue;
            };
            if foundry.is_rejected(&dir, "foundry.toml") {
                return ControlFlow::Break(incomplete_manifest());
            }
            let src = foundry.data.projects.get(&dir).map(|p| p.src.as_str());
            for sub in src.into_iter().chain(["src", "contracts", "."]) {
                if let Some(path) = join(&dir, &format!("{sub}/{rest}"))
                    && self.cx.files.contains_production(&path)
                {
                    return claimed(Some(ImportDestination::File(path)));
                }
            }
        }
        ControlFlow::Continue(())
    }

    // Workspace glob compilation and membership depend only on the npm snapshot.
    fn workspace(&self, package: Option<&str>, spec: &str) -> ControlFlow<ResolutionOutcome> {
        let npm = self.cx.models.npm;
        if npm.is_rejected("", "package.json") || npm.is_rejected("", "pnpm-workspace.yaml") {
            return ControlFlow::Break(incomplete_manifest());
        }
        if let shared_npm::NpmPackageRef {
            name,
            subpath: Some(rest),
        } = shared_npm::NpmPackageRef::parse(spec)
            && let Some(dirs) = npm.data.packages.get(name)
        {
            let [dir] = dirs.as_slice() else {
                return ControlFlow::Break(ResolutionOutcome::ambiguous(dirs.clone()));
            };
            return claimed(join(dir, rest).and_then(|path| self.indexed(path)));
        }
        if npm
            .data
            .workspace_dirs()
            .any(|d| npm.is_rejected(d, "package.json"))
            || package.is_some_and(|dir| npm.is_rejected(dir, "package.json"))
        {
            return ControlFlow::Break(incomplete_manifest());
        }
        ControlFlow::Continue(())
    }
}

impl FoundryManifest {
    fn is_conventional_local_dir(&self, first_seg: &str) -> bool {
        matches!(
            first_seg,
            "src" | "test" | "tests" | "script" | "scripts" | "contracts"
        ) || self.src == first_seg
    }
}

impl FoundryData {
    fn active_project<'a>(&self, file: &'a str) -> Option<&'a str> {
        // A vendored project cannot shadow its enclosing project’s remappings.
        let default_libs = [String::from("lib")];
        let mut active: Option<&'a str> = None;
        for dir in enclosing_dirs(file).rev() {
            let manifest = self.projects.get(dir);
            let remappings = self.remappings.get(dir);
            if manifest.is_none() && remappings.is_none() {
                continue;
            }
            active = Some(dir);
            let libs = manifest.map_or(&default_libs[..], |m| m.libs.as_slice());
            if libs
                .iter()
                .filter_map(|lib| join(dir, lib))
                .any(|lib_dir| is_dir_inside(file, &lib_dir))
                || (manifest.is_some()
                    && ael_ast::paths::strip_repo_prefix(file, dir)
                        .unwrap()
                        .starts_with("dependencies/"))
            {
                return Some(dir);
            }
        }
        active
    }

    fn enclosing_lib_prefixes(&self, file: &str, active_project_dir: Option<&str>) -> Vec<String> {
        let mut prefixes = BTreeSet::from([
            "lib/".to_owned(),
            "dependencies/".to_owned(),
            "vendor/".to_owned(),
        ]);
        for dir in enclosing_dirs(file).rev() {
            if let Some(manifest) = self.projects.get(dir) {
                prefixes.extend(
                    manifest
                        .libs
                        .iter()
                        .filter_map(|lib| join(dir, lib))
                        .map(|path| format!("{path}/")),
                );
            } else if self.remappings.contains_key(dir) {
                prefixes.insert(format!("{}/", join(dir, "lib").unwrap()));
            }
        }
        if let Some(dir) = active_project_dir.filter(|dir| !dir.is_empty()) {
            prefixes.insert(format!("{dir}/dependencies/"));
            prefixes.insert(format!("{dir}/vendor/"));
        }
        // Prefer longest prefix first when matching nested project dep directories.
        let mut ordered: Vec<String> = prefixes.into_iter().collect();
        ordered.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        ordered
    }
}

fn dependency_path(candidate: &str, lib_prefixes: &[String]) -> Option<String> {
    if let Some(pkg_rest) = candidate
        .rsplit_once("/node_modules/")
        .map(|(_, rest)| rest)
        .or_else(|| candidate.strip_prefix("node_modules/"))
        && !pkg_rest.is_empty()
    {
        return Some(pkg_rest.to_owned());
    }

    lib_prefixes
        .iter()
        .find_map(|prefix| candidate.strip_prefix(prefix).filter(|s| !s.is_empty()))
        .map(str::to_owned)
}

fn is_dir_inside(inner: &str, outer: &str) -> bool {
    !inner.is_empty() && ael_ast::paths::strip_repo_prefix(inner, outer).is_some()
}

fn remapping_context_matches(context: Option<&str>, rel_importer: &str) -> Option<usize> {
    let norm = context.unwrap_or_default().trim_start_matches("./");
    if norm.is_empty() || norm == "." {
        return Some(0);
    }
    let trimmed = norm.trim_end_matches('/');
    let matched = if norm.ends_with('/') {
        rel_importer == trimmed || rel_importer.starts_with(norm)
    } else {
        rel_importer == norm || is_dir_inside(rel_importer, norm)
    };
    matched.then_some(trimmed.len())
}

fn core_import(raw: String) -> ImportRef {
    let relative = raw.starts_with("./") || raw.starts_with("../");
    let import = core::ImportRef::simple(ID, raw);
    if relative {
        import.with_flags(core::ImportFlags::RELATIVE)
    } else {
        import
    }
}

#[derive(Clone, Default)]
pub struct SolidityCatalog;

#[derive(Default, Clone)]
pub struct SolidityModelStore {
    foundry: ael_ast::core::ModelSlot<FoundryModel>,
    npm: ael_ast::core::ModelSlot<NpmModel>,
    sources: ael_ast::project_model::ManifestSet,
}

impl ael_ast::core::Catalog for SolidityCatalog {
    type FileData = ();
    type Slots = ael_ast::core::Slot<(), ()>;
    type Models = SolidityModelStore;

    fn schema(&self) -> ael_ast::core::CatalogSchema {
        let languages = vec![&META];
        let mut language_models = std::collections::BTreeMap::new();
        language_models.insert(ID, &[FOUNDRY_MODEL_ID, NPM_MODEL_ID][..]);
        let mut manifests = FoundryModel.manifests().to_vec();
        manifests.extend_from_slice(NpmModel.manifests());
        let fingerprint = ael_ast::core::hash_schema(&languages, &language_models, &manifests);
        ael_ast::core::CatalogSchema {
            languages,
            language_models,
            manifests,
            fingerprint,
        }
    }

    fn parse(
        &self,
        _: core::LanguageId,
        file: &RepoPath,
        bytes: &[u8],
    ) -> ael_ast::core::ParsedFile<()> {
        ael_ast::core::lower_file(&SolidityLang, file, bytes)
    }

    fn insert(
        &self,
        slots: &mut Self::Slots,
        _: core::LanguageId,
        file: &RepoPath,
        tier: ael_ast::resolve::Tier,
        data: &std::sync::Arc<()>,
    ) {
        slots.insert_with(&SolidityLang, file, tier, data.clone());
    }

    fn remove(&self, slots: &mut Self::Slots, _: core::LanguageId, file: &RepoPath) {
        slots.remove_with(&SolidityLang, file);
    }

    fn invalidate_models(
        &self,
        _: &mut Self::Slots,
        _: &std::collections::BTreeSet<ProjectModelId>,
    ) {
    }
    fn invalidate_all(&self, _: &mut Self::Slots) {}
    fn same_slots(&self, a: &Self::Slots, b: &Self::Slots) -> bool {
        a.same(b)
    }
    fn watches_provider(&self, _: core::LanguageId, _: Option<core::LanguageId>) -> bool {
        true
    }
    fn impact_since(
        &self,
        _: core::LanguageId,
        before: ael_ast::core::CatalogCx<'_, Self>,
        after: ael_ast::core::CatalogCx<'_, Self>,
        delta: &core::LanguageDelta,
    ) -> core::Impact {
        fn mk<'a>(
            cx: ael_ast::core::CatalogCx<'a, SolidityCatalog>,
        ) -> core::ResolveCx<'a, SolidityLang, SolidityModels<'a>> {
            core::ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: SolidityModels {
                    foundry: cx.models.foundry.loaded(),
                    npm: cx.models.npm.loaded(),
                },
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            }
        }
        core::language::impact_since(&SolidityLang, &mk(before), &mk(after), delta)
    }
    fn resolve(
        &self,
        cx: ael_ast::core::CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        <SolidityLang as core::Language>::resolve(
            &SolidityLang,
            &core::ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: SolidityModels {
                    foundry: cx.models.foundry.loaded(),
                    npm: cx.models.npm.loaded(),
                },
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            },
            span,
            import,
        )
    }
    fn resolve_for_scan(
        &self,
        cx: ael_ast::core::CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        self.resolve(cx, span, import)
    }
    fn probe_candidates(
        &self,
        _: ael_ast::core::CatalogCx<'_, Self>,
        _: &SymbolSpan,
    ) -> Vec<String> {
        Vec::new()
    }
    fn import_names(
        &self,
        _: ael_ast::core::CatalogCx<'_, Self>,
        _: &SymbolSpan,
    ) -> Option<std::collections::BTreeSet<String>> {
        None
    }
    fn import_type_only_origin(
        &self,
        _: ael_ast::core::CatalogCx<'_, Self>,
        _: &SymbolSpan,
    ) -> ael_ast::model::TypeOnlyOrigin {
        ael_ast::model::TypeOnlyOrigin::Ordinary
    }
    fn unresolved_source_root_hint(
        &self,
        _: ael_ast::core::CatalogCx<'_, Self>,
        _: &core::ExternalImport,
    ) -> Option<ael_ast::model::SourceRootHint> {
        None
    }
    fn model_matches(&self, models: &Self::Models, id: ProjectModelId, path: &str) -> bool {
        (id == FOUNDRY_MODEL_ID && models.foundry.matches(path))
            || (id == NPM_MODEL_ID && models.npm.matches(path))
    }
    fn model_primary(&self, id: ProjectModelId, path: &str) -> bool {
        (id == FOUNDRY_MODEL_ID && FoundryModel.manifests().iter().any(|p| p.matches(path)))
            || (id == NPM_MODEL_ID && NpmModel.manifests().iter().any(|p| p.matches(path)))
    }
    fn model_root_filenames(&self) -> std::collections::BTreeSet<&'static str> {
        let mut out = ael_ast::core::root_filenames_of(FoundryModel.manifests());
        out.extend(ael_ast::core::root_filenames_of(NpmModel.manifests()));
        out
    }
    fn model_references(&self, id: ProjectModelId, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        if id == NPM_MODEL_ID {
            NpmModel
                .referenced_manifests(path, bytes)
                .into_iter()
                .filter(|p| ael_ast::in_repo_scope(p))
                .collect()
        } else {
            Vec::new()
        }
    }
    fn model_insert_manifest(
        &self,
        models: &mut Self::Models,
        owners: &std::collections::BTreeSet<ProjectModelId>,
        path: RepoPath,
        bytes: std::sync::Arc<[u8]>,
    ) -> std::collections::BTreeSet<ProjectModelId> {
        models.sources.insert(path.clone(), bytes);
        let mut changed = std::collections::BTreeSet::new();
        if owners.contains(&FOUNDRY_MODEL_ID)
            && models.foundry.insert_manifest(&models.sources, &path)
        {
            changed.insert(FOUNDRY_MODEL_ID);
        }
        if owners.contains(&NPM_MODEL_ID) && models.npm.insert_manifest(&models.sources, &path) {
            changed.insert(NPM_MODEL_ID);
        }
        changed
    }
    fn model_remove_manifest(
        &self,
        models: &mut Self::Models,
        owners: &std::collections::BTreeSet<ProjectModelId>,
        path: &str,
    ) -> std::collections::BTreeSet<ProjectModelId> {
        models.sources.remove(path);
        let mut changed = std::collections::BTreeSet::new();
        if owners.contains(&FOUNDRY_MODEL_ID) && models.foundry.remove_manifest(path) {
            changed.insert(FOUNDRY_MODEL_ID);
        }
        if owners.contains(&NPM_MODEL_ID) && models.npm.remove_manifest(path) {
            changed.insert(NPM_MODEL_ID);
        }
        changed
    }
    fn model_fingerprint(&self, models: &Self::Models, id: ProjectModelId) -> [u8; 32] {
        if id == FOUNDRY_MODEL_ID {
            models.foundry.fingerprint()
        } else {
            models.npm.fingerprint()
        }
    }
    fn model_project_name(
        &self,
        models: &Self::Models,
        enabled: &std::collections::BTreeSet<ProjectModelId>,
    ) -> Option<String> {
        enabled
            .contains(&NPM_MODEL_ID)
            .then(|| models.npm.project_name().map(|c| c.name))
            .flatten()
    }
    fn model_build_units(
        &self,
        models: &Self::Models,
        enabled: &std::collections::BTreeSet<ProjectModelId>,
        has_production_descendant: &dyn Fn(&str) -> bool,
    ) -> Vec<ael_ast::core::CoreBuildUnit> {
        let mut out = Vec::new();
        if enabled.contains(&FOUNDRY_MODEL_ID) {
            out.extend(models.foundry.build_units());
        }
        if enabled.contains(&NPM_MODEL_ID) {
            out.extend(models.npm.build_units());
        }
        out.into_iter()
            .filter(|u| {
                u.inclusion == ael_ast::core::UnitInclusion::Always
                    || has_production_descendant(&u.root)
            })
            .collect()
    }
    fn model_conventions(
        &self,
        models: &Self::Models,
        enabled: &std::collections::BTreeSet<ProjectModelId>,
    ) -> Vec<ael_ast::project_model::Conventions> {
        let mut out = Vec::new();
        if enabled.contains(&FOUNDRY_MODEL_ID) {
            out.push(models.foundry.conventions());
        }
        if enabled.contains(&NPM_MODEL_ID) {
            out.push(models.npm.conventions());
        }
        out
    }
    fn model_issues<'a>(
        &self,
        models: &'a Self::Models,
        enabled: &'a std::collections::BTreeSet<ProjectModelId>,
    ) -> Vec<&'a ael_ast::project_model::ManifestIssue> {
        let mut out = Vec::new();
        if enabled.contains(&FOUNDRY_MODEL_ID) {
            out.extend(models.foundry.issues());
        }
        if enabled.contains(&NPM_MODEL_ID) {
            out.extend(models.npm.issues());
        }
        out
    }
}

pub fn registry() -> &'static ael_ast::Registry<SolidityCatalog> {
    static REGISTRY: LazyLock<ael_ast::Registry<SolidityCatalog>> =
        LazyLock::new(|| ael_ast::Registry::new(SolidityCatalog));
    &REGISTRY
}

pub const ID: core::LanguageId = core::LanguageId::new("solidity");
pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions {
        test_globs: &["**/*.t.sol"],
        sibling_test_suffixes: &[".t"],
        auto_ignore_tool_configs: &[core::ToolConfigIgnore::new("typescript", "hardhat.config")],
        ..CoreLanguageConventions::EMPTY
    },
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "Solidity",
    code_fence_tag: "solidity",
    extensions: &["sol"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:solidity\"]` under `[ael]` in `.ael/kcl.mod` to enable Solidity.",
        "Foundry remappings take precedence over library paths and npm workspace packages. Overloads share one qualified symbol.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: false,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
        recheck_direct_callers_on_provider_edit: false,
    },
    maturity: LanguageMaturity::Experimental,
};

impl core::Language for SolidityLang {
    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn watches_provider(&self, _: Option<core::LanguageId>) -> bool {
        true
    }

    fn models(&self) -> &'static [ProjectModelId] {
        &[FOUNDRY_MODEL_ID, NPM_MODEL_ID]
    }

    type State = ();
    type FileData = ();
    type Models<'a> = SolidityModels<'a>;
    fn syntax(&self) -> &'static SyntaxRules {
        &SyntaxRules {
            hidden_literal_kinds: &[
                "number_literal",
                "string_literal",
                "hex_string_literal",
                "unicode_string_literal",
            ],
            label_scope_kinds: &[
                "constructor_definition",
                "modifier_definition",
                "fallback_receive_definition",
            ],
            ..SyntaxRules::DEFAULT
        }
    }

    fn grammar(&self, _: &Path) -> tree_sitter::Language {
        tree_sitter_solidity::LANGUAGE.into()
    }

    fn extract(
        &self,
        file: &RepoPath,
        source: &str,
        tree: &Tree,
    ) -> core::Extracted<Self::FileData> {
        core::Extracted::new(
            extract_symbols(Path::new(file.as_str()), source, tree, self.syntax()),
            (),
        )
    }

    fn resolve(
        &self,
        cx: &Cx<'_>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        SolidityResolver::resolve(cx, &span.file, &import.specifier)
    }
}
