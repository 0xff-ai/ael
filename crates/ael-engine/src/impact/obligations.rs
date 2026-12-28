//! Obligation evidence classification over [`BoundWorkspace::resolved_bindings`].

use std::collections::{BTreeMap, BTreeSet};

use ael_model::{CodeRef, EdgeRel, EntityKey, EntityKind, Graph, Pinfile, VerifierRef};

use super::{
    EvidencePrecision, ImpactObligation, ImpactObligationsSummary, ObligationStatus,
    UnmodeledChangeRow,
};
use crate::anchor_recipe::AnchorPinStatus;
use crate::bound::{AnchorLoc, BoundWorkspace, ResolvedCodeAnchor, ResolvedVerifier};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObligationVerifierKind {
    TestEntry,
    Helper,
    Label,
    File,
    Unknown,
}

#[derive(Clone)]
struct CodeAnchorEvidence {
    resolved: bool,
    non_callable_type: bool,
    pin_state: Option<AnchorPinStatus>,
}

struct VerifierEvidence {
    kind: ObligationVerifierKind,
    resolved: bool,
    pin_state: Option<AnchorPinStatus>,
}

#[derive(Default)]
struct EntityEvidence {
    code_anchors: Vec<CodeAnchorEvidence>,
    verifiers: Vec<VerifierEvidence>,
    gap_count: usize,
}

/// Per-snapshot obligation evidence projected from [`BoundWorkspace::resolved_bindings`].
#[derive(Default)]
pub(super) struct SnapshotBindings {
    per_entity: BTreeMap<EntityKey, EntityEvidence>,
    broken_anchors: BTreeSet<(EntityKey, String)>,
}

impl SnapshotBindings {
    pub(super) fn build(bound: &BoundWorkspace<'_>, pin: Option<&Pinfile>, has_spec: bool) -> Self {
        let mut out = Self::default();
        if !has_spec {
            return out;
        }
        let graph = bound.graph();
        let rb = bound.resolved_bindings();

        for (entity, binding) in &graph.impl_bindings {
            let Some(resolved) = rb.per_entity.get(entity) else {
                continue;
            };
            let mut evidence = EntityEvidence {
                gap_count: binding.gaps.len(),
                ..EntityEvidence::default()
            };

            for (code, item) in binding.code.iter().zip(&resolved.code) {
                let (entry, broken) = match (code, item) {
                    (
                        _,
                        ResolvedCodeAnchor::Symbol {
                            resolution: AnchorLoc::Unique(loc),
                            ..
                        },
                    ) => {
                        let span = bound.span_at(loc);
                        (
                            CodeAnchorEvidence {
                                resolved: true,
                                non_callable_type: !span.kind().is_callable(),
                                pin_state: crate::drift::pin::compare_code_symbol_pin(
                                    pin, entity, span,
                                ),
                            },
                            false,
                        )
                    }
                    (_, ResolvedCodeAnchor::Symbol { .. }) => (
                        CodeAnchorEvidence {
                            resolved: false,
                            non_callable_type: false,
                            pin_state: None,
                        },
                        true,
                    ),
                    (CodeRef::Label(label), ResolvedCodeAnchor::Label { matches }) => {
                        if matches.is_empty() {
                            (
                                CodeAnchorEvidence {
                                    resolved: false,
                                    non_callable_type: false,
                                    pin_state: None,
                                },
                                true,
                            )
                        } else {
                            let labels = bound.labels_at(matches);
                            (
                                CodeAnchorEvidence {
                                    resolved: true,
                                    non_callable_type: false,
                                    pin_state: (entity.kind != EntityKind::Component)
                                        .then(|| {
                                            crate::drift::pin::compare_label_pin(
                                                pin, entity, &label.tag, &labels,
                                            )
                                        })
                                        .flatten(),
                                },
                                false,
                            )
                        }
                    }
                    (_, ResolvedCodeAnchor::File { exists_in_repo }) => (
                        CodeAnchorEvidence {
                            resolved: *exists_in_repo,
                            non_callable_type: false,
                            pin_state: None,
                        },
                        !exists_in_repo,
                    ),
                    (_, ResolvedCodeAnchor::Glob { matches_repo }) => (
                        CodeAnchorEvidence {
                            resolved: *matches_repo,
                            non_callable_type: false,
                            pin_state: None,
                        },
                        false,
                    ),
                    _ => (
                        CodeAnchorEvidence {
                            resolved: true,
                            non_callable_type: false,
                            pin_state: None,
                        },
                        false,
                    ),
                };
                if broken {
                    out.broken_anchors
                        .insert((entity.clone(), format!("code:{code}")));
                }
                evidence.code_anchors.push(entry);
            }

            for (verifier, item) in binding.verifiers.iter().zip(&resolved.verifiers) {
                let entry = match (verifier, item) {
                    (
                        _,
                        ResolvedVerifier::Symbol {
                            resolution: AnchorLoc::Unique(loc),
                            ..
                        },
                    ) => {
                        let span = bound.span_at(loc);
                        VerifierEvidence {
                            kind: if span.is_test_entry() {
                                ObligationVerifierKind::TestEntry
                            } else {
                                ObligationVerifierKind::Helper
                            },
                            resolved: true,
                            pin_state: crate::drift::pin::compare_verifier_symbol_pin(
                                bound.index(),
                                pin,
                                entity,
                                span,
                            ),
                        }
                    }
                    (_, ResolvedVerifier::Symbol { .. }) => VerifierEvidence {
                        kind: ObligationVerifierKind::Unknown,
                        resolved: false,
                        pin_state: None,
                    },
                    (VerifierRef::Label(label), ResolvedVerifier::Label { matches }) => {
                        if matches.is_empty() {
                            VerifierEvidence {
                                kind: ObligationVerifierKind::Label,
                                resolved: false,
                                pin_state: None,
                            }
                        } else {
                            let labels = bound.labels_at(matches);
                            VerifierEvidence {
                                kind: ObligationVerifierKind::Label,
                                resolved: true,
                                pin_state: crate::drift::pin::compare_label_pin(
                                    pin,
                                    entity,
                                    label.as_str(),
                                    &labels,
                                ),
                            }
                        }
                    }
                    (
                        _,
                        ResolvedVerifier::File {
                            norm_path,
                            exists_in_repo,
                            ..
                        },
                    ) => VerifierEvidence {
                        kind: ObligationVerifierKind::File,
                        resolved: *exists_in_repo,
                        pin_state: exists_in_repo
                            .then(|| {
                                crate::drift::pin::compare_verifier_file_pin(
                                    bound, pin, entity, norm_path,
                                )
                            })
                            .flatten(),
                    },
                    _ => VerifierEvidence {
                        kind: ObligationVerifierKind::Unknown,
                        resolved: false,
                        pin_state: None,
                    },
                };
                if !entry.resolved {
                    out.broken_anchors
                        .insert((entity.clone(), format!("verifier:{verifier:?}")));
                }
                evidence.verifiers.push(entry);
            }

            out.per_entity.insert(entity.clone(), evidence);
        }

        out
    }

    pub(super) fn broken_anchors(&self) -> &BTreeSet<(EntityKey, String)> {
        &self.broken_anchors
    }

    pub(super) fn summarize_obligations(
        &self,
        graph: &Graph,
        touched: &BTreeSet<EntityKey>,
        unmodeled: &[UnmodeledChangeRow],
    ) -> ImpactObligationsSummary {
        let mut summary = ImpactObligationsSummary {
            uncovered_paths: unmodeled.iter().map(|row| row.file.clone()).collect(),
            ..ImpactObligationsSummary::default()
        };
        if touched.is_empty() {
            return summary;
        }
        for row in self.collect_obligations(graph, touched) {
            *summary.status_counts.entry(row.status).or_default() += 1;
            *summary
                .precision_counts
                .entry(row.evidence_precision)
                .or_default() += 1;
            summary.touched.push(row);
        }
        summary
    }

    fn collect_obligations(
        &self,
        graph: &Graph,
        touched: &BTreeSet<EntityKey>,
    ) -> Vec<ImpactObligation> {
        const LEDGER_KINDS: [EntityKind; 4] = [
            EntityKind::Requirement,
            EntityKind::Constraint,
            EntityKind::Invariant,
            EntityKind::Operation,
        ];
        let empty = EntityEvidence::default();
        let mut rows = Vec::new();
        for key in graph.entities.keys() {
            if !LEDGER_KINDS.contains(&key.kind) || !touched.contains(key) {
                continue;
            }
            let own = self.per_entity.get(key).unwrap_or(&empty);
            let mut code_anchors = Vec::new();
            let mut realizers = Realizers::default();
            for realizer in realizing_entities(graph, key) {
                let evidence = self.per_entity.get(&realizer).unwrap_or(&empty);
                code_anchors.extend_from_slice(&evidence.code_anchors);
                if key.kind == EntityKind::Requirement
                    && matches!(realizer.kind, EntityKind::Operation | EntityKind::Flow)
                {
                    match classify_obligation(
                        realizer.kind,
                        &evidence.code_anchors,
                        &evidence.verifiers,
                        evidence.gap_count,
                        &Realizers::default(),
                    ) {
                        ObligationStatus::Broken => realizers.broken = true,
                        ObligationStatus::Missing => {}
                        _ => realizers.covered = true,
                    }
                }
            }
            let evidence_precision =
                compute_evidence_precision(key.kind, &code_anchors, &own.verifiers);
            let status = classify_obligation(
                key.kind,
                &code_anchors,
                &own.verifiers,
                own.gap_count,
                &realizers,
            );
            rows.push(ImpactObligation {
                entity: key.clone(),
                status,
                evidence_precision,
                verifier_count: own.verifiers.len(),
                gap_count: own.gap_count,
            });
        }
        rows.sort_by(|a, b| {
            a.status
                .cmp(&b.status)
                .then_with(|| a.entity.cmp(&b.entity))
        });
        rows
    }
}

fn realizing_entities(graph: &Graph, key: &EntityKey) -> Vec<EntityKey> {
    let mut set = BTreeSet::new();
    match key.kind {
        EntityKind::Operation => {
            set.insert(key.clone());
        }
        EntityKind::Requirement | EntityKind::Invariant => {
            let relation = if key.kind == EntityKind::Requirement {
                EdgeRel::Satisfies
            } else {
                EdgeRel::Preserves
            };
            for edge in graph.incoming(key) {
                if edge.rel == relation {
                    set.insert(edge.src.clone());
                }
            }
        }
        EntityKind::Constraint => {
            for edge in graph.outgoing(key) {
                if edge.rel == EdgeRel::Scope {
                    set.insert(edge.dst.clone());
                }
            }
        }
        _ => {}
    }
    set.into_iter().collect()
}

fn compute_evidence_precision(
    kind: EntityKind,
    code_anchors: &[CodeAnchorEvidence],
    verifiers: &[VerifierEvidence],
) -> EvidencePrecision {
    if verifiers.is_empty() {
        return EvidencePrecision::None;
    }
    let targeted = |v: &VerifierEvidence| {
        matches!(
            v.kind,
            ObligationVerifierKind::TestEntry | ObligationVerifierKind::Label
        )
    };
    let has_targeted = verifiers.iter().any(targeted);
    let has_broad = !verifiers.iter().all(targeted);
    let op_code_all_non_callable = kind == EntityKind::Operation
        && !code_anchors.is_empty()
        && code_anchors.iter().all(|c| c.non_callable_type);
    match (has_broad, has_targeted) {
        (true, true) => EvidencePrecision::Mixed,
        (true, false) => EvidencePrecision::BroadOnly,
        (false, true) if !op_code_all_non_callable => EvidencePrecision::Targeted,
        _ => EvidencePrecision::BroadOnly,
    }
}

#[derive(Default)]
struct Realizers {
    covered: bool,
    broken: bool,
}

fn classify_obligation(
    kind: EntityKind,
    code_anchors: &[CodeAnchorEvidence],
    verifiers: &[VerifierEvidence],
    gap_count: usize,
    realizers: &Realizers,
) -> ObligationStatus {
    let has_unresolved =
        code_anchors.iter().any(|c| !c.resolved) || verifiers.iter().any(|v| !v.resolved);
    let has_drifted = code_anchors
        .iter()
        .any(|c| c.pin_state == Some(AnchorPinStatus::Drifted))
        || verifiers
            .iter()
            .any(|v| v.pin_state == Some(AnchorPinStatus::Drifted));
    if has_unresolved || has_drifted {
        return ObligationStatus::Broken;
    }

    let missing = verifiers.is_empty() && gap_count == 0;
    if missing && !realizers.covered && realizers.broken {
        return ObligationStatus::Broken;
    }
    if code_anchors.is_empty() {
        return ObligationStatus::Missing;
    }
    if missing {
        return if realizers.covered {
            ObligationStatus::Indirect
        } else {
            ObligationStatus::Missing
        };
    }
    if gap_count > 0 {
        return if verifiers.is_empty() {
            ObligationStatus::GapDeclared
        } else {
            ObligationStatus::Partial
        };
    }
    let verifiers_all_broad = verifiers.iter().all(|v| {
        matches!(
            v.kind,
            ObligationVerifierKind::File | ObligationVerifierKind::Helper
        )
    });
    let op_code_all_non_callable = kind == EntityKind::Operation
        && !code_anchors.is_empty()
        && code_anchors.iter().all(|c| c.non_callable_type);
    if verifiers_all_broad || op_code_all_non_callable {
        return ObligationStatus::BroadOnly;
    }
    ObligationStatus::Linked
}
