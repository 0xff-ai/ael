//! Semantic changes and code drift between revisions.

use std::collections::BTreeSet;

use ael_model::{
    Change, Diagnostic, EntityKey, Graph, Rule, UnusedWaiver, WaivedDiagnostic, Workspace,
};
use serde::{Deserialize, Serialize};

pub use ael_model::diff::{
    BreakingChange, ContractTextChange, EntityChange, FieldChange, GraphDiff,
};

use crate::drift::LockedChange;
use crate::git::{DiffTarget, GitRev};

/// Complete semantic diff, impact, locked-change, and code-drift report between two revisions.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DiffReport {
    pub base: GitRev,
    pub head: DiffTarget,
    #[serde(flatten)]
    pub diff: GraphDiff,
    pub drift_findings: Vec<Diagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked_changes: Vec<LockedChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waived_drift: Vec<WaivedDiagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmatched_waivers: Vec<UnusedWaiver>,
}

impl DiffReport {
    /// Pure graph-to-graph semantic diff wrapped with revision labels and drift findings.
    #[must_use]
    pub fn from_graphs(
        base: GitRev,
        head: DiffTarget,
        before: &Graph,
        after: &Graph,
        drift_findings: Vec<Diagnostic>,
    ) -> Self {
        let diff = before.diff(after, &drift_findings);
        Self {
            base,
            head,
            diff,
            drift_findings,
            active_changes: Vec::new(),
            locked_changes: Vec::new(),
            waived_drift: Vec::new(),
            unmatched_waivers: Vec::new(),
        }
    }

    /// Build a [`DiffReport`] from two compiled workspaces, validating head `Change` waivers,
    /// applying active head waivers to `drift_findings` before classifying breaking changes, and
    /// attaching base-protected [`LockedChange`] entries.
    #[must_use]
    pub(crate) fn from_workspaces(
        base: GitRev,
        head: DiffTarget,
        ws_a: &Workspace,
        ws_b: &Workspace,
        mut drift_findings: Vec<Diagnostic>,
        locked_changes: Vec<LockedChange>,
        dedup: impl FnOnce(&mut Vec<Diagnostic>),
    ) -> Self {
        let mut seen_invalid: BTreeSet<(Option<EntityKey>, String)> = BTreeSet::new();
        for diag in ws_b
            .graph
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::ModelInvalidWaiver)
            .cloned()
            .chain(
                ws_b.validate_changes()
                    .into_iter()
                    .filter(|d| d.rule == Rule::ModelInvalidWaiver),
            )
        {
            if seen_invalid.insert((diag.entity.clone(), diag.message.clone())) {
                drift_findings.push(diag);
            }
        }

        let waiver_report = ws_b.apply_waivers(&mut drift_findings);
        dedup(&mut drift_findings);
        let mut diff = ws_a.graph.diff(&ws_b.graph, &drift_findings);
        let before_ignores: BTreeSet<&str> = ws_a.ignore.iter().map(String::as_str).collect();
        let after_ignores: BTreeSet<&str> = ws_b.ignore.iter().map(String::as_str).collect();
        for added in after_ignores.difference(&before_ignores) {
            diff.breaking_changes.push(BreakingChange::ConfigChanged {
                field: "kcl.mod [ael].ignore".to_owned(),
                detail: format!("added ignore pattern `{added}`"),
            });
        }
        for removed in ws_a.packs.difference(&ws_b.packs) {
            diff.breaking_changes.push(BreakingChange::ConfigChanged {
                field: "kcl.mod [ael].packs".to_owned(),
                detail: format!("removed pack `{removed}`"),
            });
        }
        Self {
            base,
            head,
            diff,
            drift_findings,
            active_changes: ws_b.active_changes.clone(),
            locked_changes,
            waived_drift: waiver_report.waived,
            unmatched_waivers: waiver_report.unused_waivers,
        }
    }

    /// True if any breaking semantic change or unwaived blocking code drift was detected.
    #[must_use]
    pub fn has_breaking_changes(&self) -> bool {
        !self.diff.breaking_changes.is_empty()
    }

    /// True if any advisory `review required` item (a contract text edit or a locked change) is
    /// present in this diff.
    #[must_use]
    pub fn has_review_required(&self) -> bool {
        !self.diff.contract_text_changes.is_empty() || !self.locked_changes.is_empty()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ael_model::{Entity, EntityKind};
    use serde_json::json;

    #[test]
    fn diff_report_flattens_graph_diff_json_keys() {
        let before = Graph::build(
            vec![
                Entity::from_raw_map(
                    json!({"kind": "component", "id": "api", "title": "API", "statement": "API."})
                        .as_object()
                        .unwrap()
                        .clone(),
                )
                .unwrap(),
            ],
            Vec::new(),
        );
        let after = Graph::build(Vec::new(), Vec::new());
        let report = DiffReport::from_graphs(
            GitRev::parse("v1").unwrap(),
            DiffTarget::Worktree,
            &before,
            &after,
            Vec::new(),
        );
        let json = serde_json::to_value(&report).unwrap();
        let obj = json.as_object().unwrap();
        for key in [
            "base",
            "head",
            "changes",
            "impacted_invariants",
            "impacted_decisions",
            "breaking_changes",
            "drift_findings",
        ] {
            assert!(
                obj.contains_key(key),
                "expected flattened top-level key `{key}` in {obj:?}"
            );
        }
        assert!(!obj.contains_key("diff"));
        assert_eq!(
            report.diff.changes[0].key(),
            &EntityKey::new(EntityKind::Component, "api")
        );
    }
}
