use ael_engine::PinReport;
use askama::Template;

#[derive(Template)]
#[template(path = "pin.txt", escape = "none")]
struct PinTemplate<'a> {
    report: &'a PinReport,
}

/// Render a concise human-readable summary of the refreshed pinfile.
#[must_use]
pub fn pin(report: &PinReport) -> String {
    super::render_with_newline(PinTemplate { report })
}
