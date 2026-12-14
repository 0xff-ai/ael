//! On-demand syntax inspection, independent of symbol indexing.

use std::path::Path;

use tree_sitter::{Node, QueryCursor, StreamingIterator};

use crate::{LanguageId, language_for_path, parse_tree, query::compile_query};

/// A named field and its type spelling, borrowed from the declaration.
#[derive(Debug, PartialEq, Eq)]
pub struct FieldInfo<'a> {
    pub name: &'a str,
    pub ty: &'a str,
}

/// Direct, explicitly typed fields in declaration order for a file-unique short name.
/// Supports named Rust structs and TypeScript interfaces and object literal aliases.
/// Returns `None` on ambiguity, malformed declarations or unsupported shapes.
/// Inheritance, macro expansion and serialization behavior are outside this syntax view.
#[must_use]
pub fn extract_type_fields<'a>(
    path: &Path,
    source: &'a str,
    name: &str,
) -> Option<Vec<FieldInfo<'a>>> {
    let spec = language_for_path(path)?;
    let pattern = match spec.language_id() {
        LanguageId::Rust => "(struct_item) @decl",
        LanguageId::TypeScript => "[(interface_declaration) (type_alias_declaration)] @decl",
        _ => return None,
    };
    let language = spec.ts_language(path);
    let tree = parse_tree(&language, source)?;
    let query = compile_query(&language, pattern);
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&query, tree.root_node(), source.as_bytes());
    let mut declaration = None;
    while let Some(m) = matches.next() {
        let node = m.captures()[0].node;
        let ident = node.child_by_field_name("name")?;
        if source.get(ident.byte_range())? == name {
            if node.has_error() || declaration.is_some() {
                return None;
            }
            declaration = Some(node);
        }
    }
    let node = declaration?;
    let body = node.child_by_field_name(if node.kind() == "type_alias_declaration" {
        "value"
    } else {
        "body"
    })?;
    if !matches!(
        body.kind(),
        "field_declaration_list" | "interface_body" | "object_type"
    ) {
        return None;
    }
    body.named_children(&mut body.walk())
        .filter(|child| matches!(child.kind(), "field_declaration" | "property_signature"))
        .map(|child| field(child, source))
        .collect()
}

fn field<'a>(node: Node<'_>, source: &'a str) -> Option<FieldInfo<'a>> {
    let name = node.child_by_field_name("name")?;
    let mut ty = node.child_by_field_name("type")?;
    if ty.kind() == "type_annotation" {
        ty = ty.named_children(&mut ty.walk()).find(|n| !n.is_extra())?;
    }
    Some(FieldInfo {
        name: source.get(name.byte_range())?,
        ty: source.get(ty.byte_range())?,
    })
}
