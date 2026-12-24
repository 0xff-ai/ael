//! Workspace context declarations: [`SystemContext`], [`Term`], and [`WorkspaceContext`].
//!
//! Context declarations (`ael.System` and `ael.Term`) are anonymous, optional, first-class core
//! declarations that precede the four specification facets (Intent, Architecture, Behavior,
//! Reasoning). They carry no entity IDs, references, bindings, or pins.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_with::{DefaultOnNull, serde_as};

use crate::diagnostics::{Diagnostic, SourceLoc};
use crate::rule::Rule;
use crate::views::one_line;

/// Whole-workspace system framing (`ael.System`, at most one per workspace).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SystemContext {
    pub title: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loc: Option<SourceLoc>,
}

/// Canonical domain concept (`ael.Term`, repeatable; `title` is canonical).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Term {
    pub title: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub avoid: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loc: Option<SourceLoc>,
}

/// Validated workspace-level Context declarations preceding the four facets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WorkspaceContext {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemContext>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<Term>,
}

impl WorkspaceContext {
    /// True when neither `ael.System` nor any `ael.Term` is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.system.is_none() && self.terms.is_empty()
    }

    /// Deterministically assemble [`WorkspaceContext`] and run cross-value and cross-file
    /// validation, pushing `spec/schema` diagnostics for:
    /// - multiple `ael.System` declarations in one workspace,
    /// - duplicate `ael.Term` canonical titles across the workspace (case- and whitespace-folded),
    /// - a `Term` listing its own canonical title in `avoid`, or duplicate entries within one
    ///   `Term.avoid` list.
    ///
    /// Single-field non-blank constraints live in `schema/ael/context.k`. Per RFC #129, `avoid`
    /// is per-concept guidance rather than a global ban: Term A avoiding Term B's canonical title
    /// (or two terms sharing an `avoid` synonym) is valid.
    #[must_use]
    pub fn build(
        mut systems: Vec<SystemContext>,
        mut terms: Vec<Term>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Self {
        // Stable deterministic ordering by `(loc, normalized_title, raw_title, statement)` so
        // first-wins duplicate resolution and rendering order never depend on evaluation order.
        systems.sort_by(|a, b| {
            context_sort_key(a.loc.as_ref(), &a.title, &a.statement).cmp(&context_sort_key(
                b.loc.as_ref(),
                &b.title,
                &b.statement,
            ))
        });
        terms.sort_by(|a, b| {
            context_sort_key(a.loc.as_ref(), &a.title, &a.statement).cmp(&context_sort_key(
                b.loc.as_ref(),
                &b.title,
                &b.statement,
            ))
        });

        let mut system: Option<SystemContext> = None;
        let mut first_system_origin: Option<String> = None;

        for mut sys in systems {
            sys.title = one_line(&sys.title);
            sys.statement = one_line(&sys.statement);
            sys.description = trim_opt(sys.description);
            sys.rationale = trim_opt(sys.rationale);

            if let Some(first) = &first_system_origin {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecSchema,
                        format!(
                            "duplicate ael.System declaration (at most one per workspace; first declared {first})"
                        ),
                    )
                    .with_loc(sys.loc.clone()),
                );
            } else {
                first_system_origin = Some(format_origin(sys.loc.as_ref(), &sys.title));
                system = Some(sys);
            }
        }

        let mut accepted_terms = Vec::with_capacity(terms.len());
        let mut seen_titles: BTreeMap<String, String> = BTreeMap::new();
        let mut accepted_titles: BTreeSet<String> = BTreeSet::new();

        for mut term in terms {
            term.title = one_line(&term.title);
            term.statement = one_line(&term.statement);
            term.avoid = term.avoid.iter().map(|entry| one_line(entry)).collect();

            let title_key = normalize_context_key(&term.title);
            let mut valid = true;
            let mut seen_avoid = BTreeSet::new();

            for entry in &term.avoid {
                let avoid_key = normalize_context_key(entry);
                if !title_key.is_empty() && avoid_key == title_key {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecSchema,
                            format!(
                                "ael.Term `{}` cannot list its own canonical title `{entry}` in avoid",
                                term.title
                            ),
                        )
                        .with_loc(term.loc.clone()),
                    );
                    valid = false;
                }
                if !avoid_key.is_empty() && !seen_avoid.insert(avoid_key) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecSchema,
                            format!(
                                "ael.Term `{}` lists duplicate avoid entry `{entry}`",
                                term.title
                            ),
                        )
                        .with_loc(term.loc.clone()),
                    );
                    valid = false;
                }
            }

            if !title_key.is_empty() {
                if let Some(first) = seen_titles.get(&title_key) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecSchema,
                            format!(
                                "duplicate ael.Term `{}` (canonical term titles must be unique per workspace; first declared {first})",
                                term.title
                            ),
                        )
                        .with_loc(term.loc.clone()),
                    );
                } else {
                    seen_titles.insert(
                        title_key.clone(),
                        format_origin(term.loc.as_ref(), &term.title),
                    );
                }
            }

            if valid && (title_key.is_empty() || accepted_titles.insert(title_key)) {
                accepted_terms.push(term);
            }
        }

        Self {
            system,
            terms: accepted_terms,
        }
    }
}

/// Normalize a Context title or `avoid` entry for case- and whitespace-insensitive comparison.
#[must_use]
pub fn normalize_context_key(text: &str) -> String {
    one_line(text).to_lowercase()
}

fn context_sort_key<'a>(
    loc: Option<&'a SourceLoc>,
    title: &'a str,
    statement: &'a str,
) -> (
    bool,
    Option<(&'a std::path::Path, u64)>,
    String,
    &'a str,
    &'a str,
) {
    let loc_key = match loc {
        Some(l) => (false, Some((l.file.as_path(), l.line))),
        None => (true, None),
    };
    (
        loc_key.0,
        loc_key.1,
        normalize_context_key(title),
        title,
        statement,
    )
}

fn trim_opt(value: Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn format_origin(loc: Option<&SourceLoc>, title: &str) -> String {
    match loc {
        Some(l) => format!("at {}:{}", l.file.display(), l.line),
        None if !title.trim().is_empty() => format!("as `{}`", title.trim()),
        None => "earlier in the workspace".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn term(title: &str, statement: &str, avoid: &[&str], file: &str, line: u64) -> Term {
        Term {
            title: title.to_owned(),
            statement: statement.to_owned(),
            avoid: avoid.iter().map(|s| (*s).to_owned()).collect(),
            loc: Some(SourceLoc {
                file: PathBuf::from(file),
                line,
            }),
        }
    }

    #[test]
    fn build_preserves_first_valid_term_and_reports_self_conflict_duplicate_avoid_and_dups() {
        let mut diagnostics = Vec::new();
        let ctx = WorkspaceContext::build(
            Vec::new(),
            vec![
                term("route", "Later dup.", &[], ".ael/c.k", 3),
                term(
                    "Route",
                    "Self-conflicting earlier term.",
                    &["Route", "dup", "Dup"],
                    ".ael/a.k",
                    3,
                ),
                term("Route", "First valid term.", &["endpoint"], ".ael/b.k", 3),
            ],
            &mut diagnostics,
        );

        assert_eq!(ctx.terms.len(), 1);
        assert_eq!(ctx.terms[0].statement, "First valid term.");
        assert_eq!(
            ctx.terms[0].loc.as_ref().unwrap().file,
            Path::new(".ael/b.k")
        );

        assert!(diagnostics.iter().any(|d| {
            d.rule == Rule::SpecSchema
                && d.message.contains("own canonical title")
                && d.loc
                    .as_ref()
                    .is_some_and(|l| l.file == Path::new(".ael/a.k"))
        }));
        assert!(diagnostics.iter().any(|d| {
            d.rule == Rule::SpecSchema
                && d.message.contains("duplicate avoid entry")
                && d.loc
                    .as_ref()
                    .is_some_and(|l| l.file == Path::new(".ael/a.k"))
        }));
        for dup_file in [".ael/b.k", ".ael/c.k"] {
            assert!(diagnostics.iter().any(|d| {
                d.rule == Rule::SpecSchema
                    && d.message.contains("duplicate ael.Term")
                    && d.message.contains(".ael/a.k:3")
                    && d.loc
                        .as_ref()
                        .is_some_and(|l| l.file == Path::new(dup_file))
            }));
        }
    }
}
