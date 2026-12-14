//! Read-only `.ael/` directory verification (`spec/readonly`) on [`GitRepo`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use ael_ast::normalize_repo_path;
use ael_model::{Diagnostic, Rule, SourceLoc};
use anyhow::{Context, Result, bail};
use gix::bstr::ByteSlice as _;
use walkdir::WalkDir;

use crate::git::{GitRepo, GitRev, join_repo_prefix, lookup_subtree, resolve_commit_tree};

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
        let rev = match base {
            Some(rev) => rev.clone(),
            None => {
                if !self.has_drift_head()? {
                    return Ok(false);
                }
                GitRev::head()
            }
        };
        let oid = self.resolve_rev(&rev)?;
        let repo = self.open_repo()?;
        let prefix = self.repo_prefix(&repo);
        let base_tree = resolve_commit_tree(&repo, &oid)?;
        let ael_repo_path = join_repo_prefix(prefix.as_deref(), ".ael");
        let Some(base_ael_tree) = lookup_subtree(&base_tree, &ael_repo_path)? else {
            return Ok(false);
        };
        let entries = base_ael_tree
            .traverse()
            .breadthfirst
            .files()
            .context("traversing base `.ael/` tree")?;
        for entry in entries {
            let rel_lossy = entry.filepath.to_str_lossy();
            let rel = normalize_repo_path(&rel_lossy);
            if entry.mode.is_blob() && !is_gen_rel(&rel) && rel.ends_with(".k") {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Verify that `.ael/**` (excluding `.ael/.gen/**`) has no tracked diff vs `base` and no
    /// untracked files, emitting [`Rule::SpecReadonly`] on violations. `.ael/` is read-only
    /// only when `base` contains `.ael/`.
    ///
    /// # Errors
    /// Returns an error if `base` is invalid or Git repository inspection fails.
    pub fn check_readonly_spec(&self, base: &GitRev) -> Result<Vec<Diagnostic>> {
        let oid = self.resolve_rev(base)?;
        let pinned = GitRev::from_resolved_oid(oid);
        self.check_readonly_spec_at(&pinned, base)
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
        let repo_root = self.root();
        let repo = self.open_repo()?;
        if repo.workdir().is_none() {
            bail!(
                "repository at `{}` has no working tree",
                repo_root.display()
            );
        }

        let prefix = self.repo_prefix(&repo);
        let base_tree = resolve_commit_tree(&repo, pinned_rev.as_str())?;
        let ael_repo_path = join_repo_prefix(prefix.as_deref(), ".ael");
        let Some(base_ael_tree) = lookup_subtree(&base_tree, &ael_repo_path)? else {
            return Ok(Vec::new());
        };

        let mut expected: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut offending: BTreeSet<String> = BTreeSet::new();

        let entries = base_ael_tree
            .traverse()
            .breadthfirst
            .files()
            .context("traversing base `.ael/` tree")?;
        for entry in entries {
            let rel_lossy = entry.filepath.to_str_lossy();
            let rel = normalize_repo_path(&rel_lossy).into_owned();
            if entry.mode.is_tree() || is_gen_rel(&rel) {
                continue;
            }
            if !entry.mode.is_blob() {
                offending.insert(format!(".ael/{rel}"));
                continue;
            }
            let obj = repo
                .find_object(entry.oid)
                .with_context(|| format!("reading base blob `.ael/{rel}`"))?;
            expected.insert(rel, obj.detach().data);
        }

        let ael_dir = repo_root.join(".ael");
        let ael_dir_ok = match fs::symlink_metadata(&ael_dir) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    offending.insert(".ael".to_string());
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

        // When the base commit's `.ael/kcl.mod` enables `packs.work`, agents may add, edit, or
        // prune pure `work.Item` / `work.Milestone` `.k` files under `.ael/work/` without tripping
        // `spec/readonly`. Any attempt to smuggle non-work entities, bindings, schema
        // definitions, symlinks, or invalid KCL fails closed.
        let work_pack_writable = expected
            .get("kcl.mod")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .is_some_and(ael_kcl::manifest_enables_work_pack);
        let base_ext_sources: Vec<(String, String)> = if work_pack_writable {
            expected
                .iter()
                .filter(|(rel, _)| rel.starts_with("ext/") && rel.ends_with(".k"))
                .filter_map(|(rel, bytes)| {
                    std::str::from_utf8(bytes)
                        .ok()
                        .map(|src| (format!(".ael/{rel}"), src.to_owned()))
                })
                .collect()
        } else {
            Vec::new()
        };

        let pure_work = |rel: &str, bytes: &[u8]| {
            work_pack_writable
                && is_work_k_rel(rel)
                && std::str::from_utf8(bytes).is_ok_and(|src| {
                    ael_kcl::is_pure_work_pack_kcl_source(
                        &format!(".ael/{rel}"),
                        src,
                        &base_ext_sources,
                    )
                })
        };

        for (rel, expected_bytes) in &expected {
            if !ael_dir_ok {
                offending.insert(format!(".ael/{rel}"));
                continue;
            }
            let disk_path = ael_dir.join(rel);
            // A work directory can also contain protected declarations in the base.
            let allowed = match fs::symlink_metadata(&disk_path) {
                Ok(meta) if meta.is_file() => fs::read(&disk_path).is_ok_and(|bytes| {
                    &bytes == expected_bytes
                        || (pure_work(rel, expected_bytes) && pure_work(rel, &bytes))
                }),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    pure_work(rel, expected_bytes)
                }
                _ => false,
            };
            if !allowed {
                offending.insert(format!(".ael/{rel}"));
            }
        }

        if ael_dir_ok {
            for entry in WalkDir::new(&ael_dir)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    if e.depth() == 0 {
                        return true;
                    }
                    let name = e.file_name();
                    e.file_type().is_symlink()
                        || !((name == ".gen" && e.depth() == 1) || name == ".git")
                })
            {
                let entry = entry.with_context(|| format!("walking `{}`", ael_dir.display()))?;
                if entry.depth() == 0 {
                    continue;
                }
                let rel_path = entry.path().strip_prefix(&ael_dir).unwrap_or(entry.path());
                let rel_lossy = rel_path.to_string_lossy();
                let rel_norm = normalize_repo_path(&rel_lossy).into_owned();
                if entry.file_type().is_symlink() {
                    offending.insert(format!(".ael/{rel_norm}"));
                    continue;
                }
                if entry.file_type().is_dir() {
                    continue;
                }
                let rel_utf8 = rel_path.to_str().map(normalize_repo_path);
                let is_expected_utf8 = rel_utf8
                    .as_deref()
                    .is_some_and(|s| expected.contains_key(s));
                if !is_expected_utf8 {
                    let allowed_new_work_file = work_pack_writable
                        && entry.file_type().is_file()
                        && rel_utf8.as_deref().is_some_and(is_work_k_rel)
                        && fs::read(entry.path()).is_ok_and(|bytes| pure_work(&rel_norm, &bytes));
                    if !allowed_new_work_file {
                        offending.insert(format!(".ael/{rel_norm}"));
                    }
                }
            }
        }

        Ok(offending
            .into_iter()
            .map(|path| {
                Diagnostic::new(
                    Rule::SpecReadonly,
                    format!(
                        "read-only `.ael/` specification violated by `{path}` (relative to `{display_rev}`)"
                    ),
                )
                .with_loc(Some(SourceLoc {
                    file: std::path::PathBuf::from(&path),
                    line: 1,
                }))
            })
            .collect())
    }
}

fn is_gen_rel(path: &str) -> bool {
    let norm = path.trim_end_matches('/');
    norm == ".gen" || norm.starts_with(".gen/")
}

fn is_work_k_rel(path: &str) -> bool {
    path.starts_with("work/") && path.ends_with(".k")
}
