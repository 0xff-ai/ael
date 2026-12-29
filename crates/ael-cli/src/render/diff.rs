use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Display, Write as _};

use ael_model::diff::{BreakingChange, ContractTextChange, EntityChange, FieldChange};
use ael_model::{
    Change, Diagnostic, EntityKey, Regime, Rule, Severity, UnusedWaiver, WaivedDiagnostic,
};
use askama::Template;
use serde::Deserialize as _;
use serde_json::Value;
use similar::{ChangeTag, TextDiff};

use crate::FailOn;
use crate::render::{code_list, format_regime};
use ael_engine::{DiffReport, DiffTarget, GitRev, PinnedChangeKind, PinnedChangeStatus};

/// Keep authored text inside a single Markdown item, including multiline statements.
fn escape(value: impl Display) -> String {
    let mut out = String::new();
    for ch in value.to_string().chars() {
        match ch {
            '\n' => out.push_str("<br>"),
            '\r' => (),
            '&' | '<' | '>' | '[' | ']' | '(' | ')' | '`' | '*' | '_' | '~' | '!' | '\\' | '@'
            | '#' | '|' => {
                let _ = write!(out, "&#{};", u32::from(ch));
            }
            _ => out.push(ch),
        }
    }
    out
}

fn review_names(report: &DiffReport) -> BTreeMap<&EntityKey, String> {
    let mut titles = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for e in &report.review_entities {
        let title = if !e.title.trim().is_empty() {
            e.title.clone()
        } else if let Some(sentence) = e.statement.trim().split_inclusive(['.', '?', '!']).next() {
            let mut short: String = sentence.chars().take(110).collect();
            if short.len() < sentence.len() {
                short.push('…');
            }
            short
        } else {
            e.key.to_string()
        };
        *counts.entry(title.clone()).or_insert(0) += 1;
        titles.insert(&e.key, title);
    }
    for (key, title) in &mut titles {
        if counts[title] > 1 {
            let _ = write!(title, " ({})", key.id);
        }
    }
    titles
}

/// Render a `holds_in` value as one condition per alternative.
fn regimes(value: Option<&Value>) -> String {
    let regimes: BTreeSet<Regime> = value
        .and_then(|value| BTreeSet::deserialize(value).ok())
        .unwrap_or_default();
    if regimes.is_empty() {
        return "always".into();
    }
    let conditions: Vec<_> = regimes.iter().map(format_regime).collect();
    format!("when {}", conditions.join(", or when "))
}

fn field_delta(field: &FieldChange) -> String {
    fn values(value: Option<&Value>) -> &[Value] {
        match value {
            Some(Value::Array(items)) => items,
            Some(item) => std::slice::from_ref(item),
            None => &[],
        }
    }
    if field.field == "holds_in" {
        // Code spans cannot hold escaped text, so authored values are shown without them.
        let plain = |value| escape(regimes(value).replace('`', ""));
        return format!(
            "**Condition changed** — {} → {}",
            plain(field.before.as_ref()),
            plain(field.after.as_ref())
        );
    }
    let before = values(field.before.as_ref());
    let after = values(field.after.as_ref());
    let difference = |a: &[Value], b: &[Value]| {
        a.iter()
            .filter(|v| !b.contains(v))
            .map(|v| format!("“{}”", v.as_str().map_or_else(|| escape(v), escape)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let old = difference(before, after);
    let new = difference(after, before);
    let (verb, delta) = match (old.is_empty(), new.is_empty()) {
        (true, true) => ("reordered", difference(after, &[])),
        (true, false) => ("added", new),
        (false, true) => ("removed", old),
        _ => ("changed", format!("{old} → {new}")),
    };
    let label = match field.field.as_str() {
        "pre" => format!("Precondition {verb}"),
        "post" => format!("Postcondition {verb}"),
        "bounds" => "Bound loosened or removed".into(),
        "preserves" => "Invariant no longer preserved".into(),
        "satisfies" => "Requirement no longer satisfied".into(),
        "scope" | "impl.code" => "Scope narrowed".into(),
        f if f.starts_with("forbids[") || f == "forbids" => {
            "Previously forbidden dependency allowed".into()
        }
        f => format!("{} {verb}", escape(f)),
    };
    format!("**{label}** — {delta}")
}

fn proof(kind: PinnedChangeKind, removed: bool, key: Option<&EntityKey>, location: &str) -> String {
    let label = match (kind, removed) {
        (PinnedChangeKind::Signature, _) => "Bound signature changed",
        (PinnedChangeKind::Label, true) => "Labeled code binding removed or redirected",
        (PinnedChangeKind::Label, false) => "Labeled code block modified",
        (_, true) => "Verification binding removed or redirected",
        (PinnedChangeKind::VerifierSymbol, false) => {
            return format!(
                "**Verification test modified**{location}<br>Check that the assertion wasn't weakened."
            );
        }
        (PinnedChangeKind::VerifierFile, false) => {
            let noun = key.map_or("promise", |k| k.kind.as_str());
            return format!(
                "**Verification file modified**{location}<br>Check that the edit preserves the assertions supporting this {noun}."
            );
        }
    };
    format!("**{label}**{location}")
}

fn breaking_item(
    report: &DiffReport,
    change: &BreakingChange,
    name: impl Fn(&EntityKey) -> String,
    gaps: &BTreeMap<&EntityKey, String>,
) -> String {
    match change {
        BreakingChange::EntityRemoved { key } => format!("{} — **Removed**", name(key)),
        BreakingChange::FieldChanged { key, field } if field == "impl.verifiers" => {
            let mut line = format!("{} — **Last verification evidence removed**", name(key));
            if let Some(reason) = gaps.get(key) {
                let _ = write!(line, "<br>Verification gap declared — {reason}");
            }
            line
        }
        BreakingChange::FieldChanged { key, field } => {
            let delta = report
                .diff
                .changes
                .iter()
                .find(|c| c.key() == key)
                .and_then(|c| match c {
                    EntityChange::Amended { fields, .. }
                    | EntityChange::RenamedEntity { fields, .. } => {
                        fields.iter().find(|f| f.field == *field)
                    }
                    _ => None,
                })
                .expect("breaking field belongs to an entity change");
            format!("{} — {}", name(key), field_delta(delta))
        }
        BreakingChange::TypeOnlyBoundaryWeakened { key, target } => format!(
            "{} — **Explicit type-only imports/exports now allowed** — effective boundary to {}",
            name(key),
            name(target)
        ),
        BreakingChange::ConfigChanged { field, detail } => {
            format!("{} — {}", escape(field), escape(detail))
        }
        BreakingChange::Drift {
            entity,
            loc,
            rule,
            message,
            verifier_kind,
            ..
        } => {
            let mut line = entity
                .as_ref()
                .map(|k| format!("{} — ", name(k)))
                .unwrap_or_default();
            let location = loc
                .as_ref()
                .map(|l| format!(" · {}:{}", escape(l.file.display()), l.line))
                .unwrap_or_default();
            let kind = match rule {
                Rule::DriftSignatureChanged => Some(PinnedChangeKind::Signature),
                Rule::DriftLabelModified => Some(PinnedChangeKind::Label),
                Rule::DriftVerifierModified
                    if *verifier_kind == Some(ael_model::VerifierKind::File) =>
                {
                    Some(PinnedChangeKind::VerifierFile)
                }
                Rule::DriftVerifierModified => Some(PinnedChangeKind::VerifierSymbol),
                _ => None,
            };
            if let Some(kind) = kind {
                line.push_str(&proof(kind, false, entity.as_ref(), &location));
            } else {
                line.push_str(&escape(message));
                line.push_str(&location);
            }
            line
        }
    }
}

/// Empty output means that the comparison succeeded without a review item.
#[must_use]
pub fn pr_comment(report: &DiffReport) -> String {
    if !report.needs_pr_review() {
        return String::new();
    }
    let names = review_names(report);
    let name = |key: &EntityKey| {
        format!(
            "**{}** ({})",
            names.get(key).map_or_else(|| escape(key), escape),
            key.kind.as_str()
        )
    };
    let mut items = Vec::new();
    let mut last = BTreeSet::new();
    let gaps: BTreeMap<_, _> = report
        .gap_changes
        .iter()
        .filter(|g| g.needs_review())
        .map(|g| {
            (
                &g.key,
                g.after
                    .difference(&g.before)
                    .map(escape)
                    .collect::<Vec<_>>()
                    .join(" · "),
            )
        })
        .collect();
    for change in &report.diff.breaking_changes {
        if let BreakingChange::FieldChanged { key, field } = change
            && field == "impl.verifiers"
        {
            last.insert(key);
        }
        let item = breaking_item(report, change, name, &gaps);
        items.push(format!("🔴 {item}"));
    }
    for c in &report.diff.contract_text_changes {
        items.push(format!(
            "{} — **Contract wording changed**<br>Before — {}<br>After — {}",
            name(&c.key),
            escape(&c.before),
            escape(&c.after)
        ));
    }
    for c in &report.pinned_changes {
        let removed = c.status == PinnedChangeStatus::RemovedOrRepointed;
        if removed
            && last.contains(&c.entity)
            && matches!(
                c.kind,
                PinnedChangeKind::VerifierSymbol | PinnedChangeKind::VerifierFile
            )
        {
            continue;
        }
        let target = match c.kind {
            PinnedChangeKind::VerifierSymbol | PinnedChangeKind::Signature => {
                escape(short_symbol_name(&c.target))
            }
            _ => escape(&c.target),
        };
        let mut location = format!(" · {target}");
        if let Some(file) = &c.file
            && *file != c.target
        {
            let _ = write!(location, " · {}", escape(file));
        }
        items.push(format!(
            "{} — {}",
            name(&c.entity),
            proof(c.kind, removed, Some(&c.entity), &location)
        ));
    }
    for (key, reason) in gaps {
        if !last.contains(key) {
            items.push(format!(
                "{} — **Verification gap declared**<br>{reason}",
                name(key)
            ));
        }
    }
    for w in report.waiver_changes.iter().filter(|w| w.needs_review()) {
        let mut line = format!(
            "**Waiver** — {} · {} · {}",
            escape(&w.change_title),
            escape(&w.change_id),
            escape(&w.rule)
        );
        if w.applied {
            line.push_str(" · **Suppressed a finding**");
        }
        for (label, terms) in [("Before", &w.before), ("After", &w.after)] {
            if let Some(t) = terms {
                let scope = t.scope.iter().map(name).collect::<Vec<_>>().join(", ");
                let _ = write!(line, "<br>{label} — {scope} · {}", escape(&t.justification));
            }
        }
        items.push(line);
    }
    comment_body(report.has_breaking_changes(), items)
}

fn comment_body(breaking: bool, items: Vec<String>) -> String {
    let verdict = if breaking {
        "🔴 AEL — Breaking changes"
    } else {
        "🟡 AEL — Review required"
    };
    let mut out = format!("<!-- ael-diff-comment -->\n### {verdict}\n\n");
    let mut omitted = 0;
    let mut shown = 0;
    for item in items {
        if out.len() + item.len() > 57000 {
            omitted += 1;
        } else {
            if shown == 8 {
                out.push_str("\n<details><summary>More review findings</summary>\n\n");
            }
            shown += 1;
            let _ = writeln!(out, "- {item}");
        }
    }
    if shown > 8 {
        out.push_str("\n</details>\n");
    }
    if omitted > 0 {
        let noun = if omitted == 1 { "finding" } else { "findings" };
        let _ = writeln!(
            out,
            "\n**{omitted} more {noun}** — See the full diff in CI."
        );
    }
    out
}

/// Render this diff report as a Markdown change review, printing an explicit gate verdict line
/// when `--fail-on` is set.
#[must_use]
pub fn diff(report: &DiffReport, fail_on: Option<FailOn>) -> String {
    let (status, gate) = if report.has_breaking_changes() {
        (
            "FAIL at every `--fail-on` level for breaking changes or blocking drift.",
            "FAIL",
        )
    } else if report.needs_pr_review() {
        (
            "human review required for contract text, pinned changes, verification gaps, or waivers. This diff passes `--fail-on=breaking`.",
            if fail_on == Some(FailOn::ReviewRequired) {
                "FAIL (review required)"
            } else {
                "PASS (review required)"
            },
        )
    } else if report
        .drift_findings
        .iter()
        .any(|d| d.severity == Severity::Warning)
    {
        (
            "warnings only. Run `ael check --strict` for full validation.",
            "PASS (warnings do not fail the gate)",
        )
    } else {
        ("no breaking changes.", "PASS")
    };

    let added_structural = report
        .diff
        .changes
        .iter()
        .filter(|c| matches!(c, EntityChange::Added { key, .. } if key.kind.is_structural()))
        .count();
    let touched_intent_or_reasoning = report
        .diff
        .changes
        .iter()
        .any(|c| c.key().kind.is_intent_or_reasoning());
    let granularity_note = (added_structural > 0 && !touched_intent_or_reasoning).then(|| {
            format!(
                "Added {added_structural} structural entity(ies) with no intent or reasoning changes (`req`/`con`/`inv`/`msr`/`dec`/`trd`/`asm`). Verify these represent genuine boundaries or contracts rather than 1:1 code mirroring."
            )
        });

    let semantic_entries: Vec<SemanticEntryView> = report
        .diff
        .changes
        .iter()
        .map(SemanticEntryView::from_change)
        .collect();

    let pinned_changes: Vec<PinnedChangeView<'_>> = report
        .pinned_changes
        .iter()
        .map(|d| PinnedChangeView {
            badge: match (d.status, &d.compat) {
                (PinnedChangeStatus::Repinned, Some(compat)) => {
                    format!("repinned: {}", compat.class)
                }
                (PinnedChangeStatus::Repinned, None) => "repinned".to_owned(),
                (PinnedChangeStatus::RemovedOrRepointed, _) => "removed/repointed".to_owned(),
            },
            kind: match d.kind {
                PinnedChangeKind::Signature => "signature",
                PinnedChangeKind::VerifierSymbol => "verifier",
                PinnedChangeKind::VerifierFile => "verifier file",
                PinnedChangeKind::Label => "label",
            },
            target_short: short_symbol_name(&d.target),
            entity: &d.entity,
            file: d.file.as_deref(),
            detail: &d.detail,
            compat_reasons: d
                .compat
                .as_ref()
                .filter(|c| !c.reasons.is_empty())
                .map(|c| c.reasons.join("; ")),
        })
        .collect();

    let gaps = report
        .gap_changes
        .iter()
        .filter(|g| g.needs_review())
        .map(|g| {
            let added: Vec<_> = g.after.difference(&g.before).cloned().collect();
            format!("Gap on `{}` — {}", g.key, added.join(" · "))
        });
    let waivers = report
        .waiver_changes
        .iter()
        .filter(|w| w.needs_review())
        .map(|w| {
            let mut line = format!("Waiver `[{}]` of `{}`", w.change_id, w.rule);
            if w.applied {
                line.push_str(" — suppressed a finding");
            }
            for (label, terms) in [("before", &w.before), ("after", &w.after)] {
                if let Some(t) = terms {
                    let scope: Vec<_> = t.scope.iter().map(ToString::to_string).collect();
                    let _ = write!(
                        line,
                        "\n  - {label}: [{}] — {}",
                        scope.join(", "),
                        t.justification
                    );
                }
            }
            line
        });

    let mut non_invariant_drift = Vec::new();
    let mut invariant_findings = Vec::new();
    for d in &report.drift_findings {
        if d.rule == Rule::VerifyRerunRequired {
            invariant_findings.push(d);
        } else {
            non_invariant_drift.push(DriftLineView {
                severity: d.severity,
                rule: d.rule,
                loc: d
                    .loc
                    .as_ref()
                    .map(|l| format!("{}:{}", l.file.display(), l.line)),
                message: &d.message,
            });
        }
    }
    let (invariant_groups, verifiers) = group_invariant_drift(&invariant_findings);

    let tpl = DiffTemplate {
        base: &report.base,
        head: &report.head,
        status,
        gate: fail_on.map(|_| gate),
        breaking_changes: &report.diff.breaking_changes,
        contract_text_changes: &report.diff.contract_text_changes,
        pinned_changes,
        gaps_and_waivers: gaps.chain(waivers).collect(),
        active_changes: &report.active_changes,
        granularity_note,
        semantic_entries,
        impacted_invariants: &report.diff.impacted_invariants,
        impacted_decisions: &report.diff.impacted_decisions,
        non_invariant_drift,
        invariant_groups,
        verifiers,
        waived_drift: &report.waived_drift,
        unmatched_waivers: &report.unmatched_waivers,
    };
    super::render_with_newline(tpl)
}

#[derive(Template)]
#[template(path = "diff.md", escape = "none")]
struct DiffTemplate<'a> {
    base: &'a GitRev,
    head: &'a DiffTarget,
    status: &'static str,
    gate: Option<&'static str>,
    breaking_changes: &'a [BreakingChange],
    contract_text_changes: &'a [ContractTextChange],
    pinned_changes: Vec<PinnedChangeView<'a>>,
    gaps_and_waivers: Vec<String>,
    active_changes: &'a [Change],
    granularity_note: Option<String>,
    semantic_entries: Vec<SemanticEntryView>,
    impacted_invariants: &'a [EntityKey],
    impacted_decisions: &'a [EntityKey],
    non_invariant_drift: Vec<DriftLineView<'a>>,
    invariant_groups: Vec<InvariantFileGroup>,
    verifiers: Vec<String>,
    waived_drift: &'a [WaivedDiagnostic],
    unmatched_waivers: &'a [UnusedWaiver],
}

impl DiffTemplate<'_> {
    fn has_impact(&self) -> bool {
        !self.impacted_invariants.is_empty() || !self.impacted_decisions.is_empty()
    }

    fn drift_is_clean(&self) -> bool {
        self.non_invariant_drift.is_empty()
            && self.invariant_groups.is_empty()
            && self.waived_drift.is_empty()
    }
}

struct PinnedChangeView<'a> {
    badge: String,
    kind: &'static str,
    target_short: String,
    entity: &'a EntityKey,
    file: Option<&'a str>,
    detail: &'a str,
    compat_reasons: Option<String>,
}

struct SemanticEntryView {
    headline: String,
    field_lines: Vec<String>,
}

impl SemanticEntryView {
    fn from_change(change: &EntityChange) -> Self {
        match change {
            EntityChange::Added {
                key,
                subtype,
                headline,
                ..
            } => Self {
                headline: format_added_or_removed(
                    "ADDED",
                    key,
                    subtype.as_deref(),
                    headline.as_deref(),
                ),
                field_lines: Vec::new(),
            },
            EntityChange::Removed {
                key,
                subtype,
                headline,
                ..
            } => Self {
                headline: format_added_or_removed(
                    "REMOVED",
                    key,
                    subtype.as_deref(),
                    headline.as_deref(),
                ),
                field_lines: Vec::new(),
            },
            EntityChange::RenamedEntity {
                key,
                from_key,
                fields,
                ..
            } => Self {
                headline: format!("**RENAMED** `{from_key}` → `{key}`"),
                field_lines: fields.iter().flat_map(format_field_change_lines).collect(),
            },
            EntityChange::Amended {
                key,
                subtype,
                fields,
                ..
            } => {
                let sub = subtype
                    .as_deref()
                    .map(|s| format!(" `[{s}]`"))
                    .unwrap_or_default();
                Self {
                    headline: format!("**AMENDED** `{key}`{sub}"),
                    field_lines: fields.iter().flat_map(format_field_change_lines).collect(),
                }
            }
        }
    }
}

struct DriftLineView<'a> {
    severity: Severity,
    rule: Rule,
    loc: Option<String>,
    message: &'a str,
}

struct InvariantFileGroup {
    file: String,
    symbols: Vec<InvariantSymbolRow>,
}

struct InvariantSymbolRow {
    symbol: String,
    invariants: String,
}

fn group_invariant_drift(findings: &[&Diagnostic]) -> (Vec<InvariantFileGroup>, Vec<String>) {
    let mut grouped: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    let mut verifiers: BTreeSet<String> = BTreeSet::new();

    for d in findings {
        let inv_name = d
            .entity
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_else(|| "invariant".to_string());
        let (triggers_part, verify_part) = split_invariant_message(&d.message);
        if let Some(verify) = verify_part {
            for check in verify.split(", ") {
                let trimmed = check.trim();
                if !trimmed.is_empty() {
                    verifiers.insert(trimmed.to_string());
                }
            }
        }

        let parsed_triggers = parse_invariant_triggers(triggers_part);
        if parsed_triggers.is_empty() {
            let file = d
                .loc
                .as_ref()
                .map(|l| l.file.display().to_string())
                .unwrap_or_else(|| "(workspace)".to_string());
            grouped
                .entry(file)
                .or_default()
                .entry("(file-level)".to_string())
                .or_default()
                .insert(inv_name);
        } else {
            for (file, symbols) in parsed_triggers {
                if symbols.is_empty() {
                    grouped
                        .entry(file)
                        .or_default()
                        .entry("(file-level)".to_string())
                        .or_default()
                        .insert(inv_name.clone());
                } else {
                    for sym in symbols {
                        grouped
                            .entry(file.clone())
                            .or_default()
                            .entry(short_symbol_name(&sym))
                            .or_default()
                            .insert(inv_name.clone());
                    }
                }
            }
        }
    }

    let groups = grouped
        .into_iter()
        .map(|(file, by_sym)| InvariantFileGroup {
            file,
            symbols: by_sym
                .into_iter()
                .map(|(symbol, invs)| InvariantSymbolRow {
                    symbol,
                    invariants: code_list(invs),
                })
                .collect(),
        })
        .collect();
    (groups, verifiers.into_iter().collect())
}

fn split_invariant_message(msg: &str) -> (&str, Option<&str>) {
    if let Some((prefix, rest)) = msg.rsplit_once(" (verified by: ")
        && let Some(verify) = rest.strip_suffix(')')
    {
        return (prefix, Some(verify));
    }
    if let Some((prefix, _)) = msg.rsplit_once(" (no `impl.Bind`") {
        return (prefix, None);
    }
    (msg, None)
}

fn parse_invariant_triggers(prefix: &str) -> Vec<(String, Vec<String>)> {
    let Some((_, rest)) = prefix.split_once(" changed in ") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur = rest.trim();
    while !cur.is_empty() {
        if let Some(open) = cur.find(" (") {
            let next_comma = cur.find(", ");
            if let Some(c) = next_comma
                && c < open
            {
                let file = cur[..c].trim();
                if !file.is_empty() {
                    out.push((file.to_string(), Vec::new()));
                }
                cur = cur[c + 2..].trim();
                continue;
            }
            let file = cur[..open].trim();
            let after_open = &cur[open + 2..];
            if let Some(close) = after_open.find(')') {
                let syms: Vec<String> = after_open[..close]
                    .split(", ")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                out.push((file.to_string(), syms));
                cur = after_open[close + 1..].trim();
                if let Some(stripped) = cur.strip_prefix(',') {
                    cur = stripped.trim();
                }
                continue;
            }
        }
        if let Some((file, tail)) = cur.split_once(", ") {
            let file = file.trim();
            if !file.is_empty() {
                out.push((file.to_string(), Vec::new()));
            }
            cur = tail.trim();
        } else {
            out.push((cur.to_string(), Vec::new()));
            break;
        }
    }
    out
}

fn short_symbol_name(canonical: &str) -> String {
    let parts: Vec<&str> = canonical.split("::").collect();
    if parts.len() <= 2 {
        return canonical.to_string();
    }
    if parts.len() >= 3
        && parts[parts.len() - 2]
            .chars()
            .next()
            .is_some_and(char::is_uppercase)
    {
        return parts[parts.len() - 3..].join("::");
    }
    parts[parts.len() - 2..].join("::")
}

fn format_added_or_removed(
    verb: &str,
    key: &EntityKey,
    subtype: Option<&str>,
    headline: Option<&str>,
) -> String {
    let sub = subtype.map(|s| format!(" `[{s}]`")).unwrap_or_default();
    let desc = headline.map(|h| format!(" — {h}")).unwrap_or_default();
    format!("**{verb}** `{key}`{sub}{desc}")
}

fn format_field_change_lines(fc: &FieldChange) -> Vec<String> {
    let mut lines = Vec::new();
    if fc.field == "holds_in" {
        return vec![
            "  - `holds_in`:".into(),
            format!("    - before: {}", regimes(fc.before.as_ref())),
            format!("    - after: {}", regimes(fc.after.as_ref())),
        ];
    }
    match (fc.before.as_ref(), fc.after.as_ref()) {
        (Some(Value::Array(before)), Some(Value::Array(after))) => {
            let left: Vec<String> = before.iter().map(|v| compact_json(Some(v))).collect();
            let right: Vec<String> = after.iter().map(|v| compact_json(Some(v))).collect();
            let left_refs: Vec<&str> = left.iter().map(String::as_str).collect();
            let right_refs: Vec<&str> = right.iter().map(String::as_str).collect();
            let diff = TextDiff::from_slices(&left_refs, &right_refs);
            lines.push(format!("  - `{}`:", fc.field));
            for change in diff.iter_all_changes() {
                match change.tag() {
                    ChangeTag::Delete => lines.push(format!("    - `- {}`", change.value())),
                    ChangeTag::Insert => lines.push(format!("    - `+ {}`", change.value())),
                    ChangeTag::Equal => {}
                }
            }
        }
        (Some(Value::Object(before)), Some(Value::Object(after))) => {
            let mut keys: BTreeSet<&String> = BTreeSet::new();
            keys.extend(before.keys());
            keys.extend(after.keys());
            lines.push(format!("  - `{}`:", fc.field));
            for k in keys {
                match (before.get(k), after.get(k)) {
                    (None, Some(v)) => {
                        lines.push(format!("    - `+ {k}`: `{}`", compact_json(Some(v))));
                    }
                    (Some(v), None) => {
                        lines.push(format!("    - `- {k}`: `{}`", compact_json(Some(v))));
                    }
                    (Some(a), Some(b)) if a != b => {
                        lines.push(format!(
                            "    - `~ {k}`: `{}` → `{}`",
                            compact_json(Some(a)),
                            compact_json(Some(b))
                        ));
                    }
                    _ => {}
                }
            }
        }
        _ => {
            lines.push(format!(
                "  - `{}`: `{}` → `{}`",
                fc.field,
                compact_json(fc.before.as_ref()),
                compact_json(fc.after.as_ref())
            ));
        }
    }
    lines
}

fn compact_json(val: Option<&Value>) -> String {
    match val {
        None => "∅".to_string(),
        Some(v) => serde_json::to_string(v).unwrap_or_else(|_| "<json>".to_string()),
    }
}
