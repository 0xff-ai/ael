//! Pure-Rust system map projection shared between `ael-engine` and `ael-wasm`, and the lookups
//! that answer `ael map <keyword>...`.

mod bm25;
mod lookup;

pub use lookup::{
    CodeLocation, ComponentLocation, ComponentNeighborhood, MapLookup, MapMatch, MapSearch,
};

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::reference_ids;
use crate::context::WorkspaceContext;
use crate::entity::{
    ComponentSpec, Entity, EntityBody, EntityKey, EntityKind, EntityLayer, Regime,
};
use crate::graph::Graph;
use crate::workspace::Workspace;

/// Whether all available spec directories compiled successfully.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CorpusStatus {
    Complete,
    Partial,
}

impl CorpusStatus {
    fn of(ws: &Workspace) -> Self {
        if ws.compile_errors().is_empty() {
            Self::Complete
        } else {
            Self::Partial
        }
    }
}

/// Whether `.ael/ael.pins` could be read. The map does not compare it with the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum MapPinStatus {
    Present,
    Missing,
    Unreadable,
}

impl MapPinStatus {
    /// Human-readable status label rendered in the system map header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Missing => "missing",
            Self::Unreadable => "unreadable",
        }
    }
}

/// A component with local details: its place in the tree, its boundaries, and its statement.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapComponent {
    /// Component ID, without `component.`.
    pub id: String,
    /// Parent component ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Globs of the files the component owns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owns: Vec<String>,
    /// IDs of the components it declares forbidden.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids: Vec<String>,
    /// The statement on one line.
    pub statement: String,
}

/// A system-wide invariant.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapRule {
    pub entity: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// The statement on one line.
    pub statement: String,
    /// Component IDs, and qualified keys of other kinds. Empty when the rule covers the system.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// A description can qualify the statement with runtime exceptions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Regimes in which the rule holds; any one is enough. Empty means it always holds.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub holds_in: BTreeSet<Regime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumes: Vec<String>,
}

/// Counts and IDs over all compiled entities.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapFacets {
    pub intent: usize,
    pub architecture: usize,
    pub behavior: usize,
    pub reasoning: usize,
    pub requirements: MapIds,
    pub decisions: MapIds,
    pub flows: MapIds,
}

/// Every entity ID of one kind, without the kind prefix, in ascending order.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapIds {
    pub ids: Vec<String>,
}

impl MapFacets {
    fn record(&mut self, key: &EntityKey) {
        match key.kind.layer() {
            EntityLayer::Intent => self.intent += 1,
            EntityLayer::Architecture => self.architecture += 1,
            EntityLayer::Behavior => self.behavior += 1,
            EntityLayer::Reasoning => self.reasoning += 1,
        }
        let list = match key.kind {
            EntityKind::Requirement => &mut self.requirements,
            EntityKind::Decision => &mut self.decisions,
            EntityKind::Flow => &mut self.flows,
            _ => return,
        };
        // The graph iterates in key order.
        list.ids.push(key.id.to_string());
    }
}

/// The system map: workspace Context, components with what they own and forbid, then rules across them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapReport {
    /// `ael.System.title` when declared; otherwise the single root component's ID or `Repository`.
    pub system: String,
    /// Optional workspace Context (`ael.System` and `ael.Term`), omitted when empty.
    #[serde(default, skip_serializing_if = "WorkspaceContext::is_empty")]
    pub context: WorkspaceContext,
    pub corpus_status: CorpusStatus,
    pub total_entities: usize,
    pub facets: MapFacets,
    pub unverified_gaps: usize,
    pub pin_status: MapPinStatus,
    /// Detailed components, each subtree after its parent.
    pub components: Vec<MapComponent>,
    /// External dependencies (`ael.Extern`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_components: Vec<String>,
    /// System-wide and cross-cutting invariants: unscoped, spanning multiple components, or scoped
    /// to a single root component.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<MapRule>,
    /// How many invariants are scoped below the system and left out of `invariants`.
    pub local_invariants: usize,
}

impl MapReport {
    /// Project the compiled spec, including the healthy entities of a partial workspace.
    #[must_use]
    pub fn from_workspace(ws: &Workspace, pin_status: MapPinStatus) -> Self {
        let graph = &ws.graph;
        let roots = graph.root_components();
        let system = ws
            .context
            .system
            .as_ref()
            .map(|sys| sys.title.clone())
            .unwrap_or_else(|| match roots.as_slice() {
                [root] => root.key.id.to_string(),
                _ => "Repository".to_owned(),
            });
        let mut map = Self {
            system,
            context: ws.context.clone(),
            corpus_status: CorpusStatus::of(ws),
            total_entities: graph.entities.len(),
            facets: MapFacets::default(),
            unverified_gaps: graph.impl_bindings.values().map(|b| b.gaps.len()).sum(),
            pin_status,
            components: Vec::new(),
            external_components: Vec::new(),
            invariants: Vec::new(),
            local_invariants: 0,
        };

        for (key, entity) in &graph.entities {
            map.facets.record(key);
            match &entity.body {
                EntityBody::Extern(_) => {
                    map.external_components.push(key.id.to_string());
                }
                EntityBody::Component(spec) => {
                    map.components
                        .push(MapComponent::from_spec(graph, entity, spec));
                }
                EntityBody::Invariant(spec) => {
                    if !(spec.scope.is_empty()
                        || spec.scope.len() >= 2
                        || (roots.len() == 1
                            && spec.scope.iter().any(|target| target == &roots[0].key)))
                    {
                        map.local_invariants += 1;
                    } else {
                        map.invariants.push(MapRule::from_entity(
                            entity,
                            spec.category.as_ref(),
                            compact_scope(&spec.scope, &roots),
                        ));
                    }
                }
                _ => {}
            }
        }

        order_components(&mut map.components);
        map
    }
}

impl MapComponent {
    fn from_spec(graph: &Graph, entity: &Entity, spec: &ComponentSpec) -> Self {
        Self {
            id: entity.key.id.to_string(),
            parent: spec
                .parent
                .as_ref()
                .map(|parent| parent.key().id.to_string()),
            owns: graph
                .owned_globs(&entity.key)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            forbids: spec
                .forbids
                .iter()
                .map(|forbid| match forbid.key() {
                    key if key.kind == EntityKind::Component => key.id.to_string(),
                    key => key.to_string(),
                })
                .collect(),
            statement: one_line(&entity.statement),
        }
    }
}

impl MapRule {
    fn from_entity(entity: &Entity, category: &str, scope: &[crate::SubjectRef]) -> Self {
        Self {
            entity: entity.key.to_string(),
            category: category.to_owned(),
            statement: one_line(&entity.statement),
            description: entity.description.as_deref().map(one_line),
            holds_in: entity.holds_in().clone(),
            assumes: entity
                .as_invariant()
                .map(|inv| reference_ids(&inv.assumes))
                .unwrap_or_default(),
            scope: scope
                .iter()
                .map(|target| match target {
                    crate::SubjectRef::Component(cmp) => cmp.key().id.to_string(),
                    other => other.to_string(),
                })
                .collect(),
        }
    }
}

fn order_components(components: &mut [MapComponent]) {
    let parents: BTreeMap<_, _> = components
        .iter()
        .map(|component| (component.id.clone(), component.parent.clone()))
        .collect();
    components.sort_by_cached_key(|component| {
        let mut path = vec![component.id.clone()];
        while let Some(Some(parent)) = parents.get(path.last().expect("starts with component ID")) {
            if path.contains(parent) || !parents.contains_key(parent) {
                break;
            }
            path.push(parent.clone());
        }
        path.reverse();
        path
    });
}

fn compact_scope<'a>(scope: &'a [crate::SubjectRef], roots: &[&Entity]) -> &'a [crate::SubjectRef] {
    if scope.len() == roots.len()
        && roots
            .iter()
            .all(|root| scope.iter().any(|target| target == &root.key))
    {
        &[]
    } else {
        scope
    }
}

/// Collapse runs of ASCII/Unicode whitespace into single spaces for one-line summaries.
#[must_use]
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
