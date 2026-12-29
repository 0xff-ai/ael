//! Repository paths and declared ownership, independent of host path conventions.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use nutype::nutype;
use typed_path::Utf8UnixPath;

use crate::{CodeRef, Diagnostic, EntityKey, EntityKind, GlobRef, Graph, Rule};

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

/// One compiled pattern retaining the authored spelling for edit contracts.
pub struct OwnerGlob<'a> {
    pub pattern: &'a str,
    pub specificity: usize,
    normalized: Cow<'a, str>,
    matcher: GlobSet,
}

impl<'a> OwnerGlob<'a> {
    pub fn compile(pattern: &'a str) -> Result<Self, globset::Error> {
        let trimmed = ownership_path(pattern);
        let literal_prefix = trimmed.find(['*', '?', '[', '{']).unwrap_or(trimmed.len());
        let glob = GlobBuilder::new(&trimmed)
            .literal_separator(true)
            .case_insensitive(false)
            .build()?;
        Ok(Self {
            pattern,
            specificity: literal_prefix * 1024 + trimmed.len(),
            normalized: trimmed,
            matcher: GlobSetBuilder::new().add(glob).build()?,
        })
    }
}

/// Each component contributes its most specific match, in entity key order.
#[derive(Default)]
pub struct OwnerGlobSet<'a> {
    components: BTreeMap<&'a EntityKey, Vec<OwnerGlob<'a>>>,
    pub diagnostics: Vec<Diagnostic>,
}

impl<'a> OwnerGlobSet<'a> {
    /// Compile independently so a rejected pattern cannot erase other owners.
    #[must_use]
    pub fn compile(graph: &'a Graph) -> Self {
        let mut set = Self::default();
        for key in graph
            .entities
            .keys()
            .filter(|key| key.kind == EntityKind::Component)
        {
            for pattern in graph.owned_globs(key) {
                match OwnerGlob::compile(pattern) {
                    Ok(glob) => set.components.entry(key).or_default().push(glob),
                    Err(error) => set.diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecInvalidBind,
                            format!("Invalid ownership glob `{pattern}` for {key}: {error}"),
                        )
                        .with_entity(key.clone())
                        .with_loc(graph.code_loc(key, &CodeRef::Glob(GlobRef::new(pattern)))),
                    ),
                }
            }
        }
        set
    }

    fn best_matches(&self, file: &str) -> BTreeMap<&'a EntityKey, &OwnerGlob<'a>> {
        let file = ownership_path(file);
        self.components
            .iter()
            .filter_map(|(&key, globs)| {
                let best = globs
                    .iter()
                    .filter(|glob| glob.normalized == file || glob.matcher.is_match(file.as_ref()))
                    .max_by_key(|glob| glob.specificity)?;
                Some((key, best))
            })
            .collect()
    }

    /// Equal scores select the last declaration, as in the native contract.
    #[must_use]
    pub fn matches(&self, file: &str) -> BTreeMap<&'a EntityKey, &'a str> {
        self.best_matches(file)
            .into_iter()
            .map(|(key, glob)| (key, glob.pattern))
            .collect()
    }

    /// Most-specific matching component owners for `file`, matching native primary glob ownership.
    #[must_use]
    pub fn primary_matches(&self, file: &str) -> BTreeSet<&'a EntityKey> {
        let matched = self.best_matches(file);
        let nearest = matched.values().map(|glob| glob.specificity).max();
        matched
            .into_iter()
            .filter(|(_, glob)| Some(glob.specificity) == nearest)
            .map(|(key, _)| key)
            .collect()
    }
}
