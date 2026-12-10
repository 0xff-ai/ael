//! Auto-detected ignore globs for vendored, fixture, generated, and tool-config paths.

use std::collections::BTreeSet;
use std::path::Path;

use ael_ast::paths::escape_glob_path;
use ael_ast::{LanguageId, repo_source_files};
use ael_kcl::{InitReport, init_workspace_with_ignores};
use ael_model::PackId;
use anyhow::Result;

use crate::drift::effective_ignore_filter;

/// Directories `ael init` adds to `[ael] ignore` when they exist in the repository.
pub(crate) const AUTO_IGNORE_DIRS: &[&str] = &[
    "deps",
    "fixtures",
    "gen",
    "generated",
    "testdata",
    "third_party",
];

fn directory_ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| path.rsplit_once('/').map(|(dir, _)| dir)).skip(1)
}

/// Suggest an `[ael] ignore` glob for a repository-relative source path when it lives under a
/// fixture/generated/vendored directory or is a TypeScript declaration or tool config file.
#[must_use]
pub(crate) fn suggested_ignore_for_path(file: &str) -> Option<String> {
    if let Some(directory) = directory_ancestors(file)
        .filter(|dir| AUTO_IGNORE_DIRS.contains(&dir.rsplit('/').next().unwrap()))
        .last()
    {
        return Some(format!("{}/**", escape_glob_path(directory)));
    }
    let filename = file.rsplit('/').next().unwrap();
    let is_tool_config = filename.rsplit_once('.').is_some_and(|(stem, ext)| {
        matches!(
            stem,
            "vite.config" | "vitest.config" | "eslint.config" | ".eslintrc"
        ) && LanguageId::TypeScript.extensions().contains(&ext)
    });
    (filename.ends_with(".d.ts") || is_tool_config).then(|| escape_glob_path(file))
}

/// Collect `extra_ignores` merged with auto-detected fixture/generated/vendored directories,
/// TypeScript `.d.ts` files, and Vite/Vitest/ESLint config files found under `repo_root`.
#[must_use]
pub fn collect_auto_ignores(repo_root: &Path, extra_ignores: &[String]) -> Vec<String> {
    let mut manifest_ignores: BTreeSet<String> = extra_ignores
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for dir in AUTO_IGNORE_DIRS {
        if repo_root.join(dir).is_dir() {
            manifest_ignores.insert(format!("{dir}/**"));
        }
    }
    let initial_filter =
        effective_ignore_filter(&manifest_ignores.iter().cloned().collect::<Vec<_>>());
    manifest_ignores.extend(
        repo_source_files(repo_root)
            .into_iter()
            .filter(|file| !initial_filter.is_ignored(file))
            .filter_map(|file| suggested_ignore_for_path(&file)),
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
    let manifest_ignores = collect_auto_ignores(repo_root, extra_ignores);
    init_workspace_with_ignores(repo_root, name, packs, &manifest_ignores)
}
