//! Zero-erasure AST core traits, open identifiers, import evidence, and closed catalog contract.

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
    CoreFileView, Extracted, Impact, Language, LanguageDelta, ResolveCx, SyntaxRules,
};
pub use self::project_model::{
    CoreBuildUnit, ManifestFiles, ModelLoad, ModelSlot, NameCandidate, ProjectModel, UnitInclusion,
    discover_model_closure,
};
pub use self::providers::ImportProviders;
pub use self::registry::{
    Catalog, CatalogBindError, CatalogCx, CatalogSchema, CoreLanguageConventions, EnabledCatalog,
    LanguageMeta, OneModelStore, ParsedFile, Registry, SinglePack, SinglePackWithModel, Slot,
    ToolConfigIgnore, hash_schema, lower_file, root_filenames_of, select_enabled,
};
