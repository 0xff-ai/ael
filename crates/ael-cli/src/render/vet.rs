use ael_engine::{BindingAdvisory, DepthAdvisory, Question, VetReport};
use askama::Template;

/// Render the vet report as compact Markdown.
#[must_use]
pub fn vet(report: &VetReport, full: bool) -> String {
    let findings_only = !full && report.selected_section.is_none();
    let rendered = super::render_with_newline(VetTemplate {
        report,
        findings_only,
    });
    if rendered.trim().is_empty() {
        return "No findings.\n".into();
    }
    rendered.trim_start().to_owned()
}

#[derive(Template)]
#[template(path = "vet.md", escape = "none")]
struct VetTemplate<'a> {
    report: &'a VetReport,
    findings_only: bool,
}

impl VetTemplate<'_> {
    fn clean_sections(&self) -> Vec<&'static str> {
        let r = self.report;
        let mut clean = Vec::new();
        if self.show_coverage() && r.unowned_prefixes.total == 0 && r.multi_owned.total == 0 {
            clean.push("0 unowned or multi-owned files");
        }
        match r.selected_section.as_deref() {
            Some("questions") if r.questions.total == 0 => clean.push("0 engineering questions"),
            Some("gaps") if r.gaps.total == 0 => clean.push("0 declared gaps"),
            Some("evidence") if r.evidence.total == 0 => clean.push("0 sole whole-file verifiers"),
            _ => {}
        }
        if r.component_count > 0 {
            for (section, total, summary) in [
                ("agreements", r.agreements.total, "0 agreements"),
                ("divergences", r.divergences.total, "0 divergences"),
                ("absences", r.absences.total, "0 absences"),
                (
                    "failing-forbids",
                    r.failing_forbids.total,
                    "0 failing forbids",
                ),
                ("one-way", r.one_way_edges.total, "0 neutral one-way edges"),
                ("cohesion", r.cohesion.total, "0 cohesion rows"),
            ] {
                if self.show(section) && total == 0 {
                    clean.push(summary);
                }
            }
            if self.show("cochange")
                && r.git.has_usable_history()
                && r.cross_boundary_cochange.total == 0
            {
                clean.push("0 cross-boundary co-changes");
            }
        }
        clean
    }

    /// Row count of the selected section when `--offset` is past its last row.
    ///
    /// Pagination clamps the offset to the row count, so an offset equal to it means no rows.
    fn rows_before_offset(&self) -> Option<usize> {
        let r = self.report;
        let (total, offset) = match r.selected_section.as_deref()? {
            "coverage" => (r.unowned_prefixes.total, r.unowned_prefixes.offset),
            "multi-owned" => (r.multi_owned.total, r.multi_owned.offset),
            "agreements" => (r.agreements.total, r.agreements.offset),
            "divergences" => (r.divergences.total, r.divergences.offset),
            "absences" => (r.absences.total, r.absences.offset),
            "failing-forbids" => (r.failing_forbids.total, r.failing_forbids.offset),
            "one-way" => (r.one_way_edges.total, r.one_way_edges.offset),
            "cochange" => (
                r.cross_boundary_cochange.total,
                r.cross_boundary_cochange.offset,
            ),
            "cohesion" => (r.cohesion.total, r.cohesion.offset),
            "gaps" => (r.gaps.total, r.gaps.offset),
            "questions" => (r.questions.total, r.questions.offset),
            "evidence" => (r.evidence.total, r.evidence.offset),
            _ => return None,
        };
        (total > 0 && offset == total).then_some(total)
    }

    // Depth findings also appear in the paged questions. Render them once
    // from the complete advisory list unless a questions page was requested.
    fn questions(&self) -> Vec<&Question> {
        self.report
            .questions
            .items
            .iter()
            .filter(|q| {
                self.report.selected_section.is_some()
                    || !matches!(
                        q,
                        Question::NoTransitions { .. } | Question::IsolatedPhase { .. }
                    )
            })
            .collect()
    }

    fn show(&self, section: &str) -> bool {
        if self.findings_only {
            return matches!(
                section,
                "questions"
                    | "coverage"
                    | "multi-owned"
                    | "gaps"
                    | "divergences"
                    | "absences"
                    | "failing-forbids"
            );
        }
        self.report
            .selected_section
            .as_deref()
            .is_none_or(|s| s == section)
    }

    fn show_coverage(&self) -> bool {
        self.show("coverage") || self.show("multi-owned")
    }

    fn section_command(&self, section: &str) -> String {
        let mut cmd = format!("ael vet --section {section}");
        for component in &self.report.focus_components {
            cmd.push_str(" --component ");
            cmd.push_str(component);
        }
        cmd
    }
}

fn question(row: &Question) -> String {
    match row {
        Question::NoTransitions { entity } => format!(
            "  [advisory] {}",
            DepthAdvisory::NoTransitions {
                entity: entity.clone()
            }
        ),
        Question::IsolatedPhase { entity, phase } => format!(
            "  [advisory] {}",
            DepthAdvisory::IsolatedPhase {
                entity: entity.clone(),
                phase: phase.clone()
            }
        ),
        Question::UnconnectedState { entity } => {
            format!("- [vet/unconnected-state] Which operations read or write `{entity}`?")
        }
        Question::InvariantWithoutEvidence { entity } => format!(
            "- [vet/invariant-without-evidence] `{entity}` has neither a verifier nor a declared gap."
        ),
        Question::UnresolvedVerifier { entity } => format!(
            "- [vet/unresolved-verifier] A verifier for `{entity}` does not resolve. See `ael check`."
        ),
        Question::MissingFilePurpose { entity, file } => {
            format!("- [vet/missing-file-purpose] Which assertion in `{file}` verifies `{entity}`?")
        }
        Question::SoleFileEvidence { file, obligations } => {
            let noun = if *obligations == 1 {
                "obligation"
            } else {
                "obligations"
            };
            format!(
                "- [vet/sole-file-evidence] `{file}` is the only verifier for {obligations} {noun}. See `ael vet --section evidence`."
            )
        }
    }
}

fn edge_counts(row: &ael_engine::VetEdgeRow, has_c: bool, precision: bool) -> String {
    use std::fmt::Write as _;
    let files = row.importing_files;
    let noun = if files == 1 { "file" } else { "files" };
    let mut counts = format!("{files} {noun}");
    if has_c {
        let _ = write!(counts, ", {} transitive", row.transitive);
    }
    if precision {
        let _ = write!(counts, ", {}", row.precision);
    }
    counts
}

fn absence_detail(transitive: usize) -> String {
    if transitive == 0 {
        "0 direct or transitive".into()
    } else {
        format!("0 direct, {transitive} transitive *(likely umbrella-header mediated)*")
    }
}
