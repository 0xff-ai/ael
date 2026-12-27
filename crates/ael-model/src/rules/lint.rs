//! Graph-level lint rules: `lint/orphan-requirement`, `lint/unverified-invariant`,
//! and `lint/unverified-measure` (`lint/challenged-assumption` is evaluated at `Workspace`
//! level against `active_changes`).

use crate::entity::{EntityBody, InvariantCategory};
use crate::graph::EdgeRel;
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Run graph-level lint rules.
    pub(crate) fn check_lint(&mut self) {
        for (key, entity) in &self.graph.entities {
            match &entity.body {
                EntityBody::Requirement(_) => {
                    let satisfied = self
                        .graph
                        .incoming(key)
                        .iter()
                        .any(|e| e.rel == EdgeRel::Satisfies);
                    if !satisfied {
                        self.emit(
                            Rule::LintOrphanRequirement,
                            format!("{key} is not satisfied by any Component, Operation, or Flow"),
                            entity,
                        );
                    }
                }
                EntityBody::Invariant(inv) => {
                    if matches!(
                        inv.category,
                        InvariantCategory::Safety | InvariantCategory::Security
                    ) && !self.graph.has_verifiers_for(key)
                        && !self.graph.has_declared_gaps_for(key)
                    {
                        self.emit(
                            Rule::LintUnverifiedInvariant,
                            format!(
                                "{key} ({}) has no verifier attached via `impl.Bind`",
                                inv.category
                            ),
                            entity,
                        );
                    }
                }
                EntityBody::Measure(_) => {
                    let is_bounded = self
                        .graph
                        .incoming(key)
                        .iter()
                        .any(|e| e.rel == EdgeRel::Bounds);
                    if is_bounded && !self.graph.has_verifiers_for(key) {
                        self.emit(
                            Rule::LintUnverifiedMeasure,
                            format!(
                                "{key} is referenced by a quantitative bound but has no verifier attached via `impl.Bind`"
                            ),
                            entity,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}
