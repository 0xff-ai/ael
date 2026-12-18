//! Code-to-spec verification, coverage summaries, anchor checks, drift detection, and read-only `.ael/` enforcement.

mod anchors;
mod frozen;
mod git_drift;
mod pin;
mod pipeline;
mod workspace;

pub use self::git_drift::{PinnedChange, PinnedChangeKind, PinnedChangeStatus};
pub(crate) use self::pin::signature_hash;
pub(crate) use self::workspace::PrecedentCache;
pub use self::workspace::{CodeDriftComparer, DriftBase};

use ael_ast::IgnoreFilter;
pub use ael_model::CoverageSummary;

/// Default-enabled adapters and custom production ignores for callers without an index.
/// Use `index.conventions().effective_ignore_filter(custom)` for a loaded revision.
#[must_use]
pub fn effective_ignore_filter(custom: &[String]) -> IgnoreFilter {
    ael_langs::builtins()
        .default_conventions()
        .effective_ignore_filter(custom)
}
