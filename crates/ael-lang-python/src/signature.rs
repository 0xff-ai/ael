//! Reads the stored header of a Python `def` into the call contract of the function.

use ael_ast::signature_compat::{Param, ParamKind, SignatureShape};
use tree_sitter::Node;

/// Parse `signature`, the stored header of a function without its trailing colon.
///
/// Returns `None` for anything that is not a plain `def` or `async def` header, such as a class
/// header or text the grammar rejects. A leading `self` or `cls` is left out because it is not
/// part of what a caller passes.
pub(crate) fn parse_signature_shape(signature: &str) -> Option<SignatureShape> {
    let source = format!("{signature}:\n    pass\n");
    let tree = ael_ast::parse_tree(&tree_sitter_python::LANGUAGE.into(), &source)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let function = root
        .named_child(0)
        .filter(|node| node.kind() == "function_definition")?;
    let parameters = function.child_by_field_name("parameters")?;

    let mut params: Vec<Param> = Vec::new();
    let mut after_star = false;
    let mut cursor = parameters.walk();
    for node in parameters.named_children(&mut cursor) {
        match node.kind() {
            "comment" => {}
            "positional_separator" => {
                for param in &mut params {
                    param.kind = ParamKind::PositionalOnly;
                }
            }
            "keyword_separator" => after_star = true,
            _ => {
                let param = parse_param(node, &source, after_star)?;
                after_star |= param.kind == ParamKind::VarPositional;
                params.push(param);
            }
        }
    }
    if params
        .first()
        .is_some_and(|param| is_receiver(param) && is_positional(param.kind))
    {
        params.remove(0);
    }

    Some(SignatureShape {
        is_async: function.child(0).is_some_and(|node| node.kind() == "async"),
        params,
        returns: function
            .child_by_field_name("return_type")
            .map(|node| node_text(node, &source)),
    })
}

fn parse_param(node: Node<'_>, source: &str, after_star: bool) -> Option<Param> {
    let (name_node, annotation, default) = match node.kind() {
        "identifier" | "list_splat_pattern" | "dictionary_splat_pattern" => (node, None, None),
        "typed_parameter" => (node.named_child(0)?, node.child_by_field_name("type"), None),
        "default_parameter" => (
            node.child_by_field_name("name")?,
            None,
            node.child_by_field_name("value"),
        ),
        "typed_default_parameter" => (
            node.child_by_field_name("name")?,
            node.child_by_field_name("type"),
            node.child_by_field_name("value"),
        ),
        _ => return None,
    };
    let (name, kind) = match name_node.kind() {
        "identifier" => (
            node_text(name_node, source),
            if after_star {
                ParamKind::KeywordOnly
            } else {
                ParamKind::PositionalOrKeyword
            },
        ),
        "list_splat_pattern" => (splat_name(name_node, source)?, ParamKind::VarPositional),
        "dictionary_splat_pattern" => (splat_name(name_node, source)?, ParamKind::VarKeyword),
        _ => return None,
    };
    Some(Param {
        name,
        kind,
        default: default.map(|node| node_text(node, source)),
        annotation: annotation.map(|node| node_text(node, source)),
    })
}

fn splat_name(node: Node<'_>, source: &str) -> Option<String> {
    let name = node.named_child(0)?;
    (name.kind() == "identifier").then(|| node_text(name, source))
}

fn node_text(node: Node<'_>, source: &str) -> String {
    source[node.byte_range()].to_owned()
}

fn is_receiver(param: &Param) -> bool {
    matches!(param.name.as_str(), "self" | "cls")
}

fn is_positional(kind: ParamKind) -> bool {
    matches!(
        kind,
        ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
    )
}
