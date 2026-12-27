//! Code-to-spec verification, coverage summaries, anchor checks, drift detection, and read-only `.ael/` enforcement.

mod anchors;
mod frozen;
mod git_drift;
pub(crate) mod pin;
mod pipeline;
mod workspace;

pub(crate) use self::anchors::is_missing_repo_file;
pub use self::git_drift::{
    CompatClass, PinnedChange, PinnedChangeCompat, PinnedChangeKind, PinnedChangeStatus,
    VerifierChange, VerifierClass,
};
pub(crate) use self::pin::signature_hash;
pub use self::workspace::{CodeDriftComparer, DriftBase};
pub(crate) use self::workspace::{MixedFileCache, PrecedentCache};

pub use ael_model::CoverageSummary;
