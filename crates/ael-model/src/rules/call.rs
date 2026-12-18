//! `arch/undeclared-call`: require `Component.uses` for every cross-component `Operation.calls`.

use std::collections::BTreeSet;

use crate::entity::{Entity, EntityKey};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that every cross-component operation call has a matching `Component.uses` edge.
    pub(crate) fn check_undeclared_calls(&mut self) {
        for (key, entity) in &self.graph.entities {
            let Some(op) = entity.as_operation() else {
                continue;
            };
            let Some(cmp_src) = self.graph.owning_component(key) else {
                continue;
            };
            let uses: BTreeSet<EntityKey> = self
                .graph
                .entities
                .get(&cmp_src)
                .and_then(Entity::as_component)
                .map(|c| {
                    c.uses
                        .iter()
                        .map(super::super::entity::ComponentUse::key)
                        .collect()
                })
                .unwrap_or_default();

            for callee_ref in &op.calls {
                let callee = callee_ref.key();
                let Some(cmp_dst) = self.graph.owning_component(&callee) else {
                    continue;
                };
                if cmp_src != cmp_dst && !uses.contains(&cmp_dst) {
                    self.emit(
                        Rule::ArchUndeclaredCall,
                        format!(
                            "{key} ({cmp_src}) calls {callee} ({cmp_dst}) without `{cmp_src}.uses` edge to {cmp_dst}"
                        ),
                        entity,
                    );
                }
            }
        }
    }
}
