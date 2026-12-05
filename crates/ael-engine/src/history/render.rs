//! Askama Markdown renderer on [`HistoryReport`].

use askama::Template;

use crate::history::{HistoryGitProvenance, HistoryReport};
use crate::render::{format_bound_inline, render_tradeoff_item};

impl HistoryReport {
    /// Render this history report as concise, scannable Markdown (1-line commit subjects by
    /// default).
    #[must_use]
    pub fn render_markdown(&self) -> String {
        self.render_markdown_with_options(false)
    }

    /// Render this history report as Markdown, optionally including full Git commit bodies when
    /// `full` is true.
    #[must_use]
    pub fn render_markdown_with_options(&self, full: bool) -> String {
        let aliases = (!self.aliases.is_empty()).then(|| self.aliases.join(", "));
        let loc = self
            .loc
            .as_ref()
            .map(|l| format!("{}:{}", l.file.display(), l.line));
        let rejected_alternatives: Vec<RejectedAltView<'_>> = self
            .rejected_alternatives
            .iter()
            .map(|(name, reason)| RejectedAltView { name, reason })
            .collect();
        let governing_decisions: Vec<DecisionView<'_>> = self
            .governing_decisions
            .iter()
            .map(|dec| DecisionView {
                key: &dec.key,
                statement: &dec.statement,
                rationale: &dec.rationale,
                rejected_alternatives: dec
                    .rejected_alternatives
                    .iter()
                    .map(|(name, reason)| RejectedAltView { name, reason })
                    .collect(),
            })
            .collect();
        let bounds: Vec<String> = self
            .bounds
            .iter()
            .map(|b| format_bound_inline(b, true))
            .collect();
        let tradeoff_blocks: Vec<String> = self
            .tradeoffs
            .iter()
            .map(|trd| {
                let mut buf = String::new();
                render_tradeoff_item(&mut buf, trd, true);
                buf.trim_end_matches('\n').to_string()
            })
            .collect();
        let active_changes: Vec<HistoryChangeView<'_>> = self
            .active_changes
            .iter()
            .map(|chg| HistoryChangeView {
                id: &chg.id,
                relations: chg
                    .relations
                    .iter()
                    .map(|r| r.as_str())
                    .collect::<Vec<_>>()
                    .join("+"),
                base: &chg.base,
                statement: &chg.statement,
                rationale: &chg.rationale,
            })
            .collect();

        let mut git_note: Option<String> = None;
        let mut commits: Vec<CommitView<'_>> = Vec::new();
        let mut omitted_bodies = 0usize;
        match &self.git {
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
            compile_errors: &self.compile_errors,
            entity: &self.entity,
            subtype: self.subtype.as_deref(),
            aliases,
            owning_component: self.owning_component.as_ref(),
            loc,
            headline: self.headline.as_deref(),
            description: self.description.as_deref(),
            rationale: self.rationale.as_deref(),
            rejected_alternatives,
            governing_decisions,
            bounds,
            tradeoff_blocks,
            assumptions: &self.assumptions,
            active_changes,
            git_note,
            commits,
            omitted_bodies,
        };
        let mut rendered = tpl.render().expect("history.md template rendering");
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        rendered
    }
}

#[derive(Template)]
#[template(path = "history.md", escape = "none")]
struct HistoryTemplate<'a> {
    compile_errors: &'a [String],
    entity: &'a ael_model::EntityKey,
    subtype: Option<&'a str>,
    aliases: Option<String>,
    owning_component: Option<&'a ael_model::EntityKey>,
    loc: Option<String>,
    headline: Option<&'a str>,
    description: Option<&'a str>,
    rationale: Option<&'a str>,
    rejected_alternatives: Vec<RejectedAltView<'a>>,
    governing_decisions: Vec<DecisionView<'a>>,
    bounds: Vec<String>,
    tradeoff_blocks: Vec<String>,
    assumptions: &'a [crate::history::HistoryAssumption],
    active_changes: Vec<HistoryChangeView<'a>>,
    git_note: Option<String>,
    commits: Vec<CommitView<'a>>,
    omitted_bodies: usize,
}

struct RejectedAltView<'a> {
    name: &'a str,
    reason: &'a str,
}

struct DecisionView<'a> {
    key: &'a ael_model::EntityKey,
    statement: &'a str,
    rationale: &'a str,
    rejected_alternatives: Vec<RejectedAltView<'a>>,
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
    event: crate::history::ProvenanceEvent,
    matched_names: String,
    subject: &'a str,
    body_lines: Vec<&'a str>,
}
