use ael_engine::{BoundaryFinding, ChallengeReport};
use askama::Template;

#[derive(Template)]
#[template(path = "challenge.md", escape = "none")]
struct ChallengeTemplate<'a> {
    report: &'a ChallengeReport,
}

pub fn challenge(report: &ChallengeReport) -> String {
    super::render_with_newline(ChallengeTemplate { report })
}
