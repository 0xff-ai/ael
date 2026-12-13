//! Pure-Rust entity history and provenance DTOs shared between `ael-engine` and `ael-wasm`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::diagnostics::{GoverningDecision, SourceLoc};
use crate::entity::{AssumptionStatus, Entity, EntityId, EntityKey, EntityKind};
use crate::graph::{EdgeRel, Graph, ParsedBound, ParsedTradeoff};
use crate::views::contract::ItemError;
use crate::workspace::{Change, Workspace};

/// Default maximum number of Git provenance commits read by `ael history`.
pub const DEFAULT_HISTORY_COMMIT_LIMIT: usize = 20;

/// A referenced assumption and the consequence of relying on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct HistoryAssumption {
    pub key: EntityKey,
    pub title: String,
    pub statement: String,
    pub if_broken: String,
    pub status: AssumptionStatus,
}

impl HistoryAssumption {
    pub(super) fn from_entity(entity: &Entity) -> Option<Self> {
        let assumption = entity.as_assumption()?;
        Some(Self {
            key: entity.key.clone(),
            title: entity.title.clone(),
            statement: entity.statement.clone(),
            if_broken: assumption.if_broken.clone(),
            status: assumption.status,
        })
    }
}

/// Relationship between an active `Change` envelope and the target entity.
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
pub enum ChangeRelation {
    Deprecated,
    MotivatedBy,
    Waived,
}

impl ChangeRelation {
    /// Canonical lowercase relation label.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

/// Active [`Change`] deprecating, waiving, or motivated by an entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct HistoryChange {
    pub id: String,
    pub title: String,
    pub statement: String,
    pub rationale: String,
    pub base: String,
    pub relations: BTreeSet<ChangeRelation>,
}

/// Lifecycle event inferred for an entity from a `.ael/` Git commit patch.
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
pub enum ProvenanceEvent {
    Introduced,
    Renamed,
    Amended,
    Referenced,
}

/// Single Git commit in an entity's `.ael/` provenance trail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ProvenanceCommit {
    pub hash: String,
    pub short_hash: String,
    pub date: String,
    pub author: String,
    pub subject: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    pub event: ProvenanceEvent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// Git provenance state for [`HistoryReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum HistoryGitProvenance {
    Disabled,
    Unavailable(String),
    History(Vec<ProvenanceCommit>),
}

impl HistoryGitProvenance {
    /// Borrow recorded commits when status is [`Self::History`].
    #[must_use]
    pub fn commits(&self) -> &[ProvenanceCommit] {
        match self {
            Self::History(commits) => commits,
            Self::Disabled | Self::Unavailable(_) => &[],
        }
    }
}

/// Complete provenance and rationale report for an entity (`ael history <id>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct HistoryReport {
    pub entity: EntityKey,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub subtype: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<EntityId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub headline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub rationale: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rejected_alternatives: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub loc: Option<SourceLoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub owning_component: Option<EntityKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub governing_decisions: Vec<GoverningDecision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<ParsedBound>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tradeoffs: Vec<ParsedTradeoff>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumptions: Vec<HistoryAssumption>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_changes: Vec<HistoryChange>,
    pub git: HistoryGitProvenance,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compile_errors: Vec<String>,
}

impl HistoryReport {
    /// Project live governing decisions, bounds, tradeoffs, assumptions, and active changes for
    /// `entity` from `ws`, pairing them with caller-supplied Git provenance and compile errors.
    #[must_use]
    pub fn from_entity(
        ws: &Workspace,
        entity: &Entity,
        loc: Option<SourceLoc>,
        git: HistoryGitProvenance,
        compile_errors: Vec<String>,
    ) -> Self {
        let owning_component = ws
            .graph
            .owning_component(&entity.key)
            .filter(|cmp| cmp != &entity.key);

        let governing_decisions =
            history_decisions_for(&ws.graph, &entity.key, owning_component.as_ref());
        let bounds = ws.graph.bounds_for(&entity.key);
        let tradeoffs = ws.graph.tradeoffs_for(&entity.key);
        let assumptions = collect_assumptions(&ws.graph, &entity.key, &governing_decisions);
        let active_changes =
            collect_active_changes(&ws.active_changes, &entity.key, owning_component.as_ref());

        let rejected_alternatives = entity
            .as_decision()
            .map(|d| d.rejected_alternatives.clone())
            .unwrap_or_default();

        Self {
            entity: entity.key.clone(),
            subtype: entity.subtype.clone(),
            aliases: entity.aliases.clone(),
            title: entity.title.clone(),
            headline: entity.headline().map(ToOwned::to_owned),
            description: entity.description.clone(),
            rationale: entity.rationale.clone(),
            rejected_alternatives,
            loc,
            owning_component,
            governing_decisions,
            bounds,
            tradeoffs,
            assumptions,
            active_changes,
            git,
            compile_errors,
        }
    }
}

fn history_decisions_for(
    graph: &Graph,
    entity_key: &EntityKey,
    owning_component: Option<&EntityKey>,
) -> Vec<GoverningDecision> {
    let mut direct_targets = BTreeSet::new();
    direct_targets.insert(entity_key);
    if let Some(owner) = owning_component {
        direct_targets.insert(owner);
    }

    let mut preserved_invariants = BTreeSet::new();
    for target in &direct_targets {
        for edge in graph.outgoing(target) {
            if edge.rel == EdgeRel::Preserves && edge.dst.kind == EntityKind::Invariant {
                preserved_invariants.insert(&edge.dst);
            }
        }
    }

    let mut decision_keys = BTreeSet::new();
    for target in &direct_targets {
        for edge in graph.incoming(target) {
            if edge.src.kind != EntityKind::Decision {
                continue;
            }
            let matches_direct = edge.rel == EdgeRel::Governs
                || (edge.rel == EdgeRel::MotivatedBy
                    && matches!(
                        target.kind,
                        EntityKind::Invariant | EntityKind::Constraint | EntityKind::Requirement
                    ));
            if matches_direct {
                decision_keys.insert(&edge.src);
            }
        }
    }
    for inv in preserved_invariants {
        for edge in graph.incoming(inv) {
            if edge.src.kind == EntityKind::Decision
                && matches!(edge.rel, EdgeRel::Governs | EdgeRel::MotivatedBy)
            {
                decision_keys.insert(&edge.src);
            }
        }
    }

    decision_keys
        .into_iter()
        .filter_map(|key| GoverningDecision::from_entity(graph.entities.get(key)?))
        .collect()
}

fn collect_assumptions(
    graph: &Graph,
    entity_key: &EntityKey,
    decisions: &[GoverningDecision],
) -> Vec<HistoryAssumption> {
    let mut asm_keys = BTreeSet::new();
    for src in std::iter::once(entity_key).chain(decisions.iter().map(|d| &d.key)) {
        for edge in graph.outgoing(src) {
            if edge.rel == EdgeRel::Assumes && edge.dst.kind == EntityKind::Assumption {
                asm_keys.insert(edge.dst.clone());
            }
        }
    }

    asm_keys
        .into_iter()
        .filter_map(|key| HistoryAssumption::from_entity(graph.entities.get(&key)?))
        .collect()
}

fn collect_active_changes(
    active_changes: &[Change],
    entity_key: &EntityKey,
    owning_component: Option<&EntityKey>,
) -> Vec<HistoryChange> {
    let mut out = Vec::new();
    let targets: Vec<&EntityKey> = std::iter::once(entity_key)
        .chain(owning_component)
        .collect();

    for chg in active_changes {
        let mut relations = BTreeSet::new();
        if chg.deprecates.iter().any(|k| targets.contains(&k)) {
            relations.insert(ChangeRelation::Deprecated);
        }
        if chg.motivated_by.iter().any(|k| targets.contains(&k)) {
            relations.insert(ChangeRelation::MotivatedBy);
        }
        if chg
            .waivers
            .iter()
            .any(|w| w.scope.iter().any(|k| targets.contains(&k)))
        {
            relations.insert(ChangeRelation::Waived);
        }
        if !relations.is_empty() {
            out.push(HistoryChange {
                id: chg.id.clone(),
                title: chg.title.clone(),
                statement: chg.statement.clone(),
                rationale: chg.rationale.clone(),
                base: chg.base.clone(),
                relations,
            });
        }
    }
    out
}

/// Entity histories and per-target errors in request order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct HistoryBatch {
    pub items: Vec<HistoryBatchItem>,
}

/// Single item in a [`HistoryBatch`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum HistoryBatchItem {
    Ok {
        target: String,
        history: Box<HistoryReport>,
    },
    Error {
        target: String,
        error: ItemError,
    },
}
