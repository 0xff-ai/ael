//! Pure-Rust file-local edit contract wire DTOs shared between `ael-engine` and `ael-wasm`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::entity::Effect;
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
    pub anchors: Vec<AnchoredSymbolDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<ScopedRuleDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<ScopedRuleDto>,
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

/// Source symbol anchored by one or more AEL entities in a file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AnchoredSymbolDto {
    pub symbol: String,
    pub lines: [usize; 2],
    pub entities: Vec<String>,
    pub signature: Option<String>,
    pub lock_state: LockState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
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

/// Operation contract details attached to an anchored symbol.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OperationContractDto {
    pub title: String,
    pub statement: String,
    pub pre: Vec<String>,
    pub post: Vec<String>,
    pub errors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// Invariant or constraint scoped to a file's symbol, owning component, or ancestor component.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ScopedRuleDto {
    pub entity: String,
    pub title: String,
    pub category: String,
    pub statement: String,
    pub scope: ScopeLevel,
    pub via: String,
}

/// Specificity level at which a rule applies to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ScopeLevel {
    Symbol,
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
    TestsNotBoundaryChecked,
    SiblingComponentNotMatched,
    IgnoredFile,
}
