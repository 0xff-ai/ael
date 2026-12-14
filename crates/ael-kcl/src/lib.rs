//! Structured 3-pass KCL frontend compiling `.ael/` workspaces into typed [`ael_model`] values.

mod cache;
mod codegen;
mod compiler;
mod discovery;
mod isolation;
mod json_schema;
mod layout;
mod schema_doc;
mod timeout;

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

pub use codegen::{ONTOLOGY_FILES, PACK_FILES};
pub use compiler::{
    InitReport, init_workspace_with_ignores, load_ignore_patterns, load_workspace,
    load_workspace_from_ael_dir, load_workspace_with_timeout, render_manifest,
};
pub use discovery::{is_pure_work_pack_kcl_source, manifest_enables_work_pack};
pub use json_schema::{JsonSchemaDialect, extract_ontology_json_schema};
pub use schema_doc::{
    CompactTemplateState, FieldDoc, FieldRequirement, FunctionDoc, InheritedFieldDoc, ModuleDoc,
    OntologyReference, SchemaDoc, TypeAliasDoc, load_ontology_reference,
};

/// A classified KCL workspace failure, available through `anyhow::Error::downcast_ref`.
#[derive(Debug)]
pub enum KclError {
    /// The caller's wall-clock budget expired before compilation returned.
    CompileTimeout { timeout: Duration },
    /// Initialization would overwrite an existing workspace file.
    InitConflict(PathBuf),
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
        }
    }
}

impl std::error::Error for KclError {}
