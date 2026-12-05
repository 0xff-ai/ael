//! Active `Change` migration rules: Git-backed `arch/deprecated-caller` base-revision loading paired
//! with [`ael_model::Workspace`] verification and waiver evaluation.

use std::collections::BTreeSet;

use ael_model::{ChangeReport, Diagnostic, EntityKey, Graph, Rule, SourceLoc, Workspace};

use crate::git::GitRev;

/// Evaluate active `Change` rules (`model/unresolved-ref`, `model/invalid-waiver`,
/// `lint/challenged-assumption`, Git-backed `arch/deprecated-caller`) and apply scoped waivers,
/// delegating `base` graph compilation to `load_base_graph`.
pub(crate) fn evaluate_changes_with_base_loader<F>(
    ws: &Workspace,
    diagnostics: &mut Vec<Diagnostic>,
    mut load_base_graph: F,
) -> ChangeReport
where
    F: FnMut(&GitRev) -> Result<Graph, String>,
{
    // Supersede static `lint/challenged-assumption` findings with change-aware tracking.
    diagnostics.retain(|d| d.rule != Rule::LintChallengedAssumption);

    let mut seen: BTreeSet<(Rule, Option<EntityKey>, String)> = diagnostics
        .iter()
        .map(|d| (d.rule, d.entity.clone(), d.message.clone()))
        .collect();
    for diag in ws.validate_changes() {
        if seen.insert((diag.rule, diag.entity.clone(), diag.message.clone())) {
            diagnostics.push(diag);
        }
    }
    diagnostics.extend(ws.evaluate_challenged_assumptions());

    for chg in &ws.active_changes {
        if chg.deprecates.is_empty() {
            continue;
        }
        let result = GitRev::parse(&chg.base)
            .map_err(|err| format!("{err:#}"))
            .and_then(|rev| load_base_graph(&rev));
        match result {
            Ok(base_graph) => {
                diagnostics.extend(chg.evaluate_deprecations(&ws.graph, &base_graph));
            }
            Err(err_msg) => {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::ArchDeprecatedCaller,
                        format!(
                            "{} declares deprecates targets against base `{}` which failed to compile: {}",
                            chg.id, chg.base, err_msg
                        ),
                    )
                    .with_loc(chg.source_file.as_ref().map(|file| SourceLoc {
                        file: file.clone(),
                        line: 1,
                    })),
                );
            }
        }
    }

    ws.apply_waivers(diagnostics)
}
