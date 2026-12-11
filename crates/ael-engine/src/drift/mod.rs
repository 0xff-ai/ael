//! Code-to-spec verification, coverage summaries, anchor checks, drift detection, and read-only `.ael/` enforcement.

mod anchors;
mod frozen;
mod git_drift;
mod lock;
mod tiers;
mod workspace;

pub use self::git_drift::{LockedChange, LockedChangeKind, LockedChangeStatus};
pub(crate) use self::lock::LOCK_FILENAME;
pub use self::lock::LOCK_REL_PATH;
pub use self::tiers::{CoverageSummary, DEFAULT_PRODUCTION_IGNORES, effective_ignore_filter};
pub(crate) use self::workspace::PrecedentCache;
pub use self::workspace::{CodeDriftComparer, DriftBase};
