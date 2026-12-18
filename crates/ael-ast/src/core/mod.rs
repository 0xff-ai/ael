//! Language-blind AST core traits, open identifiers, import evidence, and catalog registry.

pub mod id;
pub mod import;
pub mod language;
pub mod project_model;
pub mod providers;
pub mod registry;
#[cfg(test)]
mod tests;

pub use self::id::{LanguageId, ProjectModelId};
pub use self::import::{ExternalImport, ExternalMatchFn, ImportData, ImportFlags, ImportRef};
pub use self::language::{
    CoreFileView, Impact, Language, LanguageDelta, ParsedFile, ResolveCx, SyntaxRules,
};
pub use self::project_model::{
    CoreBuildUnit, ManifestFiles, ModelLoad, NameCandidate, ProjectModel, ProjectModels,
    ScopedModels, UnitInclusion,
};
pub use self::providers::{
    ImportProviders, dot_prefix_matches, enclosing_dirs, lower_tree, nearest_in_dir,
    slash_prefix_matches,
};
pub use self::registry::{
    CatalogBindError, CoreLanguageConventions, EnabledCatalog, ErasedParse, LanguageMeta, Registry,
    RegistryBuilder, ToolConfigIgnore,
};
