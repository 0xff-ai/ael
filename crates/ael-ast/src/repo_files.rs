//! The one enumeration of repository files.
//!
//! [`RepoFiles`] lists every in-scope repository file (including assets without a language
//! adapter). [`crate::SymbolIndex::parsed_files`] lists only parsed source files.

use std::collections::BTreeSet;
use std::path::Path;

use crate::git::repo_scope_files;
use crate::model::LanguageId;
use crate::paths::{CompiledGlobSet, normalize_repo_path};
use crate::query::path_is_test_or_bench;

/// How a repository file is classified from its path alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepoFileKind {
    Source(LanguageId),
    Test(LanguageId),
    Other,
}

/// Classify a repository-relative path without touching the filesystem.
#[must_use]
pub fn classify_repo_path(path: &str) -> RepoFileKind {
    let path = Path::new(path);
    let Some(language) = LanguageId::from_path(path) else {
        return RepoFileKind::Other;
    };
    let names_test_stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| {
            stem.ends_with(".test")
                || stem.ends_with(".spec")
                || (language == LanguageId::Solidity && stem.ends_with(".t"))
        });
    if path_is_test_or_bench(path) || names_test_stem {
        RepoFileKind::Test(language)
    } else {
        RepoFileKind::Source(language)
    }
}

/// Every in-scope repository file, sorted by normalized path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoFiles {
    files: BTreeSet<String>,
}

impl RepoFiles {
    /// Build the set from repository-relative paths, normalizing each once.
    #[must_use]
    pub fn from_paths(paths: impl IntoIterator<Item = String>) -> Self {
        let files = paths
            .into_iter()
            .map(|path| normalize_repo_path(&path).into_owned())
            .collect();
        Self { files }
    }

    /// True iff normalized repository-relative `path` is a repository file.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        self.files.contains(normalize_repo_path(path).as_ref())
    }

    /// True iff any repository file matches `pattern` (compiled once).
    #[must_use]
    pub fn any_match(&self, pattern: &str) -> bool {
        let matcher = CompiledGlobSet::compile(&[pattern.to_owned()]);
        self.files.iter().any(|file| matcher.is_match(file))
    }

    /// All repository-relative paths in path order.
    pub fn paths(&self) -> impl Iterator<Item = &str> + '_ {
        self.files.iter().map(String::as_str)
    }

    /// Repository-relative paths beginning with `prefix` (`""` matches every file).
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.files
            .range(prefix.to_owned()..)
            .map(String::as_str)
            .take_while(move |path| path.starts_with(prefix))
    }

    /// Repository files that have a built-in language adapter (`Source` or `Test`).
    pub fn language_paths(&self) -> impl Iterator<Item = &str> + '_ {
        self.files
            .iter()
            .map(String::as_str)
            .filter(|path| LanguageId::from_path(Path::new(path)).is_some())
    }
}

/// Enumerate every in-scope repository file under `repo_root` (tracked and untracked
/// non-ignored, outside `EXCLUDED_DIRS`, symlinks and submodules omitted).
#[must_use]
pub fn repo_files(repo_root: &Path) -> RepoFiles {
    RepoFiles::from_paths(repo_scope_files(repo_root))
}
