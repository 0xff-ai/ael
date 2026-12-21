use ael_engine::PinReport;
use askama::Template;

/// Cap plain-text pin delta lines so initial repo-wide `ael pin` stays compact; `--json` stays complete.
const MAX_PIN_DELTA_LINES: usize = 25;

#[derive(Template)]
#[template(path = "pin.txt", escape = "none")]
struct PinTemplate<'a> {
    report: &'a PinReport,
    preview: bool,
    max_delta_lines: usize,
}

impl PinTemplate<'_> {
    fn limit(&self) -> usize {
        self.max_delta_lines
    }
}

/// Render a concise human-readable summary of the refreshed pinfile.
#[must_use]
pub fn pin(report: &PinReport) -> String {
    super::render_with_newline(PinTemplate {
        report,
        preview: false,
        max_delta_lines: MAX_PIN_DELTA_LINES,
    })
}

/// Render a concise human-readable preview of the pin changes without writing the pinfile.
#[must_use]
pub fn pin_preview(report: &PinReport) -> String {
    super::render_with_newline(PinTemplate {
        report,
        preview: true,
        max_delta_lines: MAX_PIN_DELTA_LINES,
    })
}
