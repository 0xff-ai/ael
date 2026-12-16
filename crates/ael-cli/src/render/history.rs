use ael_engine::history::{HistoryBatch, HistoryBatchItem, HistoryGitProvenance, HistoryReport};
use ael_model::EntityKind;
use askama::Template;
use itertools::Itertools as _;

use super::{
    format_bound_inline, join_items, kind_label, render_tradeoff_body, render_tradeoff_heading,
};

/// Render every item in request order. `full` adds whole commit messages.
#[must_use]
pub fn history(batch: &HistoryBatch, full: bool) -> String {
    join_items(batch.items.iter().map(|entry| match entry {
        HistoryBatchItem::Ok { history, .. } => item(history, full),
        HistoryBatchItem::Error { target, error } => {
            format!("# History: `{target}`\n\n> {}", error.message)
        }
    }))
}

/// Render this history report as Markdown, optionally including full Git commit bodies when
/// `full` is true.
#[must_use]
pub(super) fn item(report: &HistoryReport, full: bool) -> String {
    let bounds: Vec<String> = report
        .bounds
        .iter()
        .map(|b| format_bound_inline(b, true))
        .collect();
    let mut self_tradeoff_body = None;
    let mut tradeoff_blocks = Vec::new();
    for trd in &report.tradeoffs {
        let mut buf = String::new();
        if trd.key == report.entity {
            render_tradeoff_body(&mut buf, trd, false);
            self_tradeoff_body = Some(buf.trim_end_matches('\n').to_string());
        } else {
            render_tradeoff_heading(&mut buf, trd);
            tradeoff_blocks.push(buf.trim_end_matches('\n').to_string());
        }
    }
    let active_changes: Vec<HistoryChangeView<'_>> = report
        .active_changes
        .iter()
        .map(|chg| HistoryChangeView {
            id: &chg.id,
            relations: chg.relations.iter().map(|r| r.as_str()).join("+"),
            base: &chg.base,
            statement: &chg.statement,
            rationale: &chg.rationale,
        })
        .collect();

    let mut git_note: Option<String> = None;
    let mut commits: Vec<CommitView<'_>> = Vec::new();
    let mut omitted_bodies = 0usize;
    match &report.git {
        HistoryGitProvenance::Disabled => {
            git_note = Some("Git provenance skipped (`max_commits = 0`).".to_string());
        }
        HistoryGitProvenance::Unavailable(note) => {
            git_note = Some(note.clone());
        }
        HistoryGitProvenance::History(list) if list.is_empty() => {
            git_note = Some("No matching Git commits found under `.ael/`.".to_string());
        }
        HistoryGitProvenance::History(list) => {
            for commit in list {
                let matched_names = if commit.matched_names.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", commit.matched_names.join(", "))
                };
                let raw_body_lines: Vec<&str> = commit
                    .body
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect();
                let body_lines = if full {
                    raw_body_lines
                } else {
                    if !raw_body_lines.is_empty() {
                        omitted_bodies += 1;
                    }
                    Vec::new()
                };
                commits.push(CommitView {
                    short_hash: &commit.short_hash,
                    date: &commit.date,
                    author: &commit.author,
                    event: commit.event,
                    matched_names,
                    subject: &commit.subject,
                    body_lines,
                });
            }
        }
    }

    let tpl = HistoryTemplate {
        compile_errors: &report.compile_errors,
        kind: kind_label(report.entity.kind),
        report,
        bounds,
        self_tradeoff_body,
        tradeoff_blocks,
        active_changes,
        git_note,
        commits,
        omitted_bodies,
    };
    super::render_with_newline(tpl)
}

#[derive(Template)]
#[template(path = "history.md", escape = "none")]
struct HistoryTemplate<'a> {
    compile_errors: &'a [String],
    kind: &'static str,
    report: &'a HistoryReport,
    bounds: Vec<String>,
    self_tradeoff_body: Option<String>,
    tradeoff_blocks: Vec<String>,
    active_changes: Vec<HistoryChangeView<'a>>,
    git_note: Option<String>,
    commits: Vec<CommitView<'a>>,
    omitted_bodies: usize,
}

impl HistoryTemplate<'_> {
    fn show_governing_decisions(&self) -> bool {
        !matches!(
            self.report.entity.kind,
            EntityKind::Decision | EntityKind::Tradeoff
        ) || !self.report.governing_decisions.is_empty()
    }
}

struct HistoryChangeView<'a> {
    id: &'a str,
    relations: String,
    base: &'a str,
    statement: &'a str,
    rationale: &'a str,
}

struct CommitView<'a> {
    short_hash: &'a str,
    date: &'a str,
    author: &'a str,
    event: ael_engine::history::ProvenanceEvent,
    matched_names: String,
    subject: &'a str,
    body_lines: Vec<&'a str>,
}
