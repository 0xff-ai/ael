//! Pure graph-level `Change` migration rules: reference validation, `arch/deprecated-caller`
//! base-revision inbound deprecation ratchet, `lint/challenged-assumption` tracking, and scoped
//! self-expiring rule waivers.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::diagnostics::{Diagnostic, SourceLoc};
use crate::entity::{AssumptionStatus, EntityKey};
use crate::graph::{EdgeRel, Graph};
use crate::rule::Rule;
use crate::workspace::{Change, WaiverRule, Workspace};

/// A diagnostic exempted by an active [`Change`] waiver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaivedDiagnostic {
    pub change_id: String,
    pub reason: String,
    pub diagnostic: Diagnostic,
}

/// A declared waiver on an active [`Change`] that currently suppresses zero diagnostics,
/// indicating it may be ready to expire and be cleaned up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UnusedWaiver {
    pub change_id: String,
    pub rule: WaiverRule,
    pub scope: Vec<EntityKey>,
    pub reason: String,
}

/// Summary produced when evaluating active `Change` rules and waivers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChangeReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waived: Vec<WaivedDiagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unused_waivers: Vec<UnusedWaiver>,
}

impl Change {
    /// Validate this [`Change`]'s entity references and ensure every waiver names a valid waivable rule slug.
    #[must_use]
    pub fn validate_against(&self, graph: &Graph) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        let loc = self.source_file.as_ref().map(|file| SourceLoc {
            file: file.clone(),
            line: 1,
        });

        for (field, targets) in [
            ("motivated_by", &self.motivated_by),
            ("deprecates", &self.deprecates),
        ] {
            for target in targets {
                if !graph.entities.contains_key(target) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::ModelUnresolvedRef,
                            format!(
                                "{} references unresolved target {target} in `{field}`",
                                self.id
                            ),
                        )
                        .with_loc(loc.clone()),
                    );
                }
            }
        }

        for waiver in &self.waivers {
            if let Some(diag) = waiver.rule.validate(&self.id, loc.clone()) {
                diagnostics.push(diag);
            }
            if waiver.scope.is_empty() {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::ModelInvalidWaiver,
                        format!(
                            "{} declares waiver for `{}` with an empty `scope`",
                            self.id, waiver.rule
                        ),
                    )
                    .with_loc(loc.clone()),
                );
            }
            for scope_key in &waiver.scope {
                if !graph.entities.contains_key(scope_key) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::ModelUnresolvedRef,
                            format!(
                                "{} declares waiver referencing unresolved scope entity {}",
                                self.id, scope_key
                            ),
                        )
                        .with_loc(loc.clone()),
                    );
                }
            }
        }

        diagnostics
    }

    /// Pure graph-level `arch/deprecated-caller` check comparing a live graph against a compiled
    /// `base` graph for this active [`Change`].
    ///
    /// Any inbound edge `(src, rel, deprecated_key)` in `live` that was absent in `base` (accounting
    /// for entity aliases across renames) triggers a non-waivable [`Rule::ArchDeprecatedCaller`] error.
    #[must_use]
    pub fn evaluate_deprecations(&self, live: &Graph, base: &Graph) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();

        for deprecated_key in &self.deprecates {
            let base_dst_candidates = Self::matching_base_keys(live, base, deprecated_key);

            for edge in live.incoming(deprecated_key) {
                // Negative prohibitions and governance/scoping annotations are not callers.
                if matches!(
                    edge.rel,
                    EdgeRel::Forbids
                        | EdgeRel::ForbidsPer
                        | EdgeRel::Governs
                        | EdgeRel::Scope
                        | EdgeRel::Sides
                        | EdgeRel::MotivatedBy
                ) {
                    continue;
                }
                let base_src_candidates = Self::matching_base_keys(live, base, &edge.src);

                let existed_in_base = base_dst_candidates.iter().any(|base_dst| {
                    base.incoming(base_dst).iter().any(|base_edge| {
                        base_edge.rel == edge.rel && base_src_candidates.contains(&base_edge.src)
                    })
                });

                if !existed_in_base {
                    let loc = live
                        .entities
                        .get(&edge.src)
                        .and_then(|e| e.loc.clone())
                        .or_else(|| {
                            self.source_file.as_ref().map(|file| SourceLoc {
                                file: file.clone(),
                                line: 1,
                            })
                        });
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::ArchDeprecatedCaller,
                            format!(
                                "{} adds inbound `{}` reference to deprecated {} (deprecated by {} since `{}`)",
                                edge.src, edge.rel, deprecated_key, self.id, self.base
                            ),
                        )
                        .with_entity(edge.src.clone())
                        .with_loc(loc),
                    );
                }
            }
        }

        diagnostics
    }

    fn matching_base_keys(live: &Graph, base: &Graph, live_key: &EntityKey) -> BTreeSet<EntityKey> {
        let mut candidates = BTreeSet::new();
        if base.entities.contains_key(live_key) {
            candidates.insert(live_key.clone());
        }
        if let Some(live_entity) = live.entities.get(live_key) {
            for alias in &live_entity.aliases {
                if let Ok(alias_key) = EntityKey::try_new(live_key.kind, alias)
                    && base.entities.contains_key(&alias_key)
                {
                    candidates.insert(alias_key);
                }
            }
        }
        if let Some(base_canonical) = base.alias_index.get(live_key) {
            candidates.insert(base_canonical.clone());
        }
        candidates
    }
}

impl Workspace {
    /// Validate active [`Change`] references and ensure every waiver names a valid waivable rule slug.
    #[must_use]
    pub fn validate_changes(&self) -> Vec<Diagnostic> {
        self.active_changes
            .iter()
            .flat_map(|chg| chg.validate_against(&self.graph))
            .collect()
    }

    /// Enforce `lint/challenged-assumption`: every challenged `Assumption` must have at least one
    /// active [`Change`] listing it in `motivated_by`.
    #[must_use]
    pub fn evaluate_challenged_assumptions(&self) -> Vec<Diagnostic> {
        let motivated: BTreeSet<&EntityKey> = self
            .active_changes
            .iter()
            .flat_map(|chg| chg.motivated_by.iter())
            .collect();

        let mut diagnostics = Vec::new();
        for (key, entity) in &self.graph.entities {
            let Some(asm) = entity.as_assumption() else {
                continue;
            };
            if asm.status != AssumptionStatus::Challenged || motivated.contains(key) {
                continue;
            }
            diagnostics.push(
                Diagnostic::new(
                    Rule::LintChallengedAssumption,
                    format!("{key} is marked `challenged` with no active `Change` motivated by it"),
                )
                .with_entity(key.clone())
                .with_loc(entity.loc.clone()),
            );
        }
        diagnostics
    }

    /// Apply scoped waivers from `self.active_changes` to `diagnostics`, removing waived diagnostics
    /// and reporting both waived diagnostics and unused (potentially expired) waivers.
    pub fn apply_waivers(&self, diagnostics: &mut Vec<Diagnostic>) -> ChangeReport {
        if self.active_changes.is_empty() {
            return ChangeReport::default();
        }

        let mut used_waivers: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut waived = Vec::new();
        let mut kept = Vec::with_capacity(diagnostics.len());

        for diag in diagnostics.drain(..) {
            if let Some((chg_idx, waiver_idx, chg_id, reason)) = self.find_matching_waiver(&diag) {
                used_waivers.insert((chg_idx, waiver_idx));
                waived.push(WaivedDiagnostic {
                    change_id: chg_id,
                    reason,
                    diagnostic: diag,
                });
            } else {
                kept.push(diag);
            }
        }

        *diagnostics = kept;

        let mut unused_waivers = Vec::new();
        for (chg_idx, chg) in self.active_changes.iter().enumerate() {
            for (waiver_idx, waiver) in chg.waivers.iter().enumerate() {
                if !used_waivers.contains(&(chg_idx, waiver_idx)) {
                    unused_waivers.push(UnusedWaiver {
                        change_id: chg.id.clone(),
                        rule: waiver.rule.clone(),
                        scope: waiver.scope.clone(),
                        reason: waiver.reason.clone(),
                    });
                }
            }
        }

        ChangeReport {
            waived,
            unused_waivers,
        }
    }

    fn find_matching_waiver(&self, diag: &Diagnostic) -> Option<(usize, usize, String, String)> {
        if !diag.rule.is_waivable() {
            return None;
        }
        let entity_key = diag.entity.as_ref()?;

        for (chg_idx, chg) in self.active_changes.iter().enumerate() {
            for (waiver_idx, waiver) in chg.waivers.iter().enumerate() {
                if !waiver.scope.is_empty()
                    && waiver.rule == WaiverRule::Rule(diag.rule)
                    && self.graph.entity_in_scope(entity_key, &waiver.scope)
                {
                    return Some((chg_idx, waiver_idx, chg.id.clone(), waiver.reason.clone()));
                }
            }
        }
        None
    }
}
