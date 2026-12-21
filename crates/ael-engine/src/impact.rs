//! Shared raw-Git diff + dual-snapshot impact analysis for `ael diff --impact`,
//! symbol-targeted `ael contract`, and `ael vet --changed`.
//!
//! Operates from raw Git changes and both `before`/`after` snapshots so deleted declarations
//! and verifier-only test edits remain visible even when the production-only drift pipeline
//! cannot see them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use ael_ast::{
    IgnoreFilter, IndexConfig, LoweringCache, Role, SymbolIndex, SymbolSpan, normalize_repo_path,
};
use ael_model::views::ObservedImportersSummaryDto;
use ael_model::{
    CURRENT_PIN_SCHEME, CodeRef, Diagnostic, EdgeRel, EntityKey, EntityKind, Graph, PinState,
    Pinfile, Rule, SourceLoc, VerifierRef, Workspace,
};
use serde::{Deserialize, Serialize};
use similar::{DiffOp, TextDiff};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::error::{EngineError, EngineResult};
use crate::features::build_base_index_config;
use crate::fidelity::IndexFidelity;
use crate::git::{ChangedLines, GitBehaviorReport, diff_text_lines};
use crate::git::{
    DiffTarget, GitRepo, GitRev, SourceSnapshot, join_repo_prefix, lookup_subtree,
    read_tree_blob_bytes, resolve_commit_tree,
};
use crate::refs::ImporterIndex;
use crate::spec_fs::SpecDir;
use crate::vet::{EvidencePrecision, ObligationStatus, VetOptions, VetReport};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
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
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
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
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct ImpactEvidenceEdge {
    pub origin: ImpactEdgeOrigin,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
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
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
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
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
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

impl ImpactObligationsSummary {
    fn build(
        head: &ImpactSide<'_, '_, '_>,
        touched: &BTreeSet<EntityKey>,
        unmodeled: &[UnmodeledChangeRow],
    ) -> EngineResult<Self> {
        let mut summary = Self {
            uncovered_paths: unmodeled.iter().map(|row| row.file.clone()).collect(),
            ..Self::default()
        };
        if touched.is_empty() {
            return Ok(summary);
        }
        let options = VetOptions {
            section: Some("obligations".into()),
            limit: 0,
            git_window: 0,
            ..VetOptions::default()
        };
        let report = VetReport::build_with_pin_and_touched(
            head.workspace,
            head.bound,
            head.index,
            &head.config.exclude,
            0,
            &GitBehaviorReport::disabled(),
            head.pin,
            &options,
            Some(touched),
        )?;
        for row in report.obligations.items {
            *summary.status_counts.entry(row.status).or_default() += 1;
            *summary
                .precision_counts
                .entry(row.evidence_precision)
                .or_default() += 1;
            summary.touched.push(ImpactObligation {
                entity: row.entity,
                status: row.status,
                evidence_precision: row.evidence_precision,
                verifier_count: row.verifiers.len(),
                gap_count: row.gaps.len(),
            });
        }
        Ok(summary)
    }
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

impl RawFileChange {
    fn paths(&self) -> (Option<&str>, Option<&str>) {
        let path = self.path.as_str();
        match self.status {
            ImpactChangeStatus::Added => (None, Some(path)),
            ImpactChangeStatus::Deleted => (Some(path), None),
            ImpactChangeStatus::Modified | ImpactChangeStatus::Renamed => {
                (Some(self.old_path.as_deref().unwrap_or(path)), Some(path))
            }
        }
    }

    fn changed_lines(
        &self,
        before: &BTreeMap<String, Vec<u8>>,
        after: &BTreeMap<String, Vec<u8>>,
    ) -> ChangedLines {
        let (old, new) = self.paths();
        diff_text_lines(
            old.and_then(|path| before.get(path))
                .map_or(&[], Vec::as_slice),
            new.and_then(|path| after.get(path))
                .map_or(&[], Vec::as_slice),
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
    pub revision_oid: Option<String>,
    pub repo_root: &'g Path,
}

fn change_is_pure_tree(change: &gix::object::tree::diff::ChangeDetached) -> bool {
    use gix::object::tree::diff::ChangeDetached;
    match change {
        ChangeDetached::Addition { entry_mode, .. }
        | ChangeDetached::Deletion { entry_mode, .. } => entry_mode.is_tree(),
        ChangeDetached::Modification {
            previous_entry_mode,
            entry_mode,
            ..
        } => previous_entry_mode.is_tree() && entry_mode.is_tree(),
        ChangeDetached::Rewrite {
            source_entry_mode,
            entry_mode,
            ..
        } => source_entry_mode.is_tree() && entry_mode.is_tree(),
    }
}

fn bytes_binary(bytes: &[u8]) -> bool {
    bytes.contains(&0)
}

fn bounded_fuzzy_similarity(old: &[u8], new: &[u8]) -> f32 {
    if old.is_empty() || new.is_empty() {
        return 0.0;
    }
    let diff = TextDiff::from_lines(old, new);
    let mut equal = 0usize;
    let mut total = 0usize;
    for op in diff.ops() {
        match *op {
            DiffOp::Equal { len, .. } => {
                equal += len;
                total += len * 2;
            }
            DiffOp::Delete { old_len, .. } => total += old_len,
            DiffOp::Insert { new_len, .. } => total += new_len,
            DiffOp::Replace {
                old_len, new_len, ..
            } => total += old_len + new_len,
        }
    }
    if total == 0 {
        0.0
    } else {
        (2.0 * equal as f32) / total as f32
    }
}

const MAX_FUZZY_FILES: usize = 64;
const MAX_FUZZY_BYTES: usize = 256 * 1024;

/// Enumerate raw Git changes between `base` and `head`, with rename detection and
/// captured-snapshot working-tree reads (never raw `std::fs::read`).
pub(crate) fn raw_file_changes(
    git: &GitRepo<'_>,
    base: &GitRev,
    head: &DiffTarget,
    before_index: Option<&SymbolIndex>,
    after_bound: Option<&BoundWorkspace>,
) -> EngineResult<Vec<RawFileChange>> {
    let repo = git.open_repo().map_err(EngineError::Git)?;
    let prefix = git.repo_prefix(&repo);
    let base_root_tree = resolve_commit_tree(&repo, base.as_str()).map_err(EngineError::Git)?;

    let mut out = match head {
        DiffTarget::Revision(rev) => {
            let head_root_tree =
                resolve_commit_tree(&repo, rev.as_str()).map_err(EngineError::Git)?;
            let empty = repo.empty_tree();
            let base_sub = match prefix.as_deref() {
                Some(p) => lookup_subtree(&base_root_tree, p).map_err(EngineError::Git)?,
                None => Some(base_root_tree.clone()),
            };
            let head_sub = match prefix.as_deref() {
                Some(p) => lookup_subtree(&head_root_tree, p).map_err(EngineError::Git)?,
                None => Some(head_root_tree),
            };
            let changes = repo
                .diff_tree_to_tree(
                    Some(base_sub.as_ref().unwrap_or(&empty)),
                    Some(head_sub.as_ref().unwrap_or(&empty)),
                    Some(
                        gix::diff::Options::default()
                            .with_rewrites(Some(gix::diff::Rewrites::default())),
                    ),
                )
                .map_err(|err| EngineError::Git(anyhow::Error::new(err)))?;
            let mut out = Vec::new();
            for change in changes {
                if change_is_pure_tree(&change) {
                    continue;
                }
                use gix::object::tree::diff::ChangeDetached;
                match change {
                    ChangeDetached::Addition { location, .. } => {
                        if let Ok(path) = std::str::from_utf8(location.as_ref()) {
                            out.push(RawFileChange {
                                path: normalize_repo_path(path).into_owned(),
                                old_path: None,
                                status: ImpactChangeStatus::Added,
                            });
                        }
                    }
                    ChangeDetached::Deletion { location, .. } => {
                        if let Ok(path) = std::str::from_utf8(location.as_ref()) {
                            out.push(RawFileChange {
                                path: normalize_repo_path(path).into_owned(),
                                old_path: None,
                                status: ImpactChangeStatus::Deleted,
                            });
                        }
                    }
                    ChangeDetached::Modification { location, .. } => {
                        if let Ok(path) = std::str::from_utf8(location.as_ref()) {
                            out.push(RawFileChange {
                                path: normalize_repo_path(path).into_owned(),
                                old_path: None,
                                status: ImpactChangeStatus::Modified,
                            });
                        }
                    }
                    ChangeDetached::Rewrite {
                        source_location,
                        location,
                        copy,
                        ..
                    } => {
                        let (Ok(old), Ok(new)) = (
                            std::str::from_utf8(source_location.as_ref()),
                            std::str::from_utf8(location.as_ref()),
                        ) else {
                            continue;
                        };
                        if copy {
                            out.push(RawFileChange {
                                path: normalize_repo_path(new).into_owned(),
                                old_path: None,
                                status: ImpactChangeStatus::Added,
                            });
                        } else {
                            out.push(RawFileChange {
                                path: normalize_repo_path(new).into_owned(),
                                old_path: Some(normalize_repo_path(old).into_owned()),
                                status: ImpactChangeStatus::Renamed,
                            });
                        }
                    }
                }
            }
            out
        }
        DiffTarget::Worktree => {
            let generation = before_index.zip(after_bound);
            let changed = git
                .changed_files_in(base, head, generation)
                .map_err(EngineError::Git)?;
            let Some(after_bound) = after_bound else {
                return Err(EngineError::InvalidInput(
                    "worktree impact requires a captured after snapshot".to_owned(),
                ));
            };
            let mut modified = Vec::new();
            let mut deleted: Vec<(String, Vec<u8>)> = Vec::new();
            let mut added: Vec<(String, Option<Vec<u8>>)> = Vec::new();
            for path in changed {
                let norm = normalize_repo_path(&path).into_owned();
                let repo_path = join_repo_prefix(prefix.as_deref(), &norm);
                let old =
                    read_tree_blob_bytes(&base_root_tree, &repo_path).map_err(EngineError::Git)?;
                let new_exists = after_bound.repo_files().contains(norm.as_str())
                    || (is_excluded_dir_path(&norm)
                        && excluded_worktree_file_exists(after_bound.repo_root(), &norm));
                let new_bytes = after_bound.snapshot.bytes.get(&norm).cloned();
                match (old, new_exists) {
                    (Some(_), true) => modified.push(RawFileChange {
                        path: norm,
                        old_path: None,
                        status: ImpactChangeStatus::Modified,
                    }),
                    (Some(old), false) => deleted.push((norm, old)),
                    (None, true) => added.push((norm, new_bytes)),
                    (None, false) => {}
                }
            }
            deleted.sort_by(|a, b| a.0.cmp(&b.0));
            added.sort_by(|a, b| a.0.cmp(&b.0));
            let mut paired = Vec::new();
            let mut added_used = vec![false; added.len()];

            // O(N) exact-content rename matching via BLAKE3, skipping binary files.
            let mut hash_map: BTreeMap<[u8; 32], Vec<usize>> = BTreeMap::new();
            for (idx, (_, bytes)) in added.iter().enumerate() {
                if let Some(bytes) = bytes
                    && !bytes_binary(bytes)
                {
                    hash_map
                        .entry(*blake3::hash(bytes).as_bytes())
                        .or_default()
                        .push(idx);
                }
            }
            let mut remaining_deleted = Vec::new();
            for (old_path, old_bytes) in deleted {
                let mut matched = false;
                if !bytes_binary(&old_bytes) {
                    let hash = *blake3::hash(&old_bytes).as_bytes();
                    if let Some(candidates) = hash_map.get_mut(&hash)
                        && let Some(idx) = candidates.iter().copied().find(|&idx| !added_used[idx])
                    {
                        added_used[idx] = true;
                        paired.push(RawFileChange {
                            path: added[idx].0.clone(),
                            old_path: Some(old_path.clone()),
                            status: ImpactChangeStatus::Renamed,
                        });
                        matched = true;
                    }
                }
                if !matched {
                    remaining_deleted.push((old_path, old_bytes));
                }
            }

            // Bounded fuzzy rename pairing for lightly edited moves.
            let unpaired_added: Vec<usize> = added
                .iter()
                .enumerate()
                .filter_map(|(idx, _)| (!added_used[idx]).then_some(idx))
                .collect();
            let fuzzy_deleted: Vec<usize> = remaining_deleted
                .iter()
                .enumerate()
                .filter(|(_, (_, bytes))| !bytes_binary(bytes) && bytes.len() <= MAX_FUZZY_BYTES)
                .map(|(idx, _)| idx)
                .take(MAX_FUZZY_FILES)
                .collect();
            let fuzzy_added: Vec<usize> = unpaired_added
                .iter()
                .copied()
                .filter(|&idx| {
                    added[idx]
                        .1
                        .as_deref()
                        .is_some_and(|bytes| !bytes_binary(bytes) && bytes.len() <= MAX_FUZZY_BYTES)
                })
                .take(MAX_FUZZY_FILES)
                .collect();
            let mut deleted_used = vec![false; remaining_deleted.len()];
            let mut fuzzy_added_used = BTreeSet::new();
            for &del_idx in &fuzzy_deleted {
                let old_bytes = &remaining_deleted[del_idx].1;
                let best = fuzzy_added
                    .iter()
                    .copied()
                    .filter(|idx| !fuzzy_added_used.contains(idx))
                    .filter_map(|idx| {
                        let new_bytes = added[idx].1.as_deref()?;
                        let score = bounded_fuzzy_similarity(old_bytes, new_bytes);
                        (score >= 0.5).then_some((idx, score))
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)));
                if let Some((idx, _)) = best {
                    deleted_used[del_idx] = true;
                    fuzzy_added_used.insert(idx);
                    added_used[idx] = true;
                    paired.push(RawFileChange {
                        path: added[idx].0.clone(),
                        old_path: Some(remaining_deleted[del_idx].0.clone()),
                        status: ImpactChangeStatus::Renamed,
                    });
                }
            }
            for (idx, (old_path, _)) in remaining_deleted.into_iter().enumerate() {
                if !deleted_used[idx] {
                    paired.push(RawFileChange {
                        path: old_path,
                        old_path: None,
                        status: ImpactChangeStatus::Deleted,
                    });
                }
            }
            for (idx, (new_path, _)) in added.into_iter().enumerate() {
                if !added_used[idx] {
                    paired.push(RawFileChange {
                        path: new_path,
                        old_path: None,
                        status: ImpactChangeStatus::Added,
                    });
                }
            }
            paired.extend(modified);
            paired
        }
    };
    out.sort_by(|a, b| (&a.path, &a.old_path, a.status).cmp(&(&b.path, &b.old_path, b.status)));
    out.dedup();
    Ok(out)
}

fn matches_path_filter(change: &RawFileChange, filters: &[String]) -> bool {
    if filters.is_empty() {
        return true;
    }
    filters.iter().any(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "." {
            return true;
        }
        let norm = normalize_repo_path(trimmed.trim_end_matches('/')).into_owned();
        if norm.is_empty() {
            return true;
        }
        let prefix = format!("{norm}/");
        change.path == norm
            || change.old_path.as_deref() == Some(norm.as_str())
            || change.path.starts_with(&prefix)
            || change
                .old_path
                .as_deref()
                .is_some_and(|path| path.starts_with(&prefix))
    })
}

fn decl_spans<'a>(index: &'a SymbolIndex, file: &str) -> Vec<&'a SymbolSpan> {
    let mut spans = Vec::new();
    for span in index
        .file_all_spans(file)
        .iter()
        .chain(index.file_verification_spans(file))
    {
        if span.as_decl().is_none() {
            continue;
        }
        if !spans
            .iter()
            .any(|known: &&SymbolSpan| known.file == span.file && known.bytes == span.bytes)
        {
            spans.push(span);
        }
    }
    spans
}

fn span_key(span: &SymbolSpan) -> String {
    span.canonical_name().into_owned()
}

fn is_test_span(side: &ImpactSide<'_, '_, '_>, file: &str, span: &SymbolSpan) -> bool {
    span.is_test() || side.index.role(file) == Some(Role::Test)
}

fn signature_changed(before: &SymbolSpan, after: &SymbolSpan) -> bool {
    let before_sig = crate::drift::signature_hash(before, CURRENT_PIN_SCHEME);
    let after_sig = crate::drift::signature_hash(after, CURRENT_PIN_SCHEME);
    match (before_sig, after_sig) {
        (Some(a), Some(b)) => a != b,
        (None, None) => before.signature() != after.signature(),
        _ => true,
    }
}

fn is_excluded_dir_path(rel: &str) -> bool {
    rel.split('/')
        .any(|seg| ael_ast::EXCLUDED_DIRS.contains(&seg))
}

fn excluded_worktree_file_exists(repo_root: Option<&Path>, rel: &str) -> bool {
    let Some(root) = repo_root else {
        return false;
    };
    let Ok(canon_root) = root.canonicalize() else {
        return false;
    };
    let candidate = canon_root.join(rel);
    let Ok(meta) = std::fs::symlink_metadata(&candidate) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }
    candidate
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .is_some_and(|parent| parent.starts_with(&canon_root))
}

fn body_after_header(text: &str) -> &str {
    if let Some(idx) = text.find('{') {
        return &text[idx..];
    }
    if let Some(idx) = text.find("=>") {
        return &text[idx..];
    }
    if let Some(idx) = text.find(':') {
        return &text[idx..];
    }
    text
}

fn declaration_body_bytes<'a>(span: &SymbolSpan, bytes: &'a [u8]) -> Option<&'a [u8]> {
    let start = span.bytes.start;
    let end = span.bytes.end.min(bytes.len());
    if start >= end || end > bytes.len() {
        return None;
    }
    let slice = &bytes[start..end];
    if let Ok(text) = std::str::from_utf8(slice) {
        let remainder = match span.signature() {
            Some(signature) => text.find(signature).map_or_else(
                || body_after_header(text),
                |idx| &text[idx + signature.len()..],
            ),
            None => body_after_header(text),
        };
        // Preserve internal literal and significant (e.g. Python indentation) whitespace;
        // only trim outer leading/trailing line breaks around the body block.
        Some(remainder.trim_matches(['\r', '\n']).as_bytes())
    } else {
        Some(slice)
    }
}

fn compare_declaration_bodies(
    before: &SymbolSpan,
    after: &SymbolSpan,
    before_bytes: Option<&[u8]>,
    after_bytes: Option<&[u8]>,
    sig_changed: bool,
) -> bool {
    let before_body = before_bytes.and_then(|bytes| declaration_body_bytes(before, bytes));
    let after_body = after_bytes.and_then(|bytes| declaration_body_bytes(after, bytes));
    if let (Some(before_body), Some(after_body)) = (before_body, after_body) {
        return before_body != after_body;
    }
    if !sig_changed {
        return before.body_hash() != after.body_hash()
            || before.signature() != after.signature()
            || before.end_line().saturating_sub(before.start_line())
                != after.end_line().saturating_sub(after.start_line());
    }
    false
}

fn preload_side_bytes(
    side: &ImpactSide<'_, '_, '_>,
    paths: &BTreeSet<String>,
) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    if side.revision_oid.is_none() {
        for path in paths {
            if let Some(bytes) = side.bound.snapshot.bytes.get(path) {
                out.insert(path.clone(), bytes.clone());
            }
        }
        return out;
    }
    let git = GitRepo::new(side.repo_root);
    let Ok(repo) = git.open_repo() else {
        return out;
    };
    let prefix = git.repo_prefix(&repo);
    let Some(oid) = side.revision_oid.as_deref() else {
        return out;
    };
    let Ok(tree) = resolve_commit_tree(&repo, oid) else {
        return out;
    };
    for path in paths {
        let repo_path = join_repo_prefix(prefix.as_deref(), path);
        if let Ok(Some(bytes)) = read_tree_blob_bytes(&tree, &repo_path) {
            out.insert(path.clone(), bytes);
        }
    }
    out
}

/// Reverse verifier lookup maps built once per snapshot.
struct VerifierIndex {
    symbol: BTreeMap<(String, usize, usize), BTreeSet<EntityKey>>,
    file: BTreeMap<String, BTreeSet<EntityKey>>,
    label: BTreeMap<(String, String), BTreeSet<EntityKey>>,
}

impl VerifierIndex {
    fn build(side: &ImpactSide<'_, '_, '_>) -> Self {
        let graph = side.bound.graph();
        let index = side.bound.index();
        let mut symbol: BTreeMap<(String, usize, usize), BTreeSet<EntityKey>> = BTreeMap::new();
        let mut file: BTreeMap<String, BTreeSet<EntityKey>> = BTreeMap::new();
        let mut label: BTreeMap<(String, String), BTreeSet<EntityKey>> = BTreeMap::new();
        for (entity_key, binding) in &graph.impl_bindings {
            for verifier in &binding.verifiers {
                match verifier {
                    VerifierRef::Symbol(sym) => {
                        let (resolution, _) = AnchorResolution::resolve_verification(index, sym);
                        if let AnchorResolution::Unique(span) = resolution {
                            symbol
                                .entry((
                                    span.file.as_str().to_owned(),
                                    span.bytes.start,
                                    span.bytes.end,
                                ))
                                .or_default()
                                .insert(entity_key.clone());
                        }
                    }
                    VerifierRef::File(file_ref) => {
                        file.entry(normalize_repo_path(&file_ref.path).into_owned())
                            .or_default()
                            .insert(entity_key.clone());
                    }
                    VerifierRef::Label(label_ref) => {
                        let scoped = side.bound.verifier_scoped_files(entity_key);
                        for found in index.resolve_label(&scoped, label_ref.as_str()) {
                            label
                                .entry((found.file.as_str().to_owned(), found.tag.clone()))
                                .or_default()
                                .insert(entity_key.clone());
                        }
                    }
                }
            }
        }
        Self {
            symbol,
            file,
            label,
        }
    }
}

fn classify_file(
    change: &RawFileChange,
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
) -> (ImpactFileClass, Vec<String>, Vec<String>) {
    let old_path = change.old_path.as_deref();
    let primary = if change.status == ImpactChangeStatus::Deleted {
        old_path.unwrap_or(&change.path)
    } else {
        &change.path
    };
    let spec_path = |path: &str| path == ".ael" || path.starts_with(".ael/");
    if spec_path(&change.path) || old_path.is_some_and(spec_path) {
        return (ImpactFileClass::Spec, Vec::new(), Vec::new());
    }
    if ael_langs::builtins()
        .language_for_path(Path::new(primary))
        .is_none()
        && old_path
            .and_then(|path| ael_langs::builtins().language_for_path(Path::new(path)))
            .is_none()
    {
        return (ImpactFileClass::NonSource, Vec::new(), Vec::new());
    }
    let ignored = after.config.exclude.is_ignored(primary)
        || before.config.exclude.is_ignored(primary)
        || after.index.role(primary) == Some(Role::Irrelevant)
        || old_path.is_some_and(|path| before.index.role(path) == Some(Role::Irrelevant));
    if ignored {
        return (ImpactFileClass::Ignored, Vec::new(), Vec::new());
    }
    let test = after.index.role(primary) == Some(Role::Test)
        || before.index.role(primary) == Some(Role::Test)
        || old_path.is_some_and(|path| before.index.role(path) == Some(Role::Test))
        || after.index.is_test_file(primary);
    if test {
        return (ImpactFileClass::Test, Vec::new(), Vec::new());
    }
    let owners: Vec<String> = if after.has_spec {
        after
            .bound
            .file_components(primary)
            .into_iter()
            .map(ToString::to_string)
            .collect()
    } else {
        Vec::new()
    };
    let previous_owners: Vec<String> = if before.has_spec {
        let path = old_path.unwrap_or(primary);
        before
            .bound
            .file_components(path)
            .into_iter()
            .map(ToString::to_string)
            .collect()
    } else {
        Vec::new()
    };
    let class = if after.has_spec && !owners.is_empty() {
        ImpactFileClass::Owned
    } else {
        ImpactFileClass::Unmodeled
    };
    (class, owners, previous_owners)
}

fn pin_edge_state(
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    span: &SymbolSpan,
    verifier: bool,
) -> PinState {
    let status = if verifier {
        crate::drift::pin::compare_verifier_symbol_pin(pin, entity, span)
    } else {
        crate::drift::pin::compare_code_symbol_pin(pin, entity, span)
    };
    match status {
        Some(crate::anchor_recipe::AnchorPinStatus::Match) => PinState::Match,
        Some(crate::anchor_recipe::AnchorPinStatus::Drifted) => PinState::SignatureChanged,
        Some(crate::anchor_recipe::AnchorPinStatus::Unpinned) => PinState::Unpinned,
        Some(crate::anchor_recipe::AnchorPinStatus::Unavailable) | None => PinState::Unavailable,
    }
}

fn push_edge(edges: &mut Vec<ImpactEvidenceEdge>, edge: ImpactEvidenceEdge) {
    if !edges.iter().any(|known| {
        known.origin == edge.origin && known.target == edge.target && known.detail == edge.detail
    }) {
        edges.push(edge);
    }
}

fn entity_facts(
    graph: &Graph,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    span: Option<&SymbolSpan>,
    verifier_pin: bool,
) -> Vec<ImpactEvidenceEdge> {
    let mut edges = Vec::new();
    for edge in graph.outgoing(entity) {
        match edge.rel {
            EdgeRel::Preserves => push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::DeclaredPreserves,
                    target: edge.dst.to_string(),
                    detail: graph.entities.get(&edge.dst).map(|e| e.title.clone()),
                },
            ),
            EdgeRel::Satisfies => push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::DeclaredSatisfies,
                    target: edge.dst.to_string(),
                    detail: graph.entities.get(&edge.dst).map(|e| e.title.clone()),
                },
            ),
            _ => {}
        }
    }
    for verifier in graph.verifier_refs(entity) {
        push_edge(
            &mut edges,
            ImpactEvidenceEdge {
                origin: ImpactEdgeOrigin::DeclaredVerifier,
                target: verifier.display_target(),
                detail: verifier.purpose().map(str::to_owned),
            },
        );
    }
    if let Some(binding) = graph.impl_bindings.get(entity) {
        for gap in &binding.gaps {
            push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::DeclaredGap,
                    target: entity.to_string(),
                    detail: Some(gap.reason.clone()),
                },
            );
        }
    }
    let mut decisions = BTreeSet::new();
    for edge in graph.incoming(entity) {
        if edge.rel == EdgeRel::Affects && edge.src.kind == EntityKind::Decision {
            decisions.insert(edge.src.clone());
        }
    }
    for edge in graph.outgoing(entity) {
        if matches!(edge.rel, EdgeRel::Preserves | EdgeRel::Satisfies) {
            for decision in graph.incoming(&edge.dst) {
                if decision.rel == EdgeRel::MotivatedBy && decision.src.kind == EntityKind::Decision
                {
                    decisions.insert(decision.src.clone());
                }
            }
        }
    }
    for decision in decisions {
        push_edge(
            &mut edges,
            ImpactEvidenceEdge {
                origin: ImpactEdgeOrigin::DeclaredDecision,
                target: decision.to_string(),
                detail: graph.entities.get(&decision).map(|e| e.title.clone()),
            },
        );
    }
    if let Some(span) = span {
        push_edge(
            &mut edges,
            ImpactEvidenceEdge {
                origin: ImpactEdgeOrigin::Pin,
                target: entity.to_string(),
                detail: Some(pin_edge_state(pin, entity, span, verifier_pin).to_string()),
            },
        );
    }
    edges
}

struct SymbolEvidence {
    direct: Vec<ImpactEvidenceChain>,
    component: Vec<ImpactEvidenceChain>,
    evidence: Vec<ImpactEvidenceEdge>,
    observed_importers: ObservedImportersSummaryDto,
}

fn entity_chain(
    side: &ImpactSide<'_, '_, '_>,
    entity: &EntityKey,
    edges: Vec<ImpactEvidenceEdge>,
) -> ImpactEvidenceChain {
    let graph = side.bound.graph();
    let meta = graph.entities.get(entity);
    ImpactEvidenceChain {
        target: entity.to_string(),
        title: meta.map(|e| e.title.clone()),
        statement: meta.map(|e| e.statement.clone()),
        edges,
    }
}

fn build_symbol_evidence(
    side: &ImpactSide<'_, '_, '_>,
    file: &str,
    span: &SymbolSpan,
    verifier_index: &VerifierIndex,
    importer_index: &ImporterIndex,
) -> SymbolEvidence {
    let bound = side.bound;
    let graph = bound.graph();
    let is_test = is_test_span(side, file, span);
    let mut code_entities = BTreeSet::new();
    if let Some(bindings) = bound.concrete_bindings(span) {
        for owner in bindings.owners() {
            code_entities.insert(owner.clone());
        }
    }
    let symbol_verifiers = verifier_index
        .symbol
        .get(&(file.to_owned(), span.bytes.start, span.bytes.end))
        .cloned()
        .unwrap_or_default();
    let file_verifiers = verifier_index.file.get(file).cloned().unwrap_or_default();
    let mut direct_entities = code_entities.clone();
    direct_entities.extend(symbol_verifiers.iter().cloned());
    direct_entities.extend(file_verifiers.iter().cloned());

    let mut direct_chains = Vec::new();
    for entity in &direct_entities {
        let mut edges = Vec::new();
        if code_entities.contains(entity) {
            push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::DeclaredCode,
                    target: entity.to_string(),
                    detail: Some(format!("code anchor `{file}#{}`", span.qualified)),
                },
            );
        }
        if symbol_verifiers.contains(entity) {
            push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::DeclaredVerifier,
                    target: entity.to_string(),
                    detail: Some(format!("verified by `{file}#{}`", span.qualified)),
                },
            );
        }
        if file_verifiers.contains(entity) {
            push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::DeclaredVerifier,
                    target: entity.to_string(),
                    detail: Some(format!("whole-file verifier (kind: file) `{file}`")),
                },
            );
        }
        let verifier_pin = !code_entities.contains(entity) && symbol_verifiers.contains(entity);
        let pin_span =
            (code_entities.contains(entity) || symbol_verifiers.contains(entity)).then_some(span);
        for edge in entity_facts(graph, side.pin, entity, pin_span, verifier_pin) {
            push_edge(&mut edges, edge);
        }
        direct_chains.push(entity_chain(side, entity, edges));
    }

    let mut components = BTreeSet::new();
    if !is_test {
        components.extend(bound.file_components(file).into_iter().cloned());
    }
    for entity in &direct_entities {
        if let Some(component) = graph.owning_component(entity) {
            components.insert(component);
        }
    }
    let mut component_chains = Vec::new();
    for component in &components {
        let mut edges = Vec::new();
        push_edge(
            &mut edges,
            ImpactEvidenceEdge {
                origin: ImpactEdgeOrigin::ComponentScope,
                target: component.to_string(),
                detail: None,
            },
        );
        for edge in entity_facts(graph, side.pin, component, None, false) {
            push_edge(&mut edges, edge);
        }
        component_chains.push(entity_chain(side, component, edges));
        for rule in graph.incoming(component) {
            if rule.rel != EdgeRel::Scope
                || !matches!(
                    rule.src.kind,
                    EntityKind::Invariant | EntityKind::Constraint
                )
            {
                continue;
            }
            let mut edges = Vec::new();
            push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::ComponentScope,
                    target: rule.src.to_string(),
                    detail: Some(format!("scoped to `{component}`")),
                },
            );
            for edge in entity_facts(graph, side.pin, &rule.src, None, false) {
                push_edge(&mut edges, edge);
            }
            component_chains.push(entity_chain(side, &rule.src, edges));
        }
    }

    let observed_importers = importer_index.summary(side.index, file, Some(span));
    let mut evidence = Vec::new();
    let observed_detail = if observed_importers.samples.is_empty() {
        observed_importers.note.clone()
    } else {
        format!(
            "{}; samples: {}",
            observed_importers.note,
            observed_importers.samples.join(", ")
        )
    };
    push_edge(
        &mut evidence,
        ImpactEvidenceEdge {
            origin: ImpactEdgeOrigin::ObservedImporters,
            target: format!(
                "{} production, {} test",
                observed_importers.production_count, observed_importers.test_count
            ),
            detail: Some(observed_detail),
        },
    );
    for chain in direct_chains.iter().chain(&component_chains) {
        for edge in &chain.edges {
            push_edge(&mut evidence, edge.clone());
        }
    }
    direct_chains.sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.edges.cmp(&b.edges)));
    direct_chains.dedup();
    component_chains.sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.edges.cmp(&b.edges)));
    component_chains.dedup();
    SymbolEvidence {
        direct: direct_chains,
        component: component_chains,
        evidence,
        observed_importers,
    }
}

fn declaration_groups<'a>(
    index: &'a SymbolIndex,
    file: &str,
) -> BTreeMap<String, Vec<&'a SymbolSpan>> {
    let mut groups: BTreeMap<String, Vec<&'a SymbolSpan>> = BTreeMap::new();
    for span in decl_spans(index, file) {
        groups.entry(span_key(span)).or_default().push(span);
    }
    for spans in groups.values_mut() {
        spans.sort_by_key(|span| (span.start_line(), span.end_line()));
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn analyze_changed_symbols(
    change: &RawFileChange,
    class: ImpactFileClass,
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    before_bytes: &BTreeMap<String, Vec<u8>>,
    after_bytes: &BTreeMap<String, Vec<u8>>,
    before_verifiers: &VerifierIndex,
    after_verifiers: &VerifierIndex,
    before_importers: &ImporterIndex,
    after_importers: &ImporterIndex,
) -> Vec<ImpactSymbolChange> {
    if matches!(
        class,
        ImpactFileClass::Spec | ImpactFileClass::NonSource | ImpactFileClass::Ignored
    ) {
        return Vec::new();
    }
    let (old_file, new_file) = change.paths();
    let before_groups = old_file
        .map(|file| declaration_groups(before.index, file))
        .unwrap_or_default();
    let after_groups = new_file
        .map(|file| declaration_groups(after.index, file))
        .unwrap_or_default();
    let keys: BTreeSet<String> = before_groups
        .keys()
        .chain(after_groups.keys())
        .cloned()
        .collect();
    let mut rows = Vec::new();
    for key in keys {
        let before_list = before_groups.get(&key).cloned().unwrap_or_default();
        let after_list = after_groups.get(&key).cloned().unwrap_or_default();
        let mut before_used = vec![false; before_list.len()];
        let mut after_used = vec![false; after_list.len()];
        let mut pairs: Vec<(&SymbolSpan, &SymbolSpan)> = Vec::new();
        let mut after_by_sig: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (idx, span) in after_list.iter().enumerate() {
            let sig_key = crate::drift::signature_hash(span, CURRENT_PIN_SCHEME)
                .unwrap_or_else(|| span.signature().unwrap_or_default().to_owned());
            after_by_sig.entry(sig_key).or_default().push(idx);
        }
        for (bidx, old) in before_list.iter().enumerate() {
            let sig_key = crate::drift::signature_hash(old, CURRENT_PIN_SCHEME)
                .unwrap_or_else(|| old.signature().unwrap_or_default().to_owned());
            if let Some(candidates) = after_by_sig.get(&sig_key)
                && let Some(&aidx) = candidates.iter().find(|&&idx| !after_used[idx])
            {
                after_used[aidx] = true;
                before_used[bidx] = true;
                pairs.push((*old, after_list[aidx]));
            }
        }
        let mut before_rem: Vec<&SymbolSpan> = before_list
            .iter()
            .enumerate()
            .filter_map(|(idx, span)| (!before_used[idx]).then_some(*span))
            .collect();
        let mut after_rem: Vec<&SymbolSpan> = after_list
            .iter()
            .enumerate()
            .filter_map(|(idx, span)| (!after_used[idx]).then_some(*span))
            .collect();
        if before_rem.len() == 1 && after_rem.len() == 1 {
            pairs.push((before_rem.pop().unwrap(), after_rem.pop().unwrap()));
        }
        let ambiguous = !before_rem.is_empty() && !after_rem.is_empty();
        if ambiguous {
            for old in before_rem.drain(..) {
                let file = old_file.unwrap_or(change.path.as_str());
                let evidence =
                    build_symbol_evidence(before, file, old, before_verifiers, before_importers);
                rows.push(ImpactSymbolChange {
                    file: change.path.clone(),
                    old_path: change.old_path.clone(),
                    symbol: old.canonical_name().into_owned(),
                    kind: old.kind().as_str().to_owned(),
                    change: ImpactSymbolChangeKind::Ambiguous,
                    signature_changed: false,
                    body_changed: false,
                    lines: [old.start_line(), old.end_line()],
                    old_lines: Some([old.start_line(), old.end_line()]),
                    direct_obligations: evidence.direct,
                    component_scope_obligations: evidence.component,
                    evidence: evidence.evidence,
                    observed_importers: Some(evidence.observed_importers),
                });
            }
            for new in after_rem.drain(..) {
                let file = new_file.unwrap_or(change.path.as_str());
                let evidence =
                    build_symbol_evidence(after, file, new, after_verifiers, after_importers);
                rows.push(ImpactSymbolChange {
                    file: change.path.clone(),
                    old_path: change.old_path.clone(),
                    symbol: new.canonical_name().into_owned(),
                    kind: new.kind().as_str().to_owned(),
                    change: ImpactSymbolChangeKind::Ambiguous,
                    signature_changed: false,
                    body_changed: false,
                    lines: [new.start_line(), new.end_line()],
                    old_lines: None,
                    direct_obligations: evidence.direct,
                    component_scope_obligations: evidence.component,
                    evidence: evidence.evidence,
                    observed_importers: Some(evidence.observed_importers),
                });
            }
        }

        for (old, new) in pairs {
            let sig_changed = signature_changed(old, new);
            let old_bytes = old_file
                .and_then(|file| before_bytes.get(file))
                .map(Vec::as_slice);
            let new_bytes = new_file
                .and_then(|file| after_bytes.get(file))
                .map(Vec::as_slice);
            let body_changed =
                compare_declaration_bodies(old, new, old_bytes, new_bytes, sig_changed);
            if !sig_changed && !body_changed {
                continue;
            }
            let change_kind = if sig_changed {
                ImpactSymbolChangeKind::SignatureChanged
            } else {
                ImpactSymbolChangeKind::BodyChanged
            };
            let file = new_file.unwrap_or(change.path.as_str());
            let evidence =
                build_symbol_evidence(after, file, new, after_verifiers, after_importers);
            rows.push(ImpactSymbolChange {
                file: change.path.clone(),
                old_path: change.old_path.clone(),
                symbol: new.canonical_name().into_owned(),
                kind: new.kind().as_str().to_owned(),
                change: change_kind,
                signature_changed: sig_changed,
                body_changed,
                lines: [new.start_line(), new.end_line()],
                old_lines: Some([old.start_line(), old.end_line()]),
                direct_obligations: evidence.direct,
                component_scope_obligations: evidence.component,
                evidence: evidence.evidence,
                observed_importers: Some(evidence.observed_importers),
            });
        }

        for old in before_rem {
            let file = old_file.unwrap_or(change.path.as_str());
            let evidence =
                build_symbol_evidence(before, file, old, before_verifiers, before_importers);
            rows.push(ImpactSymbolChange {
                file: change.path.clone(),
                old_path: change.old_path.clone(),
                symbol: old.canonical_name().into_owned(),
                kind: old.kind().as_str().to_owned(),
                change: ImpactSymbolChangeKind::Deleted,
                signature_changed: false,
                body_changed: false,
                lines: [old.start_line(), old.end_line()],
                old_lines: Some([old.start_line(), old.end_line()]),
                direct_obligations: evidence.direct,
                component_scope_obligations: evidence.component,
                evidence: evidence.evidence,
                observed_importers: Some(evidence.observed_importers),
            });
        }
        for new in after_rem {
            let file = new_file.unwrap_or(change.path.as_str());
            let evidence =
                build_symbol_evidence(after, file, new, after_verifiers, after_importers);
            rows.push(ImpactSymbolChange {
                file: change.path.clone(),
                old_path: change.old_path.clone(),
                symbol: new.canonical_name().into_owned(),
                kind: new.kind().as_str().to_owned(),
                change: ImpactSymbolChangeKind::Added,
                signature_changed: false,
                body_changed: false,
                lines: [new.start_line(), new.end_line()],
                old_lines: None,
                direct_obligations: evidence.direct,
                component_scope_obligations: evidence.component,
                evidence: evidence.evidence,
                observed_importers: Some(evidence.observed_importers),
            });
        }
    }
    rows
}

fn label_multisets(
    index: &SymbolIndex,
    file: Option<&str>,
) -> BTreeMap<String, Vec<Option<String>>> {
    let Some(file) = file else {
        return BTreeMap::new();
    };
    let mut out: BTreeMap<String, Vec<Option<String>>> = BTreeMap::new();
    for label in index.file_labels(file) {
        out.entry(label.tag.clone())
            .or_default()
            .push(label.scope_hash.clone());
    }
    for hashes in out.values_mut() {
        hashes.sort();
    }
    out
}

fn changed_label_tags(
    before_index: &SymbolIndex,
    old_file: Option<&str>,
    after_index: &SymbolIndex,
    new_file: Option<&str>,
) -> BTreeSet<String> {
    let before = label_multisets(before_index, old_file);
    let after = label_multisets(after_index, new_file);
    let keys: BTreeSet<String> = before.keys().chain(after.keys()).cloned().collect();
    keys.into_iter()
        .filter(|tag| before.get(tag) != after.get(tag))
        .collect()
}

fn synthetic_verifier_row(
    side: &ImpactSide<'_, '_, '_>,
    file: &str,
    symbol: String,
    kind: &str,
    change_kind: ImpactSymbolChangeKind,
    entities: &BTreeSet<EntityKey>,
    detail: String,
) -> ImpactSymbolChange {
    let graph = side.bound.graph();
    let mut direct = Vec::new();
    let mut evidence = Vec::new();
    for entity in entities {
        let mut edges = Vec::new();
        push_edge(
            &mut edges,
            ImpactEvidenceEdge {
                origin: ImpactEdgeOrigin::DeclaredVerifier,
                target: entity.to_string(),
                detail: Some(detail.clone()),
            },
        );
        for edge in entity_facts(graph, side.pin, entity, None, false) {
            push_edge(&mut edges, edge);
        }
        direct.push(entity_chain(side, entity, edges.clone()));
        for edge in edges {
            push_edge(&mut evidence, edge);
        }
    }
    ImpactSymbolChange {
        file: file.to_owned(),
        old_path: None,
        symbol,
        kind: kind.to_owned(),
        change: change_kind,
        signature_changed: false,
        body_changed: false,
        lines: [1, 1],
        old_lines: None,
        direct_obligations: direct,
        component_scope_obligations: Vec::new(),
        evidence,
        observed_importers: None,
    }
}

fn broken_anchors(side: &ImpactSide<'_, '_, '_>) -> BTreeSet<(EntityKey, String)> {
    let mut broken = BTreeSet::new();
    if !side.has_spec {
        return broken;
    }
    let bound = side.bound;
    let graph = bound.graph();
    for (key, binding) in &graph.impl_bindings {
        let owned = bound.owned_files_for_entity(key);
        for code in &binding.code {
            let is_broken = match code {
                CodeRef::Symbol(sym) => {
                    let (resolution, _) = if key.kind == EntityKind::Component {
                        bound.resolve_component_symbol(sym)
                    } else {
                        bound.resolve_scoped_symbol_ref(owned, sym)
                    };
                    !matches!(resolution, AnchorResolution::Unique(_))
                }
                CodeRef::File(file_ref) => {
                    let norm = normalize_repo_path(&file_ref.path);
                    !SpecDir::is_safe_relative_path(norm.as_ref())
                        || !bound.repo_files().contains(norm.as_ref())
                }
                CodeRef::Label(label_ref) => bound
                    .index()
                    .resolve_label(owned, label_ref.as_str())
                    .is_empty(),
                CodeRef::Glob(_) | CodeRef::Package(_) => false,
            };
            if is_broken {
                broken.insert((key.clone(), format!("code:{code}")));
            }
        }
        for verifier in &binding.verifiers {
            let is_broken = match verifier {
                VerifierRef::Symbol(sym) => {
                    let (resolution, _) =
                        AnchorResolution::resolve_verification(bound.index(), sym);
                    !matches!(resolution, AnchorResolution::Unique(_))
                }
                VerifierRef::File(file_ref) => {
                    let norm = normalize_repo_path(&file_ref.path);
                    !SpecDir::is_safe_relative_path(norm.as_ref())
                        || !bound.repo_files().contains(norm.as_ref())
                }
                VerifierRef::Label(label_ref) => {
                    let scoped = bound.verifier_scoped_files(key);
                    bound
                        .index()
                        .resolve_label(&scoped, label_ref.as_str())
                        .is_empty()
                }
            };
            if is_broken {
                broken.insert((key.clone(), format!("verifier:{verifier:?}")));
            }
        }
    }
    broken
}

fn head_has_broken_anchors(
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
) -> bool {
    let before_broken = broken_anchors(before);
    broken_anchors(after)
        .into_iter()
        .any(|anchor| !before_broken.contains(&anchor))
}

#[derive(Default)]
struct EdgeSamples(Vec<String>);

impl EdgeSamples {
    fn add(&mut self, sample: String) {
        if self.0.len() < 5 && !self.0.contains(&sample) {
            self.0.push(sample);
        }
    }
}

fn bound_import_edges(
    side: &ImpactSide<'_, '_, '_>,
    file: &str,
    source_bytes: Option<&[u8]>,
) -> BTreeMap<(String, String), EdgeSamples> {
    let mut edges: BTreeMap<(String, String), EdgeSamples> = BTreeMap::new();
    if !side.index.contains_file(file) {
        return edges;
    }
    let all_owners = if side.has_spec {
        side.bound.primary_file_components(file)
    } else {
        BTreeSet::new()
    };
    let is_mixed_file = side.has_spec
        && all_owners.len() > 1
        && !side.bound.file_all_symbol_owners(file).is_empty();
    let mut mixed_cache = crate::drift::MixedFileCache::default();
    for imp in side.index.file_imports(file) {
        let sample = format!("{file}:{}", imp.start_line());
        if side.has_spec {
            let sources = if is_mixed_file {
                side.bound
                    .attribute_mixed_import_with_bytes(
                        file,
                        imp,
                        &all_owners,
                        source_bytes,
                        &mut mixed_cache,
                    )
                    .0
            } else {
                all_owners.clone()
            };
            let targets = side.bound.import_components(imp);
            for source in sources {
                for target in targets.keys() {
                    if source == *target {
                        continue;
                    }
                    edges
                        .entry((source.to_string(), target.to_string()))
                        .or_default()
                        .add(sample.clone());
                }
            }
        } else {
            let outcome = side.index.resolve_import_for_scan_outcome(imp);
            for (dest, _route) in outcome.resolution.reachable_files(imp) {
                let dest_file = normalize_repo_path(&dest.file).into_owned();
                edges
                    .entry((file.to_owned(), dest_file))
                    .or_default()
                    .add(sample.clone());
            }
        }
    }
    edges
}

fn sample_location(sample: &str) -> Option<SourceLoc> {
    let (file, line) = sample.rsplit_once(':')?;
    let line = line.parse::<u64>().ok()?;
    Some(SourceLoc {
        file: Path::new(file).to_path_buf(),
        line,
    })
}

fn declared_status(
    workspace: Option<&Workspace>,
    from: &str,
    to: &str,
    samples: &[String],
) -> ImportEdgeDeclaredStatus {
    let Some(workspace) = workspace else {
        return ImportEdgeDeclaredStatus::NoSpec;
    };
    let graph = &workspace.graph;
    let (Ok(from_key), Ok(to_key)) = (from.parse::<EntityKey>(), to.parse::<EntityKey>()) else {
        return ImportEdgeDeclaredStatus::NoSpec;
    };
    if from_key.kind != EntityKind::Component || to_key.kind != EntityKind::Component {
        return ImportEdgeDeclaredStatus::NoSpec;
    }
    if graph.component_forbids(&from_key).origin(&to_key).is_some() {
        let mut diagnostic = Diagnostic::new(Rule::ArchForbiddenDep, "forbidden import edge")
            .with_entity(from_key.clone());
        if let Some(loc) = samples.first().and_then(|sample| sample_location(sample)) {
            diagnostic = diagnostic.with_loc(Some(loc));
        }
        let mut diagnostics = vec![diagnostic];
        let report = workspace.apply_waivers(&mut diagnostics);
        if !report.waived.is_empty() {
            return ImportEdgeDeclaredStatus::Waived;
        }
        return ImportEdgeDeclaredStatus::Forbidden;
    }
    let ancestors = graph.component_ancestors(&to_key);
    if graph.outgoing(&from_key).iter().any(|edge| {
        edge.rel == EdgeRel::Uses && (edge.dst == to_key || ancestors.contains(&edge.dst))
    }) {
        ImportEdgeDeclaredStatus::AllowedUses
    } else {
        ImportEdgeDeclaredStatus::Undeclared
    }
}

fn analyze_import_edges(
    changes: &[RawFileChange],
    file_classes: &BTreeMap<String, ImpactFileClass>,
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    raw_paths: &[String],
) -> (Vec<ImportEdgeDelta>, Vec<ImportEdgeDelta>) {
    let mut added: BTreeMap<(String, String), (ImportEdgeDeclaredStatus, EdgeSamples)> =
        BTreeMap::new();
    let mut removed: BTreeMap<(String, String), (ImportEdgeDeclaredStatus, EdgeSamples)> =
        BTreeMap::new();
    let workspace = if after.has_spec {
        Some(after.workspace)
    } else if before.has_spec {
        Some(before.workspace)
    } else {
        None
    };

    let mut edge_pairs: Vec<(Option<String>, Option<String>)> = Vec::new();
    let mut changed_paths: BTreeSet<String> = BTreeSet::new();
    for change in changes {
        let class = file_classes
            .get(&change.path)
            .copied()
            .unwrap_or(ImpactFileClass::NonSource);
        if matches!(
            class,
            ImpactFileClass::Spec
                | ImpactFileClass::NonSource
                | ImpactFileClass::Ignored
                | ImpactFileClass::Test
        ) {
            continue;
        }
        let old_path = match change.status {
            ImpactChangeStatus::Added => None,
            _ => Some(
                change
                    .old_path
                    .clone()
                    .unwrap_or_else(|| change.path.clone()),
            ),
        };
        let new_path = match change.status {
            ImpactChangeStatus::Deleted => None,
            _ => Some(change.path.clone()),
        };
        if let Some(path) = &old_path {
            changed_paths.insert(path.clone());
        }
        if let Some(path) = &new_path {
            changed_paths.insert(path.clone());
        }
        edge_pairs.push((old_path, new_path));
    }
    let mut routing_files: BTreeSet<String> = after
        .index
        .routing_affected(before.index, raw_paths)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let spec_changed = raw_paths.iter().any(|path| path.starts_with(".ael/"));
    let mut changed_owners: BTreeSet<String> = BTreeSet::new();
    if before.has_spec && after.has_spec {
        for file in after.index.parsed_files() {
            if before.bound.file_components(file) != after.bound.file_components(file)
                || before.bound.primary_file_components(file)
                    != after.bound.primary_file_components(file)
            {
                changed_owners.insert(file.to_owned());
            }
        }
    }
    if spec_changed || !changed_owners.is_empty() {
        let candidates: Vec<String> = if spec_changed {
            after.index.parsed_files().map(str::to_owned).collect()
        } else {
            changed_owners.iter().cloned().collect()
        };
        for file in candidates {
            if changed_paths.contains(&file) || routing_files.contains(&file) {
                continue;
            }
            let mut affected = changed_owners.contains(&file);
            if !affected {
                for imp in after.index.file_imports(&file) {
                    if after.index.resolve_import(imp).files.iter().any(|target| {
                        changed_owners.contains(normalize_repo_path(&target.file).as_ref())
                    }) {
                        affected = true;
                        break;
                    }
                }
            }
            if affected {
                routing_files.insert(file);
            }
        }
    }
    for file in routing_files {
        if after.index.contains_file(&file) && !changed_paths.contains(&file) {
            edge_pairs.push((Some(file.clone()), Some(file)));
        }
    }
    edge_pairs.sort();
    edge_pairs.dedup();

    let before_paths: BTreeSet<String> = edge_pairs
        .iter()
        .filter_map(|(old_path, _)| old_path.clone())
        .collect();
    let after_paths: BTreeSet<String> = edge_pairs
        .iter()
        .filter_map(|(_, new_path)| new_path.clone())
        .collect();
    let before_bytes = preload_side_bytes(before, &before_paths);
    let after_bytes = preload_side_bytes(after, &after_paths);

    for (old_path, new_path) in edge_pairs {
        let before_edges = old_path
            .as_deref()
            .map(|file| bound_import_edges(before, file, before_bytes.get(file).map(Vec::as_slice)))
            .unwrap_or_default();
        let after_edges = new_path
            .as_deref()
            .map(|file| bound_import_edges(after, file, after_bytes.get(file).map(Vec::as_slice)))
            .unwrap_or_default();
        for ((from, to), samples) in &after_edges {
            if before_edges.contains_key(&(from.clone(), to.clone())) {
                continue;
            }
            let status = declared_status(workspace, from, to, &samples.0);
            let entry = added
                .entry((from.clone(), to.clone()))
                .or_insert_with(|| (status, EdgeSamples::default()));
            for sample in &samples.0 {
                entry.1.add(sample.clone());
            }
        }
        for ((from, to), samples) in &before_edges {
            if after_edges.contains_key(&(from.clone(), to.clone())) {
                continue;
            }
            let status = declared_status(workspace, from, to, &samples.0);
            let entry = removed
                .entry((from.clone(), to.clone()))
                .or_insert_with(|| (status, EdgeSamples::default()));
            for sample in &samples.0 {
                entry.1.add(sample.clone());
            }
        }
    }
    let to_rows = |map: BTreeMap<(String, String), (ImportEdgeDeclaredStatus, EdgeSamples)>,
                   change: ImportEdgeChangeKind| {
        map.into_iter()
            .map(|((from, to), (status, samples))| ImportEdgeDelta {
                from,
                to,
                change,
                declared_status: status,
                samples: samples.0,
            })
            .collect::<Vec<_>>()
    };
    (
        to_rows(added, ImportEdgeChangeKind::Added),
        to_rows(removed, ImportEdgeChangeKind::Removed),
    )
}

fn spec_state(before: &ImpactSide<'_, '_, '_>, after: &ImpactSide<'_, '_, '_>) -> ImpactSpecState {
    if before.compile_errors.is_empty() && after.compile_errors.is_empty() {
        match (before.has_spec, after.has_spec) {
            (true, true) => ImpactSpecState::BothCompiled,
            (false, true) => ImpactSpecState::Added,
            (true, false) => ImpactSpecState::Removed,
            (false, false) => ImpactSpecState::None,
        }
    } else {
        ImpactSpecState::PartialCompile {
            base_errors: before.compile_errors.clone(),
            head_errors: after.compile_errors.clone(),
        }
    }
}

/// Assemble a complete [`DiffImpactReport`] from raw changes and both snapshots.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_diff_impact_report(
    base: &GitRev,
    head: &DiffTarget,
    paths: &[String],
    raw_changes: Vec<RawFileChange>,
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    fidelity: Option<IndexFidelity>,
    mut degraded_notes: Vec<String>,
) -> DiffImpactReport {
    let state = spec_state(before, after);
    let partial = matches!(state, ImpactSpecState::PartialCompile { .. });
    let raw_paths: Vec<String> = raw_changes
        .iter()
        .flat_map(|change| std::iter::once(change.path.clone()).chain(change.old_path.clone()))
        .collect();
    let changes: Vec<RawFileChange> = raw_changes
        .into_iter()
        .filter(|change| matches_path_filter(change, paths))
        .collect();
    let mut file_rows = Vec::new();
    let mut file_classes = BTreeMap::new();
    for change in &changes {
        let (class, owners, previous_owners) = classify_file(change, before, after);
        file_classes.insert(change.path.clone(), class);
        file_rows.push(ImpactFileRow {
            path: change.path.clone(),
            old_path: change.old_path.clone(),
            status: change.status,
            class,
            owners,
            previous_owners,
        });
    }
    let before_verifiers = VerifierIndex::build(before);
    let after_verifiers = VerifierIndex::build(after);
    let before_importers = ImporterIndex::build(before.index);
    let after_importers = ImporterIndex::build(after.index);
    let mut before_paths = BTreeSet::new();
    let mut after_paths = BTreeSet::new();
    for change in &changes {
        let (old, new) = change.paths();
        before_paths.extend(old.map(str::to_owned));
        after_paths.extend(new.map(str::to_owned));
    }
    let before_bytes = preload_side_bytes(before, &before_paths);
    let after_bytes = preload_side_bytes(after, &after_paths);

    let mut symbols = Vec::new();
    for change in &changes {
        let class = file_classes
            .get(&change.path)
            .copied()
            .unwrap_or(ImpactFileClass::NonSource);
        let mut rows = analyze_changed_symbols(
            change,
            class,
            before,
            after,
            &before_bytes,
            &after_bytes,
            &before_verifiers,
            &after_verifiers,
            &before_importers,
            &after_importers,
        );
        let (old_file, new_file) = change.paths();
        // Label verifier edits surface even when comments do not change declaration hashes.
        let changed_tags = changed_label_tags(before.index, old_file, after.index, new_file);
        for tag in changed_tags {
            let mut entities = BTreeSet::new();
            if let Some(file) = new_file
                && let Some(found) = after_verifiers.label.get(&(file.to_owned(), tag.clone()))
            {
                entities.extend(found.iter().cloned());
            }
            if let Some(file) = old_file
                && let Some(found) = before_verifiers.label.get(&(file.to_owned(), tag.clone()))
            {
                entities.extend(found.iter().cloned());
            }
            if entities.is_empty() {
                continue;
            }
            let side = if new_file.is_some() { after } else { before };
            let file = new_file.or(old_file).unwrap_or(change.path.as_str());
            let kind = if new_file.is_none() {
                ImpactSymbolChangeKind::Deleted
            } else if old_file.is_none() {
                ImpactSymbolChangeKind::Added
            } else {
                ImpactSymbolChangeKind::BodyChanged
            };
            rows.push(synthetic_verifier_row(
                side,
                file,
                format!("@ael-label {tag}"),
                "label",
                kind,
                &entities,
                format!("verifier label `@ael-label {tag}`"),
            ));
        }
        // Whole-file proof/verifier edits surface even without declarations (e.g. `.tla`, `.txt`).
        if rows.is_empty() {
            let mut entities = BTreeSet::new();
            if let Some(file) = new_file
                && let Some(found) = after_verifiers.file.get(file)
            {
                entities.extend(found.iter().cloned());
            }
            if let Some(file) = old_file
                && let Some(found) = before_verifiers.file.get(file)
            {
                entities.extend(found.iter().cloned());
            }
            if !entities.is_empty() {
                let side = if new_file.is_some() { after } else { before };
                let file = new_file.or(old_file).unwrap_or(change.path.as_str());
                let kind = match change.status {
                    ImpactChangeStatus::Deleted => ImpactSymbolChangeKind::Deleted,
                    ImpactChangeStatus::Added => ImpactSymbolChangeKind::Added,
                    _ => ImpactSymbolChangeKind::BodyChanged,
                };
                rows.push(synthetic_verifier_row(
                    side,
                    file,
                    change.path.clone(),
                    "file",
                    kind,
                    &entities,
                    format!("whole-file verifier (kind: file) `{file}`"),
                ));
            }
        }
        symbols.extend(rows);
    }
    symbols.sort_by(|a, b| {
        (&a.file, &a.symbol, a.lines, a.change).cmp(&(&b.file, &b.symbol, b.lines, b.change))
    });
    symbols.dedup();
    let (added_import_edges, removed_import_edges) =
        analyze_import_edges(&changes, &file_classes, before, after, &raw_paths);
    let has_forbidden_edge_additions = added_import_edges
        .iter()
        .any(|edge| edge.declared_status == ImportEdgeDeclaredStatus::Forbidden);
    let has_broken_anchors = head_has_broken_anchors(before, after);
    let has_breaking_changes = has_forbidden_edge_additions || has_broken_anchors;

    let mut unmodeled = Vec::new();
    let mut unmodeled_keys = BTreeSet::new();
    let mut push_unmodeled = |row: UnmodeledChangeRow| {
        let key = (row.file.clone(), row.symbol.clone(), row.kind);
        if unmodeled_keys.insert(key) {
            unmodeled.push(row);
        }
    };
    if partial {
        let head_model_available = after.has_spec && after.compile_errors.is_empty();
        for row in &file_rows {
            if matches!(
                row.class,
                ImpactFileClass::Spec | ImpactFileClass::NonSource | ImpactFileClass::Ignored
            ) {
                continue;
            }
            let has_head_model = head_model_available && row.status != ImpactChangeStatus::Deleted;
            if has_head_model {
                if row.class == ImpactFileClass::Unmodeled {
                    push_unmodeled(UnmodeledChangeRow {
                        file: row.path.clone(),
                        symbol: None,
                        kind: UnmodeledChangeKind::UnownedFile,
                        reason: "production source has no owning component on head".to_owned(),
                    });
                }
            } else {
                push_unmodeled(UnmodeledChangeRow {
                    file: row.path.clone(),
                    symbol: None,
                    kind: UnmodeledChangeKind::ModelUnavailable,
                    reason:
                        "partial spec compilation; ownership and obligation evidence is incomplete"
                            .to_owned(),
                });
            }
        }
        if head_model_available {
            for symbol in &symbols {
                if symbol.change == ImpactSymbolChangeKind::Deleted {
                    continue;
                }
                let class = file_classes
                    .get(&symbol.file)
                    .copied()
                    .unwrap_or(ImpactFileClass::Unmodeled);
                if matches!(class, ImpactFileClass::Owned | ImpactFileClass::Test)
                    && symbol.direct_obligations.is_empty()
                {
                    push_unmodeled(UnmodeledChangeRow {
                        file: symbol.file.clone(),
                        symbol: Some(symbol.symbol.clone()),
                        kind: UnmodeledChangeKind::UnanchoredSymbol,
                        reason: "changed symbol has no direct spec anchor; file/component obligations may still apply".to_owned(),
                    });
                }
            }
        }
    } else if !after.has_spec {
        for row in &file_rows {
            if matches!(
                row.class,
                ImpactFileClass::Owned | ImpactFileClass::Unmodeled | ImpactFileClass::Test
            ) {
                push_unmodeled(UnmodeledChangeRow {
                    file: row.path.clone(),
                    symbol: None,
                    kind: UnmodeledChangeKind::NoSpec,
                    reason: "no compiled spec on head; source/import/test impact only".to_owned(),
                });
            }
        }
    } else {
        for row in &file_rows {
            if row.class == ImpactFileClass::Unmodeled {
                push_unmodeled(UnmodeledChangeRow {
                    file: row.path.clone(),
                    symbol: None,
                    kind: UnmodeledChangeKind::UnownedFile,
                    reason: "production source has no owning component on head".to_owned(),
                });
            }
        }
        for symbol in &symbols {
            let class = file_classes
                .get(&symbol.file)
                .copied()
                .unwrap_or(ImpactFileClass::Unmodeled);
            if matches!(class, ImpactFileClass::Owned | ImpactFileClass::Test)
                && symbol.direct_obligations.is_empty()
            {
                push_unmodeled(UnmodeledChangeRow {
                    file: symbol.file.clone(),
                    symbol: Some(symbol.symbol.clone()),
                    kind: UnmodeledChangeKind::UnanchoredSymbol,
                    reason: "changed symbol has no direct spec anchor; file/component obligations may still apply".to_owned(),
                });
            }
        }
    }

    // Use the same path filter, pinned snapshots and verifier indexes as symbol impact.
    let changed_obligations = if after.has_spec && !partial {
        let touched = collect_touched_entities(
            &changes,
            before,
            after,
            &before_verifiers,
            &after_verifiers,
            |change| change.changed_lines(&before_bytes, &after_bytes),
        );
        match ImpactObligationsSummary::build(after, &touched, &unmodeled) {
            Ok(summary) => Some(summary),
            Err(error) => {
                degraded_notes.push(format!("Changed obligations unavailable: {error}"));
                None
            }
        }
    } else {
        None
    };

    DiffImpactReport {
        changed_obligations,
        base: base.clone(),
        head: head.clone(),
        paths: paths.to_vec(),
        files: file_rows,
        symbols,
        added_import_edges,
        removed_import_edges,
        unmodeled_changes: unmodeled,
        has_forbidden_edge_additions,
        has_broken_anchors,
        has_breaking_changes,
        honesty: ImpactHonesty {
            spec_state: state,
            signature_method: "AST-normalized signature comparison (same normalization as pins); macro-generated signatures may be missed".to_owned(),
            importers_note: "import-level only; does not prove runtime invocation".to_owned(),
            fidelity,
            degraded_notes,
        },
    }
}

fn span_intersects_lines(span: &SymbolSpan, lines: &BTreeSet<usize>) -> bool {
    if lines.is_empty() {
        return false;
    }
    let start = span.start_line();
    let end = span.end_line();
    lines.iter().any(|&line| line >= start && line <= end)
}

fn collect_touched_entities(
    raw_changes: &[RawFileChange],
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    before_verifiers: &VerifierIndex,
    after_verifiers: &VerifierIndex,
    mut changed_lines: impl FnMut(&RawFileChange) -> ChangedLines,
) -> BTreeSet<EntityKey> {
    let mut seeds: BTreeSet<EntityKey> = BTreeSet::new();
    let spec_changed = raw_changes.iter().any(|change| {
        change.path.starts_with(".ael/")
            || change
                .old_path
                .as_deref()
                .is_some_and(|path| path.starts_with(".ael/"))
    });
    if spec_changed {
        let before_graph = &before.workspace.graph;
        let after_graph = &after.workspace.graph;
        let keys: BTreeSet<EntityKey> = before_graph
            .entities
            .keys()
            .chain(after_graph.entities.keys())
            .cloned()
            .collect();
        for key in keys {
            let before_entity = before_graph.entities.get(&key);
            let after_entity = after_graph.entities.get(&key);
            // Source coordinates can move when a different declaration is edited.
            let changed = match (before_entity, after_entity) {
                (Some(old), Some(new)) if old.loc != new.loc => {
                    let mut comparable = old.clone();
                    comparable.loc.clone_from(&new.loc);
                    comparable != *new
                }
                _ => before_entity != after_entity,
            };
            if changed {
                seeds.insert(key.clone());
                continue;
            }
            if before_graph.impl_bindings.get(&key) != after_graph.impl_bindings.get(&key) {
                seeds.insert(key.clone());
                continue;
            }
            let before_edges = (before_graph.outgoing(&key), before_graph.incoming(&key));
            let after_edges = (after_graph.outgoing(&key), after_graph.incoming(&key));
            if before_edges != after_edges {
                seeds.insert(key);
            }
        }
    }

    for change in raw_changes {
        if change.path.starts_with(".ael/")
            || change
                .old_path
                .as_deref()
                .is_some_and(|path| path.starts_with(".ael/"))
        {
            continue;
        }
        let (before_file, after_file) = change.paths();
        let lines = changed_lines(change);
        let tags = changed_label_tags(before.index, before_file, after.index, after_file);
        for (side, file, verifiers, edited) in [
            (before, before_file, before_verifiers, &lines.old),
            (after, after_file, after_verifiers, &lines.new),
        ] {
            let Some(file) = file else { continue };
            for span in decl_spans(side.index, file) {
                if !span_intersects_lines(span, edited) {
                    continue;
                }
                if let Some(bindings) = side.bound.concrete_bindings(span) {
                    seeds.extend(bindings.owners().cloned());
                }
                seeds.extend(side.bound.symbol_owners(span).into_iter().cloned());
                if let Some(found) =
                    verifiers
                        .symbol
                        .get(&(file.to_owned(), span.bytes.start, span.bytes.end))
                {
                    seeds.extend(found.iter().cloned());
                }
            }
            // Resolved sites constrain repeated label names to the binding's ownership scope.
            if let Some(bindings) = side.bound.file_bindings(file) {
                for site in &bindings.sites {
                    if site.label.as_ref().is_none_or(|label| {
                        edited.contains(&label.line) || tags.contains(&label.tag)
                    }) {
                        seeds.insert(site.entity.parse().expect("binding site has an entity key"));
                    }
                }
            }
            if let Some(found) = verifiers.file.get(file) {
                seeds.extend(found.iter().cloned());
            }
            for tag in &tags {
                if let Some(found) = verifiers.label.get(&(file.to_owned(), tag.clone())) {
                    seeds.extend(found.iter().cloned());
                }
            }
        }
    }

    // Expand anchored seeds through applicable obligations (satisfies/preserves/scope).
    let mut touched = BTreeSet::new();
    let mut queue: Vec<EntityKey> = seeds.into_iter().collect();
    while let Some(key) = queue.pop() {
        if !touched.insert(key.clone()) {
            continue;
        }
        let graph = if after.workspace.graph.entities.contains_key(&key) {
            &after.workspace.graph
        } else {
            &before.workspace.graph
        };
        if !graph.entities.contains_key(&key) {
            continue;
        }
        for edge in graph.outgoing(&key) {
            if matches!(
                edge.rel,
                EdgeRel::Parent
                    | EdgeRel::Satisfies
                    | EdgeRel::Preserves
                    | EdgeRel::Sanitizes
                    | EdgeRel::Component
            ) {
                queue.push(edge.dst.clone());
            }
        }
        for edge in graph.incoming(&key) {
            if edge.rel == EdgeRel::Scope {
                queue.push(edge.src.clone());
            }
        }
    }
    touched
}

/// Detect entities touched by the working-tree edit relative to `base` for
/// `ael vet --section obligations --changed`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn touched_entities_for_vet(
    repo_root: &Path,
    base: &GitRev,
    head_workspace: &Workspace,
    head_index: &SymbolIndex,
    head_bound: &BoundWorkspace<'_>,
    head_pin: Option<&Pinfile>,
    head_config: &IndexConfig,
    head_snapshot: &SourceSnapshot,
) -> EngineResult<BTreeSet<EntityKey>> {
    let git = GitRepo::new(repo_root);
    if git.discover_optional().map_err(EngineError::Git)?.is_none() {
        return Err(EngineError::InvalidInput(
            "`--changed` requires a Git repository".to_owned(),
        ));
    }
    let base_oid = git
        .resolve_rev(base)
        .map_err(crate::session::revision_lookup_error)?;
    let pinned_base = GitRev::from_resolved_oid(base_oid.clone());
    let before_has_spec = revision_has_authored_spec(&git, &pinned_base)?;
    let before_workspace = if before_has_spec {
        git.compile_revision_str(&base_oid)
            .map_err(EngineError::Compile)?
    } else {
        revision_manifest_workspace(&git, &pinned_base).unwrap_or_default()
    };
    let (before_config, _) = build_base_index_config(
        &before_workspace,
        IgnoreFilter::new(before_workspace.settings.ignore.clone()),
    );
    let before_index = git
        .index_revision_with_cache(&before_config, &base_oid, &LoweringCache::default())
        .map_err(EngineError::Git)?;
    let before_pin = git.read_revision_pins(&pinned_base).ok().flatten();
    let before_bound = git
        .bind_revision(&before_workspace.graph, &before_index, &pinned_base)
        .map_err(EngineError::Git)?;
    let raw_changes = raw_file_changes(
        &git,
        &pinned_base,
        &DiffTarget::Worktree,
        Some(&before_index),
        Some(head_bound),
    )?;
    let before = ImpactSide {
        workspace: &before_workspace,
        index: &before_index,
        bound: &before_bound,
        pin: before_pin.as_ref(),
        config: &before_config,
        has_spec: before_has_spec,
        compile_errors: before_workspace.compile_error_messages(),
        revision_oid: Some(base_oid),
        repo_root,
    };
    let after = ImpactSide {
        workspace: head_workspace,
        index: head_index,
        bound: head_bound,
        pin: head_pin,
        config: head_config,
        has_spec: true,
        compile_errors: head_workspace.compile_error_messages(),
        revision_oid: None,
        repo_root,
    };
    let (renamed, files): (Vec<_>, Vec<_>) = raw_changes
        .iter()
        .partition(|change| change.status == ImpactChangeStatus::Renamed);
    let mut lines = git
        .changed_lines_in(
            &pinned_base,
            &DiffTarget::Worktree,
            &files
                .into_iter()
                .map(|change| change.path.clone())
                .collect::<Vec<_>>(),
            head_snapshot,
        )
        .map_err(EngineError::Git)?;
    if !renamed.is_empty() {
        let old_paths = renamed
            .iter()
            .filter_map(|change| change.old_path.clone())
            .collect();
        let old_bytes = preload_side_bytes(&before, &old_paths);
        for change in renamed {
            lines.insert(
                change.path.clone(),
                change.changed_lines(&old_bytes, &head_snapshot.bytes),
            );
        }
    }
    Ok(collect_touched_entities(
        &raw_changes,
        &before,
        &after,
        &VerifierIndex::build(&before),
        &VerifierIndex::build(&after),
        |change| {
            lines
                .remove(&change.path)
                .expect("line diff for each change")
        },
    ))
}

/// Load manifest-only `[ael]` settings from a revision's `.ael/kcl.mod`, when present.
pub(crate) fn revision_manifest_workspace(git: &GitRepo<'_>, rev: &GitRev) -> Option<Workspace> {
    let repo = git.open_repo().ok()?;
    let tree = git.ael_tree(&repo, rev.as_str()).ok()??;
    let entry = tree.lookup_entry_by_path("kcl.mod").ok()??;
    if !entry.mode().is_blob() {
        return None;
    }
    let blob = entry.object().ok()?;
    let text = std::str::from_utf8(&blob.data).ok()?;
    let dir = tempfile::tempdir().ok()?;
    let ael_dir = dir.path().join(".ael");
    std::fs::create_dir_all(&ael_dir).ok()?;
    std::fs::write(ael_dir.join("kcl.mod"), text).ok()?;
    let mut manifest = ael_kcl::KclManifest::load(&ael_dir).ok()?;
    let settings = manifest.take_index_settings().ok()?;
    Some(Workspace {
        settings,
        ..Workspace::default()
    })
}

/// Whether a revision tree contains at least one authored `.k` file under `.ael/`.
pub(crate) fn revision_has_authored_spec(git: &GitRepo<'_>, rev: &GitRev) -> EngineResult<bool> {
    let repo = git.open_repo().map_err(EngineError::Git)?;
    let Some(tree) = git
        .ael_tree(&repo, rev.as_str())
        .map_err(EngineError::Git)?
    else {
        return Ok(false);
    };
    let entries = tree
        .traverse()
        .breadthfirst
        .files()
        .map_err(|err| EngineError::Git(anyhow::Error::new(err)))?;
    for entry in entries {
        let Ok(path) = std::str::from_utf8(entry.filepath.as_ref()) else {
            continue;
        };
        if !path.ends_with(".k") {
            continue;
        }
        if path.starts_with(".gen/") || path.starts_with(".git/") {
            continue;
        }
        return Ok(true);
    }
    Ok(false)
}

/// Render a [`DiffImpactReport`] as concise Markdown.
#[must_use]
pub fn render_diff_impact_markdown(report: &DiffImpactReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Diff impact: {}..{}", report.base, report.head);
    let _ = writeln!(
        out,
        "\nSpec state: `{}` | Breaking: {} | Forbidden edge additions: {} | Broken anchors: {}",
        report.honesty.spec_state.label(),
        report.has_breaking_changes,
        report.has_forbidden_edge_additions,
        report.has_broken_anchors
    );
    if let ImpactSpecState::PartialCompile {
        base_errors,
        head_errors,
    } = &report.honesty.spec_state
    {
        if !base_errors.is_empty() {
            let _ = writeln!(out, "- Base compile errors: {}", base_errors.join("; "));
        }
        if !head_errors.is_empty() {
            let _ = writeln!(out, "- Head compile errors: {}", head_errors.join("; "));
        }
    }
    let _ = writeln!(out, "- Signatures: {}", report.honesty.signature_method);
    let partial_availability = report
        .symbols
        .iter()
        .filter_map(|symbol| symbol.observed_importers.as_ref()?.availability.as_deref())
        .next();
    if let Some(availability) = partial_availability {
        let _ = writeln!(
            out,
            "- Importers: {} (availability: {availability})",
            report.honesty.importers_note
        );
    } else {
        let _ = writeln!(out, "- Importers: {}", report.honesty.importers_note);
    }
    for note in &report.honesty.degraded_notes {
        let _ = writeln!(out, "- Degraded: {note}");
    }

    let _ = writeln!(out, "\n## Changed files ({})", report.files.len());
    if report.files.is_empty() {
        out.push_str("- None.\n");
    }
    for row in &report.files {
        let rename = row
            .old_path
            .as_deref()
            .map(|old| format!(" (from `{old}`)"))
            .unwrap_or_default();
        let owners = if row.owners.is_empty() {
            String::new()
        } else {
            format!(" — owners: {}", row.owners.join(", "))
        };
        let previous = if row.previous_owners.is_empty() || row.previous_owners == row.owners {
            String::new()
        } else {
            format!(" — previous owners: {}", row.previous_owners.join(", "))
        };
        let _ = writeln!(
            out,
            "- `{}`{rename} [{:?}] {}{owners}{previous}",
            row.path,
            row.status,
            format!("{:?}", row.class).to_ascii_lowercase()
        );
    }

    if let Some(summary) = &report.changed_obligations {
        let _ = writeln!(
            out,
            "\n## Changed obligations ({} at head, advisory)",
            summary.touched.len()
        );
        for (status, count) in &summary.status_counts {
            let _ = write!(out, " {status} {count}");
        }
        if !summary.touched.is_empty() {
            out.push_str(" | precision");
            for (precision, count) in &summary.precision_counts {
                let _ = write!(out, " {precision} {count}");
            }
            out.push('\n');
        }
        for row in &summary.touched {
            let _ = writeln!(
                out,
                "- `{}` — {}, {} ({} verifiers, {} gaps)",
                row.entity, row.status, row.evidence_precision, row.verifier_count, row.gap_count
            );
        }
        if !summary.uncovered_paths.is_empty() {
            let _ = writeln!(
                out,
                "Uncovered paths: {}",
                crate::render::code_list(summary.uncovered_paths.iter())
            );
        }
    }

    let mut unique_component_obligations: BTreeSet<(String, String)> = BTreeSet::new();
    let _ = writeln!(out, "\n## Changed symbols ({})", report.symbols.len());
    if report.symbols.is_empty() {
        out.push_str("- None.\n");
    }
    for symbol in &report.symbols {
        let rename = symbol
            .old_path
            .as_deref()
            .map(|old| format!(" (from `{old}`)"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "\n### `{}` ({}, {}){rename}",
            symbol.symbol,
            symbol.kind,
            format!("{:?}", symbol.change).to_ascii_lowercase()
        );
        let _ = writeln!(
            out,
            "- `{}`:{} (signature_changed={}, body_changed={})",
            symbol.file, symbol.lines[0], symbol.signature_changed, symbol.body_changed
        );
        if !symbol.direct_obligations.is_empty() {
            let _ = writeln!(out, "- Direct obligations:");
            for chain in &symbol.direct_obligations {
                let _ = writeln!(
                    out,
                    "  - `{}`: {}",
                    chain.target,
                    render_chain_edges(&chain.edges, false)
                );
            }
        }
        for chain in &symbol.component_scope_obligations {
            unique_component_obligations
                .insert((chain.target.clone(), render_chain_edges(&chain.edges, true)));
        }
        if let Some(importers) = &symbol.observed_importers {
            let _ = writeln!(
                out,
                "- Observed importers: {} production, {} test",
                importers.production_count, importers.test_count
            );
        }
    }

    if !unique_component_obligations.is_empty() {
        let _ = writeln!(
            out,
            "\n## Component scope obligations ({} unique)",
            unique_component_obligations.len()
        );
        for (target, chain) in &unique_component_obligations {
            let _ = writeln!(out, "- `{target}`: {chain}");
        }
    }

    let render_edges = |title: &str, edges: &[ImportEdgeDelta]| -> String {
        let mut section = String::new();
        let _ = writeln!(section, "\n## {title} ({})", edges.len());
        if edges.is_empty() {
            section.push_str("- None.\n");
        }
        for edge in edges {
            let status = format!("{:?}", edge.declared_status).to_ascii_lowercase();
            let samples = if edge.samples.is_empty() {
                String::new()
            } else {
                format!(" — {}", edge.samples.join(", "))
            };
            let _ = writeln!(
                section,
                "- `{}` → `{}` [{}]{samples}",
                edge.from, edge.to, status
            );
        }
        section
    };
    out.push_str(&render_edges(
        "Added import edges",
        &report.added_import_edges,
    ));
    out.push_str(&render_edges(
        "Removed import edges",
        &report.removed_import_edges,
    ));

    let _ = writeln!(
        out,
        "\n## Unmodeled changes ({}) (advisory; unanchored ≠ unaffected)",
        report.unmodeled_changes.len()
    );
    if report.unmodeled_changes.is_empty() {
        out.push_str("- None.\n");
    }
    let mut unanchored_by_file: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for row in &report.unmodeled_changes {
        if row.kind == UnmodeledChangeKind::UnanchoredSymbol
            && let Some(symbol) = row.symbol.as_deref()
        {
            unanchored_by_file
                .entry(row.file.as_str())
                .or_default()
                .push(symbol);
            continue;
        }
        let kind = format!("{:?}", row.kind).to_ascii_lowercase();
        let symbol = row
            .symbol
            .as_deref()
            .map(|symbol| format!(" `{symbol}`"))
            .unwrap_or_default();
        let _ = writeln!(out, "- `{}`{symbol} [{kind}] — {}", row.file, row.reason);
    }
    for (file, symbols) in unanchored_by_file {
        let joined = symbols
            .iter()
            .map(|s| format!("`{s}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(
            out,
            "- `{file}` [unanchoredsymbol] ({} symbols: {joined} — file/component obligations may still apply)",
            symbols.len()
        );
    }
    out
}

fn render_chain_edges(edges: &[ImpactEvidenceEdge], compact_gaps: bool) -> String {
    edges
        .iter()
        .map(|edge| {
            let omit_detail = compact_gaps && edge.origin == ImpactEdgeOrigin::DeclaredGap;
            let detail = if omit_detail {
                String::new()
            } else {
                edge.detail
                    .as_deref()
                    .map(|detail| format!(" ({detail})"))
                    .unwrap_or_default()
            };
            format!("{} `{}`{detail}", edge.origin.label(), edge.target)
        })
        .collect::<Vec<_>>()
        .join(" → ")
}
