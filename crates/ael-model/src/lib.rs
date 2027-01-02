//! KCL-agnostic domain model, typed entities, semantic graph, and static rules for AEL.

pub mod change;
pub mod context;
pub mod diagnostics;
pub mod diff;
pub mod entity;
mod features;
pub use features::{
    FeatureGate, FeatureKind, FeatureSpec, ImportPrecisionKind, LanguageCapabilitySummary,
    Maturity, TestEntryDetectionKind,
};
pub mod graph;
pub mod paths;
pub mod pin;
pub mod rule;
mod rules;
pub mod views;
pub mod workspace;

#[cfg(test)]
mod tests;

pub use change::{ChangeReport, UnusedWaiver, WaivedDiagnostic};
pub use context::{SystemContext, Term, WorkspaceContext, normalize_context_key};
pub use diagnostics::{
    AgentDiagnostic, Diagnostic, DiagnosticDetail, GoverningDecision, InvariantTrigger,
    ReexportHop, Severity, SourceLoc,
};
pub use diff::{BreakingChange, ContractTextChange, EntityChange, FieldChange, GraphDiff};
pub use entity::{
    AnchorLocs, AssumptionRef, ChangeMotivation, CodeRef, ComponentForbid, ComponentRef,
    ComponentSpec, ComponentUse, Confidentiality, DataIntegrity, DecisionMotivation, DecisionRef,
    DeprecateTarget, DerivedFromTarget, Entity, EntityBody, EntityId, EntityKey, EntityKind,
    ExternRef, ExternSpec, FileRef, FlowRef, ForbidRule, ForbidTarget, GlobRef, ImplBinding,
    InterfaceRef, InvariantCategory, InvariantRef, Mechanism, MergedImplBinding,
    MergedSecurityBinding, OperationRef, PackId, PackageRef, Phase, PhaseRef, Privilege,
    RecoveryTarget, Regime, RequirementRef, SecurityBinding, SourceAnchor, StateAccess,
    StateGuarantees, StateRef, Step, StepTarget, SubjectRef, SymbolRef, TradeoffDirection,
    TradeoffRef, TradeoffSide, Transition, UseTarget, VerifierAnchor, VerifierKind, VerifierRef,
    entity_key_map,
};
pub use graph::{
    AuthoredLocs, Edge, EdgeRel, ForbiddenOrigin, Graph, OpTransitiveClosure, ParsedTradeoff,
    ResolveEntityError,
};
pub use pin::{
    CURRENT_PIN_SCHEME, LEGACY_PIN_SCHEME, PinScheme, Pinfile, PinnedEntity, PinnedFile,
    PinnedSignature, PinnedSymbol,
};
pub use rule::{Rule, RuleCategory};
pub use strum::VariantArray;
pub use views::{
    AlsoInScopeDto, AnchorBindingKind, AnchorPinKind, AnchoredSymbolDto, BoundVerifierDto,
    ChangeRelation, CheckOutcome, CheckPhases, CheckReport, CheckReview, CodeLocation, CodeSnippet,
    ComponentDeps, ComponentLocation, ComponentNeighborhood, ContextEnvelope, ContextScope,
    ContractNoteCode, ContractNoteDto, CorpusStatus, CoverageSummary, DEFAULT_HISTORY_COMMIT_LIMIT,
    DecisionRefDto, EditContract, EditContractBatch, EditContractItem, EffectiveForbid,
    EvaluatedCheck, FileKind, ForbidRuleDto, GitCommitSummary, GitHistoryStatus, GitRefSummary,
    GitRevisions, GitState, HistoryAssumption, HistoryBatch, HistoryBatchItem, HistoryChange,
    HistoryGitProvenance, HistoryReport, ImportAvailability, ItemError, ItemErrorCode,
    KnownFindings, MIN_SHALLOW_COMMITS, MapComponent, MapLookup, MapMatch, MapPinStatus, MapReport,
    MapRule, MapSearch, ObservedImportersSummaryDto, OperationContractDto, OperationFootprint,
    OwnerClaim, OwnerRef, OwnershipOutcome, PhaseState, PinState, ProvenanceCommit,
    ProvenanceEvent, RenderedContext, ResolvedAnchor, ReviewedGap, ReviewedOperation, ScopeLevel,
    ScopedRuleDto, ShowEntityDetail, ShowReport, SymbolContractFocusDto, SymbolOwnerDto,
    TestFileProtectionDto, TestFileProtectionKind, UnresolvedAnchor, VerifierFanout,
};
pub use workspace::{Change, ChangeLocs, IndexSettings, Waiver, WaiverLocs, WaiverRule, Workspace};
