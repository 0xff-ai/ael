//! Per-claim evidence ledger (`ael vet --section obligations`).
//!
//! Collects one inspectable row for every `Requirement`, `Constraint`, `Invariant`, and
//! `Operation` with orthogonal code-realization, verifier-kind, gap, and pin fields, plus a
//! strict exhaustive precedence status that never claims semantic proof.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use ael_ast::normalize_repo_path;
use ael_model::{
    CodeRef, ConfigGateSpec, EdgeRel, EntityKey, EntityKind, Graph, ParsedBound, Pinfile,
    VerifierRef,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::anchor_recipe::AnchorPinStatus;
use crate::bound::{AnchorResolution, BoundWorkspace};

/// Exhaustive evidence-linkage status for an obligation row.
///
/// Ordered by audit precedence: `Broken` > `Missing` > `GapDeclared` > `Partial` > `Indirect` > `BroadOnly` > `Linked`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::Display,
    strum::AsRefStr,
    strum::EnumIter,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ObligationStatus {
    /// Any anchor or verifier is unresolved, or an existing pin has drifted.
    Broken,
    /// Missing code realization, or zero verifiers and zero declared gaps.
    Missing,
    /// Explicit declared `gaps` with zero verifiers.
    GapDeclared,
    /// At least one resolved verifier alongside explicit declared `gaps`.
    Partial,
    /// No direct verifier or gap on the requirement itself, but at least one operational or flow
    /// realizer carries non-missing verification evidence (provenance is kept per realizer).
    Indirect,
    /// Resolved verifiers with zero gaps, where all verifiers are whole-file/helper-only
    /// or an operation's code anchors point only to non-callable types.
    BroadOnly,
    /// Structurally linked to resolved code realization and at least one runnable test,
    /// label, or proof verifier with zero gaps (structural linkage only, not semantic proof).
    Linked,
}

/// Orthogonal precision of direct verifier evidence, independent of declared gaps.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::Display,
    strum::AsRefStr,
    strum::EnumIter,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum EvidencePrecision {
    /// No direct verifier is bound.
    #[default]
    None,
    /// Direct verifiers are only whole-file/helper anchors (or an operation's code anchors are
    /// solely non-callable type symbols).
    BroadOnly,
    /// Direct verifiers are all runnable test entries, labels, or proofs (and an operation's code
    /// anchors are callable).
    Targeted,
    /// Direct evidence mixes broad and targeted verifier kinds.
    Mixed,
}

impl super::VetReport {
    /// Count all matching rows, including both sides of an offset page.
    pub(super) fn set_obligations(
        &mut self,
        pages: &super::SectionPages,
        rows: Vec<ObligationRow>,
    ) {
        use strum::IntoEnumIterator as _;
        self.status_counts = ObligationStatus::iter().map(|s| (s, 0)).collect();
        self.precision_counts = EvidencePrecision::iter().map(|p| (p, 0)).collect();
        for row in &rows {
            *self.status_counts.get_mut(&row.status).unwrap() += 1;
            *self
                .precision_counts
                .get_mut(&row.evidence_precision)
                .unwrap() += 1;
        }
        self.obligations = pages.page("obligations", rows);
        self.omitted_status_counts = self.status_counts.clone();
        for row in &self.obligations.items {
            *self.omitted_status_counts.get_mut(&row.status).unwrap() -= 1;
        }
    }
}

/// Classification of one bound verifier anchor.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::Display,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ObligationVerifierKind {
    TestEntry,
    Helper,
    Label,
    File,
    Proof,
    Unknown,
}

/// Resolved or unresolved code realization anchor backing an obligation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ObligationCodeAnchor {
    pub owner_entity: EntityKey,
    pub anchor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_start: Option<usize>,
    pub resolved: bool,
    #[serde(default)]
    pub non_callable_type: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_state: Option<AnchorPinStatus>,
}

/// Resolved or unresolved verifier backing an obligation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ObligationVerifierRow {
    pub anchor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_start: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub verifier_kind: ObligationVerifierKind,
    pub resolved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_state: Option<AnchorPinStatus>,
}

/// Provenance-preserving evidence snapshot for one realizing entity (`Operation`, `Flow`, or
/// `Component`) of an obligation row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RealizerEvidenceRow {
    pub entity: EntityKey,
    pub kind: EntityKind,
    pub is_component_only: bool,
    pub status: Option<ObligationStatus>,
    pub evidence_precision: EvidencePrecision,
    pub code_anchors_count: usize,
    pub has_broken_code: bool,
    pub has_broken_verifier: bool,
    pub verifier_count: usize,
    pub gap_count: usize,
    pub verifiers: Vec<ObligationVerifierRow>,
    pub gaps: Vec<String>,
}

/// Aggregate coverage summary over an obligation row's realizers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RealizerCoverageSummary {
    pub total_operational_realizers: usize,
    pub covered_operational_realizers: usize,
    pub unverified_operational_realizers: usize,
    pub realizers_with_gaps: usize,
    pub realizers_with_broken_verifiers: usize,
    pub component_only_realizers: usize,
}

/// One row in the per-claim evidence ledger (`ael vet --section obligations`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ObligationRow {
    pub entity: EntityKey,
    pub kind: EntityKind,
    pub title: String,
    pub statement: String,
    pub status: ObligationStatus,
    pub status_note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<ParsedBound>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<ConfigGateSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumes: Vec<EntityKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub realized_by: Vec<EntityKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code_anchors: Vec<ObligationCodeAnchor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verifiers: Vec<ObligationVerifierRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<String>,
    #[serde(default)]
    pub evidence_precision: EvidencePrecision,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub realizer_evidence: Vec<RealizerEvidenceRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub realizer_summary: Option<RealizerCoverageSummary>,
}

fn realizing_entities(graph: &Graph, key: &EntityKey) -> Vec<EntityKey> {
    let mut set = BTreeSet::new();
    match key.kind {
        EntityKind::Operation => {
            set.insert(key.clone());
        }
        EntityKind::Requirement => {
            for edge in graph.incoming(key) {
                if edge.rel == EdgeRel::Satisfies {
                    set.insert(edge.src.clone());
                }
            }
        }
        EntityKind::Invariant => {
            for edge in graph.incoming(key) {
                if edge.rel == EdgeRel::Preserves {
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

fn format_code_ref(code: &CodeRef) -> String {
    match code {
        CodeRef::Symbol(s) => match &s.file {
            Some(f) => format!("impl.symbol({:?}, {:?})", s.name, f),
            None => format!("impl.symbol({:?})", s.name),
        },
        CodeRef::File(f) => format!("impl.file({:?})", f.path),
        CodeRef::Label(l) => format!("impl.label({:?})", l.tag),
        CodeRef::Glob(g) => format!("impl.glob({:?})", g.pattern),
        CodeRef::Package(p) => format!("impl.package({:?})", p.name),
    }
}

fn format_verifier_ref(verifier: &VerifierRef) -> String {
    match verifier {
        VerifierRef::Symbol(s) => match &s.file {
            Some(f) => format!("impl.symbol({:?}, {:?})", s.name, f),
            None => format!("impl.symbol({:?})", s.name),
        },
        VerifierRef::File(f) => format!("impl.file({:?})", f.path),
        VerifierRef::Label(l) => format!("impl.label({:?})", l.tag),
    }
}

fn is_proof_file(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("tla" | "lean" | "coq" | "v" | "dfy" | "als" | "smt2")
    )
}

fn code_anchor_pin(
    pin: Option<&Pinfile>,
    owner: &EntityKey,
    code: &CodeRef,
    span: Option<&ael_ast::SymbolSpan>,
    label_spans: &[&ael_ast::LabelSpan],
) -> Option<AnchorPinStatus> {
    if owner.kind == EntityKind::Component {
        return None;
    }
    match code {
        CodeRef::Symbol(_) => {
            let span = span?;
            crate::drift::pin::compare_code_symbol_pin(pin, owner, span)
        }
        CodeRef::Label(lbl) => {
            if label_spans.is_empty() {
                return None;
            }
            crate::drift::pin::compare_label_pin(pin, owner, &lbl.tag, label_spans)
        }
        CodeRef::File(_) | CodeRef::Glob(_) | CodeRef::Package(_) => None,
    }
}

fn collect_code_anchors(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    realizers: &[EntityKey],
) -> Vec<ObligationCodeAnchor> {
    let graph = bound.graph();
    let index = bound.index();
    let mut rows = Vec::new();
    for owner in realizers {
        let Some(binding) = graph.impl_bindings.get(owner) else {
            continue;
        };
        let scoped_files = bound.owned_files_for_entity(owner);
        for code in &binding.code {
            match code {
                CodeRef::Symbol(sym_ref) => {
                    let (res, _) =
                        AnchorResolution::resolve_scoped_ref(index, scoped_files, sym_ref);
                    match res {
                        AnchorResolution::Unique(span) => {
                            let non_callable = !span.kind().is_callable();
                            let pin_state = code_anchor_pin(pin, owner, code, Some(span), &[]);
                            rows.push(ObligationCodeAnchor {
                                owner_entity: owner.clone(),
                                anchor: format_code_ref(code),
                                file: Some(span.file.to_string()),
                                line_start: Some(span.start_line()),
                                resolved: true,
                                non_callable_type: non_callable,
                                pin_state,
                            });
                        }
                        _ => rows.push(ObligationCodeAnchor {
                            owner_entity: owner.clone(),
                            anchor: format_code_ref(code),
                            file: sym_ref.file.clone(),
                            line_start: None,
                            resolved: false,
                            non_callable_type: false,
                            pin_state: None,
                        }),
                    }
                }
                CodeRef::Label(lbl) => {
                    let matches = index.resolve_label(scoped_files, &lbl.tag);
                    if let Some(span) = matches.first() {
                        let pin_state = code_anchor_pin(pin, owner, code, None, &matches);
                        rows.push(ObligationCodeAnchor {
                            owner_entity: owner.clone(),
                            anchor: format_code_ref(code),
                            file: Some(span.file.to_string()),
                            line_start: Some(span.line),
                            resolved: true,
                            non_callable_type: false,
                            pin_state,
                        });
                    } else {
                        rows.push(ObligationCodeAnchor {
                            owner_entity: owner.clone(),
                            anchor: format_code_ref(code),
                            file: None,
                            line_start: None,
                            resolved: false,
                            non_callable_type: false,
                            pin_state: None,
                        });
                    }
                }
                CodeRef::File(f) => {
                    let path = normalize_repo_path(&f.path);
                    let resolved = bound.repo_files().contains(path.as_ref());
                    rows.push(ObligationCodeAnchor {
                        owner_entity: owner.clone(),
                        anchor: format_code_ref(code),
                        file: Some(path.into_owned()),
                        line_start: None,
                        resolved,
                        non_callable_type: false,
                        pin_state: None,
                    });
                }
                CodeRef::Glob(g) => {
                    let resolved = bound.repo_files().any_match(&g.pattern);
                    rows.push(ObligationCodeAnchor {
                        owner_entity: owner.clone(),
                        anchor: format_code_ref(code),
                        file: Some(g.pattern.clone()),
                        line_start: None,
                        resolved,
                        non_callable_type: false,
                        pin_state: None,
                    });
                }
                CodeRef::Package(_) => {
                    rows.push(ObligationCodeAnchor {
                        owner_entity: owner.clone(),
                        anchor: format_code_ref(code),
                        file: None,
                        line_start: None,
                        resolved: true,
                        non_callable_type: false,
                        pin_state: None,
                    });
                }
            }
        }
    }
    rows
}

fn collect_verifiers(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
) -> Vec<ObligationVerifierRow> {
    let graph = bound.graph();
    let index = bound.index();
    let scoped_files = bound.verifier_scoped_files(entity);
    let mut rows = Vec::new();
    for verifier in graph.verifier_refs(entity) {
        match verifier {
            VerifierRef::Symbol(sym_ref) => {
                let (res, _) = AnchorResolution::resolve_verification(index, sym_ref);
                match res {
                    AnchorResolution::Unique(span) => {
                        let verifier_kind = if span.is_test_entry() {
                            ObligationVerifierKind::TestEntry
                        } else {
                            ObligationVerifierKind::Helper
                        };
                        let pin_state =
                            crate::drift::pin::compare_verifier_symbol_pin(pin, entity, span);
                        rows.push(ObligationVerifierRow {
                            anchor: format_verifier_ref(verifier),
                            file: Some(span.file.to_string()),
                            line_start: Some(span.start_line()),
                            purpose: sym_ref.purpose.clone(),
                            verifier_kind,
                            resolved: true,
                            pin_state,
                        });
                    }
                    _ => rows.push(ObligationVerifierRow {
                        anchor: format_verifier_ref(verifier),
                        file: sym_ref.file.clone(),
                        line_start: None,
                        purpose: sym_ref.purpose.clone(),
                        verifier_kind: ObligationVerifierKind::Unknown,
                        resolved: false,
                        pin_state: None,
                    }),
                }
            }
            VerifierRef::Label(lbl) => {
                let matches = index.resolve_label(&scoped_files, &lbl.tag);
                if let Some(span) = matches.first() {
                    let pin_state =
                        crate::drift::pin::compare_label_pin(pin, entity, &lbl.tag, &matches);
                    rows.push(ObligationVerifierRow {
                        anchor: format_verifier_ref(verifier),
                        file: Some(span.file.to_string()),
                        line_start: Some(span.line),
                        purpose: lbl.purpose.clone(),
                        verifier_kind: ObligationVerifierKind::Label,
                        resolved: true,
                        pin_state,
                    });
                } else {
                    rows.push(ObligationVerifierRow {
                        anchor: format_verifier_ref(verifier),
                        file: None,
                        line_start: None,
                        purpose: lbl.purpose.clone(),
                        verifier_kind: ObligationVerifierKind::Label,
                        resolved: false,
                        pin_state: None,
                    });
                }
            }
            VerifierRef::File(file_ref) => {
                let path = normalize_repo_path(&file_ref.path);
                let resolved = bound.repo_files().contains(path.as_ref());
                let verifier_kind = if is_proof_file(path.as_ref()) {
                    ObligationVerifierKind::Proof
                } else {
                    ObligationVerifierKind::File
                };
                let pin_state = resolved
                    .then(|| {
                        crate::drift::pin::compare_verifier_file_pin(
                            bound,
                            pin,
                            entity,
                            path.as_ref(),
                        )
                    })
                    .flatten();
                rows.push(ObligationVerifierRow {
                    anchor: format_verifier_ref(verifier),
                    file: Some(path.into_owned()),
                    line_start: None,
                    purpose: file_ref.purpose.clone(),
                    verifier_kind,
                    resolved,
                    pin_state,
                });
            }
        }
    }
    rows
}

fn compute_evidence_precision(
    kind: EntityKind,
    code_anchors: &[ObligationCodeAnchor],
    verifiers: &[ObligationVerifierRow],
) -> EvidencePrecision {
    if verifiers.is_empty() {
        return EvidencePrecision::None;
    }
    let has_broad_verifier = verifiers.iter().any(|v| {
        matches!(
            v.verifier_kind,
            ObligationVerifierKind::File
                | ObligationVerifierKind::Helper
                | ObligationVerifierKind::Unknown
        )
    });
    let has_targeted_verifier = verifiers.iter().any(|v| {
        matches!(
            v.verifier_kind,
            ObligationVerifierKind::TestEntry
                | ObligationVerifierKind::Label
                | ObligationVerifierKind::Proof
        )
    });
    let op_code_all_non_callable = kind == EntityKind::Operation
        && !code_anchors.is_empty()
        && code_anchors.iter().all(|c| c.non_callable_type);
    match (has_broad_verifier, has_targeted_verifier) {
        (true, true) => EvidencePrecision::Mixed,
        (true, false) => EvidencePrecision::BroadOnly,
        (false, true) if !op_code_all_non_callable => EvidencePrecision::Targeted,
        _ => EvidencePrecision::BroadOnly,
    }
}

struct RequirementRealizerContext<'a> {
    summary: &'a RealizerCoverageSummary,
    evidence: &'a [RealizerEvidenceRow],
}

fn classify_obligation(
    kind: EntityKind,
    code_anchors: &[ObligationCodeAnchor],
    verifiers: &[ObligationVerifierRow],
    gaps: &[String],
    requirement_context: Option<&RequirementRealizerContext<'_>>,
) -> (ObligationStatus, String) {
    // 1. Broken: unresolved anchor/verifier OR drifted pin (fresh Unpinned is NOT broken).
    let has_unresolved =
        code_anchors.iter().any(|c| !c.resolved) || verifiers.iter().any(|v| !v.resolved);
    let has_drifted = code_anchors
        .iter()
        .any(|c| c.pin_state == Some(AnchorPinStatus::Drifted))
        || verifiers
            .iter()
            .any(|v| v.pin_state == Some(AnchorPinStatus::Drifted));
    if has_unresolved || has_drifted {
        let note = match (has_unresolved, has_drifted) {
            (true, true) => "unresolved anchor/verifier and drifted pin",
            (true, false) => "unresolved code anchor or verifier",
            (false, true) => "pinned signature, label, or verifier drifted",
            (false, false) => unreachable!(),
        };
        return (ObligationStatus::Broken, note.to_owned());
    }

    // Requirements without direct evidence whose every operational realizer is broken are
    // reported as Broken (rather than Indirect with a warning): no valid realizer evidence
    // survives to justify indirect linkage.
    if kind == EntityKind::Requirement
        && verifiers.is_empty()
        && gaps.is_empty()
        && let Some(ctx) = requirement_context
    {
        let operational: Vec<&RealizerEvidenceRow> = ctx
            .evidence
            .iter()
            .filter(|r| matches!(r.kind, EntityKind::Operation | EntityKind::Flow))
            .collect();
        let any_broken = operational.iter().any(|r| {
            r.has_broken_code || r.has_broken_verifier || r.status == Some(ObligationStatus::Broken)
        });
        if !operational.is_empty() && ctx.summary.covered_operational_realizers == 0 && any_broken {
            let note = if operational.iter().all(|r| {
                r.has_broken_code
                    || r.has_broken_verifier
                    || r.status == Some(ObligationStatus::Broken)
            }) {
                format!(
                    "no direct evidence; all {} operational realizer(s) have broken verification evidence",
                    operational.len()
                )
            } else {
                format!(
                    "no direct evidence; {} operational realizer(s) have broken verification evidence and none are validly verified",
                    operational
                        .iter()
                        .filter(|r| {
                            r.has_broken_code
                                || r.has_broken_verifier
                                || r.status == Some(ObligationStatus::Broken)
                        })
                        .count()
                )
            };
            return (ObligationStatus::Broken, note);
        }
    }

    // 2. Missing: missing code realization OR zero verifiers and zero gaps. For requirements,
    //    zero direct verifiers/gaps with covered operational/flow realizers is Indirect instead.
    let missing_code = code_anchors.is_empty();
    if kind == EntityKind::Requirement {
        let missing_evidence = verifiers.is_empty() && gaps.is_empty();
        let covered_operational =
            requirement_context.map_or(0, |ctx| ctx.summary.covered_operational_realizers);
        let has_indirect_evidence = missing_evidence && covered_operational > 0;
        if missing_code || (missing_evidence && !has_indirect_evidence) {
            let note = if missing_code {
                if missing_evidence {
                    "no code realization and no verifier or declared gap"
                } else {
                    "no code realization bound"
                }
            } else if requirement_context.is_some_and(|ctx| {
                ctx.summary.total_operational_realizers == 0
                    && ctx.summary.component_only_realizers > 0
            }) {
                "realized only by component glob(s); no operation or verifier evidence"
            } else {
                "no verifier or declared gap"
            };
            return (ObligationStatus::Missing, note.to_owned());
        }
    } else {
        let missing_evidence = verifiers.is_empty() && gaps.is_empty();
        if missing_code || missing_evidence {
            let note = match (missing_code, missing_evidence) {
                (true, true) => "no code realization and no verifier or declared gap",
                (true, false) => "no code realization bound",
                (false, true) => "no verifier or declared gap",
                (false, false) => unreachable!(),
            };
            return (ObligationStatus::Missing, note.to_owned());
        }
    }

    // 3. GapDeclared: explicit gaps, zero verifiers.
    if verifiers.is_empty() && !gaps.is_empty() {
        return (
            ObligationStatus::GapDeclared,
            "explicit verification gap declared; no bound verifier".to_owned(),
        );
    }

    // 4. Partial: at least one resolved verifier alongside explicit gaps.
    if !verifiers.is_empty() && !gaps.is_empty() {
        return (
            ObligationStatus::Partial,
            "partial verifier coverage alongside explicit gap(s)".to_owned(),
        );
    }

    // 5. Indirect: requirement with no direct verifier/gap but covered operational/flow
    //    realizer evidence (provenance remains on `realizer_evidence`).
    if kind == EntityKind::Requirement
        && verifiers.is_empty()
        && gaps.is_empty()
        && let Some(ctx) = requirement_context
        && ctx.summary.covered_operational_realizers > 0
    {
        let summary = ctx.summary;
        let mut note = format!(
            "Evidence through {}/{} operational realizers ({} unverified, {} with gaps)",
            summary.covered_operational_realizers,
            summary.total_operational_realizers,
            summary.unverified_operational_realizers,
            summary.realizers_with_gaps
        );
        if summary.realizers_with_broken_verifiers > 0 {
            note.push_str(&format!(
                "; {} with broken verifiers",
                summary.realizers_with_broken_verifiers
            ));
        }
        if summary.component_only_realizers > 0 {
            note.push_str(&format!(
                "; {} component-only realizer(s)",
                summary.component_only_realizers
            ));
        }
        return (ObligationStatus::Indirect, note);
    }

    // 6. BroadOnly: zero gaps, but all verifiers are whole-file/helper-only OR an Operation
    //    is anchored solely to non-callable type/module symbols.
    let verifiers_all_broad = verifiers.iter().all(|v| {
        matches!(
            v.verifier_kind,
            ObligationVerifierKind::File | ObligationVerifierKind::Helper
        )
    });
    let op_code_all_non_callable = kind == EntityKind::Operation
        && !code_anchors.is_empty()
        && code_anchors.iter().all(|c| c.non_callable_type);
    if verifiers_all_broad || op_code_all_non_callable {
        let note = match (op_code_all_non_callable, verifiers_all_broad) {
            (true, true) => {
                "operation anchored to non-callable type and whole-file/helper verifier only"
            }
            (true, false) => "operation anchored only to non-callable type symbol",
            (false, true) => "verified only by whole-file or non-entry helper anchor(s)",
            (false, false) => unreachable!(),
        };
        return (ObligationStatus::BroadOnly, note.to_owned());
    }

    // 7. Linked: structurally bound to resolved code realization and runnable/label/proof verifier.
    (
        ObligationStatus::Linked,
        "structurally linked to code and verifier (tests not executed; not semantic proof)"
            .to_owned(),
    )
}

#[derive(Debug, Clone, Default)]
struct CachedEvidence {
    code_anchors: Vec<ObligationCodeAnchor>,
    verifiers: Vec<ObligationVerifierRow>,
    gaps: Vec<String>,
}

fn cache_evidence(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    cache: &mut HashMap<EntityKey, CachedEvidence>,
    key: &EntityKey,
) {
    if cache.contains_key(key) {
        return;
    }
    let code_anchors = collect_code_anchors(bound, pin, std::slice::from_ref(key));
    let verifiers = collect_verifiers(bound, pin, key);
    let gaps = bound
        .graph()
        .impl_bindings
        .get(key)
        .map(|b| b.gaps.iter().map(|g| g.reason.clone()).collect())
        .unwrap_or_default();
    cache.insert(
        key.clone(),
        CachedEvidence {
            code_anchors,
            verifiers,
            gaps,
        },
    );
}

/// Collect the obligations evidence ledger across all four obligation kinds (`Requirement`,
/// `Constraint`, `Invariant`, `Operation`), optionally filtered by component focus and statuses.
pub(crate) fn collect_obligations(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    focus: &BTreeSet<String>,
    status_filter: &[ObligationStatus],
    touched: Option<&BTreeSet<EntityKey>>,
) -> Vec<ObligationRow> {
    let graph = bound.graph();
    let subjects = super::focused_subjects(graph, focus);
    let mut rows = Vec::new();
    let mut cache: HashMap<EntityKey, CachedEvidence> = HashMap::new();
    const LEDGER_KINDS: [EntityKind; 4] = [
        EntityKind::Requirement,
        EntityKind::Constraint,
        EntityKind::Invariant,
        EntityKind::Operation,
    ];
    for key in subjects {
        if !LEDGER_KINDS.contains(&key.kind) {
            continue;
        }
        if let Some(touched) = touched
            && !touched.contains(key)
        {
            continue;
        }
        let Some(entity) = graph.entities.get(key) else {
            continue;
        };
        let realized_by = realizing_entities(graph, key);
        for realizer in &realized_by {
            cache_evidence(bound, pin, &mut cache, realizer);
        }
        cache_evidence(bound, pin, &mut cache, key);

        // Direct code anchors remain the union across realizing entities (existing behavior),
        // while verifiers and gaps stay strictly direct to `key`.
        let mut code_anchors = Vec::new();
        for realizer in &realized_by {
            if let Some(evidence) = cache.get(realizer) {
                code_anchors.extend(evidence.code_anchors.iter().cloned());
            }
        }
        let key_evidence = cache.get(key).cloned().unwrap_or_default();
        let verifiers = key_evidence.verifiers;
        let gaps = key_evidence.gaps;

        let realizer_evidence: Vec<RealizerEvidenceRow> = realized_by
            .iter()
            .filter_map(|realizer| {
                let evidence = cache.get(realizer)?;
                let kind = realizer.kind;
                let is_component_only = kind == EntityKind::Component;
                let status = (!is_component_only).then(|| {
                    classify_obligation(
                        kind,
                        &evidence.code_anchors,
                        &evidence.verifiers,
                        &evidence.gaps,
                        None,
                    )
                    .0
                });
                let evidence_precision =
                    compute_evidence_precision(kind, &evidence.code_anchors, &evidence.verifiers);
                let has_broken_code = evidence
                    .code_anchors
                    .iter()
                    .any(|c| !c.resolved || c.pin_state == Some(AnchorPinStatus::Drifted));
                let has_broken_verifier = evidence
                    .verifiers
                    .iter()
                    .any(|v| !v.resolved || v.pin_state == Some(AnchorPinStatus::Drifted));
                Some(RealizerEvidenceRow {
                    entity: realizer.clone(),
                    kind,
                    is_component_only,
                    status,
                    evidence_precision,
                    code_anchors_count: evidence.code_anchors.len(),
                    has_broken_code,
                    has_broken_verifier,
                    verifier_count: evidence.verifiers.len(),
                    gap_count: evidence.gaps.len(),
                    verifiers: evidence.verifiers.clone(),
                    gaps: evidence.gaps.clone(),
                })
            })
            .collect();

        let realizer_summary = (!realizer_evidence.is_empty()).then(|| {
            let total_operational_realizers = realizer_evidence
                .iter()
                .filter(|r| matches!(r.kind, EntityKind::Operation | EntityKind::Flow))
                .count();
            let covered_operational_realizers = realizer_evidence
                .iter()
                .filter(|r| {
                    matches!(r.kind, EntityKind::Operation | EntityKind::Flow)
                        && !matches!(
                            r.status,
                            Some(ObligationStatus::Missing | ObligationStatus::Broken)
                        )
                        && (r.verifier_count > 0 || r.gap_count > 0)
                })
                .count();
            RealizerCoverageSummary {
                total_operational_realizers,
                covered_operational_realizers,
                unverified_operational_realizers: total_operational_realizers
                    .saturating_sub(covered_operational_realizers),
                realizers_with_gaps: realizer_evidence.iter().filter(|r| r.gap_count > 0).count(),
                realizers_with_broken_verifiers: realizer_evidence
                    .iter()
                    .filter(|r| r.has_broken_verifier)
                    .count(),
                component_only_realizers: realizer_evidence
                    .iter()
                    .filter(|r| r.is_component_only)
                    .count(),
            }
        });
        let requirement_context = if key.kind == EntityKind::Requirement {
            realizer_summary
                .as_ref()
                .map(|summary| RequirementRealizerContext {
                    summary,
                    evidence: &realizer_evidence,
                })
        } else {
            None
        };

        let evidence_precision = compute_evidence_precision(key.kind, &code_anchors, &verifiers);
        let (status, status_note) = classify_obligation(
            key.kind,
            &code_anchors,
            &verifiers,
            &gaps,
            requirement_context.as_ref(),
        );
        if !status_filter.is_empty() && !status_filter.contains(&status) {
            continue;
        }

        let assumes: Vec<EntityKey> = graph
            .outgoing(key)
            .iter()
            .filter(|e| e.rel == EdgeRel::Assumes)
            .map(|e| e.dst.clone())
            .collect();

        rows.push(ObligationRow {
            entity: key.clone(),
            kind: key.kind,
            title: entity.title.clone(),
            statement: entity.statement.clone(),
            status,
            status_note,
            bounds: graph.bounds_for_entity(key),
            when: graph.entity_config_gates(key),
            assumes,
            realized_by,
            code_anchors,
            verifiers,
            gaps,
            evidence_precision,
            realizer_evidence,
            realizer_summary,
        });
    }

    rows.sort_by(|a, b| {
        a.status
            .cmp(&b.status)
            .then_with(|| a.entity.cmp(&b.entity))
    });
    rows
}
