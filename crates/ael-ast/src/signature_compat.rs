//! Language-neutral classification of a callable's signature change.
//!
//! A language pack parses a stored signature into a [`SignatureShape`]; [`classify`] then says
//! whether the new shape still accepts every call the old one accepted.

use std::collections::BTreeSet;
use std::fmt;

#[cfg(test)]
mod tests;

/// How a parameter may be supplied by a caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// Only by position.
    PositionalOnly,
    /// By position or by name.
    PositionalOrKeyword,
    /// Only by name.
    KeywordOnly,
    /// `*args`: collects extra positional arguments.
    VarPositional,
    /// `**kwargs`: collects extra named arguments.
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

/// One parameter of a [`SignatureShape`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub kind: ParamKind,
    /// Source text of the default value, if the parameter has one.
    pub default: Option<String>,
    /// Source text of the annotation, if the parameter has one.
    pub annotation: Option<String>,
}

impl Param {
    #[must_use]
    pub fn new(name: impl Into<String>, kind: ParamKind) -> Self {
        Self {
            name: name.into(),
            kind,
            default: None,
            annotation: None,
        }
    }

    #[must_use]
    pub fn with_default(mut self, default: impl Into<String>) -> Self {
        self.default = Some(default.into());
        self
    }

    #[must_use]
    pub fn with_annotation(mut self, annotation: impl Into<String>) -> Self {
        self.annotation = Some(annotation.into());
        self
    }
}

/// The call contract of one callable: what a caller may pass and whether it must be awaited.
///
/// Receiver parameters such as `self` are not part of the call contract; the parsing pack omits
/// them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignatureShape {
    pub is_async: bool,
    pub params: Vec<Param>,
    /// Source text of the return annotation, if any.
    pub returns: Option<String>,
}

/// How a signature change affects existing callers. Ordered from least to most severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Compatibility {
    /// Every call accepted before is still accepted.
    Compatible,
    /// Callers may be affected in a way a person has to judge.
    Review,
    /// Some call accepted before now fails.
    Breaking,
}

impl fmt::Display for Compatibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Compatible => "compatible",
            Self::Review => "needs review",
            Self::Breaking => "breaking",
        })
    }
}

/// One difference between two shapes, with the effect it has on callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    pub class: Compatibility,
    pub kind: ReasonKind,
}

/// What changed. Each variant names the parameter it concerns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReasonKind {
    AsyncChanged {
        now_async: bool,
    },
    RequiredParameterAdded {
        name: String,
    },
    OptionalParameterAdded {
        name: String,
    },
    /// A new optional positional parameter on a function with `*args` takes over arguments that
    /// used to be collected there.
    OptionalPositionalShiftsVarArgs {
        name: String,
    },
    /// A new optional positional parameter placed before an existing one shifts it.
    OptionalPositionalInserted {
        name: String,
    },
    ParameterRemoved {
        name: String,
    },
    PositionalOrderChanged,
    PositionalOnlyRenamed {
        from: String,
        to: String,
    },
    ParameterRenamed {
        from: String,
        to: String,
    },
    /// A renamed parameter whose old name is now collected by `**kwargs`.
    ParameterRenamedIntoVarKeyword {
        from: String,
        to: String,
    },
    KindWidened {
        name: String,
    },
    KindNarrowed {
        name: String,
    },
    DefaultAdded {
        name: String,
    },
    DefaultRemoved {
        name: String,
    },
    DefaultChanged {
        name: String,
    },
    AnnotationChanged {
        name: String,
    },
    VarPositionalAdded,
    VarPositionalRemoved,
    VarKeywordAdded,
    VarKeywordRemoved,
    ReturnAnnotationChanged,
}

impl fmt::Display for ReasonKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AsyncChanged { now_async: true } => {
                f.write_str("now `async`; callers must await the result")
            }
            Self::AsyncChanged { now_async: false } => {
                f.write_str("no longer `async`; awaiting the result fails")
            }
            Self::RequiredParameterAdded { name } => {
                write!(
                    f,
                    "required parameter `{name}` added; existing calls omit it"
                )
            }
            Self::OptionalParameterAdded { name } => {
                write!(f, "optional parameter `{name}` added")
            }
            Self::OptionalPositionalShiftsVarArgs { name } => write!(
                f,
                "optional positional parameter `{name}` added; extra positional arguments that \
                 went into `*args` now bind to it"
            ),
            Self::OptionalPositionalInserted { name } => write!(
                f,
                "optional positional parameter `{name}` inserted before an existing one; \
                 positional callers shift"
            ),
            Self::ParameterRemoved { name } => {
                write!(f, "parameter `{name}` removed; callers passing it fail")
            }
            Self::PositionalOrderChanged => {
                f.write_str("positional parameters reordered; positional callers bind differently")
            }
            Self::PositionalOnlyRenamed { from, to } => {
                write!(f, "positional-only parameter `{from}` renamed to `{to}`")
            }
            Self::ParameterRenamed { from, to } => write!(
                f,
                "parameter `{from}` renamed to `{to}`; keyword callers using `{from}=` fail"
            ),
            Self::ParameterRenamedIntoVarKeyword { from, to } => write!(
                f,
                "parameter `{from}` renamed to `{to}`; keyword callers using `{from}=` are now \
                 collected by `**kwargs`"
            ),
            Self::KindWidened { name } => {
                write!(
                    f,
                    "parameter `{name}` now accepts more ways of being passed"
                )
            }
            Self::KindNarrowed { name } => write!(
                f,
                "parameter `{name}` no longer accepts every way it was passed"
            ),
            Self::DefaultAdded { name } => {
                write!(f, "parameter `{name}` gained a default and is now optional")
            }
            Self::DefaultRemoved { name } => {
                write!(f, "parameter `{name}` lost its default and is now required")
            }
            Self::DefaultChanged { name } => write!(
                f,
                "default of `{name}` changed; calls still work but may behave differently"
            ),
            Self::AnnotationChanged { name } => {
                write!(f, "annotation of parameter `{name}` changed")
            }
            Self::VarPositionalAdded => f.write_str("`*args` added"),
            Self::VarPositionalRemoved => {
                f.write_str("`*args` removed; extra positional arguments fail")
            }
            Self::VarKeywordAdded => f.write_str("`**kwargs` added"),
            Self::VarKeywordRemoved => f.write_str("`**kwargs` removed; extra keywords fail"),
            Self::ReturnAnnotationChanged => f.write_str("return annotation changed"),
        }
    }
}

/// The verdict for a pair of shapes: the most severe class and every reason behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureCompat {
    pub class: Compatibility,
    pub reasons: Vec<Reason>,
}

impl SignatureCompat {
    /// One line: the class, then every reason behind it.
    #[must_use]
    pub fn summary(&self) -> String {
        if self.reasons.is_empty() {
            return format!("{}: the call contract is unchanged", self.class);
        }
        let reasons: Vec<String> = self.reasons.iter().map(|r| r.kind.to_string()).collect();
        format!("{}: {}", self.class, reasons.join("; "))
    }
}

/// Classify the change from `before` to `after`.
#[must_use]
pub fn classify(before: &SignatureShape, after: &SignatureShape) -> SignatureCompat {
    let mut reasons = Vec::new();
    let mut push = |class, kind| reasons.push(Reason { class, kind });

    if before.is_async != after.is_async {
        push(
            Compatibility::Breaking,
            ReasonKind::AsyncChanged {
                now_async: after.is_async,
            },
        );
    }

    let before_var_positional = find_kind(before, ParamKind::VarPositional);
    let before_var_keyword = find_kind(before, ParamKind::VarKeyword);
    let after_var_positional = find_kind(after, ParamKind::VarPositional);
    let after_var_keyword = find_kind(after, ParamKind::VarKeyword);

    match (before_var_positional, after_var_positional) {
        (None, Some(_)) => push(Compatibility::Compatible, ReasonKind::VarPositionalAdded),
        (Some(_), None) => push(Compatibility::Breaking, ReasonKind::VarPositionalRemoved),
        (Some(old), Some(new)) if old.annotation != new.annotation => push(
            Compatibility::Review,
            ReasonKind::AnnotationChanged {
                name: new.name.clone(),
            },
        ),
        _ => {}
    }
    match (before_var_keyword, after_var_keyword) {
        (None, Some(_)) => push(Compatibility::Compatible, ReasonKind::VarKeywordAdded),
        (Some(_), None) => push(Compatibility::Breaking, ReasonKind::VarKeywordRemoved),
        (Some(old), Some(new)) if old.annotation != new.annotation => push(
            Compatibility::Review,
            ReasonKind::AnnotationChanged {
                name: new.name.clone(),
            },
        ),
        _ => {}
    }

    let named_before: Vec<&Param> = named_params(before).collect();
    let named_after: Vec<&Param> = named_params(after).collect();
    let after_names: BTreeSet<&str> = named_after.iter().map(|p| p.name.as_str()).collect();
    let before_names: BTreeSet<&str> = named_before.iter().map(|p| p.name.as_str()).collect();

    // Parameters present on both sides under the same name.
    for old in &named_before {
        if let Some(new) = named_after.iter().find(|p| p.name == old.name) {
            compare_param(old, new, &mut push);
        }
    }

    // Parameters that exist on one side only: pair renames, then report the rest.
    let lost: Vec<&Param> = named_before
        .iter()
        .copied()
        .filter(|p| !after_names.contains(p.name.as_str()))
        .collect();
    let gained: Vec<&Param> = named_after
        .iter()
        .copied()
        .filter(|p| !before_names.contains(p.name.as_str()))
        .collect();
    let renames = pair_renames(&named_before, &named_after, &lost, &gained);
    let after_has_var_keyword = after_var_keyword.is_some();
    for (old, new) in &renames {
        compare_param(old, new, &mut push);
        let (from, to) = (old.name.clone(), new.name.clone());
        if old.kind == ParamKind::PositionalOnly {
            push(
                Compatibility::Compatible,
                ReasonKind::PositionalOnlyRenamed { from, to },
            );
        } else if after_has_var_keyword {
            push(
                Compatibility::Review,
                ReasonKind::ParameterRenamedIntoVarKeyword { from, to },
            );
        } else {
            push(
                Compatibility::Breaking,
                ReasonKind::ParameterRenamed { from, to },
            );
        }
    }
    let is_renamed_from = |p: &Param| renames.iter().any(|(old, _)| std::ptr::eq(*old, p));
    let is_renamed_to = |p: &Param| renames.iter().any(|(_, new)| std::ptr::eq(*new, p));

    for old in lost.iter().copied().filter(|p| !is_renamed_from(p)) {
        push(
            Compatibility::Breaking,
            ReasonKind::ParameterRemoved {
                name: old.name.clone(),
            },
        );
    }

    for new in gained.iter().copied().filter(|p| !is_renamed_to(p)) {
        classify_added(
            new,
            &named_after,
            before_var_positional.is_some(),
            &before_names,
            &mut push,
        );
    }

    // Parameters a caller could pass by position both before and after must keep their order.
    let positional_in = |params: &[&Param]| -> BTreeSet<String> {
        params
            .iter()
            .filter(|p| p.kind.accepts_position())
            .map(|p| p.name.clone())
            .collect()
    };
    let common: BTreeSet<String> = positional_in(&named_before)
        .intersection(&positional_in(&named_after))
        .cloned()
        .collect();
    let order = |params: &[&Param]| -> Vec<String> {
        params
            .iter()
            .filter(|p| p.kind.accepts_position() && common.contains(&p.name))
            .map(|p| p.name.clone())
            .collect()
    };
    if order(&named_before) != order(&named_after) {
        push(Compatibility::Breaking, ReasonKind::PositionalOrderChanged);
    }

    if before.returns != after.returns {
        push(Compatibility::Review, ReasonKind::ReturnAnnotationChanged);
    }

    let class = reasons
        .iter()
        .map(|reason| reason.class)
        .max()
        .unwrap_or(Compatibility::Compatible);
    SignatureCompat { class, reasons }
}

fn find_kind(shape: &SignatureShape, kind: ParamKind) -> Option<&Param> {
    shape.params.iter().find(|p| p.kind == kind)
}

/// Parameters a caller can address individually, in declaration order.
fn named_params(shape: &SignatureShape) -> impl Iterator<Item = &Param> {
    shape
        .params
        .iter()
        .filter(|p| !matches!(p.kind, ParamKind::VarPositional | ParamKind::VarKeyword))
}

fn compare_param(old: &Param, new: &Param, push: &mut impl FnMut(Compatibility, ReasonKind)) {
    let name = || new.name.clone();
    if old.kind != new.kind {
        let keeps_position = !old.kind.accepts_position() || new.kind.accepts_position();
        let keeps_name = !old.kind.accepts_name() || new.kind.accepts_name();
        if keeps_position && keeps_name {
            push(
                Compatibility::Compatible,
                ReasonKind::KindWidened { name: name() },
            );
        } else {
            push(
                Compatibility::Breaking,
                ReasonKind::KindNarrowed { name: name() },
            );
        }
    }
    match (&old.default, &new.default) {
        (None, Some(_)) => push(
            Compatibility::Compatible,
            ReasonKind::DefaultAdded { name: name() },
        ),
        (Some(_), None) => push(
            Compatibility::Breaking,
            ReasonKind::DefaultRemoved { name: name() },
        ),
        (Some(a), Some(b)) if a != b => {
            push(
                Compatibility::Compatible,
                ReasonKind::DefaultChanged { name: name() },
            );
        }
        _ => {}
    }
    if old.annotation != new.annotation {
        push(
            Compatibility::Review,
            ReasonKind::AnnotationChanged { name: name() },
        );
    }
}

/// Pair each lost parameter with the gained one that took its place.
///
/// Positional parameters pair when they sit at the same position with the same kind. Keyword-only
/// parameters pair when exactly one was lost and one gained.
fn pair_renames<'a>(
    before: &[&'a Param],
    after: &[&'a Param],
    lost: &[&'a Param],
    gained: &[&'a Param],
) -> Vec<(&'a Param, &'a Param)> {
    let mut pairs = Vec::new();
    for old in lost.iter().filter(|p| p.kind.accepts_position()) {
        let index = positional_index(before, old);
        let counterpart = gained
            .iter()
            .find(|new| new.kind == old.kind && positional_index(after, new) == index);
        if let Some(new) = counterpart {
            pairs.push((*old, *new));
        }
    }
    let keyword_only = |params: &[&'a Param]| -> Vec<&'a Param> {
        params
            .iter()
            .copied()
            .filter(|p| p.kind == ParamKind::KeywordOnly)
            .collect()
    };
    if let ([old], [new]) = (
        keyword_only(lost).as_slice(),
        keyword_only(gained).as_slice(),
    ) {
        pairs.push((*old, *new));
    }
    pairs
}

fn positional_index(params: &[&Param], target: &Param) -> Option<usize> {
    params
        .iter()
        .filter(|p| p.kind.accepts_position())
        .position(|p| std::ptr::eq(*p, target))
}

fn classify_added(
    new: &Param,
    after: &[&Param],
    before_has_var_positional: bool,
    before_names: &BTreeSet<&str>,
    push: &mut impl FnMut(Compatibility, ReasonKind),
) {
    let name = new.name.clone();
    if new.default.is_none() {
        push(
            Compatibility::Breaking,
            ReasonKind::RequiredParameterAdded { name },
        );
        return;
    }
    if !new.kind.accepts_position() {
        push(
            Compatibility::Compatible,
            ReasonKind::OptionalParameterAdded { name },
        );
        return;
    }
    // An optional positional is safe only when it comes after every positional that survived.
    let index = positional_index(after, new).unwrap_or(0);
    let appended = after
        .iter()
        .filter(|p| p.kind.accepts_position())
        .skip(index + 1)
        .all(|p| !before_names.contains(p.name.as_str()));
    if !appended {
        push(
            Compatibility::Breaking,
            ReasonKind::OptionalPositionalInserted { name },
        );
    } else if before_has_var_positional {
        push(
            Compatibility::Breaking,
            ReasonKind::OptionalPositionalShiftsVarArgs { name },
        );
    } else {
        push(
            Compatibility::Compatible,
            ReasonKind::OptionalParameterAdded { name },
        );
    }
}
