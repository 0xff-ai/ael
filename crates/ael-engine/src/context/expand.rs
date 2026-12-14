//! Semantic neighborhood expansion and memoized transitive operation footprints on
//! [`ContextBuilder`].

use std::collections::{BTreeMap, BTreeSet};

use ael_model::views::context::ContextNeighborhood;
use ael_model::{Effect, Entity, EntityKey, EntityKind, FlowTraversal};

use crate::context::{ContextBuilder, ContextEnvelope};

impl ContextBuilder<'_> {
    pub(crate) fn expand_neighborhood(
        &self,
        queries: &[String],
    ) -> (BTreeSet<EntityKey>, ContextEnvelope) {
        let graph = self.bound.graph();
        let root_keys: BTreeSet<_> = queries
            .iter()
            .flat_map(|q| graph.search(q))
            .map(|hit| hit.key.clone())
            .collect();
        let mut neighborhood = ContextNeighborhood::new(graph, root_keys.clone());
        let inner = neighborhood.project(
            graph,
            &graph.forbidden_component_origins(),
            self.options.scope,
            Entity::clone,
        );
        let full_neighbor_count = neighborhood
            .keys(ael_model::views::ContextScope::Full)
            .filter(|key| !root_keys.contains(key) && graph.entities.contains_key(*key))
            .count();
        let root_edges = root_keys
            .iter()
            .flat_map(|key| graph.outgoing(key).iter().chain(graph.incoming(key)))
            .cloned()
            .collect();
        let mut closure_cache = neighborhood.closures;
        let direct_invariants = neighborhood.direct_invariants;
        let entity_distance = neighborhood.entity_distance;

        // Retain compact forbidden-effect obligations for any `Flow` whose governed execution path
        // reaches a locus operation (matching `arch/forbidden-effect`), even when the flow entity
        // itself lies outside the selected scope.
        let locus_ops: BTreeSet<EntityKey> = entity_distance
            .keys()
            .filter(|k| {
                k.kind == EntityKind::Operation
                    && (root_keys.contains(*k)
                        || graph
                            .owning_component(k)
                            .is_some_and(|owner| root_keys.contains(&owner)))
            })
            .cloned()
            .collect();
        let mut enforced_flow_forbids: BTreeMap<EntityKey, Vec<Effect>> = BTreeMap::new();
        if !locus_ops.is_empty() {
            for (flow_key, flow_entity) in &graph.entities {
                let Some(flow) = flow_entity.as_flow() else {
                    continue;
                };
                if flow.effects.forbids.is_empty() {
                    continue;
                }
                let traversal = FlowTraversal::from_flow(graph, flow_key);
                let touches_locus = traversal
                    .targets
                    .iter()
                    .filter(|target| target.kind == EntityKind::Operation)
                    .any(|op_key| {
                        if locus_ops.contains(op_key) {
                            return true;
                        }
                        let closure = closure_cache
                            .entry(op_key.clone())
                            .or_insert_with(|| graph.transitive_closure_for_op(op_key));
                        closure.called_ops.iter().any(|c| locus_ops.contains(c))
                    });
                if touches_locus {
                    enforced_flow_forbids.insert(
                        flow_key.clone(),
                        flow.effects.forbids.iter().copied().collect(),
                    );
                }
            }
        }

        let envelope = ContextEnvelope {
            inner,
            root_edges,
            full_neighbor_count,
            direct_invariants,
            entity_distance,
            enforced_flow_forbids,
        };

        (root_keys, envelope)
    }
}
