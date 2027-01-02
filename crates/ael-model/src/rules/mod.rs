//! Static model, architecture, and lint rules evaluated over a compiled semantic graph.

mod call;
mod forbidden;
mod invariant;
mod lint;
mod model;
mod state_access;
pub(crate) mod taint;
mod transition;

use std::collections::BTreeSet;

use crate::diagnostics::Diagnostic;
use crate::entity::{Entity, EntityBody, EntityKey, EntityKind, InvariantSpec, PackId, SubjectRef};
use crate::graph::{EdgeRel, Graph};
use crate::rule::Rule;

/// Depth-first expansion of flow steps and their recovery handlers.
#[derive(Debug, Default)]
struct FlowTraversal {
    /// Each referenced flow is visited once, including the root and unresolved flows.
    visited_flows: BTreeSet<EntityKey>,
    /// Operation and component references in declaration order, including repeats and unresolved targets.
    targets: Vec<EntityKey>,
}

impl FlowTraversal {
    fn from_flow(graph: &Graph, root: &EntityKey) -> Self {
        let mut traversal = Self::default();
        traversal.visit(graph, root);
        traversal
    }

    fn visit(&mut self, graph: &Graph, flow_key: &EntityKey) {
        if !self.visited_flows.insert(flow_key.clone()) {
            return;
        }
        let Some(flow) = graph.entities.get(flow_key).and_then(Entity::as_flow) else {
            return;
        };
        for step in &flow.steps {
            for target in [
                step.run.as_ref().map(super::entity::StepTarget::key),
                step.on_error
                    .as_ref()
                    .map(super::entity::OnErrorTarget::entity_key),
            ]
            .into_iter()
            .flatten()
            {
                match target.kind {
                    EntityKind::Operation | EntityKind::Extern => {
                        self.targets.push(target);
                    }
                    EntityKind::Flow => self.visit(graph, &target),
                    _ => {}
                }
            }
        }
    }
}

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
        self.check_forbidden_deps();
        self.check_undeclared_calls();
        self.check_state_access();
        self.check_undeclared_writes();
        if self.graph.enabled_packs.contains(&PackId::Security) {
            self.check_taint();
        }
        self.check_invariant_coverage();
        self.check_lint();
    }

    /// Emit a diagnostic anchored to `entity` and return a mutable handle for optional metadata.
    pub(crate) fn emit(&mut self, rule: Rule, message: String, entity: &Entity) -> &mut Diagnostic {
        self.diagnostics.push(
            Diagnostic::new(rule, message)
                .with_entity(entity.key.clone())
                .with_loc(entity.loc.clone()),
        );
        self.diagnostics.last_mut().expect("just pushed diagnostic")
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
    scope_targets: &'a [SubjectRef],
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
            if let SubjectRef::Component(cmp) = target {
                let key = cmp.key();
                if graph.entities.contains_key(&key) {
                    scoped_component_subtrees.extend(graph.component_subtree(&key));
                }
            }
        }
        Some(Self {
            scope_targets: &inv.scope,
            scoped_component_subtrees,
        })
    }

    fn contains_target(&self, key: &EntityKey) -> bool {
        self.scope_targets.iter().any(|target| target == key)
    }

    /// True iff `enforcer` counts as in scope for `arch/invariant-coverage` and `security/taint`.
    ///
    /// In scope means any of:
    /// - `enforcer` is a scope target, or its owning component lies in a scoped component's
    ///   subtree;
    /// - a component that implements a scoped interface, or whose subtree owns a scoped state
    ///   or operation;
    /// - an interface implemented by a component in a scoped subtree, or exposing an operation
    ///   that is a scope target, belongs to a scoped subtree, or reads or writes a scoped state;
    /// - an operation that reads or writes a scoped state, or is exposed on a scoped interface;
    /// - a flow with an in-scope operation or extern among its expanded steps.
    #[must_use]
    pub(crate) fn contains_enforcer(&self, graph: &Graph, enforcer: &EntityKey) -> bool {
        if self.contains_target(enforcer) {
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
                    .any(|iface| self.contains_target(&iface.key()))
                {
                    return true;
                }
                let has_owned_scope_target = self.scope_targets.iter().any(|target| {
                    matches!(target, SubjectRef::State(_) | SubjectRef::Operation(_))
                });
                if !has_owned_scope_target {
                    return false;
                }
                let enforcer_subtree = graph.component_subtree(enforcer);
                self.scope_targets.iter().any(|target| {
                    matches!(target, SubjectRef::State(_) | SubjectRef::Operation(_))
                        && graph
                            .owning_component(&target.key())
                            .is_some_and(|owner| enforcer_subtree.contains(&owner))
                })
            }
            EntityBody::Interface(_) => {
                if graph.incoming(enforcer).iter().any(|e| {
                    e.rel == EdgeRel::Implements
                        && ((e.src.kind == EntityKind::Component
                            && self.scoped_component_subtrees.contains(&e.src))
                            || self.contains_target(&e.src))
                }) {
                    return true;
                }
                graph.incoming(enforcer).iter().any(|e| {
                    e.rel == EdgeRel::ExposedOn
                        && e.src.kind == EntityKind::Operation
                        && (self.contains_target(&e.src)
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
                                        .any(|st| self.contains_target(&st.key()))
                                }))
                })
            }
            EntityBody::Operation(op) => {
                op.reads
                    .iter()
                    .chain(op.writes.iter())
                    .any(|st| self.contains_target(&st.key()))
                    || op
                        .exposed_on
                        .as_ref()
                        .is_some_and(|iface| self.contains_target(&iface.key()))
            }
            EntityBody::Flow(_) => FlowTraversal::from_flow(graph, enforcer)
                .targets
                .iter()
                .filter(|target| graph.entities.contains_key(*target))
                .any(|target| self.contains_enforcer(graph, target)),
            _ => false,
        }
    }
}
