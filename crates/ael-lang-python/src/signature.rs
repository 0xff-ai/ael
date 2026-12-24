use ael_ast::SymbolKind;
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Param {
    name: String,
    kind: ParamKind,
    default: Option<String>,
    annotation: Option<String>,
}

/// A method's receiver is omitted, since callers do not pass it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SignatureShape {
    is_async: bool,
    params: Vec<Param>,
    returns: Option<String>,
}

impl SignatureShape {
    /// Returns `None` for non-`def` headers or invalid syntax; omits a method's leading
    /// `self`/`cls`.
    fn parse(kind: SymbolKind, signature: &str) -> Option<Self> {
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
                    let param = Param::parse(node, &source, after_star)?;
                    after_star |= param.kind == ParamKind::VarPositional;
                    params.push(param);
                }
            }
        }
        if kind == SymbolKind::Method && params.first().is_some_and(Param::is_receiver) {
            params.remove(0);
        }

        Some(Self {
            is_async: function.child(0).is_some_and(|node| node.kind() == "async"),
            params,
            returns: field_text(function, "return_type", &source),
        })
    }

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
    fn parse(node: Node<'_>, source: &str, after_star: bool) -> Option<Self> {
        let name_node = match node.kind() {
            "identifier" | "list_splat_pattern" | "dictionary_splat_pattern" => node,
            "typed_parameter" => node.named_child(0)?,
            "default_parameter" | "typed_default_parameter" => node.child_by_field_name("name")?,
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
        Some(Self {
            name,
            kind,
            default: field_text(node, "value", source),
            annotation: field_text(node, "type", source),
        })
    }

    fn is_receiver(&self) -> bool {
        self.kind.accepts_position() && matches!(self.name.as_str(), "self" | "cls")
    }

    fn variadic(&self) -> bool {
        matches!(self.kind, ParamKind::VarPositional | ParamKind::VarKeyword)
    }
}

fn splat_name(node: Node<'_>, source: &str) -> Option<String> {
    let name = node.named_child(0)?;
    (name.kind() == "identifier").then(|| node_text(name, source))
}

fn field_text(node: Node<'_>, field: &str, source: &str) -> Option<String> {
    Some(node_text(node.child_by_field_name(field)?, source))
}

fn node_text(node: Node<'_>, source: &str) -> String {
    source[node.byte_range()].to_owned()
}

pub(super) fn classify(kind: SymbolKind, before: &str, after: &str) -> Option<SignatureCompat> {
    let old = SignatureShape::parse(kind, before)?;
    let new = SignatureShape::parse(kind, after)?;
    Some(Comparison::new(&old, &new).run())
}

struct Comparison<'a> {
    old: &'a SignatureShape,
    new: &'a SignatureShape,
    result: SignatureCompat,
}

impl<'a> Comparison<'a> {
    fn new(old: &'a SignatureShape, new: &'a SignatureShape) -> Self {
        Self {
            old,
            new,
            result: SignatureCompat {
                class: Compatible,
                reasons: Vec::new(),
            },
        }
    }

    fn report(&mut self, class: CompatClass, message: impl Into<String>) {
        self.result.class = self.result.class.max(class);
        self.result.reasons.push(message.into());
    }

    fn run(mut self) -> SignatureCompat {
        let (old, new) = (self.old, self.new);
        if old.is_async != new.is_async {
            self.report(
                Breaking,
                if new.is_async {
                    "now `async`, callers must await the result"
                } else {
                    "no longer `async`, awaiting the result fails"
                },
            );
        }
        for (kind, label) in [
            (ParamKind::VarPositional, "*args"),
            (ParamKind::VarKeyword, "**kwargs"),
        ] {
            match (old.variadic(kind), new.variadic(kind)) {
                (None, Some(_)) => self.report(Compatible, format!("`{label}` added")),
                (Some(_), None) => self.report(Breaking, format!("`{label}` removed")),
                (Some(a), Some(b)) if a.annotation != b.annotation => {
                    self.report(Review, format!("annotation of `{label}` changed"))
                }
                _ => {}
            }
        }

        self.compare_parameters();
        if old.returns != new.returns {
            self.report(Review, "return annotation changed");
        }
        self.result
    }

    fn compare_parameters(&mut self) {
        let (old, new) = (self.old, self.new);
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
                    self.report(Breaking, format!("parameter `{from}` removed"));
                    continue;
                };
                let next = added.remove(i);
                self.compare_rename(prior, next);
                next
            };
            self.compare_parameter(prior, next);
        }

        let precedes_existing = |p: &Param| {
            new.position(p)
                .is_some_and(|i| last_position.is_some_and(|last| i < last))
        };
        // A keyword-only parameter that turns positional takes the slot of whatever follows it.
        for prior in &old.params {
            let name = &prior.name;
            if prior.kind == ParamKind::KeywordOnly
                && new.named(name).is_some_and(precedes_existing)
            {
                self.report(
                    Breaking,
                    format!("`{name}` moved before an existing positional parameter"),
                );
            }
        }

        for p in added {
            let name = &p.name;
            if p.default.is_none() {
                self.report(Breaking, format!("required parameter `{name}` added"));
            } else if precedes_existing(p) {
                self.report(
                    Breaking,
                    format!("`{name}` inserted before an existing positional parameter"),
                );
            } else if p.kind.accepts_position() && old.variadic(ParamKind::VarPositional).is_some()
            {
                self.report(
                    Breaking,
                    format!("`{name}` now captures positional arguments from `*args`"),
                );
            } else {
                self.report(Compatible, format!("optional parameter `{name}` added"));
            }
        }
        if reordered {
            self.report(Breaking, "positional parameters reordered");
        }
    }

    fn compare_rename(&mut self, prior: &Param, next: &Param) {
        let from = &prior.name;
        let to = &next.name;
        if prior.kind == ParamKind::PositionalOnly {
            self.report(
                Compatible,
                format!("positional-only parameter `{from}` renamed to `{to}`"),
            );
        } else if self.new.variadic(ParamKind::VarKeyword).is_some() && next.default.is_some() {
            self.report(
                Review,
                format!("parameter `{from}` renamed to `{to}`, `{from}=` now goes into `**kwargs`"),
            );
        } else {
            self.report(
                Breaking,
                format!(
                    "parameter `{from}` renamed to `{to}`, keyword callers using `{from}=` fail"
                ),
            );
        }
    }

    fn compare_parameter(&mut self, prior: &Param, next: &Param) {
        let name = &next.name;
        if prior.kind != next.kind {
            use ParamKind::*;
            let (class, reason) = match (prior.kind, next.kind) {
                (_, KeywordOnly) => (
                    Breaking,
                    format!("`{name}` is keyword-only, positional callers fail"),
                ),
                (_, PositionalOnly) => (
                    Breaking,
                    format!("`{name}` is positional-only, keyword callers using `{name}=` fail"),
                ),
                (PositionalOnly, _) if self.old.variadic(VarKeyword).is_some() => (
                    Breaking,
                    format!(
                        "passing `{name}` positionally and as `{name}=` now supplies two values"
                    ),
                ),
                (KeywordOnly, _) if self.old.variadic(VarPositional).is_some() => (
                    Breaking,
                    format!("`{name}` now captures positional arguments from `*args`"),
                ),
                _ => (Compatible, format!("`{name}` now accepts more call forms")),
            };
            self.report(class, reason);
        }
        match (&prior.default, &next.default) {
            (None, Some(_)) => self.report(Compatible, format!("`{name}` gained a default")),
            (Some(_), None) => self.report(
                Breaking,
                format!("`{name}` lost its default and is now required"),
            ),
            (Some(a), Some(b)) if a != b => self.report(
                Compatible,
                format!("default of `{name}` changed, calls may behave differently"),
            ),
            _ => {}
        }
        if prior.annotation != next.annotation {
            self.report(Review, format!("annotation of `{name}` changed"));
        }
    }
}
