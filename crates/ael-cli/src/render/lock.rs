use ael_engine::LockReport;
use askama::Template;

#[derive(Template)]
#[template(path = "lock.txt", escape = "none")]
struct LockTemplate<'a> {
    report: &'a LockReport,
}

/// Render a concise human-readable summary of the refreshed lockfile.
#[must_use]
pub fn lock(report: &LockReport) -> String {
    super::render_with_newline(LockTemplate { report })
}
