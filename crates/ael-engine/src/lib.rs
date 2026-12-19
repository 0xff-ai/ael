//! Stateful, synchronous, in-process AEL query, check, drift, diff, and spec-mutation engine.
//!
//! Combines [`ael_model`], [`ael_ast`], and [`ael_kcl`] behind a single [`Engine`] session API
//! with split spec/source/git cache invalidation, shared by the CLI and worktree daemon.

mod anchor_recipe;
pub mod bound;
pub(crate) mod change;
pub mod context;
pub mod contract;
pub mod diff;
pub mod drift;
pub mod error;
pub mod git;
pub mod history;
pub mod ignore;
pub mod manifests;
pub mod map;
pub mod mermaid;
pub mod reference;
pub mod render;
pub mod sarif;
pub mod scan;
pub mod schema;
pub mod session;
pub(crate) mod shell;
pub mod spec_fs;
pub mod vet;

pub use crate::bound::{AnchorResolution, BoundWorkspace, ImportPrecedence};
pub use crate::context::{
    AnchorPinKind, ContextEnvelope, ContextOptions, ContextScope, SnippetOptions, UnresolvedAnchor,
};
pub use crate::contract::{EditContractBatch, EditContractItem};
pub use crate::diff::{
    BreakingChange, ContractTextChange, DiffReport, EntityChange, FieldChange, GraphDiff,
};
pub use crate::drift::{
    CodeDriftComparer, DriftBase, PINS_REL_PATH, PinnedChange, PinnedChangeKind,
    PinnedChangeStatus, effective_ignore_filter,
};
pub use crate::error::{EngineError, EngineResult, ErrorCode};
pub use crate::git::{
    CoChangePair, DEFAULT_GIT_WINDOW, DiffTarget, GitBehaviorReport, GitHistoryStatus, GitRepo,
    GitRev, GitState,
};
pub use crate::history::{
    DEFAULT_HISTORY_COMMIT_LIMIT, HistoryBatch, HistoryGitProvenance, HistoryReport,
    ProvenanceEvent,
};
pub use crate::ignore::{collect_auto_ignores, init_workspace_with_auto_ignores};
pub use crate::manifests::{BuildUnit, BuildUnitKind, CodeOwnerRule, ManifestFacts};
pub use crate::map::MapReport;
pub use crate::reference::{
    DocReport, DocSection, FieldDoc, FieldRequirement, FunctionDoc, InheritedFieldDoc, LanguageDoc,
    LanguagesReference, ModuleDoc, OntologyReference, PackDoc, PacksReference, SchemaDoc,
    TypeAliasDoc, languages_reference, packs_reference, rules_reference,
};
pub use crate::scan::{
    DEFAULT_SCAN_LIMIT, RepoScan, ScanGroupBy, ScanOptions, ScanSummary, render_scan_jsonl,
    scan_summary,
};
pub use crate::session::{
    CheckOptions, CheckOutcome, CheckReport, Engine, EngineConfig, EvaluatedCheck, FindingId,
    KnownFindings, PinReport, ShowEntityDetail, ShowQuery, ShowReport, SourceSlice,
};
pub use crate::spec_fs::{SpecDir, SpecPath};
pub use crate::vet::{DEFAULT_VET_LIMIT, EdgePrecision, PagedSection, VetOptions, VetReport};
pub use ael_ast::{EXCLUDED_DIRS, IgnoreFilter, LanguageId, RepoPath};
pub use ael_kcl::{InitReport, KclError, has_authored_files, init_workspace_with_ignores};
