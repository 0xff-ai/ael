//! Per-claim evidence ledger (`ael vet --section obligations`).
//!
//! Collects one inspectable row for every `Requirement`, `Constraint`, `Invariant`, and
//! `Operation` with orthogonal code-realization, verifier-kind, gap, and pin fields, plus a
//! strict exhaustive precedence status that never claims semantic proof.

use std::collections::BTreeSet;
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
/// Ordered by audit precedence: `Broken` > `Missing` > `GapDeclared` > `Partial` > `BroadOnly` > `Linked`.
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
    /// Resolved verifiers with zero gaps, where all verifiers are whole-file/helper-only
    /// or an operation's code anchors point only to non-callable types.
    BroadOnly,
    /// Structurally linked to resolved code realization and at least one runnable test,
    /// label, or proof verifier with zero gaps (structural linkage only, not semantic proof).
    Linked,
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
    label_span: Option<&ael_ast::LabelSpan>,
) -> Option<AnchorPinStatus> {
    if owner.kind == EntityKind::Component {
        return None;
    }
    let Some(pin) = pin else {
        return Some(AnchorPinStatus::Unavailable);
    };
    match code {
        CodeRef::Symbol(sym_ref) => {
            let span = span?;
            let Some(entry) = pin
                .entities
                .get(owner)
                .and_then(|e| e.signatures.get(&sym_ref.name))
            else {
                return Some(AnchorPinStatus::Unpinned);
            };
            let hash = crate::drift::signature_hash(span, pin.scheme);
            Some(if entry.file != span.file.as_str() {
                AnchorPinStatus::Unpinned
            } else if entry.signature_hash != hash {
                AnchorPinStatus::Drifted
            } else {
                AnchorPinStatus::Match
            })
        }
        CodeRef::Label(lbl) => {
            let span = label_span?;
            let Some(entry) = pin.entities.get(owner).and_then(|e| e.labels.get(&lbl.tag)) else {
                return Some(AnchorPinStatus::Unpinned);
            };
            Some(
                if span
                    .scope_hash
                    .as_deref()
                    .is_some_and(|h| entry.scope_hashes.iter().any(|p| p == h))
                {
                    AnchorPinStatus::Match
                } else {
                    AnchorPinStatus::Drifted
                },
            )
        }
        CodeRef::File(_) | CodeRef::Glob(_) | CodeRef::Package(_) => None,
    }
}

fn verifier_pin(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    verifier: &VerifierRef,
    span: Option<&ael_ast::SymbolSpan>,
    label_span: Option<&ael_ast::LabelSpan>,
) -> Option<AnchorPinStatus> {
    let Some(pin) = pin else {
        return Some(AnchorPinStatus::Unavailable);
    };
    match verifier {
        VerifierRef::Symbol(sym_ref) => {
            let span = span?;
            let Some(entry) = pin
                .entities
                .get(entity)
                .and_then(|e| e.verifier_symbols.get(&sym_ref.name))
            else {
                return Some(AnchorPinStatus::Unpinned);
            };
            let sig_hash = crate::drift::signature_hash(span, pin.scheme);
            let body_hash = span.body_hash().map(str::to_owned);
            Some(if entry.file != span.file.as_str() {
                AnchorPinStatus::Unpinned
            } else if entry.signature_hash != sig_hash || entry.body_hash != body_hash {
                AnchorPinStatus::Drifted
            } else {
                AnchorPinStatus::Match
            })
        }
        VerifierRef::Label(lbl) => {
            let span = label_span?;
            let Some(entry) = pin
                .entities
                .get(entity)
                .and_then(|e| e.labels.get(&lbl.tag))
            else {
                return Some(AnchorPinStatus::Unpinned);
            };
            Some(
                if span
                    .scope_hash
                    .as_deref()
                    .is_some_and(|h| entry.scope_hashes.iter().any(|p| p == h))
                {
                    AnchorPinStatus::Match
                } else {
                    AnchorPinStatus::Drifted
                },
            )
        }
        VerifierRef::File(file_ref) => {
            let path = normalize_repo_path(&file_ref.path);
            let Some(entry) = pin
                .entities
                .get(entity)
                .and_then(|e| e.verifier_files.get(path.as_ref()))
            else {
                return Some(AnchorPinStatus::Unpinned);
            };
            let live_hash = bound.file_content_hash(path.as_ref());
            Some(match live_hash {
                Some(h) if h == entry.content_hash => AnchorPinStatus::Match,
                Some(_) => AnchorPinStatus::Drifted,
                None => AnchorPinStatus::Unpinned,
            })
        }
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
                            let pin_state = code_anchor_pin(pin, owner, code, Some(span), None);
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
                    if let Some(span) = matches.first().filter(|_| matches.len() == 1) {
                        let pin_state = code_anchor_pin(pin, owner, code, None, Some(span));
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
    let scoped_files = bound.owned_files_for_entity(entity);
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
                            verifier_pin(bound, pin, entity, verifier, Some(span), None);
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
                        verifier_kind: ObligationVerifierKind::TestEntry,
                        resolved: false,
                        pin_state: None,
                    }),
                }
            }
            VerifierRef::Label(lbl) => {
                let matches = index.resolve_label(scoped_files, &lbl.tag);
                if let Some(span) = matches.first().filter(|_| matches.len() == 1) {
                    let pin_state = verifier_pin(bound, pin, entity, verifier, None, Some(span));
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
                    .then(|| verifier_pin(bound, pin, entity, verifier, None, None))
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

fn classify_obligation(
    kind: EntityKind,
    code_anchors: &[ObligationCodeAnchor],
    verifiers: &[ObligationVerifierRow],
    gaps: &[String],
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

    // 2. Missing: missing code realization OR zero verifiers and zero gaps.
    let missing_code = code_anchors.is_empty();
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

    // 5. BroadOnly: zero gaps, but all verifiers are whole-file/helper-only OR an Operation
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

    // 6. Linked: structurally bound to resolved code realization and runnable/label/proof verifier.
    (
        ObligationStatus::Linked,
        "structurally linked to code and verifier (tests not executed; not semantic proof)"
            .to_owned(),
    )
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
    let subjects: BTreeSet<&EntityKey> = if focus.is_empty() {
        graph.entities.keys().collect()
    } else {
        graph
            .applicable_subjects(graph.entities.keys().filter(|key| {
                graph
                    .owning_component(key)
                    .is_some_and(|owner| focus.contains(owner.id.as_str()))
            }))
            .into_iter()
            .collect()
    };

    let mut rows = Vec::new();
    for key in subjects {
        if !EntityKind::OBLIGATIONS.contains(&key.kind) {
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
        let code_anchors = collect_code_anchors(bound, pin, &realized_by);
        let verifiers = collect_verifiers(bound, pin, key);
        let gaps: Vec<String> = graph
            .impl_bindings
            .get(key)
            .map(|b| b.gaps.iter().map(|g| g.reason.clone()).collect())
            .unwrap_or_default();

        let (status, status_note) = classify_obligation(key.kind, &code_anchors, &verifiers, &gaps);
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
        });
    }

    rows.sort_by(|a, b| {
        a.status
            .cmp(&b.status)
            .then_with(|| a.entity.cmp(&b.entity))
    });
    rows
}
