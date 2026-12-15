//! Semantic changes and code drift between revisions.

use std::collections::BTreeSet;

use ael_ast::CompiledGlobSet;
use ael_model::{
    Change, Diagnostic, EntityKey, Graph, PackId, Rule, SourceLoc, UnusedWaiver, WaivedDiagnostic,
    Waiver, WaiverRule, Workspace,
};
use serde::{Deserialize, Serialize};

pub use ael_model::diff::{
    BreakingChange, ContractTextChange, EntityChange, FieldChange, GraphDiff,
};

use crate::bound::BoundWorkspace;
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
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_workspaces(
        base: GitRev,
        head: DiffTarget,
        ws_a: &Workspace,
        ws_b: &Workspace,
        before_bound: &BoundWorkspace<'_>,
        after_bound: &BoundWorkspace<'_>,
        mut drift_findings: Vec<Diagnostic>,
        pinned_changes: Vec<PinnedChange>,
        dedup: impl FnOnce(&mut Vec<Diagnostic>),
    ) -> Self {
        let mut seen_invalid: BTreeSet<(Option<EntityKey>, String)> = BTreeSet::new();
        for diag in ws_b
            .graph
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::SpecInvalidWaiver)
            .cloned()
            .chain(
                ws_b.validate_changes()
                    .into_iter()
                    .filter(|d| d.rule == Rule::SpecInvalidWaiver),
            )
        {
            if seen_invalid.insert((diag.entity.clone(), diag.message.clone())) {
                drift_findings.push(diag);
            }
        }

        let waiver_report = ws_b.apply_waivers(&mut drift_findings);
        dedup(&mut drift_findings);
        let mut diff = ws_a.graph.diff(&ws_b.graph, &drift_findings);
        refine_hardening_breaking_changes(&mut diff, ws_a, ws_b, before_bound, after_bound);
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
            review_entities: Vec::new(),
            gap_changes: Vec::new(),
            waiver_changes: waiver_changes(
                &ws_a.active_changes,
                &ws_b.active_changes,
                &waiver_report.unused_waivers,
            ),
            base,
            head,
            diff,
            drift_findings,
            active_changes: ws_b.active_changes.clone(),
            pinned_changes,
            waived_drift: waiver_report.waived,
            unmatched_waivers: waiver_report.unused_waivers,
        }
        .with_review(&ws_a.graph, &ws_b.graph)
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
                    .flat_map(|b| &b.unverified)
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
            || self
                .gap_changes
                .iter()
                .any(|g| !g.after.is_subset(&g.before))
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

/// Remove false-positive breaking classifications for two strictly-hardening workspace changes:
/// 1. Initial adoption of `[ael] packs = ["security"]` when a previously unset `security.privilege`,
///    `security.integrity`, or `security.confidentiality` label is attached for the first time.
/// 2. Tightening a component's `impl.owns` globs (e.g. `pkg/**` -> `[pkg/*.go, pkg/sub/*.go]`)
///    while every live file owned in `base` that still exists in `head` remains owned by that
///    component.
fn refine_hardening_breaking_changes(
    diff: &mut GraphDiff,
    ws_a: &Workspace,
    ws_b: &Workspace,
    before_bound: &BoundWorkspace<'_>,
    after_bound: &BoundWorkspace<'_>,
) {
    let security_pack_enabled =
        !ws_a.packs.contains(&PackId::Security) && ws_b.packs.contains(&PackId::Security);

    diff.breaking_changes.retain(|bc| {
        let BreakingChange::FieldChanged { key, field } = bc else {
            return true;
        };
        if security_pack_enabled
            && matches!(
                field.as_str(),
                "security.privilege" | "security.integrity" | "security.confidentiality"
            )
            && field_was_unset_before(&diff.changes, key, field)
        {
            return false;
        }
        if field == "impl.owns"
            && owns_tightening_preserves_live_files(
                &diff.changes,
                ws_a,
                ws_b,
                before_bound,
                after_bound,
                key,
            )
        {
            return false;
        }
        true
    });
}

fn field_was_unset_before(changes: &[EntityChange], key: &EntityKey, field: &str) -> bool {
    changes.iter().any(|change| match change {
        EntityChange::Amended {
            key: changed_key,
            fields,
            ..
        }
        | EntityChange::RenamedEntity {
            key: changed_key,
            fields,
            ..
        } if changed_key == key => fields
            .iter()
            .any(|fc| fc.field == field && fc.before.is_none()),
        _ => false,
    })
}

fn before_key_for<'a>(changes: &'a [EntityChange], key: &'a EntityKey) -> &'a EntityKey {
    changes
        .iter()
        .find_map(|change| match change {
            EntityChange::RenamedEntity {
                from_key,
                key: new_key,
                ..
            } if new_key == key => Some(from_key),
            _ => None,
        })
        .unwrap_or(key)
}

fn owns_tightening_preserves_live_files(
    changes: &[EntityChange],
    ws_a: &Workspace,
    ws_b: &Workspace,
    before_bound: &BoundWorkspace<'_>,
    after_bound: &BoundWorkspace<'_>,
    key: &EntityKey,
) -> bool {
    let before_key = before_key_for(changes, key);
    let before_patterns = ws_a.graph.owned_globs(before_key);
    let after_patterns = ws_b.graph.owned_globs(key);
    if before_patterns.is_empty() || after_patterns.is_empty() {
        return false;
    }
    let before_globs = CompiledGlobSet::compile(before_patterns);
    let after_globs = CompiledGlobSet::compile(after_patterns);

    let before_parsed: Vec<&str> = before_bound
        .index()
        .parsed_files()
        .filter(|path| before_globs.is_match(path))
        .collect();
    if !before_parsed.is_empty() {
        return before_parsed
            .into_iter()
            .filter(|path| after_bound.index().contains_file(path))
            .all(|path| after_globs.is_match(path));
    }

    // Asset-only components (no AST-parsed source files): compare against full repository files.
    let before_assets: Vec<&str> = before_bound
        .repo_files()
        .paths()
        .filter(|path| before_globs.is_match(path))
        .collect();
    !before_assets.is_empty()
        && before_assets
            .into_iter()
            .filter(|path| after_bound.repo_files().contains(path))
            .all(|path| after_globs.is_match(path))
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
