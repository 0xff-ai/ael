//! Evidence shared by challenge and change impact.

use std::collections::{BTreeSet, HashMap};

use ael_ast::normalize_repo_path;
use ael_model::{CodeRef, EdgeRel, EntityKey, EntityKind, Graph, Pinfile, VerifierRef};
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
    /// Structurally linked to resolved code realization and at least one runnable test
    /// or label verifier with zero gaps (structural linkage only, not semantic proof).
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
    /// Direct verifiers are all runnable test entries or labels (and an operation's code
    /// anchors are callable).
    Targeted,
    /// Direct evidence mixes broad and targeted verifier kinds.
    Mixed,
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

pub(crate) struct ObligationRow {
    pub entity: EntityKey,
    pub status: ObligationStatus,
    pub status_note: &'static str,
    pub code_anchors: Vec<ObligationCodeAnchor>,
    pub verifiers: Vec<ObligationVerifierRow>,
    pub gap_count: usize,
    pub evidence_precision: EvidencePrecision,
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

fn format_symbol_ref(s: &ael_model::SymbolRef) -> String {
    match &s.file {
        Some(f) => format!("impl.symbol({:?}, {:?})", s.name, f),
        None => format!("impl.symbol({:?})", s.name),
    }
}

fn format_code_ref(code: &CodeRef) -> String {
    match code {
        CodeRef::Symbol(s) => format_symbol_ref(s),
        CodeRef::File(f) => format!("impl.file({:?})", f.path),
        CodeRef::Label(l) => format!("impl.label({:?})", l.tag),
        CodeRef::Glob(g) => format!("impl.glob({:?})", g.pattern),
        CodeRef::Package(p) => format!("impl.package({:?})", p.name),
    }
}

fn format_verifier_ref(verifier: &VerifierRef) -> String {
    match verifier {
        VerifierRef::Symbol(s) => format_symbol_ref(s),
        VerifierRef::File(f) => format!("impl.file({:?})", f.path),
        VerifierRef::Label(l) => format!("impl.label({:?})", l.tag),
    }
}

fn collect_code_anchors(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    owner: &EntityKey,
) -> Vec<ObligationCodeAnchor> {
    let Some(binding) = bound.graph().impl_bindings.get(owner) else {
        return Vec::new();
    };
    let index = bound.index();
    let mut rows = Vec::new();
    let scoped_files = bound.owned_files_for_entity(owner);
    for code in &binding.code {
        let (file, line_start, resolved, non_callable_type, pin_state) = match code {
            CodeRef::Symbol(sym_ref) => {
                match AnchorResolution::resolve_scoped_ref(index, scoped_files, sym_ref).0 {
                    AnchorResolution::Unique(span) => (
                        Some(span.file.to_string()),
                        Some(span.start_line()),
                        true,
                        !span.kind().is_callable(),
                        crate::drift::pin::compare_code_symbol_pin(pin, owner, span),
                    ),
                    _ => (sym_ref.file.clone(), None, false, false, None),
                }
            }
            CodeRef::Label(lbl) => {
                let matches = index.resolve_label(scoped_files, &lbl.tag);
                match matches.first() {
                    Some(span) => (
                        Some(span.file.to_string()),
                        Some(span.line),
                        true,
                        false,
                        if owner.kind == EntityKind::Component {
                            None
                        } else {
                            crate::drift::pin::compare_label_pin(pin, owner, &lbl.tag, &matches)
                        },
                    ),
                    None => (None, None, false, false, None),
                }
            }
            CodeRef::File(f) => {
                let path = normalize_repo_path(&f.path);
                let resolved = bound.repo_files().contains(path.as_ref());
                (Some(path.into_owned()), None, resolved, false, None)
            }
            CodeRef::Glob(g) => (
                Some(g.pattern.clone()),
                None,
                bound.repo_files().any_match(&g.pattern),
                false,
                None,
            ),
            CodeRef::Package(_) => (None, None, true, false, None),
        };
        rows.push(ObligationCodeAnchor {
            owner_entity: owner.clone(),
            anchor: format_code_ref(code),
            file,
            line_start,
            resolved,
            non_callable_type,
            pin_state,
        });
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
        let (file, line_start, verifier_kind, resolved, pin_state) = match verifier {
            VerifierRef::Symbol(sym_ref) => {
                match AnchorResolution::resolve_verification(index, sym_ref).0 {
                    AnchorResolution::Unique(span) => (
                        Some(span.file.to_string()),
                        Some(span.start_line()),
                        if span.is_test_entry() {
                            ObligationVerifierKind::TestEntry
                        } else {
                            ObligationVerifierKind::Helper
                        },
                        true,
                        crate::drift::pin::compare_verifier_symbol_pin(pin, entity, span),
                    ),
                    _ => (
                        sym_ref.file.clone(),
                        None,
                        ObligationVerifierKind::Unknown,
                        false,
                        None,
                    ),
                }
            }
            VerifierRef::Label(lbl) => {
                let matches = index.resolve_label(&scoped_files, &lbl.tag);
                match matches.first() {
                    Some(span) => (
                        Some(span.file.to_string()),
                        Some(span.line),
                        ObligationVerifierKind::Label,
                        true,
                        crate::drift::pin::compare_label_pin(pin, entity, &lbl.tag, &matches),
                    ),
                    None => (None, None, ObligationVerifierKind::Label, false, None),
                }
            }
            VerifierRef::File(file_ref) => {
                let path = normalize_repo_path(&file_ref.path);
                let resolved = bound.repo_files().contains(path.as_ref());
                let pin_state = if resolved {
                    crate::drift::pin::compare_verifier_file_pin(bound, pin, entity, &path)
                } else {
                    None
                };
                (
                    Some(path.into_owned()),
                    None,
                    ObligationVerifierKind::File,
                    resolved,
                    pin_state,
                )
            }
        };
        rows.push(ObligationVerifierRow {
            anchor: format_verifier_ref(verifier),
            file,
            line_start,
            purpose: verifier.purpose().map(str::to_owned),
            verifier_kind,
            resolved,
            pin_state,
        });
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
    let targeted = |v: &ObligationVerifierRow| {
        matches!(
            v.verifier_kind,
            ObligationVerifierKind::TestEntry | ObligationVerifierKind::Label
        )
    };
    let has_targeted_verifier = verifiers.iter().any(targeted);
    let has_broad_verifier = !verifiers.iter().all(targeted);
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

#[derive(Default)]
struct Realizers {
    covered: bool,
    broken: bool,
}

fn classify_obligation(
    kind: EntityKind,
    code_anchors: &[ObligationCodeAnchor],
    verifiers: &[ObligationVerifierRow],
    gap_count: usize,
    realizers: &Realizers,
) -> (ObligationStatus, &'static str) {
    // Broken: unresolved anchor/verifier OR drifted pin (fresh Unpinned is NOT broken).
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
        return (ObligationStatus::Broken, note);
    }

    let missing = verifiers.is_empty() && gap_count == 0;
    if missing && !realizers.covered && realizers.broken {
        return (
            ObligationStatus::Broken,
            "no direct evidence and only broken or missing evidence on realizing operations",
        );
    }
    if code_anchors.is_empty() {
        let reason = if missing {
            "no code realization and no verifier or declared gap"
        } else {
            "no code realization bound"
        };
        return (ObligationStatus::Missing, reason);
    }
    if missing {
        return if realizers.covered {
            (
                ObligationStatus::Indirect,
                "verified through a realizing operation or flow",
            )
        } else {
            (ObligationStatus::Missing, "no verifier or declared gap")
        };
    }
    if gap_count > 0 {
        return if verifiers.is_empty() {
            (ObligationStatus::GapDeclared, "explicit verification gap")
        } else {
            (ObligationStatus::Partial, "verifier with declared gaps")
        };
    }

    // BroadOnly: zero gaps, but all verifiers are whole-file/helper-only OR an Operation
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
        return (ObligationStatus::BroadOnly, note);
    }

    (ObligationStatus::Linked, "code and verifier resolved")
}

struct CachedEvidence {
    code_anchors: Vec<ObligationCodeAnchor>,
    verifiers: Vec<ObligationVerifierRow>,
    gap_count: usize,
}

pub(crate) fn collect_obligations(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    focus: &BTreeSet<String>,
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
        let realized_by = realizing_entities(graph, key);
        for owner in realized_by.iter().chain([key]) {
            cache
                .entry(owner.clone())
                .or_insert_with(|| CachedEvidence {
                    code_anchors: collect_code_anchors(bound, pin, owner),
                    verifiers: collect_verifiers(bound, pin, owner),
                    gap_count: graph.impl_bindings.get(owner).map_or(0, |b| b.gaps.len()),
                });
        }
        // Code is shared across realizers. Verifiers and gaps belong to the obligation itself.
        let mut code_anchors = Vec::new();
        let verifiers = &cache[key].verifiers;
        let gap_count = cache[key].gap_count;
        let mut realizers = Realizers::default();
        for realizer in realized_by {
            let evidence = &cache[&realizer];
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
                )
                .0
                {
                    ObligationStatus::Broken => realizers.broken = true,
                    ObligationStatus::Missing => {}
                    _ => realizers.covered = true,
                }
            }
        }
        let evidence_precision = compute_evidence_precision(key.kind, &code_anchors, verifiers);
        let (status, status_note) =
            classify_obligation(key.kind, &code_anchors, verifiers, gap_count, &realizers);
        rows.push(ObligationRow {
            entity: key.clone(),
            status,
            status_note,
            code_anchors,
            verifiers: verifiers.clone(),
            gap_count,
            evidence_precision,
        });
    }

    rows.sort_by(|a, b| {
        a.status
            .cmp(&b.status)
            .then_with(|| a.entity.cmp(&b.entity))
    });
    rows
}
