//! Shared Markdown rendering helpers used across `context`, `history`, and `session`.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::path::Path;

use ael_ast::LanguageId;
use ael_model::views::DependencyUsage;
use ael_model::{
    Bound, ComponentForbid, ComponentUse, ConfigGateSpec, ParsedBound, ParsedTradeoff,
};
use askama::Template;
use itertools::Itertools as _;

/// Write a prominent partial-compile warning banner when `.ael/` had compilation errors.
///
/// Emits nothing when `compile_errors` is empty so healthy Markdown outputs remain byte-identical.
pub fn write_compile_warning_banner(out: &mut String, compile_errors: &[String]) {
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

/// Format a [`ConfigGateSpec`] with optional default and timing metadata.
#[must_use]
pub(crate) fn format_config_gate(gate: &ConfigGateSpec) -> String {
    let mut meta = Vec::new();
    if let Some(default_val) = &gate.default_value {
        meta.push(format!("default: {default_val}"));
    }
    if let Some(set_at) = &gate.set_at {
        meta.push(format!("set_at: {set_at}"));
    }
    let values = gate.gate.any_of.join(", ");
    if meta.is_empty() {
        format!("{} in [{values}]", gate.gate.config)
    } else {
        format!("{} in [{values}] ({})", gate.gate.config, meta.join(", "))
    }
}

/// Format a slice of [`ConfigGateSpec`] entries joined by ` && `.
#[must_use]
pub fn format_config_gates(gates: &[ConfigGateSpec]) -> String {
    gates.iter().map(format_config_gate).join(" && ")
}

fn format_workload_suffix(bound: &Bound) -> String {
    bound
        .workload
        .as_deref()
        .map(|w| format!(" ({w})"))
        .unwrap_or_default()
}

/// Format a [`ParsedBound`] as a compact inline expression.
#[must_use]
pub fn format_bound_inline(bound: &ParsedBound, show_owner: bool) -> String {
    let b = &bound.bound;
    let unit = bound
        .unit
        .as_deref()
        .map(|u| format!(" {u}"))
        .unwrap_or_default();
    let workload = format_workload_suffix(b);
    let threshold = format!("`{}` {} {}{unit}{workload}", b.measure, b.op, b.limit);
    if show_owner {
        format!("`{}` bounds {threshold}", bound.owner)
    } else {
        threshold
    }
}

/// Format a [`ParsedBound`] under a `Measure` section (displaying the owning entity and threshold).
#[must_use]
pub fn format_measure_bound_inline(bound: &ParsedBound) -> String {
    let wl = format_workload_suffix(&bound.bound);
    format!(
        "`{}` {} {}{wl}",
        bound.owner, bound.bound.op, bound.bound.limit
    )
}

/// Format a set of items distinguishing direct members from transitive members.
#[must_use]
pub fn format_direct_and_transitive<T: Ord + fmt::Display>(
    direct: &BTreeSet<T>,
    all: &BTreeSet<T>,
    backtick: bool,
) -> String {
    let formatted: Vec<String> = all
        .iter()
        .map(|item| {
            let base = if backtick {
                format!("`{item}`")
            } else {
                item.to_string()
            };
            if direct.contains(item) {
                base
            } else {
                format!("{base} (transitive)")
            }
        })
        .collect();
    formatted.join(", ")
}

/// Escape `text` for one Markdown table cell: pipes are escaped and line breaks become spaces.
#[must_use]
pub fn md_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

/// Join items as inline code, separated by commas.
pub(crate) fn code_list<T: fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    items
        .into_iter()
        .format_with(", ", |item, f| f(&format_args!("`{item}`")))
        .to_string()
}

/// Render a [`ParsedTradeoff`] section (`heading = true`) or nested bullet (`heading = false`).
pub fn render_tradeoff_item(out: &mut String, trd: &ParsedTradeoff, heading: bool) {
    let (indent, rationale_lbl, via_lbl, measures_lbl, assumes_lbl, citing_lbl) = if heading {
        let _ = writeln!(out, "### `{}` — {}\n", trd.key, trd.statement);
        (
            "",
            "**Rationale:**",
            "**Via:**",
            "**Measures:**",
            "**Assumes:**",
            "**Citing Decisions:**",
        )
    } else {
        let _ = writeln!(out, "- `{}` — {}", trd.key, trd.statement);
        (
            "  ",
            "`rationale`:",
            "`via`:",
            "`measures`:",
            "`assumes`:",
            "`citing_decisions`:",
        )
    };

    if let Some(description) = &trd.description {
        let _ = writeln!(out, "{indent}- {description}");
    }
    if let Some(rationale) = trd.rationale.as_deref()
        && !rationale.is_empty()
    {
        let _ = writeln!(out, "{indent}- {rationale_lbl} {rationale}");
    }
    if !trd.spec.via.is_empty() {
        let _ = writeln!(out, "{indent}- {via_lbl} {}", code_list(&trd.spec.via));
    }
    if heading {
        out.push_str("- **Sides:**\n");
    }
    for side in &trd.spec.sides {
        if heading {
            let _ = writeln!(
                out,
                "  - `{}` (**{}**): {}",
                side.item, side.direction, side.explanation
            );
        } else {
            let _ = writeln!(
                out,
                "  - `side` `{}` [{}]: {}",
                side.item, side.direction, side.explanation
            );
        }
        if !side.measures.is_empty() {
            let _ = writeln!(out, "    - {measures_lbl} {}", code_list(&side.measures));
        }
    }
    if !trd.spec.assumes.is_empty() {
        let _ = writeln!(
            out,
            "{indent}- {assumes_lbl} {}",
            code_list(&trd.spec.assumes)
        );
    }
    if !trd.citing_decisions.is_empty() {
        let _ = writeln!(
            out,
            "{indent}- {citing_lbl} {}",
            code_list(&trd.citing_decisions)
        );
    }
    if heading {
        out.push('\n');
    }
}

/// Each part appears once even when the author supplied both `Use.parts` and `calls`.
pub(crate) fn dependency_details(usage: &DependencyUsage, purpose: Option<&str>) -> Vec<String> {
    let mut details = Vec::new();
    if let Some(reason) = purpose {
        details.push(reason.to_owned());
    }
    if !usage.via.is_empty() {
        details.push(format!("via {}", code_list(&usage.via)));
    }
    for (part, origin) in &usage.parts {
        let mut sources = Vec::new();
        if origin.declared {
            sources.push("declared".to_owned());
        }
        if !origin.called_by.is_empty() {
            sources.push(format!("called by {}", code_list(&origin.called_by)));
        }
        details.push(format!("`{part}` ({})", sources.join(", ")));
    }
    details
}

pub(crate) fn dependency_cell(usage: &DependencyUsage, purpose: Option<&str>) -> String {
    let details = dependency_details(usage, purpose);
    if details.is_empty() {
        "—".to_owned()
    } else {
        md_cell(&details.join(" · "))
    }
}

/// Format a [`ComponentUse`] dependency context suffix (`[via: ...; parts: ...] — purpose`).
///
/// Returns an empty string when the entry has no annotations (`is_bare()`).
#[must_use]
pub fn format_component_use_context(entry: &ComponentUse, backtick: bool) -> String {
    let mut meta = Vec::new();
    if !entry.via.is_empty() {
        let via = format_ref_list(&entry.via, backtick);
        meta.push(format!("via: {via}"));
    }
    if !entry.parts.is_empty() {
        let parts = format_ref_list(&entry.parts, backtick);
        meta.push(format!("parts: {parts}"));
    }
    let mut out = String::new();
    if !meta.is_empty() {
        let _ = write!(out, " [{}]", meta.join("; "));
    }
    if let Some(purpose) = entry.purpose.as_deref()
        && !purpose.is_empty()
    {
        let _ = write!(out, " — {purpose}");
    }
    out
}

/// Format a [`ComponentUse`] entry as a single compact line (`` `target` [via: ...; parts: ...] — purpose``).
#[must_use]
pub fn format_component_use_inline(entry: &ComponentUse) -> String {
    format!(
        "`{}`{}",
        entry.target,
        format_component_use_context(entry, true)
    )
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
/// Returns an empty string when the entry has no annotations (`is_bare()`).
#[must_use]
pub fn format_component_forbid_context(entry: &ComponentForbid, backtick: bool) -> String {
    let mut out = String::new();
    if !entry.per.is_empty() {
        let rules = format_ref_list(&entry.per, backtick);
        let _ = write!(out, " [per: {rules}]");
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
pub fn format_component_forbid_inline(entry: &ComponentForbid) -> String {
    format!(
        "`{}`{}",
        entry.target,
        format_component_forbid_context(entry, true)
    )
}

/// Resolve a Markdown fenced-code language tag from a repository file path.
#[must_use]
pub fn code_fence_lang(file: &str) -> &'static str {
    let path = Path::new(file);
    if let Some(lang) = LanguageId::from_path(path) {
        return lang.code_fence_tag();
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
