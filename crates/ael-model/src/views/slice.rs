//! Projection of one `Slice`: its members, the components they cross, and what it leaves out.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::entity::{EntityKey, EntityKind};
use crate::graph::{Edge, EdgeRel, Graph};

/// A `Slice` resolved against the graph that declares it. Every key names a declared entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SliceView {
    pub slice: EntityKey,
    /// Declared members in key order, which groups them by kind.
    pub members: Vec<SliceMember>,
    /// Components that own a member or are one, in key order.
    pub components: Vec<SliceComponent>,
    /// Entities one reference away from the members that the slice does not list, in key order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connected: Vec<SliceConnection>,
}

/// A member of a [`SliceView`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SliceMember {
    pub entity: EntityKey,
    pub statement: String,
}

/// A component that a [`SliceView`] crosses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SliceComponent {
    pub component: EntityKey,
    /// Operations and states among the members that this component owns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owns: Vec<EntityKey>,
}

/// An entity that a [`SliceView`] leaves out although its members lead to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SliceConnection {
    pub entity: EntityKey,
    pub statement: String,
    /// References between this entity and the members, in either direction. Never empty.
    pub edges: Vec<Edge>,
}

/// How much one reference between a member and another entity says about the slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    /// Enough on its own.
    Strong,
    /// Counts only if another member is linked to the same entity too.
    Weak,
}

impl Link {
    /// `None` for a reference that never connects an entity to a slice: the structure of
    /// components, and the fields of a repo-local schema.
    ///
    /// `member` is one end of `edge`. A member of kind `component` connects nothing, since a
    /// component refers to all of its dependencies and rules, whatever the slice is about.
    fn of(edge: &Edge, member: &EntityKey) -> Option<Self> {
        use EdgeRel::*;
        let structural = matches!(
            edge.rel,
            Uses | Forbids
                | ForbidsPer
                | Parent
                | Implements
                | Owner
                | ExposedOn
                | Members
                | Extra(_)
        );
        if structural || member.kind == EntityKind::Component {
            return None;
        }
        let strong = if edge.src == *member {
            // States and interfaces uphold rules that concern their other users, and a requirement
            // covers more than the slice.
            !matches!(member.kind, EntityKind::State | EntityKind::Interface)
                && edge.rel != Satisfies
        } else {
            matches!(edge.rel, Steps | Trigger | Writes | Affects)
        };
        Some(if strong { Self::Strong } else { Self::Weak })
    }
}

impl SliceView {
    /// Project `slice`. `None` if the graph has no slice with this key. Skips unresolved members.
    ///
    /// Reads the edges of the members only, so the cost grows with their degree and not with the
    /// size of the graph.
    pub(super) fn new(graph: &Graph, slice: &EntityKey) -> Option<Self> {
        let declared = &graph.entities.get(slice)?.as_slice()?.members;
        let members: BTreeSet<&EntityKey> = declared
            .iter()
            .filter(|key| graph.entities.contains_key(*key))
            .collect();

        let mut components: BTreeMap<EntityKey, Vec<EntityKey>> = BTreeMap::new();
        for &member in &members {
            if let Some(owner) = graph.owning_component(member) {
                let owned = components.entry(owner).or_default();
                if member.kind != EntityKind::Component {
                    owned.push(member.clone());
                }
            }
        }

        Some(Self {
            slice: slice.clone(),
            connected: connections(graph, &members),
            members: members
                .iter()
                .map(|&key| SliceMember {
                    entity: key.clone(),
                    statement: graph.entities[key].statement.clone(),
                })
                .collect(),
            components: components
                .into_iter()
                .map(|(component, owns)| SliceComponent { component, owns })
                .collect(),
        })
    }
}

/// Entities other than components with a strong link to one of `members`, or links to at least
/// two. The components are already in [`SliceView::components`].
fn connections(graph: &Graph, members: &BTreeSet<&EntityKey>) -> Vec<SliceConnection> {
    struct Candidate<'g> {
        strong: bool,
        members: BTreeSet<&'g EntityKey>,
        edges: BTreeSet<&'g Edge>,
    }
    let mut candidates: BTreeMap<&EntityKey, Candidate<'_>> = BTreeMap::new();
    for &member in members {
        let outgoing = graph
            .outgoing(member)
            .iter()
            .map(|edge| (edge, &edge.src, &edge.dst));
        let incoming = graph
            .incoming(member)
            .iter()
            .map(|edge| (edge, &edge.dst, &edge.src));
        for (edge, member, other) in outgoing.chain(incoming) {
            if other.kind == EntityKind::Component
                || members.contains(other)
                || !graph.entities.contains_key(other)
            {
                continue;
            }
            let Some(link) = Link::of(edge, member) else {
                continue;
            };
            let candidate = candidates.entry(other).or_insert_with(|| Candidate {
                strong: false,
                members: BTreeSet::new(),
                edges: BTreeSet::new(),
            });
            candidate.strong |= link == Link::Strong;
            candidate.members.insert(member);
            candidate.edges.insert(edge);
        }
    }
    candidates
        .into_iter()
        .filter(|(_, candidate)| candidate.strong || candidate.members.len() > 1)
        .map(|(key, candidate)| SliceConnection {
            entity: key.clone(),
            statement: graph.entities[key].statement.clone(),
            edges: candidate.edges.into_iter().cloned().collect(),
        })
        .collect()
}

/// Slices with a member among `entities`, in key order.
pub(super) fn slices_of<'k>(
    graph: &Graph,
    entities: impl IntoIterator<Item = &'k EntityKey>,
) -> BTreeSet<EntityKey> {
    entities
        .into_iter()
        .flat_map(|key| graph.incoming(key))
        .filter(|edge| edge.rel == EdgeRel::Members)
        .map(|edge| edge.src.clone())
        .collect()
}
