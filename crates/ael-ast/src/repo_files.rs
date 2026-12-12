//! The one enumeration of repository files, classified once.
//!
//! "Which files are in the repository" and "which files were parsed" are different questions.
//! [`RepoFiles`] answers the first for every file, including assets such as `.lean`, `.cu`,
//! `.yml` and `.sql` that have no language adapter. [`crate::SymbolIndex::parsed_files`] answers
//! the second. Ownership globs, directory ownership, and path resolution must use the former.

use std::collections::BTreeMap;
use std::path::Path;

use crate::git::repo_scope_files;
use crate::model::LanguageId;
use crate::paths::normalize_repo_path;
use crate::query::path_is_test_or_bench;

/// How a repository file is classified. Computed from the path alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepoFileKind {
    /// A file with a built-in language adapter whose path does not name a test or benchmark.
    Source(LanguageId),
    /// A file with a built-in language adapter whose path names a test, spec, or benchmark.
    Test(LanguageId),
    /// Any other file: assets, configuration, documentation, or a language without an adapter.
    Other,
}

impl RepoFileKind {
    /// The built-in language adapter for this file, if it has one.
    #[must_use]
    pub const fn language(self) -> Option<LanguageId> {
        match self {
            Self::Source(language) | Self::Test(language) => Some(language),
            Self::Other => None,
        }
    }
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
        .is_some_and(|stem| stem.ends_with(".test") || stem.ends_with(".spec"));
    if path_is_test_or_bench(path) || names_test_stem {
        RepoFileKind::Test(language)
    } else {
        RepoFileKind::Source(language)
    }
}

/// Every repository file, sorted by path, each with its [`RepoFileKind`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoFiles {
    files: BTreeMap<String, RepoFileKind>,
}

impl RepoFiles {
    /// Build the set from repository-relative paths, classifying each once.
    #[must_use]
    pub fn from_paths(paths: impl IntoIterator<Item = String>) -> Self {
        let mut set = Self::default();
        set.extend_paths(paths);
        set
    }

    /// Add repository-relative paths, normalizing separators and classifying each once.
    pub fn extend_paths(&mut self, paths: impl IntoIterator<Item = String>) {
        for path in paths {
            let norm = normalize_repo_path(&path).into_owned();
            let kind = classify_repo_path(&norm);
            self.files.entry(norm).or_insert(kind);
        }
    }

    /// Number of repository files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// True when no repository file is present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// True iff repository-relative `path` (normalized) is a repository file.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        self.files.contains_key(normalize_repo_path(path).as_ref())
    }

    /// The classification of repository-relative `path`, if it is a repository file.
    #[must_use]
    pub fn kind(&self, path: &str) -> Option<RepoFileKind> {
        self.files.get(normalize_repo_path(path).as_ref()).copied()
    }

    /// All repository files in path order, with their classification.
    pub fn iter(&self) -> impl Iterator<Item = (&str, RepoFileKind)> + '_ {
        self.files.iter().map(|(path, kind)| (path.as_str(), *kind))
    }

    /// All repository-relative paths in path order.
    pub fn paths(&self) -> impl Iterator<Item = &str> + '_ {
        self.files.keys().map(String::as_str)
    }

    /// Repository-relative paths beginning with `prefix` (`""` matches every file).
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.files
            .range(prefix.to_owned()..)
            .map(|(path, _)| path.as_str())
            .take_while(move |path| path.starts_with(prefix))
    }

    /// Repository files that have a built-in language adapter (`Source` or `Test`).
    pub fn language_paths(&self) -> impl Iterator<Item = &str> + '_ {
        self.iter()
            .filter(|(_, kind)| kind.language().is_some())
            .map(|(path, _)| path)
    }
}

/// Enumerate every repository file under `repo_root`: tracked files and untracked non-ignored
/// files, outside `EXCLUDED_DIRS`, with symlinks and submodules omitted. Assets without a
/// language adapter are included. Outside a Git working tree, this walks the directory.
#[must_use]
pub fn repo_files(repo_root: &Path) -> RepoFiles {
    RepoFiles::from_paths(repo_scope_files(repo_root))
}
