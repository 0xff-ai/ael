//! Deterministic context envelope builder for coding agents with live symbol coordinates.

mod anchors;
mod expand;

use std::collections::{BTreeMap, BTreeSet};

pub use ael_model::views::{
    AnchorPinKind, CodeSnippet, ContextEnvelope, ContextScope, ResolvedAnchor, UnresolvedAnchor,
};
use ael_model::{EntityKey, Pinfile};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextOptions {
    pub snippets: Option<SnippetOptions>,
    /// Explicit scope; `None` chooses [`ContextScope::Essential`] for a single resolved root
    /// and [`ContextScope::Full`] otherwise.
    pub scope: Option<ContextScope>,
}

impl Default for ContextOptions {
    fn default() -> Self {
        Self {
            snippets: None,
            scope: Some(ContextScope::Full),
        }
    }
}

/// Engine context projection with non-serialized CLI rendering metadata.
#[derive(Debug, Clone)]
pub struct BuiltContext {
    pub envelope: ael_model::views::ContextEnvelope,
    /// Edges excluded from semantic expansion still matter for direct navigation.
    pub root_edges: Vec<ael_model::Edge>,
    pub full_neighbor_count: usize,
    pub(crate) direct_invariants: BTreeSet<EntityKey>,
    pub(crate) entity_distance: BTreeMap<EntityKey, u8>,
}

impl std::ops::Deref for BuiltContext {
    type Target = ael_model::views::ContextEnvelope;

    fn deref(&self) -> &Self::Target {
        &self.envelope
    }
}

impl std::ops::DerefMut for BuiltContext {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.envelope
    }
}

impl BuiltContext {
    /// Direct obligations take precedence over transitive ones in Markdown.
    pub fn direct_invariants(&self) -> &BTreeSet<EntityKey> {
        &self.direct_invariants
    }

    /// Minimum semantic distance from any requested root.
    pub fn entity_distance(&self) -> &BTreeMap<EntityKey, u8> {
        &self.entity_distance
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
    /// snippets, and transitive operation footprints.
    #[must_use]
    pub fn build(self, queries: &[String]) -> BuiltContext {
        let (root_keys, mut context) = self.expand_neighborhood(queries, self.options.scope);
        let (resolved_anchors, unresolved_anchors) = self.resolve_anchors(&context.entities);
        let snippets = match self.options.snippets {
            Some(ref snippet_opts) => {
                self.resolve_snippets_scoped(&resolved_anchors, &root_keys, snippet_opts)
            }
            None => Vec::new(),
        };
        context.resolved_anchors = resolved_anchors;
        context.unresolved_anchors = unresolved_anchors;
        context.snippets = snippets;
        context.compile_errors = self.compile_errors;
        context
    }
}
