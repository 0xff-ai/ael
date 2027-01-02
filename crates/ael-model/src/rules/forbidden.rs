//! `arch/forbidden-dep`: enforce inherited, subtree-expanded `Component.forbids` boundaries.

use crate::diagnostics::DiagnosticDetail;
use crate::entity::EntityBody;
use crate::rule::Rule;
use crate::rules::RuleRunner;

impl RuleRunner<'_> {
    /// Check that no component or operation depends on a component in its forbidden set.
    pub(crate) fn check_forbidden_deps(&mut self) {
        for (key, entity) in &self.graph.entities {
            match &entity.body {
                EntityBody::Component(cmp) => {
                    for entry in &cmp.uses {
                        let target = entry.key();
                        if let Some(origin) = self.graph.forbidden_component_origin(key, &target) {
                            let detail = origin.format_detail(key);
                            self.emit(
                                Rule::ArchForbiddenDep,
                                format!(
                                    "{key} declares `uses` on forbidden component {target}{detail}"
                                ),
                                entity,
                            )
                            .detail = Some(DiagnosticDetail::ForbiddenComponent {
                                target: target.clone(),
                            });
                        }
                    }
                }
                EntityBody::Operation(op) => {
                    let Some(owner_cmp) = self.graph.owning_component(key) else {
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
                        if let Some(origin) = self
                            .graph
                            .forbidden_component_origin(&owner_cmp, &target_cmp)
                        {
                            let detail = origin.format_detail(&owner_cmp);
                            self.emit(
                                Rule::ArchForbiddenDep,
                                format!(
                                    "{key} (owned by {owner_cmp}) directly `{rel}` {dst} in forbidden component {target_cmp}{detail}"
                                ),
                                entity,
                            )
                            .detail = Some(DiagnosticDetail::ForbiddenComponent {
                                target: target_cmp.clone(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
