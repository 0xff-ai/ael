//! Typed error hierarchy for [`crate::Engine`] and engine subsystems.

use std::path::{Path, PathBuf};

use ael_model::ResolveEntityError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Result alias for [`crate::Engine`] operations.
pub type EngineResult<T> = std::result::Result<T, EngineError>;

/// Stable machine-readable error code for structured callers (daemon API, CLI exit mapping, logs).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum ErrorCode {
    InvalidRepoRoot,
    MissingSpec,
    InvalidInput,
    FileNotFound,
    EntityNotFound,
    EntityAmbiguous,
    CompileError,
    GitError,
    IoError,
}

impl ErrorCode {
    /// Canonical `snake_case` string representation.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

impl PartialEq<str> for ErrorCode {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ErrorCode {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Structured error returned by [`crate::Engine`] and typed engine parsers.
#[derive(Debug, Error)]
pub enum EngineError {
    /// Repository root could not be resolved or canonicalized.
    #[error("resolving root {}", .path.display())]
    InvalidRepoRoot {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The repository has no workspace.
    #[error(
        "no `.ael/` here yet: run `ael setup` (or `ael init`), then follow `ael skill show init`"
    )]
    MissingSpec,
    /// The workspace has a manifest but no authored KCL files.
    #[error(
        "`.ael/kcl.mod` is initialized with no `.k` files yet: follow `ael skill show init` to author `.ael/system.k` (do not re-run `ael init`)"
    )]
    EmptySpec,
    /// `.ael/` directory exists but has neither `kcl.mod` nor any authored `.k` files.
    #[error(
        "`.ael/` exists but is not initialized yet: run `ael setup` (or `ael init`), then follow `ael skill show init`"
    )]
    UninitializedSpecDir,
    /// Caller supplied invalid input (e.g. invalid Git revision, unsafe `.ael/` path, or mutually
    /// exclusive query parameters).
    #[error("{0}")]
    InvalidInput(String),
    /// Requested documentation topic did not match any built-in guide, rule, or schema.
    #[error("unknown doc topic `{0}`; run 'ael doc' for available topics")]
    UnknownTopic(String),
    /// Requested workspace file does not exist.
    #[error("no file `{0}`")]
    FileNotFound(String),
    /// Entity query matched zero or multiple entities.
    #[error(transparent)]
    EntityResolution(#[from] ResolveEntityError),
    /// KCL workspace, policy, or change compilation failed.
    #[error(transparent)]
    Compile(anyhow::Error),
    /// Git repository, revision export, or drift inspection failed.
    #[error(transparent)]
    Git(anyhow::Error),
    /// Filesystem or dirfd-contained spec I/O failed.
    #[error(transparent)]
    Io(anyhow::Error),
}

pub use ael_kcl::relativize_message;

/// Relativize a host path out of an error's rendered chain, preserving the original error when
/// no host path matched so typed downcasts remain intact.
pub(crate) fn relativize_error(err: anyhow::Error, root: &Path) -> anyhow::Error {
    let message = format!("{err:#}");
    let sanitized = relativize_message(&message, root);
    if sanitized == message {
        err
    } else {
        anyhow::anyhow!("{sanitized}")
    }
}

impl EngineError {
    /// Stable machine-readable error code for structured callers (daemon API, JSON logs, tests).
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidRepoRoot { .. } => ErrorCode::InvalidRepoRoot,
            Self::MissingSpec | Self::EmptySpec | Self::UninitializedSpecDir => {
                ErrorCode::MissingSpec
            }
            Self::InvalidInput(_) | Self::UnknownTopic(_) => ErrorCode::InvalidInput,
            Self::FileNotFound(_) => ErrorCode::FileNotFound,
            Self::EntityResolution(ResolveEntityError::NotFound(_)) => ErrorCode::EntityNotFound,
            Self::EntityResolution(ResolveEntityError::Ambiguous { .. }) => {
                ErrorCode::EntityAmbiguous
            }
            Self::Compile(_) => ErrorCode::CompileError,
            Self::Git(_) => ErrorCode::GitError,
            Self::Io(_) => ErrorCode::IoError,
        }
    }
}

/// Report whether a workspace load failed only because `.ael/` holds no authored `.k` file.
pub(crate) fn is_empty_workspace(err: &anyhow::Error) -> bool {
    matches!(
        err.downcast_ref::<ael_kcl::KclError>(),
        Some(ael_kcl::KclError::EmptyWorkspace { .. })
    )
}
