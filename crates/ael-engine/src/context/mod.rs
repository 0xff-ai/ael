//! Deterministic context envelope builder for coding agents with live symbol coordinates.

mod anchors;
mod budget;
mod expand;
mod render;

use std::collections::{BTreeMap, BTreeSet};

pub use ael_model::views::{
    AnchorLockKind, CodeSnippet, ComponentDeps, DEFAULT_MAX_TOKENS, EffectiveForbid,
    EntityConfigGate, OmittedSection, OperationFootprint, ResolvedAnchor, TokenBudget,
    UnresolvedAnchor,
};
use ael_model::{Effect, EntityKey, Lockfile};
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

/// Controls optional inline snippet resolution and token budget for [`ContextBuilder`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ContextOptions {
    pub snippets: Option<SnippetOptions>,
    pub budget: TokenBudget,
}

/// Deterministic, self-renderable context envelope tailored for an engineering target.
///
/// Wraps [`ael_model::views::ContextEnvelope`] transparently on the wire while carrying internal
/// budget/rendering metadata used by `ael-engine`.
#[derive(
    Debug,
    Clone,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    derive_more::Deref,
    derive_more::DerefMut,
)]
pub struct ContextEnvelope {
    #[serde(flatten)]
    #[deref]
    #[deref_mut]
    pub inner: ael_model::views::ContextEnvelope,
    #[serde(skip)]
    pub(crate) direct_invariants: BTreeSet<EntityKey>,
    #[serde(skip)]
    pub(crate) entity_distance: BTreeMap<EntityKey, u8>,
    #[serde(skip)]
    pub(crate) enforced_flow_forbids: BTreeMap<EntityKey, Vec<Effect>>,
}

/// Stateful builder assembling a token-budgeted [`ContextEnvelope`] from a [`BoundWorkspace`].
pub struct ContextBuilder<'a> {
    pub(crate) bound: &'a BoundWorkspace<'a>,
    pub(crate) options: ContextOptions,
    pub(crate) compile_errors: Vec<String>,
    pub(crate) lockfile: Option<&'a Lockfile>,
}

impl<'a> ContextBuilder<'a> {
    /// Create a [`ContextBuilder`] over a pre-bound workspace and options.
    #[must_use]
    pub const fn new(bound: &'a BoundWorkspace<'a>, options: ContextOptions) -> Self {
        Self {
            bound,
            options,
            compile_errors: Vec::new(),
            lockfile: None,
        }
    }

    /// Attach `.ael/` compile-error messages surfaced when inspecting a partially compiled workspace.
    #[must_use]
    pub fn with_compile_errors(mut self, compile_errors: Vec<String>) -> Self {
        self.compile_errors = compile_errors;
        self
    }

    /// Provide a loaded `.ael/ael.lock` [`Lockfile`] so resolved anchors carry `[LOCKED: ...]`
    /// badges.
    #[must_use]
    pub const fn with_lockfile(mut self, lockfile: Option<&'a Lockfile>) -> Self {
        self.lockfile = lockfile;
        self
    }

    /// Build a deterministic 2-hop context envelope with live code coordinates, optional inline
    /// snippets, transitive operation footprints, active config gates, and priority-ordered token
    /// budgeting.
    #[must_use]
    pub fn build(self, queries: &[String]) -> ContextEnvelope {
        let (root_keys, mut envelope) = self.expand_neighborhood(queries);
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
        envelope.apply_budget(self.bound.graph(), &root_keys, self.options.budget);
        envelope
    }
}
