//! Pure-Rust Git state and revision DTOs shared between `ael-engine` and `ael-wasm`.

use serde::{Deserialize, Serialize};

/// Minimum commits required in a shallow clone before Git sections are rendered.
pub const MIN_SHALLOW_COMMITS: usize = 5;

/// Snapshot of a workspace's Git working-tree state (`branch`, `head`, `dirty`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GitState {
    /// Active local branch short name, or `None` on detached HEAD / non-Git directory.
    pub branch: Option<String>,
    /// Full hex HEAD commit OID, or `None` before the first commit / outside Git.
    pub head: Option<String>,
    /// True if any tracked or untracked non-ignored file under this workspace root differs from HEAD.
    pub dirty: bool,
}

/// One named Git reference (local branch or tag) offered by revision pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GitRefSummary {
    /// Short reference name (`main`, `v0.13.3`).
    pub name: String,
    /// Peeled object OID, or `None` when the reference does not peel.
    pub oid: Option<String>,
}

/// One recent commit reachable from HEAD, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GitCommitSummary {
    /// Full hex commit OID.
    pub oid: String,
    /// Abbreviated OID.
    pub short: String,
    /// First line of the commit message.
    pub subject: String,
    /// Author date as strict ISO 8601, or empty when unreadable.
    pub date: String,
}

/// Revisions a UI can offer as `diff` endpoints: local branches, tags, and recent commits.
///
/// Every field is empty outside a Git working tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GitRevisions {
    /// Local branches, in reference order.
    pub branches: Vec<GitRefSummary>,
    /// Tags, in reference order.
    pub tags: Vec<GitRefSummary>,
    /// Commits reachable from HEAD, newest first.
    pub commits: Vec<GitCommitSummary>,
}

/// Availability and coverage metadata for Git behavioral analysis.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GitHistoryStatus {
    pub git_available: bool,
    #[serde(default)]
    pub disabled: bool,
    pub shallow: bool,
    pub commits_scanned: usize,
}

impl GitHistoryStatus {
    /// True when Git history is available and not an overly shallow clone (`commits_scanned < 5`).
    #[must_use]
    pub const fn has_usable_history(&self) -> bool {
        !self.disabled
            && self.git_available
            && (!self.shallow || self.commits_scanned >= MIN_SHALLOW_COMMITS)
    }
}
