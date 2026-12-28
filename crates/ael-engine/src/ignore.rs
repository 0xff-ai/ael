//! Auto-detected ignore globs for vendored, fixture, generated, and tool-config paths.

use std::collections::BTreeSet;
use std::path::Path;

use ael_ast::paths::{enclosing_dirs, escape_glob_path};
use ael_ast::{DirSource, IgnoreFilter, RepoPath, SourceSet, SymbolIndex};
use ael_kcl::{InitReport, init_workspace};
use ael_model::PackId;
use anyhow::Result;

/// Onboarding directory hints suggested as explicit `[ael] ignore` entries by `ael init` / `ael scan`.
pub const AUTO_IGNORE_DIRS: &[&str] = &[
    "deps",
    "fixtures",
    "gen",
    "generated",
    "testdata",
    "third_party",
];

fn is_auto_ignore_dir(dir: &str) -> bool {
    AUTO_IGNORE_DIRS.contains(&dir.rsplit('/').next().unwrap_or(dir))
}

/// Suggest an `[ael] ignore` glob for a repository-relative source path when it lives under a
/// fixture/generated/vendored directory or matches a language pack's `suggested_ignore` hook.
#[must_use]
pub(crate) fn suggested_ignore_for_path(file: &str, index: &SymbolIndex) -> Option<String> {
    if let Some(directory) =
        enclosing_dirs(file).rfind(|dir| !dir.is_empty() && is_auto_ignore_dir(dir))
    {
        return Some(format!("{}/**", escape_glob_path(directory)));
    }
    index.suggested_ignore(file)
}

/// Combine explicit ignores with directories and source files suggested by this checkout.
#[cfg(any(test, feature = "test-support"))]
pub fn collect_auto_ignores(repo_root: &Path, extra_ignores: &[String]) -> Result<Vec<String>> {
    discover(repo_root, extra_ignores).map(|(ignores, _)| ignores)
}

fn discover(repo_root: &Path, extra_ignores: &[String]) -> Result<(Vec<String>, SymbolIndex)> {
    let config = crate::session::discovery_config(repo_root)?;
    let source = crate::GitRepo::new(repo_root).worktree_source()?;
    let (index, files) =
        SymbolIndex::manifests_from_source(&source, &config, ael_langs::builtins())?;
    let sources = files.paths().filter(|file| index.is_enabled_source(file));
    let ignores = collect_with_index(repo_root, sources, &index, extra_ignores);
    Ok((ignores, index))
}

fn collect_with_index<'a>(
    repo_root: &Path,
    sources: impl Iterator<Item = &'a str>,
    index: &SymbolIndex,
    extra_ignores: &[String],
) -> Vec<String> {
    let mut manifest_ignores: BTreeSet<String> = extra_ignores
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let source = DirSource::new(repo_root);
    for dir in AUTO_IGNORE_DIRS {
        if RepoPath::parse(dir).is_ok_and(|path| source.dir_exists(&path).unwrap_or(false)) {
            manifest_ignores.insert(format!("{}/**", escape_glob_path(dir)));
        }
    }
    let initial_filter = IgnoreFilter::new(manifest_ignores.iter().cloned());
    manifest_ignores.extend(
        sources
            .filter(|file| !initial_filter.is_ignored(file) && !index.is_test_file(file))
            .filter_map(|file| suggested_ignore_for_path(file, index)),
    );
    manifest_ignores.into_iter().collect()
}

/// Initialize `.ael/` (`kcl.mod`, `.gitignore`, `.gen/`) with auto-detected fixture/generated/vendored
/// ignores merged with `extra_ignores`.
///
/// # Errors
/// Returns an error if `.ael/kcl.mod` already exists or writing workspace files fails.
pub fn init_workspace_with_auto_ignores(
    repo_root: &Path,
    name: Option<&str>,
    packs: &[PackId],
    extra_ignores: &[String],
) -> Result<InitReport> {
    let (manifest_ignores, index) = discover(repo_root, extra_ignores)?;
    let inferred_name = name
        .map(str::to_owned)
        .or_else(|| index.project_name())
        .or_else(|| ael_langs::builtins().root_project_name(&DirSource::new(repo_root)));
    init_workspace(
        repo_root,
        inferred_name.as_deref(),
        packs,
        Some(&manifest_ignores),
    )
}

fn is_unadapted_test_path(path: &str) -> bool {
    path.ends_with(".tcl")
        || path.ends_with(".bats")
        || path.rsplit('/').skip(1).any(|dir| dir == "spec")
}

/// True when `path` should be treated as a co-changed test partner: it is a genuine test path
/// (or an unadapted non-source test suite such as `.tcl`, `.bats`, or `spec/`) and is NOT excluded
/// by the user's `[ael] ignore` patterns.
#[must_use]
pub(crate) fn is_cochanged_test_candidate(
    path: &str,
    custom_ignore: &IgnoreFilter,
    index: &SymbolIndex,
) -> bool {
    if custom_ignore.is_ignored(path) {
        return false;
    }
    let norm = ael_ast::normalize_repo_path(path);
    index.is_test_file(&norm) || (!index.is_enabled_source(&norm) && is_unadapted_test_path(&norm))
}

/// Collect the repo-relative file set passed to Git behavioral analysis: all indexed production
/// files plus genuine test files (both AST-indexed and non-indexed test suites like `.tcl`/`.bats`)
/// that are not excluded by user-configured `[ael] ignore` patterns.
pub(crate) fn collect_git_behavior_files(
    files: &ael_ast::RepoFiles,
    index: &SymbolIndex,
    custom_ignore: &IgnoreFilter,
) -> BTreeSet<String> {
    index
        .parsed_files()
        .chain(
            files
                .paths()
                .filter(|path| is_cochanged_test_candidate(path, custom_ignore, index)),
        )
        .map(str::to_owned)
        .collect()
}

#[test]
fn init_uses_root_project_priority_then_canonical_directory() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("ledger-core");
    fs::create_dir_all(root.join("sub")).unwrap();
    let init = |expected| {
        let report =
            init_workspace_with_auto_ignores(&root.join("sub/.."), None, &[], &[]).unwrap();
        assert_eq!(report.package_name, expected);
        fs::remove_dir_all(root.join(".ael")).unwrap();
    };
    init("ledger_core");
    for (file, source, expected) in [
        ("pyproject.toml", "[project]\nname='py'", "py"),
        ("Cargo.toml", "[workspace]", "py"),
        ("go.mod", "module example.org/kv/v2\n", "kv"),
        ("package.json", r#"{"name":"@scope/web"}"#, "web"),
        (
            "Cargo.toml",
            "[package]\nname='billing'\nversion='1.0.0'",
            "billing",
        ),
    ] {
        fs::write(root.join(file), source).unwrap();
        init(expected);
    }
}
