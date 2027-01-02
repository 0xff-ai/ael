//! Structured 3-pass KCL frontend compiling `.ael/` workspaces into typed [`ael_model`] values.

mod anchors;
mod binds;
mod codegen;
mod compiler;
mod discovery;
mod edge_args;
mod isolation;
mod layout;
mod migration_hints;
mod phases;
mod references;
mod schema_doc;
mod steps;
mod timeout;

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

pub use codegen::{ONTOLOGY_FILES, PACK_FILES};
pub use compiler::{
    InitReport, has_authored_files, init_workspace, init_workspace_with_ignores,
    load_ignore_patterns, load_workspace, load_workspace_from_ael_dir, load_workspace_with_timeout,
    prepare_for_editors, relativize_message, relativize_workspace_locs_against, render_manifest,
};
pub use layout::{KclManifest, is_redirect};
pub use schema_doc::{
    CompactTemplateState, FieldDoc, FieldRequirement, FunctionDoc, InheritedFieldDoc, ModuleDoc,
    OntologyReference, SchemaDoc, TypeAliasDoc, load_ontology_reference,
};

/// Hash of everything that decides how a specification compiles, apart from the specification.
pub const COMPILER_HASH: &str = env!("AEL_KCL_COMPILER_HASH");

/// A classified KCL workspace failure, available through `anyhow::Error::downcast_ref`.
#[derive(Debug)]
pub enum KclError {
    /// The caller's wall-clock budget expired before compilation returned.
    CompileTimeout { timeout: Duration },
    /// Initialization would overwrite an existing workspace file.
    InitConflict(PathBuf),
    /// `.ael/` holds no authored `.k` file, which is the state `ael init` leaves.
    EmptyWorkspace { ael_dir: PathBuf },
}

impl fmt::Display for KclError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CompileTimeout { timeout } => {
                write!(f, "KCL compilation timed out after {timeout:?}")
            }
            Self::InitConflict(path) => {
                write!(f, "refusing to overwrite existing {}", path.display())
            }
            Self::EmptyWorkspace { ael_dir } => {
                write!(f, "no `.k` files found under {}", ael_dir.display())
            }
        }
    }
}

impl std::error::Error for KclError {}
