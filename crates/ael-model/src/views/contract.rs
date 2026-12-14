//! Pure-Rust file-local edit contract wire DTOs shared between `ael-engine` and `ael-wasm`.

mod scope;

pub use scope::{OwnerScope, ScopedRules};
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::reference_ids;
use crate::entity::{ConfigGate, Effect, EntityKey, EntityKind};
use crate::graph::{EdgeRel, Graph, ParsedBound};
use crate::views::dependency::DependencyDto;
use crate::views::history::HistoryAssumption;
use crate::views::map::CorpusStatus;

/// Edit contracts and per-file errors in request order.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EditContractBatch {
    pub corpus_status: CorpusStatus,
    pub items: Vec<EditContractItem>,
}

/// Single item in an [`EditContractBatch`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum EditContractItem {
    Ok {
        file: String,
        contract: Box<EditContract>,
    },
    Error {
        file: String,
        error: ItemError,
    },
}

/// Per-item error payload shared by batch contract and history reports.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ItemError {
    pub code: ItemErrorCode,
    pub message: String,
}

impl ItemError {
    #[must_use]
    pub fn new(code: ItemErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn workspace(error: impl std::fmt::Display) -> Self {
        Self::new(ItemErrorCode::WorkspaceError, error.to_string())
    }
}

/// Machine-readable error code for a failed item in a batch report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ItemErrorCode {
    OutsideRepo,
    InvalidPath,
    UnknownTarget,
    WorkspaceError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UnverifiedGap {
    pub entity: String,
    pub reason: String,
    pub partial: bool,
}

impl UnverifiedGap {
    pub fn collect<'a>(
        graph: &Graph,
        subjects: impl IntoIterator<Item = &'a EntityKey>,
    ) -> Vec<Self> {
        let mut gaps = Vec::new();
        for key in subjects {
            if let Some(binding) = graph.impl_bindings.get(key) {
                gaps.extend(binding.unverified.iter().map(|gap| Self {
                    entity: key.to_string(),
                    reason: gap.reason.clone(),
                    partial: binding.has_verifiers(),
                }));
            }
        }
        gaps
    }
}

/// Local obligations for a repository file or directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EditContract {
    pub kind: FileKind,
    pub exists: bool,
    pub owners: Vec<OwnerRef>,
    pub boundaries_enforced: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids: Vec<ForbidRuleDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden_effects: Vec<EffectForbidDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<DependencyDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<AnchoredSymbolDto>,
    /// Code attached to the whole file or a labeled section, independent of symbol ownership.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code_bindings: Vec<CodeBindingDto>,
    /// One body per operation, keyed by the IDs in `anchors` and `code_bindings`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub operations: BTreeMap<String, OperationContractDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<ScopedRuleDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<ScopedRuleDto>,
    /// One definition for each resolved assumption referenced by the file's invariants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumptions: Vec<HistoryAssumption>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verifiers: Vec<BoundVerifierDto>,
    /// Verifiers of the owning components and of the rules scoped to them. Filled only when no
    /// verifier covers this file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub component_verifiers: Vec<BoundVerifierDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unverified_gaps: Vec<UnverifiedGap>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub under_test: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DecisionRefDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<ContractNoteDto>,
    /// High-signal active pack records targeting entities in this file's contract.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linked_records: Vec<LinkedPackRecordDto>,
    /// Other entities in scope that the contract does not list, for `ael inspect`.
    #[serde(default, skip_serializing_if = "AlsoInScopeDto::is_empty")]
    pub also_in_scope: AlsoInScopeDto,
}

/// IDs of entities in scope beyond the contract's own sections, by kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AlsoInScopeDto {
    /// Operations of the owning components, and operations that local operations call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<String>,
    /// Invariants that scope, or are preserved by, anything in scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<String>,
    /// Constraints that scope, or are preserved by, anything in scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<String>,
    /// Decisions that govern anything in scope or are motivated by its rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<String>,
}

impl AlsoInScopeDto {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.groups().iter().all(|(_, ids)| ids.is_empty())
    }

    #[must_use]
    pub fn groups(&self) -> [(&'static str, &[String]); 4] {
        [
            ("Operations", &self.operations),
            ("Invariants", &self.invariants),
            ("Constraints", &self.constraints),
            ("Decisions", &self.decisions),
        ]
    }
}

/// Classification of a file or directory target in an [`EditContract`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FileKind {
    Directory,
    Source,
    Test,
    Other,
}

/// Owning component metadata for a file in an [`EditContract`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OwnerRef {
    pub entity: String,
    /// The most specific matching glob. Empty for anchor-only ownership.
    pub glob: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub primary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Forbidden dependency rule projected onto a file's edit contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ForbidRuleDto {
    pub target: String,
    pub declared_by: String,
    pub reason: Option<String>,
    pub per: Vec<String>,
}

/// Forbidden runtime effects projected onto a file's edit contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EffectForbidDto {
    pub entity: String,
    pub title: String,
    pub effects: Vec<Effect>,
}

impl EffectForbidDto {
    /// Include callers whose restrictions extend to a local operation or flow.
    /// Incoming step edges include error handlers.
    #[must_use]
    pub fn for_file(graph: &Graph, local: &BTreeSet<&EntityKey>) -> Vec<Self> {
        let mut reachable = BTreeSet::new();
        let mut pending: Vec<_> = local
            .iter()
            .copied()
            .filter(|key| matches!(key.kind, EntityKind::Operation | EntityKind::Flow))
            .collect();
        while let Some(key) = pending.pop() {
            if reachable.insert(key) {
                pending.extend(
                    graph
                        .incoming(key)
                        .iter()
                        .filter(|edge| {
                            matches!(
                                (&edge.rel, edge.src.kind),
                                (EdgeRel::Steps, EntityKind::Flow)
                                    | (EdgeRel::Calls, EntityKind::Operation)
                            )
                        })
                        .map(|edge| &edge.src),
                );
            }
        }

        reachable
            .into_iter()
            .filter_map(|key| {
                let entity = graph.entities.get(key)?;
                let effects = if let Some(op) = entity.as_operation() {
                    &op.effects
                } else {
                    &entity.as_flow()?.effects
                };
                (!effects.forbids.is_empty()).then(|| Self {
                    entity: key.to_string(),
                    title: entity.title.clone(),
                    effects: effects.forbids.iter().copied().collect(),
                })
            })
            .collect()
    }
}

/// A whole-file binding has no label and carries no implied signature or line number.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CodeBindingDto {
    pub entity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<CodeLabelDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CodeLabelDto {
    pub tag: String,
    pub line: usize,
}

/// Keep typed keys for graph traversal alongside the binding sites used by the reader.
#[derive(Default)]
pub struct FileBindings<'a> {
    pub entities: BTreeSet<&'a EntityKey>,
    pub sites: Vec<CodeBindingDto>,
}

impl<'a> FileBindings<'a> {
    pub fn bind(
        &mut self,
        entity: &'a EntityKey,
        label: Option<CodeLabelDto>,
        purpose: Option<&str>,
    ) {
        self.entities.insert(entity);
        self.sites.push(CodeBindingDto {
            entity: entity.to_string(),
            label,
            purpose: purpose.map(str::to_owned),
        });
    }
}

/// All bindings for one symbol, including distinct purposes declared by the same entity.
#[derive(Default)]
pub struct SymbolBindings<'a> {
    by_owner: BTreeMap<&'a EntityKey, Vec<&'a str>>,
}

impl<'a> SymbolBindings<'a> {
    pub fn bind(&mut self, owner: &'a EntityKey, purpose: Option<&'a str>) {
        let purposes = self.by_owner.entry(owner).or_default();
        if let Some(text) = purpose
            && !purposes.contains(&text)
        {
            purposes.push(text);
        }
    }

    pub fn owners(&self) -> impl Iterator<Item = &'a EntityKey> + '_ {
        self.by_owner.keys().copied()
    }

    /// Project declared bindings. A source index supplies the span, signature and lock state.
    #[must_use]
    pub fn anchor(&self, symbol: String) -> AnchoredSymbolDto {
        let entities: Vec<_> = self.owners().map(ToString::to_string).collect();
        let purposes = self
            .by_owner
            .iter()
            .filter(|(_, texts)| !texts.is_empty())
            .map(|(key, texts)| {
                (
                    key.to_string(),
                    texts.iter().copied().map(str::to_owned).collect(),
                )
            })
            .collect();
        AnchoredSymbolDto {
            symbol,
            lines: [0, 0],
            signature: None,
            lock_state: LockState::Unavailable,
            entities,
            purposes,
        }
    }
}

/// Source symbol anchored by one or more AEL entities in a file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AnchoredSymbolDto {
    pub symbol: String,
    /// Inclusive source lines, or `[0, 0]` for an explicit file binding without a source index.
    pub lines: [usize; 2],
    pub entities: Vec<String>,
    pub signature: Option<String>,
    pub lock_state: LockState,
    /// Distinct purposes per owner. An owner with no purpose has no entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub purposes: BTreeMap<String, Vec<String>>,
}

/// Signature lock status for an [`AnchoredSymbolDto`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum LockState {
    Unavailable,
    Match,
    Unlocked,
    SignatureChanged,
}

impl LockState {
    /// How the contract names this state next to a locked symbol.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unavailable => "no lock file",
            Self::Match => "signature locked",
            Self::Unlocked => "not in the lock yet",
            Self::SignatureChanged => "signature differs from the lock",
        }
    }
}

/// Caller contract for one operation bound to a file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OperationContractDto {
    pub title: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<ConfigGate>,
    /// Effects declared here. Restrictions inherited from callers apply to the file separately.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub direct_effects: BTreeSet<Effect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub satisfies: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preserves: Vec<String>,
    pub pre: Vec<String>,
    pub post: Vec<String>,
    pub errors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl OperationContractDto {
    /// Project the operations bound to this file, including those sharing a symbol.
    #[must_use]
    pub fn for_entities<'a>(
        graph: &Graph,
        local: impl IntoIterator<Item = &'a EntityKey>,
    ) -> BTreeMap<String, Self> {
        local
            .into_iter()
            .filter_map(|key| {
                let entity = &graph.entities[key];
                let operation = entity.as_operation()?;
                Some((
                    key.to_string(),
                    Self {
                        title: entity.title.clone(),
                        statement: entity.statement.clone(),
                        description: entity.description.clone(),
                        rationale: entity.rationale.clone(),
                        when: operation.when.clone(),
                        direct_effects: operation.effects.has.clone(),
                        satisfies: reference_ids(&operation.satisfies),
                        preserves: reference_ids(&operation.preserves),
                        pre: operation.pre.clone(),
                        post: operation.post.clone(),
                        errors: operation.errors.clone(),
                        extra: entity.extra.clone(),
                    },
                ))
            })
            .collect()
    }
}

/// Invariant or constraint scoped to bound code, the owning component, or an ancestor.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ScopedRuleDto {
    pub entity: String,
    pub title: String,
    pub category: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    pub scope: ScopeLevel,
    pub via: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<ConfigGate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<ParsedBound>,
}

/// Specificity level at which a rule applies to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ScopeLevel {
    Symbol,
    /// Local code identified by a whole-file or label binding.
    Binding,
    Component,
    Ancestor,
}

/// Bound verifier projected onto a file's edit contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BoundVerifierDto {
    pub entity: String,
    pub kind: String,
    pub target: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

/// Governing decision reference projected onto a file's edit contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DecisionRefDto {
    pub entity: String,
    pub via: String,
}

/// Informational note attached to an [`EditContract`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ContractNoteDto {
    pub code: ContractNoteCode,
    pub message: String,
}

/// Machine-readable code for a [`ContractNoteDto`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ContractNoteCode {
    Unowned,
    SourceUnavailable,
    TestsNotBoundaryChecked,
    SiblingComponentNotMatched,
    IgnoredFile,
}

/// Compact reverse-indexed pack record surfaced on a file's edit contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LinkedPackRecordDto {
    pub base_schema: String,
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    pub via: String,
}

/// Active, high-priority records linked to file owners, local entities or scoped invariants.
#[must_use]
pub fn relevant_linked_pack_records<'a>(
    graph: &Graph,
    primary: &BTreeSet<&'a EntityKey>,
    local_entities: &BTreeSet<&'a EntityKey>,
    invariants: impl Iterator<Item = &'a EntityKey>,
) -> Vec<LinkedPackRecordDto> {
    let mut seen: BTreeMap<(String, Option<String>), LinkedPackRecordDto> = BTreeMap::new();
    for entity in primary
        .iter()
        .copied()
        .chain(local_entities.iter().copied())
        .chain(invariants)
    {
        for rec in graph.pack_records_for(entity) {
            if rec.base_schema == "security.Label" {
                continue;
            }
            let status = rec.fields.get("status").and_then(serde_json::Value::as_str);
            if let Some(s) = status
                && matches!(s, "done" | "closed" | "completed" | "deferred" | "wontfix")
            {
                continue;
            }
            let priority = rec
                .fields
                .get("priority")
                .and_then(serde_json::Value::as_str);
            if let Some(p) = priority
                && !matches!(p, "p0" | "p1" | "urgent" | "high" | "critical")
            {
                continue;
            }
            let dedup_key = (rec.base_schema.clone(), rec.id.clone());
            seen.entry(dedup_key)
                .or_insert_with(|| LinkedPackRecordDto {
                    base_schema: rec.base_schema.clone(),
                    schema: rec.schema.clone(),
                    id: rec.id.clone(),
                    title: rec
                        .fields
                        .get("title")
                        .and_then(serde_json::Value::as_str)
                        .map(ToOwned::to_owned),
                    priority: priority.map(ToOwned::to_owned),
                    status: status.map(ToOwned::to_owned),
                    via: entity.to_string(),
                });
        }
    }
    let mut out: Vec<LinkedPackRecordDto> = seen.into_values().collect();
    out.sort_by(|a, b| {
        priority_rank(a.priority.as_deref())
            .cmp(&priority_rank(b.priority.as_deref()))
            .then_with(|| a.base_schema.cmp(&b.base_schema))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

fn priority_rank(priority: Option<&str>) -> u8 {
    match priority {
        Some("p0" | "urgent" | "critical") => 0,
        Some("p1" | "high") => 1,
        Some(_) => 2,
        None => 3,
    }
}
