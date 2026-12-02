//! `arch/forbidden-effect`: ensure `effects.forbids` on both `Flow` and `Operation` is respected
//! transitively across `Operation.calls`, `Flow.steps`, nested `Flow`s, and `on_error` handlers.

use std::collections::{BTreeMap, BTreeSet};

use crate::entity::{Effect, Entity, EntityBody, EntityKey};
use crate::graph::OpTransitiveClosure;
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that no `Operation` or `Flow` transitively executes an effect listed in its `effects.forbids`.
    pub(crate) fn check_forbidden_effects(&mut self) {
        let mut closure_cache: BTreeMap<EntityKey, OpTransitiveClosure> = BTreeMap::new();

        for (key, entity) in &self.graph.entities {
            match &entity.body {
                EntityBody::Operation(op) => {
                    if op.effects.forbids.is_empty() {
                        continue;
                    }
                    let closure = closure_cache
                        .entry(key.clone())
                        .or_insert_with(|| self.graph.transitive_closure_for_op(key));
                    let mut violations: Vec<String> = Vec::new();

                    // Check direct overlap (defensive, e.g. if constructed directly in Rust).
                    Self::push_effect_violation(
                        key,
                        &op.effects.has,
                        &op.effects.forbids,
                        &mut violations,
                    );

                    for callee in &closure.called_ops {
                        if let Some(callee_op) = self
                            .graph
                            .entities
                            .get(callee)
                            .and_then(Entity::as_operation)
                        {
                            Self::push_effect_violation(
                                callee,
                                &callee_op.effects.has,
                                &op.effects.forbids,
                                &mut violations,
                            );
                        }
                    }
                    self.emit_forbidden_effect_diag(key, entity, &op.effects.forbids, violations);
                }
                EntityBody::Flow(flow) => {
                    if flow.effects.forbids.is_empty() {
                        continue;
                    }

                    let mut ops = Vec::new();
                    let mut visited_flows = BTreeSet::new();
                    Self::expand_flow_targets_in(
                        self.graph,
                        key,
                        false,
                        &mut visited_flows,
                        &mut ops,
                    );

                    let mut violations: Vec<String> = Vec::new();

                    // Check direct or nested flow `effects.has`.
                    for flow_key in &visited_flows {
                        if let Some(sub_flow) =
                            self.graph.entities.get(flow_key).and_then(Entity::as_flow)
                        {
                            Self::push_effect_violation(
                                flow_key,
                                &sub_flow.effects.has,
                                &flow.effects.forbids,
                                &mut violations,
                            );
                        }
                    }

                    // Check all reachable operations (including their transitive `calls` closure).
                    for op_key in ops {
                        let closure = closure_cache
                            .entry(op_key.clone())
                            .or_insert_with(|| self.graph.transitive_closure_for_op(&op_key));
                        Self::push_effect_violation(
                            &op_key,
                            &closure.effects,
                            &flow.effects.forbids,
                            &mut violations,
                        );
                    }

                    self.emit_forbidden_effect_diag(key, entity, &flow.effects.forbids, violations);
                }
                _ => {}
            }
        }
    }

    fn push_effect_violation(
        source: &EntityKey,
        effects: &BTreeSet<Effect>,
        forbids: &BTreeSet<Effect>,
        violations: &mut Vec<String>,
    ) {
        let mut bad_effects: Vec<&str> = effects
            .iter()
            .filter(|eff| forbids.contains(eff))
            .map(AsRef::as_ref)
            .collect();
        bad_effects.sort_unstable();
        if !bad_effects.is_empty() {
            violations.push(format!("{source} ({})", bad_effects.join(", ")));
        }
    }

    fn emit_forbidden_effect_diag(
        &mut self,
        key: &EntityKey,
        entity: &Entity,
        forbids: &BTreeSet<Effect>,
        mut violations: Vec<String>,
    ) {
        violations.sort();
        violations.dedup();
        if violations.is_empty() {
            return;
        }
        let mut forbidden_list: Vec<&str> = forbids.iter().map(AsRef::as_ref).collect();
        forbidden_list.sort_unstable();
        self.emit(
            Rule::ArchForbiddenEffect,
            format!(
                "{key} forbids effect(s) [{}] but executes forbidden effect(s) via {}",
                forbidden_list.join(", "),
                violations.join(", ")
            ),
            entity,
        );
    }
}
