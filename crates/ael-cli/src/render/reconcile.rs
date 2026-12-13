use ael_engine::ReconcileReport;
use askama::Template;

/// Render the reconcile report as compact Markdown.
#[must_use]
pub fn reconcile(report: &ReconcileReport) -> String {
    let selected = report.selected_section.as_deref();
    let show = |name| selected.is_none_or(|section| section == name);
    let template = ReconcileTemplate {
        report,
        show_coverage: show("coverage") || selected == Some("multi-owned"),
        show_agreements: !report.empty_spec && show("agreements"),
        show_divergences: !report.empty_spec && show("divergences"),
        show_absences: !report.empty_spec && show("absences"),
        show_forbids: !report.empty_spec && show("failing-forbids"),
        show_one_way: !report.empty_spec && show("one-way"),
        show_cochange: !report.empty_spec && report.git.has_usable_history() && show("cochange"),
        show_cohesion: !report.empty_spec && show("cohesion"),
    };
    template.render().expect("reconcile template renders")
}

#[derive(Template)]
#[template(path = "reconcile.md", escape = "none")]
struct ReconcileTemplate<'a> {
    report: &'a ReconcileReport,
    show_coverage: bool,
    show_agreements: bool,
    show_divergences: bool,
    show_absences: bool,
    show_forbids: bool,
    show_one_way: bool,
    show_cochange: bool,
    show_cohesion: bool,
}
