//! Go (`*.go`) Tree-sitter query adapter and package import resolver.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use tree_sitter::{Node, Query, QueryCursor, StreamingIterator, Tree};

use ael_ast::core::{
    self, CoreLanguageConventions, ImportFlags, LanguageMeta, ParsedFile, ResolveCx,
};
use ael_ast::model::{
    DeclKind, ImportDestination, ImportResolution, LanguageCapabilities, LanguageMaturity,
    RepoPath, SymbolSpan,
};
use ael_ast::paths::normalize_rel_path;
use ael_ast::query::{
    DeclSpec, SpanBuilder, compile_query, find_first_descendant_text, node_header_before,
    normalize_whitespace, path_is_test_or_bench, path_module_parts,
};
use ael_ast::resolve::ResolutionOutcome;

mod gomod;
pub(crate) use gomod::{GOMOD_MODEL_ID, GoModModel};
use gomod::{GoData, package_suffix};

pub const ID: core::LanguageId = core::LanguageId::new("go");

pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions::EMPTY,
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: true,
    display_name: "Go",
    code_fence_tag: "go",
    extensions: &["go"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Imports resolve to production package files through `go.mod` module roots, including nested modules, `go.work` workspaces and local `replace` directives.",
        "A declaration is also named through its package: `binding::Binding` or `gin::Context`. When build tags give one declaration a file per platform, the anchor resolves to the file with the shortest path, and the pin file tracks that file only.",
        "`t.Run(\"name\", ...)` subtests with a literal name are test symbols under their test, with `_` for whitespace: `TestContext::serves_file`. Subtests named by a variable, as in table-driven tests, are not indexed.",
        "Files with a `// Code generated ... DO NOT EDIT.` header are owned, checked and anchorable, but `ael scan` leaves their symbols out of its counts and lists.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: true,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: true,
    },
    maturity: LanguageMaturity::Stable,
};

impl core::Language for GoLang {
    type FileData = GoFile;
    type State = ();
    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn models(&self) -> &'static [core::ProjectModelId] {
        &[GOMOD_MODEL_ID]
    }

    fn parse(&self, path: &RepoPath, bytes: &[u8]) -> ParsedFile<Self::FileData> {
        core::lower_tree(
            path,
            bytes,
            &META,
            &tree_sitter_go::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, flags| {
                let data = GoFile::collect(tree.root_node(), source.as_bytes());
                if data.generated {
                    flags.insert(ael_ast::resolve::FileFlags::GENERATED);
                }
                let spans = extract(path, source, tree, data.package.as_deref());
                (spans, data)
            },
        )
    }

    fn resolve(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        let model = cx.models.get::<GoModModel>();
        let module = core::nearest_in_dir(&model.data.go_modules, &span.file);
        let path = &import.specifier;
        let files = model.data.lookup_package(cx, &span.file, path);
        if module.is_some_and(|(_, m)| m.module.is_none())
            || (files.is_empty()
                && !model.issues.is_empty()
                && core::nearest_in_dir(&model.data.go_workspaces, &span.file).is_some_and(
                    |(dir, work)| {
                        model.is_rejected(dir, "go.work")
                            || module.is_some_and(|(root, _)| {
                                work.members_for(dir, root)
                                    .iter()
                                    .any(|m| model.is_rejected(m, "go.mod"))
                            })
                    },
                ))
        {
            return ResolutionOutcome {
                issues: vec![ael_ast::resolve::ResolutionIssue::Unresolved { hint: None }],
                ..Default::default()
            };
        }
        let mut result = ImportResolution::default();
        if files.is_empty() {
            let external = core::ExternalImport::new(ID, path.as_str(), |ext, name| {
                core::slash_prefix_matches(ext.specifier(), name)
            });
            result.add(ImportDestination::External(external), None);
        }
        let names = names(cx, span, &files);
        for file in files {
            if let Some(names) = &names {
                result.names.insert(file.clone(), names.clone());
            }
            result.add(ImportDestination::File(file), None);
        }
        result.into()
    }

    fn import_names(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
    ) -> Option<BTreeSet<String>> {
        let path = &span.import_ref().unwrap().specifier;
        let files = cx
            .models
            .get::<GoModModel>()
            .data
            .lookup_package(cx, &span.file, path);
        names(cx, span, &files)
    }
}

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.model(GoModModel);
    b.language(GoLang);
}

const SYMBOLS_SCM: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_go::LANGUAGE.into(), SYMBOLS_SCM));

/// Tree-sitter language adapter for Go (`*.go`).
#[derive(Debug, Default, Clone, Copy)]
pub struct GoLang;

/// The names a Go file reads from the packages it imports.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GoFile {
    package: Option<String>,
    /// The file carries Go's `// Code generated ... DO NOT EDIT.` header.
    generated: bool,
    /// The name an import binds when the import writes one: an alias, `.` or `_`.
    aliases: BTreeMap<String, BTreeSet<Option<String>>>,
    /// The exported names read through each package name, as `pkg.Name` or the type `pkg.T`.
    selectors: BTreeMap<String, BTreeSet<String>>,
}

impl GoFile {
    fn collect(root: Node<'_>, src: &[u8]) -> Self {
        let clause = root
            .named_children(&mut root.walk())
            .find(|n| n.kind() == "package_clause");
        let header_end = clause.map_or(src.len(), |clause| clause.start_byte());
        let mut file = Self {
            package: clause
                .and_then(|clause| find_first_descendant_text(clause, "package_identifier", src))
                .map(str::to_owned),
            generated: is_generated_header(&src[..header_end]),
            ..Self::default()
        };
        let text = |node: Option<Node<'_>>| node.and_then(|node| node.utf8_text(src).ok());
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            pending.extend(node.named_children(&mut node.walk()));
            let read = match node.kind() {
                "import_spec" => {
                    if let Some(path) =
                        text(node.child_by_field_name("path")).and_then(unquote_go_path)
                    {
                        file.aliases
                            .entry(path.into_owned())
                            .or_default()
                            .insert(text(node.child_by_field_name("name")).map(str::to_owned));
                    }
                    None
                }
                "selector_expression" => node
                    .child_by_field_name("operand")
                    .filter(|operand| operand.kind() == "identifier")
                    .zip(node.child_by_field_name("field")),
                "qualified_type" => node
                    .child_by_field_name("package")
                    .zip(node.child_by_field_name("name")),
                _ => None,
            };
            if let Some((package, name)) = read
                && let (Some(package), Some(name)) = (text(Some(package)), text(Some(name)))
                && go_is_exported(name)
            {
                file.selectors
                    .entry(package.to_owned())
                    .or_default()
                    .insert(name.to_owned());
            }
        }
        file
    }
}

/// Whether a line before the package clause matches Go's generated-code convention,
/// `^// Code generated .* DO NOT EDIT\.$` (<https://go.dev/s/generatedcode>).
fn is_generated_header(header: &[u8]) -> bool {
    String::from_utf8_lossy(header).lines().any(|line| {
        line.trim_end_matches('\r')
            .strip_prefix("// Code generated ")
            .and_then(|rest| rest.strip_suffix(" DO NOT EDIT."))
            .is_some()
    })
}

/// The exported names `from` reads through its import of `path`, or `None` when a dot import
/// makes every exported name available unqualified. Without an alias, the import binds the
/// package clause of the files it reaches, which can differ from the path's last element
/// (`go.etcd.io/etcd/client/v3` is `clientv3`).
fn names(
    cx: &ResolveCx<'_, GoLang>,
    span: &SymbolSpan,
    targets: &[String],
) -> Option<BTreeSet<String>> {
    let file = cx.file_data(&span.file)?;
    let path = span.import_ref().unwrap().specifier.as_str();
    let mut names = BTreeSet::new();
    let mut read = |local: &str| {
        if let Some(used) = file.selectors.get(local) {
            names.extend(used.iter().cloned());
        }
    };
    for alias in file.aliases.get(path)? {
        match alias.as_deref() {
            Some(".") => return None,
            Some("_") => {}
            Some(local) => read(local),
            None => {
                // Build variants can declare different packages in one directory.
                let mut packages = targets
                    .iter()
                    .filter_map(|f| cx.file_data(f)?.package.as_deref())
                    .peekable();
                if packages.peek().is_none() {
                    read(path.rsplit('/').next().unwrap());
                }
                packages.for_each(&mut read);
            }
        }
    }
    Some(names)
}

fn extract(path: &Path, source: &str, tree: &Tree, package: Option<&str>) -> Vec<SymbolSpan> {
    let mut parts = path_module_parts(path, &["go"]);
    let module = parts.join("::");
    let mut out = SpanBuilder::new(
        ael_ast::core::Language::syntax(&GoLang),
        path,
        module,
        source,
    );
    // A Go package is every file in its directory, so a declaration is also named through
    // the directory (`binding::Binding`) and the package clause (`gin::Context`).
    parts.pop();
    let mut package_paths = Vec::new();
    if !parts.is_empty() {
        package_paths.push(parts.join("::"));
    }
    if let Some(package) = package
        && parts.last() != Some(&package)
    {
        package_paths.push(package.to_owned());
    }
    out.set_package_paths(package_paths);

    let is_test_file = path_is_test_or_bench(path);
    let query = &*QUERY;
    let src = source.as_bytes();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), src);

    while let Some(m) = matches.next() {
        // Each pattern captures the item first, then at most one detail.
        let item = m.captures()[0];
        let node = item.node;
        let tag = query.capture_names()[item.index as usize];
        let detail = m.captures().get(1).map(|capture| capture.node);
        if !is_go_top_level(node) {
            continue;
        }

        match tag {
            "function" | "method" | "type_alias" | "type_spec" => {
                let Some(name) = detail.and_then(|n| n.utf8_text(src).ok()) else {
                    continue;
                };
                let body = node.child_by_field_name("body");
                let kind = match tag {
                    "method" => DeclKind::Method,
                    "function" => DeclKind::Function,
                    "type_spec" => go_type_spec_kind(node),
                    _ => DeclKind::TypeAlias,
                };
                let test = tag == "function"
                    && is_test_file
                    && ["Test", "Benchmark", "Fuzz"]
                        .iter()
                        .any(|prefix| name.starts_with(prefix));
                let sig = if matches!(tag, "method" | "function") {
                    node_header_before(node, src, body)
                } else {
                    go_type_spec_signature(node, src)
                };
                let mut spec = DeclSpec::new(node, kind, name)
                    .public(go_is_exported(name) && !is_test_file)
                    .test(test)
                    .signature(sig);
                if let Some(receiver) = node
                    .child_by_field_name("receiver")
                    .and_then(|r| find_first_descendant_text(r, "type_identifier", src))
                {
                    spec = spec.qualified(format!("{receiver}::{name}"));
                }
                out.push_decl(spec);
                if test && let Some(body) = body {
                    push_go_subtests(body, name, &mut out);
                }
            }
            "const_spec" | "var_spec" => {
                let (kind, keyword) = if tag == "const_spec" {
                    (DeclKind::Const, "const")
                } else {
                    (DeclKind::Static, "var")
                };
                let sig = node
                    .utf8_text(src)
                    .ok()
                    .map(|t| format!("{keyword} {}", normalize_whitespace(t)));
                let mut ncur = node.walk();
                for ident in node.children_by_field_name("name", &mut ncur) {
                    if let Ok(name) = ident.utf8_text(src)
                        && name != "_"
                    {
                        out.push_decl(
                            DeclSpec::new(node, kind, name)
                                .public(go_is_exported(name) && !is_test_file)
                                .signature(sig.clone()),
                        );
                    }
                }
            }
            "import" => {
                if let Some(pkg) = detail
                    .and_then(|path| path.utf8_text(src).ok())
                    .and_then(unquote_go_path)
                {
                    let import = core::ImportRef::simple(ID, pkg.as_ref())
                        .with_flags(ImportFlags::DYNAMIC_NAMES);
                    out.push_import(node, pkg.into_owned(), import);
                }
            }
            _ => {}
        }
    }

    out.finish()
}

impl GoData {
    fn lookup_package(&self, cx: &ResolveCx<'_, GoLang>, from: &str, path: &str) -> Vec<String> {
        let module_for = |file: &str| core::nearest_in_dir(&self.go_modules, file);
        let Some((root, manifest)) = module_for(from) else {
            return vec![];
        };
        let files = |root: &str, package: &str| {
            let dir = normalize_rel_path(root, package).expect("validated Go package path");
            cx.files
                .dir_files(&dir)
                .filter(|&file| {
                    file != from
                        && file.ends_with(".go")
                        && !file.ends_with("_test.go")
                        && module_for(file).is_none_or(|(module, _)| {
                            module == root || !Path::new(module).starts_with(root)
                        })
                })
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        if let Some(package) = manifest
            .module
            .as_deref()
            .and_then(|m| package_suffix(path, m))
        {
            let local = files(root, package);
            if !local.is_empty() {
                return local;
            }
        }
        if let Some((dir, work)) = core::nearest_in_dir(&self.go_workspaces, from) {
            let members = work.members_for(dir, root);
            if !members.is_empty()
                && let Some((replacement, package)) =
                    manifest.replacement_for(path, &work.replacements)
            {
                return replacement
                    .local_root(dir, cx.checkout_root)
                    .map(|p| files(&p, package))
                    .unwrap_or_default();
            }
            // The longest module path that prefixes the import wins.
            if let Some((_, dir, package)) = members
                .iter()
                .filter_map(|dir| {
                    let module = self.go_modules.get(dir)?.module.as_deref()?;
                    Some((module.len(), dir, package_suffix(path, module)?))
                })
                .max_by_key(|(len, ..)| *len)
            {
                let local = files(dir, package);
                if !local.is_empty() {
                    return local;
                }
            }
        }
        manifest
            .replacement_for(path, &manifest.replacements)
            .and_then(|(replacement, package)| {
                replacement
                    .local_root(root, cx.checkout_root)
                    .map(|p| files(&p, package))
            })
            .unwrap_or_default()
    }
}

fn valid_go_path(path: &str) -> bool {
    path.split('/').all(|segment| {
        !matches!(segment, "" | "." | "..")
            && segment
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~' | '+'))
    })
}

fn unquote_go_path(raw: &str) -> Option<Cow<'_, str>> {
    let path = unquote_go_string(raw)?;
    valid_go_path(&path).then_some(path)
}

fn unquote_go_string(raw: &str) -> Option<Cow<'_, str>> {
    if let Some(raw) = raw.strip_prefix('`') {
        return Some(Cow::Borrowed(raw.strip_suffix('`')?));
    }
    let Some(raw) = raw.strip_prefix('"') else {
        return Some(Cow::Borrowed(raw));
    };
    let raw = raw.strip_suffix('"')?;
    if !raw.contains('\\') {
        return Some(Cow::Borrowed(raw));
    }
    // Octal and hexadecimal byte escapes can form a single UTF-8 character.
    let mut bytes = raw.bytes();
    let mut decoded = Vec::with_capacity(raw.len());
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            decoded.push(byte);
            continue;
        }
        match bytes.next()? {
            escape @ (b'\\' | b'"') => decoded.push(escape),
            b'n' => decoded.push(b'\n'),
            b't' => decoded.push(b'\t'),
            kind => {
                let (radix, count, start) = match kind {
                    b'x' => (16, 2, 0),
                    b'u' => (16, 4, 0),
                    b'U' => (16, 8, 0),
                    digit => (8, 2, char::from(digit).to_digit(8)?),
                };
                let value = (0..count).try_fold(start, |n, _| {
                    Some(n * radix + char::from(bytes.next()?).to_digit(radix)?)
                })?;
                if count == 2 {
                    decoded.push(u8::try_from(value).ok()?);
                } else {
                    decoded.extend_from_slice(
                        char::from_u32(value)?.encode_utf8(&mut [0; 4]).as_bytes(),
                    );
                }
            }
        }
    }
    Some(Cow::Owned(String::from_utf8(decoded).ok()?))
}

fn go_is_exported(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

/// Index each `t.Run("name", func(...) {...})` under `body` as a test named the way `go test -run`
/// names it, whitespace becoming `_`: `TestContextFile::serve_existing_file`. Subtests nest.
/// Subtests named by a variable, as in table-driven tests, have no static name and are skipped.
fn push_go_subtests(body: Node<'_>, parent: &str, out: &mut SpanBuilder<'_>) {
    let src = out.source();
    let mut stack = vec![(body, std::rc::Rc::<str>::from(parent))];
    while let Some((node, parent)) = stack.pop() {
        if let Some((name, func)) = go_subtest(node, src) {
            let qualified = format!("{parent}::{name}");
            out.push_decl(
                DeclSpec::new(node, DeclKind::Function, &name)
                    .qualified(qualified.clone())
                    .test(true),
            );
            if let Some(inner) = func.child_by_field_name("body") {
                stack.push((inner, qualified.into()));
            }
            continue;
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        stack.extend(children.into_iter().rev().map(|n| (n, parent.clone())));
    }
}

/// The subtest name and function of a `x.Run("name", func(...) {...})` call.
fn go_subtest<'a>(call: Node<'a>, src: &[u8]) -> Option<(String, Node<'a>)> {
    if call.kind() != "call_expression" {
        return None;
    }
    let function = call.child_by_field_name("function")?;
    if function.kind() != "selector_expression"
        || function.child_by_field_name("field")?.utf8_text(src).ok()? != "Run"
    {
        return None;
    }
    let arguments = call.child_by_field_name("arguments")?;
    let literal = arguments.named_child(0)?;
    let func = arguments
        .named_child(1)
        .filter(|n| n.kind() == "func_literal")?;
    if !matches!(
        literal.kind(),
        "interpreted_string_literal" | "raw_string_literal"
    ) {
        return None;
    }
    let name = unquote_go_string(literal.utf8_text(src).ok()?)?.replace(char::is_whitespace, "_");
    (!name.is_empty() && !name.contains("::")).then_some((name, func))
}

fn is_go_top_level(node: Node<'_>) -> bool {
    let mut cur = node.parent();
    while let Some(parent) = cur {
        match parent.kind() {
            "source_file" => return true,
            "type_declaration" | "const_declaration" | "var_declaration" | "var_spec_list"
            | "import_declaration" | "import_spec_list" => cur = parent.parent(),
            _ => return false,
        }
    }
    false
}

fn go_type_spec_kind(spec: Node<'_>) -> DeclKind {
    match spec.child_by_field_name("type").map(|t| t.kind()) {
        Some("struct_type") => DeclKind::Struct,
        Some("interface_type") => DeclKind::Interface,
        _ => DeclKind::TypeAlias,
    }
}

fn go_type_spec_signature(spec: Node<'_>, src: &[u8]) -> Option<String> {
    let end = spec
        .child_by_field_name("type")
        .and_then(|t| {
            let mut cursor = t.walk();
            t.children(&mut cursor)
                .find(|c| c.kind() == "field_declaration_list" || c.kind() == "{")
                .map(|c| c.start_byte())
        })
        .unwrap_or_else(|| spec.end_byte());
    let header = std::str::from_utf8(&src[spec.start_byte()..end]).ok()?;
    Some(format!("type {}", normalize_whitespace(header)))
}
