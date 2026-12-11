//! Typed error hierarchy for [`crate::Engine`] and engine subsystems.

use std::path::PathBuf;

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
    MissingCorpus,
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
    /// Repository does not contain a `.ael/` specification corpus.
    #[error(
        "no `.ael/` here yet: run `ael doc onboarding` and `ael scan`, then initialize `.ael/` with `ael init`"
    )]
    MissingCorpus,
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

impl EngineError {
    /// Stable machine-readable error code for structured callers (daemon API, JSON logs, tests).
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::InvalidRepoRoot { .. } => ErrorCode::InvalidRepoRoot,
            Self::MissingCorpus => ErrorCode::MissingCorpus,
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
