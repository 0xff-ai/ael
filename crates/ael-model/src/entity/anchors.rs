//! Typed source-code and verification anchors inside `impl.Bind`.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::vocab::VerifierKind;
use crate::diagnostics::SourceLoc;

/// Repository-relative ownership glob pattern (`impl.Glob("src/storage/**")`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(deny_unknown_fields))]
pub struct GlobRef {
    pub pattern: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

impl fmt::Display for GlobRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.pattern)
    }
}

impl GlobRef {
    /// Construct a repository ownership glob reference.
    #[must_use]
    pub fn new(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            purpose: None,
        }
    }
}

/// Reference to an AST symbol by its name, or by a longer `::`-aligned suffix of its qualified
/// name when the short one is ambiguous (`impl.Symbol("append")`, `impl.Symbol("wal::append")`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(deny_unknown_fields))]
pub struct SymbolRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

impl SymbolRef {
    /// Construct a symbol reference.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            purpose: None,
        }
    }

    /// Whether this name is a `::`-aligned suffix of `canonical`, reading `.` as a separator
    /// alias for `::` while preserving literal dots inside canonical segments (such as
    /// `user.service::createUser` or `MapView.live.test::renders`).
    ///
    /// For names recorded without their source, such as pin keys. It knows neither which
    /// languages accept `.` nor package aliases (`gin.Context`), so an alias never matches.
    #[must_use]
    pub fn matches_canonical(&self, canonical: &str) -> bool {
        std::iter::successors(Some(canonical), |rest| {
            rest.split_once("::").map(|(_, tail)| tail)
        })
        .any(|suffix| suffix == self.name || eq_with_dot_alias(suffix, &self.name))
    }
}

/// Match `candidate` against `canonical`, allowing `.` in `candidate` to match `::` in
/// `canonical` without turning literal `.` inside a canonical segment into `::`.
fn eq_with_dot_alias(canonical: &str, candidate: &str) -> bool {
    let mut parts = canonical.split("::");
    let Some(rest) = candidate.strip_prefix(parts.next().unwrap()) else {
        return false;
    };
    parts.try_fold(rest, |rest, part| {
        rest.strip_prefix("::")
            .or_else(|| rest.strip_prefix('.'))?
            .strip_prefix(part)
    }) == Some("")
}

impl fmt::Display for SymbolRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// Reference to an exact repository-relative file (`impl.File("migrations/001.sql")`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(deny_unknown_fields))]
pub struct FileRef {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

impl fmt::Display for FileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path)
    }
}

impl FileRef {
    /// Construct a file reference.
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            purpose: None,
        }
    }
}

/// Reference to an external package, crate, or module specifier
/// (`impl.Package("@tanstack/react-query")`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(deny_unknown_fields))]
pub struct PackageRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

impl fmt::Display for PackageRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

impl PackageRef {
    /// Construct an external package reference.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            purpose: None,
        }
    }
}

/// Typed verification anchor inside `impl.Bind.verifiers`
/// (`impl.Symbol(...) | impl.File(...)`).
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, derive_more::Display,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum SourceAnchor {
    #[display("symbol:{_0}")]
    Symbol(SymbolRef),
    #[display("file:{_0}")]
    File(FileRef),
}

impl SourceAnchor {
    /// Optional structured purpose attached to this anchor.
    #[must_use]
    pub fn purpose(&self) -> Option<&str> {
        match self {
            Self::Symbol(sym) => sym.purpose.as_deref(),
            Self::File(file) => file.purpose.as_deref(),
        }
    }

    /// Repository-relative file path referenced by this anchor, if any.
    #[must_use]
    pub fn file_path(&self) -> Option<&str> {
        match self {
            Self::File(file) => Some(&file.path),
            Self::Symbol(_) => None,
        }
    }

    /// Canonical [`VerifierKind`] for this anchor.
    #[must_use]
    pub const fn kind(&self) -> VerifierKind {
        match self {
            Self::Symbol(_) => VerifierKind::Symbol,
            Self::File(_) => VerifierKind::File,
        }
    }

    /// Declared target without a kind prefix.
    #[must_use]
    pub fn display_target(&self) -> String {
        match self {
            Self::Symbol(s) => s.to_string(),
            Self::File(f) => f.to_string(),
        }
    }

    /// Convert into a normalized [`VerifierAnchor`] summary descriptor.
    #[must_use]
    pub(super) fn to_verifier_anchor(&self) -> VerifierAnchor {
        VerifierAnchor {
            kind: self.kind(),
            target: self.display_target(),
        }
    }
}

/// Typed implementation entry inside `impl.Bind.code`
/// (`impl.Symbol(...) | impl.File(...) | impl.Glob(...) | impl.Package(...)`).
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, derive_more::Display,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CodeRef {
    #[display("symbol:{_0}")]
    Symbol(SymbolRef),
    #[display("file:{_0}")]
    File(FileRef),
    #[display("glob:{_0}")]
    Glob(GlobRef),
    #[display("package:{_0}")]
    Package(PackageRef),
}

impl CodeRef {
    /// Optional structured purpose attached to this code entry.
    #[must_use]
    pub fn purpose(&self) -> Option<&str> {
        match self {
            Self::Symbol(sym) => sym.purpose.as_deref(),
            Self::File(file) => file.purpose.as_deref(),
            Self::Glob(glob) => glob.purpose.as_deref(),
            Self::Package(package) => package.purpose.as_deref(),
        }
    }

    /// Repository-relative file path referenced by this entry, if any.
    #[must_use]
    pub fn file_path(&self) -> Option<&str> {
        match self {
            Self::File(file) => Some(&file.path),
            Self::Symbol(_) | Self::Glob(_) | Self::Package(_) => None,
        }
    }
}

/// Typed verification target inside `impl.Bind.verifiers`
/// (`impl.Symbol(...) | impl.File(...)`).
pub type VerifierRef = SourceAnchor;

/// Authored lines of the anchors in one `impl.Bind`, for diagnostics.
///
/// Provenance only: comparisons, pins and reports do not read it. An anchor that is not written as
/// a string literal, such as one built in a comprehension, has no entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorLocs {
    /// Keyed by the display form of the [`CodeRef`], such as `symbol:wal::append`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    code: BTreeMap<String, SourceLoc>,
    /// Keyed by the display form of the [`VerifierRef`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    verifiers: BTreeMap<String, SourceLoc>,
}

impl AnchorLocs {
    /// Record the line of a `code` entry. The first line wins if the entry is repeated.
    pub fn insert_code(&mut self, anchor: &CodeRef, loc: SourceLoc) {
        self.code.entry(anchor.to_string()).or_insert(loc);
    }

    /// Record the line of a `verifiers` entry. The first line wins if the entry is repeated.
    pub fn insert_verifier(&mut self, anchor: &VerifierRef, loc: SourceLoc) {
        self.verifiers.entry(anchor.to_string()).or_insert(loc);
    }

    #[must_use]
    pub fn code(&self, anchor: &CodeRef) -> Option<&SourceLoc> {
        self.code.get(&anchor.to_string())
    }

    #[must_use]
    pub fn verifier(&self, anchor: &VerifierRef) -> Option<&SourceLoc> {
        self.verifiers.get(&anchor.to_string())
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.code.is_empty() && self.verifiers.is_empty()
    }

    /// Every recorded location, for path rewriting.
    pub fn locs_mut(&mut self) -> impl Iterator<Item = &mut SourceLoc> {
        self.code.values_mut().chain(self.verifiers.values_mut())
    }
}

/// Normalized summary record of a single verifier attached via `impl.Bind`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VerifierAnchor {
    pub kind: VerifierKind,
    pub target: String,
}

#[cfg(test)]
mod tests {
    use super::SymbolRef;

    #[test]
    fn matches_canonical_preserves_dotted_segments_and_supports_dot_separators() {
        let svc = "src::user.service::createUser";
        let view = "ui::src::review::MapView.live.test::renders";
        for (sym, canonical, expected) in [
            ("user.service::createUser", svc, true),
            ("user.service.createUser", svc, true),
            ("MapView.live.test::renders", view, true),
            ("MapView.live.test.renders", view, true),
            ("foo.bar", "a::foo::bar", true),
            ("a::foo.bar", "a::foo::bar", true),
            ("myuser.service::createUser", svc, false),
            ("service::createUser", svc, false),
            ("user::service::createUser", svc, false),
        ] {
            assert_eq!(
                SymbolRef::new(sym).matches_canonical(canonical),
                expected,
                "{sym} vs {canonical}"
            );
        }
    }
}
