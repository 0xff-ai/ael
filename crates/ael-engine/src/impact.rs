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
    CURRENT_PIN_SCHEME, CodeRef, EdgeRel, EntityKey, EntityKind, Graph, PinState, Pinfile,
    VerifierRef, Workspace,
};
use serde::{Deserialize, Serialize};
use similar::{DiffOp, TextDiff};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::error::{EngineError, EngineResult};
use crate::features::build_base_index_config;
use crate::fidelity::IndexFidelity;
use crate::git::{
    DiffTarget, GitRepo, GitRev, SourceSnapshot, join_repo_prefix, lookup_subtree,
    read_tree_blob_bytes, resolve_commit_tree,
};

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

/// Structured `ael diff --impact` report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DiffImpactReport {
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

/// One side (`before` or `after`) of the dual-snapshot impact analysis.
pub(crate) struct ImpactSide<'g, 'b, 'p> {
    pub workspace: &'g Workspace,
    pub index: &'g SymbolIndex,
    pub bound: &'b BoundWorkspace<'g>,
    pub pin: Option<&'p Pinfile>,
    pub config: &'p IndexConfig,
    pub has_spec: bool,
    pub compile_errors: Vec<String>,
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

/// Enumerate raw Git changes between `base` and `head`, with rename detection and
/// working-tree untracked-file support.
pub(crate) fn raw_file_changes(
    git: &GitRepo<'_>,
    base: &GitRev,
    head: &DiffTarget,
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
            let changed = git.changed_files(base, head).map_err(EngineError::Git)?;
            let mut modified = Vec::new();
            let mut deleted: Vec<(String, Vec<u8>)> = Vec::new();
            let mut added: Vec<(String, Vec<u8>)> = Vec::new();
            for path in changed {
                let norm = normalize_repo_path(&path).into_owned();
                let repo_path = join_repo_prefix(prefix.as_deref(), &norm);
                let old =
                    read_tree_blob_bytes(&base_root_tree, &repo_path).map_err(EngineError::Git)?;
                let new = std::fs::read(git.root().join(&norm)).ok();
                match (old, new) {
                    (Some(old), Some(_new)) => {
                        let _ = old;
                        modified.push(RawFileChange {
                            path: norm,
                            old_path: None,
                            status: ImpactChangeStatus::Modified,
                        });
                    }
                    (Some(old), None) => deleted.push((norm, old)),
                    (None, Some(new)) => added.push((norm, new)),
                    (None, None) => {}
                }
            }
            deleted.sort_by(|a, b| a.0.cmp(&b.0));
            added.sort_by(|a, b| a.0.cmp(&b.0));

            // Exact-content renames first.
            let mut paired = Vec::new();
            let mut remaining_deleted = Vec::new();
            let mut used_added = vec![false; added.len()];
            for (old_path, old_bytes) in deleted {
                if let Some(idx) = added
                    .iter()
                    .enumerate()
                    .find(|(idx, (_, bytes))| !used_added[*idx] && *bytes == old_bytes)
                    .map(|(idx, _)| idx)
                {
                    used_added[idx] = true;
                    paired.push(RawFileChange {
                        path: added[idx].0.clone(),
                        old_path: Some(old_path),
                        status: ImpactChangeStatus::Renamed,
                    });
                } else {
                    remaining_deleted.push((old_path, old_bytes));
                }
            }
            // Similarity-based rename pairing for lightly edited moves.
            let mut remaining_added: Vec<(String, Vec<u8>)> = added
                .into_iter()
                .enumerate()
                .filter_map(|(idx, item)| (!used_added[idx]).then_some(item))
                .collect();
            let mut unmatched_deleted = Vec::new();
            for (old_path, old_bytes) in remaining_deleted {
                let best = remaining_added
                    .iter()
                    .enumerate()
                    .map(|(idx, (_, bytes))| (idx, content_similarity(&old_bytes, bytes)))
                    .filter(|(_, score)| *score >= 0.5)
                    .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)));
                if let Some((idx, _)) = best {
                    let (new_path, _) = remaining_added.remove(idx);
                    paired.push(RawFileChange {
                        path: new_path,
                        old_path: Some(old_path),
                        status: ImpactChangeStatus::Renamed,
                    });
                } else {
                    unmatched_deleted.push(old_path);
                }
            }
            for old_path in unmatched_deleted {
                paired.push(RawFileChange {
                    path: old_path,
                    old_path: None,
                    status: ImpactChangeStatus::Deleted,
                });
            }
            for (new_path, _) in remaining_added {
                paired.push(RawFileChange {
                    path: new_path,
                    old_path: None,
                    status: ImpactChangeStatus::Added,
                });
            }
            paired.extend(modified);
            paired
        }
    };
    out.sort_by(|a, b| (&a.path, &a.old_path, a.status).cmp(&(&b.path, &b.old_path, b.status)));
    out.dedup();
    Ok(out)
}

fn content_similarity(old: &[u8], new: &[u8]) -> f32 {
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
            DiffOp::Delete { old_len, .. } => {
                total += old_len;
            }
            DiffOp::Insert { new_len, .. } => {
                total += new_len;
            }
            DiffOp::Replace {
                old_len, new_len, ..
            } => {
                total += old_len + new_len;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        (2.0 * equal as f32) / total as f32
    }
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

fn body_changed(before: &SymbolSpan, after: &SymbolSpan, sig_changed: bool) -> bool {
    match (before.body_hash(), after.body_hash()) {
        (Some(a), Some(b)) => a != b,
        _ => {
            !sig_changed
                && (before.signature() != after.signature()
                    || before.end_line().saturating_sub(before.start_line())
                        != after.end_line().saturating_sub(after.start_line()))
        }
    }
}

fn classify_file(
    change: &RawFileChange,
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
) -> (ImpactFileClass, Vec<String>) {
    let old_path = change.old_path.as_deref();
    let primary = if change.status == ImpactChangeStatus::Deleted {
        old_path.unwrap_or(&change.path)
    } else {
        &change.path
    };
    let spec_path = |path: &str| path == ".ael" || path.starts_with(".ael/");
    if spec_path(&change.path) || old_path.is_some_and(spec_path) {
        return (ImpactFileClass::Spec, Vec::new());
    }
    if ael_langs::builtins()
        .language_for_path(Path::new(primary))
        .is_none()
        && old_path
            .and_then(|path| ael_langs::builtins().language_for_path(Path::new(path)))
            .is_none()
    {
        return (ImpactFileClass::NonSource, Vec::new());
    }
    let ignored = after.config.exclude.is_ignored(primary)
        || before.config.exclude.is_ignored(primary)
        || after.index.role(primary) == Some(Role::Irrelevant)
        || old_path.is_some_and(|path| before.index.role(path) == Some(Role::Irrelevant));
    if ignored {
        return (ImpactFileClass::Ignored, Vec::new());
    }
    let test = after.index.role(primary) == Some(Role::Test)
        || before.index.role(primary) == Some(Role::Test)
        || old_path.is_some_and(|path| before.index.role(path) == Some(Role::Test))
        || after.index.is_test_file(primary);
    if test {
        return (ImpactFileClass::Test, Vec::new());
    }
    let mut owners = BTreeSet::new();
    if after.has_spec {
        owners.extend(
            after
                .bound
                .file_components(primary)
                .into_iter()
                .map(ToString::to_string),
        );
        if let Some(path) = old_path {
            owners.extend(
                after
                    .bound
                    .file_components(path)
                    .into_iter()
                    .map(ToString::to_string),
            );
        }
    }
    if owners.is_empty() && before.has_spec {
        owners.extend(
            before
                .bound
                .file_components(primary)
                .into_iter()
                .map(ToString::to_string),
        );
    }
    let class = if after.has_spec && !owners.is_empty() {
        ImpactFileClass::Owned
    } else {
        ImpactFileClass::Unmodeled
    };
    (class, owners.into_iter().collect())
}

fn pin_edge_state(
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    span: &SymbolSpan,
    verifier: bool,
) -> PinState {
    let Some(pin) = pin else {
        return PinState::Unavailable;
    };
    let canonical = span.canonical_name();
    if verifier {
        let Some((_, entry)) = pin.entities.get(entity).and_then(|entry| {
            crate::drift::find_pinned_symbol(&entry.verifier_symbols, canonical.as_ref(), span)
        }) else {
            return PinState::Unpinned;
        };
        let signature = crate::drift::signature_hash(span, pin.scheme);
        let body = span.body_hash().map(str::to_owned);
        if entry.file != span.file.as_str() {
            PinState::Unpinned
        } else if entry.signature_hash != signature || entry.body_hash != body {
            PinState::SignatureChanged
        } else {
            PinState::Match
        }
    } else {
        let Some((_, entry)) = pin.entities.get(entity).and_then(|entry| {
            crate::drift::find_pinned_symbol(&entry.signatures, canonical.as_ref(), span)
        }) else {
            return PinState::Unpinned;
        };
        let signature = crate::drift::signature_hash(span, pin.scheme);
        if entry.signature_hash != signature {
            PinState::SignatureChanged
        } else if entry.file != span.file.as_str() {
            PinState::Unpinned
        } else {
            PinState::Match
        }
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

fn entity_fact_edges(
    graph: &Graph,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    span: Option<&SymbolSpan>,
    verifier_pin: bool,
) -> Vec<ImpactEvidenceEdge> {
    entity_facts(graph, pin, entity, span, verifier_pin)
}

fn verifier_entities_for_span(
    side: &ImpactSide<'_, '_, '_>,
    file: &str,
    span: &SymbolSpan,
    is_test: bool,
) -> BTreeSet<EntityKey> {
    let graph = side.bound.graph();
    let index = side.bound.index();
    let mut entities = BTreeSet::new();
    for (entity_key, binding) in &graph.impl_bindings {
        let mut matched = false;
        for verifier in &binding.verifiers {
            match verifier {
                VerifierRef::Symbol(sym) => {
                    let (resolution, matches) = AnchorResolution::resolve_verification(index, sym);
                    match resolution {
                        AnchorResolution::Unique(found) => {
                            if found.file == span.file && found.bytes == span.bytes {
                                matched = true;
                            }
                        }
                        AnchorResolution::Ambiguous => {
                            if matches
                                .iter()
                                .any(|found| found.file == span.file && found.bytes == span.bytes)
                            {
                                matched = true;
                            }
                        }
                        AnchorResolution::Missing => {
                            if is_test
                                && sym
                                    .file
                                    .as_deref()
                                    .is_some_and(|path| normalize_repo_path(path).as_ref() == file)
                            {
                                matched = true;
                            }
                        }
                    }
                }
                VerifierRef::File(file_ref) => {
                    if is_test && normalize_repo_path(&file_ref.path).as_ref() == file {
                        matched = true;
                    }
                }
                VerifierRef::Label(_) => {}
            }
            if matched {
                break;
            }
        }
        if matched {
            entities.insert(entity_key.clone());
        }
    }
    entities
}

struct SymbolEvidence {
    direct: Vec<ImpactEvidenceChain>,
    component: Vec<ImpactEvidenceChain>,
    evidence: Vec<ImpactEvidenceEdge>,
    observed_importers: ObservedImportersSummaryDto,
    had_direct_anchor: bool,
}

fn build_symbol_evidence(
    side: &ImpactSide<'_, '_, '_>,
    file: &str,
    span: &SymbolSpan,
) -> SymbolEvidence {
    let bound = side.bound;
    let graph = bound.graph();
    let is_test = is_test_span(side, file, span);
    let mut direct_entities = BTreeSet::new();
    let mut code_entities = BTreeSet::new();
    if let Some(bindings) = bound.concrete_bindings(span) {
        for owner in bindings.owners() {
            code_entities.insert(owner.clone());
            direct_entities.insert(owner.clone());
        }
    }
    let verifier_entities = verifier_entities_for_span(side, file, span, is_test);
    direct_entities.extend(verifier_entities.iter().cloned());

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
        if verifier_entities.contains(entity) {
            push_edge(
                &mut edges,
                ImpactEvidenceEdge {
                    origin: ImpactEdgeOrigin::DeclaredVerifier,
                    target: entity.to_string(),
                    detail: Some(format!("verified by `{file}#{}`", span.qualified)),
                },
            );
        }
        for edge in entity_fact_edges(
            graph,
            side.pin,
            entity,
            Some(span),
            verifier_entities.contains(entity),
        ) {
            push_edge(&mut edges, edge);
        }
        let entity_meta = graph.entities.get(entity);
        direct_chains.push(ImpactEvidenceChain {
            target: entity.to_string(),
            title: entity_meta.map(|e| e.title.clone()),
            statement: entity_meta.map(|e| e.statement.clone()),
            edges,
        });
    }

    // Component-level obligations always survive even when the symbol has no direct anchor.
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
        for edge in entity_fact_edges(graph, side.pin, component, None, false) {
            push_edge(&mut edges, edge);
        }
        let meta = graph.entities.get(component);
        component_chains.push(ImpactEvidenceChain {
            target: component.to_string(),
            title: meta.map(|e| e.title.clone()),
            statement: meta.map(|e| e.statement.clone()),
            edges,
        });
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
            for edge in entity_fact_edges(graph, side.pin, &rule.src, None, false) {
                push_edge(&mut edges, edge);
            }
            let meta = graph.entities.get(&rule.src);
            component_chains.push(ImpactEvidenceChain {
                target: rule.src.to_string(),
                title: meta.map(|e| e.title.clone()),
                statement: meta.map(|e| e.statement.clone()),
                edges,
            });
        }
    }

    let observed_importers = crate::refs::observed_importers_summary(
        side.index,
        Some(bound),
        &side.config.exclude,
        file,
        Some(span),
    );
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
    let had_direct_anchor = !direct_chains.is_empty();
    SymbolEvidence {
        direct: direct_chains,
        component: component_chains,
        evidence,
        observed_importers,
        had_direct_anchor,
    }
}

fn analyze_changed_symbols(
    change: &RawFileChange,
    class: ImpactFileClass,
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    broken_anchors: &mut bool,
) -> Vec<ImpactSymbolChange> {
    if matches!(
        class,
        ImpactFileClass::Spec | ImpactFileClass::NonSource | ImpactFileClass::Ignored
    ) {
        return Vec::new();
    }
    let old_path = match change.status {
        ImpactChangeStatus::Added => None,
        _ => change.old_path.as_deref().or(Some(change.path.as_str())),
    };
    let new_path = match change.status {
        ImpactChangeStatus::Deleted => None,
        _ => Some(change.path.as_str()),
    };
    let before_map: BTreeMap<String, &SymbolSpan> = old_path
        .map(|file| {
            decl_spans(before.index, file)
                .into_iter()
                .map(|span| (span_key(span), span))
                .collect()
        })
        .unwrap_or_default();
    let after_map: BTreeMap<String, &SymbolSpan> = new_path
        .map(|file| {
            decl_spans(after.index, file)
                .into_iter()
                .map(|span| (span_key(span), span))
                .collect()
        })
        .unwrap_or_default();
    let keys: BTreeSet<String> = before_map.keys().chain(after_map.keys()).cloned().collect();
    let mut rows = Vec::new();
    for key in keys {
        let old_span = before_map.get(&key).copied();
        let new_span = after_map.get(&key).copied();
        let (change_kind, sig_changed, body_changed, span, side, file) = match (old_span, new_span)
        {
            (Some(old), Some(new)) => {
                let sig = signature_changed(old, new);
                let body = body_changed(old, new, sig);
                if !sig && !body {
                    continue;
                }
                let kind = if sig {
                    ImpactSymbolChangeKind::SignatureChanged
                } else {
                    ImpactSymbolChangeKind::BodyChanged
                };
                (kind, sig, body, new, after, change.path.as_str())
            }
            (Some(old), None) => (
                ImpactSymbolChangeKind::Deleted,
                false,
                false,
                old,
                before,
                change.path.as_str(),
            ),
            (None, Some(new)) => (
                ImpactSymbolChangeKind::Added,
                false,
                false,
                new,
                after,
                change.path.as_str(),
            ),
            (None, None) => continue,
        };
        let evidence = build_symbol_evidence(side, file, span);
        if change_kind == ImpactSymbolChangeKind::Deleted && evidence.had_direct_anchor {
            *broken_anchors = true;
        }
        rows.push(ImpactSymbolChange {
            file: change.path.clone(),
            old_path: change.old_path.clone(),
            symbol: span.canonical_name().into_owned(),
            kind: span.kind().as_str().to_owned(),
            change: change_kind,
            signature_changed: sig_changed,
            body_changed,
            lines: [span.start_line(), span.end_line()],
            old_lines: old_span.map(|old| [old.start_line(), old.end_line()]),
            direct_obligations: evidence.direct,
            component_scope_obligations: evidence.component,
            evidence: evidence.evidence,
            observed_importers: Some(evidence.observed_importers),
        });
    }
    rows
}

fn component_for_path(side: &ImpactSide<'_, '_, '_>, file: &str) -> Option<String> {
    side.bound
        .primary_file_components(file)
        .into_iter()
        .next()
        .map(ToString::to_string)
}

fn outgoing_import_edges(
    side: &ImpactSide<'_, '_, '_>,
    file: &str,
) -> BTreeMap<(String, String), BTreeSet<String>> {
    let mut edges: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    if !side.index.contains_file(file) {
        return edges;
    }
    for imp in side.index.file_imports(file) {
        let outcome = side.index.resolve_import_for_scan_outcome(imp);
        let sample = format!("{file}:{}", imp.start_line());
        for (dest, _route) in outcome.resolution.reachable_files(imp) {
            let dest_file = normalize_repo_path(&dest.file).into_owned();
            let (from, to) = if side.has_spec {
                match (
                    component_for_path(side, file),
                    component_for_path(side, &dest_file),
                ) {
                    (Some(from), Some(to)) => (from, to),
                    _ => (file.to_owned(), dest_file),
                }
            } else {
                (file.to_owned(), dest_file)
            };
            edges.entry((from, to)).or_default().insert(sample.clone());
        }
    }
    edges
}

fn declared_status(graph: Option<&Graph>, from: &str, to: &str) -> ImportEdgeDeclaredStatus {
    let Some(graph) = graph else {
        return ImportEdgeDeclaredStatus::NoSpec;
    };
    let (Ok(from_key), Ok(to_key)) = (from.parse::<EntityKey>(), to.parse::<EntityKey>()) else {
        return ImportEdgeDeclaredStatus::NoSpec;
    };
    if from_key.kind != EntityKind::Component || to_key.kind != EntityKind::Component {
        return ImportEdgeDeclaredStatus::NoSpec;
    }
    if graph
        .forbidden_component_origin(&from_key, &to_key)
        .is_some()
    {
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
) -> (Vec<ImportEdgeDelta>, Vec<ImportEdgeDelta>) {
    let mut added: BTreeMap<(String, String), (ImportEdgeDeclaredStatus, BTreeSet<String>)> =
        BTreeMap::new();
    let mut removed: BTreeMap<(String, String), (ImportEdgeDeclaredStatus, BTreeSet<String>)> =
        BTreeMap::new();
    let graph = if after.has_spec {
        Some(&after.workspace.graph)
    } else if before.has_spec {
        Some(&before.workspace.graph)
    } else {
        None
    };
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
            _ => change.old_path.as_deref().or(Some(change.path.as_str())),
        };
        let new_path = match change.status {
            ImpactChangeStatus::Deleted => None,
            _ => Some(change.path.as_str()),
        };
        let before_edges = old_path
            .map(|file| outgoing_import_edges(before, file))
            .unwrap_or_default();
        let after_edges = new_path
            .map(|file| outgoing_import_edges(after, file))
            .unwrap_or_default();
        for ((from, to), samples) in &after_edges {
            if before_edges.contains_key(&(from.clone(), to.clone())) {
                continue;
            }
            let status = declared_status(graph, from, to);
            let entry = added
                .entry((from.clone(), to.clone()))
                .or_insert_with(|| (status, BTreeSet::new()));
            entry.1.extend(samples.iter().cloned());
        }
        for ((from, to), samples) in &before_edges {
            if after_edges.contains_key(&(from.clone(), to.clone())) {
                continue;
            }
            let status = declared_status(graph, from, to);
            let entry = removed
                .entry((from.clone(), to.clone()))
                .or_insert_with(|| (status, BTreeSet::new()));
            entry.1.extend(samples.iter().cloned());
        }
    }
    let to_rows =
        |map: BTreeMap<(String, String), (ImportEdgeDeclaredStatus, BTreeSet<String>)>,
         change: ImportEdgeChangeKind| {
            map.into_iter()
                .map(|((from, to), (status, samples))| ImportEdgeDelta {
                    from,
                    to,
                    change,
                    declared_status: status,
                    samples: samples.into_iter().take(5).collect(),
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
    degraded_notes: Vec<String>,
) -> DiffImpactReport {
    let state = spec_state(before, after);
    let changes: Vec<RawFileChange> = raw_changes
        .into_iter()
        .filter(|change| matches_path_filter(change, paths))
        .collect();
    let mut file_rows = Vec::new();
    let mut file_classes = BTreeMap::new();
    for change in &changes {
        let (class, owners) = classify_file(change, before, after);
        file_classes.insert(change.path.clone(), class);
        file_rows.push(ImpactFileRow {
            path: change.path.clone(),
            old_path: change.old_path.clone(),
            status: change.status,
            class,
            owners,
        });
    }
    let mut symbols = Vec::new();
    let mut has_broken_anchors = false;
    for change in &changes {
        let class = file_classes
            .get(&change.path)
            .copied()
            .unwrap_or(ImpactFileClass::NonSource);
        symbols.extend(analyze_changed_symbols(
            change,
            class,
            before,
            after,
            &mut has_broken_anchors,
        ));
    }
    symbols.sort_by(|a, b| (&a.file, &a.symbol, a.change).cmp(&(&b.file, &b.symbol, b.change)));
    symbols.dedup();
    let (added_import_edges, removed_import_edges) =
        analyze_import_edges(&changes, &file_classes, before, after);
    let has_forbidden_edge_additions = added_import_edges
        .iter()
        .any(|edge| edge.declared_status == ImportEdgeDeclaredStatus::Forbidden);
    let has_breaking_changes = has_forbidden_edge_additions || has_broken_anchors;

    let mut unmodeled = Vec::new();
    let mut unmodeled_keys = BTreeSet::new();
    let mut push_unmodeled = |row: UnmodeledChangeRow| {
        let key = (row.file.clone(), row.symbol.clone(), row.kind);
        if unmodeled_keys.insert(key) {
            unmodeled.push(row);
        }
    };
    if !after.has_spec {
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
                    reason: "production source has no owning component".to_owned(),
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

    DiffImpactReport {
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

fn collect_verifier_entities_for_file(
    side: &ImpactSide<'_, '_, '_>,
    file: &str,
) -> BTreeSet<EntityKey> {
    let graph = side.bound.graph();
    let index = side.bound.index();
    let mut entities = BTreeSet::new();
    for (entity_key, binding) in &graph.impl_bindings {
        let mut matched = false;
        for verifier in &binding.verifiers {
            match verifier {
                VerifierRef::File(file_ref) => {
                    if normalize_repo_path(&file_ref.path).as_ref() == file {
                        matched = true;
                    }
                }
                VerifierRef::Symbol(sym) => {
                    let (resolution, matches) = AnchorResolution::resolve_verification(index, sym);
                    match resolution {
                        AnchorResolution::Unique(span) => {
                            if span.file.as_str() == file {
                                matched = true;
                            }
                        }
                        AnchorResolution::Ambiguous => {
                            if matches.iter().any(|span| span.file.as_str() == file) {
                                matched = true;
                            }
                        }
                        AnchorResolution::Missing => {
                            if sym
                                .file
                                .as_deref()
                                .is_some_and(|path| normalize_repo_path(path).as_ref() == file)
                            {
                                matched = true;
                            }
                        }
                    }
                }
                VerifierRef::Label(_) => {}
            }
            if matched {
                break;
            }
        }
        if matched {
            entities.insert(entity_key.clone());
        }
    }
    entities
}

fn collect_touched_entities(
    git: &GitRepo<'_>,
    base: &GitRev,
    raw_changes: &[RawFileChange],
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    after_snapshot: &SourceSnapshot,
) -> EngineResult<BTreeSet<EntityKey>> {
    let mut seeds: BTreeSet<EntityKey> = BTreeSet::new();
    let mut changed_line_files: Vec<String> = Vec::new();
    for change in raw_changes {
        changed_line_files.push(change.path.clone());
        if let Some(old) = &change.old_path
            && old != &change.path
        {
            changed_line_files.push(old.clone());
        }
    }
    changed_line_files.sort();
    changed_line_files.dedup();
    let changed_lines = git
        .changed_lines_in(
            base,
            &DiffTarget::Worktree,
            &changed_line_files,
            after_snapshot,
        )
        .map_err(EngineError::Git)?;

    let spec_files: Vec<&str> = raw_changes
        .iter()
        .flat_map(|change| std::iter::once(change.path.as_str()).chain(change.old_path.as_deref()))
        .filter(|path| path.starts_with(".ael/") && path.ends_with(".k"))
        .collect();
    if !spec_files.is_empty() {
        // Compare definitions across both snapshots, and collect entities declared in changed files.
        let before_graph = &before.workspace.graph;
        let after_graph = &after.workspace.graph;
        for (key, entity) in &before_graph.entities {
            if let Some(path) = entity.loc.as_ref().and_then(|loc| loc.file.to_str())
                && spec_files
                    .iter()
                    .any(|file| normalize_repo_path(path).as_ref() == *file)
            {
                seeds.insert(key.clone());
            }
            match after_graph.entities.get(key) {
                Some(next) if next != entity => {
                    seeds.insert(key.clone());
                }
                None => {
                    seeds.insert(key.clone());
                }
                _ => {}
            }
        }
        for (key, entity) in &after_graph.entities {
            if let Some(path) = entity.loc.as_ref().and_then(|loc| loc.file.to_str())
                && spec_files
                    .iter()
                    .any(|file| normalize_repo_path(path).as_ref() == *file)
            {
                seeds.insert(key.clone());
            }
            if !before_graph.entities.contains_key(key) {
                seeds.insert(key.clone());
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
        let before_file = match change.status {
            ImpactChangeStatus::Added => None,
            _ => change.old_path.as_deref().or(Some(change.path.as_str())),
        };
        let after_file = match change.status {
            ImpactChangeStatus::Deleted => None,
            _ => Some(change.path.as_str()),
        };
        if let Some(file) = before_file
            && let Some(lines) = changed_lines.get(file)
        {
            for span in decl_spans(before.index, file) {
                if !span_intersects_lines(span, &lines.old) {
                    continue;
                }
                if let Some(bindings) = before.bound.concrete_bindings(span) {
                    seeds.extend(bindings.owners().cloned());
                }
                seeds.extend(before.bound.symbol_owners(span).into_iter().cloned());
            }
            if let Some(bindings) = before.bound.file_bindings(file) {
                seeds.extend(bindings.entities.iter().map(|key| (*key).clone()));
            }
            for label in before.index.file_labels(file) {
                if !lines.old.contains(&label.line) {
                    continue;
                }
                for (key, binding) in &before.workspace.graph.impl_bindings {
                    if binding
                        .code
                        .iter()
                        .any(|code| matches!(code, CodeRef::Label(lbl) if lbl.tag == label.tag))
                    {
                        seeds.insert(key.clone());
                    }
                }
            }
            if before.index.role(file) == Some(Role::Test) {
                seeds.extend(collect_verifier_entities_for_file(before, file));
            }
        }
        if let Some(file) = after_file
            && let Some(lines) = changed_lines.get(file)
        {
            for span in decl_spans(after.index, file) {
                if !span_intersects_lines(span, &lines.new) {
                    continue;
                }
                if let Some(bindings) = after.bound.concrete_bindings(span) {
                    seeds.extend(bindings.owners().cloned());
                }
                seeds.extend(after.bound.symbol_owners(span).into_iter().cloned());
            }
            if let Some(bindings) = after.bound.file_bindings(file) {
                seeds.extend(bindings.entities.iter().map(|key| (*key).clone()));
            }
            for label in after.index.file_labels(file) {
                if !lines.new.contains(&label.line) {
                    continue;
                }
                for (key, binding) in &after.workspace.graph.impl_bindings {
                    if binding
                        .code
                        .iter()
                        .any(|code| matches!(code, CodeRef::Label(lbl) if lbl.tag == label.tag))
                    {
                        seeds.insert(key.clone());
                    }
                }
            }
            if after.index.role(file) == Some(Role::Test) {
                seeds.extend(collect_verifier_entities_for_file(after, file));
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
    Ok(touched)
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
    let raw_changes = raw_file_changes(&git, base, &DiffTarget::Worktree)?;
    let before_workspace = git
        .compile_revision_str(&base_oid)
        .map_err(EngineError::Compile)?;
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
    let before_has_spec = git
        .ael_tree(&git.open_repo().map_err(EngineError::Git)?, base.as_str())
        .map_err(EngineError::Git)?
        .is_some();
    let before = ImpactSide {
        workspace: &before_workspace,
        index: &before_index,
        bound: &before_bound,
        pin: before_pin.as_ref(),
        config: &before_config,
        has_spec: before_has_spec,
        compile_errors: before_workspace.compile_error_messages(),
    };
    let after = ImpactSide {
        workspace: head_workspace,
        index: head_index,
        bound: head_bound,
        pin: head_pin,
        config: head_config,
        has_spec: true,
        compile_errors: head_workspace.compile_error_messages(),
    };
    collect_touched_entities(&git, base, &raw_changes, &before, &after, head_snapshot)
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
    let _ = writeln!(out, "- Importers: {}", report.honesty.importers_note);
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
        let _ = writeln!(
            out,
            "- `{}`{rename} [{:?}] {}{owners}",
            row.path,
            row.status,
            format!("{:?}", row.class).to_ascii_lowercase()
        );
    }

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
                    render_chain_edges(&chain.edges)
                );
            }
        }
        if !symbol.component_scope_obligations.is_empty() {
            let _ = writeln!(out, "- Component scope obligations:");
            for chain in &symbol.component_scope_obligations {
                let _ = writeln!(
                    out,
                    "  - `{}`: {}",
                    chain.target,
                    render_chain_edges(&chain.edges)
                );
            }
        }
        if let Some(importers) = &symbol.observed_importers {
            let _ = writeln!(
                out,
                "- Observed importers: {} production, {} test ({})",
                importers.production_count, importers.test_count, importers.note
            );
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
    for row in &report.unmodeled_changes {
        let kind = format!("{:?}", row.kind).to_ascii_lowercase();
        let symbol = row
            .symbol
            .as_deref()
            .map(|symbol| format!(" `{symbol}`"))
            .unwrap_or_default();
        let _ = writeln!(out, "- `{}`{symbol} [{kind}] — {}", row.file, row.reason);
    }
    out
}

fn render_chain_edges(edges: &[ImpactEvidenceEdge]) -> String {
    edges
        .iter()
        .map(|edge| {
            let detail = edge
                .detail
                .as_deref()
                .map(|detail| format!(" ({detail})"))
                .unwrap_or_default();
            format!("{} `{}`{detail}", edge.origin.label(), edge.target)
        })
        .collect::<Vec<_>>()
        .join(" → ")
}
