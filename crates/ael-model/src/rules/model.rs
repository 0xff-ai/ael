//! `spec/invalid-dependency` and `spec/schema`: validate `Component.uses`, `Component.forbids`,
//! and component-only `parent`/`owner` targets.

use std::collections::BTreeSet;

use crate::entity::{ComponentSpec, Entity, EntityKey};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check `Component.uses` and `Component.forbids` for duplicate targets, and reject
    /// `Component.parent`, `Operation.owner`, or `State.owner` targeting an `ael.Extern`.
    pub(crate) fn check_component_dependencies(&mut self) {
        for (key, entity) in &self.graph.entities {
            if let Some(owner) = entity.owner() {
                self.reject_external_target(entity, "owner", &owner.key());
            }
            let Some(cmp) = entity.as_component() else {
                continue;
            };
            if let Some(parent) = &cmp.parent {
                self.reject_external_target(entity, "parent", &parent.key());
            }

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

    fn reject_external_target(&mut self, entity: &Entity, field: &str, target: &EntityKey) {
        let is_external = self
            .graph
            .entities
            .get(target)
            .and_then(Entity::as_component)
            .is_some_and(ComponentSpec::is_external);
        if !is_external {
            return;
        }
        let message = format!(
            "`{}` is declared with `ael.Extern`: `{field}` accepts only an `ael.Component`",
            target.id
        );
        if self.diagnostics.iter().any(|d| {
            d.rule == Rule::SpecSchema
                && d.message == message
                && (d.entity.as_ref() == Some(&entity.key)
                    || (d.entity.is_none()
                        && d.loc
                            .as_ref()
                            .zip(entity.loc.as_ref())
                            .is_some_and(|(dloc, eloc)| {
                                dloc.file == eloc.file && dloc.line >= eloc.line
                            })))
        }) {
            return;
        }
        self.emit(Rule::SpecSchema, message, entity);
    }
}
