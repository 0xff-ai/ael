//! Declared dependencies with the direct calls relevant to a report.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::reference_ids;
use crate::{EdgeRel, EntityKey, EntityKind, Graph};

/// A part can be named in `Use.parts`, called by an operation, or both.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartOrigin {
    /// Listed in Use.parts.
    pub declared: bool,
    /// Local operations declaring this part in Operation.calls, independent of source observations.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub declared_callers: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DependencyUsage {
    /// Only explicitly declared interfaces. A call alone cannot establish the route.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, PartOrigin>,
}

/// A declared component edge with the origin of each referenced part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DependencyDto {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(flatten)]
    pub usage: DependencyUsage,
    /// One-based lines of indexed source imports resolving to this component.
    /// Absent without a source index. An import does not establish a call or interface route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_import_lines: Option<BTreeSet<usize>>,
}

impl DependencyDto {
    /// File contracts retain all explicit parts but only calls made by local operations.
    pub fn for_file<'a>(
        graph: &Graph,
        owners: impl IntoIterator<Item = &'a EntityKey>,
        local: &BTreeSet<&EntityKey>,
    ) -> (Vec<String>, Vec<Self>) {
        let dependencies: Vec<_> = owners
            .into_iter()
            .flat_map(|owner| Self::for_component(graph, owner, Some(local)).into_values())
            .collect();
        let targets = dependencies
            .iter()
            .map(|dep| &dep.to)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect();
        (targets, dependencies)
    }

    /// Attribute each direct call to the closest declared target that owns the callee.
    /// A target can own parts through a child component. No new `uses` edge is implied.
    #[must_use]
    pub fn for_component(
        graph: &Graph,
        owner: &EntityKey,
        local: Option<&BTreeSet<&EntityKey>>,
    ) -> BTreeMap<EntityKey, Self> {
        let Some(component) = graph
            .entities
            .get(owner)
            .and_then(crate::Entity::as_component)
        else {
            return BTreeMap::new();
        };
        let mut edges = BTreeMap::new();
        for entry in &component.uses {
            let mut usage = DependencyUsage {
                via: reference_ids(&entry.via),
                ..Default::default()
            };
            for part in &entry.parts {
                usage.parts.entry(part.to_string()).or_default().declared = true;
            }
            edges.insert(
                entry.key(),
                Self {
                    from: owner.to_string(),
                    to: entry.target.to_string(),
                    purpose: entry.purpose.clone(),
                    usage,
                    observed_import_lines: None,
                },
            );
        }
        if edges.is_empty() {
            return edges;
        }
        let calls = graph
            .incoming(owner)
            .iter()
            .filter(|edge| edge.rel == EdgeRel::Component && edge.src.kind == EntityKind::Operation)
            .filter(|edge| local.is_none_or(|keys| keys.contains(&edge.src)))
            .flat_map(|edge| graph.outgoing(&edge.src))
            .filter(|edge| edge.rel == EdgeRel::Calls && edge.dst.kind == EntityKind::Operation);
        for call in calls {
            let Some(provider) = graph.owning_component(&call.dst) else {
                continue;
            };
            if provider == *owner {
                continue;
            }
            let Some(target) = graph
                .component_ancestors(&provider)
                .into_iter()
                .find(|key| edges.contains_key(key))
            else {
                continue;
            };
            let dependency = edges.get_mut(&target).expect("declared target");
            let part = dependency
                .usage
                .parts
                .entry(call.dst.to_string())
                .or_default();
            part.declared_callers.insert(call.src.to_string());
        }
        edges
    }
}
