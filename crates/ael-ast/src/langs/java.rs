//! Java declarations and explicit imports, independent of source-root layout.

use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::ImportResolveCtx;
use crate::langs::LanguageSpec;
use crate::langs::jvm::Target;
use crate::model::{DeclKind, ImportRef, LanguageId, SymbolSpan};
use crate::query::{DeclSpec, SpanBuilder, compile_query, node_header_before};

static QUERY: LazyLock<Query> = LazyLock::new(|| {
    compile_query(
        &tree_sitter_java::LANGUAGE.into(),
        include_str!("../../queries/java/symbols.scm"),
    )
});

#[derive(Debug, Default, Clone, Copy)]
pub struct JavaLang;

impl LanguageSpec for JavaLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::Java
    }

    fn ts_language(&self, _: &Path) -> Language {
        tree_sitter_java::LANGUAGE.into()
    }

    fn comment_node_kinds(&self) -> &'static [&'static str] {
        &["line_comment", "block_comment"]
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let root = tree.root_node();
        let package = root
            .named_children(&mut root.walk())
            .find(|n| n.kind() == "package_declaration")
            .and_then(|n| dotted_name(n, source))
            .unwrap_or_default();
        let mut out = SpanBuilder::new(path, canonical(&package), source);
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&QUERY, root, source.as_bytes());
        while let Some(m) = matches.next() {
            let capture = m.captures()[0];
            let node = capture.node;
            let kind = match QUERY.capture_names()[capture.index as usize] {
                "import" => {
                    if let Some(mut path) = dotted_name(node, source) {
                        if has_child(node, "asterisk") {
                            path.push_str(".*");
                        }
                        out.push_import(
                            node,
                            path.clone(),
                            ImportRef::Java {
                                path,
                                is_static: has_child(node, "static"),
                            },
                        );
                    }
                    continue;
                }
                "class" => DeclKind::Class,
                "interface" => DeclKind::Interface,
                "enum" => DeclKind::Enum,
                "method" => DeclKind::Method,
                "field"
                    if node.kind() == "constant_declaration"
                        || (modifier(node, "static") && modifier(node, "final")) =>
                {
                    DeclKind::Const
                }
                "field" => continue,
                _ => unreachable!("bundled Java query"),
            };
            let Some((prefix, public)) = enclosing_types(node, source) else {
                continue;
            };
            let mut declare = |item, name: &str, signature| {
                out.push_decl(
                    DeclSpec::new(item, kind, name)
                        .qualified(format!("{prefix}{name}"))
                        .public(public)
                        .signature(signature),
                );
            };
            let header = |field| {
                node_header_before(node, source.as_bytes(), node.child_by_field_name(field))
            };
            if kind == DeclKind::Const {
                let header = header("declarator");
                for field in node.children_by_field_name("declarator", &mut node.walk()) {
                    if let Some(name) = name_of(field, source) {
                        let signature = header.as_ref().map(|h| format!("{h} {name}"));
                        declare(field, name, signature);
                    }
                }
            } else if let Some(name) = name_of(node, source) {
                declare(node, name, header("body"));
            }
        }
        out.finish()
    }

    fn resolve_import(&self, ctx: &ImportResolveCtx<'_>, import: &ImportRef) -> Vec<String> {
        let ImportRef::Java { path, is_static } = import else {
            return Vec::new();
        };
        let target = match (*is_static, path.rsplit_once('.')) {
            (true, Some((owner, _))) => Target::Type(canonical(owner)),
            (true, None) => return Vec::new(),
            (false, Some((package, "*"))) => Target::Package(canonical(package)),
            (false, _) => Target::Type(canonical(path)),
        };
        ctx.index.jvm.resolve(ctx.from_file, target)
    }
}

fn canonical(name: &str) -> String {
    name.replace('.', "::")
}

fn name_of<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let name = node.child_by_field_name("name")?;
    (!name.is_missing()).then(|| &source[name.byte_range()])
}

fn has_child(node: Node<'_>, kind: &str) -> bool {
    node.children(&mut node.walk())
        .any(|child| child.kind() == kind)
}

fn modifier(node: Node<'_>, kind: &str) -> bool {
    node.named_child(0)
        .is_some_and(|n| n.kind() == "modifiers" && has_child(n, kind))
}

// Only the direct name belongs to the package/import, excluding package annotations.
fn dotted_name(node: Node<'_>, source: &str) -> Option<String> {
    let mut name = node
        .named_children(&mut node.walk())
        .find(|n| matches!(n.kind(), "identifier" | "scoped_identifier"))?;
    let mut parts = Vec::new();
    while name.kind() == "scoped_identifier" {
        parts.push(name_of(name, source)?);
        name = name.child_by_field_name("scope")?;
    }
    parts.push(&source[name.byte_range()]);
    parts.reverse();
    Some(parts.join("."))
}

// Only named type bodies may intervene between a member and the compilation unit.
// This excludes local declarations, anonymous classes and enum constant bodies.
fn enclosing_types(mut node: Node<'_>, source: &str) -> Option<(String, bool)> {
    let mut names = Vec::new();
    let mut public = true;
    loop {
        let mut parent = node.parent()?;
        if parent.kind() == "enum_body_declarations" {
            parent = parent.parent()?;
        }
        let implicit = matches!(parent.kind(), "interface_body" | "annotation_type_body");
        public &= modifier(node, "public") || (implicit && !modifier(node, "private"));
        match parent.kind() {
            "program" => break,
            "class_body" | "interface_body" | "annotation_type_body" | "enum_body" => {
                node = parent.parent()?;
                if node.kind() == "enum_constant" {
                    return None;
                }
                names.push(name_of(node, source)?);
            }
            _ => return None,
        }
    }
    names.reverse();
    names.push("");
    Some((names.join("::"), public))
}
