use ael_ast::signature_compat::{
    CompatClass::{self, Breaking, Compatible, Review},
    SignatureCompat,
};
use tree_sitter::Node;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParamKind {
    PositionalOnly,
    PositionalOrKeyword,
    KeywordOnly,
    VarPositional,
    VarKeyword,
}

impl ParamKind {
    fn accepts_position(self) -> bool {
        matches!(self, Self::PositionalOnly | Self::PositionalOrKeyword)
    }

    fn accepts_name(self) -> bool {
        matches!(self, Self::PositionalOrKeyword | Self::KeywordOnly)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Param {
    name: String,
    kind: ParamKind,
    default: Option<String>,
    annotation: Option<String>,
}

/// Receiver parameters such as `self` are omitted by the language pack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SignatureShape {
    is_async: bool,
    params: Vec<Param>,
    returns: Option<String>,
}

/// Returns `None` for non-`def` headers or invalid syntax; omits leading `self`/`cls`.
fn parse_signature_shape(signature: &str) -> Option<SignatureShape> {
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
        .is_some_and(|param| is_receiver(param) && param.kind.accepts_position())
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

impl SignatureShape {
    fn variadic(&self, kind: ParamKind) -> Option<&Param> {
        self.params.iter().find(|p| p.kind == kind)
    }

    fn named(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.name == name && !p.variadic())
    }

    fn position(&self, param: &Param) -> Option<usize> {
        self.params
            .iter()
            .filter(|p| p.kind.accepts_position())
            .position(|p| p.name == param.name)
    }
}

impl Param {
    fn variadic(&self) -> bool {
        matches!(self.kind, ParamKind::VarPositional | ParamKind::VarKeyword)
    }
}

pub(super) fn classify(before: &str, after: &str) -> Option<SignatureCompat> {
    let old = parse_signature_shape(before)?;
    let new = parse_signature_shape(after)?;
    let mut result = SignatureCompat {
        class: Compatible,
        reasons: Vec::new(),
    };
    let mut report = |class: CompatClass, message: String| {
        result.class = result.class.max(class);
        result.reasons.push(message);
    };

    if old.is_async != new.is_async {
        report(
            Breaking,
            if new.is_async {
                "now `async`, callers must await the result"
            } else {
                "no longer `async`, awaiting the result fails"
            }
            .into(),
        );
    }
    for (kind, label) in [
        (ParamKind::VarPositional, "*args"),
        (ParamKind::VarKeyword, "**kwargs"),
    ] {
        match (old.variadic(kind), new.variadic(kind)) {
            (None, Some(_)) => report(Compatible, format!("`{label}` added")),
            (Some(_), None) => report(Breaking, format!("`{label}` removed")),
            (Some(a), Some(b)) if a.annotation != b.annotation => {
                report(Review, format!("annotation of `{label}` changed"))
            }
            _ => {}
        }
    }

    compare_parameters(&old, &new, &mut report);
    if old.returns != new.returns {
        report(Review, "return annotation changed".into());
    }
    Some(result)
}

fn compare_parameters(
    old: &SignatureShape,
    new: &SignatureShape,
    report: &mut impl FnMut(CompatClass, String),
) {
    let mut added: Vec<_> = new
        .params
        .iter()
        .filter(|p| !p.variadic() && old.named(&p.name).is_none())
        .collect();
    let lost_keywords = old
        .params
        .iter()
        .filter(|p| p.kind == ParamKind::KeywordOnly && new.named(&p.name).is_none())
        .count();
    let added_keywords = added
        .iter()
        .filter(|p| p.kind == ParamKind::KeywordOnly)
        .count();
    let mut last_position = None;
    let mut reordered = false;
    for prior in old.params.iter().filter(|p| !p.variadic()) {
        let from = &prior.name;
        let next = if let Some(next) = new.named(from) {
            if prior.kind.accepts_position()
                && let Some(i) = new.position(next)
            {
                reordered |= last_position.is_some_and(|last| i < last);
                last_position = Some(i);
            }
            next
        } else {
            // Only infer a rename at the same positional slot or for a unique keyword pair.
            let paired = added.iter().position(|p| {
                p.kind == prior.kind
                    && if prior.kind.accepts_position() {
                        old.position(prior) == new.position(p)
                    } else {
                        lost_keywords == 1 && added_keywords == 1
                    }
            });
            let Some(i) = paired else {
                report(Breaking, format!("parameter `{from}` removed"));
                continue;
            };
            let next = added.remove(i);
            report_rename(new, prior, next, report);
            next
        };
        compare_parameter(old, prior, next, report);
    }

    for p in added {
        let name = &p.name;
        if p.default.is_none() {
            report(Breaking, format!("required parameter `{name}` added"));
        } else if let Some(i) = new.position(p)
            && last_position.is_some_and(|last| i < last)
        {
            report(
                Breaking,
                format!("`{name}` inserted before an existing positional parameter"),
            );
        } else if p.kind.accepts_position() && old.variadic(ParamKind::VarPositional).is_some() {
            report(
                Breaking,
                format!("`{name}` now captures positional arguments from `*args`"),
            );
        } else {
            report(Compatible, format!("optional parameter `{name}` added"));
        }
    }
    if reordered {
        report(Breaking, "positional parameters reordered".into());
    }
}

fn report_rename(
    new: &SignatureShape,
    prior: &Param,
    next: &Param,
    report: &mut impl FnMut(CompatClass, String),
) {
    let from = &prior.name;
    let to = &next.name;
    if prior.kind == ParamKind::PositionalOnly {
        report(
            Compatible,
            format!("positional-only parameter `{from}` renamed to `{to}`"),
        );
    } else if new.variadic(ParamKind::VarKeyword).is_some() && next.default.is_some() {
        report(
            Review,
            format!("parameter `{from}` renamed to `{to}`, `{from}=` now goes into `**kwargs`"),
        );
    } else {
        report(
            Breaking,
            format!("parameter `{from}` renamed to `{to}`, keyword callers using `{from}=` fail"),
        );
    }
}

fn compare_parameter(
    old: &SignatureShape,
    prior: &Param,
    next: &Param,
    report: &mut impl FnMut(CompatClass, String),
) {
    let name = &next.name;
    if prior.kind != next.kind {
        if prior.kind.accepts_position() && !next.kind.accepts_position() {
            report(
                Breaking,
                format!("`{name}` is keyword-only, positional callers fail"),
            );
        } else if prior.kind.accepts_name() && !next.kind.accepts_name() {
            report(
                Breaking,
                format!("`{name}` is positional-only, keyword callers using `{name}=` fail"),
            );
        } else if prior.kind == ParamKind::PositionalOnly
            && old.variadic(ParamKind::VarKeyword).is_some()
        {
            report(
                Breaking,
                format!("passing `{name}` positionally and as `{name}=` now supplies two values"),
            );
        } else if prior.kind == ParamKind::KeywordOnly
            && old.variadic(ParamKind::VarPositional).is_some()
        {
            report(
                Breaking,
                format!("`{name}` now captures positional arguments from `*args`"),
            );
        } else {
            report(Compatible, format!("`{name}` now accepts more call forms"));
        }
    }
    match (&prior.default, &next.default) {
        (None, Some(_)) => report(Compatible, format!("`{name}` gained a default")),
        (Some(_), None) => report(
            Breaking,
            format!("`{name}` lost its default and is now required"),
        ),
        (Some(a), Some(b)) if a != b => report(
            Compatible,
            format!("default of `{name}` changed, calls may behave differently"),
        ),
        _ => {}
    }
    if prior.annotation != next.annotation {
        report(Review, format!("annotation of `{name}` changed"));
    }
}
