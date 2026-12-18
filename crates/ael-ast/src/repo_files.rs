//! Repository inventory includes assets and ignored files absent from the production index.

use std::collections::BTreeSet;
use std::path::Path;

use crate::core::Registry;
use crate::model::LanguageId;
use crate::paths::{CompiledGlobSet, normalize_repo_path};
use crate::{DirSource, SourceSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepoFileKind {
    Source(LanguageId),
    Test(LanguageId),
    Other,
}

/// Classify a repository-relative path against `registry` without touching the filesystem.
pub fn classify_repo_path_in(registry: &'static Registry, file: &str) -> RepoFileKind {
    let path = Path::new(file);
    let Some(meta) = registry.language_for_path(path) else {
        return RepoFileKind::Other;
    };
    if meta.is_test_path(path) {
        RepoFileKind::Test(meta.id)
    } else {
        RepoFileKind::Source(meta.id)
    }
}

/// Every in-scope repository file, sorted by normalized path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoFiles {
    files: BTreeSet<String>,
}

impl RepoFiles {
    pub fn from_paths(paths: impl IntoIterator<Item = String>) -> Self {
        let files = paths
            .into_iter()
            .map(|path| normalize_repo_path(&path).into_owned())
            .collect();
        Self { files }
    }

    pub fn contains(&self, path: &str) -> bool {
        self.files.contains(normalize_repo_path(path).as_ref())
    }

    pub fn any_match(&self, pattern: &str) -> bool {
        let matcher = CompiledGlobSet::compile(&[pattern.to_owned()]);
        self.files.iter().any(|file| matcher.is_match(file))
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> + '_ {
        self.files.iter().map(String::as_str)
    }

    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.files
            .range(prefix.to_owned()..)
            .map(String::as_str)
            .take_while(move |path| path.starts_with(prefix))
    }
}

/// Enumerate in-scope regular files without consulting version control.
pub fn repo_files_in(repo_root: &Path, registry: &'static Registry) -> RepoFiles {
    DirSource::with_registry(repo_root, registry)
        .repo_files()
        .unwrap_or_default()
}
