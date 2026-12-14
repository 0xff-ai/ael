//! Opt-in Work Pack static checks (`work/unresolved-ref`, `work/dep-cycle`, `work/status-mismatch`).

use std::collections::{BTreeMap, BTreeSet};

use crate::diagnostics::Diagnostic;
use crate::entity::WorkStatus;
use crate::rule::Rule;
use crate::rules::RuleRunner;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Visiting(usize),
    Visited,
}

impl<'g> RuleRunner<'g> {
    /// Validate `packs.work` milestones and items against the compiled graph.
    pub(crate) fn check_work(&mut self) {
        self.check_work_refs_and_status();
        self.check_work_dep_cycles();
    }

    fn check_work_refs_and_status(&mut self) {
        for item in self.graph.work_items.values() {
            if let Some(ms_ref) = &item.milestone
                && !self.graph.work_milestones.contains_key(&ms_ref.id)
            {
                self.diagnostics.push(
                    Diagnostic::new(
                        Rule::WorkUnresolvedRef,
                        format!(
                            "work.Item `{}` references unresolved milestone `{}`",
                            item.id, ms_ref.id
                        ),
                    )
                    .with_loc(item.loc.clone()),
                );
            }

            for (field, kind, refs) in [
                ("targets", "target", &item.targets),
                ("motivated_by", "entity", &item.motivated_by),
            ] {
                for key in refs {
                    if !self.graph.entities.contains_key(key) {
                        self.diagnostics.push(
                            Diagnostic::new(
                                Rule::WorkUnresolvedRef,
                                format!("work.Item `{}` references unresolved {kind} {key} in `{field}`", item.id),
                            )
                            .with_loc(item.loc.clone()),
                        );
                    }
                }
            }

            for dep_ref in &item.depends_on {
                let Some(dep) = self.graph.work_items.get(&dep_ref.id) else {
                    self.diagnostics.push(
                        Diagnostic::new(
                            Rule::WorkUnresolvedRef,
                            format!(
                                "work.Item `{}` references unresolved work.Item `{}` in `depends_on`",
                                item.id, dep_ref.id
                            ),
                        )
                        .with_loc(item.loc.clone()),
                    );
                    continue;
                };

                if item.status == WorkStatus::Done.as_ref()
                    && dep.status != WorkStatus::Done.as_ref()
                {
                    self.diagnostics.push(
                        Diagnostic::new(
                            Rule::WorkStatusMismatch,
                            format!(
                                "done work.Item `{}` depends on non-done work.Item `{}` (status: `{}`)",
                                item.id, dep.id, dep.status
                            ),
                        )
                        .with_loc(item.loc.clone()),
                    );
                } else if matches!(item.status.as_str(), "ready" | "in_progress")
                    && matches!(dep.status.as_str(), "blocked" | "deferred")
                {
                    self.diagnostics.push(
                        Diagnostic::new(
                            Rule::WorkStatusMismatch,
                            format!(
                                "{} work.Item `{}` depends on {} work.Item `{}`",
                                item.status, item.id, dep.status, dep.id
                            ),
                        )
                        .with_loc(item.loc.clone()),
                    );
                }
            }
        }
    }

    fn check_work_dep_cycles(&mut self) {
        let mut state: BTreeMap<&str, VisitState> = BTreeMap::new();
        let mut stack = Vec::new();

        for start_id in self.graph.work_items.keys() {
            if state.contains_key(start_id.as_str()) {
                continue;
            }
            self.dfs_work_cycles(start_id.as_str(), &mut state, &mut stack);
        }
    }

    fn dfs_work_cycles(
        &mut self,
        id: &'g str,
        state: &mut BTreeMap<&'g str, VisitState>,
        stack: &mut Vec<&'g str>,
    ) {
        state.insert(id, VisitState::Visiting(stack.len()));
        stack.push(id);

        // Each back edge closes a unique DFS stack path. Only repeated edges can repeat it.
        let mut reported = BTreeSet::new();
        if let Some(item) = self.graph.work_items.get(id) {
            for dep in &item.depends_on {
                let Some(dep_item) = self.graph.work_items.get(&dep.id) else {
                    continue;
                };
                let dep_id = dep_item.id.as_str();
                match state.get(dep_id).copied() {
                    Some(VisitState::Visiting(pos)) => {
                        if reported.insert(dep_id) {
                            let path = stack[pos..].join(" -> ");
                            self.diagnostics.push(
                                Diagnostic::new(
                                    Rule::WorkDepCycle,
                                    format!("work.Item dependency cycle: {path} -> {dep_id}"),
                                )
                                .with_loc(item.loc.clone()),
                            );
                        }
                    }
                    Some(VisitState::Visited) => {}
                    None => {
                        self.dfs_work_cycles(dep_id, state, stack);
                    }
                }
            }
        }

        stack.pop();
        state.insert(id, VisitState::Visited);
    }
}
