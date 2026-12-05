//! Stateful, synchronous, in-process AEL query, check, drift, diff, and spec-mutation engine.
//!
//! Combines [`ael_model`], [`ael_ast`], and [`ael_kcl`] behind a single [`Engine`] session API
//! with split spec/source/git cache invalidation, shared by both CLI and MCP interfaces.

mod anchor_recipe;
pub mod bound;
pub(crate) mod change;
pub mod context;
pub mod contract;
pub mod diff;
pub mod drift;
pub mod error;
pub mod git;
pub mod guide;
pub mod history;
pub mod map;
pub mod mermaid;
pub mod reference;
pub mod render;
pub mod sarif;
pub mod scaffold;
pub mod scan;
pub mod schema;
pub mod session;
pub mod spec_fs;

pub use crate::bound::{AnchorResolution, BoundWorkspace, ImportPrecedence};
pub use crate::context::{
    AnchorLockKind, ContextEnvelope, ContextOptions, DEFAULT_MAX_TOKENS, SnippetOptions,
    TokenBudget, UnresolvedAnchor,
};
pub use crate::contract::{EditContractBatch, EditContractItem};
pub use crate::diff::{
    BreakingChange, ContractTextChange, DiffReport, EntityChange, FieldChange, GraphDiff,
};
pub use crate::drift::{
    CodeDriftComparer, DriftBase, LOCK_REL_PATH, LockedChange, LockedChangeKind,
    LockedChangeStatus, effective_ignore_filter,
};
pub use crate::error::{EngineError, EngineResult};
pub use crate::git::{DiffTarget, GitRepo, GitRev, GitState};
pub use crate::guide::GuideTopic;
pub use crate::history::{
    DEFAULT_HISTORY_COMMIT_LIMIT, HistoryBatch, HistoryGitProvenance, HistoryReport,
    ProvenanceEvent,
};
pub use crate::map::MapReport;
pub use crate::reference::{
    DocReport, DocSection, FieldDoc, FieldRequirement, FunctionDoc, InheritedFieldDoc, ModuleDoc,
    OntologyReference, SchemaDoc, TypeAliasDoc, doc_reference, rules_reference,
};
pub use crate::scaffold::init_workspace_from_scan;
pub use crate::scan::RepoScan;
pub use crate::session::{
    CheckOptions, CheckOutcome, CheckReport, Engine, EngineConfig, EvaluatedCheck, FindingId,
    KnownFindings, LockReport, ShowEntityDetail, ShowQuery, ShowReport, SourceSlice,
    SpecMutationOutcome,
};
pub use crate::spec_fs::{SpecDir, SpecPath};
pub use ael_ast::{EXCLUDED_DIRS, IgnoreFilter, RepoPath};
pub use ael_kcl::{InitReport, KclError, init_workspace_with_ignores};
