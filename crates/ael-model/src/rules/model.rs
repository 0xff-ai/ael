//! `spec/invalid-dependency`: validate `Component.uses` and `Component.forbids` integrity.

use std::collections::BTreeSet;

use crate::entity::EntityKey;
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check `Component.uses` and `Component.forbids` for duplicate targets.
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
                            "{key} declares duplicate `uses` entries targeting {target}; keep one `ref.{}(...)`",
                            self.graph.ref_constructor(&target)
                        ),
                        entity,
                    );
                }
            }

            let mut seen_forbids: BTreeSet<EntityKey> = BTreeSet::new();
            for entry in &cmp.forbids {
                let target = entry.target.key();
                if !seen_forbids.insert(target.clone()) {
                    self.emit(
                        Rule::SpecInvalidDependency,
                        format!(
                            "{key} declares duplicate `forbids` entries targeting {target}; keep one `ref.{}(...)` with both `per` and `reason` if needed",
                            self.graph.ref_constructor(&target)
                        ),
                        entity,
                    );
                }
            }
        }
    }
}
