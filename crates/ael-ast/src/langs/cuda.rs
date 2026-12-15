//! Experimental CUDA anchors. Only explicit execution-space specifiers count.
use crate::model::DeclKind;
use crate::query::{
    DeclSpec, SpanBuilder, brace_or_semi_signature, compile_query, has_child_text,
    path_is_test_or_bench, path_module_parts,
};
use crate::{ImportRef, ImportResolveCtx, LanguageId, LanguageSpec, SymbolSpan};
use std::{path::Path, sync::OnceLock};
use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

const SYMBOLS_SCM: &str = include_str!("../../queries/cuda/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Experimental CUDA function and label adapter for `.cu` and `.cuh` files.
#[derive(Debug, Default, Clone, Copy)]
pub struct CudaLang;

fn function_name(mut decl: Node<'_>) -> Option<Node<'_>> {
    while matches!(decl.kind(), "pointer_declarator" | "reference_declarator") {
        decl = decl
            .child_by_field_name("declarator")
            .or_else(|| decl.named_child(0))?;
    }
    if decl.kind() != "function_declarator" {
        return None;
    }
    let name = decl.child_by_field_name("declarator")?;
    matches!(
        name.kind(),
        "identifier"
            | "qualified_identifier"
            | "field_identifier"
            | "template_function"
            | "operator_name"
    )
    .then_some(name)
    .filter(|n| !n.is_missing() && !n.has_error())
}

// CUDA shares C++ namespace and type scopes. A block-level prototype does
// not introduce a file-level anchor. Anonymous namespaces have local linkage.
fn enclosing_scope<'a>(node: Node<'_>, src: &'a [u8]) -> Option<(Vec<&'a str>, bool)> {
    let mut scopes = Vec::new();
    let mut public = !has_child_text(node, src, "storage_class_specifier", |s| s == "static");
    let mut parent = node.parent();
    while let Some(p) = parent {
        match p.kind() {
            "compound_statement" => return None,
            "namespace_definition" | "struct_specifier" | "class_specifier" => {
                if let Some(name) = p.child_by_field_name("name") {
                    scopes.push(name.utf8_text(src).ok()?);
                } else {
                    public = false;
                }
            }
            _ => {}
        }
        parent = p.parent();
    }
    scopes.reverse();
    Some((scopes, public))
}

impl LanguageSpec for CudaLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::Cuda
    }

    fn ts_language(&self, _: &Path) -> Language {
        tree_sitter_cuda::LANGUAGE.into()
    }

    fn resolve_import(&self, _: &ImportResolveCtx<'_>, _: &ImportRef) -> Vec<String> {
        Vec::new()
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let query =
            QUERY.get_or_init(|| compile_query(&tree_sitter_cuda::LANGUAGE.into(), SYMBOLS_SCM));
        let is_test = path_is_test_or_bench(path);
        let bytes = source.as_bytes();
        let mut out = SpanBuilder::new(
            path,
            path_module_parts(path, self.extensions()).join("::"),
            source,
        );
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), bytes);
        while let Some(m) = matches.next() {
            let node = m.captures()[0].node;
            let mut walk = node.walk();
            // The grammar exposes these as anonymous modifiers or type qualifiers.
            if !node.children(&mut walk).any(|c| {
                matches!(c.kind(), "__device__" | "__global__")
                    || (c.kind() == "type_qualifier"
                        && matches!(c.utf8_text(bytes), Ok("__device__" | "__global__")))
            }) {
                continue;
            }
            let Some((scopes, public)) = enclosing_scope(node, bytes) else {
                continue;
            };
            for d in node.children_by_field_name("declarator", &mut walk) {
                let Some(name) = function_name(d).and_then(|n| n.utf8_text(bytes).ok()) else {
                    continue;
                };
                let qualified = scopes
                    .iter()
                    .copied()
                    .chain([name])
                    .collect::<Vec<_>>()
                    .join("::");
                out.push_decl(
                    DeclSpec::new(node, DeclKind::Function, name)
                        .qualified(qualified)
                        .public(public)
                        .test(is_test)
                        .definition(node.kind() == "function_definition")
                        .signature(brace_or_semi_signature(
                            node,
                            bytes,
                            node.child_by_field_name("body"),
                        )),
                );
            }
        }
        out.finish()
    }
}
