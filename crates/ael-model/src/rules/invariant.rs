//! `arch/invariant-coverage`: require at least one in-scope `preserves` or `sanitizes` enforcer for every scoped invariant.

use crate::entity::{EntityKind, InvariantCategory};
use crate::graph::EdgeRel;
use crate::rule::Rule;
use crate::rules::{InvariantScope, RuleRunner};

impl RuleRunner<'_> {
    /// Check that every scoped `Invariant` is preserved (or sanitized) by at least one in-scope entity.
    pub(crate) fn check_invariant_coverage(&mut self) {
        for (key, entity) in &self.graph.entities {
            let Some(inv) = entity.as_invariant() else {
                continue;
            };
            let Some(scope) = InvariantScope::for_invariant(self.graph, inv) else {
                continue;
            };
            let preserved = self.graph.incoming(key).iter().any(|e| {
                let valid_enforcer = match e.rel {
                    EdgeRel::Preserves => matches!(
                        e.src.kind,
                        EntityKind::Component
                            | EntityKind::Interface
                            | EntityKind::State
                            | EntityKind::Operation
                            | EntityKind::Flow
                    ),
                    EdgeRel::Sanitizes => {
                        e.src.kind == EntityKind::Operation
                            && matches!(
                                inv.category,
                                InvariantCategory::Security | InvariantCategory::Safety
                            )
                    }
                    _ => false,
                };
                valid_enforcer && scope.contains_enforcer(self.graph, &e.src)
            });
            if !preserved {
                self.emit(
                    Rule::ArchInvariantCoverage,
                    format!(
                        "{key} declares a scope but is not preserved (or sanitized) by any in-scope Component, Interface, State, Operation, or Flow"
                    ),
                    entity,
                );
            }
        }
    }
}
