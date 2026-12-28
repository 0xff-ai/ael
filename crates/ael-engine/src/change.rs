//! Active `Change` migration rules: Git-backed `arch/deprecated-caller` base-revision loading paired
//! with [`ael_model::Workspace`] waiver evaluation.

use ael_model::{ChangeReport, Diagnostic, Graph, Rule, SourceLoc, Workspace};

use crate::git::GitRev;

/// Evaluate Git-backed `arch/deprecated-caller` across active `Change`s and apply scoped waivers
/// (static `Change` reference/waiver validation and `lint/challenged-assumption` are already
/// evaluated once on [`Workspace`]), delegating `base` graph compilation to `load_base_graph`.
pub(crate) fn evaluate_changes_with_base_loader<F>(
    ws: &Workspace,
    diagnostics: &mut Vec<Diagnostic>,
    mut load_base_graph: F,
) -> ChangeReport
where
    F: FnMut(&GitRev) -> Result<Graph, String>,
{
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
