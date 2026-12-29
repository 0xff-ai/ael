//! Native CLI and daemon report presentation.

mod check;
mod context;
mod contract;
mod diff;
mod features;
mod history;
mod map;
mod mermaid;
mod pin;
mod sarif;
mod scan;
mod show;
#[cfg(test)]
mod tests;
mod vet;

pub use check::check;
pub(crate) use check::error_reason;
pub use context::{compact_context, context};
pub use contract::contract;
pub use diff::{diff, pr_comment};
pub use features::features;
pub use history::history;
pub use map::map;
pub use mermaid::{MermaidOptions, render_architecture_mermaid};
pub use pin::pin;
#[cfg(test)]
pub use sarif::render_check_sarif;
pub use sarif::render_check_sarif_string;
pub use scan::scan;
pub use show::show;
pub use vet::vet;

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::path::Path;

use ael_model::{ComponentForbid, ComponentUse, Entity, EntityKind, ParsedTradeoff, Regime};
use askama::Template;
use itertools::Itertools as _;

pub(crate) use ael_engine::render::{code_list, md_cell};

/// Choose `singular` when `count == 1`, otherwise `plural`.
#[must_use]
pub(crate) const fn plural_noun<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 { singular } else { plural }
}

/// Format `"{count} {noun}"` using `singular` for 1 and `plural` otherwise.
#[must_use]
pub(crate) fn plural(count: usize, singular: &str, plural: &str) -> String {
    let noun = if count == 1 { singular } else { plural };
    format!("{count} {noun}")
}

/// Askama custom filters shared by CLI templates.
pub(super) mod filters {
    /// Format `"{count} {noun}"` using `singular` for 1 and `plural` otherwise.
    #[askama::filter_fn]
    pub fn plural<T: std::borrow::Borrow<usize>>(
        count: T,
        _values: &dyn askama::Values,
        singular: &str,
        plural: &str,
    ) -> askama::Result<String> {
        Ok(super::plural(*count.borrow(), singular, plural))
    }
}

/// Capitalized singular schema name for an [`EntityKind`] (e.g. `"State"`, `"Component"`).
#[must_use]
pub(crate) const fn kind_label(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Requirement => "Requirement",
        EntityKind::Invariant => "Invariant",
        EntityKind::Component => "Component",
        EntityKind::Interface => "Interface",
        EntityKind::State => "State",
        EntityKind::Operation => "Operation",
        EntityKind::Flow => "Flow",
        EntityKind::Decision => "Decision",
        EntityKind::Tradeoff => "Tradeoff",
        EntityKind::Assumption => "Assumption",
    }
}

fn render_with_newline(template: impl Template) -> String {
    let mut rendered = template.render().expect("template renders to a String");
    if !rendered.ends_with('\n') {
        rendered.push('\n');
    }
    rendered
}

/// Write a prominent partial-compile warning banner when `.ael/` had compilation errors.
///
/// Emits nothing when `compile_errors` is empty so healthy Markdown outputs remain byte-identical.
fn write_compile_warning_banner(out: &mut String, compile_errors: &[String]) {
    CompileWarningTemplate { compile_errors }
        .render_into(out)
        .expect("compile_warning.md renders to a String");
}

/// The banner `inspect.md` and `history.md` also include.
#[derive(Template)]
#[template(path = "compile_warning.md", escape = "none")]
struct CompileWarningTemplate<'a> {
    compile_errors: &'a [String],
}

/// Format a [`Regime`] as a condition: `` `mode` is `a`, `b` or `c` and `level` is `d` ``.
fn format_regime(regime: &Regime) -> String {
    regime
        .fields()
        .iter()
        .map(|(field, values)| {
            let quoted: Vec<_> = values.iter().map(|value| format!("`{value}`")).collect();
            let alternatives = match quoted.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
                _ => quoted.concat(),
            };
            format!("`{field}` is {alternatives}")
        })
        .join(" and ")
}

/// Regimes in which a guarantee holds, or `None` if it always holds.
fn holds_in_detail(regimes: &BTreeSet<Regime>) -> Option<DetailItem> {
    let mut conditions: Vec<String> = regimes.iter().map(format_regime).collect();
    match conditions.len() {
        0 => None,
        1 => Some(DetailItem::line(format!(
            "holds only when {}",
            conditions.remove(0)
        ))),
        _ => Some(DetailItem::unordered(
            "holds only when any of these is true:",
            conditions,
        )),
    }
}

/// Format a set of items distinguishing direct members from transitive members.
#[must_use]
fn format_direct_and_transitive<T: Ord + fmt::Display>(
    direct: &BTreeSet<T>,
    all: &BTreeSet<T>,
) -> String {
    let formatted: Vec<String> = all
        .iter()
        .map(|item| {
            if direct.contains(item) {
                format!("`{item}`")
            } else {
                format!("`{item}` (transitive)")
            }
        })
        .collect();
    formatted.join(", ")
}

/// Structured bullet item with optional nested unordered or numbered sub-items.
pub(super) struct DetailItem {
    pub(super) text: String,
    pub(super) children: Vec<String>,
    pub(super) ordered: bool,
}

impl DetailItem {
    pub(super) fn line(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            children: Vec::new(),
            ordered: false,
        }
    }

    pub(super) fn unordered(text: impl Into<String>, children: Vec<String>) -> Self {
        Self {
            text: text.into(),
            children,
            ordered: false,
        }
    }

    pub(super) fn ordered(text: impl Into<String>, children: Vec<String>) -> Self {
        Self {
            text: text.into(),
            children,
            ordered: true,
        }
    }
}

/// Build plain-label detail items for a [`ParsedTradeoff`] shared by `inspect` and `show`.
pub(super) fn tradeoff_details(trd: &ParsedTradeoff) -> Vec<DetailItem> {
    let mut details = Vec::new();
    if let Some(rationale) = trd.rationale.as_deref()
        && !rationale.is_empty()
    {
        details.push(DetailItem::line(format!("rationale: {rationale}")));
    }
    if !trd.spec.via.is_empty() {
        details.push(DetailItem::line(format!(
            "via: {}",
            code_list(&trd.spec.via)
        )));
    }
    for side in &trd.spec.sides {
        details.push(DetailItem::line(format!(
            "side `{}` [{}]: {}",
            side.item, side.direction, side.explanation
        )));
    }
    if !trd.spec.assumes.is_empty() {
        details.push(DetailItem::line(format!(
            "assumes: {}",
            code_list(&trd.spec.assumes)
        )));
    }
    if !trd.citing_decisions.is_empty() {
        details.push(DetailItem::line(format!(
            "citing_decisions: {}",
            code_list(&trd.citing_decisions)
        )));
    }
    details
}

/// Render a [`ParsedTradeoff`] as an indented bullet list using [`tradeoff_details`].
pub(super) fn write_tradeoff_bullet(out: &mut String, trd: &ParsedTradeoff, base_indent: &str) {
    let _ = writeln!(out, "{base_indent}- `{}` — {}", trd.key, trd.statement);
    for detail in tradeoff_details(trd) {
        let _ = writeln!(out, "{base_indent}  - {}", detail.text);
        for (idx, child) in detail.children.iter().enumerate() {
            if detail.ordered {
                let _ = writeln!(out, "{base_indent}    {}. {child}", idx + 1);
            } else {
                let _ = writeln!(out, "{base_indent}    - {child}");
            }
        }
    }
}

/// Render the body bullets of a [`ParsedTradeoff`] in narrative style (`history`).
pub(super) fn render_tradeoff_body(
    out: &mut String,
    trd: &ParsedTradeoff,
    include_rationale: bool,
) {
    if include_rationale
        && let Some(rationale) = trd.rationale.as_deref()
        && !rationale.is_empty()
    {
        let _ = writeln!(out, "- **Rationale:** {rationale}");
    }
    if !trd.spec.via.is_empty() {
        let _ = writeln!(out, "- **Via:** {}", code_list(&trd.spec.via));
    }
    out.push_str("- **Sides:**\n");
    for side in &trd.spec.sides {
        let _ = writeln!(
            out,
            "  - `{}` (**{}**): {}",
            side.item, side.direction, side.explanation
        );
    }
    if !trd.spec.assumes.is_empty() {
        let _ = writeln!(out, "- **Assumes:** {}", code_list(&trd.spec.assumes));
    }
    if !trd.citing_decisions.is_empty() {
        let _ = writeln!(
            out,
            "- **Citing Decisions:** {}",
            code_list(&trd.citing_decisions)
        );
    }
}

/// Render a [`ParsedTradeoff`] heading section for narrative reports (`history`).
pub(super) fn render_tradeoff_heading(out: &mut String, trd: &ParsedTradeoff) {
    let _ = writeln!(out, "### `{}` — {}\n", trd.key, trd.statement);
    render_tradeoff_body(out, trd, true);
    out.push('\n');
}

/// ` [owner: <component>]` for an operation or state, and nothing for every other kind.
fn owner_tag(entity: &Entity) -> String {
    entity
        .owner()
        .map(|owner| format!(" [owner: {}]", owner.key().id))
        .unwrap_or_default()
}

/// Format a [`ComponentUse`] dependency context suffix (`— purpose`).
///
/// Returns an empty string when the entry has no context (`has_context()`).
#[must_use]
fn format_component_use_context(entry: &ComponentUse) -> String {
    entry
        .purpose
        .as_deref()
        .map(|purpose| format!(" — {purpose}"))
        .unwrap_or_default()
}

/// Format a [`ComponentUse`] entry as a single compact line (`` `target` — purpose``).
#[must_use]
fn format_component_use_inline(entry: &ComponentUse) -> String {
    format!("`{}`{}", entry.target, format_component_use_context(entry))
}

fn format_ref_list<T: fmt::Display>(items: &[T], backtick: bool) -> String {
    if backtick {
        code_list(items)
    } else {
        items.iter().join(", ")
    }
}

/// Format a [`ComponentForbid`] prohibition context suffix (`[per: ...] — reason`).
///
/// Returns an empty string when the entry has no context (`has_context()`).
#[must_use]
fn format_component_forbid_context(entry: &ComponentForbid, backtick: bool) -> String {
    let mut out = String::new();
    if let Some(rule) = &entry.per {
        let rule = format_ref_list(std::slice::from_ref(rule), backtick);
        let _ = write!(out, " [per: {rule}]");
    }
    if let Some(reason) = entry.reason.as_deref()
        && !reason.is_empty()
    {
        let _ = write!(out, " — {reason}");
    }
    out
}

/// Format a [`ComponentForbid`] entry as a single compact line (`` `target` [per: ...] — reason``).
#[must_use]
fn format_component_forbid_inline(entry: &ComponentForbid) -> String {
    format!(
        "`{}`{}",
        entry.target,
        format_component_forbid_context(entry, true)
    )
}

/// Resolve a Markdown fenced-code language tag from a repository file path.
#[must_use]
fn code_fence_lang(file: &str) -> &'static str {
    let path = Path::new(file);
    if let Some(tag) = ael_engine::code_fence_tag(path) {
        return tag;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("k") => "kcl",
        Some("js" | "jsx") => "js",
        Some("sql") => "sql",
        Some("proto") => "protobuf",
        Some("toml") => "toml",
        Some("md") => "markdown",
        _ => "",
    }
}

/// Join rendered batch items with `---` rules, ending in one newline.
fn join_items(items: impl Iterator<Item = String>) -> String {
    let mut body = items
        .map(|mut markdown| {
            markdown.truncate(markdown.trim_end_matches('\n').len());
            markdown
        })
        .join("\n\n---\n\n");
    body.push('\n');
    body
}

fn git_status(git: &ael_engine::GitHistoryStatus) -> String {
    if git.disabled {
        "disabled".into()
    } else if !git.git_available {
        "unavailable".into()
    } else if git.shallow {
        format!("shallow ({} commits)", git.commits_scanned)
    } else {
        format!("{} commits", git.commits_scanned)
    }
}

fn cycle_marker(in_cycle: bool) -> &'static str {
    if in_cycle { "yes" } else { "—" }
}
