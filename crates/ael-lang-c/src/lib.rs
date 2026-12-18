//! C (`*.c`, `*.h`) Tree-sitter query adapter and `#include` resolver.

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Node, Query, QueryCursor, StreamingIterator, Tree};

use ael_ast::core::{
    self, CoreLanguageConventions, ImportFlags, LanguageMeta, ParsedFile, ResolveCx,
};
use ael_ast::model::{
    DeclKind, ExternalImport, ImportDestination, ImportRef, ImportResolution, LanguageCapabilities,
    LanguageMaturity, LineSpan, MappingProvenance, RepoPath, SymbolSpan,
};
use ael_ast::paths::{dir_of, normalize_rel_path};
use ael_ast::query::{
    DeclSpec, SpanBuilder, brace_or_semi_signature, compile_query, has_child_text,
    normalize_whitespace, path_is_test_or_bench, path_module_parts,
};
use ael_ast::resolve::ResolutionOutcome;

pub const ID: core::LanguageId = core::LanguageId::new("c");

pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions::EMPTY,
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "C",
    code_fence_tag: "c",
    extensions: &["c", "h"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: false,
    accepts_source_roots: true,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Imports follow local `#include` chains through umbrella headers.",
        "Symbols have no namespace. Add `file = \"src/...\"` to an anchor to choose between duplicate names such as `main` or static helpers.",
        "An anchor on a C name picks the definition over prototypes, `extern` declarations and forward declarations.",
        "Do not list a component inside an umbrella header's include closure in `forbids`: every file that includes the header triggers `arch/forbidden-dep`. State those boundaries with a `Decision`, `effects.forbids` or `visibility = \"internal\"`, and keep `forbids` for isolated leaves, tools and external headers.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: false,
        has_transitive_includes: true,
        flat_namespace: true,
        precedent_requires_all_names: false,
    },
    maturity: LanguageMaturity::Stable,
};

impl core::Language for CLang {
    type FileData = Vec<Include>;
    type State = ();
    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn parse(&self, path: &RepoPath, bytes: &[u8]) -> ParsedFile<Self::FileData> {
        core::lower_tree(
            path,
            bytes,
            &META,
            &tree_sitter_c::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, _| extract(path, source, tree),
        )
    }

    fn resolve(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        let target = import.data::<Include>().unwrap();
        walk(cx, &span.file, target).into()
    }

    fn unresolved_source_root_hint(
        &self,
        cx: &ResolveCx<'_, Self>,
        ext: &core::ExternalImport,
    ) -> Option<ael_ast::model::SourceRootHint> {
        let suffix = format!("/{}", ext.specifier());
        cx.slot_files().find_map(|(file, _, _)| {
            let root = ael_ast::normalize_source_root(file.strip_suffix(&suffix)?).ok()?;
            (!cx.roots.contains(&root)).then(|| ael_ast::model::SourceRootHint {
                resolver: ID.as_str(),
                suggested_root: root.to_string(),
                candidate_file: file.to_owned(),
            })
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    path: String,
    local: bool,
    line: usize,
}

impl core::ImportData for Include {
    fn sort_key(&self) -> &str {
        if self.local { "local" } else { "system" }
    }
}

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.language(CLang);
}

const SYMBOLS_SCM: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_c::LANGUAGE.into(), SYMBOLS_SCM));

/// Tree-sitter language adapter for C sources and headers (`*.c`, `*.h`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CLang;

fn extract(path: &Path, source: &str, tree: &Tree) -> (Vec<SymbolSpan>, Vec<Include>) {
    let mut includes = Vec::new();
    let module = path_module_parts(path, &["c", "h"]).join("::");
    let mut out = SpanBuilder::new(
        ael_ast::core::Language::syntax(&CLang),
        path,
        module,
        source,
    );

    let is_header = path.extension().and_then(|e| e.to_str()) == Some("h");
    let path_is_test = path_is_test_or_bench(path);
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
        if tag != "include" && !is_c_top_level(node) {
            continue;
        }

        match tag {
            "function_def" => {
                if let Some(decl) = detail
                    && let Some(fn_decl) = declarator(decl, "function_declarator")
                    && let Some(name) = extract_c_ident(fn_decl, src, "identifier")
                {
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    push_c_function(&mut out, node, name, path_is_test, sig, true);
                }
            }
            "declaration" => {
                let sig = brace_or_semi_signature(node, src, None);
                let is_const = has_child_text(node, src, "type_qualifier", |t| t == "const");
                let is_extern =
                    has_child_text(node, src, "storage_class_specifier", |t| t == "extern");
                let mut dcur = node.walk();
                for decl in node.children_by_field_name("declarator", &mut dcur) {
                    if let Some(fn_decl) = declarator(decl, "function_declarator")
                        && let Some(name) = extract_c_ident(fn_decl, src, "identifier")
                    {
                        push_c_function(&mut out, node, name, path_is_test, sig.clone(), false);
                    } else if let Some(name) = extract_c_ident(decl, src, "identifier") {
                        let kind = if is_const {
                            DeclKind::Const
                        } else {
                            DeclKind::Static
                        };
                        out.push_decl(
                            DeclSpec::new(node, kind, name)
                                .public(!has_static_storage_class(node, src))
                                .definition(!is_extern)
                                .signature(sig.clone()),
                        );
                    }
                }
            }
            "struct" | "union" | "enum" => {
                if let Some(name) = detail.and_then(|n| n.utf8_text(src).ok()) {
                    let sig = brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    let kind = if tag == "enum" {
                        DeclKind::Enum
                    } else {
                        DeclKind::Struct
                    };
                    push_c_type(
                        &mut out,
                        DeclSpec::new(node, kind, name)
                            .public(is_header)
                            .signature(sig),
                    );
                }
            }
            "typedef" => {
                let sig = c_typedef_signature(node, src);
                let is_forward_typedef = node.child_by_field_name("type").is_some_and(|t| {
                    matches!(
                        t.kind(),
                        "struct_specifier" | "union_specifier" | "enum_specifier"
                    ) && t.child_by_field_name("body").is_none()
                });
                let mut dcur = node.walk();
                for decl in node.children_by_field_name("declarator", &mut dcur) {
                    if let Some(name) = extract_c_ident(decl, src, "type_identifier") {
                        push_c_type(
                            &mut out,
                            DeclSpec::new(node, DeclKind::TypeAlias, name)
                                .public(is_header)
                                .definition(!is_forward_typedef)
                                .signature(sig.clone()),
                        );
                    }
                }
            }
            "macro_const" => {
                if let Some(name) = detail.and_then(|n| n.utf8_text(src).ok()) {
                    let sig = node.utf8_text(src).ok().map(normalize_whitespace);
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Const, name)
                            .public(is_header)
                            .signature(sig),
                    );
                }
            }
            "include" => {
                if let Some(path) = detail
                    && let Some((display, header)) =
                        include(path, src, node.start_position().row + 1)
                {
                    let mut flags = ImportFlags::TRANSITIVE_INCLUDE;
                    if header.local {
                        flags = flags.union(ImportFlags::RELATIVE);
                    }
                    let import = ImportRef::simple(ID, header.path.as_str())
                        .with_flags(flags)
                        .with_data(header.clone());
                    includes.push(header);
                    out.push_import(node, display, import);
                }
            }
            _ => {}
        }
    }

    (out.finish(), includes)
}

fn walk(index: &ResolveCx<'_, CLang>, from: &str, header: &Include) -> ImportResolution {
    let mut resolution = ImportResolution::default();
    let first = match resolve_header(index, from, header, &mut resolution.mappings) {
        Some(ImportDestination::File(file)) => file,
        Some(external) => {
            resolution.add(external, None);
            return resolution;
        }
        None => return resolution,
    };

    // Breadth-first traversal retains the first source-order hop among equally short routes.
    let mut visited = BTreeSet::from([from.to_owned(), first.clone()]);
    let mut external = BTreeSet::new();
    let mut pending = VecDeque::from([(first, None::<ael_ast::ReexportHop>)]);
    while let Some((file, hop)) = pending.pop_front() {
        let mut forwards = false;
        for include in index.file_data(&file).unwrap() {
            let first_hop = || {
                hop.clone()
                    .unwrap_or_else(|| ael_ast::ReexportHop::new(file.clone(), include.line))
            };
            match resolve_header(index, &file, include, &mut resolution.mappings) {
                Some(ImportDestination::File(next)) => {
                    forwards = true;
                    if visited.insert(next.clone()) {
                        pending.push_back((next, Some(first_hop())));
                    }
                }
                Some(ImportDestination::External(import)) if external.insert(import.clone()) => {
                    resolution.add(ImportDestination::External(import), Some(first_hop()));
                }
                _ => {}
            }
        }
        if index.files.contains_production(&file) || !forwards {
            resolution.add(ImportDestination::File(file), hop);
        }
    }
    resolution
}

fn resolve_header(
    index: &ResolveCx<'_, CLang>,
    from: &str,
    header: &Include,
    mappings: &mut BTreeSet<MappingProvenance>,
) -> Option<ImportDestination> {
    let path = &header.path;
    let first = header.local.then(|| dir_of(from));
    let defaults = header
        .local
        .then_some(["include", "src", "."])
        .into_iter()
        .flatten();
    if !path.is_empty() && !Path::new(path).is_absolute() {
        for (dir, configured) in index.search_roots(first, defaults) {
            let Some(file) = normalize_rel_path(dir, path) else {
                // A quoted path escaping the checkout at its origin is not a local request.
                if first == Some(dir) {
                    return None;
                }
                continue;
            };
            if index.has_slot_file(&file) {
                if let Some(root) = configured {
                    mappings.insert(MappingProvenance {
                        root: root.clone(),
                        import: external(path),
                    });
                }
                return Some(ImportDestination::File(file));
            }
        }
    }
    (!header.local).then(|| ImportDestination::External(external(path)))
}

fn is_c_top_level(node: Node<'_>) -> bool {
    !ael_ast::query::ancestors(node).any(|p| {
        matches!(
            p.kind(),
            "compound_statement"
                | "field_declaration_list"
                | "enumerator_list"
                | "parameter_list"
                | "for_statement"
        )
    })
}

fn push_c_function(
    out: &mut SpanBuilder<'_>,
    node: Node<'_>,
    name: &str,
    path_is_test: bool,
    signature: Option<String>,
    is_definition: bool,
) {
    let is_public = !has_static_storage_class(node, out.source());
    out.push_decl(
        DeclSpec::new(node, DeclKind::Function, name)
            .public(is_public)
            .test(name.starts_with("test_") || name.starts_with("bench_") || path_is_test)
            .definition(is_definition)
            .signature(signature),
    );
}

fn push_c_type(out: &mut SpanBuilder<'_>, info: DeclSpec<'_>) {
    let span = LineSpan::from_node(info.node);
    // Deduplicate `typedef struct Foo { ... } Foo;` producing two type spans on overlapping lines.
    if let Some(existing) = out.spans_mut().iter_mut().find(|s| {
        s.as_decl().is_some_and(|d| d.kind.is_type())
            && s.name == info.name
            && s.span.overlaps(span)
    }) {
        existing.span = existing.span.union(span);
        let replace = info.kind == DeclKind::TypeAlias || existing.signature().is_none();
        let decl = existing.as_decl_mut().unwrap();
        if decl.kind == DeclKind::TypeAlias {
            decl.kind = info.kind;
        }
        decl.is_definition |= info.is_definition;
        if replace && info.signature.is_some() {
            decl.replace_header(info.signature);
        }
    } else {
        out.push_decl(info);
    }
}

// Declarator wrappers can nest arbitrarily deep. Visit the declarator before
// its children, excluding attributes and parameter names.
fn declarator<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if node.kind() == kind {
            return Some(node);
        }
        match node.kind() {
            "function_declarator" => stack.extend(node.child_by_field_name("declarator")),
            "pointer_declarator"
            | "parenthesized_declarator"
            | "attributed_declarator"
            | "array_declarator"
            | "init_declarator" => {
                if let Some(inner) = node.child_by_field_name("declarator") {
                    stack.push(inner);
                } else {
                    let start = stack.len();
                    stack.extend(node.named_children(&mut node.walk()).filter(|child| {
                        !matches!(
                            child.kind(),
                            "attribute_declaration"
                                | "attribute_specifier"
                                | "ms_call_modifier"
                                | "comment"
                        )
                    }));
                    stack[start..].reverse();
                }
            }
            _ => {}
        }
    }
    None
}

fn extract_c_ident<'a>(node: Node<'_>, src: &'a [u8], kind: &str) -> Option<&'a str> {
    declarator(node, kind)?.utf8_text(src).ok()
}

fn has_static_storage_class(node: Node<'_>, src: &[u8]) -> bool {
    has_child_text(node, src, "storage_class_specifier", |t| t == "static")
}

fn c_typedef_signature(node: Node<'_>, src: &[u8]) -> Option<String> {
    let end = node
        .child_count()
        .checked_sub(1)
        .and_then(|idx| node.child(idx))
        .filter(|child| child.kind() == ";")
        .map_or(node.end_byte(), |semi| semi.start_byte());
    if let Some(body) = node
        .child_by_field_name("type")
        .and_then(|ty| ty.child_by_field_name("body"))
        .filter(|body| body.start_byte() >= node.start_byte() && body.end_byte() <= end)
    {
        let prefix = std::str::from_utf8(&src[node.start_byte()..body.start_byte()]).ok()?;
        let suffix = std::str::from_utf8(&src[body.end_byte()..end]).ok()?;
        return Some(normalize_whitespace(&format!("{prefix} {suffix}")));
    }
    let header = std::str::from_utf8(&src[node.start_byte()..end]).ok()?;
    Some(normalize_whitespace(header))
}

fn include(node: Node<'_>, src: &[u8], line: usize) -> Option<(String, Include)> {
    let text = node.utf8_text(src).ok()?.trim();
    let (open, close) = match node.kind() {
        "string_literal" => ('"', '"'),
        "system_lib_string" => ('<', '>'),
        _ => return None,
    };
    let local = open == '"';
    let path = text
        .strip_prefix(open)
        .and_then(|s| s.strip_suffix(close))
        .unwrap_or(text)
        .replace('\\', "/");
    let display = if local { path.clone() } else { text.to_owned() };
    Some((display, Include { path, local, line }))
}

fn external(path: &str) -> ExternalImport {
    ael_ast::core::ExternalImport::new(ID, path, |ext, name| {
        name.strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .unwrap_or(name)
            == ext.specifier()
    })
}
