//! Code-to-spec verification, coverage summaries, anchor checks, drift detection, and read-only `.ael/` enforcement.

mod anchors;
mod frozen;
mod git_drift;
pub(crate) mod pin;
mod pipeline;
mod signature;
mod workspace;

pub(crate) use self::anchors::is_missing_repo_file;
pub use self::git_drift::{PinnedChange, PinnedChangeKind, PinnedChangeStatus};
pub(crate) use self::pin::signature_hash;
pub use self::signature::SignatureDiff;
pub use self::workspace::DriftBase;
pub(crate) use self::workspace::{CodeDriftComparer, MixedFileCache, PrecedentCache};

pub use ael_model::CoverageSummary;
