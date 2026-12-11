//! Live `Decision` and Git commit provenance walker across entity aliases (`ael history`).

mod git_provenance;
mod render;

use std::path::Path;

use ael_model::Workspace;
pub use ael_model::views::{
    ChangeRelation, DEFAULT_HISTORY_COMMIT_LIMIT, HistoryAssumption, HistoryChange,
    HistoryGitProvenance, ProvenanceCommit, ProvenanceEvent,
};
use serde::{Deserialize, Serialize};

use crate::contract::{ItemError, join_items};
use crate::error::EngineResult;
use crate::history::git_provenance::EntityProvenanceTracer;

/// Complete provenance and rationale report for an entity (`ael history <id>`).
///
/// Wraps [`ael_model::views::HistoryReport`] transparently on the wire while adding local Git
/// provenance tracing and Markdown rendering.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    derive_more::Deref,
    derive_more::DerefMut,
)]
pub struct HistoryReport {
    #[serde(flatten)]
    #[deref]
    #[deref_mut]
    pub inner: ael_model::views::HistoryReport,
}

impl HistoryReport {
    /// Build a live-decision and Git provenance report for `query` (canonical key, alias, or
    /// unambiguous query).
    ///
    /// # Errors
    /// Returns an error if `query` matches zero or multiple ambiguous entities.
    pub fn build(
        repo_root: &Path,
        ws: &Workspace,
        query: &str,
        max_commits: usize,
    ) -> EngineResult<Self> {
        let entity = ws.graph.resolve_unique(query)?;
        let git = EntityProvenanceTracer::new(repo_root, entity).collect(max_commits);

        Ok(Self {
            inner: ael_model::views::HistoryReport::from_entity(
                ws,
                entity,
                entity.loc.clone(),
                git,
                ws.compile_error_messages(),
            ),
        })
    }
}

/// Entity histories and per-target errors in request order.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct HistoryBatch {
    pub items: Vec<HistoryBatchItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HistoryBatchItem {
    Ok {
        target: String,
        history: Box<HistoryReport>,
    },
    Error {
        target: String,
        error: ItemError,
    },
}

impl HistoryBatch {
    /// Render every item in request order. `full` adds whole commit messages.
    #[must_use]
    pub fn render_markdown(&self, full: bool) -> String {
        join_items(self.items.iter().map(|item| match item {
            HistoryBatchItem::Ok { history, .. } => history.render_markdown_with_options(full),
            HistoryBatchItem::Error { target, error } => {
                format!("# History: `{target}`\n\n> {}", error.message)
            }
        }))
    }
}
