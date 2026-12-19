//! Experimental CUDA anchors. Only explicit execution-space specifiers count.

use ael_ast::{
    RepoPath,
    core::{self, CoreLanguageConventions, LanguageMeta},
    model::{LanguageCapabilities, LanguageMaturity},
};

use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Node, Query, Tree};

use ael_ast::model::{DeclKind, SymbolSpan};
use ael_ast::query::{
    DeclSpec, NodeExt, SpanBuilder, compile_query, declarator_signature, path_is_test_or_bench,
    path_module_parts, qualify,
};

pub const ID: core::LanguageId = core::LanguageId::new("cuda");
pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions::EMPTY,
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "CUDA",
    code_fence_tag: "cuda",
    extensions: &["cu", "cuh"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: false,
    accepts_source_roots: false,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:cuda\"]` under `[ael]` in `.ael/kcl.mod` to enable CUDA.",
        "Anchor explicit `__global__` and `__device__` functions and comment labels. AEL does not expand macros or resolve CUDA includes.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: false,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
    },
    maturity: LanguageMaturity::Experimental,
};

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.language(CudaLang);
}

const SYMBOLS: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_cuda::LANGUAGE.into(), SYMBOLS));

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

struct EnclosingScope {
    prefix: String,
    public: bool,
}

// CUDA shares C++ namespace and type scopes. A block-level prototype does
// not introduce a file-level anchor. Anonymous namespaces have local linkage.
fn enclosing_scope(node: Node<'_>, src: &[u8]) -> Option<EnclosingScope> {
    let mut scopes = Vec::new();
    let mut public = true;
    let mut member = false;
    let mut child = node;
    while let Some(parent) = child.parent() {
        match parent.kind() {
            "compound_statement" => return None,
            "field_declaration_list" => {
                member = true;
                let access =
                    std::iter::successors(child.prev_named_sibling(), Node::prev_named_sibling)
                        .find(|n| n.kind() == "access_specifier");
                public &= match access {
                    Some(spec) => spec.child(0)?.kind() == "public",
                    None => parent.parent()?.kind() == "struct_specifier",
                };
            }
            "namespace_definition" | "struct_specifier" | "class_specifier" => {
                if let Some(name) = parent.child_by_field_name("name") {
                    scopes.push(name.utf8_text(src).ok()?);
                } else {
                    public = false;
                }
            }
            _ => {}
        }
        child = parent;
    }
    if !member && node.has_child_eq(src, "storage_class_specifier", "static") {
        public = false;
    }
    scopes.reverse();
    Some(EnclosingScope {
        prefix: scopes.join("::"),
        public,
    })
}

impl CudaLang {
    fn extract_symbols_from_tree(
        self,
        path: &Path,
        source: &str,
        tree: &Tree,
        syntax: &'static core::SyntaxRules,
    ) -> Vec<SymbolSpan> {
        let is_test = path_is_test_or_bench(path);
        let bytes = source.as_bytes();
        let mut out = SpanBuilder::new(
            syntax,
            path,
            path_module_parts(path, META.extensions).join("::"),
            source,
        );
        tree.root_node()
            .for_each_match(&QUERY, bytes, |_, captures| {
                let node = captures[0].node;
                // The grammar exposes these as anonymous modifiers or type qualifiers.
                if !node.child_iter().any(|c| {
                    matches!(c.kind(), "__device__" | "__global__")
                        || (c.kind() == "type_qualifier"
                            && matches!(c.utf8_text(bytes), Ok("__device__" | "__global__")))
                }) {
                    return;
                }
                let Some(scope) = enclosing_scope(node, bytes) else {
                    return;
                };
                for d in node.field_children("declarator") {
                    let Some(name) = function_name(d).map(|n| n.text(source)) else {
                        continue;
                    };
                    let header = node
                        .parent()
                        .filter(|n| n.kind() == "template_declaration")
                        .unwrap_or(node);
                    let signature = if node.kind() == "function_definition" {
                        header.brace_or_semi_signature(bytes, node.body())
                    } else {
                        let first = node.child_by_field_name("declarator").unwrap();
                        Some(declarator_signature(source, header, first, d))
                    };
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Function, name)
                            .qualified(qualify(&scope.prefix, name))
                            .public(scope.public)
                            .test(is_test)
                            .definition(node.kind() == "function_definition")
                            .signature(signature),
                    );
                }
            });
        out.finish()
    }
}

impl core::Language for CudaLang {
    type FileData = ();
    type State = ();

    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn parse(&self, file: &RepoPath, bytes: &[u8]) -> core::ParsedFile<Self::FileData> {
        core::lower_tree(
            file,
            bytes,
            &META,
            &tree_sitter_cuda::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, syntax, _| {
                (
                    self.extract_symbols_from_tree(path, source, tree, syntax),
                    (),
                )
            },
        )
    }
}
