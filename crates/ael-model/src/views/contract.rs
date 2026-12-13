//! Pure-Rust file-local edit contract wire DTOs shared between `ael-engine` and `ael-wasm`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::entity::{ConfigGate, Effect, EntityBody, EntityKey, EntityKind};
use crate::graph::{EdgeRel, Graph};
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
    pub tests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub under_test: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DecisionRefDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<ContractNoteDto>,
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
    pub fn anchor(
        &self,
        symbol: String,
        operations: &BTreeMap<String, OperationContractDto>,
    ) -> AnchoredSymbolDto {
        let entities: Vec<_> = self.owners().map(ToString::to_string).collect();
        // The first purpose and first operation can come from different owners.
        let purpose = self
            .by_owner
            .values()
            .flatten()
            .next()
            .copied()
            .map(str::to_owned);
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
            purpose,
            operation: entities.iter().find_map(|key| operations.get(key)).cloned(),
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
    /// First declared purpose in owner order for clients that read a single purpose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// First operation in owner order. Use `EditContract.operations` for all bodies.
    pub operation: Option<OperationContractDto>,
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

fn reference_ids(values: &[impl ToString]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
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
}

/// Rule keys stay available for selecting verifiers and governing decisions before serialization.
pub struct ScopedRules<'a> {
    pub invariants: BTreeMap<&'a EntityKey, ScopedRuleDto>,
    pub constraints: BTreeMap<&'a EntityKey, ScopedRuleDto>,
    pub assumptions: Vec<HistoryAssumption>,
}

impl<'a> ScopedRules<'a> {
    /// Prefer the most local path to each rule. Scope and enforcement are distinct edges.
    #[must_use]
    pub fn for_file(
        graph: &'a Graph,
        local: &BTreeSet<&EntityKey>,
        code_bindings: &[CodeBindingDto],
        primary: &BTreeSet<&EntityKey>,
        ancestors: &BTreeSet<EntityKey>,
    ) -> Self {
        let mut invariants = BTreeMap::new();
        let mut constraints = BTreeMap::new();
        let mut assumptions = BTreeSet::new();
        let scopes = local
            .iter()
            .filter(|key| key.kind != EntityKind::Component)
            .map(|&key| (key, ScopeLevel::Symbol))
            .chain(primary.iter().map(|&key| (key, ScopeLevel::Component)))
            .chain(ancestors.iter().map(|key| (key, ScopeLevel::Ancestor)));
        for (via, scope) in scopes {
            let scoped = graph
                .incoming(via)
                .iter()
                .filter(|edge| edge.rel == EdgeRel::Scope)
                .map(|edge| &edge.src);
            let preserved = graph
                .outgoing(via)
                .iter()
                .filter(|edge| edge.rel == EdgeRel::Preserves)
                .map(|edge| &edge.dst);
            for key in scoped.chain(preserved) {
                let Some(entity) = graph.entities.get(key) else {
                    continue;
                };
                let (rules, category, premises) = match &entity.body {
                    EntityBody::Invariant(inv) => (
                        &mut invariants,
                        inv.category.as_ref(),
                        inv.assumes.as_slice(),
                    ),
                    EntityBody::Constraint(c) => (&mut constraints, c.category.as_ref(), &[][..]),
                    _ => continue,
                };
                rules.entry(&entity.key).or_insert_with(|| {
                    assumptions.extend(premises.iter().map(|item| item.key()));
                    let via = via.to_string();
                    let scope = match scope {
                        ScopeLevel::Symbol
                            if code_bindings.iter().any(|site| site.entity == via) =>
                        {
                            ScopeLevel::Binding
                        }
                        _ => scope,
                    };
                    ScopedRuleDto {
                        entity: entity.key.to_string(),
                        title: entity.title.clone(),
                        category: category.to_owned(),
                        statement: entity.statement.clone(),
                        description: entity.description.clone(),
                        rationale: entity.rationale.clone(),
                        scope,
                        via,
                        when: entity.config_gates().to_vec(),
                        assumes: reference_ids(premises),
                    }
                });
            }
        }
        Self {
            invariants,
            constraints,
            assumptions: assumptions
                .into_iter()
                .filter_map(|key| HistoryAssumption::from_entity(graph.entities.get(&key)?))
                .collect(),
        }
    }

    /// A rule can apply through scope or a multi-file flow without this file enforcing it.
    /// Direct verifiers cover locally bound code and the invariants its operations preserve.
    pub fn direct_verifier_owners<'s>(
        &'s self,
        graph: &'s Graph,
        local: &'s BTreeSet<&'s EntityKey>,
    ) -> impl Iterator<Item = &'s EntityKey> {
        let bindings = local
            .iter()
            .copied()
            .filter(|key| key.kind != EntityKind::Component);
        let preserved = self.invariants.keys().copied().filter(|key| {
            graph.incoming(key).iter().any(|edge| {
                edge.rel == EdgeRel::Preserves
                    && edge.src.kind == EntityKind::Operation
                    && local.contains(&edge.src)
            })
        });
        bindings.chain(preserved)
    }

    /// Fall back to the file's owners and their rules only when direct verifiers are absent.
    pub fn component_verifier_owners<'s>(
        &'s self,
        graph: &'s Graph,
        primary: &'s BTreeSet<&'s EntityKey>,
    ) -> impl Iterator<Item = &'s EntityKey> {
        // A more specific path may have won the display slot for the same rule.
        let rules = self
            .invariants
            .keys()
            .chain(self.constraints.keys())
            .copied()
            .filter(|key| {
                graph
                    .outgoing(key)
                    .iter()
                    .any(|edge| edge.rel == EdgeRel::Scope && primary.contains(&edge.dst))
            });
        primary.iter().copied().chain(rules)
    }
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
