//! Shared raw-Git diff + dual-snapshot impact analysis for `ael diff --impact`.
//!
//! Operates from raw Git changes and both `before`/`after` snapshots so deleted declarations
//! and verifier-only test edits remain visible even when the production-only drift pipeline
//! cannot see them.

mod analyze;
mod obligations;
mod render;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ael_ast::{IndexConfig, SymbolIndex, normalize_repo_path};
use ael_model::views::ObservedImportersSummaryDto;
use ael_model::{EntityKey, Pinfile, Workspace};
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;
use crate::fidelity::IndexFidelity;
use crate::git::{ChangedLines, DiffTarget, GitRev, diff_text_lines};

pub(crate) use analyze::{RawChangeTarget, build_diff_impact_report, raw_file_changes};
pub use render::render_diff_impact_markdown;

/// Spec compilation state observed across the two compared snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ImpactSpecState {
    BothCompiled,
    Added,
    Removed,
    None,
    PartialCompile {
        base_errors: Vec<String>,
        head_errors: Vec<String>,
    },
}

impl ImpactSpecState {
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::BothCompiled => "both_compiled",
            Self::Added => "added",
            Self::Removed => "removed",
            Self::None => "none",
            Self::PartialCompile { .. } => "partial_compile",
        }
    }
}

/// Classification of one changed file.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ImpactFileClass {
    Owned,
    Unmodeled,
    Test,
    Ignored,
    Spec,
    NonSource,
}

/// Raw Git status of one changed file.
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
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ImpactChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
}

/// Origin label for one edge in a changed symbol's evidence chain.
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
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ImpactEdgeOrigin {
    DeclaredCode,
    DeclaredPreserves,
    DeclaredSatisfies,
    DeclaredVerifier,
    DeclaredGap,
    DeclaredDecision,
    ObservedImporters,
    Pin,
    ComponentScope,
}

impl ImpactEdgeOrigin {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::DeclaredCode => "[declared code]",
            Self::DeclaredPreserves => "[declared preserves]",
            Self::DeclaredSatisfies => "[declared satisfies]",
            Self::DeclaredVerifier => "[declared verifier]",
            Self::DeclaredGap => "[declared gap]",
            Self::DeclaredDecision => "[declared decision]",
            Self::ObservedImporters => "[observed importers]",
            Self::Pin => "[pin]",
            Self::ComponentScope => "[component scope]",
        }
    }
}

/// One origin-labeled edge in a changed symbol's evidence chain.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct ImpactEvidenceEdge {
    pub origin: ImpactEdgeOrigin,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl ImpactEvidenceEdge {
    pub(super) fn new(
        origin: ImpactEdgeOrigin,
        target: impl ToString,
        detail: Option<String>,
    ) -> Self {
        Self {
            origin,
            target: target.to_string(),
            detail,
        }
    }
}

/// Deduplicated evidence chain leading from a changed symbol to one obligation or scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImpactEvidenceChain {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statement: Option<String>,
    pub edges: Vec<ImpactEvidenceEdge>,
}

/// Classification of a changed symbol declaration.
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
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ImpactSymbolChangeKind {
    Added,
    Deleted,
    SignatureChanged,
    BodyChanged,
    Ambiguous,
}

/// One changed symbol with evidence chains and import-level consumer summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImpactSymbolChange {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub symbol: String,
    pub kind: String,
    pub change: ImpactSymbolChangeKind,
    pub signature_changed: bool,
    pub body_changed: bool,
    pub lines: [usize; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_lines: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct_obligations: Vec<ImpactEvidenceChain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub component_scope_obligations: Vec<ImpactEvidenceChain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<ImpactEvidenceEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_importers: Option<ObservedImportersSummaryDto>,
}

/// File-level change classification row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImpactFileRow {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: ImpactChangeStatus,
    pub class: ImpactFileClass,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub previous_owners: Vec<String>,
}

/// Whether an observed import edge was added or removed in the diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImportEdgeChangeKind {
    Added,
    Removed,
}

/// How an observed import edge relates to declared `uses`/`forbids`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::Display, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ImportEdgeDeclaredStatus {
    AllowedUses,
    Forbidden,
    Waived,
    Undeclared,
    NoSpec,
}

/// Added or removed observed import edge checked against declared `uses`/`forbids`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportEdgeDelta {
    pub from: String,
    pub to: String,
    pub change: ImportEdgeChangeKind,
    pub declared_status: ImportEdgeDeclaredStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<String>,
}

/// Reason a changed file or symbol has no spec ownership or direct anchor.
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
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum UnmodeledChangeKind {
    UnownedFile,
    UnanchoredSymbol,
    NoSpec,
    ModelUnavailable,
}

/// Advisory row for changes without spec ownership or direct anchors ("unanchored ≠ unaffected").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UnmodeledChangeRow {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    pub kind: UnmodeledChangeKind,
    pub reason: String,
}

/// Honesty and degradation notes attached to a [`DiffImpactReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImpactHonesty {
    pub spec_state: ImpactSpecState,
    pub signature_method: String,
    pub importers_note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fidelity: Option<IndexFidelity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub degraded_notes: Vec<String>,
}

/// Exhaustive evidence-linkage status for a touched obligation.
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
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ObligationStatus {
    Broken,
    Missing,
    GapDeclared,
    Partial,
    Indirect,
    BroadOnly,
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
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum EvidencePrecision {
    #[default]
    None,
    BroadOnly,
    Targeted,
    Mixed,
}

/// Head evidence for a claim touched on either side of the diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImpactObligation {
    pub entity: EntityKey,
    pub status: ObligationStatus,
    pub evidence_precision: EvidencePrecision,
    pub verifier_count: usize,
    pub gap_count: usize,
}

/// Advisory evidence only. None of these counts participate in the breaking-change verdict.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImpactObligationsSummary {
    pub touched: Vec<ImpactObligation>,
    pub status_counts: BTreeMap<ObligationStatus, usize>,
    pub precision_counts: BTreeMap<EvidencePrecision, usize>,
    /// Changed production files without owners or paths with a changed, unanchored symbol.
    pub uncovered_paths: BTreeSet<String>,
}

/// Structured `ael diff --impact` report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DiffImpactReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_obligations: Option<ImpactObligationsSummary>,
    pub base: GitRev,
    pub head: DiffTarget,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ImpactFileRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<ImpactSymbolChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_import_edges: Vec<ImportEdgeDelta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_import_edges: Vec<ImportEdgeDelta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmodeled_changes: Vec<UnmodeledChangeRow>,
    #[serde(default)]
    pub has_forbidden_edge_additions: bool,
    #[serde(default)]
    pub has_broken_anchors: bool,
    #[serde(default)]
    pub has_breaking_changes: bool,
    pub honesty: ImpactHonesty,
}

/// One raw Git change with rename provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawFileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub status: ImpactChangeStatus,
}

fn is_spec_path(path: &str) -> bool {
    path == ".ael" || path.starts_with(".ael/")
}

impl RawFileChange {
    pub(super) fn new(path: String, status: ImpactChangeStatus) -> Self {
        Self {
            path,
            old_path: None,
            status,
        }
    }

    pub(super) fn matches_path_filter(&self, filters: &[String]) -> bool {
        if filters.is_empty() {
            return true;
        }
        filters.iter().any(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed == "." {
                return true;
            }
            let norm = normalize_repo_path(trimmed.trim_end_matches('/'));
            if norm.is_empty() {
                return true;
            }
            std::iter::once(self.path.as_str())
                .chain(self.old_path.as_deref())
                .any(|path| ael_ast::paths::slash_prefix_matches(path, &norm))
        })
    }

    pub(super) fn is_spec(&self) -> bool {
        is_spec_path(&self.path) || self.old_path.as_deref().is_some_and(is_spec_path)
    }

    pub(super) fn paths(&self) -> (Option<&str>, Option<&str>) {
        let path = self.path.as_str();
        match self.status {
            ImpactChangeStatus::Added => (None, Some(path)),
            ImpactChangeStatus::Deleted => (Some(path), None),
            ImpactChangeStatus::Modified | ImpactChangeStatus::Renamed => {
                (Some(self.old_path.as_deref().unwrap_or(path)), Some(path))
            }
        }
    }

    pub(super) fn changed_lines(
        &self,
        before: &BTreeMap<String, Arc<[u8]>>,
        after: &BTreeMap<String, Arc<[u8]>>,
    ) -> ChangedLines {
        let (old, new) = self.paths();
        diff_text_lines(
            old.and_then(|path| before.get(path))
                .map_or(&[], AsRef::as_ref),
            new.and_then(|path| after.get(path))
                .map_or(&[], AsRef::as_ref),
        )
    }
}

/// One side (`before` or `after`) of the dual-snapshot impact analysis.
pub(crate) struct ImpactSide<'g, 'b, 'p> {
    pub workspace: &'g Workspace,
    pub index: &'g SymbolIndex,
    pub bound: &'b BoundWorkspace<'g>,
    pub pin: Option<&'p Pinfile>,
    pub config: &'p IndexConfig,
    pub has_spec: bool,
    pub compile_errors: Vec<String>,
    pub revision_tree: Option<&'p gix::Tree<'p>>,
    pub repo_prefix: Option<&'p str>,
}

/// Bundled arguments for [`build_diff_impact_report`].
pub(crate) struct DiffImpactInputs<'a> {
    pub base: &'a GitRev,
    pub head: &'a DiffTarget,
    pub paths: &'a [String],
    pub raw_changes: Vec<RawFileChange>,
    pub before: &'a ImpactSide<'a, 'a, 'a>,
    pub after: &'a ImpactSide<'a, 'a, 'a>,
    pub fidelity: Option<IndexFidelity>,
    pub degraded_notes: Vec<String>,
}
