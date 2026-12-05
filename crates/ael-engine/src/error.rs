//! Typed error hierarchy for [`crate::Engine`] and engine subsystems.

use std::path::PathBuf;

use ael_model::ResolveEntityError;
use thiserror::Error;

/// Result alias for [`crate::Engine`] operations.
pub type EngineResult<T> = std::result::Result<T, EngineError>;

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
        "no `.ael/` here yet: run `ael scan` and read `ael doc authoring`; an architect creates it with `ael init --from-scan`"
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
    /// Stable machine-readable error code for structured callers (MCP, JSON logs, tests).
    ///
    /// An MCP tool error carries it as `error [<code>]: <message>`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidRepoRoot { .. } => "invalid_repo_root",
            Self::MissingCorpus => "missing_corpus",
            Self::InvalidInput(_) | Self::UnknownTopic(_) => "invalid_input",
            Self::FileNotFound(_) => "file_not_found",
            Self::EntityResolution(ResolveEntityError::NotFound(_)) => "entity_not_found",
            Self::EntityResolution(ResolveEntityError::Ambiguous { .. }) => "entity_ambiguous",
            Self::Compile(_) => "compile_error",
            Self::Git(_) => "git_error",
            Self::Io(_) => "io_error",
        }
    }
}
