//! Semantic changes and code drift between revisions.

use std::collections::BTreeSet;

use ael_model::{
    Change, Diagnostic, EntityKey, Graph, IndexSettings, Rule, SourceLoc, UnusedWaiver,
    WaivedDiagnostic, Waiver, WaiverRule, Workspace,
};
use serde::{Deserialize, Serialize};

pub use ael_model::diff::{
    BreakingChange, ContractTextChange, EntityChange, FieldChange, GraphDiff,
};

use crate::drift::PinnedChange;
use crate::git::{DiffTarget, GitRev};

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReviewEntity {
    pub key: EntityKey,
    pub title: String,
    pub statement: String,
    pub loc: Option<SourceLoc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GapChange {
    pub key: EntityKey,
    pub before: BTreeSet<String>,
    pub after: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WaiverChange {
    pub change_id: String,
    pub change_title: String,
    pub rule: WaiverRule,
    pub before: Option<WaiverTerms>,
    pub after: Option<WaiverTerms>,
    pub applied: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WaiverTerms {
    pub scope: BTreeSet<EntityKey>,
    pub justification: String,
}

impl From<&Waiver> for WaiverTerms {
    fn from(w: &Waiver) -> Self {
        Self {
            scope: w.scope.iter().cloned().collect(),
            justification: w.reason.clone(),
        }
    }
}

impl GapChange {
    #[must_use]
    pub fn needs_review(&self) -> bool {
        !self.after.is_subset(&self.before)
    }
}

impl WaiverChange {
    #[must_use]
    pub fn needs_review(&self) -> bool {
        self.applied
            || self.after.as_ref().is_some_and(|new| {
                self.before.as_ref().is_none_or(|old| {
                    !new.scope.is_subset(&old.scope) || new.justification != old.justification
                })
            })
    }
}

fn waiver_changes(
    before: &[Change],
    after: &[Change],
    unused: &[UnusedWaiver],
) -> Vec<WaiverChange> {
    fn declarations(changes: &[Change]) -> Vec<(&Change, &Waiver, WaiverTerms)> {
        changes
            .iter()
            .flat_map(|c| c.waivers.iter().map(move |w| (c, w, w.into())))
            .collect()
    }

    let mut remaining = declarations(before);
    let mut head = declarations(after);
    let mut changes = Vec::new();
    // Reserve identical declarations before pairing edits to the same rule.
    head.sort_by_key(|(c, w, new)| {
        !remaining
            .iter()
            .any(|(b, v, old)| b.id == c.id && v.rule == w.rule && old == new)
    });
    for (c, w, new) in head {
        let index = remaining
            .iter()
            .enumerate()
            .filter(|(_, (b, v, _))| b.id == c.id && v.rule == w.rule)
            .min_by_key(|(_, (_, _, old))| {
                (
                    old.scope != new.scope,
                    old.justification != new.justification,
                )
            })
            .map(|(i, _)| i);
        let old = index.map(|i| remaining.remove(i).2);
        let applied = !unused.iter().any(|u| {
            u.change_id == c.id && u.rule == w.rule && u.scope == w.scope && u.reason == w.reason
        });
        if applied || old.as_ref() != Some(&new) {
            changes.push(WaiverChange {
                change_id: c.id.clone(),
                change_title: c.title.clone(),
                rule: w.rule.clone(),
                before: old,
                after: Some(new),
                applied,
            });
        }
    }
    for (c, w, old) in remaining {
        changes.push(WaiverChange {
            change_id: c.id.clone(),
            change_title: c.title.clone(),
            rule: w.rule.clone(),
            before: Some(old),
            after: None,
            applied: false,
        });
    }
    changes
}

/// Complete semantic diff, impact, pinned-change, and code-drift report between two revisions.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DiffReport {
    #[serde(default)]
    pub review_entities: Vec<ReviewEntity>,
    #[serde(default)]
    pub gap_changes: Vec<GapChange>,
    #[serde(default)]
    pub waiver_changes: Vec<WaiverChange>,
    pub base: GitRev,
    pub head: DiffTarget,
    #[serde(flatten)]
    pub diff: GraphDiff,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_changes: Vec<ael_model::ContextChange>,
    pub drift_findings: Vec<Diagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned_changes: Vec<PinnedChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waived_drift: Vec<WaivedDiagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmatched_waivers: Vec<UnusedWaiver>,
}

fn normalize_source_root_list(roots: Option<&[String]>) -> Vec<String> {
    roots
        .unwrap_or_default()
        .iter()
        .map(|raw| {
            ael_ast::normalize_source_root(raw)
                .map_or_else(|_| raw.clone(), |norm| norm.to_string())
        })
        .collect()
}

fn source_root_changes(base: &IndexSettings, head: &IndexSettings) -> Vec<BreakingChange> {
    let resolvers: BTreeSet<_> = base
        .source_roots
        .keys()
        .chain(head.source_roots.keys())
        .collect();
    let mut changes = Vec::new();
    for resolver in resolvers {
        let before = normalize_source_root_list(base.source_roots.get(resolver).map(Vec::as_slice));
        let after = normalize_source_root_list(head.source_roots.get(resolver).map(Vec::as_slice));
        if before == after {
            continue;
        }

        // Even an addition can hide a forbidden dependency by overriding a built-in root.
        let mut edits = Vec::new();
        if after.iter().any(|root| !before.contains(root)) {
            edits.push("added");
        }
        if before.iter().any(|root| !after.contains(root)) {
            edits.push("removed");
        }
        let retained = before.iter().filter(|root| after.contains(root));
        if !retained.eq(after.iter().filter(|root| before.contains(root))) {
            edits.push("reordered");
        }
        let summary = if edits.is_empty() {
            "changed".to_owned()
        } else {
            edits.join(" and ")
        };
        changes.push(BreakingChange::ConfigChanged {
            field: format!("kcl.mod [ael.source_roots].{resolver}"),
            detail: format!("{summary} source roots ({before:?} to {after:?})"),
        });
    }
    changes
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
            review_entities: Vec::new(),
            gap_changes: Vec::new(),
            waiver_changes: Vec::new(),
            base,
            head,
            diff,
            context_changes: Vec::new(),
            drift_findings,
            active_changes: Vec::new(),
            pinned_changes: Vec::new(),
            waived_drift: Vec::new(),
            unmatched_waivers: Vec::new(),
        }
        .with_review(before, after)
    }

    /// Build a [`DiffReport`] from two compiled workspaces, validating head `Change` waivers,
    /// applying active head waivers to `drift_findings` before classifying breaking changes, and
    /// attaching base-protected [`PinnedChange`] entries.
    #[must_use]
    pub(crate) fn from_workspaces(
        base: GitRev,
        head: DiffTarget,
        ws_a: &Workspace,
        ws_b: &Workspace,
        mut drift_findings: Vec<Diagnostic>,
        pinned_changes: Vec<PinnedChange>,
        dedup: impl FnOnce(&mut Vec<Diagnostic>),
    ) -> Self {
        let Workspace {
            context: before_context,
            graph: before_graph,
            active_changes: before_active_changes,
            packs: before_packs,
            settings: before_settings,
        } = ws_a;
        let Workspace {
            context: after_context,
            graph: after_graph,
            active_changes: after_active_changes,
            packs: after_packs,
            settings: after_settings,
        } = ws_b;

        let mut seen_invalid: BTreeSet<(Option<EntityKey>, String)> = BTreeSet::new();
        for diag in after_graph
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::SpecInvalidWaiver)
            .cloned()
        {
            if seen_invalid.insert((diag.entity.clone(), diag.message.clone())) {
                drift_findings.push(diag);
            }
        }

        let waiver_report = ws_b.apply_waivers(&mut drift_findings);
        dedup(&mut drift_findings);
        let mut diff = before_graph.diff(after_graph, &drift_findings);
        let context_changes = before_context.diff(after_context);

        let IndexSettings {
            ignore: before_ignore,
            experimental: before_experimental,
            source_roots: _,
            track_assets: before_track_assets,
        } = before_settings;
        let IndexSettings {
            ignore: after_ignore,
            experimental: after_experimental,
            source_roots: _,
            track_assets: after_track_assets,
        } = after_settings;

        let before_tracked: BTreeSet<_> = before_track_assets.iter().collect();
        let after_tracked: BTreeSet<_> = after_track_assets.iter().collect();
        for removed in before_tracked.difference(&after_tracked) {
            diff.breaking_changes.push(BreakingChange::ConfigChanged {
                field: "kcl.mod [ael].track_assets".to_owned(),
                detail: format!("removed tracked asset pattern `{removed}`"),
            });
        }
        let before_ignores: BTreeSet<_> = before_ignore.iter().collect();
        let after_ignores: BTreeSet<_> = after_ignore.iter().collect();
        for added in after_ignores.difference(&before_ignores) {
            diff.breaking_changes.push(BreakingChange::ConfigChanged {
                field: "kcl.mod [ael].ignore".to_owned(),
                detail: format!("added ignore pattern `{added}`"),
            });
        }
        diff.breaking_changes
            .extend(source_root_changes(before_settings, after_settings));
        for removed in before_packs.difference(after_packs) {
            diff.breaking_changes.push(BreakingChange::ConfigChanged {
                field: "kcl.mod [ael].packs".to_owned(),
                detail: format!("removed pack `{removed}`"),
            });
        }
        for removed in before_experimental.difference(after_experimental) {
            diff.breaking_changes.push(BreakingChange::ConfigChanged {
                field: "kcl.mod [ael].experimental".to_owned(),
                detail: format!("removed experimental gate `{removed}`"),
            });
        }
        Self {
            review_entities: Vec::new(),
            gap_changes: Vec::new(),
            waiver_changes: waiver_changes(
                before_active_changes,
                after_active_changes,
                &waiver_report.unused_waivers,
            ),
            base,
            head,
            diff,
            context_changes,
            drift_findings,
            active_changes: after_active_changes.clone(),
            pinned_changes,
            waived_drift: waiver_report.waived,
            unmatched_waivers: waiver_report.unused_waivers,
        }
        .with_review(before_graph, after_graph)
    }

    fn with_review(mut self, before: &Graph, after: &Graph) -> Self {
        let mut keys = BTreeSet::new();
        for change in &self.diff.changes {
            let key = change.key();
            let old = match change {
                EntityChange::RenamedEntity { from_key, .. } => from_key,
                _ => key,
            };
            let reasons = |graph: &Graph, key: &EntityKey| -> BTreeSet<String> {
                graph
                    .impl_bindings
                    .get(key)
                    .into_iter()
                    .flat_map(|b| &b.gaps)
                    .map(|g| g.reason.clone())
                    .collect()
            };
            let from = reasons(before, old);
            let to = reasons(after, key);
            if from != to {
                keys.insert(key);
                self.gap_changes.push(GapChange {
                    key: key.clone(),
                    before: from,
                    after: to,
                });
            }
        }
        for change in &self.diff.breaking_changes {
            match change {
                BreakingChange::EntityRemoved { key }
                | BreakingChange::FieldChanged { key, .. }
                | BreakingChange::Drift {
                    entity: Some(key), ..
                } => {
                    keys.insert(key);
                }
                _ => {}
            }
        }
        keys.extend(self.diff.contract_text_changes.iter().map(|c| &c.key));
        keys.extend(self.pinned_changes.iter().map(|c| &c.entity));
        keys.extend(
            self.waived_drift
                .iter()
                .filter_map(|w| w.diagnostic.entity.as_ref()),
        );
        for w in &self.waiver_changes {
            for terms in w.before.iter().chain(&w.after) {
                keys.extend(&terms.scope);
            }
        }
        self.review_entities = keys
            .into_iter()
            .filter_map(|key| after.entities.get(key).or_else(|| before.entities.get(key)))
            .map(|e| ReviewEntity {
                key: e.key.clone(),
                title: e.title.clone(),
                statement: e.statement.clone(),
                loc: e.loc.clone(),
            })
            .collect();
        self
    }

    #[must_use]
    pub fn needs_pr_review(&self) -> bool {
        self.has_breaking_changes()
            || self.has_review_required()
            || self.gap_changes.iter().any(GapChange::needs_review)
            || self.waiver_changes.iter().any(WaiverChange::needs_review)
    }

    /// True if any breaking semantic change or unwaived blocking code drift was detected.
    #[must_use]
    pub fn has_breaking_changes(&self) -> bool {
        !self.diff.breaking_changes.is_empty()
    }

    /// True if any advisory `review required` item (a contract text edit or a pinned change) is
    /// present in this diff.
    #[must_use]
    pub fn has_review_required(&self) -> bool {
        !self.diff.contract_text_changes.is_empty() || !self.pinned_changes.is_empty()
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
