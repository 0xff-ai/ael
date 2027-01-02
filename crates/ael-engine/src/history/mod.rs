//! Live `Decision` and Git commit provenance walker across entity renames (`ael history`).

mod git_provenance;

use std::path::Path;

use ael_model::Workspace;
pub use ael_model::views::{
    DEFAULT_HISTORY_COMMIT_LIMIT, HistoryBatch, HistoryBatchItem, HistoryGitProvenance,
    HistoryReport, ProvenanceCommit, ProvenanceEvent,
};

use crate::error::EngineResult;
use crate::history::git_provenance::EntityProvenanceTracer;

/// Build a live-decision and Git provenance report for `query` (canonical key or
/// unambiguous query).
///
/// # Errors
/// Returns an error if `query` matches zero or multiple ambiguous entities.
pub fn build_history_report(
    repo_root: &Path,
    ws: &Workspace,
    query: &str,
    max_commits: usize,
) -> EngineResult<HistoryReport> {
    let entity = ws.graph.resolve_unique(query)?;
    let git = EntityProvenanceTracer::new(repo_root, entity).collect(max_commits);

    Ok(HistoryReport::from_entity(
        ws,
        entity,
        entity.loc.clone(),
        git,
        ws.compile_error_messages(),
    ))
}
