//! Repository paths and declared ownership, independent of host path conventions.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use nutype::nutype;
use typed_path::Utf8UnixPath;

use crate::EntityKey;

/// A lossless repository-relative path with Unix separators.
#[nutype(
    validate(with = validate_path, error = InvalidRepoPath),
    derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Display, AsRef, FromStr, Serialize, Deserialize)
)]
pub struct RepoRelPath(String);

#[derive(Debug, thiserror::Error)]
#[error("expected a normalized repository-relative path")]
pub struct InvalidRepoPath;

fn validate_path(raw: &str) -> Result<(), InvalidRepoPath> {
    // Unix components alone would silently collapse repeated separators and dots.
    if !Utf8UnixPath::new(raw).is_valid()
        || raw.contains('\\')
        || raw.split('/').any(|part| {
            matches!(part, "" | "." | "..")
                || matches!(part.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..])
        })
    {
        return Err(InvalidRepoPath);
    }
    Ok(())
}

impl RepoRelPath {
    /// Accept authored separators and leading `./`. Use `try_new` for filesystem identities.
    pub fn parse_normalized(raw: &str) -> Result<Self, InvalidRepoPath> {
        Self::try_new(raw.replace('\\', "/").trim_start_matches("./"))
    }

    /// The suffix must stay beneath this directory.
    pub fn join_checked(&self, suffix: &str) -> Result<Self, InvalidRepoPath> {
        let path = Utf8UnixPath::new(self.as_ref())
            .join_checked(suffix)
            .map_err(|_| InvalidRepoPath)?;
        Self::try_new(path.into_string())
    }
}

// Only ownership matching treats a leading slash as repository-relative.
fn ownership_path(raw: &str) -> Cow<'_, str> {
    fn trim(mut path: &str) -> &str {
        while let Some(rest) = path.strip_prefix("./").or_else(|| path.strip_prefix('/')) {
            path = rest;
        }
        path
    }

    if raw.contains('\\') {
        Cow::Owned(trim(&raw.replace('\\', "/")).to_owned())
    } else {
        Cow::Borrowed(trim(raw))
    }
}

/// One compiled ownership pattern retaining the authored spelling for edit contracts.
#[derive(Debug, Clone)]
pub struct OwnerGlob {
    pattern: String,
    specificity: usize,
    normalized: String,
    matcher: GlobSet,
}

impl OwnerGlob {
    /// Compile one ownership glob, returning a diagnostic-ready error on malformed syntax.
    pub(crate) fn compile(pattern: &str) -> Result<Self, globset::Error> {
        let trimmed = ownership_path(pattern);
        let literal_prefix = trimmed.find(['*', '?', '[', '{']).unwrap_or(trimmed.len());
        let glob = GlobBuilder::new(&trimmed)
            .literal_separator(true)
            .case_insensitive(false)
            .build()?;
        Ok(Self {
            pattern: pattern.to_owned(),
            specificity: literal_prefix * 1024 + trimmed.len(),
            normalized: trimmed.into_owned(),
            matcher: GlobSetBuilder::new().add(glob).build()?,
        })
    }

    /// Authored glob spelling.
    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    /// Specificity score (`literal_prefix * 1024 + length`).
    #[must_use]
    pub const fn specificity(&self) -> usize {
        self.specificity
    }

    /// Whether this pattern matches a repository-relative path.
    #[must_use]
    pub fn is_match(&self, file: &str) -> bool {
        let file = ownership_path(file);
        self.normalized == file.as_ref() || self.matcher.is_match(file.as_ref())
    }
}

/// Each component contributes its most specific match, in entity key order.
#[derive(Debug, Clone, Default)]
pub struct OwnerGlobSet {
    components: BTreeMap<EntityKey, Vec<OwnerGlob>>,
}

impl OwnerGlobSet {
    pub(crate) fn insert(&mut self, key: EntityKey, glob: OwnerGlob) {
        self.components.entry(key).or_default().push(glob);
    }

    fn best_in<'a>(globs: &'a [OwnerGlob], file: &str) -> Option<&'a OwnerGlob> {
        globs
            .iter()
            .filter(|glob| glob.normalized == file || glob.matcher.is_match(file))
            .max_by_key(|glob| glob.specificity)
    }

    fn best_matches(&self, file: &str) -> BTreeMap<&EntityKey, &OwnerGlob> {
        let file = ownership_path(file);
        self.components
            .iter()
            .filter_map(|(key, globs)| Some((key, Self::best_in(globs, file.as_ref())?)))
            .collect()
    }

    /// Equal scores select the lexicographically last pattern (matching `owned_globs` order).
    #[must_use]
    pub fn matches(&self, file: &str) -> BTreeMap<&EntityKey, &str> {
        self.best_matches(file)
            .into_iter()
            .map(|(key, glob)| (key, glob.pattern()))
            .collect()
    }

    /// Most-specific matching component owners for `file`, matching native primary glob ownership.
    #[must_use]
    pub fn primary_matches(&self, file: &str) -> BTreeSet<&EntityKey> {
        let matched = self.best_matches(file);
        let nearest = matched.values().map(|glob| glob.specificity).max();
        matched
            .into_iter()
            .filter(|(_, glob)| Some(glob.specificity) == nearest)
            .map(|(key, _)| key)
            .collect()
    }

    /// Each matching component with its most-specific matching glob score.
    #[must_use]
    pub fn matching_specificity(&self, file: &str) -> BTreeMap<&EntityKey, usize> {
        self.best_matches(file)
            .into_iter()
            .map(|(key, glob)| (key, glob.specificity))
            .collect()
    }

    /// Most-specific matching compiled glob for one component, if any.
    #[must_use]
    pub fn matching_glob(&self, key: &EntityKey, file: &str) -> Option<&OwnerGlob> {
        let file = ownership_path(file);
        Self::best_in(self.components.get(key)?, file.as_ref())
    }

    /// Most-specific matching pattern for one component, if any.
    #[must_use]
    pub fn matching_pattern(&self, key: &EntityKey, file: &str) -> Option<&str> {
        self.matching_glob(key, file).map(OwnerGlob::pattern)
    }

    /// Find the pre-compiled ownership glob for `(key, pattern)`, if present.
    #[must_use]
    pub fn find_glob(&self, key: &EntityKey, pattern: &str) -> Option<&OwnerGlob> {
        self.components
            .get(key)?
            .iter()
            .find(|glob| glob.pattern() == pattern)
    }

    /// Every compiled component glob in deterministic entity and sorted pattern order.
    pub fn globs(&self) -> impl Iterator<Item = (&EntityKey, &OwnerGlob)> {
        self.components
            .iter()
            .flat_map(|(key, globs)| globs.iter().map(move |glob| (key, glob)))
    }
}
