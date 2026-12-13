use ael_engine::RepoScan;
use askama::Template;

/// Render the scan report as bounded Markdown.
#[must_use]
pub fn scan(report: &RepoScan) -> String {
    let selected = report.selected_section.as_deref();
    let show = |name| selected.is_none_or(|section| section == name);
    let template = ScanTemplate {
        report,
        show_manifests: show("units")
            && (!report.build_units.items.is_empty() || report.manifests.codeowners_file.is_some()),
        show_groups: show("groups"),
        show_cycles: selected.is_none() && !report.cycles.is_empty(),
        show_one_way: show("one-way"),
        show_external: show("external"),
        show_hotspots: report.git.has_usable_history() && show("hotspots"),
        show_cochange: report.git.has_usable_history() && show("cochange"),
        show_symbols: report.symbols.is_some() && show("symbols"),
        show_tests: report.tests.is_some() && show("tests"),
    };
    template.render().expect("scan template renders")
}

#[derive(Template)]
#[template(path = "scan.md", escape = "none")]
struct ScanTemplate<'a> {
    report: &'a RepoScan,
    show_manifests: bool,
    show_groups: bool,
    show_cycles: bool,
    show_one_way: bool,
    show_external: bool,
    show_hotspots: bool,
    show_cochange: bool,
    show_symbols: bool,
    show_tests: bool,
}
