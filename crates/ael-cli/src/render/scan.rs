use ael_engine::RepoScan;
use askama::Template;

/// Render the scan report as bounded Markdown.
#[must_use]
pub fn scan(report: &RepoScan) -> String {
    ScanTemplate { report }
        .render()
        .expect("scan template renders")
}

#[derive(Template)]
#[template(path = "scan.md", escape = "none")]
struct ScanTemplate<'a> {
    report: &'a RepoScan,
}

impl ScanTemplate<'_> {
    fn show(&self, section: &str) -> bool {
        self.report
            .selected_section
            .as_deref()
            .is_none_or(|s| s == section)
            && (!matches!(section, "hotspots" | "cochange") || self.report.git.has_usable_history())
    }

    /// The path may still exist: tests and unindexed files are not counted.
    fn path_has_no_files(&self) -> bool {
        self.report.path_prefix.is_some() && self.report.file_count == 0
    }

    fn omitted_units(&self) -> usize {
        self.report.manifests.units.len() - self.report.build_units.total
    }

    fn show_manifests(&self) -> bool {
        self.show("units")
            && (!self.report.build_units.items.is_empty()
                || self.omitted_units() > 0
                || self.report.manifests.codeowners_file.is_some())
    }
}

fn codeowners(rules: &[ael_engine::CodeOwnerRule]) -> String {
    use itertools::Itertools as _;
    const SHOWN: usize = 6;
    let mut line = rules
        .iter()
        .take(SHOWN)
        .map(|rule| format!(" `{}` ({})", rule.pattern, rule.owners.join(" ")))
        .join(";");
    if rules.len() > SHOWN {
        line.push_str(&format!("; +{} more", rules.len() - SHOWN));
    }
    line
}
