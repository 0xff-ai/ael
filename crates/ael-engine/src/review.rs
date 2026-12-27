//! Compact, non-interactive post-edit review attached to [`crate::CheckReport`].
//!
//! The review summarizes worktree changes, directly affected operations, declared gaps,
//! and protected verifier fan-out without executing bound tests. Advisory review data never
//! changes the structural check verdict.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::Role;
use ael_model::views::one_line;
use ael_model::{AgentDiagnostic, EdgeRel, EntityKey, EntityKind, Rule, Severity, VerifierRef};
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;
use crate::git::{DiffTarget, GitRepo, GitRev};
use crate::session::CheckReport;

const MAX_CHANGED_PATHS: usize = 20;
const MAX_REVIEWED_GAPS: usize = 20;
const MAX_RENDERED_GAPS: usize = 3;
const MAX_RENDERED_DIAGNOSTICS: usize = 6;
const MAX_RENDERED_CLAIMS: usize = 12;
const CLEAN_REVIEW_BUDGET: usize = 400;
const GAP_REVIEW_BUDGET: usize = 600;
const CLEAN_FOOTER: &str = "Verifier references resolved; bound tests were not executed by AEL.";
const NO_TESTS_FOOTER: &str = "Bound tests were not executed by AEL.";

/// Compact review attached to a [`CheckReport`] when `--review` is requested.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CheckReview {
    pub changed_files: usize,
    pub changed_paths: Vec<String>,
    pub affected_operations: Vec<ReviewedOperation>,
    pub relevant_gaps: Vec<ReviewedGap>,
    pub verifier_fanout: Vec<VerifierFanout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact_note: Option<String>,
}

impl CheckReview {
    fn empty(impact_note: Option<String>, verifier_fanout: Vec<VerifierFanout>) -> Self {
        Self {
            changed_files: 0,
            changed_paths: Vec::new(),
            affected_operations: Vec::new(),
            relevant_gaps: Vec::new(),
            verifier_fanout,
            impact_note,
        }
    }
}

/// One operation directly affected by the changed worktree files.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReviewedOperation {
    pub entity: String,
    pub title: String,
}

/// One declared `impl.Gap` relevant to the touched operations or obligations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReviewedGap {
    pub entity: String,
    pub reason: String,
}

/// Protected verifier fan-out for one modified verifier file.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VerifierFanout {
    pub file: String,
    pub whole_file: bool,
    pub claim_count: usize,
    pub claims: Vec<String>,
}

/// Minimal review for a read-only `.ael/` violation without running impact analysis.
#[must_use]
pub(crate) fn readonly_check_review() -> CheckReview {
    CheckReview::empty(
        Some(
            "spec/readonly: protected .ael/ specification changed; impact computation skipped"
                .to_owned(),
        ),
        Vec::new(),
    )
}

/// Build a compact review for `report`, summarizing impact only when the worktree has changes
/// against `pinned_base`.
///
/// A clean worktree against the base returns immediately without inspecting the workspace.
/// If the worktree diff is unavailable, the reason is disclosed in [`CheckReview::impact_note`]
/// and the structural check verdict is preserved.
pub(crate) fn build_check_review(
    report: &CheckReport,
    repo_root: &Path,
    pinned_base: Option<&GitRev>,
    bound: Option<&BoundWorkspace<'_>>,
    precomputed_changed: Option<Vec<String>>,
) -> CheckReview {
    let git = GitRepo::new(repo_root);
    let (mut changed_paths, impact_note) = match (pinned_base, precomputed_changed) {
        (Some(_), Some(paths)) => (paths, None),
        (Some(base), None) => match git.changed_files(base, &DiffTarget::Worktree) {
            Ok(paths) => (paths, None),
            Err(err) => (
                Vec::new(),
                Some(format!(
                    "worktree diff unavailable: {}",
                    truncate(&one_line(&err.to_string()), 160)
                )),
            ),
        },
        (None, _) => (
            Vec::new(),
            Some("no Git base revision; impact computation skipped".to_owned()),
        ),
    };
    changed_paths.sort();
    changed_paths.dedup();
    let verifier_fanout = compute_verifier_fanout(report, bound);
    if changed_paths.is_empty() {
        return CheckReview::empty(impact_note, verifier_fanout);
    }
    let changed_files = changed_paths.len();
    let (affected_operations, relevant_gaps) = collect_impact_summary(&changed_paths, bound);
    let impact_note = impact_note.or_else(|| {
        bound
            .is_none()
            .then(|| "workspace graph unavailable; impact summary skipped".to_owned())
    });
    CheckReview {
        changed_files,
        changed_paths: changed_paths.into_iter().take(MAX_CHANGED_PATHS).collect(),
        affected_operations,
        relevant_gaps,
        verifier_fanout,
        impact_note,
    }
}

fn collect_impact_summary(
    changed_paths: &[String],
    bound: Option<&BoundWorkspace<'_>>,
) -> (Vec<ReviewedOperation>, Vec<ReviewedGap>) {
    let Some(bound) = bound else {
        return (Vec::new(), Vec::new());
    };
    let graph = bound.graph();
    let index = bound.index();
    let mut direct_entities: BTreeSet<EntityKey> = BTreeSet::new();
    let mut component_entities: BTreeSet<EntityKey> = BTreeSet::new();

    for raw_path in changed_paths {
        let norm = ael_ast::normalize_repo_path(raw_path);
        let path = norm.as_ref();
        if path == ".ael" || path.starts_with(".ael/") {
            continue;
        }
        let is_test_file = index.role(path) == Some(Role::Test) || index.is_test_file(path);
        let mut direct: BTreeSet<EntityKey> = BTreeSet::new();
        for key in bound.path_root_keys(path) {
            if key.kind == EntityKind::Component {
                if !is_test_file {
                    component_entities.insert(key.clone());
                }
            } else {
                direct.insert(key.clone());
            }
        }
        direct.extend(
            bound
                .entities_for_verifier_path(path, index)
                .into_iter()
                .map(|entity| entity.key.clone()),
        );
        if !is_test_file {
            for entity in &direct {
                if let Some(component) = graph.owning_component(entity) {
                    component_entities.insert(component);
                }
            }
        }
        direct_entities.extend(direct);
    }

    let mut scoped_entities = BTreeSet::new();
    for component in &component_entities {
        scoped_entities.insert(component.clone());
        for rule in graph.incoming(component) {
            if rule.rel == EdgeRel::Scope
                && matches!(
                    rule.src.kind,
                    EntityKind::Invariant | EntityKind::Constraint
                )
            {
                scoped_entities.insert(rule.src.clone());
            }
        }
    }

    let mut affected_operations = Vec::new();
    let mut gap_tiers: BTreeMap<(String, String), u8> = BTreeMap::new();
    let mut add_gap = |tier: u8, entity: String, reason: String| {
        let current = gap_tiers.entry((entity, reason)).or_insert(tier);
        *current = (*current).min(tier);
    };
    for key in direct_entities
        .iter()
        .filter(|key| key.kind == EntityKind::Operation)
    {
        let entity = key.to_string();
        let title = graph
            .entities
            .get(key)
            .map(|e| e.title.clone())
            .unwrap_or_else(|| entity.clone());
        if let Some(binding) = graph.impl_bindings.get(key) {
            for gap in &binding.gaps {
                add_gap(0, entity.clone(), gap.reason.clone());
            }
        }
        affected_operations.push(ReviewedOperation { entity, title });
    }

    for (tier, keys) in [(1u8, &direct_entities), (2u8, &scoped_entities)] {
        for key in keys {
            if let Some(binding) = graph.impl_bindings.get(key) {
                for gap in &binding.gaps {
                    add_gap(tier, key.to_string(), gap.reason.clone());
                }
            }
        }
    }
    let mut ranked_gaps: Vec<(u8, String, String)> = gap_tiers
        .into_iter()
        .map(|((entity, reason), tier)| (tier, entity, reason))
        .collect();
    ranked_gaps.sort();
    let relevant_gaps = ranked_gaps
        .into_iter()
        .take(MAX_REVIEWED_GAPS)
        .map(|(_, entity, reason)| ReviewedGap { entity, reason })
        .collect();
    (affected_operations, relevant_gaps)
}

fn compute_verifier_fanout(
    report: &CheckReport,
    bound: Option<&BoundWorkspace<'_>>,
) -> Vec<VerifierFanout> {
    let mut claims_by_file: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for diag in report.diagnostics() {
        if diag.rule != Rule::DriftVerifierModified {
            continue;
        }
        let Some(loc) = &diag.loc else {
            continue;
        };
        let file = ael_ast::normalize_repo_path(&loc.file.to_string_lossy()).into_owned();
        let claims = claims_by_file.entry(file).or_default();
        if let Some(entity) = &diag.entity {
            claims.insert(entity.to_string());
        }
    }
    claims_by_file
        .into_iter()
        .filter_map(|(file, mut claims)| {
            let mut whole_file = false;
            if let Some(bound) = bound {
                let graph = bound.graph();
                for entity in bound.entities_for_verifier_path(&file, bound.index()) {
                    claims.insert(entity.key.to_string());
                    if graph.impl_bindings.get(&entity.key).is_some_and(|bind| {
                        bind.verifiers.iter().any(|v| {
                            matches!(
                                v,
                                VerifierRef::File(f)
                                    if ael_ast::normalize_repo_path(&f.path).as_ref() == file
                            )
                        })
                    }) {
                        whole_file = true;
                    }
                }
            }
            if claims.is_empty() {
                return None;
            }
            let claims: Vec<String> = claims.into_iter().collect();
            let claim_count = claims.len();
            Some(VerifierFanout {
                file,
                whole_file,
                claim_count,
                claims,
            })
        })
        .collect()
}

/// Render a compact, evidence-honest Markdown review for the terminal.
#[must_use]
pub fn render_check_review_markdown(report: &CheckReport, review: &CheckReview) -> String {
    if report.is_readonly_spec_violation() {
        return render_readonly(report);
    }
    if report.passed() {
        let limit = if review.relevant_gaps.is_empty() {
            CLEAN_REVIEW_BUDGET
        } else {
            GAP_REVIEW_BUDGET
        };
        return render_clean(review, limit);
    }
    render_failure(report, review)
}

fn render_clean(review: &CheckReview, limit: usize) -> String {
    let footer = truncate(CLEAN_FOOTER, limit.saturating_sub(1));
    let mut remaining = limit.saturating_sub(footer.len() + 1);
    let heading = truncate(&clean_heading(review), remaining.saturating_sub(1));
    remaining = remaining.saturating_sub(heading.len() + 1);
    let mut lines = vec![heading];

    let mut push_fit = |line: String, rem: &mut usize| -> bool {
        if line.len() < *rem {
            *rem -= line.len() + 1;
            lines.push(line);
            true
        } else {
            false
        }
    };

    if let Some(note) = &review.impact_note {
        let line = format!("Impact note: {}", truncate(&one_line(note), 180));
        if !push_fit(line.clone(), &mut remaining) && remaining > 24 {
            push_fit(truncate(&line, remaining - 1), &mut remaining);
        }
    }

    if review.relevant_gaps.is_empty() {
        push_fit(
            "No new findings or protected changes.".to_owned(),
            &mut remaining,
        );
    } else {
        let total_gaps = review.relevant_gaps.len();
        let mut rendered = 0usize;
        for gap in review.relevant_gaps.iter().take(MAX_RENDERED_GAPS) {
            let candidate = format!(
                "Gap: `{}` — {}",
                gap.entity,
                truncate(&one_line(&gap.reason), 140)
            );
            let left_after = total_gaps.saturating_sub(rendered + 1);
            let more_reserve = if left_after > 0 {
                more_gaps_line(left_after).len() + 1
            } else {
                0
            };
            if candidate.len() + 1 + more_reserve <= remaining {
                if push_fit(candidate, &mut remaining) {
                    rendered += 1;
                }
            } else if rendered == 0 && remaining > 20 {
                let max = remaining.saturating_sub(1 + more_reserve).max(16);
                if push_fit(truncate(&candidate, max), &mut remaining) {
                    rendered += 1;
                }
                break;
            } else {
                break;
            }
        }
        let omitted = total_gaps.saturating_sub(rendered);
        if omitted > 0 {
            push_fit(more_gaps_line(omitted), &mut remaining);
        }
    }

    lines.push(footer);
    join_lines(&lines)
}

fn more_gaps_line(omitted: usize) -> String {
    format!(
        "(+{omitted} more declared {})",
        plural(omitted, "gap", "gaps")
    )
}

fn clean_heading(review: &CheckReview) -> String {
    let mut heading = format!(
        "AEL clean · {} {}",
        review.changed_files,
        plural(review.changed_files, "changed file", "changed files")
    );
    if !review.affected_operations.is_empty() {
        let count = review.affected_operations.len();
        let mut names = review
            .affected_operations
            .iter()
            .take(3)
            .map(|op| format!("`{}`", op.entity))
            .collect::<Vec<_>>()
            .join(", ");
        if count > 3 {
            names.push_str(&format!(", +{} more", count - 3));
        }
        heading.push_str(&format!(
            " · {count} {} ({names})",
            plural(
                count,
                "directly affected operation",
                "directly affected operations"
            )
        ));
    }
    heading
}

fn render_readonly(report: &CheckReport) -> String {
    let mut lines =
        vec!["Review required · protected .ael/ specification changed (exit 3)".to_owned()];
    let (readonly_diags, other_diags): (Vec<&AgentDiagnostic>, Vec<&AgentDiagnostic>) = report
        .diagnostics()
        .iter()
        .partition(|diag| diag.rule == Rule::SpecReadonly);
    for diag in readonly_diags.iter().take(MAX_RENDERED_DIAGNOSTICS) {
        let message = truncate(&one_line(&diag.message), 180);
        let line = match &diag.loc {
            Some(loc) => format!(
                "- spec/readonly {}:{} — {message}",
                loc.file.display(),
                loc.line
            ),
            None => format!("- spec/readonly — {message}"),
        };
        lines.push(line);
    }
    if readonly_diags.len() > MAX_RENDERED_DIAGNOSTICS {
        lines.push(format!(
            "... (+{} more spec/readonly diagnostics)",
            readonly_diags.len() - MAX_RENDERED_DIAGNOSTICS
        ));
    } else if readonly_diags.is_empty() {
        lines.push("- spec/readonly — `.ael/` differs from the base.".to_owned());
    }
    if !other_diags.is_empty() {
        lines.push(format!("Additional diagnostics ({}):", other_diags.len()));
        for diag in other_diags.iter().take(MAX_RENDERED_DIAGNOSTICS) {
            lines.push(format_diagnostic(diag));
        }
        if other_diags.len() > MAX_RENDERED_DIAGNOSTICS {
            lines.push(format!(
                "... (+{} more additional diagnostics)",
                other_diags.len() - MAX_RENDERED_DIAGNOSTICS
            ));
        }
    }
    if report.evaluated().is_none() {
        lines.push(
            "Verification incomplete: workspace check stopped before full evaluation.".to_owned(),
        );
    } else if other_diags.is_empty() {
        lines.push(
            "No other diagnostics remain. Ask the user to review intentional `.ael/` changes before accepting them."
                .to_owned(),
        );
    } else {
        lines.push(
            "Resolve additional diagnostics above. Ask the user to review intentional `.ael/` changes before accepting them."
                .to_owned(),
        );
    }
    lines.push(NO_TESTS_FOOTER.to_owned());
    join_lines(&lines)
}

fn render_failure(report: &CheckReport, review: &CheckReview) -> String {
    let errors = report.error_count();
    let mut lines = vec![format!(
        "AEL check failed · {errors} {}",
        plural(errors, "error", "errors")
    )];
    let diagnostics = report.diagnostics();
    let error_diagnostics: Vec<&AgentDiagnostic> = diagnostics
        .iter()
        .filter(|diag| diag.severity == Severity::Error)
        .collect();
    let selected = if error_diagnostics.is_empty() {
        diagnostics.iter().collect::<Vec<_>>()
    } else {
        error_diagnostics
    };
    for diag in selected.iter().take(MAX_RENDERED_DIAGNOSTICS) {
        lines.push(format_diagnostic(diag));
    }
    if selected.len() > MAX_RENDERED_DIAGNOSTICS {
        lines.push(format!(
            "... (+{} more diagnostics)",
            selected.len() - MAX_RENDERED_DIAGNOSTICS
        ));
    }
    if let Some(note) = &review.impact_note {
        lines.push(format!("Impact note: {}", truncate(&one_line(note), 180)));
    }
    if !review.verifier_fanout.is_empty() {
        lines.push("Protected verifier fan-out:".to_owned());
        for fanout in &review.verifier_fanout {
            let kind = if fanout.whole_file {
                "whole-file verifier"
            } else {
                "verifier"
            };
            let mut claims = fanout
                .claims
                .iter()
                .take(MAX_RENDERED_CLAIMS)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            if fanout.claims.len() > MAX_RENDERED_CLAIMS {
                claims.push_str(&format!(
                    ", ... (+{} more)",
                    fanout.claims.len() - MAX_RENDERED_CLAIMS
                ));
            }
            lines.push(format!(
                "  {} — {kind} shared by {} {} ({claims}).",
                fanout.file,
                fanout.claim_count,
                plural(fanout.claim_count, "claim", "claims")
            ));
            lines.push(
                "  Place new regressions in a separate test file or escalate to ael-edit."
                    .to_owned(),
            );
        }
    }
    lines.push(NO_TESTS_FOOTER.to_owned());
    join_lines(&lines)
}

fn format_diagnostic(diag: &AgentDiagnostic) -> String {
    let severity = match diag.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    };
    let message = truncate(&one_line(&diag.message), 180);
    match &diag.loc {
        Some(loc) => format!(
            "- {severity} {} {}:{} — {message}",
            diag.rule,
            loc.file.display(),
            loc.line
        ),
        None => format!("- {severity} {} — {message}", diag.rule),
    }
}

fn plural<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 { singular } else { plural }
}

fn join_lines(lines: &[String]) -> String {
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    if max <= 3 {
        return text[..text.floor_char_boundary(max)].to_owned();
    }
    let slice = &text[..text.floor_char_boundary(max - 3)];
    let cut = slice
        .rfind(char::is_whitespace)
        .filter(|&pos| pos >= slice.len() / 2)
        .unwrap_or(slice.len());
    format!("{}...", slice[..cut].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_review_enforces_400_and_600_byte_budgets() {
        let no_gap = CheckReview {
            changed_files: 4,
            changed_paths: vec!["src/a.rs".into()],
            affected_operations: (1..=4)
                .map(|i| ReviewedOperation {
                    entity: format!("operation.very_long_component_name::very_long_operation_{i}"),
                    title: format!("Op {i}"),
                })
                .collect(),
            relevant_gaps: Vec::new(),
            verifier_fanout: Vec::new(),
            impact_note: Some("warning ".repeat(40)),
        };
        let rendered_clean = render_clean(&no_gap, CLEAN_REVIEW_BUDGET);
        assert!(
            rendered_clean.len() <= CLEAN_REVIEW_BUDGET,
            "exceeded 400 bytes ({}): {rendered_clean:?}",
            rendered_clean.len()
        );
        assert!(
            rendered_clean.ends_with(&format!("{CLEAN_FOOTER}\n")),
            "{rendered_clean}"
        );

        let with_gaps = CheckReview {
            relevant_gaps: (1..=5)
                .map(|i| ReviewedGap {
                    entity: format!("operation.core::op_{i}"),
                    reason: format!("Gap {i} ").repeat(25),
                })
                .collect(),
            ..no_gap
        };
        let rendered_gaps = render_clean(&with_gaps, GAP_REVIEW_BUDGET);
        assert!(
            rendered_gaps.len() <= GAP_REVIEW_BUDGET,
            "exceeded 600 bytes ({}): {rendered_gaps:?}",
            rendered_gaps.len()
        );
        assert!(
            rendered_gaps.contains("Gap: `operation.core::op_1`"),
            "{rendered_gaps}"
        );
        assert!(rendered_gaps.contains("more declared"), "{rendered_gaps}");
        assert!(
            rendered_gaps.ends_with(&format!("{CLEAN_FOOTER}\n")),
            "{rendered_gaps}"
        );
    }
}
