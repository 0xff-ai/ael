//! Semantic neighborhood expansion and memoized transitive operation footprints on
//! [`ContextBuilder`].

use std::collections::{BTreeMap, BTreeSet};

use ael_model::views::context::ContextNeighborhood;
use ael_model::{EdgeRel, Effect, Entity, EntityKey, EntityKind, OpTransitiveClosure};

use crate::context::{ContextBuilder, ContextEnvelope, EntityConfigGate, OperationFootprint};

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
        let neighborhood = ContextNeighborhood::new(graph, root_keys.clone());
        let entities: Vec<Entity> = neighborhood
            .keys(self.options.scope)
            .filter_map(|k| graph.entities.get(k).cloned())
            .collect();
        let mut closure_cache = neighborhood.closures;
        let direct_invariants = neighborhood.direct_invariants;
        let entity_distance = neighborhood.entity_distance;
        let mut inner = ael_model::views::ContextEnvelope::from_entities(
            graph,
            &graph.forbidden_component_origins(),
            root_keys.iter().cloned().collect(),
            entities,
            self.options.scope,
        );
        (inner.operation_footprints, inner.config_gates) =
            self.collect_footprints_and_gates(&inner.entities, &mut closure_cache);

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
                let mut visited_flows = BTreeSet::new();
                let mut flow_ops = Vec::new();
                collect_flow_ops(graph, flow_key, &mut visited_flows, &mut flow_ops);
                let touches_locus = flow_ops.iter().any(|op_key| {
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
            direct_invariants,
            entity_distance,
            enforced_flow_forbids,
        };

        (root_keys, envelope)
    }

    fn collect_footprints_and_gates(
        &self,
        entities: &[Entity],
        closure_cache: &mut BTreeMap<EntityKey, OpTransitiveClosure>,
    ) -> (Vec<OperationFootprint>, Vec<EntityConfigGate>) {
        let graph = self.bound.graph();
        let mut footprints = Vec::new();
        let mut config_gates = Vec::new();

        for entity in entities {
            let mut gates = graph.entity_config_gates(&entity.key);
            if entity.key.kind == EntityKind::Operation {
                let calls: BTreeSet<EntityKey> = graph
                    .outgoing(&entity.key)
                    .iter()
                    .filter(|e| e.rel == EdgeRel::Calls && e.dst.kind == EntityKind::Operation)
                    .map(|e| e.dst.clone())
                    .collect();
                let closure = closure_cache
                    .remove(&entity.key)
                    .unwrap_or_else(|| graph.transitive_closure_for_op(&entity.key));
                gates.extend(closure.config_gates.iter().cloned());
                gates.sort();
                gates.dedup();
                footprints.push(OperationFootprint {
                    operation: entity.key.clone(),
                    calls,
                    transitive_calls: closure.called_ops,
                    direct_reads: closure.direct_reads,
                    transitive_reads: closure.reads,
                    direct_writes: closure.direct_writes,
                    transitive_writes: closure.writes,
                    direct_effects: closure.direct_effects,
                    transitive_effects: closure.effects,
                    config_gates: closure.config_gates.into_iter().collect(),
                });
            }
            if !gates.is_empty() {
                config_gates.push(EntityConfigGate {
                    entity: entity.key.clone(),
                    gates,
                });
            }
        }

        (footprints, config_gates)
    }
}

fn collect_flow_ops(
    graph: &ael_model::Graph,
    flow_key: &EntityKey,
    visited_flows: &mut BTreeSet<EntityKey>,
    out: &mut Vec<EntityKey>,
) {
    if !visited_flows.insert(flow_key.clone()) {
        return;
    }
    let Some(flow) = graph.entities.get(flow_key).and_then(Entity::as_flow) else {
        return;
    };
    for step in &flow.steps {
        for target in [
            step.target.entity_key(),
            step.on_error.as_ref().map(|t| t.entity_key()),
        ]
        .into_iter()
        .flatten()
        {
            match target.kind {
                EntityKind::Operation => out.push(target),
                EntityKind::Flow => collect_flow_ops(graph, &target, visited_flows, out),
                _ => {}
            }
        }
    }
}
