//! Context projection and wire DTOs shared between `ael-engine` and `ael-wasm`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::entity::{
    ComponentForbid, ComponentUse, Effect, Entity, EntityKey, MergedImplBinding,
    MergedSecurityBinding,
};
use crate::graph::{ConfigGateSpec, ParsedBound, ParsedTradeoff};
use crate::{EdgeRel, EntityKind, ForbiddenOrigin, Graph, OpTransitiveClosure};

/// Which entities to return around the requested roots.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, strum::EnumString)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum ContextScope {
    /// The complete semantic neighborhood, including transitive operation dependencies.
    #[default]
    Full,
    /// Roots, their direct invariants and constraints, and decisions governing the roots.
    Essential,
}

/// Shared by native context construction and the offline Workbench snapshot.
pub struct ContextNeighborhood {
    pub direct_invariants: BTreeSet<EntityKey>,
    pub entity_distance: BTreeMap<EntityKey, u8>,
    pub closures: BTreeMap<EntityKey, OpTransitiveClosure>,
    roots: BTreeSet<EntityKey>,
    included: BTreeSet<EntityKey>,
    essential: BTreeSet<EntityKey>,
}

impl ContextNeighborhood {
    /// Project the selected graph context, consuming cached closures for included operations.
    /// Every included operation has a footprint. Transitive sets include direct dependencies.
    /// Callers may normalize source locations when copying entities into the envelope.
    pub fn project(
        &mut self,
        graph: &Graph,
        forbidden_origins: &ForbiddenOrigins,
        scope: ContextScope,
        copy_entity: impl Fn(&Entity) -> Entity,
    ) -> ContextEnvelope {
        let entities = self
            .keys(scope)
            .filter_map(|key| graph.entities.get(key))
            .map(copy_entity)
            .collect();
        let mut envelope = ContextEnvelope::from_entities(
            graph,
            forbidden_origins,
            self.roots.iter().cloned().collect(),
            entities,
            scope,
        );
        for entity in &envelope.entities {
            let mut gates = graph.entity_config_gates(&entity.key);
            if entity.key.kind == EntityKind::Operation {
                let calls: BTreeSet<EntityKey> = graph
                    .outgoing(&entity.key)
                    .iter()
                    .filter(|e| e.rel == EdgeRel::Calls && e.dst.kind == EntityKind::Operation)
                    .map(|e| e.dst.clone())
                    .collect();
                let closure = self
                    .closures
                    .remove(&entity.key)
                    .unwrap_or_else(|| graph.transitive_closure_for_op(&entity.key));
                gates.extend(closure.config_gates.iter().cloned());
                gates.sort();
                gates.dedup();
                envelope.operation_footprints.push(OperationFootprint {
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
                envelope.config_gates.push(EntityConfigGate {
                    entity: entity.key.clone(),
                    gates,
                });
            }
        }

        envelope
    }

    /// Roots precede all other entities in both projections.
    pub fn keys(&self, scope: ContextScope) -> impl Iterator<Item = &EntityKey> {
        let keys = match scope {
            ContextScope::Full => &self.included,
            ContextScope::Essential => &self.essential,
        };
        self.roots.iter().chain(keys.difference(&self.roots))
    }

    pub fn new(graph: &Graph, root_keys: BTreeSet<EntityKey>) -> Self {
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
        let mut non_peer_entities: BTreeSet<EntityKey> = root_keys.clone();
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
                    non_peer_entities.insert(other.clone());
                } else if matches!(rel, EdgeRel::Uses | EdgeRel::UsesPart) {
                    record_dist(&mut entity_distance, other, 2);
                } else {
                    non_peer_entities.insert(other.clone());
                    record_dist(&mut entity_distance, other, 1);
                }
            }

            if root.kind == EntityKind::Config {
                let dependents = graph.config_dependents_of(root);
                for dep in &dependents {
                    record_dist(&mut entity_distance, dep, 1);
                }
                included.extend(dependents.iter().cloned());
                non_peer_entities.extend(dependents);
            }
        }

        // Peer components reached only through uses do not contribute their internals.
        let first_hop: Vec<_> = non_peer_entities.iter().cloned().collect();
        for key in &first_hop {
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

                let mut include = |other: &EntityKey| {
                    if is_locus
                        && matches!(other.kind, EntityKind::Invariant | EntityKind::Constraint)
                    {
                        direct_invariants.insert(other.clone());
                    }
                    non_peer_entities.insert(other.clone());
                    record_dist(&mut entity_distance, other, hop_dist);
                    included.insert(other.clone());
                };

                for edge in graph.outgoing(key) {
                    if !matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer)
                        && matches!(
                            edge.dst.kind,
                            EntityKind::Invariant | EntityKind::Assumption | EntityKind::Constraint
                        )
                    {
                        include(&edge.dst);
                    }
                }
                for edge in graph.incoming(key) {
                    if !matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer)
                        && matches!(
                            edge.src.kind,
                            EntityKind::Invariant
                                | EntityKind::Constraint
                                | EntityKind::Decision
                                | EntityKind::Flow
                        )
                    {
                        include(&edge.src);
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
        for op_key in first_hop
            .iter()
            .filter(|key| key.kind == EntityKind::Operation)
        {
            let closure = graph.transitive_closure_for_op(op_key);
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
            closure_cache.insert(op_key.clone(), closure);
        }

        // Governing decisions, gated configs, invariant assumptions, and tradeoff internals.
        let mut essential = direct_invariants.clone();
        let entity_snapshot: Vec<EntityKey> = included.iter().cloned().collect();
        for key in &entity_snapshot {
            let key_dist = entity_distance.get(key).copied().unwrap_or(2);
            if non_peer_entities.contains(key) {
                for dec in graph.decisions_for(key) {
                    if root_keys.contains(key) {
                        essential.insert(dec.key.clone());
                    }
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

        essential.retain(|key| graph.entities.contains_key(key));
        Self {
            roots: root_keys,
            included,
            essential,
            direct_invariants,
            entity_distance,
            closures: closure_cache,
        }
    }
}

fn record_dist(map: &mut BTreeMap<EntityKey, u8>, key: &EntityKey, dist: u8) {
    map.entry(key.clone())
        .and_modify(|d| *d = (*d).min(dist))
        .or_insert(dist);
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_gates: Vec<ConfigGateSpec>,
}

/// Active `when` config gates associated with an entity in a [`ContextEnvelope`].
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

/// What `.ael/ael.pins` records for a [`ResolvedAnchor`]: a signature, a verifier, or a label.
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
pub enum AnchorPinKind {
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
    pub pinned: Option<AnchorPinKind>,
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
    #[serde(default, skip_serializing_if = "crate::entity::is_false")]
    pub allow_explicit_type_only_imports: bool,
    pub target: EntityKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub declared_by: Option<EntityKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub reason: Option<String>,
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
    pub scope: ContextScope,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compile_errors: Vec<String>,
}

/// Effective forbid origins can be resolved once and reused across a workspace snapshot.
pub type ForbiddenOrigins = BTreeMap<EntityKey, BTreeMap<EntityKey, ForbiddenOrigin>>;

impl ContextEnvelope {
    /// Project graph metadata for the selected entities. Callers supply their own
    /// operation footprints, config gates, and source information.
    pub fn from_entities(
        graph: &Graph,
        forbidden_origins: &ForbiddenOrigins,
        roots: Vec<EntityKey>,
        entities: Vec<Entity>,
        scope: ContextScope,
    ) -> Self {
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
                    let component = entity.as_component().expect("component body");
                    let mut uses = component.uses.clone();
                    uses.sort_by(|a, b| a.target.cmp(&b.target));
                    let mut forbids = component.forbids.clone();
                    forbids.sort_by(|a, b| a.target.cmp(&b.target));
                    if !uses.is_empty() || !forbids.is_empty() {
                        component_deps.insert(entity.key.clone(), ComponentDeps { uses, forbids });
                    }

                    // Populate effective (direct + ancestor-inherited) forbids deduplicated by
                    // `(declared_by, declared_target)` so child components never miss parent rules.
                    if let Some(origin_map) = forbidden_origins.get(&entity.key) {
                        let mut seen_rules = BTreeSet::new();
                        let mut eff_list = Vec::new();
                        for origin in origin_map.values() {
                            let declared_target = origin.entry.target.key();
                            if seen_rules.insert((&origin.declared_by, declared_target.clone())) {
                                let declared_by = (origin.declared_by != entity.key)
                                    .then(|| origin.declared_by.clone());
                                eff_list.push(EffectiveForbid {
                                    allow_explicit_type_only_imports: origin
                                        .entry
                                        .allow_explicit_type_only_imports,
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

        Self {
            roots,
            entities,
            scope,
            entity_bounds,
            measure_bounds,
            tradeoffs,
            component_deps,
            effective_forbids,
            impl_bindings,
            security_bindings,
            operation_footprints: Vec::new(),
            config_gates: Vec::new(),
            resolved_anchors: Vec::new(),
            unresolved_anchors: Vec::new(),
            snippets: Vec::new(),
            compile_errors: Vec::new(),
        }
    }
}

/// An entity context paired with the Markdown `ael inspect` prints for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RenderedContext {
    pub envelope: ContextEnvelope,
    pub markdown: String,
}
