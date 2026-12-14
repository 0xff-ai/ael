//! Multilingual Tree-sitter symbol, label, and import indexing for AEL.
//!
//! This crate is 100% graph-agnostic and KCL-agnostic: it extracts normalized [`SymbolSpan`],
//! [`ImportRef`], and [`LabelSpan`] records across Rust, C, TypeScript/TSX, Go, and Python using
//! bundled `.scm` Tree-sitter queries in a single parse pass per file, and resolves
//! language-specific imports to indexed repository-relative files.

mod fields;
pub mod git;
pub mod index;
pub mod langs;
pub mod model;
pub mod paths;
pub mod query;
mod repo_files;

pub use crate::fields::{FieldInfo, extract_type_fields};
pub use crate::git::{repo_source_files, symbols_touching_lines, workdir_prefix};
pub use crate::index::{
    FileUpdate, FileUpdateMode, ImportResolveCtx, SymbolIndex, VerificationIndex,
};
pub use crate::langs::{
    CLang, LanguageSpec, PythonLang, RustLang, TypeScriptLang, extract_labels, extract_symbols,
    language_for_path,
};
pub use crate::model::{
    AnchorTarget, CHeader, ImportRef, LabelSpan, LanguageId, PythonImport, RepoPath,
    ResolvedImportTarget, SymbolKind, SymbolSpan,
};
pub use crate::paths::{
    CompiledGlobSet, EXCLUDED_DIRS, IgnoreFilter, dir_of, escape_glob_path, glob_matches,
    glob_specificity, normalize_rel_path, normalize_repo_path, supported_source,
};
pub use crate::query::parse_tree;
pub use crate::repo_files::{RepoFileKind, RepoFiles, classify_repo_path, repo_files};
