//! Informational questions about declared obligations and their supporting evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::normalize_repo_path;
use ael_model::views::contract::UnverifiedGap;
use ael_model::{EdgeRel, EntityKey, EntityKind, Graph, Regime, VerifierRef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::DepthAdvisory;
use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::target::file_declarations;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "rule")]
pub enum Question {
    #[serde(rename = "vet/no-transitions")]
    NoTransitions { entity: EntityKey },
    #[serde(rename = "vet/isolated-phase")]
    IsolatedPhase { entity: EntityKey, phase: String },
    #[serde(rename = "vet/unconnected-state")]
    UnconnectedState { entity: EntityKey },
    #[serde(rename = "vet/invariant-without-evidence")]
    InvariantWithoutEvidence { entity: EntityKey },
    #[serde(rename = "vet/unresolved-verifier")]
    UnresolvedVerifier { entity: EntityKey },
    #[serde(rename = "vet/missing-file-purpose")]
    MissingFilePurpose { entity: EntityKey, file: String },
    #[serde(rename = "vet/sole-file-evidence")]
    SoleFileEvidence { file: String, obligations: usize },
}

impl Question {
    /// Slug and one-sentence statement of every `vet/*` advisory, matching
    /// [`super::DepthAdvisory::TABLE`]. `ael doc` reads this table.
    pub const TABLE: [(&'static str, &'static str); 9] = [
        (
            "vet/missing-file-purpose",
            "A whole-file verifier lacks a purpose. Identify the assertion that supports the claim.",
        ),
        (
            "vet/missing-symbol-purpose",
            "A symbol anchor lacks a purpose. Explain which part of the claim the symbol supports.",
        ),
        (
            "vet/unverified-entity",
            "The entity has no bound verifier. Check for a declared gap with `ael vet --section gaps`.",
        ),
        (
            "vet/unconnected-state",
            "The component has operations but no reads, writes, transitions or derivations connect this state.",
        ),
        (
            "vet/invariant-without-evidence",
            "The invariant has neither a bound verifier nor a declared verification gap.",
        ),
        (
            "vet/unresolved-verifier",
            "A bound verifier does not resolve. Run `ael check` to locate the broken binding.",
        ),
        (
            "vet/non-public-code",
            "A code binding names a non-public declaration. Renaming it breaks the binding. Keep it only if it represents the component boundary.",
        ),
        (
            "vet/whole-file-tests",
            "A verifier binds a file with indexed tests. Adding a test changes the whole-file pin. Use `ael scan --anchors --path <file>` to bind the relevant tests by name.",
        ),
        (
            "vet/sole-file-evidence",
            "One whole file supplies all evidence for a claim where symbol anchors exist, or without a stated purpose. Compare its assertions with `ael vet --section evidence`.",
        ),
    ];
}

/// The guarantee an author associates with a file. Resolution cannot establish entailment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileClaim {
    pub entity: EntityKey,
    pub statement: String,
    pub description: Option<String>,
    pub scope: Vec<EntityKey>,
    /// Regimes in which the guarantee holds; any one is enough. Empty means it always holds.
    pub holds_in: BTreeSet<Regime>,
    pub assumes: Vec<EntityKey>,
    pub pre: Vec<String>,
    pub post: Vec<String>,
    pub errors: BTreeMap<String, String>,
    pub purposes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileEvidence {
    pub file: String,
    pub claims: Vec<FileClaim>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BindingAdvisory {
    NonPublicCode {
        entity: EntityKey,
        file: String,
        symbol: String,
    },
    WholeFileTests {
        entity: EntityKey,
        file: String,
    },
}

impl BindingAdvisory {
    fn collect(bound: &BoundWorkspace<'_>, subjects: &BTreeSet<&EntityKey>) -> Vec<Self> {
        let graph = bound.graph();
        let mut findings = BTreeSet::new();
        for &key in subjects {
            for reference in graph.symbol_refs(key) {
                if let (AnchorResolution::Unique(span), _) =
                    bound.resolve_symbol_for(key, reference)
                    && !span.is_public()
                {
                    findings.insert(Self::NonPublicCode {
                        entity: key.clone(),
                        file: span.file.to_string(),
                        symbol: span.qualified.to_string(),
                    });
                }
            }
            for verifier in graph.verifier_refs(key) {
                if let VerifierRef::File(anchor) = verifier
                    && file_declarations(bound.index(), &anchor.path, true)
                        .any(ael_ast::SymbolSpan::is_test_entry)
                {
                    findings.insert(Self::WholeFileTests {
                        entity: key.clone(),
                        file: normalize_repo_path(&anchor.path).into_owned(),
                    });
                }
            }
        }
        findings.into_iter().collect()
    }
}

pub(super) struct Review {
    pub binding_advisories: Vec<BindingAdvisory>,
    pub gaps: Vec<UnverifiedGap>,
    pub questions: Vec<Question>,
    pub evidence: Vec<FileEvidence>,
    pub advisories: Vec<DepthAdvisory>,
}

impl Review {
    pub fn collect(bound: &BoundWorkspace<'_>, focus: &BTreeSet<String>) -> Self {
        let graph = bound.graph();
        let subjects = if focus.is_empty() {
            graph.entities.keys().collect()
        } else {
            graph.applicable_subjects(graph.entities.keys().filter(|key| {
                graph
                    .owning_component(key)
                    .is_some_and(|owner| focus.contains(owner.id.as_str()))
            }))
        };
        let mut questions = Vec::new();
        let advisories = DepthAdvisory::collect(graph, &subjects);
        for advisory in &advisories {
            questions.push(match advisory {
                DepthAdvisory::NoTransitions { entity } => Question::NoTransitions {
                    entity: entity.clone(),
                },
                DepthAdvisory::IsolatedPhase { entity, phase } => Question::IsolatedPhase {
                    entity: entity.clone(),
                    phase: phase.clone(),
                },
                DepthAdvisory::CatchallComponent { .. } => continue,
            });
        }
        let unresolved = bound.unresolved_verifier_entities();
        let mut files = BTreeMap::<String, (Vec<FileClaim>, bool)>::new();
        for &key in &subjects {
            match key.kind {
                EntityKind::Invariant
                    if !graph.has_verifiers_for(key) && !graph.has_declared_gaps_for(key) =>
                {
                    questions.push(Question::InvariantWithoutEvidence {
                        entity: key.clone(),
                    })
                }
                EntityKind::Invariant if unresolved.contains(key) => {
                    questions.push(Question::UnresolvedVerifier {
                        entity: key.clone(),
                    })
                }
                EntityKind::State if unconnected(graph, key) => {
                    questions.push(Question::UnconnectedState {
                        entity: key.clone(),
                    })
                }
                _ => {}
            }
            if let Some((file, claim, all_purposed)) = file_claim(graph, key, &mut questions) {
                let entry = files.entry(file).or_insert_with(|| (Vec::new(), true));
                entry.0.push(claim);
                entry.1 &= all_purposed;
            }
        }
        let evidence = files
            .into_iter()
            .map(|(file, (claims, all_purposed))| {
                // Non-AST test files (.tcl, .sh, .sql) expose no symbols
                // anchors, so whole-file bindings with explicit purposes are already as
                // narrow as AEL can anchor.
                if ael_langs::builtins()
                    .language_for_path(Path::new(&file))
                    .is_some()
                    || !all_purposed
                {
                    questions.push(Question::SoleFileEvidence {
                        file: file.clone(),
                        obligations: claims.len(),
                    });
                }
                FileEvidence { file, claims }
            })
            .collect();
        Self {
            binding_advisories: BindingAdvisory::collect(bound, &subjects),
            gaps: UnverifiedGap::collect(graph, subjects),
            questions,
            evidence,
            advisories,
        }
    }
}

fn unconnected(graph: &Graph, key: &EntityKey) -> bool {
    graph.owning_component(key).is_some_and(|owner| {
        graph
            .incoming(&owner)
            .iter()
            .any(|e| e.rel == EdgeRel::Owner && e.src.kind == EntityKind::Operation)
    }) && !graph
        .incoming(key)
        .iter()
        .chain(graph.outgoing(key))
        .any(|e| {
            matches!(
                e.rel,
                EdgeRel::Reads | EdgeRel::Writes | EdgeRel::Transitions | EdgeRel::DerivedFrom
            )
        })
}

fn file_claim(
    graph: &Graph,
    key: &EntityKey,
    questions: &mut Vec<Question>,
) -> Option<(String, FileClaim, bool)> {
    let mut file = None;
    let mut purposes = BTreeSet::new();
    let mut all_purposed = true;
    let mut eligible = EntityKind::OBLIGATIONS.contains(&key.kind);
    // Even mixed evidence needs a question for each file binding without a purpose.
    for verifier in graph.verifier_refs(key) {
        let VerifierRef::File(anchor) = verifier else {
            eligible = false;
            continue;
        };
        let path = normalize_repo_path(&anchor.path);
        match anchor.purpose.as_deref().map(str::trim) {
            None | Some("") => {
                all_purposed = false;
                questions.push(Question::MissingFilePurpose {
                    entity: key.clone(),
                    file: path.to_string(),
                });
            }
            Some(purpose) => {
                purposes.insert(purpose);
            }
        }
        if let Some(first) = &file {
            eligible &= first == &path;
        } else {
            file = Some(path);
        }
    }
    if !eligible {
        return None;
    }
    let file = file?.into_owned();
    let entity = &graph.entities[key];
    let (pre, post, errors) = entity
        .as_operation()
        .map(|op| (op.pre.clone(), op.post.clone(), op.errors.clone()))
        .unwrap_or_default();
    let targets = |rel| {
        graph
            .outgoing(key)
            .iter()
            .filter(|edge| edge.rel == rel)
            .map(|edge| edge.dst.clone())
            .collect()
    };
    Some((
        file,
        FileClaim {
            entity: key.clone(),
            statement: entity.statement.clone(),
            description: entity.description.clone(),
            scope: targets(EdgeRel::Scope),
            holds_in: entity.holds_in().clone(),
            assumes: targets(EdgeRel::Assumes),
            pre,
            post,
            errors,
            purposes: purposes.into_iter().map(str::to_owned).collect(),
        },
        all_purposed,
    ))
}
