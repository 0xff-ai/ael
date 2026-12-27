//! What a Python test checks, summarized so a later edit can be told apart as weakening or not.

use std::collections::BTreeSet;

use ael_ast::query::NodeExt;
use ael_ast::verifier_compat::{SETUP_ONLY, VerifierChange, VerifierClass};
use serde::{Deserialize, Serialize};
use tree_sitter::Node;

#[cfg(test)]
mod tests;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Summary {
    assertions: Vec<Assertion>,
    raises: Vec<Raises>,
    parametrize: Vec<Parametrize>,
    /// Skip/xfail decorators and body calls (body calls include control-flow context).
    skips: Vec<String>,
    /// Control-flow exits (`return`, `break`, `continue`, `raise *Skip*`).
    early_exits: Vec<Exit>,
    /// The whole body of a test with no recognized check, whose edits cannot be judged.
    unchecked_body: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Exit {
    label: String,
    checks_before: usize,
    gating: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Assertion {
    expr: String,
    line_offset: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct Raises {
    warns: bool,
    context: String,
    exceptions: BTreeSet<String>,
    match_pattern: Option<String>,
    /// Normalized `with` body or direct-call callable and arguments.
    subject: String,
    line_offset: usize,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Parametrize {
    cases: Vec<String>,
    ids: Vec<String>,
    /// Cases source when not a literal list/tuple/set, so count is unknown.
    dynamic: Option<String>,
}

struct PendingExit {
    label: String,
    checks_before: usize,
    loops: Vec<usize>,
    loop_only: bool,
}

/// Summarize the test `function`, decorated by `container`. `None` when it does not parse.
pub(crate) fn summarize(container: Node<'_>, function: Node<'_>, src: &str) -> Option<String> {
    if container.has_error() {
        return None;
    }
    let mut summary = Summary::default();
    let mut pending_exits: Vec<PendingExit> = Vec::new();
    let mut checked_loops: BTreeSet<usize> = BTreeSet::new();
    let mut pending = vec![container];
    while let Some(node) = pending.pop() {
        let mut children: Vec<_> = node.named_child_iter().collect();
        children.reverse();
        pending.append(&mut children);

        if node.start_byte() < function.start_byte() {
            summary.visit_decorator(node, src);
        } else {
            summary.visit_body(node, function, src, &mut pending_exits, &mut checked_loops);
        }
    }
    let total_checks = summary.assertions.len() + summary.raises.len();
    summary.early_exits = pending_exits
        .into_iter()
        .map(|exit| Exit {
            gating: exit.loops.iter().any(|l| checked_loops.contains(l))
                || (!exit.loop_only && exit.checks_before < total_checks),
            label: exit.label,
            checks_before: exit.checks_before,
        })
        .collect();
    summary.skips.sort();
    if summary.assertions.is_empty() && summary.raises.is_empty() {
        summary.unchecked_body = function.child_by_field_name("body").map(|b| tokens(b, src));
    }
    serde_json::to_string(&summary).ok()
}

impl Summary {
    fn visit_decorator(&mut self, node: Node<'_>, src: &str) {
        let parent_kind = node.parent().map(|p| p.kind());
        let callee = match node.kind() {
            "call" => node.child_by_field_name("function"),
            "attribute" if !matches!(parent_kind, Some("call" | "attribute")) => Some(node),
            "identifier" if parent_kind == Some("decorator") => Some(node),
            _ => None,
        };
        let Some(callee) = callee else { return };
        let name = dotted(callee, src);
        let method = last_segment(&name);
        let (positional, keywords) = arguments(node);
        let conditions = match method {
            "parametrize" => {
                self.parametrize
                    .push(parametrize(&positional, &keywords, src));
                return;
            }
            "skip" | "expectedFailure" => 0,
            "skipif" | "skipIf" | "skipUnless" | "xfail" => 1,
            _ => return,
        };
        let args = format_args(
            positional.iter().take(conditions).copied(),
            &keywords,
            |k| k != "reason",
            src,
        );
        self.skips.push(format!("@{method}({args})"));
    }

    fn visit_body(
        &mut self,
        node: Node<'_>,
        function: Node<'_>,
        src: &str,
        pending_exits: &mut Vec<PendingExit>,
        checked_loops: &mut BTreeSet<usize>,
    ) {
        let line_offset = node.start_line() - function.start_line();
        let checks_before = self.assertions.len() + self.raises.len();
        let ctx = || context(node, function, src);
        let assertion = |expr: String| Assertion {
            expr: format!("{}{expr}", ctx()),
            line_offset,
        };
        match node.kind() {
            "assert_statement" => {
                if let Some(condition) = node.first_named() {
                    let condition = tokens(unparenthesized(condition), src);
                    self.assertions
                        .push(assertion(format!("assert {condition}")));
                    checked_loops.extend(enclosing_loops(node, function));
                }
            }
            "return_statement" if !in_nested_scope(node, function) => {
                pending_exits.push(PendingExit {
                    label: format!("{}return", ctx()),
                    checks_before,
                    loops: enclosing_loops(node, function),
                    loop_only: false,
                });
            }
            "break_statement" | "continue_statement" if !in_nested_scope(node, function) => {
                let kind = node.kind().trim_end_matches("_statement");
                pending_exits.push(PendingExit {
                    label: format!("{}{kind}", ctx()),
                    checks_before,
                    loops: enclosing_loops(node, function)
                        .into_iter()
                        .take(1)
                        .collect(),
                    loop_only: true,
                });
            }
            "raise_statement" if !in_nested_scope(node, function) => {
                let text = tokens(node, src);
                if text.contains("AssertionError") {
                    self.assertions
                        .push(assertion("raise AssertionError".to_owned()));
                    checked_loops.extend(enclosing_loops(node, function));
                } else if text.contains("Skip") {
                    pending_exits.push(PendingExit {
                        label: format!("{}raise_skip", ctx()),
                        checks_before,
                        loops: enclosing_loops(node, function),
                        loop_only: false,
                    });
                }
            }
            "call" => {
                let Some(callee) = node.child_by_field_name("function") else {
                    return;
                };
                let name = dotted(callee, src);
                let method = last_segment(&name);
                match (name.as_str(), method) {
                    ("pytest.importorskip" | "importorskip", _) => {
                        let (positional, keywords) = arguments(node);
                        let args = format_args(positional, &keywords, |k| k != "reason", src);
                        self.skips.push(format!("{}{name}({args})", ctx()));
                    }
                    ("pytest.skip" | "pytest.xfail" | "self.skipTest" | "skip" | "xfail", _) => {
                        self.skips.push(format!("{}{name}()", ctx()));
                    }
                    ("pytest.raises" | "raises" | "pytest.warns" | "warns", _)
                    | (
                        _,
                        "assertRaises" | "assertRaisesRegex" | "assertWarns" | "assertWarnsRegex",
                    ) => {
                        self.raises.push(Raises {
                            context: ctx(),
                            line_offset,
                            ..raises(node, method, src)
                        });
                        checked_loops.extend(enclosing_loops(node, function));
                    }
                    ("pytest.fail" | "self.fail", _) => {
                        self.assertions.push(assertion(format!("{name}()")));
                        checked_loops.extend(enclosing_loops(node, function));
                    }
                    _ if method.starts_with("assert") => {
                        self.assertions
                            .push(assertion(assert_call(node, &name, src)));
                        checked_loops.extend(enclosing_loops(node, function));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// Normalize `'abc'` to `"abc"` for plain single-quoted strings without quotes or backslashes,
/// so formatter quote-style changes stay neutral.
fn normalize_string(raw: &str) -> std::borrow::Cow<'_, str> {
    if let Some(inner) = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
        && !inner.starts_with('\'')
        && !inner.contains(['"', '\'', '\\', '\n'])
    {
        return std::borrow::Cow::Owned(format!("\"{inner}\""));
    }
    std::borrow::Cow::Borrowed(raw)
}

/// Non-comment leaf tokens joined by one space, so layout does not matter.
fn tokens(node: Node<'_>, src: &str) -> String {
    let mut out: Vec<std::borrow::Cow<'_, str>> = Vec::new();
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "comment" | "line_continuation" => {}
            "," if node
                .next_sibling()
                .is_some_and(|n| matches!(n.kind(), ")" | "]" | "}")) => {}
            "string" => out.push(normalize_string(node.text(src))),
            _ if node.child_count() == 0 => out.push(std::borrow::Cow::Borrowed(node.text(src))),
            _ => {
                let mut children: Vec<_> = node.child_iter().collect();
                children.reverse();
                pending.append(&mut children);
            }
        }
    }
    out.join(" ")
}

fn format_args<'t>(
    positional: impl IntoIterator<Item = Node<'t>>,
    keywords: &Keywords<'t>,
    keep_kw: impl Fn(&str) -> bool,
    src: &str,
) -> String {
    positional
        .into_iter()
        .map(|arg| tokens(arg, src))
        .chain(
            keywords
                .iter()
                .filter(|(k, _)| keep_kw(k.text(src)))
                .map(|(k, v)| format!("{}={}", k.text(src), tokens(*v, src))),
        )
        .collect::<Vec<_>>()
        .join(", ")
}

fn dotted(node: Node<'_>, src: &str) -> String {
    tokens(node, src).replace(' ', "")
}

fn last_segment(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

fn unparenthesized(mut node: Node<'_>) -> Node<'_> {
    while node.kind() == "parenthesized_expression" {
        let Some(inner) = node.first_named() else {
            break;
        };
        node = inner;
    }
    node
}

type Keywords<'t> = Vec<(Node<'t>, Node<'t>)>;

fn arguments(call: Node<'_>) -> (Vec<Node<'_>>, Keywords<'_>) {
    let mut positional = Vec::new();
    let mut keywords = Vec::new();
    for arg in call
        .child_by_field_name("arguments")
        .into_iter()
        .flat_map(NodeExt::named_child_iter)
    {
        match arg.kind() {
            "comment" => {}
            "keyword_argument" => keywords.extend(
                arg.child_by_field_name("name")
                    .zip(arg.child_by_field_name("value")),
            ),
            _ => positional.push(arg),
        }
    }
    (positional, keywords)
}

fn keyword<'t>(keywords: &Keywords<'t>, names: &[&str], src: &str) -> Option<Node<'t>> {
    keywords
        .iter()
        .find(|(key, _)| names.contains(&key.text(src)))
        .map(|(_, value)| *value)
}

fn in_nested_scope(node: Node<'_>, function: Node<'_>) -> bool {
    std::iter::successors(node.parent(), Node::parent)
        .take_while(|n| *n != function)
        .any(|n| {
            matches!(
                n.kind(),
                "function_definition" | "class_definition" | "lambda"
            )
        })
}

fn enclosing_loops(node: Node<'_>, function: Node<'_>) -> Vec<usize> {
    std::iter::successors(node.parent(), Node::parent)
        .take_while(|n| {
            *n != function
                && !matches!(
                    n.kind(),
                    "function_definition" | "class_definition" | "lambda"
                )
        })
        .filter(|n| matches!(n.kind(), "for_statement" | "while_statement"))
        .map(|n| n.start_byte())
        .collect()
}

/// Control-flow and scope statements around `node` that decide whether or how often it runs.
fn context(node: Node<'_>, function: Node<'_>, src: &str) -> String {
    let field = |node: Node<'_>, name: &str| {
        node.child_by_field_name(name)
            .map_or_else(String::new, |n| tokens(n, src))
    };
    let mut parts = Vec::new();
    let mut child = node;
    while let Some(parent) = child.parent().filter(|p| *p != function) {
        let branch = match child.kind() {
            "elif_clause" => format!("elif {}: ", field(child, "condition")),
            "else_clause" => "else: ".to_owned(),
            "except_clause" | "except_group_clause" => {
                let spec: Vec<String> = child
                    .named_child_iter()
                    .filter(|n| n.kind() != "block")
                    .map(|n| tokens(n, src))
                    .collect();
                format!("except {}: ", spec.join(" "))
            }
            "finally_clause" => "finally: ".to_owned(),
            _ => String::new(),
        };
        match parent.kind() {
            "if_statement" => parts.push(format!("if {}: {branch}", field(parent, "condition"))),
            "for_statement" => parts.push(format!(
                "for {} in {}: {branch}",
                field(parent, "left"),
                field(parent, "right")
            )),
            "while_statement" => {
                parts.push(format!("while {}: {branch}", field(parent, "condition")));
            }
            "try_statement" => {
                let handlers: Vec<String> = parent
                    .named_child_iter()
                    .filter(|clause| clause.kind().starts_with("except"))
                    .flat_map(NodeExt::named_child_iter)
                    .filter(|n| n.kind() != "block")
                    .map(|n| tokens(n, src))
                    .collect();
                parts.push(format!("try except {}: {branch}", handlers.join(", ")));
            }
            "with_statement" if parent.child_by_field_name("body") == Some(child) => {
                if let Some(clause) = parent
                    .named_child_iter()
                    .find(|n| n.kind() == "with_clause")
                {
                    let text = tokens(clause, src);
                    if ["suppress", "raises", "assertRaises"]
                        .iter()
                        .any(|name| text.contains(name))
                    {
                        parts.push(format!("with {text}: "));
                    }
                }
            }
            "case_clause" => {
                let pat: Vec<String> = parent
                    .named_child_iter()
                    .filter(|n| n.kind() != "block")
                    .map(|n| tokens(n, src))
                    .collect();
                parts.push(format!("case {}: ", pat.join(" ")));
            }
            "function_definition" => parts.push(format!("def {}: ", field(parent, "name"))),
            "class_definition" => parts.push(format!("class {}: ", field(parent, "name"))),
            "lambda" => parts.push("lambda: ".to_owned()),
            _ => {}
        }
        child = parent;
    }
    parts.reverse();
    parts.concat()
}

/// A call to an `assert…` method, without the failure message of a `unittest` assertion.
fn assert_call(call: Node<'_>, name: &str, src: &str) -> String {
    let (positional, keywords) = arguments(call);
    let unittest = name.starts_with("self.");
    let message_position = match last_segment(name) {
        "assertTrue" | "assertFalse" | "assertIsNone" | "assertIsNotNone" => Some(1),
        "assertEqual"
        | "assertNotEqual"
        | "assertIs"
        | "assertIsNot"
        | "assertIn"
        | "assertNotIn"
        | "assertIsInstance"
        | "assertNotIsInstance"
        | "assertGreater"
        | "assertGreaterEqual"
        | "assertLess"
        | "assertLessEqual"
        | "assertRegex"
        | "assertNotRegex"
        | "assertCountEqual"
        | "assertDictEqual"
        | "assertListEqual"
        | "assertSetEqual"
        | "assertTupleEqual"
        | "assertSequenceEqual"
        | "assertMultiLineEqual" => Some(2),
        "assertAlmostEqual" | "assertNotAlmostEqual" => Some(3),
        _ => None,
    }
    .filter(|_| unittest);
    let args = format_args(
        positional
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != message_position)
            .map(|(_, arg)| *arg),
        &keywords,
        |k| !(unittest && k == "msg"),
        src,
    );
    format!("{name}({args})")
}

/// The expectation and subject of a `raises` or `warns` check.
fn raises(call: Node<'_>, method: &str, src: &str) -> Raises {
    let (positional, keywords) = arguments(call);
    let exc_kw = keyword(
        &keywords,
        &["expected_exception", "exception", "expected_warning"],
        src,
    );
    let expected = exc_kw.or_else(|| positional.first().copied());
    let exceptions = match expected.map(unparenthesized) {
        Some(node) if matches!(node.kind(), "tuple" | "list") => node
            .named_child_iter()
            .filter(|n| n.kind() != "comment")
            .map(|n| dotted(n, src))
            .collect(),
        Some(node) => BTreeSet::from([dotted(node, src)]),
        None => BTreeSet::new(),
    };
    let regex_kw = keyword(&keywords, &["match", "expected_regex"], src);
    let pattern = regex_kw.or_else(|| {
        method
            .ends_with("Regex")
            .then(|| positional.get(1).copied())
            .flatten()
    });
    let mut subject = None;
    let mut node = call;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "parenthesized_expression" | "as_pattern" | "with_item" | "with_clause" => {
                node = parent;
            }
            "with_statement" => {
                subject = Some(
                    parent
                        .child_by_field_name("body")
                        .map_or_else(String::new, |body| tokens(body, src)),
                );
                break;
            }
            _ => break,
        }
    }
    let subject = subject.unwrap_or_else(|| {
        let skip = usize::from(exc_kw.is_none())
            + usize::from(method.ends_with("Regex") && regex_kw.is_none());
        format_args(
            positional.iter().skip(skip).copied(),
            &keywords,
            |k| {
                !matches!(
                    k,
                    "expected_exception"
                        | "exception"
                        | "expected_warning"
                        | "match"
                        | "expected_regex"
                )
            },
            src,
        )
    });
    Raises {
        warns: method.to_ascii_lowercase().contains("warns"),
        context: String::new(),
        exceptions,
        match_pattern: pattern.map(|n| tokens(n, src)),
        subject,
        line_offset: 0,
    }
}

fn parametrize(positional: &[Node<'_>], keywords: &Keywords<'_>, src: &str) -> Parametrize {
    let mut out = Parametrize::default();
    let values = keyword(keywords, &["argvalues"], src).or_else(|| positional.get(1).copied());
    if let Some(values) = values {
        let cases: Vec<_> = values
            .named_child_iter()
            .filter(|n| n.kind() != "comment")
            .collect();
        if matches!(values.kind(), "list" | "tuple" | "set")
            && cases.iter().all(|case| case.kind() != "list_splat")
        {
            out.cases.extend(cases.into_iter().map(|c| tokens(c, src)));
        } else {
            out.dynamic = Some(tokens(values, src));
        }
    }
    if let Some(ids) = keyword(keywords, &["ids"], src)
        && matches!(ids.kind(), "list" | "tuple")
    {
        out.ids
            .extend(ids.named_child_iter().map(|id| tokens(id, src)));
    }
    out
}

/// Built-in base of an exception or warning; unknown project exceptions derive from `Exception`.
fn parent_exception(name: &str) -> Option<&'static str> {
    Some(match name {
        "BaseException" => return None,
        "Exception" | "SystemExit" | "KeyboardInterrupt" | "GeneratorExit" => "BaseException",
        "ZeroDivisionError" | "OverflowError" | "FloatingPointError" => "ArithmeticError",
        "KeyError" | "IndexError" => "LookupError",
        "FileNotFoundError" | "FileExistsError" | "PermissionError" | "TimeoutError"
        | "ConnectionError" | "IsADirectoryError" | "NotADirectoryError" | "InterruptedError"
        | "BlockingIOError" | "ChildProcessError" | "ProcessLookupError" => "OSError",
        "ConnectionResetError"
        | "ConnectionRefusedError"
        | "ConnectionAbortedError"
        | "BrokenPipeError" => "ConnectionError",
        "ModuleNotFoundError" => "ImportError",
        "NotImplementedError" | "RecursionError" => "RuntimeError",
        "UnboundLocalError" => "NameError",
        "IndentationError" => "SyntaxError",
        "TabError" => "IndentationError",
        "UnicodeError" => "ValueError",
        "UnicodeDecodeError" | "UnicodeEncodeError" | "UnicodeTranslateError" => "UnicodeError",
        "DeprecationWarning"
        | "PendingDeprecationWarning"
        | "RuntimeWarning"
        | "UserWarning"
        | "SyntaxWarning"
        | "FutureWarning"
        | "ImportWarning"
        | "UnicodeWarning"
        | "BytesWarning"
        | "ResourceWarning"
        | "EncodingWarning" => "Warning",
        _ => "Exception",
    })
}

impl Raises {
    fn at_least_as_strict_as(&self, before: &Self) -> bool {
        self.warns == before.warns
            && self.context == before.context
            && self.subject == before.subject
            && (before.match_pattern.is_none() || self.match_pattern == before.match_pattern)
            && (before.exceptions.is_empty()
                || (!self.exceptions.is_empty()
                    && self.exceptions.iter().all(|exception| {
                        std::iter::successors(Some(exception.as_str()), |name| {
                            parent_exception(name)
                        })
                        .any(|name| before.exceptions.contains(name))
                    })))
    }

    fn same_check(&self, other: &Self) -> bool {
        self.at_least_as_strict_as(other) && other.at_least_as_strict_as(self)
    }
}

/// Pair each of `before` with a distinct item of `after`, returning the unpaired of both.
fn unpaired<'a, T>(
    before: impl IntoIterator<Item = &'a T>,
    after: impl IntoIterator<Item = &'a T>,
    pairs: impl Fn(&T, &T) -> bool,
) -> (Vec<&'a T>, Vec<&'a T>) {
    let mut rest: Vec<&T> = after.into_iter().collect();
    let mut missing = Vec::new();
    for item in before {
        match rest.iter().position(|other| pairs(item, other)) {
            Some(index) => {
                rest.remove(index);
            }
            None => missing.push(item),
        }
    }
    (missing, rest)
}

/// Compare two summaries made by [`summarize`]. `None` when the change cannot be judged.
pub(crate) fn classify(
    before: &str,
    after: &str,
    base_line: Option<usize>,
) -> Option<VerifierChange> {
    let before: Summary = serde_json::from_str(before).ok()?;
    let after: Summary = serde_json::from_str(after).ok()?;
    let at = |offset: usize| {
        base_line.map_or_else(String::new, |line| format!(" at L{}", line + offset))
    };
    let mut weakened = Vec::new();
    let mut other = Vec::new();

    // Assertions
    let (removed, mut added) = unpaired(&before.assertions, &after.assertions, |a, b| {
        a.expr == b.expr
    });
    for assertion in removed {
        let verb = if added.pop().is_some() {
            "replaced"
        } else {
            "removed"
        };
        weakened.push(format!("assertion {verb}{}", at(assertion.line_offset)));
    }
    if !added.is_empty() {
        other.push("assertion added".to_owned());
    }

    // Raises / warns
    let (changed, candidates) = unpaired(&before.raises, &after.raises, Raises::same_check);
    let narrowed = !changed.is_empty();
    let (lost, added) = unpaired(changed, candidates, |a, b| b.at_least_as_strict_as(a));
    for entry in &lost {
        let what = if entry.warns { "warns" } else { "raises" };
        let verb = if added.iter().any(|a| a.warns == entry.warns) {
            "broadened or changed"
        } else {
            "removed"
        };
        weakened.push(format!("{what} check {verb}{}", at(entry.line_offset)));
    }
    if narrowed && lost.is_empty() {
        other.push("raises or warns check narrowed".to_owned());
    } else if !added.is_empty() {
        other.push("raises or warns check added".to_owned());
    }

    // Parametrize
    let (lost_cases, added_cases) = unpaired(
        before.parametrize.iter().flat_map(|p| &p.cases),
        after.parametrize.iter().flat_map(|p| &p.cases),
        PartialEq::eq,
    );
    let (lost_ids, _) = unpaired(
        before.parametrize.iter().flat_map(|p| &p.ids),
        after.parametrize.iter().flat_map(|p| &p.ids),
        PartialEq::eq,
    );
    let empty_literals = |s: &Summary| {
        s.parametrize
            .iter()
            .filter(|p| p.dynamic.is_none() && p.cases.is_empty())
            .count()
    };
    fn dynamic_of(s: &Summary) -> BTreeSet<&str> {
        s.parametrize
            .iter()
            .filter_map(|p| p.dynamic.as_deref())
            .collect()
    }
    if !lost_cases.is_empty() {
        weakened.push("parametrize case removed or replaced".to_owned());
    } else if !lost_ids.is_empty() {
        weakened.push("parametrize id removed".to_owned());
    } else if empty_literals(&after) > empty_literals(&before) {
        weakened.push("empty parametrize added".to_owned());
    } else if dynamic_of(&before) != dynamic_of(&after) {
        weakened.push("parametrize cases changed to an unknown number".to_owned());
    } else if !added_cases.is_empty() {
        other.push("parametrize case added".to_owned());
    }

    // Skips and early exits
    let (unskipped, skipped) = unpaired(&before.skips, &after.skips, PartialEq::eq);
    weakened.extend(skipped.iter().map(|skip| format!("`{skip}` added")));
    if !unskipped.is_empty() {
        other.push("skip or xfail removed".to_owned());
    }
    let (removed_exits, added_exits) = unpaired(&before.early_exits, &after.early_exits, |b, a| {
        a.label == b.label && a.checks_before >= b.checks_before
    });
    if added_exits.iter().any(|e| e.gating) {
        weakened.push("early exit added or moved before checks".to_owned());
    } else if removed_exits.iter().any(|e| e.gating) {
        other.push("early exit removed".to_owned());
    }

    if !weakened.is_empty() {
        return Some(VerifierChange {
            class: VerifierClass::Weakening,
            reasons: weakened,
        });
    }
    if before.unchecked_body.is_some() && before.unchecked_body != after.unchecked_body {
        return None;
    }
    if other.is_empty() {
        other.push(SETUP_ONLY.to_owned());
    }
    Some(VerifierChange {
        class: VerifierClass::Neutral,
        reasons: other,
    })
}
