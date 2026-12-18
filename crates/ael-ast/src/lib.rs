//! Grammar-free AST kernel, language-pack traits, Tree-sitter query builders, and symbol index.
//!
//! This crate has zero dependencies on concrete Tree-sitter grammar crates, ecosystem manifest
//! parsers, Git (`gix`), KCL, or `ael-model`. Language packs implement [`Language`] and
//! [`ProjectModel`] against this crate and register into a [`Registry`].

pub mod config;
pub mod conventions;
pub mod core;
pub mod index;
pub mod model;
pub mod paths;
pub mod query;
pub mod repo_files;
pub mod resolve;
pub mod source;

pub use crate::config::{
    IndexConfig, SourceRootError, SourceRootValidation, StableDigest, ValidatedSourceRoots,
    normalize_source_root, validate_source_roots,
};
pub use crate::conventions::{
    Conventions, EffectiveConventions, GLOBAL_AUTO_IGNORE_DIRS, GLOBAL_PRODUCTION_IGNORES,
    LanguageConventions, auto_ignored_in,
};
pub use crate::core::*;
pub use crate::index::{FileUpdate, FileUpdateMode, SymbolIndex};
pub use crate::model::{
    AnchorTarget, DeclDetails, DeclKind, EnabledLanguages, ImportBinding, ImportDestination,
    ImportMention, ImportRef, ImportResolution, ImportRoute, InvalidRepoPath, LabelSpan,
    LanguageBindError, LanguageCapabilities, LanguageId, LanguageMaturity, LanguageMeta, LineSpan,
    MappingProvenance, NamedImport, PinScheme, RepoPath, ResolvedExternalImport,
    ResolvedImportTarget, SchemeHashes, SignatureMode, SourceRootHint, SymbolDetails, SymbolKind,
    SymbolSpan, TypeOnlyOrigin, collapse_build_variant, valid_file_path,
    validate_unique_extensions,
};
pub use crate::paths::{
    CompiledGlobSet, EXCLUDED_DIRS, IgnoreFilter, dir_of, escape_glob_path, glob_matches,
    glob_specificity, in_repo_scope, normalize_rel_path, normalize_repo_path, strip_repo_prefix,
    supported_source_in, workdir_prefix,
};
pub use crate::query::parse_tree;
pub use crate::repo_files::{RepoFileKind, RepoFiles, classify_repo_path_in, repo_files_in};
pub use crate::resolve::ProbeStatus;
pub use crate::source::{
    ContentId, DirSource, LoweringCache, RegularFileProbe, SourceEntry, SourceSet,
};

/// Return all non-import symbols whose line span intersects any line in `changed_lines`.
#[must_use]
pub fn symbols_touching_lines<'a>(
    symbols: &'a [SymbolSpan],
    changed_lines: &std::collections::BTreeSet<usize>,
) -> Vec<&'a SymbolSpan> {
    symbols
        .iter()
        .filter(|sym| !sym.is_import() && sym.intersects_lines(changed_lines))
        .collect()
}
