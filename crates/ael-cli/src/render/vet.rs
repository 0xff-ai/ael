use std::fmt::Write as _;

use ael_engine::{DepthAdvisory, Question, SurfaceTier, VetReport};
use askama::Template;

/// Render the vet report as compact Markdown.
#[must_use]
pub fn vet(report: &VetReport) -> String {
    super::render_with_newline(VetTemplate { report })
}

#[derive(Template)]
#[template(path = "vet.md", escape = "none")]
struct VetTemplate<'a> {
    report: &'a VetReport,
}

impl VetTemplate<'_> {
    fn surface_details(&self) -> String {
        use SurfaceTier::*;
        let page = &self.report.surfaces;
        let mut out = String::new();
        let mut shown = 0;
        for tier in [
            Tier1ApiFamily,
            Tier2ModeledReceiver,
            Tier3AnchoredFileReceiver,
            Tier4AnchoredFileFree,
        ] {
            for group in &page.items {
                let mut reasons = std::collections::BTreeSet::new();
                for candidate in group.candidates.iter().filter(|c| c.tier == tier) {
                    if reasons.is_empty() {
                        let _ = write!(
                            out,
                            "\n\n### `{}` / `{}` — {tier}",
                            group.component, group.group
                        );
                    }
                    if reasons.insert(&candidate.reason) {
                        let _ = write!(out, "\n{}", candidate.reason);
                    }
                    let _ = write!(
                        out,
                        "\n- `{}` (`{}:{}`)",
                        candidate.qualified, candidate.file, candidate.line_start
                    );
                    if let Some(recipe) = &candidate.recipe {
                        let _ = write!(out, " → `{recipe}`");
                    }
                    shown += 1;
                }
            }
        }
        if let Some(command) = &page.next_command {
            let omitted = self.report.surfaces_candidate_count - shown;
            let _ = write!(out, "\n\n{omitted} omitted. Expand with `{command}`.");
        }
        out
    }

    fn clean_sections(&self) -> Vec<&'static str> {
        let r = self.report;
        let mut clean = Vec::new();
        if self.show("coverage") && r.unowned_prefixes.total == 0 && r.multi_owned.total == 0 {
            clean.push("0 unowned or multi-owned files");
        } else if r.selected_section.as_deref() == Some("multi-owned") && r.multi_owned.total == 0 {
            clean.push("0 multi-owned files");
        }
        match r.selected_section.as_deref() {
            Some("obligations") if r.obligations.total == 0 => clean.push("0 matching obligations"),
            Some("surfaces") if r.surfaces.total == 0 && r.surfaces_unbindable_count == 0 => {
                clean.push("0 public surfaces")
            }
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

    fn show(&self, section: &str) -> bool {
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

fn obligation_combined_status_label(row: &ael_engine::ObligationRow) -> Option<&'static str> {
    matches!(
        (row.status, row.evidence_precision),
        (
            ael_engine::ObligationStatus::Partial,
            ael_engine::EvidencePrecision::BroadOnly
        )
    )
    .then_some("partial | broad_only")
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
        Question::UnconditionedConfigRef { entity } => format!(
            "- [vet/unconditioned-config-ref] Should any guarantee or behavior depend on `{entity}` through `when`?"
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

fn surface_more(group: &ael_engine::SurfaceGroupRow) -> usize {
    group.more_count()
}

fn absence_detail(transitive: usize) -> String {
    if transitive == 0 {
        "0 direct or transitive".into()
    } else {
        format!("0 direct, {transitive} transitive *(likely umbrella-header mediated)*")
    }
}
