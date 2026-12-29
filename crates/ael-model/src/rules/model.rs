//! `spec/invalid-dependency` and `spec/schema`: validate `Component.uses`, `Component.forbids`,
//! component-only `parent`/`owner` targets, and external-only `Flow.triggered_by` components.

use std::collections::BTreeSet;

use crate::entity::{ComponentSpec, Entity, EntityKey, TriggerSource};
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check `Component.uses` and `Component.forbids` for duplicate targets, reject `ael.Extern`
    /// as `Component.parent`, `Operation.owner`, or `State.owner`, and reject internal
    /// `ael.Component` entries in `Flow.triggered_by`.
    pub(crate) fn check_component_dependencies(&mut self) {
        for (key, entity) in &self.graph.entities {
            if let Some(owner) = entity.owner() {
                self.reject_external_target(entity, "owner", &owner.key());
            }
            if let Some(flow) = entity.as_flow() {
                for trigger in &flow.triggered_by {
                    if let TriggerSource::Component(cmp) = &trigger.source {
                        self.reject_internal_trigger_component(entity, &cmp.key());
                    }
                }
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
        self.emit_schema_once(entity, message);
    }

    fn reject_internal_trigger_component(&mut self, entity: &Entity, target: &EntityKey) {
        let is_internal = self
            .graph
            .entities
            .get(target)
            .and_then(Entity::as_component)
            .is_some_and(|cmp| !cmp.is_external());
        if !is_internal {
            return;
        }
        let message = format!(
            "`{}` is declared with `ael.Component`: `triggered_by` accepts only an `ael.Operation`, `ael.State`, or `ael.Extern`",
            target.id
        );
        self.emit_schema_once(entity, message);
    }

    fn emit_schema_once(&mut self, entity: &Entity, message: String) {
        if self.diagnostics.iter().any(|d| {
            d.rule == Rule::SpecSchema
                && d.message == message
                && d.entity.as_ref() == Some(&entity.key)
        }) {
            return;
        }
        self.emit(Rule::SpecSchema, message, entity);
    }
}
