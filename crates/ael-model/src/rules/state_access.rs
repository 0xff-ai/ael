//! `arch/state-access`: enforce `State.access` boundaries on foreign component reads and writes.

use crate::entity::{Entity, EntityBody, StateAccess, UsePart};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that foreign operations and `Component.uses.parts` respect `State.access`
    /// (`owner_only`, `shared_read`, `shared_write`).
    pub(crate) fn check_state_access(&mut self) {
        for (key, entity) in &self.graph.entities {
            match &entity.body {
                EntityBody::Operation(op) => {
                    let Some(cmp_op) = self.graph.owning_component(key) else {
                        continue;
                    };

                    let accesses = op
                        .reads
                        .iter()
                        .map(|r| ("reads", false, r.key()))
                        .chain(op.writes.iter().map(|r| ("writes", true, r.key())));

                    for (rel, is_write, st_key) in accesses {
                        let Some(st) = self.graph.entities.get(&st_key).and_then(Entity::as_state)
                        else {
                            continue;
                        };
                        let Some(cmp_owner) = self.graph.owning_component(&st_key) else {
                            continue;
                        };
                        if self.graph.component_ancestors(&cmp_op).contains(&cmp_owner) {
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
                EntityBody::Component(cmp) => {
                    for entry in &cmp.uses {
                        for part in &entry.parts {
                            let UsePart::State(st_ref) = part else {
                                continue;
                            };
                            let st_key = st_ref.key();
                            let Some(st) =
                                self.graph.entities.get(&st_key).and_then(Entity::as_state)
                            else {
                                continue;
                            };
                            let Some(cmp_owner) = self.graph.owning_component(&st_key) else {
                                continue;
                            };
                            if !self.graph.component_ancestors(key).contains(&cmp_owner)
                                && st.access == StateAccess::OwnerOnly
                            {
                                self.emit(
                                    Rule::ArchStateAccess,
                                    format!(
                                        "{key} references foreign state {st_key} in `uses` parts (owned by {cmp_owner}, access = `{}`)",
                                        st.access
                                    ),
                                    entity,
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
