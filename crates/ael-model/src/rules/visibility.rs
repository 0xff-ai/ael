//! `arch/visibility`: enforce `internal` component encapsulation boundaries.

use std::collections::{BTreeMap, BTreeSet};

use crate::entity::{ComponentRef, EntityBody, EntityKey, Visibility};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that entities outside a non-public component's parent subtree do not reference it
    /// or any of its descendant components.
    pub(crate) fn check_visibility(&mut self) {
        let mut allowed_subtrees: BTreeMap<EntityKey, BTreeSet<EntityKey>> = BTreeMap::new();
        for (key, entity) in &self.graph.entities {
            let Some(cmp) = entity.as_component() else {
                continue;
            };
            if cmp.visibility == Visibility::Internal {
                let boundary_root = cmp
                    .parent
                    .as_ref()
                    .map(ComponentRef::key)
                    .filter(|parent| self.graph.entities.contains_key(parent))
                    .unwrap_or_else(|| key.clone());
                let allowed = self.graph.component_subtree(&boundary_root);
                for descendant in self.graph.component_subtree(key) {
                    allowed_subtrees
                        .entry(descendant)
                        .and_modify(|existing| existing.retain(|c| allowed.contains(c)))
                        .or_insert_with(|| allowed.clone());
                }
            }
        }
        if allowed_subtrees.is_empty() {
            return;
        }

        let is_hidden = |caller_cmp: &EntityKey, target_cmp: &EntityKey| -> bool {
            allowed_subtrees
                .get(target_cmp)
                .is_some_and(|allowed| !allowed.contains(caller_cmp))
        };

        for (key, entity) in &self.graph.entities {
            match &entity.body {
                EntityBody::Component(cmp) => {
                    for entry in &cmp.uses {
                        let target = entry.target.key();
                        if is_hidden(key, &target) {
                            self.emit(
                                Rule::ArchVisibility,
                                format!(
                                    "{key} uses non-public component {target} outside its visibility subtree"
                                ),
                                entity,
                            );
                        }
                        for part in &entry.parts {
                            let part_key = part.key();
                            if let Some(target_cmp) = self.graph.owning_component(&part_key)
                                && target_cmp != target
                                && is_hidden(key, &target_cmp)
                            {
                                self.emit(
                                    Rule::ArchVisibility,
                                    format!(
                                        "{key} uses part {part_key} (owned by non-public {target_cmp}) outside its visibility subtree"
                                    ),
                                    entity,
                                );
                            }
                        }
                    }
                }
                EntityBody::Operation(op) => {
                    let Some(caller_cmp) = self.graph.owning_component(key) else {
                        continue;
                    };
                    let refs = op
                        .calls
                        .iter()
                        .map(|r| ("calls", r.key()))
                        .chain(op.reads.iter().map(|r| ("reads", r.key())))
                        .chain(op.writes.iter().map(|r| ("writes", r.key())));
                    for (rel, dst) in refs {
                        let Some(target_cmp) = self.graph.owning_component(&dst) else {
                            continue;
                        };
                        if is_hidden(&caller_cmp, &target_cmp) {
                            self.emit(
                                Rule::ArchVisibility,
                                format!(
                                    "{key} (owned by {caller_cmp}) references {dst} (owned by non-public {target_cmp}) via `{rel}`"
                                ),
                                entity,
                            );
                        }
                    }
                }
                EntityBody::State(st) => {
                    let Some(caller_cmp) = self.graph.owning_component(key) else {
                        continue;
                    };
                    if let Some(derived_ref) = &st.derived_from {
                        let dst = derived_ref.key();
                        if let Some(target_cmp) = self.graph.owning_component(&dst)
                            && is_hidden(&caller_cmp, &target_cmp)
                        {
                            self.emit(
                                Rule::ArchVisibility,
                                format!(
                                    "{key} (owned by {caller_cmp}) derives from {dst} (owned by non-public {target_cmp})"
                                ),
                                entity,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
