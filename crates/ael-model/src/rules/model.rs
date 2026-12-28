//! `spec/invalid-dependency`: validate `Component.uses` and `Component.forbids` integrity.

use std::collections::BTreeSet;

use crate::entity::{Entity, EntityKey};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check `Component.uses` and `Component.forbids` for duplicate targets, unimplemented
    /// `Use.via` interfaces, and `Use.parts` outside the target component's subtree.
    pub(crate) fn check_component_dependencies(&mut self) {
        for (key, entity) in &self.graph.entities {
            let Some(cmp) = entity.as_component() else {
                continue;
            };

            let mut seen_uses: BTreeSet<EntityKey> = BTreeSet::new();
            for entry in &cmp.uses {
                let target = entry.target.key();
                if !seen_uses.insert(target.clone()) {
                    self.emit(
                        Rule::SpecInvalidDependency,
                        format!(
                            "{key} declares duplicate `uses` entries targeting {target}; merge annotations into a single `ael.Use` entry"
                        ),
                        entity,
                    );
                }

                if (entry.via.is_empty() && entry.parts.is_empty())
                    || !self.graph.entities.contains_key(&target)
                {
                    continue;
                }

                let target_subtree = self.graph.component_subtree(&target);

                for iface_ref in &entry.via {
                    let iface_key = iface_ref.key();
                    if !self.graph.entities.contains_key(&iface_key) {
                        continue;
                    }
                    let implemented = target_subtree.iter().any(|cmp_key| {
                        self.graph
                            .entities
                            .get(cmp_key)
                            .and_then(Entity::as_component)
                            .is_some_and(|c| c.implements.iter().any(|r| r.key() == iface_key))
                    });
                    if !implemented {
                        self.emit(
                            Rule::SpecInvalidDependency,
                            format!(
                                "{key} uses {target} via {iface_key}, which is not implemented by {target} or its descendant subtree"
                            ),
                            entity,
                        );
                    }
                }

                for part in &entry.parts {
                    let part_key = part.key();
                    if !self.graph.entities.contains_key(&part_key) {
                        continue;
                    }
                    let owned_by_target = self
                        .graph
                        .owning_component(&part_key)
                        .is_some_and(|owner| target_subtree.contains(&owner));
                    if !owned_by_target {
                        self.emit(
                            Rule::SpecInvalidDependency,
                            format!(
                                "{key} uses {target} with part {part_key}, which is not owned by {target} or its descendant subtree"
                            ),
                            entity,
                        );
                    }
                }
            }

            let mut seen_forbids: BTreeSet<EntityKey> = BTreeSet::new();
            for entry in &cmp.forbids {
                let target = entry.target.key();
                if !seen_forbids.insert(target.clone()) {
                    self.emit(
                        Rule::SpecInvalidDependency,
                        format!(
                            "{key} declares duplicate `forbids` entries targeting {target}; keep one `ref.component(...)` with both `per` and `reason` if needed"
                        ),
                        entity,
                    );
                }
            }
        }
    }
}
