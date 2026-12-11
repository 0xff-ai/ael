//! Graph-level lint rules: `lint/orphan-requirement`, `lint/unverified-invariant`,
//! `lint/unverified-measure`, `lint/challenged-assumption`, and
//! `lint/external-aliases-without-packages`.

use crate::entity::{AssumptionStatus, EntityBody, InvariantCategory};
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
                EntityBody::Assumption(asm) if asm.status == AssumptionStatus::Challenged => {
                    self.emit(
                        Rule::LintChallengedAssumption,
                        format!("{key} is marked challenged"),
                        entity,
                    );
                }
                EntityBody::Component(comp)
                    if comp.is_external()
                        && !entity.aliases.is_empty()
                        && self
                            .graph
                            .impl_bindings
                            .get(key)
                            .is_none_or(|b| b.packages.is_empty()) =>
                {
                    let aliases: Vec<&str> = entity.aliases.iter().map(|a| a.as_str()).collect();
                    self.emit(
                        Rule::LintExternalAliasesWithoutPackages,
                        format!(
                            "{key} has aliases {aliases:?}, but `aliases` does not match external imports and `impl.Bind.packages` is empty"
                        ),
                        entity,
                    );
                }
                _ => {}
            }
        }
    }
}
