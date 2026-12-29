//! `arch/state-access`: enforce `State.access` boundaries on foreign component reads and writes.

use crate::entity::{Entity, StateAccess};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that foreign operations respect `State.access`
    /// (`owner_only`, `shared_read`, `shared_write`).
    pub(crate) fn check_state_access(&mut self) {
        for (key, entity) in &self.graph.entities {
            let Some(op) = entity.as_operation() else {
                continue;
            };
            let Some(cmp_op) = self.graph.owning_component(key) else {
                continue;
            };

            let accesses = op
                .reads
                .iter()
                .map(|r| ("reads", false, r.key()))
                .chain(op.writes.iter().map(|r| ("writes", true, r.key())));

            for (rel, is_write, st_key) in accesses {
                let Some(st) = self.graph.entities.get(&st_key).and_then(Entity::as_state) else {
                    continue;
                };
                let Some(cmp_owner) = self.graph.owning_component(&st_key) else {
                    continue;
                };
                if cmp_op == cmp_owner {
                    continue;
                }
                let violates = if is_write {
                    matches!(st.access, StateAccess::OwnerOnly | StateAccess::SharedRead)
                } else {
                    st.access == StateAccess::OwnerOnly
                };
                if violates {
                    self.emit(
                        Rule::ArchStateAccess,
                        format!(
                            "{key} ({cmp_op}) `{rel}` foreign state {st_key} (owned by {cmp_owner}, access = `{}`)",
                            st.access
                        ),
                        entity,
                    );
                }
            }
        }
    }
}
