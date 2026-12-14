use ael_engine::VetReport;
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
        !self.report.empty_spec
            && self
                .report
                .selected_section
                .as_deref()
                .is_none_or(|s| s == section)
    }
}
