//! Typed source-code and verification anchors inside `impl.Bind`.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::vocab::VerifierKind;

/// Repository-relative ownership glob pattern (`impl.glob("src/storage/**")`).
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

/// Reference to an AST symbol, optionally disambiguated by repository-relative file path
/// (`impl.symbol("wal::Wal::append")` or `impl.symbol("append", file = "src/wal.rs")`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(deny_unknown_fields))]
pub struct SymbolRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

impl SymbolRef {
    /// Construct an unscoped symbol reference.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            file: None,
            purpose: None,
        }
    }

    /// Construct a file-disambiguated symbol reference.
    #[must_use]
    pub fn in_file(name: impl Into<String>, file: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            file: Some(file.into()),
            purpose: None,
        }
    }
}

impl fmt::Display for SymbolRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{file}#{}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

/// Reference to an inline `@ael-label <tag>` source marker (`impl.label("wal-fsync")`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(deny_unknown_fields))]
pub struct LabelRef {
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

impl fmt::Display for LabelRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.tag)
    }
}

impl LabelRef {
    /// Construct a label reference.
    #[must_use]
    pub fn new(tag: impl Into<String>) -> Self {
        Self {
            tag: tag.into(),
            purpose: None,
        }
    }

    /// Borrow the label tag string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.tag
    }
}

/// Reference to an exact repository-relative file (`impl.file("migrations/001.sql")`).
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
/// (`impl.package("@tanstack/react-query")`).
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
/// (`impl.symbol(...) | impl.file(...) | impl.label(...)`).
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, derive_more::Display,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum SourceAnchor {
    #[display("symbol:{_0}")]
    Symbol(SymbolRef),
    #[display("label:{_0}")]
    Label(LabelRef),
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
            Self::Label(label) => label.purpose.as_deref(),
        }
    }

    /// Repository-relative file path referenced by this anchor, if any.
    #[must_use]
    pub fn file_path(&self) -> Option<&str> {
        match self {
            Self::File(file) => Some(&file.path),
            Self::Symbol(sym) => sym.file.as_deref(),
            Self::Label(_) => None,
        }
    }

    /// Canonical [`VerifierKind`] for this anchor.
    #[must_use]
    pub const fn kind(&self) -> VerifierKind {
        match self {
            Self::Symbol(_) => VerifierKind::Symbol,
            Self::Label(_) => VerifierKind::Label,
            Self::File(_) => VerifierKind::File,
        }
    }

    /// Declared target without a kind prefix. Qualified symbols retain `file#name`.
    #[must_use]
    pub fn display_target(&self) -> String {
        match self {
            Self::Symbol(s) => s.to_string(),
            Self::Label(l) => l.to_string(),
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
/// (`impl.symbol(...) | impl.label(...) | impl.file(...) | impl.glob(...) | impl.package(...)`).
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, derive_more::Display,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CodeRef {
    #[display("symbol:{_0}")]
    Symbol(SymbolRef),
    #[display("label:{_0}")]
    Label(LabelRef),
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
            Self::Label(label) => label.purpose.as_deref(),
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
            Self::Symbol(sym) => sym.file.as_deref(),
            Self::Label(_) | Self::Glob(_) | Self::Package(_) => None,
        }
    }
}

/// Typed verification target inside `impl.Bind.verifiers`
/// (`impl.symbol(...) | impl.label(...) | impl.file(...)`).
pub type VerifierRef = SourceAnchor;

/// Normalized summary record of a single verifier attached via `impl.Bind`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VerifierAnchor {
    pub kind: VerifierKind,
    pub target: String,
}
