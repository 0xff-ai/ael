//! Shared Git domain types (`GitRev`, `DiffTarget`) and pure-Rust `gix` repository helpers.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path};
use std::str::FromStr;

use ael_ast::git::strip_repo_prefix;
use ael_ast::{normalize_repo_path, workdir_prefix};
use ael_model::{Pinfile, Workspace};
use anyhow::{Context, Result, bail};
use derive_more::{AsRef, Display};
use gix::bstr::{BString, ByteSlice};
use gix::object::tree::diff::ChangeDetached;
use serde::{Deserialize, Serialize};
use serde_with::DeserializeFromStr;
use similar::{DiffOp, TextDiff};
use tempfile::TempDir;

use crate::error::{EngineError, EngineResult, is_empty_workspace};
use crate::spec_fs::PINS_FILENAME;

/// Validated non-empty Git revision identifier (never starts with `-`).
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    AsRef,
    Display,
    Serialize,
    DeserializeFromStr,
    schemars::JsonSchema,
)]
#[as_ref(str)]
#[serde(transparent)]
pub struct GitRev(String);

impl GitRev {
    /// Validate and construct a [`GitRev`], trimming surrounding whitespace.
    ///
    /// # Errors
    /// Returns [`EngineError::InvalidInput`] if `raw` is empty/whitespace or begins with `-`.
    pub fn parse(raw: impl AsRef<str>) -> EngineResult<Self> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(EngineError::InvalidInput(
                "Git revision must be non-empty".to_string(),
            ));
        }
        if trimmed.starts_with('-') {
            return Err(EngineError::InvalidInput(format!(
                "invalid Git revision `{trimmed}`: must not start with '-'"
            )));
        }
        Ok(Self(trimmed.to_string()))
    }

    /// Canonical `"HEAD"` revision.
    #[must_use]
    pub fn head() -> Self {
        Self("HEAD".to_string())
    }

    /// Borrow the validated revision string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) const fn from_resolved_oid(oid: String) -> Self {
        Self(oid)
    }
}

impl FromStr for GitRev {
    type Err = EngineError;

    fn from_str(s: &str) -> EngineResult<Self> {
        Self::parse(s)
    }
}

/// Right-hand comparison target for semantic diffs and drift checks.
#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::AsRefStr,
    strum::Display,
    schemars::JsonSchema,
)]
#[serde(tag = "kind", content = "rev", rename_all = "snake_case")]
pub enum DiffTarget {
    /// The live uncommitted working tree on disk.
    #[default]
    #[strum(serialize = "WORKTREE")]
    Worktree,
    /// A committed Git revision.
    #[strum(transparent)]
    Revision(GitRev),
}

pub(crate) type ChangedLinePair = (BTreeSet<usize>, BTreeSet<usize>);

/// Compact Git worktree status summary for UI top-bar and tooling surfaces.
pub use ael_model::views::{
    GitCommitSummary, GitHistoryStatus, GitRefSummary, GitRevisions, GitState, MIN_SHALLOW_COMMITS,
};

/// Thin borrowed wrapper over a repository root for unified pure-Rust `gix` operations.
#[derive(Debug, Clone, Copy)]
pub struct GitRepo<'a> {
    root: &'a Path,
}

impl<'a> GitRepo<'a> {
    /// Wrap a repository root directory.
    #[must_use]
    pub const fn new(root: &'a Path) -> Self {
        Self { root }
    }

    /// Borrow the repository root directory.
    #[must_use]
    pub const fn root(&self) -> &'a Path {
        self.root
    }

    /// Discover and open the enclosing Git repository via `gix`.
    pub(crate) fn open_repo(&self) -> Result<gix::Repository> {
        gix::discover(self.root)
            .with_context(|| format!("opening Git repository at `{}`", self.root.display()))
    }

    /// Whether a local repository has a baseline for implicit HEAD comparisons.
    pub(crate) fn has_drift_head(&self) -> Result<bool> {
        match gix::discover(self.root) {
            Ok(repo) => Ok(!repo.head().context("reading Git HEAD")?.is_unborn()),
            Err(err)
                if matches!(
                    err.downcast_any_ref::<gix::discover::upwards::Error>(),
                    Some(
                        gix::discover::upwards::Error::NoGitRepository { .. }
                            | gix::discover::upwards::Error::NoGitRepositoryWithinCeiling { .. }
                            | gix::discover::upwards::Error::NoGitRepositoryWithinFs { .. }
                    )
                ) =>
            {
                Ok(false)
            }
            Err(err) => Err(err)
                .with_context(|| format!("opening Git repository at `{}`", self.root.display())),
        }
    }

    /// Relative forward-slash prefix of `self.root` inside `repo.workdir()`, or `None` at repo root.
    pub(crate) fn repo_prefix(&self, repo: &gix::Repository) -> Option<String> {
        workdir_prefix(self.root, repo.workdir()?).filter(|prefix| !prefix.is_empty())
    }

    /// Return compact Git branch, HEAD OID, and dirty status for this workspace root.
    ///
    /// Returns all-`None` / `dirty: false` when `self.root` is not inside a Git working tree.
    #[must_use]
    pub fn status_summary(&self) -> GitState {
        let Ok(repo) = self.open_repo() else {
            return GitState::default();
        };
        if repo.workdir().is_none() {
            return GitState::default();
        }
        let branch = repo
            .head_name()
            .ok()
            .flatten()
            .map(|name| name.shorten().to_string());
        let head = repo
            .head_id()
            .ok()
            .map(|id| id.detach().to_hex().to_string());
        let prefix = self.repo_prefix(&repo);
        let patterns: Vec<BString> = prefix
            .as_deref()
            .map(|p| vec![BString::from(format!(":(top,literal){p}"))])
            .unwrap_or_default();
        let dirty = repo
            .status(gix::progress::Discard)
            .ok()
            .and_then(|platform| {
                platform
                    .tree_index_track_renames(gix::status::tree_index::TrackRenames::Disabled)
                    .index_worktree_rewrites(None)
                    .index_worktree_submodules(None)
                    .untracked_files(gix::status::UntrackedFiles::Collapsed)
                    .into_iter(patterns)
                    .ok()
            })
            .is_some_and(|mut iter| iter.any(|item| item.is_ok()));
        GitState {
            branch,
            head,
            dirty,
        }
    }

    /// List local branches and tags (at most `ref_limit` each) and the newest `commit_limit`
    /// commits reachable from HEAD, for revision pickers.
    ///
    /// Returns empty lists when `self.root` is not inside a Git repository or has no commits.
    #[must_use]
    pub fn revisions(&self, ref_limit: usize, commit_limit: usize) -> GitRevisions {
        let Ok(repo) = self.open_repo() else {
            return GitRevisions::default();
        };
        let summaries = |iter: gix::reference::iter::Iter<'_, '_>| -> Vec<GitRefSummary> {
            iter.filter_map(Result::ok)
                .take(ref_limit)
                .map(|mut reference| GitRefSummary {
                    name: reference.name().shorten().to_string(),
                    oid: reference
                        .peel_to_id()
                        .ok()
                        .map(|id| id.detach().to_hex().to_string()),
                })
                .collect()
        };
        let (branches, tags) = match repo.references() {
            Ok(platform) => (
                platform.local_branches().map(summaries).unwrap_or_default(),
                platform.tags().map(summaries).unwrap_or_default(),
            ),
            Err(_) => (Vec::new(), Vec::new()),
        };
        let commits = repo
            .head_commit()
            .ok()
            .and_then(|head| {
                repo.rev_walk([head.id])
                    .sorting(gix::revision::walk::Sorting::ByCommitTime(
                        gix::traverse::commit::simple::CommitTimeOrder::NewestFirst,
                    ))
                    .all()
                    .ok()
            })
            .map(|walk| {
                walk.filter_map(Result::ok)
                    .take(commit_limit)
                    .filter_map(|info| info.object().ok())
                    .map(|commit| {
                        let oid = commit.id.to_hex().to_string();
                        let short = commit
                            .short_id()
                            .map(|p| p.to_string())
                            .unwrap_or_else(|_| oid[..7.min(oid.len())].to_string());
                        let subject = commit
                            .message()
                            .map(|m| m.title.to_str_lossy().trim().to_string())
                            .unwrap_or_default();
                        let date = commit
                            .author()
                            .ok()
                            .and_then(|sig| sig.time().ok())
                            .map(|t| t.format_or_unix(gix::date::time::format::ISO8601_STRICT))
                            .unwrap_or_default();
                        GitCommitSummary {
                            oid,
                            short,
                            subject,
                            date,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        GitRevisions {
            branches,
            tags,
            commits,
        }
    }

    /// Resolve `rev` to its peeled immutable Git object ID (`<rev>^{}`).
    ///
    /// # Errors
    /// Returns an error if the repository cannot be opened or `rev` does not resolve to a valid object.
    pub fn resolve_rev(&self, rev: &GitRev) -> Result<String> {
        let repo = self.open_repo()?;
        let id = repo
            .rev_parse_single(rev.as_str())
            .map_err(|err| InvalidGitRevision(format!("invalid Git revision `{rev}`: {err}")))?;
        let object = id
            .object()
            .map_err(|err| InvalidGitRevision(format!("reading Git object for `{rev}`: {err}")))?;
        let peeled = object
            .peel_tags_to_end()
            .map_err(|err| InvalidGitRevision(format!("invalid Git revision `{rev}`: {err}")))?;
        Ok(peeled.id.to_hex().to_string())
    }

    /// Compare workspace paths against one HEAD snapshot. A missing blob matches a
    /// deletion, while a failed Git read must not be reported as a committed deletion.
    pub(crate) fn head_matcher<'r>(
        &self,
        repo: &'r gix::Repository,
    ) -> Result<impl Fn(&str, Option<&[u8]>) -> Result<bool> + 'r> {
        let prefix = self.repo_prefix(repo);
        let head = repo.head_commit()?.tree()?;
        Ok(move |path: &str, current: Option<&[u8]>| {
            let full = join_repo_prefix(prefix.as_deref(), path);
            Ok(read_tree_blob_bytes(&head, &full)?.as_deref() == current)
        })
    }

    /// Only historical trees can supply legacy pins. Choose the entry before reading it
    /// so a malformed or non-regular pin file never revives older fingerprints.
    pub(crate) fn read_revision_pins(&self, rev: &GitRev) -> Result<Option<Pinfile>> {
        let repo = self.open_repo()?;
        let Some(tree) = self.ael_tree(&repo, rev.as_str())? else {
            return Ok(None);
        };
        for name in [PINS_FILENAME, "ael.lock"] {
            let Some(entry) = tree.lookup_entry_by_path(name)? else {
                continue;
            };
            if !entry.mode().is_blob() {
                bail!("expected a regular file at `{rev}:.ael/{name}`");
            }
            let blob = entry.object()?;
            return serde_json::from_slice(&blob.data)
                .map(Some)
                .with_context(|| format!("parsing `{rev}:.ael/{name}`"));
        }
        Ok(None)
    }

    fn read_revision_file(&self, rev: &GitRev, path: &str) -> Option<Vec<u8>> {
        let repo = self.open_repo().ok()?;
        let prefix = self.repo_prefix(&repo);
        let tree = resolve_commit_tree(&repo, rev.as_str()).ok()?;
        let full = join_repo_prefix(prefix.as_deref(), path);
        read_tree_blob_bytes(&tree, &full).ok().flatten()
    }

    /// Read a repo-relative file's bytes from `target` (committed Git tree or confined worktree).
    pub(crate) fn read_file_at_target(
        &self,
        target: &DiffTarget,
        rel_path: &str,
    ) -> Option<Vec<u8>> {
        match target {
            DiffTarget::Revision(rev) => self.read_revision_file(rev, rel_path),
            DiffTarget::Worktree => {
                let canon_root = self.root.canonicalize().ok()?;
                let canon = crate::spec_fs::SpecDir::new(self.root)
                    .resolve_local_file_with_canon(&canon_root, rel_path)
                    .ok()?;
                fs::read(canon).ok()
            }
        }
    }

    /// List sorted `root`-relative paths of files changed between `base` and `target`.
    ///
    /// For [`DiffTarget::Revision`], diffs the two commit trees with rename detection disabled.
    /// For [`DiffTarget::Worktree`], compares tracked files in `base` / index against the live
    /// working tree and includes untracked files that Git does not ignore.
    ///
    /// # Errors
    /// Returns an error if the repository cannot be opened, a revision is invalid, or status/diff fails.
    pub fn changed_files(&self, base: &GitRev, target: &DiffTarget) -> Result<Vec<String>> {
        let repo = self.open_repo()?;
        let prefix = self.repo_prefix(&repo);
        let base_root_tree = resolve_commit_tree(&repo, base.as_str())?;

        match target {
            DiffTarget::Revision(rev) => {
                let target_root_tree = resolve_commit_tree(&repo, rev.as_str())?;
                let empty = repo.empty_tree();
                let base_sub = match prefix.as_deref() {
                    Some(p) => lookup_subtree(&base_root_tree, p)?,
                    None => Some(base_root_tree),
                };
                let target_sub = match prefix.as_deref() {
                    Some(p) => lookup_subtree(&target_root_tree, p)?,
                    None => Some(target_root_tree),
                };
                let changes = repo
                    .diff_tree_to_tree(
                        Some(base_sub.as_ref().unwrap_or(&empty)),
                        Some(target_sub.as_ref().unwrap_or(&empty)),
                        Some(gix::diff::Options::default().with_rewrites(None)),
                    )
                    .context("diffing Git commit trees")?;

                let mut out = BTreeSet::new();
                for change in changes {
                    if change_is_pure_tree(&change) {
                        continue;
                    }
                    if let Ok(path) = std::str::from_utf8(change_location(&change)) {
                        out.insert(normalize_repo_path(path).into_owned());
                    }
                }
                Ok(out.into_iter().collect())
            }
            DiffTarget::Worktree => {
                if repo.workdir().is_none() {
                    bail!(
                        "repository at `{}` has no working tree",
                        self.root.display()
                    );
                }

                let patterns: Vec<BString> = prefix
                    .as_deref()
                    .map(|p| vec![BString::from(format!(":(top,literal){p}"))])
                    .unwrap_or_default();

                let iter = repo
                    .status(gix::progress::Discard)
                    .context("initializing Git status")?
                    .head_tree(base_root_tree.id)
                    .tree_index_track_renames(gix::status::tree_index::TrackRenames::Disabled)
                    .index_worktree_rewrites(None)
                    .index_worktree_submodules(None)
                    .untracked_files(gix::status::UntrackedFiles::Files)
                    .into_iter(patterns)
                    .context("computing Git worktree status")?;

                let prefix = prefix.as_deref().unwrap_or_default();
                let mut changed = BTreeSet::new();
                let mut tracked = BTreeSet::new();

                for item in iter {
                    let item = item.context("reading Git status entry")?;
                    let Ok(raw) = std::str::from_utf8(item.location().as_ref()) else {
                        continue;
                    };
                    let path = normalize_repo_path(raw);
                    match &item {
                        gix::status::Item::IndexWorktree(
                            gix::status::index_worktree::Item::DirectoryContents { entry, .. },
                        ) => {
                            if entry.status == gix::dir::entry::Status::Untracked
                                && matches!(
                                    entry.disk_kind,
                                    Some(
                                        gix::dir::entry::Kind::File
                                            | gix::dir::entry::Kind::Symlink
                                    )
                                )
                                && let Some(rel) = strip_repo_prefix(&path, prefix)
                            {
                                changed.insert(rel.to_owned());
                            }
                        }
                        _ => {
                            tracked.insert(path.into_owned());
                        }
                    }
                }

                for repo_path in &tracked {
                    let Some(rel) = strip_repo_prefix(repo_path, prefix) else {
                        continue;
                    };
                    // Verify whether the live worktree actually differs from `base` (ignoring
                    // CRLF-only text differences and staged-then-reverted no-op edits).
                    let base_bytes = read_tree_blob_bytes(&base_root_tree, repo_path)?;
                    let disk_bytes = read_worktree_file_bytes(&self.root.join(rel));
                    if normalized_text_bytes_equal(base_bytes.as_deref(), disk_bytes.as_deref()) {
                        changed.remove(rel);
                        continue;
                    }
                    changed.insert(rel.to_owned());
                }

                Ok(changed.into_iter().collect())
            }
        }
    }

    /// Batch-compute `(before_lines, after_lines)` for a set of `root`-relative paths, opening the
    /// repository and resolving commit trees once.
    pub(crate) fn changed_lines_for_files(
        &self,
        base: &GitRev,
        target: &DiffTarget,
        files: &[String],
    ) -> Result<BTreeMap<String, ChangedLinePair>> {
        let mut out = BTreeMap::new();
        if files.is_empty() {
            return Ok(out);
        }

        let repo = self.open_repo()?;
        let prefix = self.repo_prefix(&repo);
        let base_tree = resolve_commit_tree(&repo, base.as_str())?;
        let target_tree = match target {
            DiffTarget::Revision(rev) => Some(resolve_commit_tree(&repo, rev.as_str())?),
            DiffTarget::Worktree => None,
        };

        for rel_path in files {
            let norm = normalize_repo_path(rel_path);
            let repo_path = join_repo_prefix(prefix.as_deref(), norm.as_ref());
            let old_bytes = read_tree_blob_bytes(&base_tree, &repo_path)?;
            let new_bytes = match target_tree.as_ref() {
                Some(tree) => read_tree_blob_bytes(tree, &repo_path)?,
                None => read_worktree_file_bytes(&self.root.join(norm.as_ref())),
            };
            let pair = if target_tree.is_none() {
                let old_norm = old_bytes.map(normalize_text_crlf);
                let new_norm = new_bytes.map(normalize_text_crlf);
                diff_optional_bytes(old_norm.as_deref(), new_norm.as_deref())
            } else {
                diff_optional_bytes(old_bytes.as_deref(), new_bytes.as_deref())
            };
            out.insert(rel_path.clone(), pair);
        }

        Ok(out)
    }

    /// Compute changed 1-based working-tree line numbers vs `HEAD` for a batch of repo-relative
    /// files in-process using `gix` + `similar`.
    #[must_use]
    pub fn working_tree_dirty_lines(&self, files: &[&str]) -> BTreeMap<String, BTreeSet<usize>> {
        if files.is_empty() {
            return BTreeMap::new();
        }
        let Ok(repo) = self.open_repo() else {
            return BTreeMap::new();
        };
        if repo.workdir().is_none() {
            return BTreeMap::new();
        }
        let Ok(head_commit) = repo.head_commit() else {
            return BTreeMap::new();
        };
        let Ok(head_tree) = head_commit.tree() else {
            return BTreeMap::new();
        };
        let index = repo.index_or_empty().ok();
        let prefix = self.repo_prefix(&repo);

        let mut out = BTreeMap::new();
        for &file in files {
            let norm = normalize_repo_path(file);
            let repo_path = join_repo_prefix(prefix.as_deref(), norm.as_ref());

            // Deleted working-tree files have no live `After` lines (matching `+++ /dev/null`).
            let Some(new_bytes) = read_worktree_file_bytes(&self.root.join(norm.as_ref())) else {
                continue;
            };
            let Ok(old_bytes) = read_tree_blob_bytes(&head_tree, &repo_path) else {
                continue;
            };
            if old_bytes.is_none() {
                // Untracked files (absent from both HEAD and index) are not reported by `git diff HEAD`.
                let in_index = index
                    .as_ref()
                    .is_some_and(|idx| idx.entry_by_path(repo_path.as_bytes().into()).is_some());
                if !in_index {
                    continue;
                }
            }

            let old_norm = old_bytes.map(normalize_text_crlf);
            let new_norm = normalize_text_crlf(new_bytes);
            let (_, after_lines) = diff_optional_bytes(old_norm.as_deref(), Some(&new_norm));
            if !after_lines.is_empty() {
                out.insert(file.to_owned(), after_lines);
            }
        }
        out
    }

    pub(crate) fn ael_tree<'r>(
        &self,
        repo: &'r gix::Repository,
        rev: &str,
    ) -> Result<Option<gix::Tree<'r>>> {
        let prefix = self.repo_prefix(repo);
        let tree = resolve_commit_tree(repo, rev)?;
        lookup_subtree(&tree, &join_repo_prefix(prefix.as_deref(), ".ael"))
    }

    /// Export `.ael/` at `rev` directly from the Git object database into `temp` and compile it.
    pub(crate) fn compile_revision_str(&self, rev: &str) -> Result<Workspace> {
        let repo = self.open_repo()?;
        let Some(ael_tree) = self.ael_tree(&repo, rev)? else {
            return Ok(Workspace::default());
        };

        let temp = TempDir::new().context("creating temp dir for `.ael/` revision export")?;
        let ael_dir = temp.path().join(".ael");
        export_tree_to_dir(&repo, &ael_tree, &ael_dir)
            .with_context(|| format!("exporting `.ael/` at revision `{rev}`"))?;

        // An `.ael/` with no authored `.k` file has no model, the same as no `.ael/` at all.
        match ael_kcl::load_workspace_from_ael_dir(&ael_dir) {
            Err(err) if is_empty_workspace(&err) => Ok(Workspace::default()),
            loaded => loaded,
        }
    }
}

/// Typed error for caller-supplied Git revisions that do not resolve in the repository
/// (including shallow-clone parent lookups such as `HEAD~1`).
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct InvalidGitRevision(String);

pub(crate) fn resolve_commit_tree<'r>(
    repo: &'r gix::Repository,
    rev: &str,
) -> Result<gix::Tree<'r>> {
    let id = repo
        .rev_parse_single(rev)
        .with_context(|| format!("invalid Git revision `{rev}`"))?;
    let commit = id
        .object()
        .with_context(|| format!("reading Git object for `{rev}`"))?
        .peel_to_commit()
        .with_context(|| format!("Git revision `{rev}` is not a commit"))?;
    commit
        .tree()
        .with_context(|| format!("loading root tree for `{rev}`"))
}

pub(crate) fn lookup_subtree<'r>(
    tree: &gix::Tree<'r>,
    rel_path: &str,
) -> Result<Option<gix::Tree<'r>>> {
    let Some(entry) = tree.lookup_entry_by_path(rel_path)? else {
        return Ok(None);
    };
    if !entry.mode().is_tree() {
        return Ok(None);
    }
    Ok(Some(entry.object()?.try_into_tree()?))
}

fn read_tree_blob_bytes(tree: &gix::Tree<'_>, rel_path: &str) -> Result<Option<Vec<u8>>> {
    let Some(entry) = tree.lookup_entry_by_path(rel_path)? else {
        return Ok(None);
    };
    if !entry.mode().is_blob() {
        return Ok(None);
    }
    let obj = entry.object()?;
    Ok(Some(obj.data.clone()))
}

pub(crate) fn read_worktree_file_bytes(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    fs::read(path).ok()
}

pub(crate) fn join_repo_prefix(prefix: Option<&str>, rel_path: &str) -> String {
    let rel = rel_path.trim_start_matches('/');
    match prefix {
        None => rel.to_owned(),
        Some(p) if rel.is_empty() => p.to_owned(),
        Some(p) => format!("{p}/{rel}"),
    }
}

pub(crate) fn diff_text_lines(old: &str, new: &str) -> (BTreeSet<usize>, BTreeSet<usize>) {
    if old == new {
        return (BTreeSet::new(), BTreeSet::new());
    }
    let diff = TextDiff::from_lines(old, new);
    let mut old_lines = BTreeSet::new();
    let mut new_lines = BTreeSet::new();

    for op in diff.ops() {
        match *op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete {
                old_index,
                old_len,
                new_index,
            } => {
                for n in (old_index + 1)..=(old_index + old_len) {
                    old_lines.insert(n);
                }
                if new_index > 0 {
                    new_lines.insert(new_index);
                }
            }
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => {
                if old_index > 0 {
                    old_lines.insert(old_index);
                }
                for n in (new_index + 1)..=(new_index + new_len) {
                    new_lines.insert(n);
                }
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                for n in (old_index + 1)..=(old_index + old_len) {
                    old_lines.insert(n);
                }
                for n in (new_index + 1)..=(new_index + new_len) {
                    new_lines.insert(n);
                }
            }
        }
    }

    (old_lines, new_lines)
}

fn normalize_text_crlf(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.contains(&0) || !bytes.windows(2).any(|w| w == b"\r\n") {
        return bytes;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn normalized_text_bytes_equal(a: Option<&[u8]>, b: Option<&[u8]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            if a == b {
                return true;
            }
            if a.contains(&0) || b.contains(&0) {
                return false;
            }
            normalize_text_crlf(a.to_vec()) == normalize_text_crlf(b.to_vec())
        }
        _ => false,
    }
}

fn diff_optional_bytes(
    old_bytes: Option<&[u8]>,
    new_bytes: Option<&[u8]>,
) -> (BTreeSet<usize>, BTreeSet<usize>) {
    if old_bytes == new_bytes {
        return (BTreeSet::new(), BTreeSet::new());
    }
    let old_text = old_bytes.map(String::from_utf8_lossy);
    let new_text = new_bytes.map(String::from_utf8_lossy);
    diff_text_lines(
        old_text.as_deref().unwrap_or(""),
        new_text.as_deref().unwrap_or(""),
    )
}

fn export_tree_to_dir(repo: &gix::Repository, tree: &gix::Tree<'_>, dest_dir: &Path) -> Result<()> {
    fs::create_dir_all(dest_dir)?;
    let entries = tree
        .traverse()
        .breadthfirst
        .files()
        .context("traversing Git tree")?;

    for entry in entries {
        if !entry.mode.is_blob() {
            continue;
        }
        let Ok(rel_str) = std::str::from_utf8(entry.filepath.as_ref()) else {
            continue;
        };
        let rel_path = Path::new(rel_str);
        if !is_safe_relative_path(rel_path) {
            continue;
        }
        let out_path = dest_dir.join(rel_path);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let obj = repo.find_object(entry.oid)?;
        fs::write(&out_path, &obj.data)?;
    }

    Ok(())
}

fn is_safe_relative_path(path: &Path) -> bool {
    let mut has_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                if part.to_string_lossy().contains('\0') {
                    return false;
                }
                has_normal = true;
            }
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => return false,
        }
    }
    has_normal
}

fn change_is_pure_tree(change: &ChangeDetached) -> bool {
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

fn change_location(change: &ChangeDetached) -> &[u8] {
    match change {
        ChangeDetached::Addition { location, .. }
        | ChangeDetached::Deletion { location, .. }
        | ChangeDetached::Modification { location, .. }
        | ChangeDetached::Rewrite { location, .. } => location.as_ref(),
    }
}

/// Default number of recent first-parent commits inspected for churn and co-change.
pub const DEFAULT_GIT_WINDOW: usize = 300;
/// Commits touching more files than this are skipped as bulk/reformat commits.
pub const MAX_COCHANGE_COMMIT_FILES: usize = 50;
/// Minimum shared commits required to emit a co-change pair.
pub const MIN_COCHANGE_SHARED_COMMITS: usize = 3;

/// Pair of currently indexed files that frequently change in the same first-parent commits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CoChangePair {
    pub file_a: String,
    pub file_b: String,
    pub shared_commits: usize,
    pub jaccard: f64,
}

/// Per-file commit frequency and file-pair co-change metrics derived from recent first-parent history.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GitBehaviorReport {
    pub status: GitHistoryStatus,
    pub file_commits: BTreeMap<String, usize>,
    pub cochanges: Vec<CoChangePair>,
}

impl GitBehaviorReport {
    /// Report representing `--git-window 0` (Git behavioral signals explicitly disabled).
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            status: GitHistoryStatus {
                git_available: false,
                disabled: true,
                shallow: false,
                commits_scanned: 0,
            },
            file_commits: BTreeMap::new(),
            cochanges: Vec::new(),
        }
    }
}

impl GitRepo<'_> {
    /// Discover the canonical Git worktree root containing `path`, ignoring fake or empty nested
    /// `.ael/` directories. Returns `None` if `path` is outside a valid Git worktree.
    #[must_use]
    pub fn discover_worktree_root(path: &Path) -> Option<std::path::PathBuf> {
        let repo = gix::discover(path).ok()?;
        let workdir = repo.workdir()?;
        workdir.canonicalize().ok()
    }

    /// Resolve `HEAD` to its hex commit OID when inside a Git repository with at least one commit.
    #[must_use]
    pub fn head_oid(&self) -> Option<String> {
        let repo = self.open_repo().ok()?;
        let id = repo.head_id().ok()?;
        Some(id.detach().to_hex().to_string())
    }

    /// Walk up to `window` first-parent commits from `HEAD` to compute per-file commit counts and
    /// file-pair co-change (`shared_commits >= 3`, Jaccard similarity) restricted to `indexed_files`.
    ///
    /// Degrades gracefully on non-Git directories, unborn `HEAD`, `window == 0`, or shallow clones.
    #[must_use]
    pub fn analyze_behavior(
        &self,
        indexed_files: &BTreeSet<String>,
        window: usize,
    ) -> GitBehaviorReport {
        if window == 0 {
            return GitBehaviorReport::disabled();
        }
        let Ok(repo) = self.open_repo() else {
            return GitBehaviorReport::default();
        };
        let Ok(head_id) = repo.head_id() else {
            return GitBehaviorReport::default();
        };
        let shallow = repo.is_shallow().unwrap_or(false);
        let prefix = self.repo_prefix(&repo);
        let empty = repo.empty_tree();

        let mut commits_scanned = 0usize;
        let mut file_commits: BTreeMap<String, usize> = BTreeMap::new();
        let mut pair_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut cursor = Some(head_id.detach());

        while let Some(oid) = cursor {
            if commits_scanned >= window {
                break;
            }
            let Ok(commit) = repo.find_commit(oid) else {
                break;
            };
            let next_parent = commit.parent_ids().next().map(|id| id.detach());
            let Ok(commit_root_tree) = commit.tree() else {
                cursor = next_parent;
                continue;
            };
            // Distinguish a true root commit (`next_parent == None`) from a shallow boundary commit
            // whose parent OID is absent from the local object store. Never diff a shallow boundary
            // against an empty tree, which would inflate every file's commit count and pollute pairs.
            let parent_root_tree = match next_parent {
                Some(pid) => {
                    let Ok(parent) = repo.find_commit(pid) else {
                        commits_scanned += 1;
                        break;
                    };
                    let Ok(tree) = parent.tree() else {
                        commits_scanned += 1;
                        break;
                    };
                    Some(tree)
                }
                None => None,
            };

            let commit_sub = match prefix.as_deref() {
                Some(p) => lookup_subtree(&commit_root_tree, p).ok().flatten(),
                None => Some(commit_root_tree),
            };
            let parent_sub = match (&parent_root_tree, prefix.as_deref()) {
                (Some(tree), Some(p)) => lookup_subtree(tree, p).ok().flatten(),
                (Some(tree), None) => Some(tree.clone()),
                (None, _) => None,
            };

            commits_scanned += 1;
            if let Ok(changes) = repo.diff_tree_to_tree(
                Some(parent_sub.as_ref().unwrap_or(&empty)),
                Some(commit_sub.as_ref().unwrap_or(&empty)),
                Some(gix::diff::Options::default().with_rewrites(None)),
            ) {
                let mut total_touched = 0usize;
                let mut matched_files: Vec<String> = Vec::new();
                for change in changes {
                    if change_is_pure_tree(&change) {
                        continue;
                    }
                    total_touched += 1;
                    if total_touched > MAX_COCHANGE_COMMIT_FILES {
                        break;
                    }
                    if let Ok(path) = std::str::from_utf8(change_location(&change)) {
                        let norm = normalize_repo_path(path);
                        if indexed_files.contains(norm.as_ref()) {
                            matched_files.push(norm.into_owned());
                        }
                    }
                }
                if total_touched <= MAX_COCHANGE_COMMIT_FILES && !matched_files.is_empty() {
                    matched_files.sort();
                    matched_files.dedup();
                    for file in &matched_files {
                        *file_commits.entry(file.clone()).or_insert(0) += 1;
                    }
                    for i in 0..matched_files.len() {
                        for j in (i + 1)..matched_files.len() {
                            *pair_counts
                                .entry((matched_files[i].clone(), matched_files[j].clone()))
                                .or_insert(0) += 1;
                        }
                    }
                }
            }

            cursor = next_parent;
        }

        let status = GitHistoryStatus {
            git_available: true,
            disabled: false,
            shallow,
            commits_scanned,
        };
        if !status.has_usable_history() {
            return GitBehaviorReport {
                status,
                file_commits: BTreeMap::new(),
                cochanges: Vec::new(),
            };
        }

        let mut cochanges: Vec<CoChangePair> = pair_counts
            .into_iter()
            .filter(|&(_, shared)| shared >= MIN_COCHANGE_SHARED_COMMITS)
            .map(|((file_a, file_b), shared_commits)| {
                let ca = file_commits.get(&file_a).copied().unwrap_or(shared_commits);
                let cb = file_commits.get(&file_b).copied().unwrap_or(shared_commits);
                let denom = (ca + cb).saturating_sub(shared_commits).max(1);
                let jaccard = (shared_commits as f64 / denom as f64 * 1000.0).round() / 1000.0;
                CoChangePair {
                    file_a,
                    file_b,
                    shared_commits,
                    jaccard,
                }
            })
            .collect();
        cochanges.sort_by(|a, b| {
            b.shared_commits
                .cmp(&a.shared_commits)
                .then_with(|| b.jaccard.total_cmp(&a.jaccard))
                .then_with(|| (&a.file_a, &a.file_b).cmp(&(&b.file_a, &b.file_b)))
        });

        GitBehaviorReport {
            status,
            file_commits,
            cochanges,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_text_lines_matches_u0_hunk_semantics() {
        for (case, old_text, new_text, old_lines, new_lines) in [
            (
                "replacement",
                "a\nb\nc\n",
                "a\nB\nc\n",
                [2].as_slice(),
                [2].as_slice(),
            ),
            (
                "insertion between lines",
                "a\nb\n",
                "a\nx\nb\n",
                [1].as_slice(),
                [2].as_slice(),
            ),
            (
                "insertion at top",
                "a\nb\n",
                "x\na\nb\n",
                [].as_slice(),
                [1].as_slice(),
            ),
            (
                "deletion of line 2",
                "a\nb\nc\n",
                "a\nc\n",
                [2].as_slice(),
                [1].as_slice(),
            ),
            (
                "deletion of line 1",
                "a\nb\n",
                "b\n",
                [1].as_slice(),
                [].as_slice(),
            ),
            (
                "identical",
                "same\n",
                "same\n",
                [].as_slice(),
                [].as_slice(),
            ),
        ] {
            let (old, new) = diff_text_lines(old_text, new_text);
            assert_eq!(
                old,
                old_lines.iter().copied().collect(),
                "{case}: old lines"
            );
            assert_eq!(
                new,
                new_lines.iter().copied().collect(),
                "{case}: new lines"
            );
        }
    }

    #[test]
    fn safe_relative_path_only_accepts_contained_repo_relative_paths() {
        for accepted in ["system.k", "ext/custom.k"] {
            assert!(is_safe_relative_path(Path::new(accepted)), "{accepted}");
        }
        for rejected in [
            "",
            "../escape.k",
            "a/../escape.k",
            "/etc/passwd",
            "./system.k",
        ] {
            assert!(!is_safe_relative_path(Path::new(rejected)), "{rejected}");
        }
    }

    #[test]
    fn prefix_helpers_handle_root_and_subdirectories() {
        for (path, prefix, want) in [
            ("src/lib.rs", "", Some("src/lib.rs")),
            ("apps/api/src/lib.rs", "apps/api", Some("src/lib.rs")),
            ("apps/api2/src/lib.rs", "apps/api", None),
        ] {
            assert_eq!(strip_repo_prefix(path, prefix), want, "{path}");
        }
        assert_eq!(join_repo_prefix(None, ".ael"), ".ael");
        assert_eq!(join_repo_prefix(Some("apps/api"), ".ael"), "apps/api/.ael");
    }

    #[test]
    fn repo_prefix_is_none_at_the_worktree_root_and_relative_below_it() {
        let repo = ael_testkit::TestRepo::new();
        fs::create_dir_all(repo.path("apps/api")).unwrap();
        let gix_repo = gix::discover(repo.root()).unwrap();
        assert_eq!(GitRepo::new(repo.root()).repo_prefix(&gix_repo), None);
        assert_eq!(
            GitRepo::new(&repo.path("apps/api")).repo_prefix(&gix_repo),
            Some("apps/api".to_owned())
        );
    }

    #[test]
    fn git_rev_parse_rejects_empty_and_flag_prefixes() {
        for rejected in ["", "   ", "--exec=evil"] {
            assert!(
                matches!(GitRev::parse(rejected), Err(EngineError::InvalidInput(_))),
                "{rejected:?}"
            );
        }
        assert_eq!(GitRev::parse(" main ").unwrap().as_str(), "main");
    }

    #[test]
    fn non_git_directory_returns_empty_dirty_lines() {
        let dir = TempDir::new().unwrap();
        let repo = GitRepo::new(dir.path());
        assert!(repo.working_tree_dirty_lines(&["src/lib.rs"]).is_empty());
    }

    #[test]
    fn diff_optional_bytes_handles_latin1_non_utf8_files() {
        let old = b"line 1\ncaf\xe9 = 1\nline 3\n";
        let new = b"line 1\ncaf\xe9 = 2\nline 3\n";
        let (before, after) = diff_optional_bytes(Some(old), Some(new));
        assert_eq!(before, BTreeSet::from([2]));
        assert_eq!(after, BTreeSet::from([2]));
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .expect("git spawn failed");
        assert!(
            out.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn crlf_worktree_normalization_ignores_line_ending_only_diffs() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        run_git(root, &["init", "-b", "main"]);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("src/lib.rs"),
            b"pub fn one() -> i32 { 1 }\npub fn two() -> i32 { 2 }\npub fn three() -> i32 { 3 }\n",
        )
        .unwrap();
        run_git(root, &["add", "."]);
        run_git(root, &["commit", "-m", "initial lf"]);

        // A CRLF-only worktree rewrite is not a semantic change.
        fs::write(
            root.join("src/lib.rs"),
            b"pub fn one() -> i32 { 1 }\r\npub fn two() -> i32 { 2 }\r\npub fn three() -> i32 { 3 }\r\n",
        )
        .unwrap();
        let git = GitRepo::new(root);
        let head = GitRev::head();
        assert!(
            git.changed_files(&head, &DiffTarget::Worktree)
                .unwrap()
                .is_empty(),
            "CRLF-only worktree must not report changed files"
        );
        assert!(
            git.working_tree_dirty_lines(&["src/lib.rs"]).is_empty(),
            "CRLF-only worktree must not report dirty lines"
        );
        let lines = git
            .changed_lines_for_files(&head, &DiffTarget::Worktree, &["src/lib.rs".to_string()])
            .unwrap();
        assert_eq!(
            lines.get("src/lib.rs"),
            Some(&(BTreeSet::new(), BTreeSet::new()))
        );

        // A line edit that keeps CRLF endings reports only that line.
        fs::write(
            root.join("src/lib.rs"),
            b"pub fn one() -> i32 { 1 }\r\npub fn two() -> i32 { 22 }\r\npub fn three() -> i32 { 3 }\r\n",
        )
        .unwrap();
        assert_eq!(
            git.changed_files(&head, &DiffTarget::Worktree).unwrap(),
            vec!["src/lib.rs"]
        );
        assert_eq!(
            git.working_tree_dirty_lines(&["src/lib.rs"])
                .get("src/lib.rs"),
            Some(&BTreeSet::from([2]))
        );
        let edited_lines = git
            .changed_lines_for_files(&head, &DiffTarget::Worktree, &["src/lib.rs".to_string()])
            .unwrap();
        assert_eq!(
            edited_lines.get("src/lib.rs"),
            Some(&(BTreeSet::from([2]), BTreeSet::from([2])))
        );

        // Binary files containing NUL bytes are never CRLF-normalized.
        assert!(!normalized_text_bytes_equal(
            Some(b"\x00a\nb"),
            Some(b"\x00a\r\nb")
        ));
    }

    #[test]
    fn analyze_behavior_handles_non_git_bulk_skip_cochange_and_shallow_clone() {
        let indexed = BTreeSet::from(["src/a.rs".to_owned(), "src/b.rs".to_owned()]);

        // 1. Non-Git directory degrades gracefully.
        let non_git = TempDir::new().unwrap();
        let report = GitRepo::new(non_git.path()).analyze_behavior(&indexed, DEFAULT_GIT_WINDOW);
        assert!(!report.status.git_available);
        assert!(!report.status.has_usable_history());
        assert!(report.cochanges.is_empty());

        // 2. Three co-change commits, then one bulk commit (>50 files) that must be skipped.
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        run_git(root, &["init", "-q"]);
        fs::create_dir_all(root.join("src")).unwrap();
        for i in 1..=3 {
            fs::write(
                root.join("src/a.rs"),
                format!("pub fn a() -> i32 {{ {i} }}\n"),
            )
            .unwrap();
            fs::write(
                root.join("src/b.rs"),
                format!("pub fn b() -> i32 {{ {i} }}\n"),
            )
            .unwrap();
            run_git(root, &["add", "."]);
            run_git(root, &["commit", "-qm", &format!("cochange {i}")]);
        }
        fs::create_dir_all(root.join("bulk")).unwrap();
        for i in 0..55 {
            fs::write(root.join(format!("bulk/f{i}.rs")), "pub fn x() {}\n").unwrap();
        }
        fs::write(root.join("src/a.rs"), "pub fn a() -> i32 { 99 }\n").unwrap();
        run_git(root, &["add", "."]);
        run_git(root, &["commit", "-qm", "bulk reformat"]);

        let report = GitRepo::new(root).analyze_behavior(&indexed, DEFAULT_GIT_WINDOW);
        assert!(report.status.git_available);
        assert!(!report.status.shallow);
        assert_eq!(report.status.commits_scanned, 4);
        assert_eq!(report.file_commits.get("src/a.rs"), Some(&3));
        assert_eq!(report.file_commits.get("src/b.rs"), Some(&3));
        assert_eq!(report.cochanges.len(), 1);
        assert_eq!(report.cochanges[0].shared_commits, 3);
        assert!((report.cochanges[0].jaccard - 1.0).abs() < 1e-6);

        // 3. A shallow clone below the usable-history threshold degrades cleanly.
        let shallow_dir = TempDir::new().unwrap();
        let clone_out = std::process::Command::new("git")
            .args([
                "clone",
                "-q",
                "--depth=2",
                &format!("file://{}", root.display()),
                shallow_dir.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(clone_out.status.success(), "{clone_out:?}");
        let shallow_report =
            GitRepo::new(shallow_dir.path()).analyze_behavior(&indexed, DEFAULT_GIT_WINDOW);
        assert!(shallow_report.status.git_available);
        assert!(shallow_report.status.shallow);
        assert_eq!(shallow_report.status.commits_scanned, 2);
        assert!(!shallow_report.status.has_usable_history());
        assert!(shallow_report.cochanges.is_empty());

        // 4. A shallow clone with usable history must not diff the shallow boundary commit
        //    against an empty tree, so an untouched ancient file has 0 commits rather than 1.
        let deep_dir = TempDir::new().unwrap();
        let droot = deep_dir.path();
        run_git(droot, &["init", "-q"]);
        fs::create_dir_all(droot.join("src")).unwrap();
        fs::write(droot.join("src/ancient.rs"), "pub fn ancient() {}\n").unwrap();
        fs::write(droot.join("src/a.rs"), "pub fn a() -> i32 { 0 }\n").unwrap();
        run_git(droot, &["add", "."]);
        run_git(droot, &["commit", "-qm", "root"]);
        for i in 1..=6 {
            fs::write(
                droot.join("src/a.rs"),
                format!("pub fn a() -> i32 {{ {i} }}\n"),
            )
            .unwrap();
            run_git(droot, &["add", "."]);
            run_git(droot, &["commit", "-qm", &format!("edit {i}")]);
        }
        let shallow6 = TempDir::new().unwrap();
        let clone6 = std::process::Command::new("git")
            .args([
                "clone",
                "-q",
                "--depth=6",
                &format!("file://{}", droot.display()),
                shallow6.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(clone6.status.success(), "{clone6:?}");
        let deep_indexed = BTreeSet::from(["src/ancient.rs".to_owned(), "src/a.rs".to_owned()]);
        let shallow6_report =
            GitRepo::new(shallow6.path()).analyze_behavior(&deep_indexed, DEFAULT_GIT_WINDOW);
        assert!(shallow6_report.status.has_usable_history());
        assert_eq!(
            shallow6_report.file_commits.get("src/ancient.rs"),
            None,
            "shallow boundary commit must not inflate untouched ancient.rs: {:?}",
            shallow6_report.file_commits
        );
        assert_eq!(shallow6_report.file_commits.get("src/a.rs"), Some(&5));
    }
}
