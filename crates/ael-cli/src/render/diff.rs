use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Display, Write as _};

use ael_model::diff::{BreakingChange, ContractTextChange, EntityChange, FieldChange};
use ael_model::{Change, Diagnostic, EntityKey, Rule, Severity, UnusedWaiver, WaivedDiagnostic};
use askama::Template;
use serde_json::Value;
use similar::{ChangeTag, TextDiff};

use crate::render::code_list;
use ael_engine::DiffReport;
use ael_engine::drift::{LockedChangeKind, LockedChangeStatus};
use ael_engine::git::{DiffTarget, GitRev};

/// Render a GitHub PR comment with a stable marker for updating the same comment.
#[must_use]
pub fn pr_comment(report: &DiffReport) -> String {
    let (mut added, mut removed, mut modified) = (0, 0, 0);
    for change in &report.diff.changes {
        match change {
            EntityChange::Added { .. } => added += 1,
            EntityChange::Removed { .. } => removed += 1,
            EntityChange::Amended { .. } | EntityChange::RenamedEntity { .. } => modified += 1,
        }
    }

    let breaking = report.diff.breaking_changes.len();
    let contract = report.diff.contract_text_changes.len();
    let locked = report.locked_changes.len();
    let drift = report.drift_findings.len();
    let verdict = if report.has_breaking_changes() {
        format!("BREAKING CHANGES ({breaking})")
    } else if report.has_review_required() {
        format!("REVIEW REQUIRED ({})", contract + locked)
    } else {
        "PASS (0 breaking changes)".to_owned()
    };
    let mut out = format!(
        "<!-- ael-pr-review -->\n\
             ## AEL architecture — {verdict}\n\n\
             | Added | Removed | Modified | Breaking | Contract text | Locked changes | Code drift |\n\
             | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n\
             | {added} | {removed} | {modified} | {breaking} | {contract} | {locked} | {drift} |\n"
    );

    write_pr_details(
        &mut out,
        "Breaking changes",
        report.diff.breaking_changes.iter(),
    );
    write_pr_details(
        &mut out,
        "Code drift findings",
        report.drift_findings.iter().map(|d| {
            let mut detail = format!("[{}] {}", d.severity, d.rule);
            if let Some(loc) = &d.loc {
                let _ = write!(detail, " ({}:{})", loc.file.display(), loc.line);
            }
            let _ = write!(detail, ": {}", d.message);
            detail
        }),
    );
    write_pr_details(
        &mut out,
        "Contract text changes",
        report.diff.contract_text_changes.iter().map(|change| {
            format!(
                "{}\nBefore: {}\nAfter: {}",
                change.key, change.before, change.after
            )
        }),
    );
    write_pr_details(
        &mut out,
        "Locked changes",
        report
            .locked_changes
            .iter()
            .map(|delta| format!("{} — {}: {}", delta.entity, delta.target, delta.detail)),
    );
    out
}

/// Render this diff report as a Markdown change review, optionally printing an explicit
/// `--fail-on-breaking` gate verdict line.
#[must_use]
pub fn diff(report: &DiffReport, fail_on_breaking: bool) -> String {
    let gate_line = fail_on_breaking.then(|| {
            if report.has_breaking_changes() {
                format!(
                    "FAIL ({} breaking change(s) failed `--fail-on-breaking`)",
                    report.diff.breaking_changes.len()
                )
            } else if report.has_review_required() {
                "PASS (review required — contract text or locked changes below) — run `ael check --strict` for full architecture & lock validation".to_string()
            } else if report
                .drift_findings
                .iter()
                .any(|d| d.severity == Severity::Warning)
            {
                "PASS (warnings do not fail --fail-on-breaking) — run `ael check --strict` for full architecture & lock validation".to_string()
            } else {
                "PASS (no breaking changes) — run `ael check --strict` for full architecture & lock validation".to_string()
            }
        });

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

    let locked_changes: Vec<LockedChangeView<'_>> = report
        .locked_changes
        .iter()
        .map(|d| LockedChangeView {
            badge: match d.status {
                LockedChangeStatus::Relocked => "re-locked",
                LockedChangeStatus::RemovedOrRepointed => "removed/repointed",
            },
            kind: match d.kind {
                LockedChangeKind::Signature => "signature",
                LockedChangeKind::VerifierSymbol => "verifier",
                LockedChangeKind::VerifierFile => "verifier file",
                LockedChangeKind::Label => "label",
            },
            target_short: short_symbol_name(&d.target),
            entity: &d.entity,
            file: d.file.as_deref(),
            detail: &d.detail,
        })
        .collect();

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
        gate_line,
        breaking_changes: &report.diff.breaking_changes,
        contract_text_changes: &report.diff.contract_text_changes,
        locked_changes,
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

fn write_pr_details(
    out: &mut String,
    title: &str,
    entries: impl ExactSizeIterator<Item = impl Display>,
) {
    let count = entries.len();
    if count == 0 {
        return;
    }
    let _ = writeln!(out, "\n<details>\n<summary>{title} ({count})</summary>\n");
    for entry in entries {
        out.push_str("- ");
        // Repository-controlled text must stay inside its own bullet and cannot inject a marker.
        for ch in entry.to_string().chars() {
            match ch {
                '\r' => (),
                '\n' => out.push_str("<br>"),
                '&' | '<' | '>' | '[' | ']' | '(' | ')' | '`' | '*' | '_' | '~' | '!' | '\\'
                | '@' => {
                    let _ = write!(out, "&#{};", u32::from(ch));
                }
                _ => out.push(ch),
            }
        }
        out.push('\n');
    }
    out.push_str("\n</details>\n");
}

#[derive(Template)]
#[template(path = "diff.md", escape = "none")]
struct DiffTemplate<'a> {
    base: &'a GitRev,
    head: &'a DiffTarget,
    gate_line: Option<String>,
    breaking_changes: &'a [BreakingChange],
    contract_text_changes: &'a [ContractTextChange],
    locked_changes: Vec<LockedChangeView<'a>>,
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

struct LockedChangeView<'a> {
    badge: &'static str,
    kind: &'static str,
    target_short: String,
    entity: &'a EntityKey,
    file: Option<&'a str>,
    detail: &'a str,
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
