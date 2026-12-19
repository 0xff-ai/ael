//! Closed-enum dispatch catalog over feature-enabled language packs and project models.
//!
//! Zero type erasure: every pack's `FileData`, `State`, and `ProjectModel` lives as a concrete
//! typed field or enum variant, checked statically by the compiler.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock};

use ael_ast::RepoPath;
#[cfg(any(
    feature = "lang-csharp",
    feature = "lang-gdscript",
    feature = "lang-java"
))]
use ael_ast::core::ImportProviders;
use ael_ast::core::{
    Catalog, CatalogCx, CatalogSchema, CoreBuildUnit, ExternalImport, Impact, ImportRef,
    LanguageDelta, LanguageId, LanguageMeta, ParsedFile, ProjectModelId, UnitInclusion,
    hash_schema, root_filenames_of,
};
#[cfg(any(
    feature = "lang-rust",
    feature = "lang-c",
    feature = "lang-go",
    feature = "lang-python",
    feature = "lang-typescript",
    feature = "lang-csharp",
    feature = "lang-gdscript",
    feature = "lang-java",
    feature = "lang-cuda",
    feature = "lang-luau",
    feature = "lang-solidity"
))]
use ael_ast::core::{Language, ResolveCx, Slot, lower_file};
#[cfg(any(
    feature = "lang-rust",
    feature = "lang-go",
    feature = "lang-python",
    feature = "lang-typescript",
    feature = "lang-solidity"
))]
use ael_ast::core::{ModelSlot, ProjectModel};
#[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
use ael_ast::in_repo_scope;
use ael_ast::model::{SourceRootHint, SymbolSpan, TypeOnlyOrigin};
use ael_ast::project_model::{Conventions, ManifestIssue, ManifestPattern, ManifestSet};
use ael_ast::resolve::{ResolutionOutcome, Tier};

pub type Registry = ael_ast::Registry<Builtins>;
pub type SymbolIndex = ael_ast::SymbolIndex<Builtins>;
pub type LoweringCache = ael_ast::LoweringCache<Builtins>;

/// Strongly typed per-file routing data across all enabled language packs.
#[derive(Clone, PartialEq)]
pub enum FileData {
    #[cfg(feature = "lang-rust")]
    Rust(ael_lang_rust::RustFileRouting),
    #[cfg(feature = "lang-c")]
    C(Vec<ael_lang_c::Include>),
    #[cfg(feature = "lang-go")]
    Go(ael_lang_go::GoFile),
    #[cfg(feature = "lang-python")]
    Python(ael_lang_python::PythonModule),
    #[cfg(feature = "lang-typescript")]
    TypeScript(ael_lang_typescript::TypeScriptModule),
    #[cfg(feature = "lang-csharp")]
    CSharp(Vec<String>),
    #[cfg(feature = "lang-gdscript")]
    GdScript(Vec<String>),
    #[cfg(feature = "lang-java")]
    Java(Vec<ael_lang_java::Target>),
    Empty,
}

/// Strongly typed per-language state and per-file routing maps.
#[derive(Default, Clone)]
pub struct LangSlots {
    #[cfg(feature = "lang-rust")]
    rust: Slot<ael_lang_rust::RustState, ael_lang_rust::RustFileRouting>,
    #[cfg(feature = "lang-c")]
    c: Slot<(), Vec<ael_lang_c::Include>>,
    #[cfg(feature = "lang-go")]
    go: Slot<(), ael_lang_go::GoFile>,
    #[cfg(feature = "lang-python")]
    python: Slot<ael_lang_python::PythonState, ael_lang_python::PythonModule>,
    #[cfg(feature = "lang-typescript")]
    typescript: Slot<ael_lang_typescript::TypeScriptState, ael_lang_typescript::TypeScriptModule>,
    #[cfg(feature = "lang-csharp")]
    csharp: Slot<ImportProviders<String>, Vec<String>>,
    #[cfg(feature = "lang-gdscript")]
    gdscript: Slot<ImportProviders<String>, Vec<String>>,
    #[cfg(feature = "lang-java")]
    java: Slot<ImportProviders<ael_lang_java::Target>, Vec<ael_lang_java::Target>>,
    #[cfg(feature = "lang-cuda")]
    cuda: Slot<(), ()>,
    #[cfg(feature = "lang-luau")]
    luau: Slot<(), ()>,
    #[cfg(feature = "lang-solidity")]
    solidity: Slot<(), ()>,
}

/// Strongly typed project-model stores for all enabled ecosystems.
#[derive(Default, Clone)]
pub struct BuiltinModels {
    sources: ManifestSet,
    #[cfg(feature = "lang-rust")]
    cargo: ModelSlot<ael_lang_rust::CargoModel>,
    #[cfg(feature = "lang-go")]
    gomod: ModelSlot<ael_lang_go::GoModModel>,
    #[cfg(feature = "lang-python")]
    pyproject: ModelSlot<ael_lang_python::PyProjectModel>,
    #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
    npm: ModelSlot<ael_project_npm::NpmModel>,
    #[cfg(feature = "lang-solidity")]
    foundry: ModelSlot<ael_lang_solidity::FoundryModel>,
}

/// Closed-dispatch catalog over all feature-enabled built-in languages and models.
#[derive(Default, Clone, Copy)]
pub struct Builtins;

#[cfg(feature = "lang-rust")]
fn rust_cx<'a>(
    cx: CatalogCx<'a, Builtins>,
) -> ResolveCx<'a, ael_lang_rust::RustLang, &'a ael_ast::core::ModelLoad<ael_lang_rust::CargoData>>
{
    ResolveCx {
        state: &cx.slots.rust.state,
        file_data: &cx.slots.rust.data,
        files: cx.files,
        models: cx.models.cargo.loaded(),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-c")]
fn c_cx<'a>(cx: CatalogCx<'a, Builtins>) -> ResolveCx<'a, ael_lang_c::CLang> {
    ResolveCx {
        state: &cx.slots.c.state,
        file_data: &cx.slots.c.data,
        files: cx.files,
        models: (),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-go")]
fn go_cx<'a>(
    cx: CatalogCx<'a, Builtins>,
) -> ResolveCx<'a, ael_lang_go::GoLang, &'a ael_ast::core::ModelLoad<ael_lang_go::GoData>> {
    ResolveCx {
        state: &cx.slots.go.state,
        file_data: &cx.slots.go.data,
        files: cx.files,
        models: cx.models.gomod.loaded(),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-python")]
fn python_cx<'a>(
    cx: CatalogCx<'a, Builtins>,
) -> ResolveCx<
    'a,
    ael_lang_python::PythonLang,
    &'a ael_ast::core::ModelLoad<ael_lang_python::PythonProjects>,
> {
    ResolveCx {
        state: &cx.slots.python.state,
        file_data: &cx.slots.python.data,
        files: cx.files,
        models: cx.models.pyproject.loaded(),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-typescript")]
fn ts_cx<'a>(
    cx: CatalogCx<'a, Builtins>,
) -> ResolveCx<
    'a,
    ael_lang_typescript::TypeScriptLang,
    &'a ael_ast::core::ModelLoad<ael_project_npm::NpmData>,
> {
    ResolveCx {
        state: &cx.slots.typescript.state,
        file_data: &cx.slots.typescript.data,
        files: cx.files,
        models: cx.models.npm.loaded(),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-csharp")]
fn csharp_cx<'a>(cx: CatalogCx<'a, Builtins>) -> ResolveCx<'a, ael_lang_csharp::CSharpLang> {
    ResolveCx {
        state: &cx.slots.csharp.state,
        file_data: &cx.slots.csharp.data,
        files: cx.files,
        models: (),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-gdscript")]
fn gdscript_cx<'a>(cx: CatalogCx<'a, Builtins>) -> ResolveCx<'a, ael_lang_gdscript::GdScriptLang> {
    ResolveCx {
        state: &cx.slots.gdscript.state,
        file_data: &cx.slots.gdscript.data,
        files: cx.files,
        models: (),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-java")]
fn java_cx<'a>(cx: CatalogCx<'a, Builtins>) -> ResolveCx<'a, ael_lang_java::JavaLang> {
    ResolveCx {
        state: &cx.slots.java.state,
        file_data: &cx.slots.java.data,
        files: cx.files,
        models: (),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-cuda")]
fn cuda_cx<'a>(cx: CatalogCx<'a, Builtins>) -> ResolveCx<'a, ael_lang_cuda::CudaLang> {
    ResolveCx {
        state: &cx.slots.cuda.state,
        file_data: &cx.slots.cuda.data,
        files: cx.files,
        models: (),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-luau")]
fn luau_cx<'a>(cx: CatalogCx<'a, Builtins>) -> ResolveCx<'a, ael_lang_luau::LuauLang> {
    ResolveCx {
        state: &cx.slots.luau.state,
        file_data: &cx.slots.luau.data,
        files: cx.files,
        models: (),
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}
#[cfg(feature = "lang-solidity")]
fn solidity_cx<'a>(
    cx: CatalogCx<'a, Builtins>,
) -> ResolveCx<'a, ael_lang_solidity::SolidityLang, ael_lang_solidity::SolidityModels<'a>> {
    ResolveCx {
        state: &cx.slots.solidity.state,
        file_data: &cx.slots.solidity.data,
        files: cx.files,
        models: ael_lang_solidity::SolidityModels {
            foundry: cx.models.foundry.loaded(),
            npm: cx.models.npm.loaded(),
        },
        roots: cx.roots,
        checkout_root: cx.checkout_root,
    }
}

macro_rules! dispatch_cx {
    ($lang:expr, $cx:expr, |$pack:ident, $rcx:ident| $body:expr, $default:expr) => {{
        let _lang = $lang;
        let _cx = $cx;
        #[cfg(feature = "lang-rust")]
        if _lang == ael_lang_rust::ID {
            let $pack = ael_lang_rust::RustLang;
            let $rcx = rust_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-c")]
        if _lang == ael_lang_c::ID {
            let $pack = ael_lang_c::CLang;
            let $rcx = c_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-go")]
        if _lang == ael_lang_go::ID {
            let $pack = ael_lang_go::GoLang;
            let $rcx = go_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-python")]
        if _lang == ael_lang_python::ID {
            let $pack = ael_lang_python::PythonLang;
            let $rcx = python_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-typescript")]
        if _lang == ael_lang_typescript::ID {
            let $pack = ael_lang_typescript::TypeScriptLang;
            let $rcx = ts_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-csharp")]
        if _lang == ael_lang_csharp::ID {
            let $pack = ael_lang_csharp::CSharpLang;
            let $rcx = csharp_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-gdscript")]
        if _lang == ael_lang_gdscript::ID {
            let $pack = ael_lang_gdscript::GdScriptLang;
            let $rcx = gdscript_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-java")]
        if _lang == ael_lang_java::ID {
            let $pack = ael_lang_java::JavaLang;
            let $rcx = java_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-cuda")]
        if _lang == ael_lang_cuda::ID {
            let $pack = ael_lang_cuda::CudaLang;
            let $rcx = cuda_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-luau")]
        if _lang == ael_lang_luau::ID {
            let $pack = ael_lang_luau::LuauLang;
            let $rcx = luau_cx(_cx);
            return $body;
        }
        #[cfg(feature = "lang-solidity")]
        if _lang == ael_lang_solidity::ID {
            let $pack = ael_lang_solidity::SolidityLang;
            let $rcx = solidity_cx(_cx);
            return $body;
        }
        $default
    }};
}

#[cfg_attr(
    not(any(
        feature = "lang-rust",
        feature = "lang-go",
        feature = "lang-python",
        feature = "lang-typescript",
        feature = "lang-solidity"
    )),
    allow(unused_mut)
)]
fn all_manifest_patterns() -> Vec<ManifestPattern> {
    let mut manifests = Vec::new();
    #[cfg(feature = "lang-rust")]
    manifests.extend_from_slice(ael_lang_rust::CargoModel.manifests());
    #[cfg(feature = "lang-go")]
    manifests.extend_from_slice(ael_lang_go::GoModModel.manifests());
    #[cfg(feature = "lang-python")]
    manifests.extend_from_slice(ael_lang_python::PyProjectModel.manifests());
    #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
    manifests.extend_from_slice(ael_project_npm::NpmModel.manifests());
    #[cfg(feature = "lang-solidity")]
    manifests.extend_from_slice(ael_lang_solidity::FoundryModel.manifests());
    manifests
}

#[cfg_attr(
    not(any(
        feature = "lang-rust",
        feature = "lang-go",
        feature = "lang-python",
        feature = "lang-typescript",
        feature = "lang-solidity"
    )),
    allow(unused_mut, unused_variables)
)]
impl Catalog for Builtins {
    type FileData = FileData;
    type Slots = LangSlots;
    type Models = BuiltinModels;

    fn schema(&self) -> CatalogSchema {
        let mut languages: Vec<&'static LanguageMeta> = Vec::new();
        let mut language_models: BTreeMap<LanguageId, &'static [ProjectModelId]> = BTreeMap::new();
        #[cfg(feature = "lang-rust")]
        {
            languages.push(&ael_lang_rust::META);
            language_models.insert(ael_lang_rust::ID, ael_lang_rust::RustLang.models());
        }
        #[cfg(feature = "lang-c")]
        languages.push(&ael_lang_c::META);
        #[cfg(feature = "lang-typescript")]
        {
            languages.push(&ael_lang_typescript::META);
            language_models.insert(
                ael_lang_typescript::ID,
                ael_lang_typescript::TypeScriptLang.models(),
            );
        }
        #[cfg(feature = "lang-go")]
        {
            languages.push(&ael_lang_go::META);
            language_models.insert(ael_lang_go::ID, ael_lang_go::GoLang.models());
        }
        #[cfg(feature = "lang-python")]
        {
            languages.push(&ael_lang_python::META);
            language_models.insert(ael_lang_python::ID, ael_lang_python::PythonLang.models());
        }
        #[cfg(feature = "lang-cuda")]
        languages.push(&ael_lang_cuda::META);
        #[cfg(feature = "lang-java")]
        languages.push(&ael_lang_java::META);
        #[cfg(feature = "lang-csharp")]
        languages.push(&ael_lang_csharp::META);
        #[cfg(feature = "lang-gdscript")]
        languages.push(&ael_lang_gdscript::META);
        #[cfg(feature = "lang-solidity")]
        {
            languages.push(&ael_lang_solidity::META);
            language_models.insert(
                ael_lang_solidity::ID,
                ael_lang_solidity::SolidityLang.models(),
            );
        }
        #[cfg(feature = "lang-luau")]
        languages.push(&ael_lang_luau::META);
        let manifests = all_manifest_patterns();
        let fingerprint = hash_schema(&languages, &language_models, &manifests);
        CatalogSchema {
            languages,
            language_models,
            manifests,
            fingerprint,
        }
    }

    fn parse(&self, lang: LanguageId, file: &RepoPath, bytes: &[u8]) -> ParsedFile<FileData> {
        #[cfg(feature = "lang-rust")]
        if lang == ael_lang_rust::ID {
            return lower_file(&ael_lang_rust::RustLang, file, bytes)
                .map_data(|d| Arc::new(FileData::Rust((*d).clone())));
        }
        #[cfg(feature = "lang-c")]
        if lang == ael_lang_c::ID {
            return lower_file(&ael_lang_c::CLang, file, bytes)
                .map_data(|d| Arc::new(FileData::C((*d).clone())));
        }
        #[cfg(feature = "lang-go")]
        if lang == ael_lang_go::ID {
            return lower_file(&ael_lang_go::GoLang, file, bytes)
                .map_data(|d| Arc::new(FileData::Go((*d).clone())));
        }
        #[cfg(feature = "lang-python")]
        if lang == ael_lang_python::ID {
            return lower_file(&ael_lang_python::PythonLang, file, bytes)
                .map_data(|d| Arc::new(FileData::Python((*d).clone())));
        }
        #[cfg(feature = "lang-typescript")]
        if lang == ael_lang_typescript::ID {
            return lower_file(&ael_lang_typescript::TypeScriptLang, file, bytes)
                .map_data(|d| Arc::new(FileData::TypeScript((*d).clone())));
        }
        #[cfg(feature = "lang-csharp")]
        if lang == ael_lang_csharp::ID {
            return lower_file(&ael_lang_csharp::CSharpLang, file, bytes)
                .map_data(|d| Arc::new(FileData::CSharp((*d).clone())));
        }
        #[cfg(feature = "lang-gdscript")]
        if lang == ael_lang_gdscript::ID {
            return lower_file(&ael_lang_gdscript::GdScriptLang, file, bytes)
                .map_data(|d| Arc::new(FileData::GdScript((*d).clone())));
        }
        #[cfg(feature = "lang-java")]
        if lang == ael_lang_java::ID {
            return lower_file(&ael_lang_java::JavaLang, file, bytes)
                .map_data(|d| Arc::new(FileData::Java((*d).clone())));
        }
        #[cfg(feature = "lang-cuda")]
        if lang == ael_lang_cuda::ID {
            return lower_file(&ael_lang_cuda::CudaLang, file, bytes)
                .map_data(|_| Arc::new(FileData::Empty));
        }
        #[cfg(feature = "lang-luau")]
        if lang == ael_lang_luau::ID {
            return lower_file(&ael_lang_luau::LuauLang, file, bytes)
                .map_data(|_| Arc::new(FileData::Empty));
        }
        #[cfg(feature = "lang-solidity")]
        if lang == ael_lang_solidity::ID {
            return lower_file(&ael_lang_solidity::SolidityLang, file, bytes)
                .map_data(|_| Arc::new(FileData::Empty));
        }
        panic!("unknown language `{lang}`")
    }

    fn insert(
        &self,
        slots: &mut LangSlots,
        lang: LanguageId,
        file: &RepoPath,
        tier: Tier,
        data: &Arc<FileData>,
    ) {
        #[cfg(feature = "lang-rust")]
        if lang == ael_lang_rust::ID {
            let FileData::Rust(d) = data.as_ref() else {
                unreachable!()
            };
            slots
                .rust
                .insert_with(&ael_lang_rust::RustLang, file, tier, Arc::new(d.clone()));
            return;
        }
        #[cfg(feature = "lang-c")]
        if lang == ael_lang_c::ID {
            let FileData::C(d) = data.as_ref() else {
                unreachable!()
            };
            slots
                .c
                .insert_with(&ael_lang_c::CLang, file, tier, Arc::new(d.clone()));
            return;
        }
        #[cfg(feature = "lang-go")]
        if lang == ael_lang_go::ID {
            let FileData::Go(d) = data.as_ref() else {
                unreachable!()
            };
            slots
                .go
                .insert_with(&ael_lang_go::GoLang, file, tier, Arc::new(d.clone()));
            return;
        }
        #[cfg(feature = "lang-python")]
        if lang == ael_lang_python::ID {
            let FileData::Python(d) = data.as_ref() else {
                unreachable!()
            };
            slots.python.insert_with(
                &ael_lang_python::PythonLang,
                file,
                tier,
                Arc::new(d.clone()),
            );
            return;
        }
        #[cfg(feature = "lang-typescript")]
        if lang == ael_lang_typescript::ID {
            let FileData::TypeScript(d) = data.as_ref() else {
                unreachable!()
            };
            slots.typescript.insert_with(
                &ael_lang_typescript::TypeScriptLang,
                file,
                tier,
                Arc::new(d.clone()),
            );
            return;
        }
        #[cfg(feature = "lang-csharp")]
        if lang == ael_lang_csharp::ID {
            let FileData::CSharp(d) = data.as_ref() else {
                unreachable!()
            };
            slots.csharp.insert_with(
                &ael_lang_csharp::CSharpLang,
                file,
                tier,
                Arc::new(d.clone()),
            );
            return;
        }
        #[cfg(feature = "lang-gdscript")]
        if lang == ael_lang_gdscript::ID {
            let FileData::GdScript(d) = data.as_ref() else {
                unreachable!()
            };
            slots.gdscript.insert_with(
                &ael_lang_gdscript::GdScriptLang,
                file,
                tier,
                Arc::new(d.clone()),
            );
            return;
        }
        #[cfg(feature = "lang-java")]
        if lang == ael_lang_java::ID {
            let FileData::Java(d) = data.as_ref() else {
                unreachable!()
            };
            slots
                .java
                .insert_with(&ael_lang_java::JavaLang, file, tier, Arc::new(d.clone()));
            return;
        }
        #[cfg(feature = "lang-cuda")]
        if lang == ael_lang_cuda::ID {
            slots
                .cuda
                .insert_with(&ael_lang_cuda::CudaLang, file, tier, Arc::new(()));
            return;
        }
        #[cfg(feature = "lang-luau")]
        if lang == ael_lang_luau::ID {
            slots
                .luau
                .insert_with(&ael_lang_luau::LuauLang, file, tier, Arc::new(()));
            return;
        }
        #[cfg(feature = "lang-solidity")]
        if lang == ael_lang_solidity::ID {
            slots
                .solidity
                .insert_with(&ael_lang_solidity::SolidityLang, file, tier, Arc::new(()));
            return;
        }
        let _ = (slots, file, tier, data);
    }

    fn remove(&self, slots: &mut LangSlots, lang: LanguageId, file: &RepoPath) {
        #[cfg(feature = "lang-rust")]
        if lang == ael_lang_rust::ID {
            slots.rust.remove_with(&ael_lang_rust::RustLang, file);
        }
        #[cfg(feature = "lang-c")]
        if lang == ael_lang_c::ID {
            slots.c.remove_with(&ael_lang_c::CLang, file);
        }
        #[cfg(feature = "lang-go")]
        if lang == ael_lang_go::ID {
            slots.go.remove_with(&ael_lang_go::GoLang, file);
        }
        #[cfg(feature = "lang-python")]
        if lang == ael_lang_python::ID {
            slots.python.remove_with(&ael_lang_python::PythonLang, file);
        }
        #[cfg(feature = "lang-typescript")]
        if lang == ael_lang_typescript::ID {
            slots
                .typescript
                .remove_with(&ael_lang_typescript::TypeScriptLang, file);
        }
        #[cfg(feature = "lang-csharp")]
        if lang == ael_lang_csharp::ID {
            slots.csharp.remove_with(&ael_lang_csharp::CSharpLang, file);
        }
        #[cfg(feature = "lang-gdscript")]
        if lang == ael_lang_gdscript::ID {
            slots
                .gdscript
                .remove_with(&ael_lang_gdscript::GdScriptLang, file);
        }
        #[cfg(feature = "lang-java")]
        if lang == ael_lang_java::ID {
            slots.java.remove_with(&ael_lang_java::JavaLang, file);
        }
        #[cfg(feature = "lang-cuda")]
        if lang == ael_lang_cuda::ID {
            slots.cuda.remove_with(&ael_lang_cuda::CudaLang, file);
        }
        #[cfg(feature = "lang-luau")]
        if lang == ael_lang_luau::ID {
            slots.luau.remove_with(&ael_lang_luau::LuauLang, file);
        }
        #[cfg(feature = "lang-solidity")]
        if lang == ael_lang_solidity::ID {
            slots
                .solidity
                .remove_with(&ael_lang_solidity::SolidityLang, file);
        }
        let _ = (slots, lang, file);
    }

    fn invalidate_models(&self, slots: &mut LangSlots, changed: &BTreeSet<ProjectModelId>) {
        #[cfg(feature = "lang-rust")]
        if changed.contains(&ael_lang_rust::CARGO_MODEL_ID) {
            ael_lang_rust::RustLang.invalidate(&mut slots.rust.state);
        }
        #[cfg(feature = "lang-python")]
        if changed.contains(&ael_lang_python::PYPROJECT_MODEL_ID) {
            ael_lang_python::PythonLang.invalidate(&mut slots.python.state);
        }
        #[cfg(feature = "lang-typescript")]
        if changed.contains(&ael_project_npm::NPM_MODEL_ID) {
            ael_lang_typescript::TypeScriptLang.invalidate(&mut slots.typescript.state);
        }
        let _ = (slots, changed);
    }

    fn invalidate_all(&self, slots: &mut LangSlots) {
        #[cfg(feature = "lang-rust")]
        ael_lang_rust::RustLang.invalidate(&mut slots.rust.state);
        #[cfg(feature = "lang-python")]
        ael_lang_python::PythonLang.invalidate(&mut slots.python.state);
        #[cfg(feature = "lang-typescript")]
        ael_lang_typescript::TypeScriptLang.invalidate(&mut slots.typescript.state);
        let _ = slots;
    }

    fn same_slots(&self, a: &LangSlots, b: &LangSlots) -> bool {
        let mut same = true;
        #[cfg(feature = "lang-rust")]
        {
            same &= a.rust.same(&b.rust);
        }
        #[cfg(feature = "lang-c")]
        {
            same &= a.c.same(&b.c);
        }
        #[cfg(feature = "lang-go")]
        {
            same &= a.go.same(&b.go);
        }
        #[cfg(feature = "lang-python")]
        {
            same &= a.python.same(&b.python);
        }
        #[cfg(feature = "lang-typescript")]
        {
            same &= a.typescript.same(&b.typescript);
        }
        #[cfg(feature = "lang-csharp")]
        {
            same &= a.csharp.same(&b.csharp);
        }
        #[cfg(feature = "lang-gdscript")]
        {
            same &= a.gdscript.same(&b.gdscript);
        }
        #[cfg(feature = "lang-java")]
        {
            same &= a.java.same(&b.java);
        }
        #[cfg(feature = "lang-cuda")]
        {
            same &= a.cuda.same(&b.cuda);
        }
        #[cfg(feature = "lang-luau")]
        {
            same &= a.luau.same(&b.luau);
        }
        #[cfg(feature = "lang-solidity")]
        {
            same &= a.solidity.same(&b.solidity);
        }
        let _ = (a, b);
        same
    }

    fn watches_provider(&self, lang: LanguageId, provider: Option<LanguageId>) -> bool {
        #[cfg(feature = "lang-gdscript")]
        if lang == ael_lang_gdscript::ID {
            return ael_lang_gdscript::GdScriptLang.watches_provider(provider);
        }
        #[cfg(feature = "lang-solidity")]
        if lang == ael_lang_solidity::ID {
            return ael_lang_solidity::SolidityLang.watches_provider(provider);
        }
        #[cfg(feature = "lang-typescript")]
        if lang == ael_lang_typescript::ID {
            return ael_lang_typescript::TypeScriptLang.watches_provider(provider);
        }
        provider == Some(lang)
    }

    fn impact_since(
        &self,
        lang: LanguageId,
        before: CatalogCx<'_, Self>,
        after: CatalogCx<'_, Self>,
        delta: &LanguageDelta,
    ) -> Impact {
        #[cfg(feature = "lang-rust")]
        if lang == ael_lang_rust::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_rust::RustLang,
                &rust_cx(before),
                &rust_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-c")]
        if lang == ael_lang_c::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_c::CLang,
                &c_cx(before),
                &c_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-go")]
        if lang == ael_lang_go::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_go::GoLang,
                &go_cx(before),
                &go_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-python")]
        if lang == ael_lang_python::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_python::PythonLang,
                &python_cx(before),
                &python_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-typescript")]
        if lang == ael_lang_typescript::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_typescript::TypeScriptLang,
                &ts_cx(before),
                &ts_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-csharp")]
        if lang == ael_lang_csharp::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_csharp::CSharpLang,
                &csharp_cx(before),
                &csharp_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-gdscript")]
        if lang == ael_lang_gdscript::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_gdscript::GdScriptLang,
                &gdscript_cx(before),
                &gdscript_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-java")]
        if lang == ael_lang_java::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_java::JavaLang,
                &java_cx(before),
                &java_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-cuda")]
        if lang == ael_lang_cuda::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_cuda::CudaLang,
                &cuda_cx(before),
                &cuda_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-luau")]
        if lang == ael_lang_luau::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_luau::LuauLang,
                &luau_cx(before),
                &luau_cx(after),
                delta,
            );
        }
        #[cfg(feature = "lang-solidity")]
        if lang == ael_lang_solidity::ID {
            return ael_ast::core::language::impact_since(
                &ael_lang_solidity::SolidityLang,
                &solidity_cx(before),
                &solidity_cx(after),
                delta,
            );
        }
        let _ = (before, after, delta);
        Impact::None
    }

    fn resolve(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        dispatch_cx!(
            import.language,
            cx,
            |pack, rcx| pack.resolve(&rcx, span, import),
            ResolutionOutcome::default()
        )
    }

    fn resolve_for_scan(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        dispatch_cx!(
            import.language,
            cx,
            |pack, rcx| pack.resolve_for_scan(&rcx, span, import),
            ResolutionOutcome::default()
        )
    }

    fn probe_candidates(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Vec<String> {
        let Some(import) = span.import_ref() else {
            return Vec::new();
        };
        dispatch_cx!(
            import.language,
            cx,
            |pack, rcx| pack.probe_candidates(&rcx, span),
            Vec::new()
        )
    }

    fn import_names(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Option<BTreeSet<String>> {
        let import = span.import_ref()?;
        dispatch_cx!(
            import.language,
            cx,
            |pack, rcx| pack.import_names(&rcx, span),
            None
        )
    }

    fn import_type_only_origin(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
    ) -> TypeOnlyOrigin {
        let Some(import) = span.import_ref() else {
            return TypeOnlyOrigin::Ordinary;
        };
        dispatch_cx!(
            import.language,
            cx,
            |pack, rcx| pack.import_type_only_origin(&rcx, span),
            TypeOnlyOrigin::Ordinary
        )
    }

    fn unresolved_source_root_hint(
        &self,
        cx: CatalogCx<'_, Self>,
        ext: &ExternalImport,
    ) -> Option<SourceRootHint> {
        dispatch_cx!(
            ext.language,
            cx,
            |pack, rcx| pack.unresolved_source_root_hint(&rcx, ext),
            None
        )
    }

    fn model_matches(&self, models: &BuiltinModels, id: ProjectModelId, path: &str) -> bool {
        #[cfg(feature = "lang-rust")]
        if id == ael_lang_rust::CARGO_MODEL_ID {
            return models.cargo.matches(path);
        }
        #[cfg(feature = "lang-go")]
        if id == ael_lang_go::GOMOD_MODEL_ID {
            return models.gomod.matches(path);
        }
        #[cfg(feature = "lang-python")]
        if id == ael_lang_python::PYPROJECT_MODEL_ID {
            return models.pyproject.matches(path);
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if id == ael_project_npm::NPM_MODEL_ID {
            return models.npm.matches(path);
        }
        #[cfg(feature = "lang-solidity")]
        if id == ael_lang_solidity::FOUNDRY_MODEL_ID {
            return models.foundry.matches(path);
        }
        let _ = (models, id, path);
        false
    }

    fn model_primary(&self, id: ProjectModelId, path: &str) -> bool {
        #[cfg(feature = "lang-rust")]
        if id == ael_lang_rust::CARGO_MODEL_ID {
            return ael_lang_rust::CargoModel
                .manifests()
                .iter()
                .any(|p| p.matches(path));
        }
        #[cfg(feature = "lang-go")]
        if id == ael_lang_go::GOMOD_MODEL_ID {
            return ael_lang_go::GoModModel
                .manifests()
                .iter()
                .any(|p| p.matches(path));
        }
        #[cfg(feature = "lang-python")]
        if id == ael_lang_python::PYPROJECT_MODEL_ID {
            return ael_lang_python::PyProjectModel
                .manifests()
                .iter()
                .any(|p| p.matches(path));
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if id == ael_project_npm::NPM_MODEL_ID {
            return ael_project_npm::NpmModel
                .manifests()
                .iter()
                .any(|p| p.matches(path));
        }
        #[cfg(feature = "lang-solidity")]
        if id == ael_lang_solidity::FOUNDRY_MODEL_ID {
            return ael_lang_solidity::FoundryModel
                .manifests()
                .iter()
                .any(|p| p.matches(path));
        }
        let _ = (id, path);
        false
    }

    fn model_root_filenames(&self) -> BTreeSet<&'static str> {
        root_filenames_of(&all_manifest_patterns())
    }

    fn model_references(&self, id: ProjectModelId, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if id == ael_project_npm::NPM_MODEL_ID {
            return ael_project_npm::NpmModel
                .referenced_manifests(path, bytes)
                .into_iter()
                .filter(|p| in_repo_scope(p))
                .collect();
        }
        let _ = (id, path, bytes);
        Vec::new()
    }

    fn model_insert_manifest(
        &self,
        models: &mut BuiltinModels,
        owners: &BTreeSet<ProjectModelId>,
        path: RepoPath,
        bytes: Arc<[u8]>,
    ) -> BTreeSet<ProjectModelId> {
        models.sources.insert(path.clone(), bytes);
        let mut changed = BTreeSet::new();
        #[cfg(feature = "lang-rust")]
        if owners.contains(&ael_lang_rust::CARGO_MODEL_ID)
            && models.cargo.insert_manifest(&models.sources, &path)
        {
            changed.insert(ael_lang_rust::CARGO_MODEL_ID);
        }
        #[cfg(feature = "lang-go")]
        if owners.contains(&ael_lang_go::GOMOD_MODEL_ID)
            && models.gomod.insert_manifest(&models.sources, &path)
        {
            changed.insert(ael_lang_go::GOMOD_MODEL_ID);
        }
        #[cfg(feature = "lang-python")]
        if owners.contains(&ael_lang_python::PYPROJECT_MODEL_ID)
            && models.pyproject.insert_manifest(&models.sources, &path)
        {
            changed.insert(ael_lang_python::PYPROJECT_MODEL_ID);
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if owners.contains(&ael_project_npm::NPM_MODEL_ID)
            && models.npm.insert_manifest(&models.sources, &path)
        {
            changed.insert(ael_project_npm::NPM_MODEL_ID);
        }
        #[cfg(feature = "lang-solidity")]
        if owners.contains(&ael_lang_solidity::FOUNDRY_MODEL_ID)
            && models.foundry.insert_manifest(&models.sources, &path)
        {
            changed.insert(ael_lang_solidity::FOUNDRY_MODEL_ID);
        }
        let _ = (owners, path);
        changed
    }

    fn model_remove_manifest(
        &self,
        models: &mut BuiltinModels,
        owners: &BTreeSet<ProjectModelId>,
        path: &str,
    ) -> BTreeSet<ProjectModelId> {
        models.sources.remove(path);
        let mut changed = BTreeSet::new();
        #[cfg(feature = "lang-rust")]
        if owners.contains(&ael_lang_rust::CARGO_MODEL_ID) && models.cargo.remove_manifest(path) {
            changed.insert(ael_lang_rust::CARGO_MODEL_ID);
        }
        #[cfg(feature = "lang-go")]
        if owners.contains(&ael_lang_go::GOMOD_MODEL_ID) && models.gomod.remove_manifest(path) {
            changed.insert(ael_lang_go::GOMOD_MODEL_ID);
        }
        #[cfg(feature = "lang-python")]
        if owners.contains(&ael_lang_python::PYPROJECT_MODEL_ID)
            && models.pyproject.remove_manifest(path)
        {
            changed.insert(ael_lang_python::PYPROJECT_MODEL_ID);
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if owners.contains(&ael_project_npm::NPM_MODEL_ID) && models.npm.remove_manifest(path) {
            changed.insert(ael_project_npm::NPM_MODEL_ID);
        }
        #[cfg(feature = "lang-solidity")]
        if owners.contains(&ael_lang_solidity::FOUNDRY_MODEL_ID)
            && models.foundry.remove_manifest(path)
        {
            changed.insert(ael_lang_solidity::FOUNDRY_MODEL_ID);
        }
        let _ = (owners, path);
        changed
    }

    fn model_fingerprint(&self, models: &BuiltinModels, id: ProjectModelId) -> [u8; 32] {
        #[cfg(feature = "lang-rust")]
        if id == ael_lang_rust::CARGO_MODEL_ID {
            return models.cargo.fingerprint();
        }
        #[cfg(feature = "lang-go")]
        if id == ael_lang_go::GOMOD_MODEL_ID {
            return models.gomod.fingerprint();
        }
        #[cfg(feature = "lang-python")]
        if id == ael_lang_python::PYPROJECT_MODEL_ID {
            return models.pyproject.fingerprint();
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if id == ael_project_npm::NPM_MODEL_ID {
            return models.npm.fingerprint();
        }
        #[cfg(feature = "lang-solidity")]
        if id == ael_lang_solidity::FOUNDRY_MODEL_ID {
            return models.foundry.fingerprint();
        }
        let _ = (models, id);
        [0; 32]
    }

    fn model_project_name(
        &self,
        models: &BuiltinModels,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Option<String> {
        let mut best: Option<ael_ast::core::NameCandidate> = None;
        let mut consider = |cand: Option<ael_ast::core::NameCandidate>| {
            if let Some(c) = cand
                && best.as_ref().is_none_or(|b| c.priority < b.priority)
            {
                best = Some(c);
            }
        };
        #[cfg(feature = "lang-rust")]
        if enabled.contains(&ael_lang_rust::CARGO_MODEL_ID) {
            consider(models.cargo.project_name());
        }
        #[cfg(feature = "lang-go")]
        if enabled.contains(&ael_lang_go::GOMOD_MODEL_ID) {
            consider(models.gomod.project_name());
        }
        #[cfg(feature = "lang-python")]
        if enabled.contains(&ael_lang_python::PYPROJECT_MODEL_ID) {
            consider(models.pyproject.project_name());
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if enabled.contains(&ael_project_npm::NPM_MODEL_ID) {
            consider(models.npm.project_name());
        }
        #[cfg(feature = "lang-solidity")]
        if enabled.contains(&ael_lang_solidity::FOUNDRY_MODEL_ID) {
            consider(models.foundry.project_name());
        }
        let _ = (models, enabled);
        best.map(|c| c.name)
    }

    fn model_build_units(
        &self,
        models: &BuiltinModels,
        enabled: &BTreeSet<ProjectModelId>,
        has_production_descendant: &dyn Fn(&str) -> bool,
    ) -> Vec<CoreBuildUnit> {
        let mut units: Vec<CoreBuildUnit> = Vec::new();
        #[cfg(feature = "lang-rust")]
        if enabled.contains(&ael_lang_rust::CARGO_MODEL_ID) {
            units.extend(models.cargo.build_units());
        }
        #[cfg(feature = "lang-go")]
        if enabled.contains(&ael_lang_go::GOMOD_MODEL_ID) {
            units.extend(models.gomod.build_units());
        }
        #[cfg(feature = "lang-python")]
        if enabled.contains(&ael_lang_python::PYPROJECT_MODEL_ID) {
            units.extend(models.pyproject.build_units());
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if enabled.contains(&ael_project_npm::NPM_MODEL_ID) {
            units.extend(models.npm.build_units());
        }
        #[cfg(feature = "lang-solidity")]
        if enabled.contains(&ael_lang_solidity::FOUNDRY_MODEL_ID) {
            units.extend(models.foundry.build_units());
        }
        let _ = (models, enabled);
        units
            .into_iter()
            .filter(|u| u.inclusion == UnitInclusion::Always || has_production_descendant(&u.root))
            .collect()
    }

    fn model_conventions(
        &self,
        models: &BuiltinModels,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Vec<Conventions> {
        let mut out = Vec::new();
        #[cfg(feature = "lang-rust")]
        if enabled.contains(&ael_lang_rust::CARGO_MODEL_ID) {
            out.push(models.cargo.conventions());
        }
        #[cfg(feature = "lang-go")]
        if enabled.contains(&ael_lang_go::GOMOD_MODEL_ID) {
            out.push(models.gomod.conventions());
        }
        #[cfg(feature = "lang-python")]
        if enabled.contains(&ael_lang_python::PYPROJECT_MODEL_ID) {
            out.push(models.pyproject.conventions());
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if enabled.contains(&ael_project_npm::NPM_MODEL_ID) {
            out.push(models.npm.conventions());
        }
        #[cfg(feature = "lang-solidity")]
        if enabled.contains(&ael_lang_solidity::FOUNDRY_MODEL_ID) {
            out.push(models.foundry.conventions());
        }
        let _ = (models, enabled);
        out
    }

    fn model_issues<'a>(
        &self,
        models: &'a BuiltinModels,
        enabled: &'a BTreeSet<ProjectModelId>,
    ) -> Vec<&'a ManifestIssue> {
        let mut out = Vec::new();
        #[cfg(feature = "lang-rust")]
        if enabled.contains(&ael_lang_rust::CARGO_MODEL_ID) {
            out.extend(models.cargo.issues());
        }
        #[cfg(feature = "lang-go")]
        if enabled.contains(&ael_lang_go::GOMOD_MODEL_ID) {
            out.extend(models.gomod.issues());
        }
        #[cfg(feature = "lang-python")]
        if enabled.contains(&ael_lang_python::PYPROJECT_MODEL_ID) {
            out.extend(models.pyproject.issues());
        }
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        if enabled.contains(&ael_project_npm::NPM_MODEL_ID) {
            out.extend(models.npm.issues());
        }
        #[cfg(feature = "lang-solidity")]
        if enabled.contains(&ael_lang_solidity::FOUNDRY_MODEL_ID) {
            out.extend(models.foundry.issues());
        }
        let _ = (models, enabled);
        out
    }
}

pub fn builtins() -> &'static Registry {
    static BUILTINS: LazyLock<Registry> = LazyLock::new(|| Registry::new(Builtins));
    &BUILTINS
}
