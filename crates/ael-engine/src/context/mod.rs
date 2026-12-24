//! Deterministic context envelope builder for coding agents with live symbol coordinates.

mod anchors;
mod expand;

use std::collections::{BTreeMap, BTreeSet};

pub use ael_model::views::{
    AnchorPinKind, CodeSnippet, ContextScope, ResolvedAnchor, UnresolvedAnchor,
};
use ael_model::{Effect, EntityKey, Pinfile};
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;

/// Bounds for optional inline code snippet extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnippetOptions {
    pub max_lines: usize,
    pub max_total_bytes: usize,
}

impl Default for SnippetOptions {
    fn default() -> Self {
        Self {
            max_lines: 40,
            max_total_bytes: 12 * 1024,
        }
    }
}

/// Controls optional inline snippet resolution and scope for [`ContextBuilder`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ContextOptions {
    pub snippets: Option<SnippetOptions>,
    pub scope: ContextScope,
}

/// Deterministic context envelope tailored for an engineering target.
///
/// Wraps [`ael_model::views::ContextEnvelope`] transparently on the wire while carrying metadata
/// for native rendering.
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
    description = "Deterministic, self-renderable context envelope tailored for an engineering target.\n\nWraps [`ael_model::views::ContextEnvelope`] transparently on the wire while carrying internal\nrendering metadata used by `ael-engine`."
)]
pub struct ContextEnvelope {
    #[serde(flatten)]
    #[deref]
    #[deref_mut]
    pub inner: ael_model::views::ContextEnvelope,
    /// Edges excluded from semantic expansion still matter for direct navigation.
    #[serde(skip)]
    pub root_edges: Vec<ael_model::Edge>,
    #[serde(skip)]
    pub full_neighbor_count: usize,
    #[serde(skip)]
    pub(crate) direct_invariants: BTreeSet<EntityKey>,
    #[serde(skip)]
    pub(crate) entity_distance: BTreeMap<EntityKey, u8>,
    #[serde(skip)]
    pub(crate) enforced_flow_forbids: BTreeMap<EntityKey, Vec<Effect>>,
}

impl ContextEnvelope {
    /// Direct obligations take precedence over transitive ones in Markdown.
    pub fn direct_invariants(&self) -> &BTreeSet<EntityKey> {
        &self.direct_invariants
    }

    /// Minimum semantic distance from any requested root.
    pub fn entity_distance(&self) -> &BTreeMap<EntityKey, u8> {
        &self.entity_distance
    }

    /// Enforced effects can come from flows outside the selected entities.
    pub fn enforced_flow_forbids(&self) -> &BTreeMap<EntityKey, Vec<Effect>> {
        &self.enforced_flow_forbids
    }
}

/// Stateful builder assembling a context envelope from a bound workspace.
pub struct ContextBuilder<'a> {
    pub(crate) bound: &'a BoundWorkspace<'a>,
    pub(crate) options: ContextOptions,
    pub(crate) compile_errors: Vec<String>,
    pub(crate) pinfile: Option<&'a Pinfile>,
}

impl<'a> ContextBuilder<'a> {
    /// Create a [`ContextBuilder`] over a pre-bound workspace and options.
    #[must_use]
    pub const fn new(bound: &'a BoundWorkspace<'a>, options: ContextOptions) -> Self {
        Self {
            bound,
            options,
            compile_errors: Vec::new(),
            pinfile: None,
        }
    }

    /// Attach `.ael/` compile-error messages surfaced when inspecting a partially compiled workspace.
    #[must_use]
    pub fn with_compile_errors(mut self, compile_errors: Vec<String>) -> Self {
        self.compile_errors = compile_errors;
        self
    }

    /// Provide a loaded `.ael/ael.pins` [`Pinfile`] so resolved anchors carry `[PINNED: ...]`
    /// badges.
    #[must_use]
    pub const fn with_pinfile(mut self, pinfile: Option<&'a Pinfile>) -> Self {
        self.pinfile = pinfile;
        self
    }

    /// Build a deterministic 2-hop context envelope with live code coordinates, optional inline
    /// snippets, transitive operation footprints and active config gates.
    #[must_use]
    pub fn build(self, queries: &[String]) -> ContextEnvelope {
        let scope = self.options.scope;
        self.build_with_scope(queries, Some(scope))
    }

    /// Build a context envelope choosing [`ContextScope::Essential`] for a single resolved root
    /// and [`ContextScope::Full`] otherwise when `explicit_scope` is `None`.
    #[must_use]
    pub(crate) fn build_with_scope(
        self,
        queries: &[String],
        explicit_scope: Option<ContextScope>,
    ) -> ContextEnvelope {
        let (root_keys, mut envelope) = self.expand_neighborhood(queries, explicit_scope);
        let (resolved_anchors, unresolved_anchors) = self.resolve_anchors(&envelope.entities);
        let snippets = match self.options.snippets {
            Some(ref snippet_opts) => {
                self.resolve_snippets_scoped(&resolved_anchors, &root_keys, snippet_opts)
            }
            None => Vec::new(),
        };
        envelope.resolved_anchors = resolved_anchors;
        envelope.unresolved_anchors = unresolved_anchors;
        envelope.snippets = snippets;
        envelope.compile_errors = self.compile_errors;
        envelope
    }
}
