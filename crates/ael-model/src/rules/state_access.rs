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

            for (rel, targets, allowed) in [
                (
                    "reads",
                    &op.reads,
                    &[StateAccess::SharedRead, StateAccess::SharedWrite][..],
                ),
                ("writes", &op.writes, &[StateAccess::SharedWrite][..]),
            ] {
                for st_ref in targets {
                    let st_key = st_ref.key();
                    let Some(st) = self.graph.entities.get(&st_key).and_then(Entity::as_state)
                    else {
                        continue;
                    };
                    let Some(cmp_owner) = self.graph.owning_component(&st_key) else {
                        continue;
                    };
                    if cmp_op != cmp_owner && !allowed.contains(&st.access) {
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
}
