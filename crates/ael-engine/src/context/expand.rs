//! Semantic neighborhood expansion and memoized transitive operation footprints on
//! [`ContextBuilder`].

use std::collections::{BTreeMap, BTreeSet};

use ael_model::{
    ComponentForbid, ComponentUse, EdgeRel, Effect, Entity, EntityKey, EntityKind,
    MergedImplBinding, MergedSecurityBinding, OpTransitiveClosure,
};

use crate::context::{
    ComponentDeps, ContextBuilder, ContextEnvelope, EffectiveForbid, EntityConfigGate,
    OperationFootprint,
};

impl ContextBuilder<'_> {
    pub(crate) fn expand_neighborhood(
        &self,
        queries: &[String],
    ) -> (BTreeSet<EntityKey>, ContextEnvelope) {
        let graph = self.bound.graph();
        let mut root_keys: BTreeSet<EntityKey> = BTreeSet::new();
        for q in queries {
            if let Some(exact) = graph.resolve_exact(q) {
                root_keys.insert(exact.key.clone());
            } else {
                for hit in graph.search(q) {
                    root_keys.insert(hit.key.clone());
                }
            }
        }

        // Track minimum semantic distance from roots (`0` = root, `1` = direct owned/obligation,
        // `2` = peer/flow/transitive).
        let mut entity_distance: BTreeMap<EntityKey, u8> = BTreeMap::new();
        for root in &root_keys {
            record_dist(&mut entity_distance, root, 0);
        }

        // Direct invariants & constraints applicable to roots (queried, preserved by a root, or
        // scoping one).
        let mut direct_invariants: BTreeSet<EntityKey> = BTreeSet::new();
        for root in &root_keys {
            if matches!(root.kind, EntityKind::Invariant | EntityKind::Constraint) {
                direct_invariants.insert(root.clone());
            }
        }

        // 1-hop semantic neighborhood + config dependents. `Forbids` / `ForbidsPer` edges stay
        // out of the expansion: effective forbids come from `graph.forbidden_component_origins()`.
        let mut included: BTreeSet<EntityKey> = root_keys.clone();
        let mut non_uses_first_hop: BTreeSet<EntityKey> = root_keys.clone();
        for root in &root_keys {
            let neighbors = graph
                .outgoing(root)
                .iter()
                .map(|edge| (&edge.rel, &edge.dst))
                .chain(
                    graph
                        .incoming(root)
                        .iter()
                        .map(|edge| (&edge.rel, &edge.src)),
                );
            for (rel, other) in neighbors {
                if matches!(rel, EdgeRel::Forbids | EdgeRel::ForbidsPer) {
                    continue;
                }
                included.insert(other.clone());
                if matches!(other.kind, EntityKind::Invariant | EntityKind::Constraint) {
                    direct_invariants.insert(other.clone());
                    record_dist(&mut entity_distance, other, 1);
                    non_uses_first_hop.insert(other.clone());
                } else if matches!(rel, EdgeRel::Uses | EdgeRel::UsesPart) {
                    record_dist(&mut entity_distance, other, 2);
                } else {
                    non_uses_first_hop.insert(other.clone());
                    record_dist(&mut entity_distance, other, 1);
                }
            }

            if root.kind == EntityKind::Config {
                let dependents = graph.config_dependents_of(root);
                for dep in &dependents {
                    record_dist(&mut entity_distance, dep, 1);
                }
                included.extend(dependents.iter().cloned());
                non_uses_first_hop.extend(dependents);
            }
        }

        let uses_only_peers: BTreeSet<EntityKey> = included
            .iter()
            .filter(|k| !non_uses_first_hop.contains(*k))
            .cloned()
            .collect();
        let mut non_peer_entities: BTreeSet<EntityKey> = non_uses_first_hop;

        // 2nd-hop mandatory invariants, constraints, assumptions, decisions, bounds, and tradeoffs.
        let first_hop: Vec<EntityKey> = included.iter().cloned().collect();
        for key in &first_hop {
            if uses_only_peers.contains(key) {
                continue;
            }
            if matches!(
                key.kind,
                EntityKind::Component
                    | EntityKind::Operation
                    | EntityKind::State
                    | EntityKind::Flow
            ) {
                // Direct obligation if `key` is a root or directly owned by a root component.
                let is_locus = root_keys.contains(key)
                    || graph
                        .owning_component(key)
                        .is_some_and(|owner| root_keys.contains(&owner));
                let hop_dist = if is_locus { 1 } else { 2 };

                for edge in graph.outgoing(key) {
                    if !matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer)
                        && matches!(
                            edge.dst.kind,
                            EntityKind::Invariant | EntityKind::Assumption | EntityKind::Constraint
                        )
                    {
                        if is_locus
                            && matches!(
                                edge.dst.kind,
                                EntityKind::Invariant | EntityKind::Constraint
                            )
                        {
                            direct_invariants.insert(edge.dst.clone());
                        }
                        non_peer_entities.insert(edge.dst.clone());
                        record_dist(&mut entity_distance, &edge.dst, hop_dist);
                        included.insert(edge.dst.clone());
                    }
                }
                for edge in graph.incoming(key) {
                    if !matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer)
                        && matches!(
                            edge.src.kind,
                            EntityKind::Invariant | EntityKind::Decision | EntityKind::Flow
                        )
                    {
                        if is_locus && edge.src.kind == EntityKind::Invariant {
                            direct_invariants.insert(edge.src.clone());
                        }
                        non_peer_entities.insert(edge.src.clone());
                        record_dist(&mut entity_distance, &edge.src, hop_dist);
                        included.insert(edge.src.clone());
                    }
                }
            }
            if matches!(
                key.kind,
                EntityKind::Requirement
                    | EntityKind::Constraint
                    | EntityKind::Invariant
                    | EntityKind::Config
                    | EntityKind::Component
            ) {
                let neighbors = graph
                    .incoming(key)
                    .iter()
                    .map(|edge| &edge.src)
                    .chain(graph.outgoing(key).iter().map(|edge| &edge.dst));
                for other in neighbors {
                    if matches!(other.kind, EntityKind::Measure | EntityKind::Tradeoff) {
                        non_peer_entities.insert(other.clone());
                        record_dist(&mut entity_distance, other, 2);
                        included.insert(other.clone());
                    }
                }
            }
        }

        // Memoize transitive operation closures so each locus op is computed at most once.
        let mut closure_cache: BTreeMap<EntityKey, OpTransitiveClosure> = BTreeMap::new();
        let op_snapshot: Vec<EntityKey> = included
            .iter()
            .filter(|k| k.kind == EntityKind::Operation && !uses_only_peers.contains(*k))
            .cloned()
            .collect();

        for op_key in &op_snapshot {
            let closure = closure_cache
                .entry(op_key.clone())
                .or_insert_with(|| graph.transitive_closure_for_op(op_key));
            for state_key in closure.reads.iter().chain(closure.writes.iter()) {
                let is_local_state = graph
                    .owning_component(state_key)
                    .is_some_and(|owner| root_keys.contains(&owner));
                let state_dist = if is_local_state { 1 } else { 2 };
                included.insert(state_key.clone());
                non_peer_entities.insert(state_key.clone());
                record_dist(&mut entity_distance, state_key, state_dist);
                for edge in graph.incoming(state_key) {
                    if matches!(
                        edge.src.kind,
                        EntityKind::Invariant | EntityKind::Constraint
                    ) {
                        if is_local_state {
                            direct_invariants.insert(edge.src.clone());
                        }
                        included.insert(edge.src.clone());
                        non_peer_entities.insert(edge.src.clone());
                        record_dist(&mut entity_distance, &edge.src, state_dist);
                    }
                }
            }
            for gate in &closure.config_gates {
                let cfg_key: EntityKey = gate.gate.config.clone().into();
                included.insert(cfg_key.clone());
                non_peer_entities.insert(cfg_key.clone());
                record_dist(&mut entity_distance, &cfg_key, 1);
            }
            for callee in closure.called_ops.iter().chain(std::iter::once(op_key)) {
                let is_self_op = callee == op_key;
                let callee_dist = if is_self_op { 1 } else { 2 };
                for edge in graph.outgoing(callee) {
                    if matches!(
                        edge.dst.kind,
                        EntityKind::Invariant | EntityKind::Constraint | EntityKind::Assumption
                    ) {
                        if is_self_op
                            && matches!(
                                edge.dst.kind,
                                EntityKind::Invariant | EntityKind::Constraint
                            )
                        {
                            direct_invariants.insert(edge.dst.clone());
                        }
                        included.insert(edge.dst.clone());
                        non_peer_entities.insert(edge.dst.clone());
                        record_dist(&mut entity_distance, &edge.dst, callee_dist);
                    }
                }
                for edge in graph.incoming(callee) {
                    if matches!(
                        edge.src.kind,
                        EntityKind::Invariant | EntityKind::Constraint
                    ) {
                        if is_self_op {
                            direct_invariants.insert(edge.src.clone());
                        }
                        included.insert(edge.src.clone());
                        non_peer_entities.insert(edge.src.clone());
                        record_dist(&mut entity_distance, &edge.src, callee_dist);
                    }
                }
                for dec in graph.decisions_for(callee) {
                    included.insert(dec.key.clone());
                    non_peer_entities.insert(dec.key.clone());
                    record_dist(&mut entity_distance, &dec.key, callee_dist);
                }
            }
        }

        // Governing decisions, gated configs, invariant assumptions, and tradeoff internals.
        let entity_snapshot: Vec<EntityKey> = included.iter().cloned().collect();
        for key in &entity_snapshot {
            let key_dist = entity_distance.get(key).copied().unwrap_or(2);
            if non_peer_entities.contains(key) {
                for dec in graph.decisions_for(key) {
                    let dec_dist = if root_keys.contains(key) || direct_invariants.contains(key) {
                        1
                    } else {
                        2
                    };
                    included.insert(dec.key.clone());
                    record_dist(&mut entity_distance, &dec.key, dec_dist);
                }
            }
            for gate in graph.entity_config_gates(key) {
                let cfg_key: EntityKey = gate.gate.config.into();
                included.insert(cfg_key.clone());
                record_dist(&mut entity_distance, &cfg_key, key_dist.min(2));
            }
            if key.kind == EntityKind::Invariant {
                for edge in graph.outgoing(key) {
                    if edge.dst.kind == EntityKind::Assumption {
                        included.insert(edge.dst.clone());
                        record_dist(
                            &mut entity_distance,
                            &edge.dst,
                            if direct_invariants.contains(key) {
                                1
                            } else {
                                2
                            },
                        );
                    }
                }
            }
            if key.kind == EntityKind::Tradeoff
                && let Some(trd) = graph.tradeoff(key)
            {
                for v in trd.spec.via {
                    included.insert(v.clone());
                    record_dist(&mut entity_distance, &v, 2);
                }
                for a in trd.spec.assumes {
                    let k: EntityKey = a.into();
                    included.insert(k.clone());
                    record_dist(&mut entity_distance, &k, 2);
                }
                for side in trd.spec.sides {
                    for m in side.measures {
                        let k: EntityKey = m.into();
                        included.insert(k.clone());
                        record_dist(&mut entity_distance, &k, 2);
                    }
                }
            }
        }

        let entities: Vec<Entity> = included
            .iter()
            .filter_map(|k| graph.entities.get(k).cloned())
            .collect();

        let (operation_footprints, config_gates) =
            self.collect_footprints_and_gates(&entities, &mut closure_cache);

        let all_forbidden_origins = graph.forbidden_component_origins();
        let mut entity_bounds = BTreeMap::new();
        let mut measure_bounds = BTreeMap::new();
        let mut tradeoffs = Vec::new();
        let mut component_deps = BTreeMap::new();
        let mut effective_forbids: BTreeMap<EntityKey, Vec<EffectiveForbid>> = BTreeMap::new();
        let mut impl_bindings: BTreeMap<EntityKey, MergedImplBinding> = BTreeMap::new();
        let mut security_bindings: BTreeMap<EntityKey, MergedSecurityBinding> = BTreeMap::new();

        for entity in &entities {
            if let Some(b) = graph.impl_bindings.get(&entity.key) {
                impl_bindings.insert(entity.key.clone(), b.clone());
            }
            if let Some(b) = graph.security_bindings.get(&entity.key) {
                security_bindings.insert(entity.key.clone(), b.clone());
            }
            match entity.key.kind {
                EntityKind::Requirement | EntityKind::Invariant | EntityKind::Constraint => {
                    let bounds = graph.bounds_for_entity(&entity.key);
                    if !bounds.is_empty() {
                        entity_bounds.insert(entity.key.clone(), bounds);
                    }
                }
                EntityKind::Measure => {
                    let bounds = graph.bounds_for_measure(&entity.key);
                    if !bounds.is_empty() {
                        measure_bounds.insert(entity.key.clone(), bounds);
                    }
                }
                EntityKind::Tradeoff => {
                    if let Some(trd) = graph.tradeoff(&entity.key) {
                        tradeoffs.push(trd);
                    }
                }
                EntityKind::Component => {
                    let mut uses: Vec<ComponentUse> = entity
                        .as_component()
                        .map(|c| c.uses.clone())
                        .unwrap_or_default();
                    uses.sort_by(|a, b| a.target.cmp(&b.target));
                    let mut forbids: Vec<ComponentForbid> = entity
                        .as_component()
                        .map(|c| c.forbids.clone())
                        .unwrap_or_default();
                    forbids.sort_by(|a, b| a.target.cmp(&b.target));
                    if !uses.is_empty() || !forbids.is_empty() {
                        component_deps.insert(entity.key.clone(), ComponentDeps { uses, forbids });
                    }

                    // Populate effective (direct + ancestor-inherited) forbids deduplicated by
                    // `(declared_by, declared_target)` so child components never miss parent rules.
                    if let Some(origin_map) = all_forbidden_origins.get(&entity.key) {
                        let mut seen_rules: BTreeSet<(EntityKey, EntityKey)> = BTreeSet::new();
                        let mut eff_list = Vec::new();
                        for origin in origin_map.values() {
                            let declared_target = origin.entry.target.key();
                            if seen_rules
                                .insert((origin.declared_by.clone(), declared_target.clone()))
                            {
                                let declared_by = (origin.declared_by != entity.key)
                                    .then(|| origin.declared_by.clone());
                                eff_list.push(EffectiveForbid {
                                    target: declared_target,
                                    declared_by,
                                    reason: origin.entry.reason.clone(),
                                });
                            }
                        }
                        eff_list.sort();
                        if !eff_list.is_empty() {
                            effective_forbids.insert(entity.key.clone(), eff_list);
                        }
                    }
                }
                _ => {}
            }
        }

        // Retain compact forbidden-effect obligations for any `Flow` whose governed execution path
        // reaches a locus operation (matching `arch/forbidden-effect`), even when the flow entity
        // itself sits at distance 2 or is later shed under token budget pressure.
        let locus_ops: BTreeSet<EntityKey> = included
            .iter()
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
            inner: ael_model::views::ContextEnvelope {
                roots: root_keys.iter().cloned().collect(),
                entities,
                resolved_anchors: Vec::new(),
                unresolved_anchors: Vec::new(),
                snippets: Vec::new(),
                operation_footprints,
                config_gates,
                entity_bounds,
                measure_bounds,
                tradeoffs,
                component_deps,
                effective_forbids,
                impl_bindings,
                security_bindings,
                budget: self.options.budget,
                estimated_tokens: 0,
                truncated: false,
                hard_clamped: false,
                omitted: Vec::new(),
                compile_errors: Vec::new(),
            },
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

fn record_dist(map: &mut BTreeMap<EntityKey, u8>, key: &EntityKey, dist: u8) {
    map.entry(key.clone())
        .and_modify(|d| *d = (*d).min(dist))
        .or_insert(dist);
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
        if let Some(target) = step.target.entity_key() {
            match target.kind {
                EntityKind::Operation => out.push(target),
                EntityKind::Flow => collect_flow_ops(graph, &target, visited_flows, out),
                _ => {}
            }
        }
        if let Some(err_target) = &step.on_error {
            let target = err_target.entity_key();
            match target.kind {
                EntityKind::Operation => out.push(target),
                EntityKind::Flow => collect_flow_ops(graph, &target, visited_flows, out),
                _ => {}
            }
        }
    }
}
