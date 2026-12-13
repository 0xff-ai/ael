//! Pure-Rust context envelope wire DTOs shared between `ael-engine` and `ael-wasm`.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;

use serde::{Deserialize, Serialize};

use crate::entity::{
    ComponentForbid, ComponentUse, Effect, Entity, EntityKey, MergedImplBinding,
    MergedSecurityBinding,
};
use crate::graph::{ConfigGateSpec, ParsedBound, ParsedTradeoff};

/// Default token budget for [`ContextEnvelope`] rendering (`2500` tokens).
pub const DEFAULT_MAX_TOKENS: usize = 2500;

/// Typed token budget replacing sentinel `0` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "tokens", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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

    /// Clamp `text` to this budget, returning `(clamped_text, was_truncated)`.
    /// When `text` ends with an `_Omitted: ..._` or `_Truncated to ..._` footer line and the
    /// budget can accommodate both the truncation marker and footer, clamps the body and preserves
    /// the footer so agents still see how to expand omitted sections.
    #[must_use]
    pub fn clamp(self, text: &str) -> (String, bool) {
        let Some(max_tokens) = self.limit() else {
            return (text.to_string(), false);
        };
        if Self::estimate(text) <= max_tokens {
            return (text.to_string(), false);
        }
        let max_chars = max_tokens.saturating_mul(4);
        let marker = "\n... [TRUNCATED]\n";
        let marker_chars = marker.chars().count();

        let (body, trailing_footer) = split_trailing_footer(text);
        let footer_chars = trailing_footer.map_or(0, |f| f.chars().count());

        if let Some(footer) = trailing_footer
            && max_chars > marker_chars + footer_chars + 16
        {
            let budget_chars = max_chars - marker_chars - footer_chars;
            let cut_byte = body
                .char_indices()
                .nth(budget_chars)
                .map_or(body.len(), |(idx, _)| idx);
            let prefix = &body[..cut_byte];
            let line_cut = prefix.rfind('\n').unwrap_or(prefix.len());
            let mut out = String::with_capacity(line_cut + marker.len() + footer.len());
            out.push_str(&prefix[..line_cut]);
            out.push_str(marker);
            out.push_str(footer);
            return (out, true);
        }

        if max_chars <= marker_chars {
            let clamped: String = text.chars().take(max_chars).collect();
            return (clamped, true);
        }
        let budget_chars = max_chars - marker_chars;
        let cut_byte = text
            .char_indices()
            .nth(budget_chars)
            .map_or(text.len(), |(idx, _)| idx);
        let prefix = &text[..cut_byte];
        let line_cut = prefix.rfind('\n').unwrap_or(prefix.len());
        let mut out = String::with_capacity(line_cut + marker.len());
        out.push_str(&prefix[..line_cut]);
        out.push_str(marker);
        (out, true)
    }
}

fn split_trailing_footer(text: &str) -> (&str, Option<&str>) {
    let trimmed = text.trim_end_matches('\n');
    let Some(last_nl) = trimmed.rfind('\n') else {
        return (text, None);
    };
    let last_line = &trimmed[last_nl + 1..];
    if (last_line.starts_with("_Omitted: ") || last_line.starts_with("_Truncated to "))
        && last_line.ends_with('_')
    {
        (&text[..last_nl], Some(&text[last_nl..]))
    } else {
        (text, None)
    }
}

impl Default for TokenBudget {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Transitive execution footprint for an included `Operation`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
    /// All gates encountered in the call graph. Different callees can have mutually
    /// exclusive gates. Only the declaring operation requires its own gates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_gates: Vec<ConfigGateSpec>,
}

/// The `when` gates declared directly on an entity in a [`ContextEnvelope`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EntityConfigGate {
    pub entity: EntityKey,
    pub gates: Vec<ConfigGateSpec>,
}

/// Bounded source code excerpt resolved for an anchor in a [`ContextEnvelope`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum AnchorLockKind {
    Signature,
    Verifier,
    Label,
}

/// Live code location for a declared component, operation, check, or label anchor.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ResolvedAnchor {
    pub entity: EntityKey,
    pub anchor: String,
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
    pub qualified: String,
    pub dirty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub locked: Option<AnchorLockKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

/// A declared symbol anchor with no matching live code location.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UnresolvedAnchor {
    pub entity: EntityKey,
    pub anchor: String,
}

/// Precomputed component dependency edges embedded for self-contained rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ComponentDeps {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<ComponentUse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids: Vec<ComponentForbid>,
}

/// Effective forbidden target for a component, including ancestor-inherited prohibitions.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EffectiveForbid {
    pub target: EntityKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub declared_by: Option<EntityKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub reason: Option<String>,
}

/// Machine-readable summary of a section omitted or capped under a finite token budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OmittedSection {
    pub kind: String,
    pub count: usize,
    pub retrieve: String,
}

/// Deterministic, self-renderable context envelope tailored for an engineering target.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
        with = "crate::entity_key_map"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, Vec<ParsedBound>>")
    )]
    pub entity_bounds: BTreeMap<EntityKey, Vec<ParsedBound>>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "crate::entity_key_map"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, Vec<ParsedBound>>")
    )]
    pub measure_bounds: BTreeMap<EntityKey, Vec<ParsedBound>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tradeoffs: Vec<ParsedTradeoff>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "crate::entity_key_map"
    )]
    #[cfg_attr(feature = "schema", schemars(with = "BTreeMap<String, ComponentDeps>"))]
    pub component_deps: BTreeMap<EntityKey, ComponentDeps>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "crate::entity_key_map"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, Vec<EffectiveForbid>>")
    )]
    pub effective_forbids: BTreeMap<EntityKey, Vec<EffectiveForbid>>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "crate::entity_key_map"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, MergedImplBinding>")
    )]
    pub impl_bindings: BTreeMap<EntityKey, MergedImplBinding>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "crate::entity_key_map"
    )]
    #[cfg_attr(
        feature = "schema",
        schemars(with = "BTreeMap<String, MergedSecurityBinding>")
    )]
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
}

/// An entity context paired with the Markdown `ael inspect` prints for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RenderedContext {
    pub envelope: ContextEnvelope,
    pub markdown: String,
}
