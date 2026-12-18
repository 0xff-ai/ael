//! Code-to-spec verification, coverage summaries, anchor checks, drift detection, and read-only `.ael/` enforcement.

mod anchors;
mod frozen;
mod git_drift;
mod pin;
mod pipeline;
mod workspace;

pub use self::git_drift::{PinnedChange, PinnedChangeKind, PinnedChangeStatus};
pub use self::pin::PINS_REL_PATH;
pub(crate) use self::pin::{PINS_FILENAME, pins_require_source};
pub(crate) use self::workspace::PrecedentCache;
pub use self::workspace::{CodeDriftComparer, DriftBase};

use ael_ast::IgnoreFilter;
pub use ael_model::CoverageSummary;

/// Repo-relative path globs excluded from production drift indexing by default.
///
/// Tests and benchmarks remain indexed repo-wide in the verification index so
/// `impl.Bind.verified_by` targets still resolve cleanly without configuration.
pub const DEFAULT_PRODUCTION_IGNORES: &[&str] = ael_ast::GLOBAL_PRODUCTION_IGNORES;

/// Default-enabled adapters and custom production ignores for callers without an index.
/// Use `index.conventions().effective_ignore_filter(custom)` for a loaded revision.
#[must_use]
pub fn effective_ignore_filter(custom: &[String]) -> IgnoreFilter {
    ael_langs::builtins()
        .default_conventions()
        .effective_ignore_filter(custom)
}
