//! Pure-Rust AEL spec compiler for `wasm32-wasip1` targeting the browser Workbench.
//!
//! Compiles `.ael/` via [`ael_kcl::load_workspace`] and projects the compiled [`ael_model::Workspace`]
//! into a single schema-compliant [`WorkbenchBundle`] matching the static Workbench API contract
//! without pulling in native Tree-sitter C grammars or `gix`.

mod snapshot;

use std::path::Path;

use anyhow::Result;

pub use snapshot::{
    EntitySnapshot, FileIndexEntry, FileSnapshot, GitMetadata, SnapshotIndex, WorkbenchBundle,
};

/// Compile the `.ael/` specification under `root` and emit a complete spec-level Workbench bundle.
///
/// # Errors
/// Returns an error if `.ael/` is missing or fails to load.
pub fn build_workbench_bundle(root: &Path, git: GitMetadata) -> Result<WorkbenchBundle> {
    let workspace = ael_kcl::load_workspace(root)?;
    Ok(snapshot::build_bundle(root, &workspace, git))
}
