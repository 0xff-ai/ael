//! Deterministic context envelope builder for coding agents with live symbol coordinates.

mod anchors;
mod budget;
mod expand;
mod render;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use ael_model::{
    ComponentForbid, ComponentUse, ConfigGateSpec, Effect, Entity, EntityKey, Lockfile,
    MergedImplBinding, MergedSecurityBinding, ParsedBound, ParsedTradeoff,
};
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;

/// Default token budget for [`ContextEnvelope`] rendering (`2500` tokens).
pub const DEFAULT_MAX_TOKENS: usize = 2500;

/// Typed token budget replacing sentinel `0` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", content = "tokens", rename_all = "snake_case")]
pub enum TokenBudget {
    Unlimited,
    Max(NonZeroUsize),
}

impl TokenBudget {
    /// Default token budget (`2500` tokens).
    pub const DEFAULT: Self = Self::Max(match NonZeroUsize::new(DEFAULT_MAX_TOKENS) {
        Some(n) => n,
        None => unreachable!(),
    });

    /// Deterministic character-based token estimate (`ceil(chars / 4)`).
    #[must_use]
    pub fn estimate(text: &str) -> usize {
        text.chars().count().div_ceil(4)
    }

    /// Convert a `usize` flag value (`0` = unlimited, `> 0` = bounded).
    #[must_use]
    pub const fn from_max(max_tokens: usize) -> Self {
        match NonZeroUsize::new(max_tokens) {
            Some(n) => Self::Max(n),
            None => Self::Unlimited,
        }
    }

    /// Numeric limit if bounded.
    #[must_use]
    pub const fn limit(self) -> Option<usize> {
        match self {
            Self::Unlimited => None,
            Self::Max(n) => Some(n.get()),
        }
    }
}

impl Default for TokenBudget {
    fn default() -> Self {
        Self::DEFAULT
    }
}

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

/// Transitive execution footprint for an included `Operation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OperationFootprint {
    pub operation: EntityKey,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub calls: BTreeSet<EntityKey>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub transitive_calls: BTreeSet<EntityKey>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub direct_reads: BTreeSet<EntityKey>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub transitive_reads: BTreeSet<EntityKey>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub direct_writes: BTreeSet<EntityKey>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub transitive_writes: BTreeSet<EntityKey>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub direct_effects: BTreeSet<Effect>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub transitive_effects: BTreeSet<Effect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_gates: Vec<ConfigGateSpec>,
}

/// Active `when` config gates associated with an entity in a [`ContextEnvelope`].
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct EntityConfigGate {
    pub entity: EntityKey,
    pub gates: Vec<ConfigGateSpec>,
}

/// Bounded source code excerpt resolved for an anchor in a [`ContextEnvelope`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CodeSnippet {
    pub entity: EntityKey,
    pub anchor: String,
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
    pub truncated: bool,
    pub body: String,
}

/// What `.ael/ael.lock` records for a [`ResolvedAnchor`]: a signature, a verifier, or a label.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::AsRefStr,
    strum::Display,
    strum::IntoStaticStr,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum AnchorLockKind {
    Signature,
    Verifier,
    Label,
}

/// Live code location for a declared component, operation, check, or label anchor.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct ResolvedAnchor {
    pub entity: EntityKey,
    pub anchor: String,
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
    pub qualified: String,
    pub dirty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(required)]
    pub locked: Option<AnchorLockKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

/// A declared symbol anchor with no matching live code location.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct UnresolvedAnchor {
    pub entity: EntityKey,
    pub anchor: String,
}

/// Precomputed component dependency edges embedded for self-contained rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ComponentDeps {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<ComponentUse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids: Vec<ComponentForbid>,
}

/// Effective forbidden target for a component, including ancestor-inherited prohibitions.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct EffectiveForbid {
    pub target: EntityKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(required)]
    pub declared_by: Option<EntityKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(required)]
    pub reason: Option<String>,
}

/// Machine-readable summary of a section omitted or capped under a finite token budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OmittedSection {
    pub kind: String,
    pub count: usize,
    pub retrieve: String,
}

/// Deterministic, self-renderable context envelope tailored for an engineering target.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ContextEnvelope {
    pub roots: Vec<EntityKey>,
    pub entities: Vec<Entity>,
    pub resolved_anchors: Vec<ResolvedAnchor>,
    pub unresolved_anchors: Vec<UnresolvedAnchor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snippets: Vec<CodeSnippet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operation_footprints: Vec<OperationFootprint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_gates: Vec<EntityConfigGate>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    #[schemars(with = "BTreeMap<String, Vec<ParsedBound>>")]
    pub entity_bounds: BTreeMap<EntityKey, Vec<ParsedBound>>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    #[schemars(with = "BTreeMap<String, Vec<ParsedBound>>")]
    pub measure_bounds: BTreeMap<EntityKey, Vec<ParsedBound>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tradeoffs: Vec<ParsedTradeoff>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    #[schemars(with = "BTreeMap<String, ComponentDeps>")]
    pub component_deps: BTreeMap<EntityKey, ComponentDeps>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    #[schemars(with = "BTreeMap<String, Vec<EffectiveForbid>>")]
    pub effective_forbids: BTreeMap<EntityKey, Vec<EffectiveForbid>>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    #[schemars(with = "BTreeMap<String, MergedImplBinding>")]
    pub impl_bindings: BTreeMap<EntityKey, MergedImplBinding>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    #[schemars(with = "BTreeMap<String, MergedSecurityBinding>")]
    pub security_bindings: BTreeMap<EntityKey, MergedSecurityBinding>,
    pub budget: TokenBudget,
    pub estimated_tokens: usize,
    pub truncated: bool,
    #[serde(default)]
    pub hard_clamped: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted: Vec<OmittedSection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compile_errors: Vec<String>,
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
