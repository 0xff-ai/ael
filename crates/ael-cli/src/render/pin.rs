use ael_engine::PinReport;
use askama::Template;

use super::filters;

#[derive(Template)]
#[template(path = "pin.txt", escape = "none")]
struct PinTemplate<'a> {
    report: &'a PinReport,
    preview: bool,
}

/// Render a concise human-readable summary (or dry-run preview) of pinfile changes.
#[must_use]
pub(crate) fn pin(report: &PinReport, preview: bool) -> String {
    super::render_with_newline(PinTemplate { report, preview })
}
