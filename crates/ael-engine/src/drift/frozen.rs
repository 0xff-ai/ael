//! Read-only `.ael/` directory verification (`spec/readonly`) on [`GitRepo`].

use std::collections::BTreeMap;
use std::fs;

use ael_model::{Diagnostic, Rule, SourceLoc};
use anyhow::{Context, Result, bail};
use gix::bstr::ByteSlice as _;
use similar::{ChangeTag, TextDiff};
use walkdir::WalkDir;

use crate::git::{GitRepo, GitRev, is_safe_relative_path};

impl GitRepo<'_> {
    /// Return `true` iff the resolved Git `base` (default `HEAD`, matching `spec/readonly`)
    /// contains at least one `.ael/**/*.k` file outside `.ael/.gen/`.
    ///
    /// When `base` is `None` and the directory is outside Git or has an unborn `HEAD`, returns
    /// `Ok(false)`.
    ///
    /// # Errors
    /// Returns an error if an explicit `base` cannot be resolved or Git inspection fails.
    pub fn base_has_spec_k_files(&self, base: Option<&GitRev>) -> Result<bool> {
        let (repo, rev) = match base {
            Some(rev) => (self.open_repo()?, rev.clone()),
            None => {
                let Some(repo) = self.discover_optional()? else {
                    return Ok(false);
                };
                if repo.head().context("reading Git HEAD")?.is_unborn() {
                    return Ok(false);
                }
                (repo, GitRev::head())
            }
        };
        let oid = Self::resolve_rev_in(&repo, &rev)?;
        let Some(base_ael_tree) = self.ael_tree(&repo, &oid)? else {
            return Ok(false);
        };
        let entries = base_ael_tree
            .traverse()
            .breadthfirst
            .files()
            .context("traversing base `.ael/` tree")?;
        for entry in entries {
            let rel_lossy = entry.filepath.to_str_lossy();
            let rel = rel_lossy.as_ref();
            if entry.mode.is_blob() && !is_gen_rel(rel) && rel.ends_with(".k") {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Verify that `.ael/**` (excluding `.ael/.gen/**`) has no tracked diff vs `base` and no
    /// untracked files, emitting [`Rule::SpecReadonly`] on violations. `.ael/` is read-only
    /// only when `base` contains an authored `.k` file.
    ///
    /// # Errors
    /// Returns an error if `base` is invalid or Git repository inspection fails.
    pub fn check_readonly_spec(&self, base: &GitRev) -> Result<Vec<Diagnostic>> {
        let repo = self.open_repo()?;
        let oid = Self::resolve_rev_in(&repo, base)?;
        let pinned = GitRev::from_resolved_oid(oid);
        self.check_readonly_spec_with_repo(&repo, &pinned, base)
    }

    /// Like [`Self::check_readonly_spec`], comparing against an already-resolved `pinned_rev` OID
    /// while reporting `display_rev` in diagnostics.
    ///
    /// Compares the pinned commit's `.ael/` tree directly against the filesystem without relying
    /// on `repo.status()`, so Git index flags (`--assume-unchanged`, `--skip-worktree`),
    /// `status.showUntrackedFiles=no`, symlinks, and non-UTF-8 filenames cannot bypass enforcement.
    pub(crate) fn check_readonly_spec_at(
        &self,
        pinned_rev: &GitRev,
        display_rev: &GitRev,
    ) -> Result<Vec<Diagnostic>> {
        let repo = self.open_repo()?;
        self.check_readonly_spec_with_repo(&repo, pinned_rev, display_rev)
    }

    fn check_readonly_spec_with_repo(
        &self,
        repo: &gix::Repository,
        pinned_rev: &GitRev,
        display_rev: &GitRev,
    ) -> Result<Vec<Diagnostic>> {
        let repo_root = self.root();
        if repo.workdir().is_none() {
            bail!(
                "repository at `{}` has no working tree",
                repo_root.display()
            );
        }

        let Some(base_ael_tree) = self.ael_tree(repo, pinned_rev.as_str())? else {
            return Ok(Vec::new());
        };

        let mut expected: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut offending = BTreeMap::new();

        let entries = base_ael_tree
            .traverse()
            .breadthfirst
            .files()
            .context("traversing base `.ael/` tree")?;
        for entry in entries {
            let rel_lossy = entry.filepath.to_str_lossy();
            let rel = rel_lossy.into_owned();
            if entry.filepath.to_str().is_err() || !is_safe_relative_path(rel.as_ref()) {
                offending.insert(format!(".ael/{rel}"), None);
                continue;
            }
            if entry.mode.is_tree() || is_gen_rel(&rel) {
                continue;
            }
            if !entry.mode.is_blob() {
                offending.insert(format!(".ael/{rel}"), None);
                continue;
            }
            let obj = repo
                .find_object(entry.oid)
                .with_context(|| format!("reading base blob `.ael/{rel}`"))?;
            expected.insert(rel, obj.detach().data);
        }

        if offending.is_empty() && !expected.keys().any(|rel| rel.ends_with(".k")) {
            return Ok(Vec::new());
        }

        let ael_dir = repo_root.join(".ael");
        let ael_dir_ok = match fs::symlink_metadata(&ael_dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    offending.insert(".ael".to_string(), None);
                    false
                } else {
                    true
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
            Err(err) => {
                return Err(err).with_context(|| format!("inspecting `{}`", ael_dir.display()));
            }
        };

        let dir = ael_ast::DirSource::new(repo_root);
        for (rel, expected_bytes) in &expected {
            if !ael_dir_ok {
                offending.insert(format!(".ael/{rel}"), None);
                continue;
            }
            let current = crate::git::read_worktree_file_bytes(&dir, &format!(".ael/{rel}"))?;
            if current.as_ref() != Some(expected_bytes) {
                offending.insert(format!(".ael/{rel}"), current);
            }
        }

        if ael_dir_ok {
            for entry in WalkDir::new(&ael_dir)
                .follow_root_links(false)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    e.depth() != 1 || e.file_name() != ".gen" || e.file_type().is_symlink()
                })
            {
                let entry = entry.with_context(|| format!("walking `{}`", ael_dir.display()))?;
                if entry.depth() == 0 {
                    continue;
                }
                let rel_path = entry.path().strip_prefix(&ael_dir).unwrap_or(entry.path());
                let rel = rel_path.to_string_lossy();
                #[cfg(windows)]
                let rel = rel.replace('\\', "/");
                if entry.file_type().is_symlink()
                    || rel_path.to_str().is_none()
                    || !is_safe_relative_path(std::path::Path::new(&*rel))
                {
                    offending.insert(format!(".ael/{rel}"), None);
                    continue;
                }
                if entry.file_type().is_dir() {
                    continue;
                }
                if !expected.contains_key(&*rel) {
                    let file = format!(".ael/{rel}");
                    let current = crate::git::read_worktree_file_bytes(&dir, &file)?;
                    offending.insert(file, current);
                }
            }
        }

        if offending.is_empty() {
            return Ok(Vec::new());
        }
        let matches_head = self.head_matcher(repo)?;
        offending
            .into_iter()
            .map(|(path, current)| {
                let prior = path.strip_prefix(".ael/").and_then(|rel| expected.get(rel));
                let current = current.as_deref();
                let state =
                    if (prior.is_some() || current.is_some()) && matches_head(&path, current)? {
                        "committed change"
                    } else {
                        "uncommitted edit"
                    };
                let (line, summary) = change_summary(&path, prior.map(Vec::as_slice), current);
                Ok(Diagnostic::new(
                    Rule::SpecReadonly,
                    format!("{state} to `{path}` (relative to `{display_rev}`): {summary}"),
                )
                .with_loc(Some(SourceLoc {
                    file: path.into(),
                    line,
                })))
            })
            .collect()
    }
}

fn is_gen_rel(path: &str) -> bool {
    let norm = path.trim_end_matches('/');
    norm == ".gen" || norm.starts_with(".gen/")
}

fn change_summary(path: &str, old: Option<&[u8]>, new: Option<&[u8]>) -> (u64, String) {
    let before = String::from_utf8_lossy(old.unwrap_or_default());
    let after = String::from_utf8_lossy(new.unwrap_or_default());
    let diff = TextDiff::from_lines(&before, &after);
    let mut line = None;
    let mut changes = Vec::new();
    let mut count = 0;
    for change in diff.iter_all_changes() {
        let sign = match change.tag() {
            ChangeTag::Equal => continue,
            ChangeTag::Delete => "-",
            ChangeTag::Insert => "+",
        };
        line.get_or_insert_with(|| change.new_index().or(change.old_index()).unwrap() as u64 + 1);
        count += 1;
        if changes.len() < 4 {
            let item: String = change
                .value()
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect();
            changes.push(format!("{sign} {item}"));
        }
    }
    let line = line.unwrap_or(1);
    if path == crate::spec_fs::PINS_REL_PATH {
        let parse = |bytes| serde_json::from_slice::<ael_model::Pinfile>(bytes).ok();
        if let (Some(prior), Some(current)) =
            (parse(old.unwrap_or(b"{}")), parse(new.unwrap_or(b"{}")))
        {
            let delta = crate::session::PinDelta::between(Some(&prior), &current);
            if !delta.items.is_empty() {
                const MAX_PIN_ITEMS: usize = 6;
                let summary = if delta.items.len() > MAX_PIN_ITEMS {
                    format!(
                        "{}, ... (+{} more)",
                        delta.items[..MAX_PIN_ITEMS].join(", "),
                        delta.items.len() - MAX_PIN_ITEMS
                    )
                } else {
                    delta.items.join(", ")
                };
                return (line, summary);
            }
        }
    }
    if count > changes.len() {
        changes.push(format!("{} more lines", count - changes.len()));
    }
    if changes.is_empty() {
        changes.push("file added, removed or replaced".into());
    }
    (line, changes.join(" | "))
}
