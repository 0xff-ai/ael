use ael_engine::VetReport;
use askama::Template;

/// Render the vet report as compact Markdown.
#[must_use]
pub fn vet(report: &VetReport) -> String {
    let selected = report.selected_section.as_deref();
    let show = |name| selected.is_none_or(|section| section == name);
    let show_component_section = |name| !report.empty_spec && show(name);
    let template = VetTemplate {
        report,
        show_coverage: show("coverage") || selected == Some("multi-owned"),
        show_agreements: show_component_section("agreements"),
        show_divergences: show_component_section("divergences"),
        show_absences: show_component_section("absences"),
        show_forbids: show_component_section("failing-forbids"),
        show_one_way: show_component_section("one-way"),
        show_cochange: show_component_section("cochange") && report.git.has_usable_history(),
        show_cohesion: show_component_section("cohesion"),
    };
    template.render().expect("vet template renders")
}

#[derive(Template)]
#[template(path = "vet.md", escape = "none")]
struct VetTemplate<'a> {
    report: &'a VetReport,
    show_coverage: bool,
    show_agreements: bool,
    show_divergences: bool,
    show_absences: bool,
    show_forbids: bool,
    show_one_way: bool,
    show_cochange: bool,
    show_cohesion: bool,
}
