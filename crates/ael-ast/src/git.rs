//! Pure-Rust `gix`-backed Git source file listing and symbol line-span intersection utilities.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result, anyhow};
use walkdir::WalkDir;

use crate::model::SymbolSpan;
use crate::paths::{EXCLUDED_DIRS, in_repo_scope, normalize_repo_path};
use crate::repo_files::repo_files;

/// Return all non-import symbols whose line span intersects any line in `changed_lines`.
#[must_use]
pub fn symbols_touching_lines<'a>(
    symbols: &'a [SymbolSpan],
    changed_lines: &BTreeSet<usize>,
) -> Vec<&'a SymbolSpan> {
    symbols
        .iter()
        .filter(|sym| !sym.is_import() && sym.intersects_lines(changed_lines))
        .collect()
}

/// Discover the Git repository containing `repo_root` and compute `repo_root`'s normalized
/// forward-slash prefix relative to `repo.workdir()` (empty string at the worktree root, or
/// `None` if the repository is bare).
///
/// # Errors
/// Returns an error if no Git repository can be discovered for `repo_root`, or if the repository
/// has a working tree (`repo.workdir().is_some()`) but `repo_root`'s prefix relative to that
/// worktree cannot be derived.
pub(crate) fn discover_repo_and_prefix(
    repo_root: &Path,
) -> Result<(gix::Repository, Option<String>)> {
    let repo = gix::discover(repo_root)
        .with_context(|| format!("opening Git repository at {}", repo_root.display()))?;
    let prefix = match repo.workdir() {
        None => None,
        Some(workdir) => {
            let rel = workdir_prefix(repo_root, workdir).ok_or_else(|| {
                anyhow!(
                    "cannot derive worktree-relative prefix for {} inside workdir {}",
                    repo_root.display(),
                    workdir.display()
                )
            })?;
            Some(rel)
        }
    };
    Ok((repo, prefix))
}

/// `repo_root` relative to the Git `workdir`, as a forward-slash prefix: empty at the worktree
/// root, and `None` when `repo_root` is not inside `workdir`.
#[must_use]
pub fn workdir_prefix(repo_root: &Path, workdir: &Path) -> Option<String> {
    let rel = if let (Ok(canon_root), Ok(canon_wd)) = (
        std::fs::canonicalize(repo_root),
        std::fs::canonicalize(workdir),
    ) {
        canon_root.strip_prefix(&canon_wd).ok()?.to_path_buf()
    } else {
        repo_root.strip_prefix(workdir).ok()?.to_path_buf()
    };
    let rel_str = rel.to_str()?;
    Some(normalize_repo_path(rel_str).into_owned())
}

/// Strip a workdir-relative directory prefix at a path boundary. An empty prefix denotes the root.
#[must_use]
pub fn strip_repo_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        Some(path)
    } else {
        path.strip_prefix(prefix)?.strip_prefix('/')
    }
}

fn is_prefix_ancestor_or_eq(dir: &str, prefix: &str) -> bool {
    dir.is_empty()
        || dir == prefix
        || (prefix.starts_with(dir) && prefix.as_bytes().get(dir.len()) == Some(&b'/'))
}

struct UntrackedFileCollector<'a> {
    repo_root: &'a Path,
    prefix: &'a str,
    files: &'a mut BTreeSet<String>,
}

impl gix::dir::walk::Delegate for UntrackedFileCollector<'_> {
    fn emit(
        &mut self,
        entry: gix::dir::EntryRef<'_>,
        _collapsed_directory_status: Option<gix::dir::entry::Status>,
    ) -> gix::dir::walk::Action {
        if entry.status != gix::dir::entry::Status::Untracked {
            return std::ops::ControlFlow::Continue(());
        }
        if entry.disk_kind != Some(gix::dir::entry::Kind::File) {
            return std::ops::ControlFlow::Continue(());
        }
        if let Ok(rela) = std::str::from_utf8(entry.rela_path.as_ref())
            && let Some(sub_rel) = strip_repo_prefix(rela, self.prefix)
        {
            let norm = normalize_repo_path(sub_rel);
            if in_repo_scope(norm.as_ref())
                && std::fs::symlink_metadata(self.repo_root.join(norm.as_ref()))
                    .is_ok_and(|m| m.is_file())
            {
                self.files.insert(norm.into_owned());
            }
        }
        std::ops::ControlFlow::Continue(())
    }

    fn can_recurse(
        &mut self,
        entry: gix::dir::EntryRef<'_>,
        _for_deletion: Option<gix::dir::walk::ForDeletionMode>,
        worktree_root_is_repository: bool,
    ) -> bool {
        let is_dir_on_disk = entry.disk_kind.is_some_and(|ft| {
            if worktree_root_is_repository {
                matches!(
                    ft,
                    gix::dir::entry::Kind::Directory | gix::dir::entry::Kind::Repository
                )
            } else {
                matches!(ft, gix::dir::entry::Kind::Directory)
            }
        });
        if !is_dir_on_disk {
            return false;
        }
        if !matches!(
            entry.status,
            gix::dir::entry::Status::Untracked | gix::dir::entry::Status::Tracked
        ) {
            return false;
        }
        let Ok(rela) = std::str::from_utf8(entry.rela_path.as_ref()) else {
            return false;
        };
        if !self.prefix.is_empty() {
            if is_prefix_ancestor_or_eq(rela, self.prefix) {
                return true;
            }
            let Some(sub_rel) = strip_repo_prefix(rela, self.prefix) else {
                return false;
            };
            return !sub_rel
                .rsplit('/')
                .next()
                .is_some_and(|name| EXCLUDED_DIRS.contains(&name));
        }
        !rela
            .rsplit('/')
            .next()
            .is_some_and(|name| EXCLUDED_DIRS.contains(&name))
    }
}

/// Every in-scope regular file under `repo_root` via pure-Rust `gix` (tracked index entries plus
/// untracked non-ignored files), or `None` when `repo_root` is not inside a Git working tree.
fn gix_repo_scope_files(repo_root: &Path) -> Option<Vec<String>> {
    let (repo, prefix) = discover_repo_and_prefix(repo_root).ok()?;
    let prefix = prefix?;
    let index = repo.index_or_empty().ok()?;

    let mut files = BTreeSet::new();
    for entry in index.entries() {
        if entry.mode.is_submodule()
            || entry.mode.is_sparse()
            || entry.mode == gix::index::entry::Mode::SYMLINK
        {
            continue;
        }
        let Ok(path) = std::str::from_utf8(entry.path(&index).as_ref()) else {
            continue;
        };
        let Some(rel) = strip_repo_prefix(path, &prefix) else {
            continue;
        };
        let norm = normalize_repo_path(rel);
        if in_repo_scope(norm.as_ref())
            && std::fs::symlink_metadata(repo_root.join(norm.as_ref())).is_ok_and(|m| m.is_file())
        {
            files.insert(norm.into_owned());
        }
    }

    let options = repo
        .dirwalk_options()
        .ok()?
        .emit_tracked(false)
        .emit_ignored(None)
        .emit_pruned(false)
        .emit_empty_directories(false)
        .emit_untracked(gix::dir::walk::EmissionMode::Matching)
        .empty_patterns_match_prefix(false);
    let should_interrupt = AtomicBool::new(false);
    let mut collector = UntrackedFileCollector {
        repo_root,
        prefix: &prefix,
        files: &mut files,
    };
    repo.dirwalk(
        &index,
        std::iter::empty::<&str>(),
        &should_interrupt,
        options,
        &mut collector,
    )
    .ok()?;

    Some(files.into_iter().collect())
}

/// Every in-scope regular file under `repo_root` (outside [`EXCLUDED_DIRS`], not a symlink).
/// Uses Git's view of the working tree when available and falls back to a directory walk.
pub(crate) fn repo_scope_files(repo_root: &Path) -> Vec<String> {
    if let Some(files) = gix_repo_scope_files(repo_root) {
        return files;
    }

    let mut files = BTreeSet::new();
    for entry in WalkDir::new(repo_root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0
                || entry
                    .file_name()
                    .to_str()
                    .is_none_or(|name| !EXCLUDED_DIRS.contains(&name))
        })
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
    {
        let Ok(relative) = entry.path().strip_prefix(repo_root) else {
            continue;
        };
        if let Some(file) = relative.to_str() {
            let norm = normalize_repo_path(file);
            if in_repo_scope(norm.as_ref()) {
                files.insert(norm.into_owned());
            }
        }
    }
    files.into_iter().collect()
}

/// List supported source files in `repo_root`: the language-bearing subset of
/// [`repo_files`](crate::repo_files::repo_files), in sorted order.
#[must_use]
pub fn repo_source_files(repo_root: &Path) -> Vec<String> {
    repo_files(repo_root)
        .language_paths()
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use ael_testkit::TestRepo;

    use super::*;

    #[test]
    fn repo_source_files_handles_root_subdirs_excludes_and_unborn_repo() {
        let mut repo = TestRepo::new();

        // Fresh unborn repo (no commits, no index file yet): untracked non-ignored files work.
        repo.write(".gitignore", "ignored/\n*.generated.rs\n")
            .write("src/unborn.rs", "pub fn unborn() {}\n")
            .write("ignored/skip.rs", "pub fn skip() {}\n");
        assert_eq!(repo_source_files(repo.root()), vec!["src/unborn.rs"]);

        // Now populate tracked files + index + .git/info/exclude + subdir + sibling prefix collision.
        repo.write(".git/info/exclude", "local_only.rs\n");
        let tracked = [
            (".gitignore", &b"ignored/\n*.generated.rs\n"[..]),
            ("src/tracked.rs", b"pub fn tracked() {}\n"),
            ("src/deleted.rs", b"pub fn deleted() {}\n"),
            ("ignored/force_tracked.rs", b"pub fn forced() {}\n"),
            ("crates/a/src/lib.rs", b"pub fn a_lib() {}\n"),
            ("crates/a2/src/lib.rs", b"pub fn a2_lib() {}\n"),
            ("crates/b/src/lib.rs", b"pub fn b_lib() {}\n"),
            ("vendor/myproj/src/lib.rs", b"pub fn vendored() {}\n"),
        ];
        for (path, content) in tracked {
            repo.write_bytes(path, content);
        }
        repo.commit_blobs(&tracked, "initial");

        // Delete a tracked file on disk; add untracked, ignored, excluded-dir, and non-source files.
        repo.remove("src/deleted.rs")
            .write("local_only.rs", "pub fn local_only() {}\n")
            .write("new_dir/nested.rs", "pub fn nested() {}\n")
            .write("target/unignored_gen.rs", "pub fn gen() {}\n")
            .write(".pi/extensions/ael.ts", "export const pi = true;\n")
            .write("README.md", "# readme\n")
            .write("crates/a/src/untracked.rs", "pub fn a_new() {}\n")
            .write("crates/a/foo.generated.rs", "pub fn a_gen() {}\n")
            .write("crates/a/.gitignore", "sub_ignored/\n")
            .write("crates/a/sub_ignored/nope.rs", "pub fn sub_nope() {}\n")
            .write("crates/a/target/out.rs", "pub fn a_target() {}\n");

        assert_eq!(
            repo_source_files(repo.root()),
            vec![
                "crates/a/src/lib.rs",
                "crates/a/src/untracked.rs",
                "crates/a2/src/lib.rs",
                "crates/b/src/lib.rs",
                "ignored/force_tracked.rs",
                "new_dir/nested.rs",
                "src/tracked.rs",
                "src/unborn.rs",
            ]
        );

        // Subdirectory invocation scopes cleanly to `crates/a`, excluding `crates/a2` and `crates/b`,
        // while honoring both root `.gitignore` (`*.generated.rs`) and subdir `.gitignore`.
        assert_eq!(
            repo_source_files(&repo.path("crates/a")),
            vec!["src/lib.rs", "src/untracked.rs"]
        );

        // Subdirectory nested under a parent component named `vendor/` still lists its own files
        // because `EXCLUDED_DIRS` applies to repo_root-relative paths.
        assert_eq!(
            repo_source_files(&repo.path("vendor/myproj")),
            vec!["src/lib.rs"]
        );
    }

    #[test]
    fn repo_source_files_supports_linked_worktree_and_walkdir_fallback() {
        let mut main = TestRepo::new();
        main.write(".gitignore", "ignored/\n")
            .write("sub/tracked.rs", "pub fn wt_tracked() {}\n");
        let commit_id = main.commit("initial");
        main.write(".git/info/exclude", "common_excluded.rs\n");

        // Wire a linked worktree referencing `main/.git/worktrees/wt1`.
        let wt = TestRepo::non_git();
        let wt_gitdir = main.path(".git/worktrees/wt1");
        fs::create_dir_all(&wt_gitdir).unwrap();
        fs::write(wt_gitdir.join("commondir"), "../..\n").unwrap();
        fs::write(
            wt_gitdir.join("gitdir"),
            format!("{}\n", wt.path(".git").display()),
        )
        .unwrap();
        fs::write(wt_gitdir.join("HEAD"), format!("{commit_id}\n")).unwrap();
        fs::copy(main.path(".git/index"), wt_gitdir.join("index")).unwrap();
        wt.write(".git", &format!("gitdir: {}\n", wt_gitdir.display()))
            .write(".gitignore", "ignored/\n")
            .write("sub/tracked.rs", "pub fn wt_tracked() {}\n")
            .write("sub/extra.rs", "pub fn wt_extra() {}\n")
            .write("ignored/nope.rs", "pub fn nope() {}\n")
            .write("common_excluded.rs", "pub fn common_excluded() {}\n");

        assert_eq!(
            repo_source_files(wt.root()),
            vec!["sub/extra.rs", "sub/tracked.rs"]
        );
        assert_eq!(
            repo_source_files(&wt.path("sub")),
            vec!["extra.rs", "tracked.rs"]
        );

        // Non-Git directory uses WalkDir fallback.
        let plain = TestRepo::non_git();
        plain
            .write("src/a.rs", "pub fn a() {}\n")
            .write("target/b.rs", "pub fn b() {}\n")
            .write("node_modules/c.ts", "export const c = 1;\n")
            .write("notes.txt", "hello\n");
        assert_eq!(repo_source_files(plain.root()), vec!["src/a.rs"]);
    }

    #[test]
    fn symbols_touching_lines_excludes_imports_and_matches_intersecting_spans() {
        let syms = crate::langs::extract_symbols(
            Path::new("src/a.rs"),
            "use crate::b;\npub fn alpha() {}\npub fn beta() {}\n",
        );
        let touched = symbols_touching_lines(&syms, &BTreeSet::from([2]));
        assert!(touched.iter().any(|s| s.name == "alpha"));
        assert!(
            !touched
                .iter()
                .any(|s| s.kind() == crate::model::SymbolKind::Import)
        );
    }

    #[cfg(unix)]
    #[test]
    fn repo_source_files_excludes_tracked_and_untracked_symlinks() {
        use std::os::unix::fs::symlink;

        use gix::objs::tree::EntryKind;

        let outside = TestRepo::non_git();
        outside
            .write("secret.rs", "pub fn secret() {}\n")
            .write("dir/nested_secret.rs", "pub fn nested() {}\n");
        let outside_rs = outside.path("secret.rs");
        let outside_dir = outside.path("dir");

        let repo = TestRepo::new();
        repo.write("src/real.rs", "pub fn real() {}\n");

        // Commit + index containing regular files and tracked `EntryKind::Link` entries.
        let gix_repo = gix::open(repo.root()).unwrap();
        let mut editor = gix_repo.empty_tree().edit().unwrap();
        for (path, kind, content) in [
            ("src/real.rs", EntryKind::Blob, &b"pub fn real() {}\n"[..]),
            (
                "src/replaced_with_link.rs",
                EntryKind::Blob,
                b"pub fn orig() {}\n",
            ),
            ("src/tracked_link_in.rs", EntryKind::Link, b"real.rs"),
            (
                "src/tracked_link_out.rs",
                EntryKind::Link,
                outside_rs.to_str().unwrap().as_bytes(),
            ),
        ] {
            let blob = gix_repo.write_blob(content).unwrap().detach();
            editor.upsert(path, kind, blob).unwrap();
        }
        let tree_id = editor.write().unwrap().detach();
        let sig = gix::actor::SignatureRef {
            name: "test".into(),
            email: "test@example.com".into(),
            time: "1700000000 +0000",
        };
        gix_repo
            .commit_as(
                sig,
                sig,
                "HEAD",
                "initial",
                tree_id,
                std::iter::empty::<gix::ObjectId>(),
            )
            .unwrap();
        let mut idx = gix_repo.index_from_tree(&tree_id).unwrap();
        idx.write(gix::index::write::Options::default(), Default::default())
            .unwrap();

        // Materialize symlinks on disk (tracked + replaced + untracked).
        symlink("real.rs", repo.path("src/tracked_link_in.rs")).unwrap();
        symlink(&outside_rs, repo.path("src/tracked_link_out.rs")).unwrap();
        symlink(&outside_rs, repo.path("src/replaced_with_link.rs")).unwrap();
        symlink("real.rs", repo.path("src/untracked_link_in.rs")).unwrap();
        symlink(&outside_rs, repo.path("src/untracked_link_out.rs")).unwrap();
        symlink(&outside_dir, repo.path("src/untracked_link_dir")).unwrap();

        // Also add a normal untracked regular file to confirm untracked collection still works.
        repo.write("src/untracked_real.rs", "pub fn untracked() {}\n");

        assert_eq!(
            repo_source_files(repo.root()),
            vec!["src/real.rs", "src/untracked_real.rs"]
        );
    }
}
