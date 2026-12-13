//! The system map: every component's boundaries and the rules that apply across them, read from
//! the compiled spec alone.

use ael_model::Workspace;
pub use ael_model::views::{CorpusStatus, MapComponent, MapEffectForbid, MapLockStatus, MapRule};
use serde::{Deserialize, Serialize};

/// The system map: components with what they own and forbid, then the rules across them.
#[derive(
    Debug,
    Clone,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    derive_more::Deref,
    derive_more::DerefMut,
)]
// Keep the description in the published JSON schema stable.
#[schemars(
    description = "The system map: components with what they own and forbid, then the rules across them.\n\nWraps [`ael_model::views::MapReport`] transparently on the wire while adding Askama Markdown\nrendering."
)]
pub struct MapReport {
    #[serde(flatten)]
    #[deref]
    #[deref_mut]
    pub inner: ael_model::views::MapReport,
}

impl MapReport {
    /// Project the compiled spec, including the healthy entities of a partial workspace.
    #[must_use]
    pub fn from_workspace(ws: &Workspace, lock_status: MapLockStatus) -> Self {
        Self {
            inner: ael_model::views::MapReport::from_workspace(ws, lock_status),
        }
    }
}
