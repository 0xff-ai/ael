//! Solidity (`*.sol`) Tree-sitter query adapter and Foundry/Hardhat import resolver.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::ImportResolveCtx;
use crate::langs::LanguageSpec;
use crate::model::{
    DeclKind, ExternalImport, ImportDestination, ImportRef, ImportResolution, LanguageId, LineSpan,
    ResolvedImportTarget, SymbolDetails, SymbolSpan,
};
use crate::paths::{dir_of, normalize_rel_path};
use crate::query::{
    DeclSpec, SpanBuilder, brace_or_semi_signature, compile_query, has_child_text,
    path_is_test_or_bench, path_module_parts, strip_quotes,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/solidity/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for Solidity (`*.sol`).
#[derive(Debug, Default, Clone, Copy)]
pub struct SolidityLang;

impl SolidityLang {
    fn query(&self) -> &'static Query {
        QUERY.get_or_init(|| compile_query(&tree_sitter_solidity::LANGUAGE.into(), SYMBOLS_SCM))
    }
}

impl LanguageSpec for SolidityLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::Solidity
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_solidity::LANGUAGE.into()
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let module = path_module_parts(path, &["sol"]).join("::");
        let mut out = SpanBuilder::new(path, module, source);

        let path_is_test = solidity_path_is_test(path);
        let query = self.query();
        let src = source.as_bytes();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);

        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;
            let mut source_node: Option<Node<'_>> = None;

            for cap in m.captures() {
                let cap_name = query.capture_names()[cap.index as usize];
                match cap_name {
                    "name" => name_node = Some(cap.node),
                    "source" => source_node = Some(cap.node),
                    other => item_node = Some((other, cap.node)),
                }
            }

            let Some((tag, node)) = item_node else {
                continue;
            };

            if tag == "import" {
                if node.parent().is_some_and(|p| p.kind() == "source_file")
                    && let Some(raw_source) = source_node.and_then(|n| n.utf8_text(src).ok())
                {
                    let specifier = strip_quotes(raw_source).replace('\\', "/");
                    if !specifier.is_empty() {
                        out.push_import(
                            node,
                            specifier.clone(),
                            ImportRef::SolidityImport(specifier),
                        );
                    }
                }
                continue;
            }

            let Some(scope) = solidity_scope(node) else {
                continue;
            };

            match tag {
                "contract" | "interface" | "library" => {
                    if !matches!(scope, SolidityScope::File) {
                        continue;
                    }
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let kind = match tag {
                        "interface" => DeclKind::Interface,
                        _ => DeclKind::Class,
                    };
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    out.push_decl(
                        DeclSpec::new(node, kind, name)
                            .public(!path_is_test)
                            .signature(sig),
                    );
                }
                "struct" | "enum" => {
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let kind = if tag == "struct" {
                        DeclKind::Struct
                    } else {
                        DeclKind::Enum
                    };
                    let qualified = qualify_in_scope(scope, name, src);
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    out.push_decl(
                        DeclSpec::new(node, kind, name)
                            .qualified(qualified)
                            .public(!path_is_test)
                            .signature(sig),
                    );
                }
                "type_alias" => {
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let qualified = qualify_in_scope(scope, name, src);
                    let sig = brace_or_semi_signature(node, src, None);
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::TypeAlias, name)
                            .qualified(qualified)
                            .public(!path_is_test)
                            .signature(sig),
                    );
                }
                "function" => {
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    match scope {
                        SolidityScope::File => {
                            out.push_decl(
                                DeclSpec::new(node, DeclKind::Function, name)
                                    .public(!path_is_test)
                                    .signature(sig),
                            );
                        }
                        SolidityScope::Container(enclosing) => {
                            let qualified = qualify_in_scope(scope, name, src);
                            let is_visible_api = enclosing.kind() == "interface_declaration"
                                || has_child_text(node, src, "visibility", |v| {
                                    matches!(v, "public" | "external")
                                });
                            let is_test = is_visible_api
                                && enclosing.kind() == "contract_declaration"
                                && (path_is_test || is_foundry_test_contract(enclosing, src))
                                && is_foundry_test_name(name);
                            out.push_decl(
                                DeclSpec::new(node, DeclKind::Method, name)
                                    .qualified(qualified)
                                    .public(is_visible_api && !path_is_test)
                                    .test(is_test)
                                    .signature(sig),
                            );
                        }
                    }
                }
                "constructor" => {
                    let SolidityScope::Container(enclosing) = scope else {
                        continue;
                    };
                    let name = "constructor";
                    let qualified = qualify_in_scope(scope, name, src);
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    let enclosing_is_abstract =
                        has_child_text(enclosing, src, "abstract", |t| t == "abstract");
                    let has_internal_visibility =
                        has_child_text(node, src, "internal", |t| t == "internal");
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Method, name)
                            .qualified(qualified)
                            .public(
                                !path_is_test && !enclosing_is_abstract && !has_internal_visibility,
                            )
                            .signature(sig),
                    );
                }
                "fallback_receive" => {
                    let SolidityScope::Container(_) = scope else {
                        continue;
                    };
                    let name = if has_child_text(node, src, "receive", |t| t == "receive") {
                        "receive"
                    } else {
                        "fallback"
                    };
                    let qualified = qualify_in_scope(scope, name, src);
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Method, name)
                            .qualified(qualified)
                            .public(!path_is_test)
                            .signature(sig),
                    );
                }
                "modifier" => {
                    let SolidityScope::Container(_) = scope else {
                        continue;
                    };
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let qualified = qualify_in_scope(scope, name, src);
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Method, name)
                            .qualified(qualified)
                            .public(false)
                            .signature(sig),
                    );
                }
                "event" | "error" => {
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let qualified = qualify_in_scope(scope, name, src);
                    let sig = brace_or_semi_signature(node, src, None);
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Const, name)
                            .qualified(qualified)
                            .public(!path_is_test)
                            .signature(sig),
                    );
                }
                "constant_var" => {
                    if !matches!(scope, SolidityScope::File) {
                        continue;
                    }
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let sig = brace_or_semi_signature(node, src, None);
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Const, name)
                            .public(!path_is_test)
                            .signature(sig),
                    );
                }
                "state_var" => {
                    let SolidityScope::Container(_) = scope else {
                        continue;
                    };
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let is_const = has_child_text(node, src, "constant", |t| t == "constant");
                    let has_public_visibility =
                        has_child_text(node, src, "visibility", |v| v == "public");
                    let kind = if is_const {
                        DeclKind::Const
                    } else {
                        DeclKind::Static
                    };
                    let qualified = qualify_in_scope(scope, name, src);
                    let sig = brace_or_semi_signature(node, src, None);
                    out.push_decl(
                        DeclSpec::new(node, kind, name)
                            .qualified(qualified)
                            .public(has_public_visibility && !path_is_test)
                            .signature(sig),
                    );
                }
                _ => {}
            }
        }

        let mut spans = out.finish();
        merge_overloads(&mut spans);
        spans
    }

    fn resolve_import(&self, ctx: &ImportResolveCtx<'_>, import: &ImportRef) -> Vec<String> {
        self.resolve_import_detailed(ctx, import)
            .into_iter()
            .map(|target| target.file)
            .collect()
    }

    fn resolve_import_detailed(
        &self,
        ctx: &ImportResolveCtx<'_>,
        import: &ImportRef,
    ) -> Vec<ResolvedImportTarget> {
        let ImportRef::SolidityImport(raw) = import else {
            return Vec::new();
        };
        resolve_request(ctx, raw).files
    }
}

/// Merge overloaded Solidity declarations sharing `(module_path, qualified, kind)` into a single
/// anchorable symbol with per-overload `member_spans`, joined signatures, and a combined body hash.
fn merge_overloads(spans: &mut Vec<SymbolSpan>) {
    let mut groups: BTreeMap<(String, String, DeclKind), Vec<usize>> = BTreeMap::new();
    for (idx, span) in spans.iter().enumerate() {
        if let Some(decl) = span.as_decl() {
            groups
                .entry((span.module_path.clone(), span.qualified.clone(), decl.kind))
                .or_default()
                .push(idx);
        }
    }

    let mut replacements: BTreeMap<usize, SymbolSpan> = BTreeMap::new();
    let mut dropped: BTreeSet<usize> = BTreeSet::new();

    for mut indices in groups.into_values() {
        if indices.len() < 2 {
            continue;
        }
        indices.sort_by_key(|&idx| (spans[idx].start_line(), spans[idx].end_line(), idx));

        let first_idx = indices[0];
        let mut merged = spans[first_idx].clone();
        let member_spans: Vec<LineSpan> = indices.iter().map(|&idx| spans[idx].span).collect();
        let min_start = member_spans
            .iter()
            .map(|span| span.start_line())
            .min()
            .unwrap_or(merged.start_line());
        let max_end = member_spans
            .iter()
            .map(|span| span.end_line())
            .max()
            .unwrap_or(merged.end_line());
        merged.span = LineSpan::new(min_start, max_end);

        let is_public = indices.iter().any(|&idx| spans[idx].is_public());
        let is_test = indices.iter().any(|&idx| spans[idx].is_test());
        let is_definition = indices.iter().any(|&idx| spans[idx].is_definition());

        let mut seen_sigs: BTreeSet<&str> = BTreeSet::new();
        let mut sigs: Vec<&str> = Vec::new();
        let mut hasher = blake3::Hasher::new();

        for &idx in &indices {
            if let Some(sig) = spans[idx].signature()
                && !sig.is_empty()
                && seen_sigs.insert(sig)
            {
                sigs.push(sig);
            }
            let hash = spans[idx].body_hash().unwrap_or_default();
            hasher.update(&(hash.len() as u64).to_le_bytes());
            hasher.update(hash.as_bytes());
        }

        if let SymbolDetails::Decl(decl) = &mut merged.details {
            decl.is_public = is_public;
            decl.is_test = is_test;
            decl.is_definition = is_definition;
            decl.signature = (!sigs.is_empty()).then(|| sigs.join(" | "));
            decl.body_hash = Some(hasher.finalize().to_hex().to_string());
            decl.member_spans = member_spans;
        }

        replacements.insert(first_idx, merged);
        for &idx in &indices[1..] {
            dropped.insert(idx);
        }
    }

    if replacements.is_empty() {
        return;
    }

    let original = std::mem::take(spans);
    for (idx, span) in original.into_iter().enumerate() {
        if dropped.contains(&idx) {
            continue;
        }
        if let Some(merged) = replacements.remove(&idx) {
            spans.push(merged);
        } else {
            spans.push(span);
        }
    }
    spans.sort_by_key(SymbolSpan::start_line);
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

fn qualify_in_scope(scope: SolidityScope<'_>, name: &str, src: &[u8]) -> String {
    match scope {
        SolidityScope::File => name.to_owned(),
        SolidityScope::Container(container) => container
            .child_by_field_name("name")
            .and_then(|n| n.utf8_text(src).ok())
            .map_or_else(|| name.to_owned(), |owner| format!("{owner}::{name}")),
    }
}

fn solidity_path_is_test(path: &Path) -> bool {
    path_is_test_or_bench(path)
        || path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".t.sol"))
}

fn is_foundry_test_contract(contract: Node<'_>, src: &[u8]) -> bool {
    let named_like_test = contract
        .child_by_field_name("name")
        .and_then(|n| n.utf8_text(src).ok())
        .is_some_and(|name| name.ends_with("Test") || name.ends_with("Tests"));
    if named_like_test {
        return true;
    }
    let mut cursor = contract.walk();
    contract
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "inheritance_specifier")
        .filter_map(|spec| {
            spec.child_by_field_name("ancestor")
                .and_then(|anc| anc.utf8_text(src).ok())
        })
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

/// Single Solidity import remapping rule (`[context:]prefix=target`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SolidityRemapping {
    pub(crate) context: Option<String>,
    pub(crate) prefix: String,
    pub(crate) target: String,
}

/// Parsed Foundry project configuration from `foundry.toml` (`[profile.default]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FoundryManifest {
    pub(crate) src: String,
    pub(crate) libs: Vec<String>,
    pub(crate) include_paths: Vec<String>,
    pub(crate) remappings: Vec<SolidityRemapping>,
    pub(crate) auto_detect_remappings: bool,
}

impl Default for FoundryManifest {
    fn default() -> Self {
        Self {
            src: "src".to_owned(),
            libs: vec!["lib".to_owned()],
            include_paths: Vec::new(),
            remappings: Vec::new(),
            auto_detect_remappings: true,
        }
    }
}

impl FoundryManifest {
    /// Parse `foundry.toml` (`[profile.default]`), falling back to defaults on malformed TOML.
    #[must_use]
    pub(crate) fn parse(source: &str) -> Self {
        let mut manifest = Self::default();
        let Ok(value) = toml::from_str::<toml::Value>(source.trim_start_matches('\u{feff}')) else {
            return manifest;
        };
        let Some(default_profile) = value
            .get("profile")
            .and_then(|profile| profile.get("default"))
            .and_then(toml::Value::as_table)
        else {
            return manifest;
        };

        if let Some(src) = default_profile
            .get("src")
            .and_then(toml::Value::as_str)
            .and_then(normalize_manifest_dir)
        {
            manifest.src = src;
        }
        if let Some(libs) = default_profile.get("libs").and_then(toml::Value::as_array) {
            manifest.libs = libs
                .iter()
                .filter_map(toml::Value::as_str)
                .filter_map(normalize_manifest_dir)
                .collect();
        }
        if let Some(include_paths) = default_profile
            .get("include_paths")
            .and_then(toml::Value::as_array)
        {
            manifest.include_paths = include_paths
                .iter()
                .filter_map(toml::Value::as_str)
                .filter_map(normalize_manifest_dir)
                .collect();
        }
        if let Some(remappings) = default_profile
            .get("remappings")
            .and_then(toml::Value::as_array)
        {
            manifest.remappings = remappings
                .iter()
                .filter_map(toml::Value::as_str)
                .filter_map(parse_remapping_entry)
                .collect();
        }
        if let Some(auto_detect) = default_profile
            .get("auto_detect_remappings")
            .and_then(toml::Value::as_bool)
        {
            manifest.auto_detect_remappings = auto_detect;
        }

        manifest
    }
}

/// Parse a Foundry `remappings.txt` file into structured [`SolidityRemapping`] entries.
#[must_use]
pub(crate) fn parse_remappings_txt(source: &str) -> Vec<SolidityRemapping> {
    source
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(parse_remapping_entry)
        .collect()
}

fn parse_remapping_entry(line: &str) -> Option<SolidityRemapping> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
        return None;
    }
    let (lhs, rhs) = trimmed.split_once('=')?;
    let lhs = lhs.trim();
    let mut target = rhs.trim().replace('\\', "/");
    if target.is_empty() {
        return None;
    }
    let (context, prefix) = match lhs.split_once(':') {
        Some((ctx, pref)) => {
            let ctx = ctx.trim().replace('\\', "/");
            let pref = pref.trim().replace('\\', "/");
            let context = (!ctx.is_empty()).then_some(ctx);
            (context, pref)
        }
        None => (None, lhs.replace('\\', "/")),
    };
    if prefix.is_empty() {
        return None;
    }
    if prefix.ends_with('/') && !target.ends_with('/') {
        target.push('/');
    }
    Some(SolidityRemapping {
        context,
        prefix,
        target,
    })
}

fn normalize_manifest_dir(raw: &str) -> Option<String> {
    let normalized = raw.trim().replace('\\', "/");
    let mut trimmed = normalized.as_str();
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    let trimmed = trimmed.trim_end_matches('/');
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Resolve a Solidity `import` specifier purely against indexed files and manifests (no disk I/O).
#[must_use]
pub(crate) fn resolve_request(ctx: &ImportResolveCtx<'_>, raw: &str) -> ImportResolution {
    let mut resolution = ImportResolution::default();
    let normalized_raw = raw.replace('\\', "/");
    let spec = normalized_raw.trim();
    if spec.is_empty() {
        return resolution;
    }

    // Active Foundry project root: walk outermost -> innermost so vendored `lib/<dep>/foundry.toml`
    // stays bound to its enclosing project rather than shadowing root remappings.
    let active_project_dir = find_active_foundry_project(ctx);
    let manifest = active_project_dir.and_then(|dir| ctx.index.foundry_manifest_at(dir));
    let txt_remappings = active_project_dir
        .and_then(|dir| ctx.index.solidity_remappings_at(dir))
        .unwrap_or(&[]);
    let default_manifest = FoundryManifest::default();
    let lib_prefixes = collect_enclosing_lib_prefixes(ctx, active_project_dir);

    // Relative imports (`./...`, `../...`, `.`, `..`).
    if spec.starts_with("./") || spec.starts_with("../") || spec == "." || spec == ".." {
        let Some(resolved) = normalize_rel_path(dir_of(ctx.from_file), spec) else {
            return resolution;
        };
        if resolved.is_empty() {
            return resolution;
        }
        if ctx.index.contains_file(&resolved) {
            resolution.add(ImportDestination::File(resolved), None);
        } else if let Some(dep_pkg) = extract_external_package_from_target(&resolved, &lib_prefixes)
        {
            resolution.add(
                ImportDestination::External(ExternalImport::SolidityImport {
                    specifier: dep_pkg,
                    resolved_package: None,
                }),
                None,
            );
        } else if ctx.index.has_indexed_file(&resolved) {
            resolution.add(ImportDestination::File(resolved), None);
        }
        return resolution;
    }

    // Reject absolute paths so they never resolve outside the repository or leak as external.
    if spec.starts_with('/') {
        return resolution;
    }

    // Step A: Explicit remappings from the active Foundry project (`remappings.txt` overrides `foundry.toml`).
    // Once a remapping matches, never fall through to Steps B-E.
    if let Some(proj_dir) = active_project_dir {
        let rel_importer = relative_to_dir(ctx.from_file, proj_dir);
        let toml_remappings = manifest.map_or(&[][..], |m| m.remappings.as_slice());

        let best = toml_remappings
            .iter()
            .map(|r| (r, false))
            .chain(txt_remappings.iter().map(|r| (r, true)))
            .filter_map(|(remap, from_txt)| {
                let ctx_len = remapping_context_matches(remap.context.as_deref(), rel_importer)?;
                if !spec.starts_with(&remap.prefix) {
                    return None;
                }
                Some(((ctx_len, remap.prefix.len(), from_txt), remap))
            })
            .max_by_key(|(rank, _)| *rank)
            .map(|(_, remap)| remap);

        if let Some(remap) = best {
            let remapped = format!("{}{}", remap.target, &spec[remap.prefix.len()..]);
            if remapped.starts_with('/') {
                return resolution;
            }
            let Some(candidate) = normalize_rel_path(proj_dir, &remapped) else {
                return resolution;
            };
            if candidate.is_empty() {
                return resolution;
            }

            // 1. Production-scoped in-repo file resolves as internal File edge.
            if ctx.index.contains_file(&candidate) {
                resolution.add(ImportDestination::File(candidate), None);
                return resolution;
            }

            // 2. Ignored or unindexed target inside a known dependency tree emits ExternalImport.
            if let Some(dep_pkg) = extract_external_package_from_target(&candidate, &lib_prefixes) {
                let norm_spec = normalize_rel_path(".", spec)
                    .filter(|normalized| !normalized.is_empty())
                    .unwrap_or_else(|| dep_pkg.clone());
                let resolved_package = (dep_pkg != norm_spec).then_some(dep_pkg);
                resolution.add(
                    ImportDestination::External(ExternalImport::SolidityImport {
                        specifier: norm_spec,
                        resolved_package,
                    }),
                    None,
                );
                return resolution;
            }

            // 3. Non-dependency ignored/test file (e.g. `@test/=test/`) resolves as File edge.
            if ctx.index.has_indexed_file(&candidate) {
                resolution.add(ImportDestination::File(candidate), None);
                return resolution;
            }

            // 4. Unindexed target outside known `libs`/`node_modules`: distinguish a broken local
            // file from an unindexed external checkout directory (e.g. `modules/v3-core/contracts/`).
            let cand_dir = dir_of(&candidate);
            if cand_dir != "." && ctx.index.has_indexed_prefix(&format!("{cand_dir}/")) {
                return resolution;
            }
            let proj_prefix = if proj_dir.is_empty() {
                String::new()
            } else {
                format!("{proj_dir}/")
            };
            let (in_proj, rel_cand) = if !proj_prefix.is_empty()
                && let Some(stripped) = candidate.strip_prefix(&proj_prefix)
            {
                (true, stripped)
            } else {
                (false, candidate.as_str())
            };
            let Some((first_seg, rest_after_container)) = rel_cand.split_once('/') else {
                return resolution;
            };
            if is_conventional_local_dir(first_seg, manifest) {
                return resolution;
            }
            let container_prefix = if in_proj {
                format!("{proj_prefix}{first_seg}/")
            } else {
                format!("{first_seg}/")
            };
            if ctx.index.has_indexed_prefix(&container_prefix) {
                return resolution;
            }
            if !rest_after_container.is_empty() {
                let norm_spec = normalize_rel_path(".", spec)
                    .filter(|normalized| !normalized.is_empty())
                    .unwrap_or_else(|| rest_after_container.to_owned());
                let resolved_package =
                    (rest_after_container != norm_spec).then(|| rest_after_container.to_owned());
                resolution.add(
                    ImportDestination::External(ExternalImport::SolidityImport {
                        specifier: norm_spec,
                        resolved_package,
                    }),
                    None,
                );
            }
            return resolution;
        }
    }

    // Normalize non-relative specifiers before Steps B-E so `.` / `..` / `//` never bypass matching.
    let Some(norm_spec) = normalize_rel_path(".", spec).filter(|normalized| !normalized.is_empty())
    else {
        return resolution;
    };

    // Step B: Foundry auto-detected remappings (only when a Foundry project is active, and matching
    // production scope via `contains_file` so ignored `lib/**` deps fall through to ExternalImport).
    if let Some(proj_dir) = active_project_dir {
        let eff_manifest = manifest.unwrap_or(&default_manifest);
        if eff_manifest.auto_detect_remappings
            && let Some((dep, rest)) = norm_spec.split_once('/')
            && !dep.is_empty()
            && !rest.is_empty()
        {
            for lib_dir in &eff_manifest.libs {
                if lib_dir.starts_with('/') {
                    continue;
                }
                let Some(norm_lib) = normalize_rel_path(proj_dir, lib_dir) else {
                    continue;
                };
                let dep_dir = if norm_lib.is_empty() {
                    dep.to_owned()
                } else {
                    format!("{norm_lib}/{dep}")
                };
                let dep_prefix = format!("{dep_dir}/");

                if let Some(dep_manifest) = ctx.index.foundry_manifest_at(&dep_dir)
                    && !dep_manifest.src.is_empty()
                    && !dep_manifest.src.starts_with('/')
                    && let Some(cand) =
                        normalize_rel_path(&dep_dir, &format!("{}/{rest}", dep_manifest.src))
                    && !cand.is_empty()
                    && ctx.index.contains_file(&cand)
                {
                    resolution.add(ImportDestination::File(cand), None);
                    return resolution;
                }

                let src_candidate = format!("{dep_prefix}src/{rest}");
                if ctx.index.contains_file(&src_candidate) {
                    resolution.add(ImportDestination::File(src_candidate), None);
                    return resolution;
                }

                let contracts_candidate = format!("{dep_prefix}contracts/{rest}");
                if ctx.index.contains_file(&contracts_candidate) {
                    resolution.add(ImportDestination::File(contracts_candidate), None);
                    return resolution;
                }

                let root_candidate = format!("{dep_prefix}{rest}");
                if ctx.index.contains_file(&root_candidate) {
                    resolution.add(ImportDestination::File(root_candidate), None);
                    return resolution;
                }
            }
        }
    }

    let nearest_pkg_dir = ctx.index.nearest_package_dir(ctx.from_file);

    // Step C: Project-root-relative (`--base-path`), Foundry `include_paths`, nearest `package.json`
    // dir (isolated within the active project), and repo-root fallback when no project is active.
    if let Some(proj_dir) = active_project_dir {
        if let Some(candidate) = normalize_rel_path(proj_dir, &norm_spec)
            && let Some(dest) =
                resolve_local_or_ignored_dep(ctx, candidate, &norm_spec, &lib_prefixes)
        {
            resolution.add(dest, None);
            return resolution;
        }
        if let Some(manifest) = manifest {
            for inc in &manifest.include_paths {
                if inc.starts_with('/') {
                    continue;
                }
                let Some(inc_dir) = normalize_rel_path(proj_dir, inc) else {
                    continue;
                };
                if let Some(candidate) = normalize_rel_path(&inc_dir, &norm_spec)
                    && let Some(dest) =
                        resolve_local_or_ignored_dep(ctx, candidate, &norm_spec, &lib_prefixes)
                {
                    resolution.add(dest, None);
                    return resolution;
                }
            }
        }
    }

    if let Some(pkg_dir) = nearest_pkg_dir {
        let allowed_pkg = match active_project_dir {
            None => true,
            Some(proj_dir) => pkg_dir != proj_dir && is_dir_inside(pkg_dir, proj_dir),
        };
        if allowed_pkg
            && let Some(candidate) = normalize_rel_path(pkg_dir, &norm_spec)
            && let Some(dest) =
                resolve_local_or_ignored_dep(ctx, candidate, &norm_spec, &lib_prefixes)
        {
            resolution.add(dest, None);
            return resolution;
        }
    }

    if active_project_dir.is_none()
        && nearest_pkg_dir.is_none()
        && let Some(dest) =
            resolve_local_or_ignored_dep(ctx, norm_spec.clone(), &norm_spec, &lib_prefixes)
    {
        resolution.add(dest, None);
        return resolution;
    }

    // Step D: Hardhat / npm workspace package imports (`@scope/pkg/subpath` or `pkg/subpath`).
    // If the package belongs to this workspace, never fall through to ExternalImport on a missing subpath.
    if let Some((pkg_name, rest)) = split_npm_package(&norm_spec)
        && let Some(pkg_dir) = ctx.index.npm_workspace_package_dir(pkg_name)
    {
        if let Some(candidate) = normalize_rel_path(pkg_dir, rest)
            && !candidate.is_empty()
            && ctx.index.has_indexed_file(&candidate)
        {
            resolution.add(ImportDestination::File(candidate), None);
        }
        return resolution;
    }

    // Step E: Unresolved external package import (suppress bare filenames and broken local source paths).
    let Some((first_seg, _)) = norm_spec.split_once('/') else {
        return resolution;
    };
    if is_conventional_local_dir(first_seg, manifest) {
        return resolution;
    }
    let effective_libs = manifest.map_or(default_manifest.libs.as_slice(), |m| m.libs.as_slice());
    let is_dep_dir = matches!(
        first_seg,
        "lib" | "dependencies" | "node_modules" | "vendor"
    ) || effective_libs.iter().any(|lib| lib == first_seg);
    if !is_dep_dir {
        let base_dir = active_project_dir.or(nearest_pkg_dir).unwrap_or("");
        let local_seg_prefix = if base_dir.is_empty() {
            format!("{first_seg}/")
        } else {
            format!("{base_dir}/{first_seg}/")
        };
        if ctx.index.has_indexed_prefix(&local_seg_prefix) {
            return resolution;
        }
    }

    let resolved_package = if is_dep_dir {
        extract_external_package_from_target(&norm_spec, &lib_prefixes)
            .or_else(|| {
                effective_libs.iter().find_map(|lib| {
                    let prefix = format!("{lib}/");
                    norm_spec
                        .strip_prefix(&prefix)
                        .filter(|rest| !rest.is_empty())
                        .map(str::to_owned)
                })
            })
            .filter(|pkg| pkg != &norm_spec)
    } else {
        None
    };

    resolution.add(
        ImportDestination::External(ExternalImport::SolidityImport {
            specifier: norm_spec,
            resolved_package,
        }),
        None,
    );
    resolution
}

fn resolve_local_or_ignored_dep(
    ctx: &ImportResolveCtx<'_>,
    candidate: String,
    norm_spec: &str,
    lib_prefixes: &[String],
) -> Option<ImportDestination> {
    if candidate.is_empty() {
        return None;
    }
    if ctx.index.contains_file(&candidate) {
        return Some(ImportDestination::File(candidate));
    }
    if !ctx.index.has_indexed_file(&candidate) {
        return None;
    }
    if let Some(dep_pkg) = extract_external_package_from_target(&candidate, lib_prefixes) {
        let resolved_package = (dep_pkg != norm_spec).then_some(dep_pkg);
        return Some(ImportDestination::External(
            ExternalImport::SolidityImport {
                specifier: norm_spec.to_owned(),
                resolved_package,
            },
        ));
    }
    Some(ImportDestination::File(candidate))
}

fn is_conventional_local_dir(first_seg: &str, manifest: Option<&FoundryManifest>) -> bool {
    matches!(
        first_seg,
        "src" | "test" | "tests" | "script" | "scripts" | "contracts"
    ) || manifest.is_some_and(|m| m.src == first_seg)
}

fn find_active_foundry_project<'a>(ctx: &'a ImportResolveCtx<'a>) -> Option<&'a str> {
    let default_libs = [String::from("lib")];
    let mut active: Option<&'a str> = None;
    for dir in enclosing_dirs_outer_to_inner(ctx.from_file) {
        let manifest = ctx.index.foundry_manifest_at(dir);
        let remappings = ctx.index.solidity_remappings_at(dir);
        if manifest.is_none() && remappings.is_none() {
            continue;
        }
        active = Some(dir);
        let libs = manifest.map_or(&default_libs[..], |m| m.libs.as_slice());
        if file_is_under_any_lib(ctx.from_file, dir, libs) {
            return Some(dir);
        }
    }
    active
}

fn collect_enclosing_lib_prefixes(
    ctx: &ImportResolveCtx<'_>,
    active_project_dir: Option<&str>,
) -> Vec<String> {
    let mut prefixes = BTreeSet::new();
    for root_dep in ["lib/", "dependencies/", "vendor/"] {
        prefixes.insert(root_dep.to_owned());
    }
    for dir in enclosing_dirs_outer_to_inner(ctx.from_file) {
        if let Some(manifest) = ctx.index.foundry_manifest_at(dir) {
            for lib_dir in &manifest.libs {
                if lib_dir.starts_with('/') {
                    continue;
                }
                if let Some(norm_lib) = normalize_rel_path(dir, lib_dir)
                    && !norm_lib.is_empty()
                {
                    prefixes.insert(format!("{norm_lib}/"));
                }
            }
        } else if ctx.index.solidity_remappings_at(dir).is_some()
            && let Some(norm_lib) = normalize_rel_path(dir, "lib")
            && !norm_lib.is_empty()
        {
            prefixes.insert(format!("{norm_lib}/"));
        }
    }
    if let Some(proj_dir) = active_project_dir
        && !proj_dir.is_empty()
    {
        for dep_dir in ["dependencies", "vendor"] {
            if let Some(norm) = normalize_rel_path(proj_dir, dep_dir)
                && !norm.is_empty()
            {
                prefixes.insert(format!("{norm}/"));
            }
        }
    }
    // Prefer longest prefix first when matching nested project dep directories.
    let mut ordered: Vec<String> = prefixes.into_iter().collect();
    ordered.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    ordered
}

fn enclosing_dirs_outer_to_inner(file: &str) -> Vec<&str> {
    let mut dirs = vec![""];
    let dir = match file.rsplit_once('/') {
        Some((d, _)) if !d.is_empty() => d,
        _ => return dirs,
    };
    for (idx, byte) in dir.bytes().enumerate() {
        if byte == b'/' {
            dirs.push(&dir[..idx]);
        }
    }
    dirs.push(dir);
    dirs
}

fn file_is_under_any_lib(file: &str, proj_dir: &str, libs: &[String]) -> bool {
    libs.iter().any(|lib_dir| {
        if lib_dir.starts_with('/') {
            return false;
        }
        let Some(norm_lib) = normalize_rel_path(proj_dir, lib_dir) else {
            return false;
        };
        if norm_lib.is_empty() {
            return false;
        }
        file.strip_prefix(&norm_lib)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn extract_external_package_from_target(
    candidate: &str,
    lib_prefixes: &[String],
) -> Option<String> {
    if let Some(pkg_rest) = candidate
        .strip_prefix("node_modules/")
        .or_else(|| candidate.rsplit_once("/node_modules/").map(|(_, r)| r))
        && !pkg_rest.is_empty()
    {
        return Some(pkg_rest.to_owned());
    }

    for prefix in lib_prefixes {
        if let Some(rest) = candidate.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return Some(rest.to_owned());
        }
    }

    None
}

fn is_dir_inside(inner: &str, outer: &str) -> bool {
    if outer.is_empty() {
        !inner.is_empty()
    } else {
        inner
            .strip_prefix(outer)
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

fn relative_to_dir<'a>(file: &'a str, dir: &str) -> &'a str {
    if dir.is_empty() {
        file
    } else {
        file.strip_prefix(dir)
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(file)
    }
}

fn remapping_context_matches(context: Option<&str>, rel_importer: &str) -> Option<usize> {
    let Some(ctx) = context else {
        return Some(0);
    };
    let mut norm = ctx;
    while let Some(rest) = norm.strip_prefix("./") {
        norm = rest;
    }
    if norm.is_empty() || norm == "." {
        return Some(0);
    }
    let trimmed = norm.trim_end_matches('/');
    let matched = if norm.ends_with('/') {
        rel_importer == trimmed || rel_importer.starts_with(norm)
    } else {
        rel_importer == norm
            || rel_importer
                .strip_prefix(norm)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    matched.then_some(trimmed.len())
}

fn split_npm_package(spec: &str) -> Option<(&str, &str)> {
    if spec.starts_with('@') {
        let first_slash = spec.find('/')?;
        let after_scope = &spec[first_slash + 1..];
        let second_slash = after_scope.find('/')?;
        let pkg_end = first_slash + 1 + second_slash;
        let pkg = &spec[..pkg_end];
        let rest = &spec[pkg_end + 1..];
        (!rest.is_empty()).then_some((pkg, rest))
    } else {
        let (pkg, rest) = spec.split_once('/')?;
        (!pkg.is_empty() && !rest.is_empty()).then_some((pkg, rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::SymbolIndex;
    use crate::model::SymbolKind;

    #[test]
    fn foundry_manifest_parses_defaults_valid_and_malformed_toml() {
        let parsed = FoundryManifest::parse(
            r#"
[profile.default]
src = "./contracts/"
libs = ["./lib", "deps/"]
include_paths = ["../shared"]
remappings = [
  "@oz/=lib/openzeppelin-contracts/contracts/",
  "@sm/=lib/solmate/src",
  "lib/dep/:@core/=lib/core/src/",
]
auto_detect_remappings = false
"#,
        );
        assert_eq!(parsed.src, "contracts");
        assert_eq!(parsed.libs, vec!["lib", "deps"]);
        assert_eq!(parsed.include_paths, vec!["../shared"]);
        assert!(!parsed.auto_detect_remappings);
        assert_eq!(
            parsed.remappings,
            vec![
                SolidityRemapping {
                    context: None,
                    prefix: "@oz/".into(),
                    target: "lib/openzeppelin-contracts/contracts/".into(),
                },
                SolidityRemapping {
                    context: None,
                    prefix: "@sm/".into(),
                    target: "lib/solmate/src/".into(),
                },
                SolidityRemapping {
                    context: Some("lib/dep/".into()),
                    prefix: "@core/".into(),
                    target: "lib/core/src/".into(),
                },
            ]
        );

        // Explicit empty libs disables default "lib".
        let empty_libs = FoundryManifest::parse("[profile.default]\nlibs = []\n");
        assert!(empty_libs.libs.is_empty());
        assert!(empty_libs.auto_detect_remappings);

        // Malformed TOML falls back cleanly to defaults without panicking.
        assert_eq!(
            FoundryManifest::parse("[[[broken toml"),
            FoundryManifest::default()
        );
    }

    #[test]
    fn remappings_txt_skips_comments_blanks_and_normalizes_trailing_slash() {
        let parsed = parse_remappings_txt(
            "\u{feff}# hash comment\n// slash comment\n\n  @oz/=lib\\openzeppelin\\contracts  \n.:forge-std/=lib/forge-std/src/\nlib/a/:@x/=lib/x\n=no-prefix\nno-target=\nno-equals\n",
        );
        assert_eq!(
            parsed,
            vec![
                SolidityRemapping {
                    context: None,
                    prefix: "@oz/".into(),
                    target: "lib/openzeppelin/contracts/".into(),
                },
                SolidityRemapping {
                    context: Some(".".into()),
                    prefix: "forge-std/".into(),
                    target: "lib/forge-std/src/".into(),
                },
                SolidityRemapping {
                    context: Some("lib/a/".into()),
                    prefix: "@x/".into(),
                    target: "lib/x/".into(),
                },
            ]
        );
        assert_eq!(
            remapping_context_matches(Some("."), "src/Vault.sol"),
            Some(0)
        );
    }

    #[test]
    fn extracts_solidity_symbols_overloads_member_spans_and_foundry_tests() {
        let lang = SolidityLang;
        let prod_src = r#"
// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import "./Types.sol";
import {IERC20} from "@openzeppelin/contracts/token/ERC20/IERC20.sol";

type Amount is uint256;
uint256 constant MAX_BPS = 10_000;
error GlobalError(uint256 code);
event GlobalEvent(address indexed who);

function freeHelper(uint256 x) pure returns (uint256) {
    return x + 1;
}

interface IVault {
    function deposit(uint256 amount) external returns (uint256);
}

library MathLib {
    function min(uint256 a, uint256 b) internal pure returns (uint256) {
        return a < b ? a : b;
    }
}

abstract contract BaseVault is IVault {
    struct Position {
        uint256 shares;
    }
    enum Status { Active, Paused }

    uint256 public totalSupply;
    uint256 public constant VERSION = 1;
    uint256 private _secret;

    event Deposited(address indexed user, uint256 amount);
    event Deposited(address indexed user, uint256 amount, bytes32 ref);
    error ZeroAmount();

    modifier nonZero(uint256 amount) {
        if (amount == 0) revert ZeroAmount();
        _;
    }

    constructor(uint256 initial) {
        totalSupply = initial;
    }

    receive() external payable {}
    fallback() external payable {}

    function deposit(uint256 amount) external nonZero(amount) returns (uint256) {
        totalSupply += amount;
        return amount;
    }

    function setAdmin(address admin) external {
        require(admin != address(0));
    }

    function deposit(uint256 amount, address to) external nonZero(amount) returns (uint256) {
        totalSupply += amount;
        return amount;
    }

    function _internalCalc() internal pure returns (uint256) {
        return 1;
    }
}

contract ConcreteVault {
    constructor() {}
}

contract InternalCtorVault {
    constructor() internal {}
}
"#;
        let spans = lang.extract_symbols(Path::new("src/Vault.sol"), prod_src);

        let find_all = |qualified: &str| -> Vec<&SymbolSpan> {
            spans
                .iter()
                .filter(|s| s.qualified == qualified && s.as_decl().is_some())
                .collect()
        };
        let find = |qualified: &str| -> &SymbolSpan {
            let hits = find_all(qualified);
            assert_eq!(hits.len(), 1, "expected 1 span for {qualified}");
            hits[0]
        };

        assert_eq!(find("Amount").kind(), SymbolKind::TypeAlias);
        assert!(find("Amount").is_public());
        assert_eq!(find("MAX_BPS").kind(), SymbolKind::Const);
        assert_eq!(find("GlobalError").kind(), SymbolKind::Const);
        assert_eq!(find("GlobalEvent").kind(), SymbolKind::Const);
        assert_eq!(find("freeHelper").kind(), SymbolKind::Function);
        assert!(find("freeHelper").is_public());
        assert_eq!(find("IVault").kind(), SymbolKind::Interface);
        assert_eq!(find("IVault::deposit").kind(), SymbolKind::Method);
        assert!(find("IVault::deposit").is_public());
        assert!(find("IVault::deposit").is_definition());
        assert_eq!(find("MathLib").kind(), SymbolKind::Class);
        assert!(!find("MathLib::min").is_public());
        assert_eq!(find("BaseVault").kind(), SymbolKind::Class);
        assert_eq!(find("BaseVault::Position").kind(), SymbolKind::Struct);
        assert_eq!(find("BaseVault::Status").kind(), SymbolKind::Enum);
        assert_eq!(find("BaseVault::totalSupply").kind(), SymbolKind::Static);
        assert!(find("BaseVault::totalSupply").is_public());
        assert_eq!(find("BaseVault::VERSION").kind(), SymbolKind::Const);
        assert!(find("BaseVault::VERSION").is_public());
        assert_eq!(find("BaseVault::_secret").kind(), SymbolKind::Static);
        assert!(!find("BaseVault::_secret").is_public());
        assert_eq!(find("BaseVault::ZeroAmount").kind(), SymbolKind::Const);
        assert_eq!(find("BaseVault::nonZero").kind(), SymbolKind::Method);
        assert!(!find("BaseVault::nonZero").is_public());
        // Abstract / internal constructors are not public; concrete constructors are public.
        assert!(!find("BaseVault::constructor").is_public());
        assert!(find("ConcreteVault::constructor").is_public());
        assert!(!find("InternalCtorVault::constructor").is_public());
        assert_eq!(find("BaseVault::receive").kind(), SymbolKind::Method);
        assert_eq!(find("BaseVault::fallback").kind(), SymbolKind::Method);
        assert!(!find("BaseVault::_internalCalc").is_public());

        // Overloaded methods keep individual member_spans so intervening functions do not intersect.
        let deposit = find("BaseVault::deposit");
        let set_admin = find("BaseVault::setAdmin");
        assert_eq!(deposit.kind(), SymbolKind::Method);
        assert!(deposit.is_public());
        assert!(!deposit.is_test());
        let deposit_decl = deposit.as_decl().expect("decl");
        assert_eq!(deposit_decl.member_spans.len(), 2);
        let admin_lines = BTreeSet::from([set_admin.start_line(), set_admin.end_line()]);
        assert!(!deposit.intersects_lines(&admin_lines));
        assert!(
            deposit.intersects_lines(&BTreeSet::from([deposit_decl.member_spans[0].start_line()]))
        );
        assert!(
            deposit.intersects_lines(&BTreeSet::from([deposit_decl.member_spans[1].start_line()]))
        );
        let deposit_sig = deposit.signature().expect("merged signature");
        assert!(deposit_sig.contains(" | "), "got: {deposit_sig}");
        assert!(deposit_sig.contains("function deposit(uint256 amount)"));
        assert!(deposit_sig.contains("function deposit(uint256 amount, address to)"));

        let deposited = find("BaseVault::Deposited");
        assert_eq!(deposited.kind(), SymbolKind::Const);
        assert_eq!(deposited.as_decl().expect("decl").member_spans.len(), 2);
        assert!(
            deposited
                .signature()
                .expect("merged event signature")
                .contains(" | ")
        );

        let imports: Vec<&str> = spans
            .iter()
            .filter_map(|s| match s.import_ref() {
                Some(ImportRef::SolidityImport(spec)) => Some(spec.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            imports,
            vec![
                "./Types.sol",
                "@openzeppelin/contracts/token/ERC20/IERC20.sol"
            ]
        );

        // Foundry test contract detection including statefulFuzz, table, and bare invariant.
        let test_src = r#"
contract VaultSuite is Test {
    function setUp() public {}
    function test() public {}
    function test_deposit() public {}
    function testFuzz_withdraw(uint256 x) external {}
    function invariant() public {}
    function invariant_solvency() public {}
    function statefulFuzz_balance() public {}
    function table_rates(uint256 x) public {}
    function testing() public {}
    function tables() public {}
    function test_internalHelper() internal {}
}
"#;
        let test_spans = lang.extract_symbols(Path::new("src/VaultSuite.sol"), test_src);
        let is_test = |q: &str| {
            test_spans
                .iter()
                .find(|s| s.qualified == q && s.as_decl().is_some())
                .unwrap()
                .is_test()
        };
        assert!(!is_test("VaultSuite::setUp"));
        assert!(is_test("VaultSuite::test"));
        assert!(is_test("VaultSuite::test_deposit"));
        assert!(is_test("VaultSuite::testFuzz_withdraw"));
        assert!(is_test("VaultSuite::invariant"));
        assert!(is_test("VaultSuite::invariant_solvency"));
        assert!(is_test("VaultSuite::statefulFuzz_balance"));
        assert!(is_test("VaultSuite::table_rates"));
        assert!(!is_test("VaultSuite::testing"));
        assert!(!is_test("VaultSuite::tables"));
        assert!(!is_test("VaultSuite::test_internalHelper"));
    }

    #[test]
    fn resolves_foundry_remappings_autodetect_include_paths_and_hardhat_workspaces() {
        let mut idx = SymbolIndex::default();
        idx.insert(
            "package.json",
            r#"{"name": "root", "workspaces": ["packages/*"]}"#,
        );
        idx.insert(
            "foundry.toml",
            r#"
[profile.default]
libs = ["lib"]
include_paths = ["extra"]
remappings = [
  "@oz/=lib/oz-toml/contracts/",
  "@core/=src/core/",
  "@unindexed-oz/=lib/openzeppelin-contracts/contracts/",
  "@nm-oz/=node_modules/@openzeppelin/contracts/",
  "src/special/:@oz/=lib/oz-special/contracts/",
  "lib/v4-periphery/:@v4-core/=lib/v4-core/src/",
]
"#,
        );
        idx.insert(
            "remappings.txt",
            "@oz/=lib/oz-txt/contracts/\n@sm/=lib/solmate/src\n",
        );
        idx.insert("src/Vault.sol", "contract Vault {}");
        idx.insert("src/Types.sol", "struct T { uint256 x; }");
        idx.insert("src/core/Ledger.sol", "contract Ledger {}");
        idx.insert("src/special/Special.sol", "contract Special {}");
        idx.insert("extra/src/Vault.sol", "contract ShadowVault {}");
        idx.insert("extra/Shared.sol", "contract Shared {}");
        idx.insert("lib/oz-toml/contracts/Token.sol", "contract Token {}");
        idx.insert("lib/oz-txt/contracts/Token.sol", "contract Token {}");
        idx.insert("lib/oz-special/contracts/Token.sol", "contract Token {}");
        idx.insert("lib/solmate/src/ERC20.sol", "contract ERC20 {}");
        idx.insert("lib/oz-lib/contracts/Access.sol", "contract Access {}");
        idx.insert("lib/v4-periphery/foundry.toml", "[profile.default]\n");
        idx.insert("lib/v4-periphery/src/Router.sol", "contract Router {}");
        idx.insert("lib/v4-core/src/Pool.sol", "contract Pool {}");
        // Ignored committed dependency under `lib/**` (verification-only, NOT in production `spans`).
        idx.insert_verification_only("lib/forge-std/src/console2.sol", "library console2 {}");
        idx.insert(
            "packages/shared/package.json",
            r#"{"name": "@acme/shared"}"#,
        );
        idx.insert("packages/shared/contracts/Math.sol", "library Math {}");
        // Nested protocol subproject with hoisted `../../lib/` and custom `modules/` remapping.
        idx.insert(
            "packages/protocol/remappings.txt",
            "forge-std/=../../lib/forge-std/src/\n@uni/=modules/v3-core/contracts/\n",
        );
        idx.insert("packages/protocol/src/App.sol", "contract App {}");

        let resolve = |from: &str, raw: &str| {
            let ctx = ImportResolveCtx {
                from_file: from,
                module_path: "",
                index: &idx,
            };
            resolve_request(&ctx, raw)
        };

        // Relative import.
        let rel = resolve("src/Vault.sol", "./Types.sol");
        assert_eq!(rel.files.len(), 1);
        assert_eq!(rel.files[0].file, "src/Types.sol");
        assert!(rel.external.is_empty());

        // Relative import targeting an ignored `lib/**` file emits ExternalImport.
        let rel_ignored_lib = resolve("src/Vault.sol", "../lib/forge-std/src/console2.sol");
        assert!(rel_ignored_lib.files.is_empty());
        assert_eq!(
            rel_ignored_lib.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "forge-std/src/console2.sol".into(),
                resolved_package: None,
            }
        );

        // Broken or escaping relative import produces neither files nor external.
        let missing_rel = resolve("src/Vault.sol", "./Missing.sol");
        assert!(missing_rel.files.is_empty());
        assert!(missing_rel.external.is_empty());
        let escape_rel = resolve("src/Vault.sol", "../../outside.sol");
        assert!(escape_rel.files.is_empty());
        assert!(escape_rel.external.is_empty());

        // Leading `/` rejected.
        let abs = resolve("src/Vault.sol", "/etc/passwd");
        assert!(abs.files.is_empty());
        assert!(abs.external.is_empty());

        // remappings.txt overrides foundry.toml for same (context, prefix).
        let oz = resolve("src/Vault.sol", "@oz/Token.sol");
        assert_eq!(oz.files[0].file, "lib/oz-txt/contracts/Token.sol");

        // Trailing slash normalized on `@sm/=lib/solmate/src`.
        let sm = resolve("src/Vault.sol", "@sm/ERC20.sol");
        assert_eq!(sm.files[0].file, "lib/solmate/src/ERC20.sol");

        // Context remapping wins for matching importer path.
        let oz_special = resolve("src/special/Special.sol", "@oz/Token.sol");
        assert_eq!(
            oz_special.files[0].file,
            "lib/oz-special/contracts/Token.sol"
        );

        // Vendored lib/<dep>/foundry.toml stays bound to outer root project and honors root context remappings.
        let vendored = resolve("lib/v4-periphery/src/Router.sol", "@v4-core/Pool.sol");
        assert_eq!(vendored.files[0].file, "lib/v4-core/src/Pool.sol");

        // Step A unindexed external target derives resolved_package from lib/ and node_modules/.
        let unindexed_lib = resolve("src/Vault.sol", "@unindexed-oz/token/ERC20/ERC20.sol");
        assert!(unindexed_lib.files.is_empty());
        assert_eq!(
            unindexed_lib.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "@unindexed-oz/token/ERC20/ERC20.sol".into(),
                resolved_package: Some(
                    "openzeppelin-contracts/contracts/token/ERC20/ERC20.sol".into()
                ),
            }
        );
        let unindexed_nm = resolve("src/Vault.sol", "@nm-oz/token/ERC20/ERC20.sol");
        assert_eq!(
            unindexed_nm.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "@nm-oz/token/ERC20/ERC20.sol".into(),
                resolved_package: Some("@openzeppelin/contracts/token/ERC20/ERC20.sol".into()),
            }
        );
        // Step A multi-segment remapping with `..` staying inside `lib/` does not drop ExternalImport.
        let remap_dotdot = resolve(
            "src/Vault.sol",
            "@unindexed-oz/../../forge-std/src/Test.sol",
        );
        assert!(remap_dotdot.files.is_empty());
        assert_eq!(
            remap_dotdot.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "forge-std/src/Test.sol".into(),
                resolved_package: None,
            }
        );

        // Hoisted monorepo `../../lib/` and unindexed `modules/` submodule remappings emit ExternalImport.
        let hoisted = resolve("packages/protocol/src/App.sol", "forge-std/console2.sol");
        assert!(hoisted.files.is_empty());
        assert_eq!(
            hoisted.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "forge-std/console2.sol".into(),
                resolved_package: Some("forge-std/src/console2.sol".into()),
            }
        );
        let custom_submod = resolve("packages/protocol/src/App.sol", "@uni/Pool.sol");
        assert!(custom_submod.files.is_empty());
        assert_eq!(
            custom_submod.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "@uni/Pool.sol".into(),
                resolved_package: Some("v3-core/contracts/Pool.sol".into()),
            }
        );

        // Broken local remapping returns empty (not an ExternalImport).
        let broken_local_remap = resolve("src/Vault.sol", "@core/Missing.sol");
        assert!(broken_local_remap.files.is_empty());
        assert!(broken_local_remap.external.is_empty());

        // Foundry libs auto-detection resolves production files in `<dep>/src/` and `<dep>/contracts/`,
        // while ignored `lib/**` deps fall through to ExternalImport.
        let solmate = resolve("src/Vault.sol", "solmate/ERC20.sol");
        assert_eq!(solmate.files[0].file, "lib/solmate/src/ERC20.sol");
        let oz_lib = resolve("src/Vault.sol", "oz-lib/Access.sol");
        assert_eq!(oz_lib.files[0].file, "lib/oz-lib/contracts/Access.sol");
        let ignored_auto = resolve("src/Vault.sol", "forge-std/console2.sol");
        assert!(ignored_auto.files.is_empty());
        assert_eq!(
            ignored_auto.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "forge-std/console2.sol".into(),
                resolved_package: None,
            }
        );

        // Step C: root `--base-path` takes precedence over `include_paths`.
        let base_first = resolve("src/Types.sol", "src/Vault.sol");
        assert_eq!(base_first.files[0].file, "src/Vault.sol");
        let inc = resolve("src/Vault.sol", "Shared.sol");
        assert_eq!(inc.files[0].file, "extra/Shared.sol");

        // Direct `lib/...` import to unindexed dep populates resolved_package in Step E.
        let direct_lib = resolve(
            "src/Vault.sol",
            "lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol",
        );
        assert!(direct_lib.files.is_empty());
        assert_eq!(
            direct_lib.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "lib/openzeppelin-contracts/contracts/token/ERC20/ERC20.sol".into(),
                resolved_package: Some(
                    "openzeppelin-contracts/contracts/token/ERC20/ERC20.sol".into()
                ),
            }
        );

        // Hardhat / npm workspace package import (including normalized `//`) and missing subpath.
        let ws = resolve("src/Vault.sol", "@acme//shared/contracts/Math.sol");
        assert_eq!(ws.files[0].file, "packages/shared/contracts/Math.sol");
        let ws_missing = resolve("src/Vault.sol", "@acme/shared/contracts/Missing.sol");
        assert!(ws_missing.files.is_empty());
        assert!(ws_missing.external.is_empty());

        // Broken bare / local source paths do not emit ExternalImport.
        let bare = resolve("src/Vault.sol", "Nope.sol");
        assert!(bare.files.is_empty());
        assert!(bare.external.is_empty());
        let missing_src = resolve("src/Vault.sol", "src/Missing.sol");
        assert!(missing_src.files.is_empty());
        assert!(missing_src.external.is_empty());

        // External fallback normalizes `.` / `..` segments before emitting ExternalImport.
        let ext_norm = resolve(
            "src/Vault.sol",
            "@openzeppelin/contracts/../../hardhat/console.sol",
        );
        assert!(ext_norm.files.is_empty());
        assert_eq!(
            ext_norm.external[0].import,
            ExternalImport::SolidityImport {
                specifier: "hardhat/console.sol".into(),
                resolved_package: None,
            }
        );
    }
}
