//! C (`*.c`, `*.h`) Tree-sitter query adapter and `#include` resolver.

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::{ImportResolveCtx, SymbolIndex};
use crate::langs::LanguageSpec;
use crate::model::{
    CHeader, DeclKind, ExternalImport, ImportDestination, ImportRef, ImportResolution, LanguageId,
    LineSpan, ResolvedImportTarget, SymbolSpan,
};
use crate::paths::{dir_of, normalize_rel_path};
use crate::query::{
    DeclSpec, SpanBuilder, brace_or_semi_signature, compile_query, has_child_text,
    normalize_whitespace, path_is_test_or_bench, path_module_parts,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/c/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for C sources and headers (`*.c`, `*.h`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CLang;

impl CLang {
    fn query(&self) -> &'static Query {
        QUERY.get_or_init(|| compile_query(&tree_sitter_c::LANGUAGE.into(), SYMBOLS_SCM))
    }
}

impl LanguageSpec for CLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::C
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_c::LANGUAGE.into()
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let module = path_module_parts(path, &["c", "h"]).join("::");
        let mut out = SpanBuilder::new(path, module, source);

        let is_header = path.extension().and_then(|e| e.to_str()) == Some("h");
        let path_is_test = path_is_test_or_bench(path);
        let query = self.query();
        let src = source.as_bytes();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);

        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;
            let mut declarator_node: Option<Node<'_>> = None;
            let mut path_node: Option<Node<'_>> = None;

            for cap in m.captures() {
                let cap_name = query.capture_names()[cap.index as usize];
                match cap_name {
                    "name" => name_node = Some(cap.node),
                    "declarator" => declarator_node = Some(cap.node),
                    "path" => path_node = Some(cap.node),
                    other => item_node = Some((other, cap.node)),
                }
            }

            let Some((tag, node)) = item_node else {
                continue;
            };
            if !is_c_top_level(node) {
                continue;
            }

            match tag {
                "function_def" => {
                    if let Some(decl) = declarator_node
                        && let Some(fn_decl) = find_c_function_declarator(decl)
                        && let Some(name) = extract_c_ident(fn_decl, src, "identifier")
                    {
                        let sig =
                            brace_or_semi_signature(node, src, node.child_by_field_name("body"));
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
                        if let Some(fn_decl) = find_c_function_declarator(decl)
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
                "struct" | "union" => {
                    if let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) {
                        let sig =
                            brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                        push_c_type(
                            &mut out,
                            node,
                            CTypeDecl {
                                name,
                                kind: DeclKind::Struct,
                                is_header,
                                signature: sig,
                                prefer_signature: false,
                                is_definition: true,
                            },
                        );
                    }
                }
                "enum" => {
                    if let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) {
                        let sig =
                            brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                        push_c_type(
                            &mut out,
                            node,
                            CTypeDecl {
                                name,
                                kind: DeclKind::Enum,
                                is_header,
                                signature: sig,
                                prefer_signature: false,
                                is_definition: true,
                            },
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
                                node,
                                CTypeDecl {
                                    name,
                                    kind: DeclKind::TypeAlias,
                                    is_header,
                                    signature: sig.clone(),
                                    prefer_signature: true,
                                    is_definition: !is_forward_typedef,
                                },
                            );
                        }
                    }
                }
                "macro_const" => {
                    if let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) {
                        let sig = node.utf8_text(src).ok().map(normalize_whitespace);
                        out.push_decl(
                            DeclSpec::new(node, DeclKind::Const, name)
                                .public(is_header)
                                .signature(sig),
                        );
                    }
                }
                "include" => {
                    if let Some(pnode) = path_node
                        && let Some((display, import_ref)) = c_include_ref(pnode, src)
                    {
                        out.push_import(node, display, import_ref);
                    }
                }
                _ => {}
            }
        }

        out.finish()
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
        let ImportRef::CHeader(header) = import else {
            return Vec::new();
        };
        resolve_includes(ctx, header).files
    }
}

pub(crate) fn resolve_includes(ctx: &ImportResolveCtx<'_>, header: &CHeader) -> ImportResolution {
    let mut resolution = ImportResolution::default();
    let path = match header {
        CHeader::System { path } => {
            resolution.add(
                ImportDestination::External(ExternalImport::CHeader(path.clone())),
                None,
            );
            return resolution;
        }
        CHeader::Local { path } => path,
    };
    let Some(first) = resolve_local_include(ctx.index, ctx.from_file, path) else {
        return resolution;
    };

    // Breadth-first traversal retains the first source-order hop among equally short routes.
    let mut visited = BTreeSet::from([ctx.from_file.to_owned(), first.clone()]);
    let mut external = BTreeSet::new();
    let mut pending = VecDeque::from([(first, None)]);
    while let Some((file, hop)) = pending.pop_front() {
        let mut forwards = false;
        for include in &ctx.index.c_includes[&file] {
            let first_hop = || hop.clone().unwrap_or_else(|| (file.clone(), include.line));
            match &include.header {
                CHeader::Local { path } => {
                    let Some(next) = resolve_local_include(ctx.index, &file, path) else {
                        continue;
                    };
                    forwards = true;
                    if visited.insert(next.clone()) {
                        pending.push_back((next, Some(first_hop())));
                    }
                }
                CHeader::System { path } if external.insert(path) => {
                    resolution.add(
                        ImportDestination::External(ExternalImport::CHeader(path.clone())),
                        Some(first_hop()),
                    );
                }
                CHeader::System { .. } => {}
            }
        }
        if ctx.index.contains_file(&file) || !forwards {
            resolution.add(ImportDestination::File(file), hop);
        }
    }
    resolution
}

#[derive(Debug, Clone)]
pub(crate) struct Include {
    header: CHeader,
    line: usize,
}

pub(crate) fn includes(spans: &[SymbolSpan]) -> Vec<Include> {
    spans
        .iter()
        .filter_map(|span| {
            let ImportRef::CHeader(header) = span.import_ref()? else {
                return None;
            };
            Some(Include {
                header: header.clone(),
                line: span.start_line(),
            })
        })
        .collect()
}

fn resolve_local_include(index: &SymbolIndex, from: &str, path: &str) -> Option<String> {
    if path.is_empty() || Path::new(path).is_absolute() {
        return None;
    }
    let local = normalize_rel_path(dir_of(from), path)?;
    std::iter::once(local)
        .chain(
            ["include", "src", "."]
                .into_iter()
                .filter_map(|root| normalize_rel_path(root, path)),
        )
        .find(|file| index.c_includes.contains_key(file))
}

fn is_c_top_level(node: Node<'_>) -> bool {
    let mut cur = node.parent();
    while let Some(parent) = cur {
        if matches!(
            parent.kind(),
            "compound_statement"
                | "field_declaration_list"
                | "enumerator_list"
                | "parameter_list"
                | "for_statement"
        ) {
            return false;
        }
        cur = parent.parent();
    }
    true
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

struct CTypeDecl<'a> {
    name: &'a str,
    kind: DeclKind,
    is_header: bool,
    signature: Option<String>,
    prefer_signature: bool,
    is_definition: bool,
}

fn push_c_type(out: &mut SpanBuilder<'_>, node: Node<'_>, info: CTypeDecl<'_>) {
    let span = LineSpan::from_node(node);
    // Deduplicate `typedef struct Foo { ... } Foo;` producing two type spans on overlapping lines.
    if let Some(existing) = out.spans_mut().iter_mut().find(|s| {
        s.as_decl().is_some_and(|d| d.kind.is_type())
            && s.name == info.name
            && s.span.overlaps(span)
    }) {
        existing.span = existing.span.union(span);
        if let Some(decl) = existing.as_decl_mut() {
            if decl.kind == DeclKind::TypeAlias && info.kind != DeclKind::TypeAlias {
                decl.kind = info.kind;
            }
            if info.is_definition {
                decl.is_definition = true;
            }
            if (info.prefer_signature || decl.signature.is_none()) && info.signature.is_some() {
                decl.signature = info.signature;
            }
        }
        return;
    }
    out.push_decl(
        DeclSpec::new(node, info.kind, info.name)
            .public(info.is_header)
            .definition(info.is_definition)
            .signature(info.signature),
    );
}

fn is_c_declarator_wrapper(kind: &str) -> bool {
    matches!(
        kind,
        "pointer_declarator"
            | "parenthesized_declarator"
            | "attributed_declarator"
            | "array_declarator"
            | "init_declarator"
    )
}

fn c_inner_declarators(node: Node<'_>) -> Vec<Node<'_>> {
    if let Some(inner) = node.child_by_field_name("declarator") {
        return vec![inner];
    }
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| {
            !matches!(
                child.kind(),
                "attribute_declaration" | "attribute_specifier" | "ms_call_modifier" | "comment"
            )
        })
        .collect()
}

fn find_c_function_declarator(node: Node<'_>) -> Option<Node<'_>> {
    // Iterative: declarator wrappers (`(((int (*f)(void)))))`) nest arbitrarily deep.
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if node.kind() == "function_declarator" {
            return Some(node);
        }
        if is_c_declarator_wrapper(node.kind()) {
            stack.extend(c_inner_declarators(node).into_iter().rev());
        }
    }
    None
}

fn extract_c_ident<'a>(node: Node<'_>, src: &'a [u8], leaf_kind: &str) -> Option<&'a str> {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if node.kind() == leaf_kind {
            return node.utf8_text(src).ok();
        }
        match node.kind() {
            "function_declarator" => {
                stack.extend(node.child_by_field_name("declarator"));
            }
            kind if is_c_declarator_wrapper(kind) => {
                stack.extend(c_inner_declarators(node).into_iter().rev());
            }
            _ => {}
        }
    }
    None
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

fn c_include_ref(node: Node<'_>, src: &[u8]) -> Option<(String, ImportRef)> {
    let text = node.utf8_text(src).ok()?.trim();
    match node.kind() {
        "string_literal" => {
            let path = text
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(text)
                .to_string();
            Some((path.clone(), ImportRef::CHeader(CHeader::Local { path })))
        }
        "system_lib_string" => {
            let path = text
                .strip_prefix('<')
                .and_then(|s| s.strip_suffix('>'))
                .unwrap_or(text)
                .to_string();
            Some((
                text.to_string(),
                ImportRef::CHeader(CHeader::System { path }),
            ))
        }
        _ => None,
    }
}
