//! Static model, architecture, and lint rules evaluated over a compiled semantic graph.

mod call;
mod config_gate;
mod data;
mod effect;
mod forbidden;
mod invariant;
mod lint;
mod model;
mod state_access;
pub(crate) mod taint;
mod visibility;
mod work;

use std::collections::BTreeSet;

use crate::diagnostics::Diagnostic;
use crate::entity::{Entity, EntityBody, EntityKey, EntityKind, InvariantSpec, PackId};
use crate::graph::{EdgeRel, Graph};
use crate::rule::Rule;

/// Stateful runner evaluating all static rules over a compiled [`Graph`].
pub(crate) struct RuleRunner<'a> {
    pub(crate) graph: &'a Graph,
    pub(crate) diagnostics: &'a mut Vec<Diagnostic>,
}

impl<'a> RuleRunner<'a> {
    /// Build a [`RuleRunner`] borrowing `graph` and appending diagnostics to `diagnostics`.
    #[must_use]
    pub(crate) fn new(graph: &'a Graph, diagnostics: &'a mut Vec<Diagnostic>) -> Self {
        Self { graph, diagnostics }
    }

    /// Run all static model, architecture, and lint rules against the compiled graph.
    pub(crate) fn run_all(&mut self) {
        self.check_component_dependencies();
        self.check_config_gates();
        self.check_visibility();
        self.check_forbidden_deps();
        self.check_undeclared_calls();
        self.check_state_access();
        if self.graph.enabled_packs.contains(&PackId::Security) {
            self.check_taint();
        }
        if self.graph.enabled_packs.contains(&PackId::Data) {
            self.check_data();
        }
        if self.graph.enabled_packs.contains(&PackId::Work) {
            self.check_work();
        }
        self.check_forbidden_effects();
        self.check_invariant_coverage();
        self.check_lint();
    }

    /// Emit a diagnostic anchored to `entity`.
    pub(crate) fn emit(&mut self, rule: Rule, message: String, entity: &Entity) {
        self.diagnostics.push(
            Diagnostic::new(rule, message)
                .with_entity(entity.key.clone())
                .with_loc(entity.loc.clone()),
        );
    }

    /// Recursively expand reachable `Operation` (and optionally `Component`) targets across
    /// `Flow.steps` and `on_error` recovery handlers in declaration order.
    pub(crate) fn expand_flow_targets_in(
        graph: &Graph,
        flow_key: &EntityKey,
        include_components: bool,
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
                Self::push_flow_target(graph, &target, include_components, visited_flows, out);
            }
            if let Some(err_target) = &step.on_error {
                Self::push_flow_target(
                    graph,
                    &err_target.entity_key(),
                    include_components,
                    visited_flows,
                    out,
                );
            }
        }
    }

    fn push_flow_target(
        graph: &Graph,
        target: &EntityKey,
        include_components: bool,
        visited_flows: &mut BTreeSet<EntityKey>,
        out: &mut Vec<EntityKey>,
    ) {
        match target.kind {
            EntityKind::Operation => {
                if graph.entities.contains_key(target) {
                    out.push(target.clone());
                }
            }
            EntityKind::Component if include_components => {
                if graph.entities.contains_key(target) {
                    out.push(target.clone());
                }
            }
            EntityKind::Flow => {
                Self::expand_flow_targets_in(graph, target, include_components, visited_flows, out);
            }
            _ => {}
        }
    }

    /// True iff `enforcer` lies within the declared `scope` of `inv_key`.
    #[must_use]
    pub(crate) fn enforcer_in_invariant_scope(
        graph: &Graph,
        inv_key: &EntityKey,
        enforcer: &EntityKey,
    ) -> bool {
        graph
            .entities
            .get(inv_key)
            .and_then(Entity::as_invariant)
            .and_then(|inv| InvariantScope::for_invariant(graph, inv))
            .is_some_and(|scope| scope.contains_enforcer(graph, enforcer))
    }
}

/// Precomputed scope membership index for a single `Invariant`, avoiding repeated component
/// subtree collection across multiple enforcers or expanded `Flow` steps.
pub(crate) struct InvariantScope<'a> {
    scope_targets: &'a [EntityKey],
    scoped_component_subtrees: BTreeSet<EntityKey>,
}

impl<'a> InvariantScope<'a> {
    #[must_use]
    pub(crate) fn for_invariant(graph: &Graph, inv: &'a InvariantSpec) -> Option<Self> {
        if inv.scope.is_empty() {
            return None;
        }
        let mut scoped_component_subtrees = BTreeSet::new();
        for target in &inv.scope {
            if target.kind == EntityKind::Component && graph.entities.contains_key(target) {
                scoped_component_subtrees.extend(graph.component_subtree(target));
            }
        }
        Some(Self {
            scope_targets: &inv.scope,
            scoped_component_subtrees,
        })
    }

    /// True iff `enforcer` counts as in scope for `arch/invariant-coverage` and `security/taint`.
    ///
    /// In scope means any of:
    /// - `enforcer` is a scope target, or its owning component lies in a scoped component's
    ///   subtree;
    /// - a component that implements a scoped interface, or whose subtree owns a scoped state,
    ///   config or operation;
    /// - an interface implemented by a component in a scoped subtree, or used by an operation
    ///   that is a scope target, belongs to a scoped subtree, or reads or writes a scoped state;
    /// - an operation that reads or writes a scoped state, or whose interface is scoped;
    /// - a flow with an in-scope operation or component among its expanded steps.
    #[must_use]
    pub(crate) fn contains_enforcer(&self, graph: &Graph, enforcer: &EntityKey) -> bool {
        if self.scope_targets.contains(enforcer) {
            return true;
        }

        if graph
            .owning_component(enforcer)
            .is_some_and(|cmp| self.scoped_component_subtrees.contains(&cmp))
        {
            return true;
        }

        let Some(enforcer_entity) = graph.entities.get(enforcer) else {
            return false;
        };

        match &enforcer_entity.body {
            EntityBody::Component(cmp) => {
                if cmp
                    .implements
                    .iter()
                    .any(|iface| self.scope_targets.contains(&iface.key()))
                {
                    return true;
                }
                let has_owned_scope_target = self.scope_targets.iter().any(|target| {
                    matches!(
                        target.kind,
                        EntityKind::State | EntityKind::Config | EntityKind::Operation
                    )
                });
                if !has_owned_scope_target {
                    return false;
                }
                let enforcer_subtree = graph.component_subtree(enforcer);
                self.scope_targets.iter().any(|target| {
                    matches!(
                        target.kind,
                        EntityKind::State | EntityKind::Config | EntityKind::Operation
                    ) && graph
                        .owning_component(target)
                        .is_some_and(|owner| enforcer_subtree.contains(&owner))
                })
            }
            EntityBody::Interface(_) => {
                if graph.incoming(enforcer).iter().any(|e| {
                    e.rel == EdgeRel::Implements
                        && e.src.kind == EntityKind::Component
                        && self.scoped_component_subtrees.contains(&e.src)
                }) {
                    return true;
                }
                graph.incoming(enforcer).iter().any(|e| {
                    e.rel == EdgeRel::Interface
                        && e.src.kind == EntityKind::Operation
                        && (self.scope_targets.contains(&e.src)
                            || graph
                                .owning_component(&e.src)
                                .is_some_and(|cmp| self.scoped_component_subtrees.contains(&cmp))
                            || graph
                                .entities
                                .get(&e.src)
                                .and_then(Entity::as_operation)
                                .is_some_and(|op| {
                                    op.reads
                                        .iter()
                                        .chain(op.writes.iter())
                                        .any(|st| self.scope_targets.contains(&st.key()))
                                }))
                })
            }
            EntityBody::Operation(op) => {
                op.reads
                    .iter()
                    .chain(op.writes.iter())
                    .any(|st| self.scope_targets.contains(&st.key()))
                    || op
                        .interface
                        .as_ref()
                        .is_some_and(|iface| self.scope_targets.contains(&iface.key()))
            }
            EntityBody::Flow(_) => {
                let mut targets = Vec::new();
                let mut visited_flows = BTreeSet::new();
                RuleRunner::expand_flow_targets_in(
                    graph,
                    enforcer,
                    true,
                    &mut visited_flows,
                    &mut targets,
                );
                targets.iter().any(|t| self.contains_enforcer(graph, t))
            }
            _ => false,
        }
    }
}
