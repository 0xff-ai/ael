//! `spec/invalid-dependency` and `spec/schema`: validate `Component.uses`, `Component.forbids`,
//! component-only `parent`/`owner` targets, and external-only `Flow.triggered_by` components.

use std::collections::BTreeSet;

use crate::entity::{Entity, EntityKey, TriggerSource};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check `Component.uses` and `Component.forbids` for duplicate targets, reject `ael.Extern`
    /// as `Component.parent`, `Operation.owner`, or `State.owner`, and reject internal
    /// `ael.Component` entries in `Flow.triggered_by`.
    pub(crate) fn check_component_dependencies(&mut self) {
        for (key, entity) in &self.graph.entities {
            if let Some(owner) = entity.owner() {
                self.check_component_kind(entity, "owner", &owner.key(), false);
            }
            if let Some(flow) = entity.as_flow() {
                for trigger in &flow.triggered_by {
                    if let TriggerSource::Component(cmp) = &trigger.source {
                        self.check_component_kind(entity, "triggered_by", &cmp.key(), true);
                    }
                }
            }
            let Some(cmp) = entity.as_component() else {
                continue;
            };
            if let Some(parent) = &cmp.parent {
                self.check_component_kind(entity, "parent", &parent.key(), false);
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

    fn check_component_kind(
        &mut self,
        entity: &Entity,
        field: &str,
        target: &EntityKey,
        expect_external: bool,
    ) {
        let Some(cmp) = self
            .graph
            .entities
            .get(target)
            .and_then(Entity::as_component)
        else {
            return;
        };
        if cmp.is_external() == expect_external {
            return;
        }
        let message = if expect_external {
            format!(
                "`{}` is declared with `ael.Component`: `{field}` accepts only an `ael.Operation`, `ael.State`, or `ael.Extern`",
                target.id
            )
        } else {
            format!(
                "`{}` is declared with `ael.Extern`: `{field}` accepts only an `ael.Component`",
                target.id
            )
        };
        if !self.diagnostics.iter().any(|d| {
            d.rule == Rule::SpecSchema
                && d.message == message
                && d.entity.as_ref() == Some(&entity.key)
        }) {
            self.emit(Rule::SpecSchema, message, entity);
        }
    }
}
