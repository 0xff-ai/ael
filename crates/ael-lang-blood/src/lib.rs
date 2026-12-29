//! Blood declarations, test blocks and references across namespace sections.

mod manifest;
mod references;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::query::{DeclSpec, NodeExt, SpanBuilder, hash_token, qualify, strip_quotes};
use ael_ast::resolve::ResolutionOutcome;
use ael_ast::{
    DeclKind, Extracted, ImportRef, ImportSupport, Language, LanguageCapabilities, LanguageId,
    LanguageMaturity, LanguageMeta, ModelStore, NormalizedSignature, RegistryBuilder, RepoPath,
    ResolveCx, Role, SignatureMode, SymbolSpan, SyntaxRules, TestDetection, parse_tree,
};
use tree_sitter::{InputEdit, Node, Point, Tree};

pub const ID: LanguageId = LanguageId::new("blood");
pub static META: LanguageMeta = LanguageMeta {
    id: ID,
    display_name: "Blood",
    code_fence_tag: "blood",
    extensions: &["blood", "🩸"],
    exact_filenames: &[],
    dir_entry_suffixes: &[],
    models: &[manifest::ID],
    suggests_ignores: false,
    watches_all_files: false,
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    collapse_build_variants: false,
    label_comment_forms: &["// @ael-label <tag>", "/// @ael-label <tag>"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:blood\"]` under `[ael]` in `.ael/kcl.mod`.",
        "Use the active namespace and owner: `shop.cart.Line.total` or `shop::cart::Line::total`. Bind `test \"empty cart\"` as `shop.cart.empty_cart`, or `shop.cart.test.empty_cart` if the file already declares that name.",
        "Trait implementations have their own owner: `impl Show<u64> for Line` exposes `Show_u64_for_Line.show`.",
        "If a layer or impl operation shares a path with a declaration in its file, add `layer` or `impl` before the operation: `api.layer.read`.",
        "Within a file, colliding titles use the `test.` prefix and then `_2`, `_3`, etc. Across files, qualify by the source module: `checkout.shop.cart.empty_cart` selects the test in `checkout.blood`. Titles without words use `test`.",
        "A workspace discovers sources under packages. Explicit batches follow the compiler's first match: only batches marked `.Test` or `Test` are test-only. Unclaimed and unloaded paths are excluded. Without batches AEL infers test files by name. Inline `test` and `prop` blocks are always tests.",
        "Blood has no import statements. AEL follows static paths and same-namespace calls to declarations, and matches external paths against package dependencies and the standard namespaces `std`, `bind`, `cli` and `ws`.",
    ],
    capabilities: LanguageCapabilities {
        imports: ImportSupport::CanonicalReferences,
        test_detection: TestDetection::BlockOrNaming,
        known_limits: &[
            "receiver and trait dispatch",
            "generated declarations and implicit prelude names",
        ],
        flat_namespace: false,
        precedent_requires_all_names: false,
        recheck_direct_callers_on_provider_edit: true,
    },
    maturity: LanguageMaturity::Experimental,
};

pub fn register(b: &mut RegistryBuilder) {
    b.model(manifest::BloodModel);
    b.language(BloodLang);
}

#[derive(Clone, Copy)]
struct BloodLang;

// The grammar misses CR line endings and treats escaped triple quotes as block closers.
// Keep the source byte offsets for extraction and hashing.
fn parse_input(grammar: &tree_sitter::Language, source: &str) -> Option<Tree> {
    let mut text = Cow::Borrowed(source);
    for (i, _) in source.match_indices('\r') {
        if source.as_bytes().get(i + 1) != Some(&b'\n') {
            text.to_mut().replace_range(i..i + 1, "\n");
        }
    }
    loop {
        let tree = parse_tree(grammar, &text)?;
        let mut changed = false;
        if text.contains("\\\"\"\"") || text.contains("b\"") || text.contains("c\"") {
            tree.root_node().walk_preorder(|node| {
                // Past a premature closer the tree can mistake a raw string for another block.
                if changed {
                    return false;
                }
                if node.kind() == "block_string" && node.text(&text).ends_with("\\\"\"\"") {
                    let end = node.end_byte();
                    text.to_mut().replace_range(end - 2..end, "  ");
                    changed = true;
                } else if node.kind() == "identifier"
                    && matches!(node.text(&text), "b" | "c")
                    && text[node.end_byte()..].starts_with('"')
                    && let Some(len) = framed_len(&text[node.start_byte()..])
                {
                    // Grammar 0.1 splits multiline byte and C literals into a tag and
                    // an interpolated string. A raw token keeps the original byte range.
                    let start = node.start_byte();
                    let inner = text[start + 2..start + len - 1].replace('"', " ");
                    text.to_mut()
                        .replace_range(start..start + len, &format!("r\"{inner}\""));
                    changed = true;
                }
                true
            });
        }
        if !changed && tree.root_node().has_error() {
            changed = ungroup_item_heads(&tree, &mut text, grammar);
        }
        if !changed {
            tree.root_node().walk_preorder(|node| {
                if node.kind() == "tuple_expr"
                    && let Some(head) = grouped_constructor(tree.root_node(), node, &text)
                {
                    // Blank the grouping only. The constructor starts at the real identifier.
                    blank_group(&mut text, node.byte_range(), head.byte_range());
                    changed = true;
                }
                // Only a layer member can put a cleanup action on the following line.
                let cleanup = matches!(node.kind(), "defer" | "errdefer");
                if cleanup
                    && node
                        .parent()
                        .and_then(|p| p.parent())
                        .is_some_and(|p| p.kind() == "layer_item")
                {
                    return false;
                }
                if (cleanup || matches!(node.kind(), "fail" | "try"))
                    && !node.is_missing()
                    && (text[node.end_byte()..].starts_with('.')
                        || node
                            .parent()
                            .and_then(NodeExt::first_named)
                            .is_some_and(|arg| {
                                arg.start_position().row > node.end_position().row
                                    || (cleanup && text[arg.start_byte()..].starts_with('.'))
                            }))
                {
                    let start = node.start_byte();
                    text.to_mut().replace_range(start..start + 1, "_");
                    changed = true;
                }
                true
            });
        }
        if !changed {
            return Some(tree);
        }
    }
}

fn blank_group(
    text: &mut Cow<'_, str>,
    group: std::ops::Range<usize>,
    head: std::ops::Range<usize>,
) {
    for range in [group.start..head.start, head.end..group.end] {
        let bare = text[range.clone()].replace(['(', ')'], " ");
        text.to_mut().replace_range(range, &bare);
    }
}

// Grouping a service can put the entire layer inside ERROR. Locate the head by
// its tokens, then parse it as a type so we never strip a tuple or type argument.
fn ungroup_item_heads(
    tree: &Tree,
    text: &mut Cow<'_, str>,
    grammar: &tree_sitter::Language,
) -> bool {
    let mut layer = false;
    let mut expect_path = false;
    let mut depth = 0;
    let mut group = None;
    let mut changed = false;
    tree.root_node().walk_preorder(|node| {
        if expect_path && node.kind() == "type_parameters" {
            return false;
        }
        if node.child_count() != 0 || node.is_extra() || node.is_missing() {
            return true;
        }
        let kind = node.kind();
        if depth == 0 {
            if kind == "("
                && (expect_path
                    || node.ancestors().any(|list| {
                        list.kind() == "brace_list"
                            && list
                                .parent()
                                .is_some_and(|p| matches!(p.kind(), "bundle_item" | "layer_item"))
                    }))
            {
                group = Some(node.start_byte());
            }
            match kind {
                "layer" => layer = true,
                "{" | "=" => layer = false,
                _ => {}
            }
            expect_path = matches!(kind, "impl" | "default") || layer && matches!(kind, ":" | ",");
        }
        if kind == "(" {
            depth += 1;
        } else if kind == ")" && depth > 0 {
            depth -= 1;
            if depth == 0
                && let Some(start) = group.take()
            {
                let range = start..node.end_byte();
                let prefix = "type T = ";
                let probe = format!("{prefix}{}", &text[range.clone()]);
                if let Some(parsed) = parse_tree(grammar, &probe)
                    && !parsed.root_node().has_error()
                    && let Some(ty) = parsed
                        .root_node()
                        .first_named()
                        .and_then(|n| n.child_by_field_name("value"))
                    && let head = ungroup(ty)
                    && matches!(head.kind(), "type_path" | "scalar_type")
                {
                    let at = |pos| start + pos - prefix.len();
                    blank_group(text, range, at(head.start_byte())..at(head.end_byte()));
                    changed = true;
                }
            }
        }
        true
    });
    changed
}

// A same-line brace can construct (Packet) { value } or (Package) { ... }.
// A control-flow body such as if (ready) { ... } is not a constructor.
fn grouped_constructor<'t>(root: Node<'t>, node: Node<'t>, text: &str) -> Option<Node<'t>> {
    let rest = text[node.end_byte()..].trim_start_matches([' ', '\t', '\x0b', '\x0c']);
    if !rest.starts_with('{') || node.has_error() {
        return None;
    }
    let start = text.len() - rest.len();
    let block = root.descendant_for_byte_range(start, start + 1)?.parent()?;
    if block.kind() != "block"
        || block.has_child_kind("=>")
        || block
            .parent()
            .is_some_and(|p| p.kind() == "if_expr" || p.body() == Some(block))
    {
        return None;
    }
    let head = ungroup(node);
    matches!(head.kind(), "path" | "implicit_variant" | "member_expr").then_some(head)
}

// In `f { x => x } + 1` the detached expression starts with a block but is not itself a block.
fn starts_closure(expr: Node<'_>, src: &str) -> bool {
    let start = expr.start_byte();
    src.as_bytes().get(start) == Some(&b'{')
        && expr
            .descendant_for_byte_range(start, start + 1)
            .and_then(|brace| brace.parent())
            .is_some_and(|block| block.kind() == "block" && block.has_child_kind("=>"))
}

// A brace call without parentheses can split into two expressions or look like struct fields.
fn detached_callee<'t>(brace: Node<'t>, src: &str) -> Option<Node<'t>> {
    let parent = brace.parent()?;
    let call = match parent.kind() {
        "block" if parent.has_child_kind("=>") => {
            let expr = parent
                .ancestors()
                .take_while(|p| p.start_byte() == brace.start_byte())
                .last()
                .unwrap_or(parent);
            let call = expr.prev_named_sibling()?;
            if !(call.is_error()
                || (matches!(expr.kind(), "statement" | "argument") && expr.kind() == call.kind()))
            {
                return None;
            }
            // (f) is still a path, whereas f() already has an argument list.
            if call.text(src).ends_with(';')
                || (call.text(src).ends_with(')')
                    && !call
                        .descendant_for_byte_range(call.end_byte() - 1, call.end_byte())
                        .and_then(|close| close.parent())
                        .is_some_and(|group| ungroup(group).kind() == "path"))
            {
                return None;
            }
            call
        }
        "construct_expr" | "ERROR"
            if parent.has_error()
                && ((parent.is_error()
                    && parent.next_sibling().is_some_and(|s| s.kind() == "=>"))
                    || parent
                        .child_iter()
                        .any(|s| s.is_error() && s.has_child_kind("=>"))) =>
        {
            brace.prev_named_sibling().filter(|s| {
                matches!(
                    s.kind(),
                    "path" | "member_expr" | "applied_member_expr" | "applied_head"
                )
            })?
        }
        _ => return None,
    };
    (call.end_position().row == brace.start_position().row
        && src[call.end_byte()..brace.start_byte()].trim().is_empty())
    .then_some(call)
}

// The grammar permits any postfix before '<'. Blood specializes only a same-line name.
fn comparison_angle(expr: Node<'_>) -> Option<usize> {
    let head = expr.first_named()?;
    let args = expr.child_iter().find(|n| n.kind() == "type_arguments")?;
    let named = matches!(head.kind(), "member_expr" | "applied_member_expr")
        || (head.kind() == "primary"
            && head
                .first_named()
                .is_some_and(|n| matches!(n.kind(), "path" | "dollar_hole")));
    (!args.has_error()
        && !expr.has_child_kind("::")
        && (!named || args.start_position().row > head.end_position().row))
        .then_some(args.start_byte())
}

// Before a newline-leading second block, `is .V { x }` binds x but `is .V\n{ x }` runs x.
fn detached_body(control: Node<'_>) -> Option<Node<'_>> {
    let body = control
        .child_by_field_name("then")
        .or_else(|| control.body())?;
    let condition = control.child_by_field_name("condition")?;
    if condition.end_position().row == body.start_position().row {
        return None;
    }
    // The closing brace can belong to a pattern nested in a break or return operand.
    let end = condition.end_byte();
    let tail = condition
        .descendant_for_byte_range(end.checked_sub(1)?, end)?
        .parent()?;
    if tail.kind() != "construct_expr" || !references::in_pattern(tail) || tail.has_child_kind(",")
    {
        return None;
    }
    let head = tail.first_named()?;
    let brace = tail.child_iter().find(|n| n.kind() == "{")?;
    for field in tail
        .named_child_iter()
        .filter(|n| n.kind() == "field_initializer")
    {
        if head.end_position().row == brace.start_position().row
            || field.has_child_kind(":")
            || field.has_child_kind("spread")
        {
            return None;
        }
    }
    Some(tail)
}

fn ends_specialization(op: Node<'_>, src: &str, grammar: &tree_sitter::Language) -> bool {
    let Some(parent) = op.parent() else {
        return false;
    };
    // Validate the apparent comparisons in `f<T>\narg` and `f<T> { x => x }` as a call.
    if !parent.child_by_field_name("right").is_some_and(|rhs| {
        rhs.start_position().row > op.end_position().row || starts_closure(rhs, src)
    }) {
        return false;
    }
    let Some(statement) = op.ancestors().find(|n| n.kind() == "statement") else {
        return false;
    };
    let prefix = &src[statement.start_byte()..op.end_byte()];
    if !prefix.contains('<') {
        return false;
    }
    let call = format!("fn f() {{ {prefix}() }}");
    let open = call.len() - "() }".len();
    parse_tree(grammar, &call).is_some_and(|tree| {
        tree.root_node()
            .descendant_for_byte_range(open, open + 1)
            .and_then(|n| n.parent())
            .is_some_and(|p| {
                p.kind() == "generic_call_expr" && !p.has_error() && comparison_angle(p).is_none()
            })
    })
}

#[derive(PartialEq)]
enum TypeLink {
    Sequence,
    Arguments(Vec<usize>),
    Parameter {
        index: usize,
        default: Option<usize>,
    },
}

#[derive(Default, PartialEq)]
struct FileFacts {
    owners: BTreeSet<usize>,
    // A record field can lead to another named type. Variants and scalar fields stop here.
    members: BTreeMap<usize, BTreeMap<String, Option<usize>>>,
    constant_types: BTreeMap<usize, usize>,
    type_links: BTreeMap<usize, TypeLink>,
    item_paths: BTreeSet<usize>,
    dotted_calls: BTreeSet<usize>,
    // Dotted declarations bind outside their lexical namespace.
    lexical: BTreeMap<usize, String>,
    explicit: BTreeMap<usize, String>,
    // Only files with an implicit opening namespace can change scope on a batch edit.
    implicit: Option<(&'static str, Box<str>)>,
}

impl FileFacts {
    // Keep type argument sites, rather than names: each argument resolves in its own file.
    fn type_site(
        &mut self,
        ty: Node<'_>,
        source: &str,
        params: &[(&str, Option<usize>)],
    ) -> Option<usize> {
        let ty = ungroup(ty);
        ty.walk_preorder(|path| {
            // Blood binds a bare type parameter even when it is spelled like a scalar.
            let name = matches!(path.kind(), "scalar_type" | "type_path")
                .then(|| path.text(source).trim_start_matches("r#"));
            if let Some(index) = params.iter().position(|(p, _)| Some(*p) == name) {
                self.type_links.insert(
                    path.start_byte(),
                    TypeLink::Parameter {
                        index,
                        default: params[index].1,
                    },
                );
                return false;
            }
            if path.kind() == "array_type" || name == Some("str") {
                self.type_links
                    .insert(path.start_byte(), TypeLink::Sequence);
                return false;
            }
            if path.kind() != "type_path" {
                return true;
            }
            if let Some(args) = path
                .named_child_iter()
                .flat_map(NodeExt::named_child_iter)
                .find(|n| n.kind() == "type_arguments")
            {
                let sites = args
                    .named_child_iter()
                    .filter(|n| !n.is_extra())
                    .map(|arg| ungroup(arg).start_byte())
                    .collect();
                self.type_links
                    .insert(path.start_byte(), TypeLink::Arguments(sites));
            }
            true
        });
        (ty.kind() == "type_path" || self.type_links.contains_key(&ty.start_byte()))
            .then_some(ty.start_byte())
    }
}

impl Language for BloodLang {
    type FileData = FileFacts;
    type State = ();

    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn grammar(&self, _: &Path) -> tree_sitter::Language {
        tree_sitter_blood::LANGUAGE.into()
    }

    fn parse_source(&self, path: &Path, source: &str) -> Option<Tree> {
        let grammar = self.grammar(path);
        let mut tree = parse_input(&grammar, source)?;
        let mut text = Cow::Borrowed(source);
        let mut edits = Vec::new();
        // The grammar can split a trailing closure or join two expressions without an error.
        loop {
            let mut changed = false;
            let mut after_let = false;
            let mut type_header = false;
            let mut insertions = Vec::new();
            tree.root_node().walk_preorder(|node| {
                // Grammar 0.1 requires an argument list for both `f { x => ... }` and `use(f<T>)`.
                let range = node.byte_range();
                if node.kind() == "{"
                    && let Some(call) = detached_callee(node, &text)
                {
                    insertions.push((call, "()"));
                } else if matches!(
                    node.kind(),
                    "generic_call_expr" | "applied_head" | "applied_member_expr"
                ) && let Some(open) = comparison_angle(node)
                {
                    // Force comparison precedence. Hash the original '<' and its leading newline.
                    text.to_mut().replace_range(open..open + 1, ">");
                    changed = true;
                } else if matches!(node.kind(), "call_expr" | "generic_call_expr")
                    && trailing_pipe(&text[range.end..])
                {
                    // A synthetic infix lets the grammar parse the closure as a single operand.
                    insertions.push((node, "+"));
                } else if matches!(node.kind(), ">" | ">>")
                    && ends_specialization(node, &text, &grammar)
                {
                    insertions.push((node, "()"));
                } else if node.kind() == "type_arguments"
                    && !node.has_error()
                    && node.parent().is_some_and(|p| p.is_error())
                {
                    let tail = text[range.end..].trim_start_matches([' ', '\t']);
                    if tail.is_empty()
                        || tail.starts_with([')', ']', '}', ',', ';', '\r', '\n'])
                        || tail.starts_with("//")
                    {
                        insertions.push((node, "()"));
                    }
                } else if node.kind() == "["
                    && node.parent().is_some_and(|p| p.kind() == "index_expr")
                    && skip_trivia(&text[range.end..]).starts_with("..=")
                {
                    // The grammar needs a lower bound to recognize the inclusive operator.
                    insertions.push((node, "0"));
                } else if node.kind() == "view"
                    && let Some(ty) = node.parent().filter(|p| p.kind() == "view_type")
                    && ty
                        .first_named()
                        .is_some_and(|arg| arg.start_position().row > node.end_position().row)
                {
                    // The borrow modifier cannot cross a line break: (view\nstr) is a tuple.
                    insertions.push((node, ","));
                } else if let Some(left) = match node.kind() {
                    "if_expr" | "while_expr" => detached_body(node),
                    // Postfix catch cannot cross a newline; explicit try/catch can.
                    "as" | "catch" => node
                        .parent()
                        .filter(|p| matches!(p.kind(), "cast_expr" | "catch_expr"))
                        .and_then(NodeExt::first_named)
                        .filter(|left| left.end_position().row < node.start_position().row),
                    // A block on the next line is neither constructor fields nor a closure.
                    "block" => node
                        .parent()
                        .filter(|p| p.kind() == "call_block_expr")
                        .and_then(|p| p.child_by_field_name("function"))
                        .filter(|call| call.end_position().row < node.start_position().row),
                    "{" => node
                        .parent()
                        .filter(|p| p.kind() == "construct_expr")
                        .and_then(NodeExt::first_named)
                        .filter(|head| {
                            head.end_position().row < node.start_position().row
                                && significant_gap(*head, node, text.as_bytes()).is_some()
                        }),
                    "|" | "-" | "is" => node
                        .parent()
                        .and_then(|p| p.child_by_field_name("left"))
                        .filter(|left| significant_gap(*left, node, text.as_bytes()).is_some()),
                    _ => None,
                } && let Some(sep) = node.ancestors().find_map(|p| match p.kind() {
                    "argument" | "list_expr" | "tuple_expr" | "field_initializer" => Some(","),
                    "statement" => Some(";"),
                    _ => None,
                }) && !text[left.end_byte()..].starts_with(sep)
                {
                    insertions.push((left, sep));
                }
                if node.child_count() == 0 && !node.is_extra() && !node.is_missing() {
                    match node.kind() {
                        "struct" | "enum" | "trait" => type_header = true,
                        "{" | "where" => type_header = false,
                        _ => {}
                    }
                    if type_header
                        && node.kind() == "="
                        && let Some(error) = node.parent().filter(Node::is_error)
                        && let Some(param) = error
                            .parent()
                            .filter(|n| n.kind() == "type_parameter")
                            .or_else(|| {
                                error
                                    .prev_named_sibling()
                                    .filter(|n| n.kind() == "type_parameter")
                            })
                    {
                        // Parse a generic default as one more type bound; hash the original '='.
                        let sep = if param.has_child_kind(":") { "+" } else { ":" };
                        text.to_mut().replace_range(range, sep);
                        changed = true;
                    } else if node.kind() == "pin"
                        && node.parent().is_some_and(|p| p.is_error())
                        && text[..range.start].ends_with(|c: char| c == '_' || c.is_alphanumeric())
                    {
                        // Keep g@#abcd in one token so the original pin participates in drift.
                        text.to_mut()
                            .replace_range(range.start..range.start + 2, "__");
                        changed = true;
                    } else if node.kind() == "view"
                        && node.parent().is_some_and(|p| p.kind() == "argument")
                    {
                        // Blood allows a variable named view but has no view argument binder.
                        text.to_mut().replace_range(range, "_iew");
                        changed = true;
                    } else if after_let && node.kind() == "assert" {
                        // Keep the pattern distinct from a plain let without shifting offsets.
                        text.to_mut().replace_range(node.byte_range(), "!     ");
                        changed = true;
                    } else if matches!(node.kind(), "test" | "prop")
                        && node.parent().is_some_and(|p| p.has_error())
                    {
                        let rest = skip_trivia(&text[node.end_byte()..]);
                        if let Some(title) = padded_title(rest) {
                            let start = text.len() - rest.len();
                            text.to_mut()
                                .replace_range(start..start + title.len(), &title);
                            changed = true;
                        }
                    }
                    after_let = node.kind() == "let";
                }
                true
            });
            // A call can contain another recovery. Edit right to left, not in tree order.
            insertions.sort_unstable_by_key(|(node, _)| node.end_byte());
            for (after, syntax) in insertions.into_iter().rev() {
                let byte = after.end_byte();
                let point = after.end_position();
                text.to_mut().insert_str(byte, syntax);
                edits.push(InputEdit {
                    start_byte: byte,
                    old_end_byte: byte + syntax.len(),
                    new_end_byte: byte,
                    start_position: point,
                    old_end_position: Point::new(point.row, point.column + syntax.len()),
                    new_end_position: point,
                });
                changed = true;
            }
            if !changed {
                break;
            }
            tree = parse_input(&grammar, &text)?;
        }
        // Use the same interpolation tree for references, verifier bodies and labels.
        if let Some(expanded) = references::expose_interpolations(&tree, &text)
            && let Some(parsed) = self.parse_source(path, &expanded)
            && (tree.root_node().has_error() || !parsed.root_node().has_error())
        {
            tree = parsed;
        }
        // Collapse synthetic syntax. All real tokens keep their original ranges.
        for edit in edits.iter().rev() {
            tree.edit(edit);
        }
        Some(tree)
    }

    fn syntax(&self) -> &'static SyntaxRules {
        &SyntaxRules {
            comment_kinds: &["line_comment", "doc_comment"],
            label_scope_kinds: &["fn_item", "test_item"],
            anonymous_scope_kinds: &["closure"],
            hidden_literal_kinds: &[
                "string_content",
                "escape_sequence",
                "raw_string",
                "block_string",
                "bytes_string",
                "c_string",
                "char",
            ],
            signature_mode: |kind| match kind {
                DeclKind::TypeAlias => SignatureMode::TypeExpr,
                _ => SignatureMode::Contract,
            },
            hash_contract: Some(|node, source| hash_tokens(node, source, true)),
            hash_body: Some(|node, source| hash_tokens(node, source, false)),
        }
    }

    fn classify_path(&self, path: &RepoPath, models: &ModelStore) -> Role {
        models
            .get::<manifest::BloodModel>()
            .data
            .classify(path, models.checkout_root())
            .0
    }

    fn extract(&self, file: &RepoPath, source: &str, tree: &Tree) -> Extracted<FileFacts> {
        let default = if file.starts_with("std/") { "std" } else { "" };
        self.extract_in(file, source, tree, default)
    }

    fn rebind(
        &self,
        file: &RepoPath,
        models: &ModelStore,
        data: &FileFacts,
    ) -> Option<Extracted<FileFacts>> {
        let (current, source) = data.implicit.as_ref()?;
        let (_, default) = models
            .get::<manifest::BloodModel>()
            .data
            .classify(file, models.checkout_root());
        if *current == default {
            return None;
        }
        let tree = self.parse_source(Path::new(file.as_str()), source)?;
        Some(self.extract_in(file, source, &tree, default))
    }

    fn link_declarations(&self, cx: &ResolveCx<'_, Self>) -> Vec<(String, Vec<SymbolSpan>)> {
        let mut pending = Vec::new();
        for (file, role, facts) in cx.slot_files().filter(|(_, _, f)| !f.explicit.is_empty()) {
            let spans = cx.files.file_all_spans(file);
            for (i, decl) in spans.iter().enumerate() {
                if let Some(written) = facts.explicit.get(&decl.bytes.start)
                    && decl.as_decl().is_some()
                {
                    pending.push((written.as_str(), spans, i, role == Role::Test));
                }
            }
        }
        // Each owner is a shorter prefix. Finish its visibility before linking its children.
        pending.sort_unstable_by_key(|(written, ..)| written.len());
        let mut homes = BTreeMap::new();
        let mut changes = BTreeMap::new();
        for (written, spans, i, test) in pending {
            let decl = &spans[i];
            let mut module = written;
            let mut limit = 0;
            while module.len() > limit {
                let Some((_, home)) = references::owner_at(cx, decl, module, test, |s| {
                    homes
                        .get(&(s.file.as_str(), s.bytes.start))
                        .copied()
                        .unwrap_or(&s.module_path)
                }) else {
                    break;
                };
                limit = limit.max(home.len());
                module = module.rsplit_once("::").map_or("", |(ns, _)| ns);
            }
            homes.insert((decl.file.as_str(), decl.bytes.start), module);
            if module == decl.module_path {
                continue;
            }
            let output = changes
                .entry(decl.file.as_str())
                .or_insert_with(|| spans.to_vec());
            for span in output[i..]
                .iter_mut()
                .take_while(|s| decl.bytes.contains(s.bytes))
            {
                let top_level = span.bytes == decl.bytes;
                let Some(meta) = span.as_decl_mut() else {
                    continue;
                };
                let name = meta.canonical[module.len()..]
                    .trim_start_matches("::")
                    .to_owned();
                if top_level && !meta.is_public {
                    meta.restricted_visibility = !name.contains("::");
                }
                if matches!(meta.kind, DeclKind::Function | DeclKind::Method) {
                    meta.kind = if name.contains("::") {
                        DeclKind::Method
                    } else {
                        DeclKind::Function
                    };
                }
                module.clone_into(&mut span.module_path);
                span.qualified = name;
            }
        }
        changes
            .into_iter()
            .map(|(file, spans)| (file.to_owned(), spans))
            .collect()
    }

    fn resolve(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        references::resolve(cx, span, import)
    }

    fn import_names(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
    ) -> Option<BTreeSet<String>> {
        let import = span.import_ref()?;
        let resolved = self.resolve(cx, span, import).resolution;
        if !resolved.external.is_empty() {
            return Some(BTreeSet::from([import
                .specifier
                .rsplit('.')
                .next()?
                .to_owned()]));
        }
        Some(resolved.names.into_values().flatten().collect())
    }
}

impl BloodLang {
    fn extract_in(
        self,
        file: &RepoPath,
        source: &str,
        tree: &Tree,
        default: &'static str,
    ) -> Extracted<FileFacts> {
        let path = Path::new(file.as_str());
        let mut out = SpanBuilder::new(self.syntax(), path, String::new(), source);
        let root = tree.root_node();
        let mut namespace = default.to_owned();
        let mut facts = FileFacts::default();
        if root
            .first_named()
            .is_some_and(|n| n.kind() != "namespace_item")
        {
            facts.implicit = Some((default, source.into()));
        }
        let local = local_companions(root, source, default, &mut facts);
        let mut implementations = BTreeMap::new();
        let mut tests = Vec::new();
        for item in root.named_child_iter().filter(|n| !n.is_extra()) {
            if item.kind() == "namespace_item" {
                // A namespace scopes declarations, but isn't a definition of a same-named type.
                namespace = identifiers(item, source).join("::");
                continue;
            }
            let (module, name) =
                declaration_name(item, source, &namespace, local.contains(&item.id()));
            if module != namespace && !name.contains("::") {
                facts.explicit.insert(item.start_byte(), module.clone());
            }
            references::collect(&mut out, item, &namespace, &module, &name, &mut facts);
            if item.kind() == "test_item" {
                tests.push((item, module, name));
                continue;
            }
            push_declaration(&mut out, item, &module, &name, true);
            if matches!(
                item.kind(),
                "service_item" | "layer_item" | "trait_item" | "impl_item"
            ) {
                let public = !item.has_child_eq(source, "visibility", "priv");
                for member in item
                    .named_child_iter()
                    .filter(|n| matches!(n.kind(), "fn_item" | "const_item"))
                {
                    let member_name = identifiers(member, source).join("::");
                    if !name.is_empty() && matches!(item.kind(), "layer_item" | "impl_item") {
                        implementations
                            .insert(member.start_byte(), item.kind().trim_end_matches("_item"));
                    }
                    push_declaration(
                        &mut out,
                        member,
                        &module,
                        &qualify(&name, &member_name),
                        public,
                    );
                }
            }
        }
        if tests.is_empty() && implementations.is_empty() {
            return Extracted::new(out.finish(), facts);
        }
        // Blood reserves service and trait paths, but not implementation or test names.
        let mut names: BTreeSet<_> = out
            .spans_mut()
            .iter()
            .filter(|s| !s.is_import() && !implementations.contains_key(&s.bytes.start))
            .map(|s| s.canonical_name().into_owned())
            .collect();
        for op in out.spans_mut() {
            let Some(kind) = implementations.get(&op.bytes.start) else {
                continue;
            };
            if op.is_import() || names.insert(op.canonical_name().into_owned()) {
                continue;
            }
            let (owner, leaf) = op.qualified.rsplit_once("::").unwrap();
            let mut name = format!("{owner}::{kind}::{leaf}");
            let mut n = 2;
            while !names.insert(qualify(&op.module_path, &name)) {
                name = format!("{owner}::{kind}_{n}::{leaf}");
                n += 1;
            }
            op.as_decl_mut().unwrap().canonical = qualify(&op.module_path, &name);
            op.qualified = name;
        }
        for (test, module, slug) in tests {
            let mut name = slug.clone();
            let mut n = 1;
            while !names.insert(qualify(&module, &name)) {
                name = if n == 1 {
                    qualify("test", &slug)
                } else {
                    format!("test::{slug}_{n}")
                };
                n += 1;
            }
            push_declaration(&mut out, test, &module, &name, true);
        }
        Extracted::new(out.finish(), facts)
    }
}

fn identifier<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    if node.is_missing() || !matches!(node.kind(), "identifier" | "raw_identifier") {
        return None;
    }
    let text = node.text(source);
    (text != "_").then(|| text.trim_start_matches("r#"))
}

fn skip_trivia(mut src: &str) -> &str {
    src = src.trim_start();
    while src.starts_with("//") {
        src = src
            .split_once(['\r', '\n'])
            .map_or("", |(_, rest)| rest.trim_start());
    }
    src
}

fn raw_string_len(text: &str) -> Option<usize> {
    let rest = text.strip_prefix('r')?;
    let hashes = &rest[..rest.bytes().take_while(|&b| b == b'#').count()];
    let inner = rest[hashes.len()..].strip_prefix('"')?;
    Some(3 + 2 * hashes.len() + inner.find(&format!("\"{hashes}"))?)
}

// The text following '$' is either another dollar, a balanced hole, or ordinary text.
// Titles keep the whole hole verbatim; block strings expose it to the parser.
fn interpolation_len(tail: &str) -> Option<usize> {
    if tail.starts_with('{') {
        framed_len(tail)
    } else {
        Some(usize::from(tail.starts_with('$')))
    }
}

fn framed_len(tail: &str) -> Option<usize> {
    enum Frame {
        Hole,
        Text,
        Block,
        Bytes,
        Char,
    }
    use Frame::*;

    let bytes = tail.as_bytes();
    let (frame, mut i) = match bytes {
        [b'{', ..] => (Hole, 1),
        [b'b' | b'c', b'"', ..] => (Bytes, 2),
        [b'"', b'"', b'"', ..] => (Block, 3),
        [b'"', ..] => (Text, 1),
        _ => return None,
    };
    let mut closing = vec![frame];
    while let Some(frame) = closing.last() {
        let byte = *bytes.get(i)?;
        match (frame, byte) {
            (_, b'\\') => i += 1,
            (Text | Block, b'$') => match bytes.get(i + 1) {
                Some(b'$') => i += 1,
                Some(b'{') => {
                    closing.push(Hole);
                    i += 1;
                }
                _ => {}
            },
            (Hole, b'{') => closing.push(Hole),
            (Hole, b'r' | b'b' | b'c') => {
                // A trailing letter in a tag, including r#r, is not a literal prefix.
                let prev = bytes[i - 1];
                if prev.is_ascii()
                    && !prev.is_ascii_alphanumeric()
                    && prev != b'_'
                    && !tail[..i].ends_with("r#")
                {
                    if byte == b'r' {
                        if let Some(len) = raw_string_len(&tail[i..]) {
                            i += len - 1;
                        }
                    } else if bytes.get(i + 1) == Some(&b'"') {
                        closing.push(Bytes);
                        i += 1;
                    }
                }
            }
            (Hole | Block, b'"') if tail[i..].starts_with("\"\"\"") => {
                if matches!(frame, Block) {
                    closing.pop();
                } else {
                    closing.push(Block);
                }
                i += 2;
            }
            (Hole, b'"') => closing.push(Text),
            (Hole, b'\'') => closing.push(Char),
            (Hole, b'}') | (Text | Bytes, b'"') | (Char, b'\'') => {
                closing.pop();
            }
            _ => {}
        }
        i += 1;
    }
    Some(i)
}

// Grammar 0.1 requires an ordinary string. Mask delimiters, not newlines or source positions.
fn padded_title(text: &str) -> Option<String> {
    let mask = |len| {
        let inner = text[1..len - 1].replace(['"', '\\', '$'], " ");
        format!("\"{inner}\"")
    };
    if let Some(len) = raw_string_len(text) {
        return Some(mask(len));
    }
    text.strip_prefix('"')?;
    let len = framed_len(text)?;
    (text.starts_with("\"\"\"") || text[..len].contains('$')).then(|| mask(len))
}

// Manifests and test titles are data. Decode escapes, but never evaluate interpolation.
fn literal(node: Node<'_>, src: &str) -> Option<String> {
    if !matches!(node.kind(), "raw_string" | "string" | "block_string") {
        return None;
    }
    let text = node.text(src);
    if let Some(raw) = text.strip_prefix('r') {
        return Some(strip_quotes(raw.trim_matches('#')).to_owned());
    }
    let normalized;
    let (content, margin) = if let Some(block) = text.strip_prefix("\"\"\"") {
        // The closing line defines the margin, not the least-indented content line.
        normalized = block
            .strip_suffix("\"\"\"")?
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let (body, margin) = normalized.rsplit_once('\n')?;
        (body.split_once('\n').map_or("", |(_, text)| text), margin)
    } else {
        (strip_quotes(text), "")
    };
    let mut value = String::new();
    let mut chars = content.chars();
    let mut indent = margin.chars();
    while let Some(ch) = chars.next() {
        // Only outer line breaks restart indentation, not newlines inside a hole.
        if ch == '\n' {
            indent = margin.chars();
        } else if let Some(expected) = indent.next() {
            if ch != expected {
                return None;
            }
            continue;
        }
        if ch == '$' {
            value.push('$');
            let rest = chars.as_str();
            let len = interpolation_len(rest)?;
            if rest.starts_with('{') {
                value.push_str(&rest[..len]);
            }
            chars = rest[len..].chars();
            continue;
        }
        value.push(match ch {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '0' => '\0',
                'x' => char::from(
                    (chars.next()?.to_digit(16)? * 16 + chars.next()?.to_digit(16)?) as u8,
                ),
                'u' if chars.as_str().starts_with('{') => {
                    chars.next();
                    let digits: String = chars.by_ref().take_while(|&c| c != '}').collect();
                    char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
                }
                c => c,
            },
            c => c,
        });
    }
    Some(value)
}

fn identifiers<'a>(node: Node<'_>, source: &'a str) -> Vec<&'a str> {
    node.named_child_iter()
        .filter_map(|child| {
            let id = match child.kind() {
                "path_segment" | "type_segment" => child.first_named()?,
                _ => child,
            };
            identifier(id, source)
        })
        .collect()
}

// A lowercase owner can itself be a forward-declared companion. Don't publish an
// absolute name while the declaration could still bind to its lexical namespace.
fn local_companions(
    root: Node<'_>,
    source: &str,
    default: &str,
    facts: &mut FileFacts,
) -> BTreeSet<usize> {
    struct Candidate {
        namespace: String,
        written: String,
        full: String,
        owner: bool,
        id: usize,
    }

    let mut namespace = default.to_owned();
    let mut types = BTreeSet::new();
    let mut local = BTreeSet::new();
    let mut pending = Vec::new();
    for item in root.named_child_iter().filter(|n| !n.is_extra()) {
        if item.kind() == "namespace_item" {
            namespace = identifiers(item, source).join("::");
            continue;
        }
        let owner = matches!(
            item.kind(),
            "struct_item" | "enum_item" | "trait_item" | "service_item"
        ) || (item.kind() == "type_item" && item.has_child_kind("where"));
        if owner {
            facts.owners.insert(item.start_byte());
        }
        if item.kind() == "const_item"
            && let Some(ty) = item.child_by_field_name("type")
            && let Some(start) = facts.type_site(ty, source, &[])
        {
            facts.constant_types.insert(item.start_byte(), start);
        }
        if matches!(item.kind(), "enum_item" | "struct_item") {
            let mut params = Vec::new();
            for param in type_parameters(item) {
                if let Some(name) = param
                    .child_by_field_name("name")
                    .and_then(|id| identifier(id, source))
                {
                    let default = type_default(param, source)
                        .and_then(|ty| facts.type_site(ty, source, &params));
                    params.push((name, default));
                }
            }
            let members = item
                .named_child_iter()
                .filter(|n| matches!(n.kind(), "variant" | "field"))
                .filter_map(|v| {
                    let name = identifier(v.child_by_field_name("name")?, source)?;
                    let site = v
                        .child_by_field_name("type")
                        .and_then(|ty| facts.type_site(ty, source, &params));
                    Some((name.to_owned(), site))
                })
                .collect();
            facts.members.insert(item.start_byte(), members);
        }
        let parts = identifiers(item, source);
        if parts.len() > 1 {
            facts.lexical.insert(item.start_byte(), namespace.clone());
        }
        if parts.len() > 1
            && !namespace.is_empty()
            && !parts[0].starts_with(|c: char| c.is_ascii_uppercase())
        {
            let written = parts.join("::");
            pending.push(Candidate {
                namespace: namespace.clone(),
                full: qualify(&namespace, &written),
                written,
                owner,
                id: item.id(),
            });
        } else if owner {
            types.insert(qualify(&namespace, &parts.join("::")));
        }
    }
    pending.sort_by(|a, b| (&a.namespace, &a.written).cmp(&(&b.namespace, &b.written)));
    while !pending.is_empty() {
        let mut possible = BTreeMap::<_, Vec<_>>::new();
        for (i, p) in pending.iter().enumerate().filter(|(_, p)| p.owner) {
            possible.entry(p.written.clone()).or_default().push(i);
            possible.entry(p.full.clone()).or_default().push(i);
        }
        let before = pending.len();
        pending.retain(|p| {
            let (key, _) = p.full.rsplit_once("::").unwrap();
            let relative = types.contains(key);
            if relative {
                local.insert(p.id);
            } else if possible.contains_key(key) {
                return true;
            }
            if p.owner {
                types.insert(if relative { &p.full } else { &p.written }.clone());
            }
            false
        });
        if before == pending.len() {
            // Break the lexical first in a sink cycle, not an upstream dependent.
            let mut deps = petgraph::graphmap::DiGraphMap::<usize, ()>::new();
            for (i, p) in pending.iter().enumerate() {
                let (key, _) = p.full.rsplit_once("::").unwrap();
                for &owner in &possible[key] {
                    deps.add_edge(i, owner, ());
                }
            }
            let cycles = petgraph::algo::kosaraju_scc(&deps);
            let first = *cycles[0].iter().min().unwrap();
            types.insert(pending.remove(first).written);
        }
    }
    local
}

fn array_length(literal: &str) -> String {
    let raw = literal
        .split('u')
        .next()
        .unwrap()
        .replace('_', "")
        .to_ascii_lowercase();
    let (digits, radix) = match raw.get(..2) {
        Some("0x") => (&raw[2..], 16),
        Some("0b") => (&raw[2..], 2),
        Some("0o") => (&raw[2..], 8),
        _ => (raw.as_str(), 10),
    };
    u32::from_str_radix(digits, radix).map_or(raw, |n| n.to_string())
}

fn grouping(node: Node<'_>) -> bool {
    node.kind() == "primary"
        || (matches!(node.kind(), "tuple_type" | "tuple_expr")
            && !node.has_child_kind(",")
            && node.named_child_iter().filter(|n| !n.is_extra()).count() == 1)
}

fn ungroup(mut node: Node<'_>) -> Node<'_> {
    while grouping(node) {
        let Some(inner) = node.first_named() else {
            break;
        };
        node = inner;
    }
    node
}

fn type_default<'t>(param: Node<'t>, source: &str) -> Option<Node<'t>> {
    param
        .child_iter()
        .skip_while(|t| t.text(source) != "=")
        .find(|t| t.is_named() && !t.is_extra())
}

fn type_parameters(item: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    item.named_child_iter()
        .filter(|n| n.kind() == "type_parameters")
        .flat_map(NodeExt::named_child_iter)
        .filter(|n| n.kind() == "type_parameter")
}

// Use Blood's Trait_for_Type marker, including concrete type arguments.
fn impl_slug(ty: Node<'_>, source: &str) -> String {
    let generics: Vec<_> = ty
        .parent()
        .into_iter()
        .flat_map(type_parameters)
        .filter_map(|p| identifier(p.child_by_field_name("name")?, source))
        .collect();
    let mut parts = Vec::new();
    let mut fallback = false;
    ty.walk_preorder(|n| {
        if n.is_extra() {
            return false;
        }
        match n.kind() {
            "view_type"
            | "fn_type"
            | "closure_type"
            | "single_closure_type"
            | "pipe_closure_type"
            | "dyn_type"
            | "dollar_hole" => {
                fallback = true;
                return false;
            }
            "type_segment"
                if n.prev_named_sibling().is_none()
                    && n.has_child_kind("type_arguments")
                    && n.first_named().is_some_and(|id| id.text(source) == "simd") =>
            {
                fallback = true;
                return false;
            }
            "type_arguments"
                if n.parent()
                    .filter(|segment| segment.prev_named_sibling().is_none())
                    .and_then(NodeExt::first_named)
                    .map(|id| id.text(source))
                    != Some("buf")
                    && n.named_child_iter().filter(|t| !t.is_extra()).all(|t| {
                        generics.contains(&ungroup(t).text(source).trim_start_matches("r#"))
                    }) =>
            {
                return false;
            }
            "type_segment"
                if n.text(source).trim_start_matches("r#") == "std"
                    && n.prev_named_sibling().is_none()
                    && n.next_named_sibling().is_some() =>
            {
                return false;
            }
            "tuple_type" => match n.named_child_iter().filter(|n| !n.is_extra()).count() {
                0 => parts.push("unit".into()),
                1 if !n.has_child_kind(",") => {}
                count => parts.push(format!("tuple{count}")),
            },
            "slice_type" => parts.push("slice".into()),
            "array_type" => {
                parts.push("array".into());
                if let Some(len) = n.named_child_iter().filter(|t| !t.is_extra()).nth(1) {
                    parts.push(array_length(len.text(source)));
                }
            }
            "primary" if n.parent().is_some_and(|p| p.kind() == "array_type") => return false,
            "scalar_type" | "number" | "self_type" => parts.push(n.text(source).to_owned()),
            _ => {
                if let Some(id) = identifier(n, source) {
                    parts.push(id.to_owned());
                }
            }
        }
        true
    });
    if fallback && ty.parent().and_then(|p| p.child_by_field_name("trait")) == Some(ty) {
        // The compiler drops all arguments if any can't be represented in a marker.
        let path = identifiers(ungroup(ty), source);
        return path.strip_prefix(&["std"]).unwrap_or(&path).join("_");
    }
    parts.join("_")
}

fn declaration_name(
    item: Node<'_>,
    source: &str,
    namespace: &str,
    local: bool,
) -> (String, String) {
    if item.kind() == "test_item" {
        let title = item
            .child_by_field_name("name")
            .and_then(|n| literal(n, source))
            .unwrap_or_default();
        let mut slug = title
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("_")
            .to_lowercase();
        if slug.is_empty() {
            slug.push_str("test");
        }
        return (namespace.to_owned(), slug);
    }
    if item.kind() == "impl_item"
        && let (Some(tr), Some(ty)) = (
            item.child_by_field_name("trait"),
            item.child_by_field_name("type"),
        )
    {
        let tr = impl_slug(tr, source);
        let ty = impl_slug(ty, source);
        return (namespace.to_owned(), format!("{tr}_for_{ty}"));
    }
    let parts = identifiers(item, source);
    // Pair.new is relative to the namespace; api.Pair.new and api.fetch are absolute.
    let last = parts.len().saturating_sub(1);
    let split = if local
        || (!namespace.is_empty()
            && parts
                .first()
                .is_some_and(|p| p.starts_with(|c: char| c.is_ascii_uppercase())))
    {
        0
    } else {
        // Only a real companion owner can shorten an explicit namespace.
        last
    };
    let module = if split == 0 {
        namespace.to_owned()
    } else {
        parts[..split].join("::")
    };
    (module, parts[split..].join("::"))
}

fn push_declaration(
    out: &mut SpanBuilder<'_>,
    node: Node<'_>,
    module: &str,
    qualified: &str,
    owner_public: bool,
) {
    let test = node.kind() == "test_item";
    let kind = match node.kind() {
        "fn_item" if qualified.contains("::") => DeclKind::Method,
        "fn_item" | "test_item" => DeclKind::Function,
        "struct_item" => DeclKind::Struct,
        "enum_item" => DeclKind::Enum,
        "trait_item" => DeclKind::Trait,
        "service_item" => DeclKind::Interface,
        "layer_item" if node.child_by_field_name("bundle").is_none() => DeclKind::Class,
        "type_item" | "bundle_item" | "layer_item" => DeclKind::TypeAlias,
        "const_item" => DeclKind::Const,
        _ => return,
    };
    let name = qualified.rsplit("::").next().unwrap();
    if name.is_empty() {
        return;
    }
    let source = out.source();
    let body = implementation(node);
    let boundary = body.or_else(|| node.child_iter().find(|c| c.kind() == "{"));
    let public = owner_public && !test && !node.has_child_eq(source, "visibility", "priv");
    // A private companion is file-only; a private free item is visible to namespace siblings.
    let sibling = !public
        && !test
        && node.parent().is_some_and(|parent| match parent.kind() {
            "source_file" => !qualified.contains("::"),
            "service_item" | "trait_item" => true,
            _ => false,
        });
    let mut spec = DeclSpec::new(node, kind, name)
        .body(body)
        .qualified(qualified.to_owned())
        .module_path(module.to_owned())
        .public(public)
        .restricted(sibling)
        .test(test)
        .test_entry(test);
    let end = boundary.map_or(node.end_byte(), |n| n.start_byte());
    let mut header = String::new();
    let mut header_hash = blake3::Hasher::new();
    let mut last: Option<Node<'_>> = None;
    // Normalize gaps between tokens only. Blood strings can contain literal newlines.
    node.walk_preorder(|n| {
        if n.start_byte() >= end || n.is_extra() || synthetic_token(n) {
            return false;
        }
        if n.child_count() > 0 && n.kind() != "string" {
            return true;
        }
        if let Some(prev) = last
            && prev.end_byte() < n.start_byte()
        {
            if let Some(gap) = significant_gap(prev, n, source.as_bytes()) {
                hash_token(&mut header_hash, gap.as_bytes());
                header.push_str(gap);
            } else {
                header.push(' ');
            }
        }
        if n.kind() == "string" && !test && n.has_child_kind("interpolation_expression") {
            hash_token(
                &mut header_hash,
                hash_tokens(n, source.as_bytes(), false).as_bytes(),
            );
        } else {
            hash_token(&mut header_hash, token_bytes(n, source.as_bytes()));
        }
        if n.byte_range().is_empty() && matches!(n.kind(), "," | ";") {
            header.push_str(n.kind());
        } else {
            header.push_str(n.text(source));
        }
        last = Some(n);
        false
    });
    header.truncate(header.trim_end_matches([';', '=']).trim_end().len());
    if body.is_some() && default_operation(node) {
        header.push_str(" { … }");
        hash_token(&mut header_hash, b"{}");
    }
    spec.header_hash = Some(header_hash.finalize());
    spec.signature = Some(NormalizedSignature::from_normalized(header));
    out.push_decl(spec);
}

// The grammar also labels foreign and intrinsic bindings as bodies. Both are contracts.
fn implementation(node: Node<'_>) -> Option<Node<'_>> {
    node.body().filter(|body| body.kind() == "block")
}

fn default_operation(node: Node<'_>) -> bool {
    node.parent()
        .is_some_and(|p| matches!(p.kind(), "service_item" | "trait_item"))
}

// Only a same-line typed first parameter distinguishes a trailing pipe from bitwise OR.
fn trailing_pipe(rest: &str) -> bool {
    let Some((head, _)) = rest
        .trim_start_matches([' ', '\t'])
        .strip_prefix('|')
        .and_then(|s| s.split(['\n', '\r', '|']).next()?.split_once(':'))
    else {
        return false;
    };
    let mut words = head.split_ascii_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some(name), None, None) | (Some("mut" | "move" | "view"), Some(name), None) => name
            .trim_start_matches("r#")
            .chars()
            .all(|c| c == '_' || c.is_alphanumeric()),
        _ => false,
    }
}

// A colon could belong to the next labeled argument. Require a complete closure header.
fn pipe_parameters(token: Node<'_>, source: &[u8]) -> bool {
    let end = token
        .ancestors()
        .find(|n| {
            matches!(
                n.kind(),
                "statement" | "list_expr" | "tuple_expr" | "call_expr" | "generic_call_expr"
            )
        })
        .map_or(source.len(), |n| n.end_byte());
    let tail = &source[token.end_byte()..end];
    if !tail.contains(&b'|') {
        return false;
    }
    let prefix = "fn f() { ";
    let probe = format!("{prefix}|{} }}", String::from_utf8_lossy(tail));
    let Some(tree) = parse_tree(&tree_sitter_blood::LANGUAGE.into(), &probe) else {
        return false;
    };
    let Some(closure) = tree
        .root_node()
        .descendant_for_byte_range(prefix.len(), prefix.len() + 1)
        .and_then(|p| p.parent())
        .filter(|p| p.kind() == "closure")
    else {
        return false;
    };
    let mut count = 0;
    let mut single_bare = false;
    let mut row = 0;
    for part in closure.child_iter().skip(1) {
        if part.has_error() {
            return false;
        }
        if part.is_extra() {
            continue;
        }
        match part.kind() {
            // A single untyped parameter with a newline before the closing bar is a chain of ORs.
            "|" => {
                return !probe[part.end_byte()..].starts_with('=')
                    && (!single_bare || row == part.start_position().row);
            }
            "closure_parameter" => {
                count += 1;
                single_bare = count == 1 && part.child_count() == 1;
            }
            _ => {}
        }
        row = part.end_position().row;
    }
    false
}

// The grammar parses both a pattern test and a line-leading is(x) call as binary_expr.
fn is_call(op: Node<'_>, source: &[u8]) -> bool {
    source.get(op.end_byte()) == Some(&b'(')
        && op
            .parent()
            .and_then(|p| p.child_by_field_name("left"))
            .is_some_and(|left| left.end_position().row != op.start_position().row)
}

fn synthetic_token(node: Node<'_>) -> bool {
    node.byte_range().is_empty() && matches!(node.kind(), "(" | ")" | "+" | "number")
}

// Spell contextual names as raw identifiers so they never hash like prefix operators.
fn token_bytes<'s>(node: Node<'_>, source: &'s [u8]) -> &'s [u8] {
    match (node.kind(), &source[node.byte_range()]) {
        ("," | ";", b"") => b"\n",
        ("identifier", b"fail") => b"r#fail",
        ("identifier", b"try") => b"r#try",
        ("identifier", b"defer") => b"r#defer",
        ("identifier", b"errdefer") => b"r#errdefer",
        (_, text) => text,
    }
}

fn significant_gap(prev: Node<'_>, node: Node<'_>, source: &[u8]) -> Option<&'static str> {
    let gap = &source[prev.end_byte()..node.start_byte()];
    if gap.is_empty() {
        return None;
    }
    // Grouping is blanked only for parsing. A brace attaches to the closing parenthesis.
    if node.kind() == "{" && node.parent().is_some_and(|p| p.kind() == "construct_expr") {
        let tail = gap.rsplit(|b| *b == b')').next()?;
        return ((tail.contains(&b'\n') || tail.contains(&b'\r')) && !references::in_pattern(node))
            .then_some("\n");
    }
    let newline = gap.contains(&b'\n') || gap.contains(&b'\r');
    if node.kind() == "." && prev.kind() == "assert" {
        return Some(if newline { "\n" } else { " " });
    }
    if !newline {
        return None;
    }
    if matches!(prev.kind(), "break" | "return") {
        return (!matches!(node.kind(), ")" | "]" | "}" | ";" | ",")).then_some("\n");
    }
    let next =
        || std::iter::successors(node.next_sibling(), Node::next_sibling).find(|n| !n.is_extra());
    // A newline before a tight minus starts another expression: [4 - 1] vs [4\n-1].
    let separates = match node.kind() {
        ">" => {
            &source[node.byte_range()] == b"<"
                && matches!(prev.kind(), "identifier" | "raw_identifier" | "tuple_index")
        }
        // An adjacent quote invokes the interpolator, but a newline starts another value.
        "\"" | "string" | "block_string" => matches!(prev.kind(), "identifier" | "raw_identifier"),
        "is" => is_call(node, source),
        "-" | "|" => {
            node.parent().is_some_and(|p| p.kind() == "binary_expr")
                && next().is_some_and(|n| n.start_byte() == node.end_byte())
                && (node.kind() == "-"
                    || (!references::in_pattern(node) && pipe_parameters(node, source)))
        }
        // Only an implicit variant or struct literal can begin with a new-line dot.
        "." if !next()
            .is_some_and(|n| matches!(source.get(n.start_byte()), Some(b'A'..=b'Z' | b'{'))) =>
        {
            false
        }
        "(" | "[" | "{" | "." => {
            node.parent().is_some_and(|p| {
                (p.start_byte() == node.start_byte() && p.kind() != "block")
                    || (p.kind() == "block"
                        && (p.has_child_kind("=>")
                            || p.parent().is_some_and(|g| g.kind() == "call_block_expr")))
            }) && prev
                .ancestors()
                .take_while(|p| p.end_byte() == prev.end_byte())
                .any(|p| {
                    matches!(
                        p.kind(),
                        "primary" | "path" | "applied_head" | "block" | "closure"
                    ) || p.kind().ends_with("_expr")
                })
        }
        _ => false,
    };
    separates.then_some("\n")
}

// Contracts include fields, variants, refinements and default availability, not implementations.
fn hash_tokens<'tree>(root: Node<'tree>, source: &[u8], contract: bool) -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    let mut previous = None;
    // Test names are literal data, even when they look like interpolated strings.
    let title = root
        .child_by_field_name("name")
        .filter(|_| root.kind() == "test_item");
    let mut token = |node: Node<'tree>| {
        if node.is_extra() || (contract && matches!(node.kind(), "let_member" | "defer_statement"))
        {
            return false;
        }
        if contract
            && let Some(parent) = node.parent().filter(|p| {
                matches!(p.kind(), "fn_item" | "test_item") && implementation(*p) == Some(node)
            })
        {
            if default_operation(parent) {
                hash_token(&mut hash, b"{}");
            }
            return false;
        }
        if node.child_count() == 0 || Some(node) == title {
            if synthetic_token(node) {
                return false;
            }
            if let Some(gap) = previous.and_then(|prev| significant_gap(prev, node, source)) {
                hash_token(&mut hash, gap.as_bytes());
            }
            previous = Some(node);
            hash_token(&mut hash, token_bytes(node, source));
            return false;
        }
        true
    };
    // Members inherit their owner's bounds and target restrictions.
    if contract
        && let Some(owner) = root.parent().filter(|p| {
            matches!(
                p.kind(),
                "impl_item" | "service_item" | "trait_item" | "layer_item"
            )
        })
    {
        for part in owner.child_iter().take_while(|n| n.kind() != "{") {
            part.walk_preorder(&mut token);
        }
    }
    root.walk_preorder(token);
    hash.finalize()
}
