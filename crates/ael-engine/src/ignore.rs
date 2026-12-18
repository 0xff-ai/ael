//! Auto-detected ignore globs for vendored, fixture, generated, and tool-config paths.

use std::collections::BTreeSet;
use std::path::Path;

use ael_ast::paths::escape_glob_path;
use ael_ast::{DirSource, EffectiveConventions, IgnoreFilter, RepoPath, SourceSet, SymbolIndex};
use ael_kcl::{InitReport, init_workspace};
use ael_model::PackId;
use anyhow::Result;

/// Directories `ael init` adds to `[ael] ignore` when they exist in the repository.
pub(crate) const AUTO_IGNORE_DIRS: &[&str] = ael_ast::GLOBAL_AUTO_IGNORE_DIRS;

fn directory_ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| path.rsplit_once('/').map(|(dir, _)| dir)).skip(1)
}

/// Suggest an `[ael] ignore` glob for a repository-relative source path when it lives under a
/// fixture/generated/vendored directory or matches an adapter auto-ignore rule.
#[must_use]
pub(crate) fn suggested_ignore_for_path(
    file: &str,
    rules: &EffectiveConventions,
) -> Option<String> {
    if let Some(directory) = directory_ancestors(file)
        .filter(|dir| rules.is_auto_ignore_dir(dir))
        .last()
    {
        return Some(format!("{}/**", escape_glob_path(directory)));
    }
    rules
        .is_auto_ignored_file(file)
        .then(|| escape_glob_path(file))
}

/// Combine explicit ignores with directories and source files suggested by this checkout.
pub fn collect_auto_ignores(repo_root: &Path, extra_ignores: &[String]) -> Result<Vec<String>> {
    discover(repo_root, extra_ignores).map(|(ignores, _)| ignores)
}

fn discover(repo_root: &Path, extra_ignores: &[String]) -> Result<(Vec<String>, SymbolIndex)> {
    let config = crate::session::discovery_config(repo_root)?;
    let source = crate::GitRepo::new(repo_root).worktree_source()?;
    let (index, files) = SymbolIndex::manifests_from_source(&source, &config)?;
    let sources = files.paths().filter(|file| index.is_enabled_source(file));
    let ignores = collect_with_conventions(repo_root, sources, index.conventions(), extra_ignores);
    Ok((ignores, index))
}

fn collect_with_conventions<'a>(
    repo_root: &Path,
    sources: impl Iterator<Item = &'a str>,
    rules: &EffectiveConventions,
    extra_ignores: &[String],
) -> Vec<String> {
    let mut manifest_ignores: BTreeSet<String> = extra_ignores
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let source = DirSource::new(repo_root);
    for dir in rules.auto_ignore_dirs() {
        if !dir.is_empty()
            && Path::new(dir)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            && RepoPath::parse(dir).is_ok_and(|path| source.dir_exists(&path).unwrap_or(false))
        {
            manifest_ignores.insert(format!("{}/**", escape_glob_path(dir)));
        }
    }
    let initial_filter =
        rules.effective_ignore_filter(&manifest_ignores.iter().cloned().collect::<Vec<_>>());
    manifest_ignores.extend(
        sources
            .filter(|file| !initial_filter.is_ignored(file))
            .filter_map(|file| suggested_ignore_for_path(file, rules)),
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

/// True when `path` should be treated as a co-changed test partner: it is a genuine test path
/// and is NOT excluded by the user's `[ael] ignore` patterns.
#[must_use]
pub(crate) fn is_cochanged_test_candidate(
    path: &str,
    custom_ignore: &IgnoreFilter,
    rules: &EffectiveConventions,
) -> bool {
    rules.is_test_partner(path)
        && !rules.is_manifest_ignored(path)
        && !custom_ignore.is_ignored(path)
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
            files.paths().filter(|path| {
                is_cochanged_test_candidate(path, custom_ignore, index.conventions())
            }),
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
