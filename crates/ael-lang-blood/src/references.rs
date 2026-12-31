use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

use ael_ast::core::ImportData;
use ael_ast::paths::nearest_ancestor;
use ael_ast::query::{NodeExt, SpanBuilder, qualify};
use ael_ast::resolve::{LookupMode, ResolutionOutcome};
use ael_ast::{
    ByteSpan, ExternalImport, ImportDestination, ImportFlags, ImportRef, ImportResolution,
    ResolveCx, Role, SymbolKind, SymbolSpan,
};
use tree_sitter::{Node, Tree};

use super::manifest::{BloodModel, within};
use super::{BloodLang, ID, TypeLink, grouping, identifier, identifiers, is_call, ungroup};

#[derive(Debug)]
struct BindingNamespace(String);

impl ImportData for BindingNamespace {
    fn sort_key(&self) -> &str {
        &self.0
    }
}

// Blood catches the whole operator chain. The grammar attaches the handler to its last operand.
fn before_catch(mut tail: Node<'_>) -> Option<usize> {
    // Follow operators only: a trailing closure can end with its own catch.
    while tail.kind() != "catch_expr" {
        tail = match tail.kind() {
            "binary_expr" if !tail.has_child_kind("??") => tail.child_by_field_name("right")?,
            "unary_expr" => tail.first_named()?,
            "try_result_expr" => tail.child_by_field_name("operand")?,
            _ => return None,
        };
    }
    while tail.kind() == "catch_expr" {
        tail = tail.child_by_field_name("value")?;
    }
    Some(tail.end_byte())
}

// A positive `is` exports to && and the true branch. Only a directly negated `is` exports to ||.
fn condition_scope(mut node: Node<'_>) -> (usize, Option<Range<usize>>) {
    let mut negated = false;
    let mut chained = false;
    while let Some(parent) = node.parent() {
        if node.kind() == "binary_expr"
            && let Some(end) = before_catch(node)
        {
            return (end, None);
        }
        match parent.kind() {
            _ if grouping(parent) => {}
            "statement" => {}
            "block"
                if !parent.has_child_kind("=>")
                    && parent.named_child_iter().filter(|n| !n.is_extra()).count() == 1 => {}
            "unary_expr" if !chained && !negated && parent.has_child_kind("!") => negated = true,
            "binary_expr" if parent.has_child_kind(if negated { "||" } else { "&&" }) => {
                chained = true;
            }
            "if_expr" | "while_expr"
                if !negated && parent.child_by_field_name("condition") == Some(node) =>
            {
                if let Some(body) = parent.child_by_field_name("then").or_else(|| parent.body()) {
                    return (body.end_byte(), None);
                }
                break;
            }
            "comprehension" if !negated && parent.child_by_field_name("filter") == Some(node) => {
                let item = parent
                    .child_by_field_name("pattern")
                    .map(|p| parent.start_byte()..p.start_byte());
                return (node.end_byte(), item);
            }
            _ => break,
        }
        node = parent;
    }
    (node.end_byte(), None)
}

// A template has its own binders; a splice evaluates back in the generator.
fn quote_scope(node: Node<'_>) -> Option<usize> {
    node.ancestors()
        .take_while(|n| n.kind() != "dollar_hole")
        .find(|n| n.kind() == "quote_expr")
        .map(|n| n.start_byte())
}

// Comparisons and catch apply to the entire is test, even after the last alternative.
fn pattern_bytes(mut pattern: Node<'_>) -> Range<usize> {
    let start = pattern.start_byte();
    while pattern.kind() == "binary_expr"
        && let Some(next) = pattern.child_by_field_name(if pattern.has_child_kind("|") {
            "right"
        } else {
            "left"
        })
    {
        pattern = next;
    }
    start..before_catch(pattern).unwrap_or_else(|| pattern.end_byte())
}

pub(super) fn in_pattern(node: Node<'_>) -> bool {
    node.ancestors().any(|parent| {
        let field = if parent.kind() == "binary_expr" && parent.has_child_kind("is") {
            "right"
        } else {
            "pattern"
        };
        parent
            .child_by_field_name(field)
            .is_some_and(|pat| pattern_bytes(pat).contains(&node.start_byte()))
    })
}

fn bind_pattern<'s>(
    node: Node<'_>,
    pattern: Node<'_>,
    src: &'s str,
    locals: &mut Vec<(&'s str, Range<usize>, Option<usize>)>,
    item_paths: &mut BTreeSet<usize>,
) {
    let quote = quote_scope(node);
    let mut extra = node.child_by_field_name("filter").map(|n| n.byte_range());
    let scope = match node.kind() {
        "let_statement" => {
            let block = node
                .ancestors()
                .find(|n| n.kind() == "block")
                .unwrap_or(node);
            node.end_byte()..block.end_byte()
        }
        "for_expr" => node.body().unwrap_or(node).byte_range(),
        "comprehension" => node.start_byte()..pattern.start_byte(),
        "binary_expr" => {
            let (end, item) = condition_scope(node);
            extra = item;
            pattern.end_byte()..end
        }
        _ => pattern.end_byte()..node.end_byte(),
    };
    let binder = matches!(node.kind(), "for_expr" | "comprehension");
    let end = pattern_bytes(pattern).end;
    pattern.walk_preorder(|n| {
        if n.start_byte() >= end {
            return false;
        }
        let name = match n.kind() {
            "field_initializer" if n.child_by_field_name("value").is_none() => n
                .child_by_field_name("name")
                .and_then(|id| identifier(id, src)),
            "primary" => {
                // In a pattern Value(n) means .Value(n); only a qualified head names an item.
                if let Some(call) = n.parent().filter(|p| p.kind() == "call_expr")
                    && call.has_child_kind("argument")
                    && let Some(path) = n.first_named().filter(|p| p.kind() == "path")
                    && let [name] = identifiers(path, src).as_slice()
                {
                    locals.push((*name, n.byte_range(), quote));
                    return false;
                }
                if n.parent().is_some_and(|p| {
                    matches!(
                        p.kind(),
                        "member_expr" | "applied_member_expr" | "call_expr" | "construct_expr"
                    )
                }) {
                    item_paths.insert(n.start_byte());
                    return false;
                }
                let Some(path) = n.first_named().filter(|p| p.kind() == "path") else {
                    return true;
                };
                // Only a plain let binds an uppercase name; a nested pattern tests it.
                let plain_let = node.kind() == "let_statement" && n == pattern;
                match identifiers(path, src).as_slice() {
                    [name]
                        if binder
                            || plain_let
                            || !name.starts_with(|c: char| c.is_ascii_uppercase()) =>
                    {
                        Some(*name)
                    }
                    _ => {
                        item_paths.insert(n.start_byte());
                        None
                    }
                }
            }
            _ => return true,
        };
        if let Some(name) = name {
            locals.push((name, n.byte_range(), quote));
            locals.push((name, scope.clone(), quote));
            if let Some(range) = &extra {
                locals.push((name, range.clone(), quote));
            }
        }
        false
    });
}

// The grammar exposes interpolation nodes only in ordinary strings. Keep every byte offset
// by blanking the extra delimiters and text quotes, leaving expressions for the same parser.
pub(super) fn expose_interpolations(tree: &Tree, src: &str) -> Option<String> {
    if !src.contains("\"\"\"") || !src.contains('$') {
        return None;
    }
    let mut rewritten = None;
    let mut end = 0;
    tree.root_node().walk_preorder(|node| {
        if node.start_byte() < end {
            return false;
        }
        if node.kind() != "block_string" || !node.text(src).contains('$') {
            return true;
        }
        // The grammar can close the outer token at a nested block's opening quotes.
        let Some(len) = super::framed_len(&src[node.start_byte()..]) else {
            return false;
        };
        end = node.start_byte() + len;
        let bytes = rewritten.get_or_insert_with(|| src.as_bytes().to_vec());
        let mut i = node.start_byte() + 1;
        while i + 1 < end {
            match bytes[i] {
                b'\\' => i += 1,
                b'$' => {
                    let Some(len) = super::interpolation_len(&src[i + 1..end]) else {
                        break;
                    };
                    i += len;
                }
                b'"' => bytes[i] = b' ',
                _ => {}
            }
            i += 1;
        }
        false
    });
    String::from_utf8(rewritten?).ok()
}

// `fails E` forwards callback failures. In `fails { E, ... }` only a forwarding
// function treats E as a marker; otherwise it names a real error type.
fn forwarded_failure(node: Node<'_>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    if parent.kind() == "fails_clause" {
        return true;
    }
    parent.kind() == "brace_list"
        && parent
            .parent()
            .filter(|n| n.kind() == "fails_clause")
            .and_then(|clause| clause.parent())
            .filter(|owner| {
                owner.kind() == "fn_item"
                    && !owner
                        .parent()
                        .is_some_and(|p| matches!(p.kind(), "service_item" | "trait_item"))
            })
            .and_then(|owner| owner.child_by_field_name("parameters"))
            .is_some_and(|params| {
                params
                    .named_child_iter()
                    .filter_map(|p| p.child_by_field_name("type"))
                    .any(|ty| ungroup(ty).has_child_kind("fails_clause"))
            })
}

pub(super) fn collect(
    out: &mut SpanBuilder<'_>,
    item: Node<'_>,
    namespace: &str,
    module: &str,
    name: &str,
    facts: &mut super::FileFacts,
) {
    let item_paths = &mut facts.item_paths;
    let src = out.source();
    let title = item
        .child_by_field_name("name")
        .filter(|_| item.kind() == "test_item");
    let role = if item.kind() == "test_item" {
        Role::Test
    } else {
        Role::Production
    };
    let binding = name
        .rsplit_once("::")
        .map_or_else(|| module.to_owned(), |(owner, _)| qualify(module, owner));
    let use_binding = binding != namespace && !item.has_child_eq(src, "visibility", "priv");
    let impl_body = (item.kind() == "impl_item")
        .then(|| item.child_iter().find(|n| matches!(n.kind(), "{" | ";")))
        .flatten()
        .map(|body| ByteSpan::new(body.start_byte(), item.end_byte()));
    let mut locals = Vec::new();
    // In a refinement predicate self is the value being checked, not a recursive item.
    if item.kind() == "type_item"
        && let Some(rule) = item.child_iter().find(|n| n.kind() == "where")
    {
        locals.push(("self", rule.end_byte()..item.end_byte(), None));
    }
    let mut type_params = Vec::new();
    let mut has_quote = false;
    let mut record = |node: Node<'_>, parts: &[&str]| {
        if parts == ["E"] && node.text(src) == "E" && forwarded_failure(node) {
            return;
        }
        let Some((_, prefix)) = parts.split_last() else {
            return;
        };
        let path = parts.join(".");
        let display = match prefix {
            [] => path.clone(),
            _ => prefix.join("."),
        };
        let mut import = ImportRef::simple(ID, path.as_str())
            .with_display_module(display)
            .with_flags(ImportFlags::INLINE)
            .with_flags(ImportFlags::DYNAMIC_NAMES);
        // Effect rows and bundles name whole items, never fields of a constant.
        if matches!(node.kind(), "type_path" | "scalar_type")
            || node.parent().is_some_and(|p| p.kind() == "brace_list")
        {
            import.mode = LookupMode::Type;
        }
        import.member_scope = impl_body.filter(|body| node.end_byte() <= body.start);
        // Deriver extension clauses name traits in lexical scope, not Foo's
        // sibling scope for a declaration such as `trait Foo.Group`.
        let lexical_only = item.kind() == "trait_item"
            && node.ancestors().take_while(|p| *p != item).any(|p| {
                p.kind() == "attribute_argument"
                    && matches!(
                        p.child_by_field_name("key")
                            .and_then(|k| identifier(k, src)),
                        Some("expand_derives" | "attr_owner")
                    )
                    && p.parent()
                        .is_some_and(|attr| identifiers(attr, src) == ["deriver"])
            });
        if parts == ["self"] && item.kind() == "fn_item" && import.mode != LookupMode::Type {
            if quote_scope(node).is_some() {
                return;
            }
            import = import.with_named_symbols([qualify(module, name)]);
        } else if use_binding && !lexical_only {
            import = import.with_data(BindingNamespace(binding.clone()));
        }
        out.push_import_in(node, namespace.to_owned(), path, import, None, role);
    };
    // A comprehension's filter can bind a name in the item written before it.
    item.walk_preorder(|node| {
        if Some(node) == title {
            return false;
        }
        match node.kind() {
            "quote_expr" => has_quote = true,
            // Constructor heads use item scope, but field values still see locals.
            "construct_expr" | "applied_head" | "attribute" => {
                item_paths.insert(node.start_byte());
            }
            // A grouped object shifts the first identifier inside an item path like (ns).Type.
            "tuple_expr" if item_paths.contains(&node.start_byte()) => {
                item_paths.insert(ungroup(node).start_byte());
            }
            "assignment_expr"
                if node
                    .ancestors()
                    .find(|n| !grouping(*n))
                    .is_some_and(|n| matches!(n.kind(), "provide_expr" | "test_item")) =>
            {
                // The service is an item, but the assigned layer sees local variables.
                if let Some(service) = node.child_by_field_name("left") {
                    item_paths.insert(ungroup(service).start_byte());
                }
            }
            "type_parameters" => {
                let scope = node.parent().unwrap_or(item).byte_range();
                for param in node.named_child_iter() {
                    if let Some(name) = param
                        .child_by_field_name("name")
                        .and_then(|n| identifier(n, src))
                    {
                        type_params.push((name, param.start_byte(), scope.clone()));
                    }
                }
            }
            "parameter" | "closure_parameter" | "block_params" | "loop_state" | "let_member" => {
                let scope = node
                    .ancestors()
                    .find(|n| n.kind() != "parameters")
                    .unwrap_or(item);
                // All loop initializers read the outer scope, not earlier state slots.
                let range = if node.kind() == "loop_state" {
                    scope.body().unwrap_or(scope).byte_range()
                } else if let Some(params) = node.parent().filter(|p| p.kind() == "parameters") {
                    // Defaults are evaluated without the function's parameter bindings.
                    params.end_byte()..scope.end_byte()
                } else {
                    node.end_byte()..scope.end_byte()
                };
                for name in node
                    .field_children("name")
                    .filter_map(|id| identifier(id, src))
                {
                    locals.push((name, range.clone(), quote_scope(node)));
                    // Operations capture the finished layer, even if written before a state slot.
                    if node.kind() == "let_member" {
                        for body in scope
                            .named_child_iter()
                            .take_while(|n| n.start_byte() < node.start_byte())
                            .filter(|n| n.kind() == "fn_item")
                            .filter_map(NodeExt::body)
                        {
                            locals.push((name, body.byte_range(), quote_scope(node)));
                        }
                    }
                }
            }
            "let_statement" | "for_expr" | "match_arm" | "catch_arm" | "comprehension" => {
                if let Some(pattern) = node.child_by_field_name("pattern") {
                    bind_pattern(node, pattern, src, &mut locals, item_paths);
                }
            }
            "binary_expr" => {
                if node
                    .child_iter()
                    .any(|op| op.kind() == "is" && !is_call(op, src.as_bytes()))
                    && let Some(pattern) = node.child_by_field_name("right")
                {
                    bind_pattern(node, pattern, src, &mut locals, item_paths);
                }
            }
            _ => {}
        }
        true
    });
    item.walk_preorder(|node| {
        if Some(node) == title {
            return false;
        }
        let local = |head: &str, context| {
            locals.iter().any(|(name, scope, quote)| {
                *name == head && context == *quote && scope.contains(&node.start_byte())
            })
        };
        let generic = |name: &str| {
            type_params.iter().any(|(p, declared, scope)| {
                if name != *p || !scope.contains(&node.start_byte()) {
                    return false;
                }
                let Some(param) = node.ancestors().find(|n| n.kind() == "type_parameter") else {
                    return true;
                };
                // A default sees preceding parameters only.
                *declared < param.start_byte()
                    || super::type_default(param, src)
                        .is_none_or(|d| node.start_byte() < d.start_byte())
            })
        };
        match node.kind() {
            "dollar_hole" => {
                if let Some(name) = node
                    .child_by_field_name("name")
                    .and_then(|n| identifier(n, src))
                    && node.child_by_field_name("type").is_none()
                    && quote_scope(node).is_some()
                    && !local(name, None)
                {
                    record(node, &[name]);
                }
            }
            "is" if is_call(node, src.as_bytes()) && !local("is", quote_scope(node)) => {
                record(node, &["is"]);
            }
            "self" | "self_type" | "path" | "interpolation_name" | "field_initializer" => {
                let mut parts = match node.kind() {
                    "self" => vec!["self"],
                    "self_type"
                        if node
                            .parent()
                            .is_some_and(|p| matches!(p.kind(), "primary" | "construct_expr")) =>
                    {
                        vec!["Self"]
                    }
                    "interpolation_name" => vec![node.text(src).trim_start_matches('$')],
                    "field_initializer" if node.child_by_field_name("value").is_some() => {
                        return true;
                    }
                    _ => identifiers(node, src),
                };
                let Some(&head) = parts.first() else {
                    return true;
                };
                let quote = if has_quote { quote_scope(node) } else { None };
                // A hash-pinned head bypasses local bindings. Blood validates the hash.
                if let Some((target, _)) = head.split_once("@#") {
                    parts[0] = target;
                } else if local(head, quote) && !item_paths.contains(&node.start_byte()) {
                    return false;
                }
                // In an impl pattern Self is the nominal target, not a namespace.
                if head == "Self"
                    && item.kind() == "impl_item"
                    && in_pattern(node)
                    && let Some(ty) = item.child_by_field_name("type").map(ungroup)
                    && ty.kind() == "type_path"
                {
                    parts.splice(..1, identifiers(ty, src));
                }
                // The grammar can split a dotted name between path and member_expr nodes.
                let mut path = node;
                let mut site = node;
                while let Some(parent) = path.parent() {
                    match parent.kind() {
                        _ if grouping(parent) => {}
                        "member_expr" | "applied_member_expr" => {
                            let Some(id) = parent
                                .child_by_field_name("property")
                                .and_then(|p| identifier(p, src))
                            else {
                                break;
                            };
                            parts.push(id);
                        }
                        _ => break,
                    }
                    path = parent;
                    // Parentheses affect lookup, not the location of the first identifier.
                    if path.start_byte() == node.start_byte() {
                        site = path;
                    }
                }
                // tag"..." calls tag.begin, even for a string with no substitutions.
                if node.kind() == "path" && src[path.end_byte()..].starts_with('"') {
                    parts.push("begin");
                }
                // Unapplied calls on a type parameter or a trait's Self use dispatch.
                let dispatch = parts.len() == 2
                    && (generic(head) || (head == "Self" && item.kind() == "trait_item"))
                    && ungroup(path).kind() != "applied_member_expr"
                    && path.parent().is_some_and(|p| p.kind() == "call_expr");
                if quote.is_some() || !dispatch {
                    if parts.len() > 1
                        && path
                            .parent()
                            .is_some_and(|p| matches!(p.kind(), "call_expr" | "generic_call_expr"))
                    {
                        facts.dotted_calls.insert(site.start_byte());
                    }
                    record(site, &parts);
                }
            }
            "attribute" => {
                let parts = identifiers(node, src);
                match parts.as_slice() {
                    ["ptr"]
                        if item.kind() == "service_item"
                            && item.has_child_kind("extern")
                            && node.parent().is_some_and(|p| p.kind() == "parameter") =>
                    {
                        return false;
                    }
                    [
                        "objc" | "objc_super" | "objc_class" | "objc_block" | "c_symbol"
                        | "indirect",
                    ] if item.kind() == "service_item"
                        && item.has_child_kind("extern")
                        && node.parent().is_some_and(|p| p.kind() == "fn_item") =>
                    {
                        return false;
                    }
                    ["tag" | "skip" | "timeout" | "seed" | "trials"] if role == Role::Test => {
                        return false;
                    }
                    ["derive" | "deriver" | "attrs" | "uses"] => return true,
                    ["todo"] if node.parent().is_some_and(|p| p.kind() == "fn_item") => {
                        return false;
                    }
                    ["interior_mut"] if item.kind() == "struct_item" => return false,
                    [
                        "inline" | "cold" | "budget" | "overflow" | "repr" | "align" | "export"
                        | "c_fn" | "target" | "target_feature" | "intrinsic" | "lang"
                        | "interpolator" | "prelude",
                    ] => return false,
                    ["caller"] if node.parent().is_some_and(|p| p.kind() == "parameter") => {
                        record(node, &["std", "caller"]);
                    }
                    _ => record(node, &parts),
                }
            }
            // @Api(flag) is short for flag: true, but @derive(Eq) names a trait.
            "attribute_argument" if node.child_by_field_name("key").is_none() => {
                return node
                    .parent()
                    .is_some_and(|p| match identifiers(p, src).as_slice() {
                        // On a nominal type Copy states ownership; it does not look up a trait.
                        ["derive"] if matches!(item.kind(), "struct_item" | "enum_item") => {
                            !node.first_named().map(ungroup).is_some_and(|arg| {
                                arg.kind() == "path"
                                    && matches!(
                                        identifiers(arg, src).as_slice(),
                                        ["Copy"] | ["std", "Copy"]
                                    )
                            })
                        }
                        ["derive" | "deriver" | "attrs" | "uses"] => true,
                        _ => false,
                    });
            }
            // Service, default layer and trait heads name items, unlike their type arguments.
            "type_path" | "scalar_type"
                if item.child_by_field_name("trait") == Some(node)
                    || node
                        .parent()
                        .is_some_and(|p| matches!(p.kind(), "layer_item" | "service_item"))
                    || node.ancestors().find(|p| !grouping(*p)).is_some_and(|p| {
                        p.kind() == "type_parameter"
                            && super::type_default(p, src)
                                .is_none_or(|d| node.start_byte() < d.start_byte())
                    }) =>
            {
                if node.kind() == "scalar_type" {
                    record(node, &[node.text(src)]);
                } else {
                    record(node, &identifiers(node, src));
                }
            }
            "type_path" => {
                // The grammar parses fn(mut T, move U) as four types.
                if matches!(node.text(src), "mut" | "move")
                    && node.parent().is_some_and(|p| p.kind() == "fn_type")
                {
                    return false;
                }
                let parts = identifiers(node, src);
                // Escaping a scalar changes its token kind, not its meaning as a bare type.
                if let [name] = parts.as_slice()
                    && [
                        "bool", "str", "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f16",
                        "f32", "f64", "Self",
                    ]
                    .contains(name)
                {
                    return true;
                }
                if matches!(parts.as_slice(), ["buf" | "simd"])
                    && node.first_named().is_some_and(|head| {
                        head.has_child_kind("identifier") && head.has_child_kind("type_arguments")
                    })
                {
                    return true;
                }
                if parts.len() > 1 || parts.first().is_some_and(|p| !generic(p)) {
                    record(node, &parts);
                }
            }
            "brace_list" if !node.parent().is_some_and(|n| n.kind() == "from_clause") => {
                let mut parts = Vec::new();
                let mut dotted = false;
                let mut first = node;
                for child in node.child_iter().filter(|n| !n.is_extra()) {
                    if let Some(id) = identifier(child, src) {
                        if !dotted {
                            record(first, &parts);
                            parts.clear();
                            first = child;
                        }
                        parts.push(id);
                    }
                    dotted = child.kind() == ".";
                }
                record(first, &parts);
            }
            _ => {}
        }
        true
    });
}

// Only dotted items and nested members can have a type owner.
pub(super) fn owner_at<'a>(
    cx: &ResolveCx<'a, BloodLang>,
    decl: &SymbolSpan,
    name: &str,
    test: bool,
    home: impl Fn(&'a SymbolSpan) -> &'a str,
) -> Option<(&'a SymbolSpan, &'a str)> {
    let lexical = cx.file_data(&decl.file)?.lexical.get(&decl.bytes.start);
    if lexical.is_none() && !decl.qualified.contains("::") {
        return None;
    }
    let packages = &cx.models.get::<BloodModel>().data.packages;
    let parent = name.rsplit_once("::").map_or("", |(ns, _)| ns);
    cx.files
        .declarations(name, test)
        .map(|s| (s, home(s)))
        .filter(|(s, module)| {
            if s.language() != Some(ID) || !s.is_production() || !s.kind().is_type() {
                return false;
            }
            if s.contains_member(decl) {
                return true;
            }
            let Some(ns) = lexical else { return false };
            ns != name
                && (s.is_public() || s.file == decl.file || (parent == ns && *module == ns))
                && cx
                    .file_data(&s.file)
                    .is_some_and(|f| f.owners.contains(&s.bytes.start))
                && nearest_ancestor(packages, &s.file).map(|p| p.0)
                    == nearest_ancestor(packages, &decl.file).map(|p| p.0)
        })
        .max_by_key(|(s, _)| (s.is_public(), s.file == decl.file))
}

// Public items in Blood 0.0.26's standard namespaces outside std, sorted by canonical name.
// blood map 'bind.*' 'cli.*' 'ws.*' --sig --limit 2000
#[rustfmt::skip]
const STANDARD_ITEMS: &[&str] = &[
    "bind::MAX_PACK_BYTES", "bind::MAX_VARINT_U64_BYTES", "bind::Pack", "bind::Reader",
    "bind::TooLarge", "bind::VarintStatus", "bind::byte", "bind::charge", "bind::charge_empty_item",
    "bind::derive::field_cost", "bind::derive::vec_from_buf", "bind::derive_pack", "bind::enter",
    "bind::enter_record", "bind::expect_header", "bind::finished", "bind::get_le", "bind::leave",
    "bind::open_tagged", "bind::open_vec_buf", "bind::open_vec_header", "bind::pack_u8_buf",
    "bind::pack_u8_vec", "bind::put_le", "bind::put_u64_varint", "bind::read_uleb128",
    "bind::reader", "bind::reader_with_budget", "bind::reader_with_limit", "bind::remaining_budget",
    "bind::signed", "bind::svarint_len", "bind::unpack_u8_buf", "bind::unpack_u8_span",
    "bind::unpack_u8_vec", "bind::unsigned", "bind::unzigzag", "bind::varint_len", "bind::zigzag",
    "cli::Arg", "cli::ArgId", "cli::ArgOptions", "cli::ArgRole", "cli::Attrs", "cli::Cmd",
    "cli::CmdId", "cli::Command", "cli::EnvVal", "cli::ErrorStyle", "cli::Header", "cli::HelpLevel",
    "cli::Hit", "cli::Hit::os_path", "cli::Kind", "cli::Matches", "cli::ParseError",
    "cli::ParseError::cmd", "cli::ROOT_CMD", "cli::RawOperand", "cli::RawOperand::is_stdin",
    "cli::Shell", "cli::Spec", "cli::Spec::command_name", "cli::Spec::field", "cli::Spec::find_arg",
    "cli::Spec::find_child", "cli::Spec::find_option", "cli::Toggle", "cli::Usage",
    "cli::UsageKind", "cli::Utf8Error", "cli::Utf8Error::message", "cli::Value", "cli::ValueError",
    "cli::arg", "cli::chosen", "cli::complete", "cli::conflicts_of", "cli::count_hits",
    "cli::decode_words", "cli::default_sub", "cli::describe", "cli::help", "cli::hide",
    "cli::hit_arg_nos", "cli::internal::CommandAttrs", "cli::internal::ValueAttrs",
    "cli::internal::arg_arity", "cli::internal::cmd_name", "cli::internal::collect_active",
    "cli::internal::count_active_of", "cli::internal::count_positions_of",
    "cli::internal::count_u16", "cli::internal::count_u32", "cli::internal::count_u8",
    "cli::internal::derive_command", "cli::internal::derive_value",
    "cli::internal::env_fallback_index", "cli::internal::first_line", "cli::internal::group",
    "cli::internal::groups", "cli::internal::is_default_cmd", "cli::internal::is_exact_alias",
    "cli::internal::kebab_name", "cli::internal::last", "cli::internal::os_path",
    "cli::internal::os_path_one", "cli::internal::os_path_pair", "cli::internal::os_path_pair_one",
    "cli::internal::os_path_pairs", "cli::internal::os_paths", "cli::internal::pair",
    "cli::internal::pair_one", "cli::internal::pairs", "cli::internal::raw_operand",
    "cli::internal::raw_operand_one", "cli::internal::raw_operands", "cli::invalid", "cli::last_of",
    "cli::match_env_bytes", "cli::matches", "cli::matches_bytes", "cli::matches_bytes_target",
    "cli::next_value_words_bytes", "cli::parse", "cli::parse_bytes", "cli::parse_self",
    "cli::parse_spec", "cli::parse_versioned", "cli::parse_versioned_bytes",
    "cli::positional_after_dd", "cli::prescan", "cli::read_u64", "cli::refuse", "cli::render_error",
    "cli::report", "cli::root", "cli::run", "cli::run_as", "cli::show", "cli::sub",
    "cli::sub_aliased", "cli::testing::assert_bad_utf8_named", "cli::testing::bad_utf8",
    "cli::testing::bad_utf8_line_prefixed", "cli::testing::bad_utf8_prefixed",
    "cli::testing::raw_arg", "cli::testing::seed_sibling", "cli::texts", "cli::try_parse_env_as",
    "cli::usage", "cli::with_after_help", "cli::with_error_style", "cli::with_usage_lines",
    "cli::with_version", "cli::with_wrap", "ws::Diagnostic", "ws::FileSpan", "ws::LocalVal",
    "ws::Severity", "ws::Stage", "ws::TraceFrame", "ws::TraceKind", "ws::TraceStep",
];

// A constant may shadow a package only for a path its declared type can supply.
fn constant_fields(
    cx: &ResolveCx<'_, BloodLang>,
    decl: &SymbolSpan,
    fields: &str,
    test: bool,
) -> bool {
    let mut file = &decl.file;
    let mut next = cx
        .file_data(file)
        .and_then(|data| data.constant_types.get(&decl.bytes.start));
    let mut applications: Vec<(&ael_ast::RepoPath, &[usize])> = Vec::new();
    let mut fields = fields.split("::");
    while let Some(field) = fields.next() {
        let Some(mut start) = next.copied() else {
            return false;
        };
        // In Outer<Port> -> Wrap<T> -> T, substitute once per enclosing application.
        let args = loop {
            match cx
                .file_data(file)
                .and_then(|data| data.type_links.get(&start))
            {
                Some(TypeLink::Sequence) => return field == "len" && fields.next().is_none(),
                Some(TypeLink::Arguments(args)) => break args.as_slice(),
                Some(TypeLink::Parameter { index, default }) => {
                    if let Some((origin, args)) = applications.last()
                        && let Some(arg) = args.get(*index)
                    {
                        file = origin;
                        start = *arg;
                        applications.pop();
                    } else if let Some(default) = default {
                        start = *default;
                    } else {
                        return false;
                    }
                }
                None => break &[],
            }
        };
        // Type lookups never strip fields, so resolving this site cannot recurse.
        let Some(site) = cx
            .files
            .file_all_spans(file)
            .iter()
            .find(|s| s.bytes.start == start && s.is_import())
        else {
            return false;
        };
        let Some(ty) = site.import_ref().filter(|ty| ty.mode == LookupMode::Type) else {
            return false;
        };
        let resolved = resolve(cx, site, ty).resolution;
        // A companion's owner is also a reference, but only a prefix of the type itself.
        let Some(name) = resolved.names.values().flatten().max_by_key(|n| n.len()) else {
            // An unindexed type cannot establish a field that shadows a package.
            return false;
        };
        let Some(record) = cx.files.declarations(name, test).find(|s| {
            s.kind().is_type()
                && resolved
                    .names
                    .get(s.file.as_str())
                    .is_some_and(|names| names.contains(name))
        }) else {
            return false;
        };
        if record.kind() != SymbolKind::Struct {
            return false;
        }
        applications.push((file, args));
        file = &record.file;
        let Some(site) = cx
            .file_data(file)
            .and_then(|data| data.members.get(&record.bytes.start))
            .and_then(|members| members.get(field))
        else {
            return false;
        };
        next = site.as_ref();
    }
    true
}

// Blood retries a missed public std.test item under std.testing, and vice versa.
fn spellings(name: &str) -> impl Iterator<Item = (Cow<'_, str>, bool)> {
    let alias = name
        .strip_prefix("std::test::")
        .map(|tail| format!("std::testing::{tail}"))
        .or_else(|| {
            name.strip_prefix("std::testing::")
                .map(|tail| format!("std::test::{tail}"))
        });
    std::iter::once((Cow::Borrowed(name), false)).chain(alias.map(|s| (Cow::Owned(s), true)))
}

pub(super) fn resolve(
    cx: &ResolveCx<'_, BloodLang>,
    span: &SymbolSpan,
    import: &ImportRef,
) -> ResolutionOutcome {
    let mut resolution = ImportResolution::default();
    // Recursive self refers to this function, not to a same-named sibling or its owner.
    if let [name] = import.named_symbols.as_ref() {
        let file = span.file.to_string();
        resolution.add(ImportDestination::File(file.clone()), None);
        resolution
            .names
            .insert(file, BTreeSet::from([name.to_string()]));
        return resolution.into();
    }
    let projects = &cx.models.get::<BloodModel>().data;
    let origin = nearest_ancestor(&projects.packages, &span.file);
    let test = span.is_test() || cx.files.role(&span.file) == Some(Role::Test);
    let raw = import.specifier.as_str();
    let path = raw.replace('.', "::");
    let type_path = import.mode == LookupMode::Type;
    let dependency = origin
        .and_then(|(_, pkg)| pkg.external_name(raw, test))
        .or_else(|| {
            let (head, _) = raw.split_once('.')?;
            matches!(head, "std" | "bind" | "cli" | "ws").then_some(head)
        });
    // Only top-level items participate in head lookup. Dotted declarations have
    // a lexical scope recorded at extraction; nested operations do not.
    let item = |decl: &SymbolSpan| {
        decl.language() == Some(ID)
            && decl.is_production()
            && (!decl.qualified.contains("::")
                || cx
                    .file_data(&decl.file)
                    .is_some_and(|data| data.lexical.contains_key(&decl.bytes.start)))
    };
    // Only a recursive item can take priority over its lexical namespace.
    let own = |decl: &SymbolSpan| {
        decl.file == span.file
            && decl.is_public()
            && decl.bytes.contains(span.bytes)
            && matches!(
                decl.kind(),
                SymbolKind::Function
                    | SymbolKind::Method
                    | SymbolKind::Struct
                    | SymbolKind::Enum
                    | SymbolKind::Trait
            )
            && item(decl)
    };
    // Exhaust complete definitions before resolving operations, fields and variants.
    let mut head = path.as_str();
    let mut suffix: Option<&str> = None;
    loop {
        let bare = !head.contains("::");
        let recursive = !bare && cx.files.declarations(head, test).any(own);
        let relative = !raw.starts_with("std.") && !recursive;
        let local =
            (relative && !span.module_path.is_empty()).then(|| qualify(&span.module_path, head));
        let bound = import
            .data::<BindingNamespace>()
            .filter(|_| relative)
            .map(|ns| qualify(&ns.0, head));
        // With no namespace, the absolute name is already the lexical candidate.
        for (probe, (candidate, alias)) in std::iter::once(local.as_deref().unwrap_or(head))
            .chain(bound.as_deref())
            .chain(local.as_ref().map(|_| head))
            .flat_map(spellings)
            .enumerate()
        {
            let candidate = candidate.as_ref();
            // Only lexical lookup of a bare name prefers private siblings.
            let private_first = bare && probe == 0;
            let mut preferred = false;
            for decl in cx.files.declarations(candidate, test).filter(|s| {
                (!alias || s.is_public())
                    && (if recursive { own(s) } else { item(s) })
                    && (head == path || !s.kind().is_callable())
            }) {
                let operation = if head != path
                    && matches!(decl.kind(), SymbolKind::Interface | SymbolKind::Trait)
                {
                    let name = qualify(candidate, &path[head.len() + 2..]);
                    cx.files
                        .declarations(&name, test)
                        .find(|s| decl.contains_member(s))
                } else {
                    None
                };
                let call = suffix.is_some()
                    && cx
                        .file_data(&span.file)
                        .is_some_and(|f| f.dotted_calls.contains(&span.bytes.start));
                // An open call resolves the receiver before dispatching the final method.
                let receiver = if call {
                    suffix.and_then(|tail| tail.rsplit_once("::").map(|(recv, _)| recv))
                } else {
                    suffix
                };
                if head != path && decl.kind() == SymbolKind::Const {
                    if type_path
                        || cx
                            .file_data(&span.file)
                            .is_some_and(|f| f.item_paths.contains(&span.bytes.start))
                        || receiver.is_some_and(|fields| !constant_fields(cx, decl, fields, test))
                    {
                        continue;
                    }
                } else if operation.is_none()
                    && let Some(name) = suffix
                {
                    let data = cx.file_data(&decl.file);
                    let valid = match decl.kind() {
                        SymbolKind::Enum => data
                            .and_then(|f| f.members.get(&decl.bytes.start))
                            .is_some_and(|names| names.contains_key(receiver.unwrap_or(name))),
                        // Only refined types supply the built-in T.check(value).
                        SymbolKind::TypeAlias => {
                            call && name == "check"
                                && data.is_some_and(|f| f.owners.contains(&decl.bytes.start))
                        }
                        _ => false,
                    };
                    if !valid {
                        continue;
                    }
                }
                let target = nearest_ancestor(&projects.packages, &decl.file);
                let provider = operation.unwrap_or(decl);
                let visible = match (origin, target) {
                    (Some((from, pkg)), Some((to, other))) if from != to => {
                        let same_workspace = projects
                            .workspace(from)
                            .is_some_and(|root| projects.workspace(to) == Some(root));
                        provider.is_public()
                            && ((other.name == "std" && same_workspace)
                                || pkg.depends_on(to, other, test, same_workspace))
                    }
                    (Some(_), None) | (None, Some(_)) => false,
                    _ => {
                        provider.is_public()
                            || decl.file == span.file
                            || (provider.is_restricted()
                                && decl.module_path == span.module_path
                                && ((bare && decl.qualified == head)
                                    || (operation.is_some() && decl.is_public())))
                    }
                };
                if !visible {
                    continue;
                }
                if decl.is_public() != private_first {
                    if !preferred {
                        resolution = ImportResolution::default();
                        preferred = true;
                    }
                } else if preferred {
                    continue;
                }
                let owner = candidate.rsplit_once("::").and_then(|(name, _)| {
                    owner_at(cx, decl, name, test, |s| &s.module_path).map(|(s, _)| s)
                });
                for provider in std::iter::once(decl).chain(operation).chain(owner) {
                    let file = provider.file.to_string();
                    if !resolution.names.contains_key(&file) {
                        resolution.add(ImportDestination::File(file.clone()), None);
                    }
                    resolution
                        .names
                        .entry(file)
                        .or_default()
                        .insert(provider.canonical_name().into_owned());
                }
            }
            if !resolution.files.is_empty() {
                return resolution.into();
            }
        }
        // A standard item can be the whole path or the receiver of another operation.
        if dependency.is_some() && STANDARD_ITEMS.binary_search(&head).is_ok() {
            break;
        }
        // A written type can end in a single declared enum variant, never a field chain.
        if type_path && suffix.is_some() {
            break;
        }
        let Some((owner, _)) = head.rsplit_once("::") else {
            break;
        };
        // Every prefix within a dependency needs a real field or variant to shadow it.
        suffix = (type_path || dependency.is_some()).then(|| &path[owner.len() + 2..]);
        head = owner;
    }
    if let Some(package) = dependency {
        let ext = ExternalImport::new(ID, raw, |ext, name| {
            // A direct dependency on ui.tokens is distinct from a dependency on ui.
            within(ext.specifier(), name)
                && ext.resolved_package().is_some_and(|pkg| within(name, pkg))
        })
        .with_resolved_package(Some(package.into()));
        resolution.add(ImportDestination::External(ext), None);
    }
    resolution.into()
}
