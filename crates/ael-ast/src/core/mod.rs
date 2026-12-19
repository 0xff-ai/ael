//! AST core traits, open identifiers, import evidence, and opaque language registry.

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
    CoreBuildUnit, ManifestFiles, ModelLoad, ModelSlot, ModelStore, NameCandidate, ProjectModel,
    UnitInclusion, discover_model_closure,
};
pub use self::providers::ImportProviders;
pub use self::registry::{
    CatalogBindError, CatalogSchema, CoreLanguageConventions, EnabledCatalog, LanguageMeta,
    ParsedFile, Registry, RegistryBuilder, SlotCx, ToolConfigIgnore, hash_schema,
    root_filenames_of, select_enabled,
};
