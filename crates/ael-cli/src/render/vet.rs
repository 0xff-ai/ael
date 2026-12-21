use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ael_engine::{
    AnchorPinStatus, DepthAdvisory, ObligationRow, ObligationStatus, Question, SurfaceTier,
    VetReport,
};
use askama::Template;

#[must_use]
pub fn vet<'a>(view: impl Into<VetTemplate<'a>>) -> String {
    super::render_with_newline(view.into())
}

#[derive(Template)]
#[template(path = "vet.md", escape = "none")]
pub struct VetTemplate<'a> {
    report: &'a VetReport,
    full: bool,
    divergences: Vec<&'a ael_engine::VetEdgeRow>,
    budget: BTreeMap<&'static str, usize>,
    omitted: BTreeMap<ObligationStatus, usize>,
}

impl<'a> From<&'a VetReport> for VetTemplate<'a> {
    fn from(report: &'a VetReport) -> Self {
        (report, false).into()
    }
}

impl<'a> From<(&'a VetReport, bool)> for VetTemplate<'a> {
    fn from((report, full): (&'a VetReport, bool)) -> Self {
        let mut view = Self {
            report,
            full,
            divergences: report.divergences.items.iter().collect(),
            budget: BTreeMap::new(),
            omitted: report.omitted_status_counts.clone(),
        };
        if report.selected_section.is_none() {
            let forbidden: BTreeSet<_> = report
                .failing_forbids
                .items
                .iter()
                .map(|row| (&row.from, &row.to))
                .collect();
            view.divergences
                .retain(|row| !forbidden.contains(&(&row.from, &row.to)));
            view.budget = overview_budget(report, view.divergences.len());
            for row in report
                .obligations
                .items
                .iter()
                .skip(view.budget["obligations"])
            {
                *view.omitted.entry(row.status).or_insert(0) += 1;
            }
        }
        view
    }
}

// Reserve one finding per populated category per pass. The overview stays bounded
// even when a caller requests unlimited detail pages.
fn overview_budget(report: &VetReport, divergences: usize) -> BTreeMap<&'static str, usize> {
    let exceptions = report
        .obligations
        .items
        .partition_point(|row| row.status <= ObligationStatus::Partial);
    let families = report
        .surfaces
        .items
        .partition_point(|group| group.best_tier == SurfaceTier::Tier1ApiFamily);
    let categories = [
        ("obligations", exceptions.min(6)),
        ("failing-forbids", report.failing_forbids.items.len().min(4)),
        ("surfaces", families.min(5)),
        ("divergences", divergences.min(4)),
        ("coverage", report.unowned_prefixes.items.len().min(2)),
        ("multi-owned", report.multi_owned.items.len().min(2)),
        ("advisories", report.advisories.len().min(3)),
        ("absences", report.absences.items.len().min(1)),
    ];
    let mut budget: BTreeMap<_, _> = categories.iter().map(|(key, _)| (*key, 0)).collect();
    let mut remaining = match report.obligations.limit {
        0 => ael_engine::DEFAULT_VET_LIMIT,
        n => n.min(ael_engine::DEFAULT_VET_LIMIT),
    };
    for pass in 0..categories.iter().map(|(_, n)| *n).max().unwrap() {
        for (key, available) in categories {
            if remaining == 0 {
                return budget;
            }
            if pass < available {
                *budget.get_mut(key).unwrap() += 1;
                remaining -= 1;
            }
        }
    }
    budget
}

impl VetTemplate<'_> {
    fn rows<'a, T>(&self, section: &str, rows: &'a [T]) -> &'a [T] {
        if self.report.selected_section.is_none() {
            &rows[..self.budget[section]]
        } else {
            rows
        }
    }

    fn surface_details(&self) -> String {
        use SurfaceTier::*;
        let page = &self.report.surfaces;
        let mut out = String::new();
        let mut shown = 0;
        let mut omitted_recipes = false;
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
                    } else {
                        omitted_recipes = true;
                    }
                    shown += 1;
                }
            }
        }
        if let Some(command) = &page.next_command {
            if self.full {
                let _ = write!(
                    out,
                    "\n\nShowing {}–{} of {} groups. Next: `{command} --full`.",
                    page.offset + 1,
                    page.offset + page.items.len(),
                    page.total
                );
            } else {
                let omitted = self.report.surfaces_candidate_count - shown;
                let _ = write!(
                    out,
                    "\n\n{omitted} omitted. Continue with `{command} --full`."
                );
            }
        } else if !self.full && omitted_recipes {
            out.push_str("\n\n_Add `--full` for lower-tier recipes and full groups._");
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
                if self.show(section)
                    && total == 0
                    && (r.selected_section.is_some()
                        || matches!(section, "divergences" | "failing-forbids"))
                {
                    clean.push(summary);
                }
            }
            if r.selected_section.as_deref() == Some("cochange")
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

fn compact_obligation(row: &ObligationRow) -> String {
    let count = row.verifiers.len();
    let noun = if count == 1 { "verifier" } else { "verifiers" };
    let mut line = format!(
        "- `{}` [{} | {}] {count} {noun}",
        row.entity, row.status, row.evidence_precision
    );
    if matches!(
        row.status,
        ObligationStatus::Missing | ObligationStatus::Broken | ObligationStatus::Indirect
    ) {
        let _ = write!(line, " — {}", row.status_note);
    }
    for gap in &row.gaps {
        let _ = write!(line, " — gap: {gap}");
    }
    for (anchor, resolved, pin) in row
        .code_anchors
        .iter()
        .map(|c| (&c.anchor, c.resolved, c.pin_state))
        .chain(
            row.verifiers
                .iter()
                .map(|v| (&v.anchor, v.resolved, v.pin_state)),
        )
    {
        if !resolved {
            let _ = write!(line, " — unresolved `{anchor}`");
        } else if pin == Some(AnchorPinStatus::Drifted) {
            let _ = write!(line, " — drifted `{anchor}`");
        }
    }
    if let Some(summary) = &row.realizer_summary
        && row.status != ObligationStatus::Indirect
        && row.realizer_evidence.iter().any(|r| r.entity != row.entity)
    {
        for (total, issue) in [
            (summary.unverified_operational_realizers, "unverified"),
            (summary.realizers_with_gaps, "with gaps"),
            (
                summary.realizers_with_broken_verifiers,
                "with broken verifiers",
            ),
        ] {
            if total > 0 {
                let _ = write!(line, " — realizers: {total} {issue}");
            }
        }
    }
    line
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
        Question::CatchallComponent { entity, glob } => format!(
            "  [advisory] {}",
            DepthAdvisory::CatchallComponent {
                entity: entity.clone(),
                glob: glob.clone(),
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

fn family_preview(group: &ael_engine::SurfaceGroupRow, full: bool) -> String {
    let mut out = String::new();
    let shown = if full { group.best_tier_count } else { 1 };
    for candidate in group.candidates.iter().take(shown) {
        if !out.is_empty() {
            out.push_str(", ");
        }
        let _ = write!(out, "`{}`", candidate.qualified);
        if full && let Some(recipe) = &candidate.recipe {
            let _ = write!(out, " (`{recipe}`)");
        }
    }
    if shown < group.candidate_count {
        let _ = write!(out, " +{} more in group", group.candidate_count - shown);
    }
    out
}

fn absence_detail(transitive: usize) -> String {
    if transitive == 0 {
        "0 direct or transitive".into()
    } else {
        format!("0 direct, {transitive} transitive *(likely umbrella-header mediated)*")
    }
}
