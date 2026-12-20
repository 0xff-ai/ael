//! Repository inventory includes assets and ignored files absent from the production index.

use std::collections::BTreeSet;

use crate::model::LanguageId;
use crate::paths::{CompiledGlobSet, normalize_repo_path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepoFileKind {
    Source(LanguageId),
    Test(LanguageId),
    Irrelevant(LanguageId),
    Other,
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
