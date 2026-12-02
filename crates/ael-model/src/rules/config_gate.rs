//! `model/config-gate`: validate `when` config gate `any_of` against declared `Config.values`.

use std::collections::BTreeSet;

use crate::entity::Entity;
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that every `ConfigGate.any_of` entry exists in the target `Config.values`
    /// whenever the target `Config` declares a non-empty `values` list.
    pub(crate) fn check_config_gates(&mut self) {
        for (key, entity) in &self.graph.entities {
            for gate in entity.config_gates() {
                let Some(cfg) = self
                    .graph
                    .entities
                    .get(&gate.config.key())
                    .and_then(Entity::as_config)
                else {
                    continue;
                };
                if cfg.values.is_empty() {
                    continue;
                }
                let allowed: BTreeSet<&str> = cfg.values.iter().map(String::as_str).collect();
                let invalid: Vec<&str> = gate
                    .any_of
                    .iter()
                    .map(String::as_str)
                    .filter(|val| !allowed.contains(val))
                    .collect();
                if !invalid.is_empty() {
                    self.emit(
                        Rule::ModelConfigGate,
                        format!(
                            "{key} config gate on {} references invalid value(s) [{}]",
                            gate.config,
                            invalid.join(", ")
                        ),
                        entity,
                    );
                }
            }
        }
    }
}
