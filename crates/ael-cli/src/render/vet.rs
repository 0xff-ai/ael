use ael_engine::vet::{DepthAdvisory, Question, VetReport};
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
    fn show_coverage(&self) -> bool {
        matches!(
            self.report.selected_section.as_deref(),
            None | Some("coverage" | "multi-owned")
        )
    }

    fn show(&self, section: &str) -> bool {
        self.report
            .selected_section
            .as_deref()
            .is_none_or(|s| s == section)
    }

    fn show_component_section(&self, section: &str) -> bool {
        self.report.component_count > 0 && self.show(section)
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
