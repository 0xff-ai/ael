//! KCL-agnostic domain model, typed entities, semantic graph, and static rules for AEL.

pub mod change;
pub mod diagnostics;
pub mod diff;
pub mod entity;
pub mod graph;
pub mod lock;
pub mod pack;
pub mod query;
pub mod rule;
mod rules;
pub mod views;
pub mod workspace;

#[cfg(test)]
mod tests;

pub use change::{ChangeReport, UnusedWaiver, WaivedDiagnostic};
pub use diagnostics::{AgentDiagnostic, Diagnostic, GoverningDecision, Severity, SourceLoc};
pub use diff::{BreakingChange, ContractTextChange, EntityChange, FieldChange, GraphDiff};
pub use entity::{
    AssumptionStatus, Bound, BoundOp, CodeRef, ComponentForbid, ComponentRef, ComponentSpec,
    ComponentUse, ConcurrencyModel, Confidentiality, ConfigGate, ConfigTiming, ConstraintCategory,
    DataIntegrity, Effect, EffectSpec, Entity, EntityBody, EntityId, EntityKey, EntityKind,
    FileRef, FlowMode, FlowRef, ForbidRule, GlobRef, ImplBinding, InvariantCategory, InvariantRef,
    LabelRef, Mechanism, MergedImplBinding, MergedSecurityBinding, OperationRef, PackId,
    Persistence, Privilege, SecurityBinding, SourceAnchor, StateAccess, StateForm, Step,
    StepTarget, SymbolRef, TradeoffDirection, TradeoffSide, Transition, VerifierAnchor,
    VerifierKind, VerifierRef, Visibility, WorkItem, WorkItemKind, WorkItemRef, WorkMilestone,
    WorkMilestoneRef, WorkPriority, WorkStatus, entity_key_map,
};
pub use graph::{
    ConfigGateSpec, Edge, EdgeRel, ForbiddenOrigin, Graph, OpTransitiveClosure, ParsedBound,
    ParsedTradeoff, ResolveEntityError,
};
pub use lock::{LockedEntity, LockedFile, LockedLabel, LockedSignature, LockedSymbol, Lockfile};
pub use pack::{PackRecord, extract_entity_refs};
pub use query::{
    CompiledView, FilterOp, ParseWhereFilterError, QueryRecord, QueryReport, QuerySchemaSummary,
    QuerySpec, QueryViewSummary, WhereFilter,
};
pub use rule::{Rule, RuleCategory};
pub use strum::VariantArray;
pub use views::{
    AlsoInScopeDto, AnchorLockKind, AnchoredSymbolDto, BoundVerifierDto, ChangeRelation,
    CodeSnippet, ComponentDeps, ContextEnvelope, ContextScope, ContractNoteCode, ContractNoteDto,
    CorpusStatus, CoverageSummary, DEFAULT_HISTORY_COMMIT_LIMIT, DecisionRefDto, EditContract,
    EditContractBatch, EditContractItem, EffectForbidDto, EffectiveForbid, EntityConfigGate,
    FileKind, ForbidRuleDto, GitCommitSummary, GitHistoryStatus, GitRefSummary, GitRevisions,
    GitState, HistoryAssumption, HistoryBatch, HistoryBatchItem, HistoryChange,
    HistoryGitProvenance, HistoryReport, ItemError, ItemErrorCode, LinkedPackRecordDto, LockState,
    MIN_SHALLOW_COMMITS, MapComponent, MapEffectForbid, MapLockStatus, MapReport, MapRule,
    OperationContractDto, OperationFootprint, OwnerRef, ProvenanceCommit, ProvenanceEvent,
    RenderedContext, ResolvedAnchor, ScopeLevel, ScopedRuleDto, ShowEntityDetail, UnresolvedAnchor,
};
pub use workspace::{Change, Waiver, WaiverRule, Workspace};
