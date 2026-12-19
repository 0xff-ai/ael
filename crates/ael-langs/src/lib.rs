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
    LanguageDelta, LanguageId, LanguageMeta, ParsedFile, ProjectModelId, hash_schema,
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
use ael_ast::core::{Language, Slot, lower_file};
#[cfg(any(
    feature = "lang-rust",
    feature = "lang-go",
    feature = "lang-python",
    feature = "lang-typescript",
    feature = "lang-solidity"
))]
use ael_ast::core::{ModelSlot, ProjectModel};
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
    Rust(Arc<ael_lang_rust::RustFileRouting>),
    #[cfg(feature = "lang-c")]
    C(Arc<Vec<ael_lang_c::Include>>),
    #[cfg(feature = "lang-go")]
    Go(Arc<ael_lang_go::GoFile>),
    #[cfg(feature = "lang-python")]
    Python(Arc<ael_lang_python::PythonModule>),
    #[cfg(feature = "lang-typescript")]
    TypeScript(Arc<ael_lang_typescript::TypeScriptModule>),
    #[cfg(feature = "lang-csharp")]
    CSharp(Arc<Vec<String>>),
    #[cfg(feature = "lang-gdscript")]
    GdScript(Arc<Vec<String>>),
    #[cfg(feature = "lang-java")]
    Java(Arc<Vec<ael_lang_java::Target>>),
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

macro_rules! for_each_lang {
    ($cb:ident $(, $arg:tt)*) => {
        #[cfg(feature = "lang-rust")]
        $cb!(ael_lang_rust, RustLang, rust, Rust, cargo $(, $arg)*);
        #[cfg(feature = "lang-c")]
        $cb!(ael_lang_c, CLang, c, C, none $(, $arg)*);
        #[cfg(feature = "lang-typescript")]
        $cb!(ael_lang_typescript, TypeScriptLang, typescript, TypeScript, npm $(, $arg)*);
        #[cfg(feature = "lang-go")]
        $cb!(ael_lang_go, GoLang, go, Go, gomod $(, $arg)*);
        #[cfg(feature = "lang-python")]
        $cb!(ael_lang_python, PythonLang, python, Python, pyproject $(, $arg)*);
        #[cfg(feature = "lang-cuda")]
        $cb!(ael_lang_cuda, CudaLang, cuda, _, none $(, $arg)*);
        #[cfg(feature = "lang-java")]
        $cb!(ael_lang_java, JavaLang, java, Java, none $(, $arg)*);
        #[cfg(feature = "lang-csharp")]
        $cb!(ael_lang_csharp, CSharpLang, csharp, CSharp, none $(, $arg)*);
        #[cfg(feature = "lang-gdscript")]
        $cb!(ael_lang_gdscript, GdScriptLang, gdscript, GdScript, none $(, $arg)*);
        #[cfg(feature = "lang-solidity")]
        $cb!(ael_lang_solidity, SolidityLang, solidity, _, solidity $(, $arg)*);
        #[cfg(feature = "lang-luau")]
        $cb!(ael_lang_luau, LuauLang, luau, _, none $(, $arg)*);
    };
}

#[cfg_attr(
    not(any(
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
    )),
    allow(unused_macros)
)]
macro_rules! model_view {
    (none, $m:expr) => {
        ()
    };
    (solidity, $m:expr) => {
        ael_lang_solidity::SolidityModels {
            foundry: $m.foundry.loaded(),
            npm: $m.npm.loaded(),
        }
    };
    ($field:ident, $m:expr) => {
        $m.$field.loaded()
    };
}

macro_rules! for_each_model {
    ($cb:ident $(, $arg:tt)*) => {
        #[cfg(feature = "lang-rust")]
        $cb!(ael_lang_rust::CARGO_MODEL_ID, ael_lang_rust::CargoModel, cargo $(, $arg)*);
        #[cfg(feature = "lang-go")]
        $cb!(ael_lang_go::GOMOD_MODEL_ID, ael_lang_go::GoModModel, gomod $(, $arg)*);
        #[cfg(feature = "lang-python")]
        $cb!(ael_lang_python::PYPROJECT_MODEL_ID, ael_lang_python::PyProjectModel, pyproject $(, $arg)*);
        #[cfg(any(feature = "lang-typescript", feature = "lang-solidity"))]
        $cb!(ael_project_npm::NPM_MODEL_ID, ael_project_npm::NpmModel, npm $(, $arg)*);
        #[cfg(feature = "lang-solidity")]
        $cb!(ael_lang_solidity::FOUNDRY_MODEL_ID, ael_lang_solidity::FoundryModel, foundry $(, $arg)*);
    };
}

#[cfg_attr(
    not(any(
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
    )),
    allow(unused_macros)
)]
macro_rules! wrap_data {
    (_, $p:expr) => {
        $p.map_data(|_| Arc::new(FileData::Empty))
    };
    ($var:ident, $p:expr) => {
        $p.map_data(|d| Arc::new(FileData::$var(d)))
    };
}

#[cfg_attr(
    not(any(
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
    )),
    allow(unused_macros)
)]
macro_rules! unwrap_data {
    (_, $d:expr) => {
        Arc::new(())
    };
    ($var:ident, $d:expr) => {{
        let FileData::$var(inner) = $d.as_ref() else {
            unreachable!()
        };
        inner.clone()
    }};
}

macro_rules! dispatch_cx {
    ($lang:expr, $cx:expr, |$pack:ident, $rcx:ident| $body:expr, $default:expr) => {{
        let _lang = $lang;
        let _cx = $cx;
        macro_rules! _arm {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $mv:ident) => {
                if _lang == $krate::ID {
                    let $pack = $krate::$ty;
                    let $rcx = _cx.slots.$slot.cx_from(_cx, model_view!($mv, _cx.models));
                    return $body;
                }
            };
        }
        for_each_lang!(_arm);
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
    allow(unused_macros, unused_mut, unused_variables)
)]
impl Catalog for Builtins {
    type FileData = FileData;
    type Slots = LangSlots;
    type Models = BuiltinModels;

    fn schema(&self) -> CatalogSchema {
        let mut languages: Vec<&'static LanguageMeta> = Vec::new();
        let mut language_models: BTreeMap<LanguageId, &'static [ProjectModelId]> = BTreeMap::new();
        macro_rules! push_lang {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $models:expr) => {
                languages.push(&$krate::META);
                let ms = $krate::$ty.models();
                if !ms.is_empty() {
                    language_models.insert($krate::ID, ms);
                }
            };
        }
        for_each_lang!(push_lang);

        let mut manifests: Vec<ManifestPattern> = Vec::new();
        macro_rules! push_manifests {
            ($id:path, $model:path, $field:ident) => {
                manifests.extend_from_slice($model.manifests());
            };
        }
        for_each_model!(push_manifests);

        let fingerprint = hash_schema(&languages, &language_models, &manifests);
        CatalogSchema {
            languages,
            language_models,
            manifests,
            fingerprint,
        }
    }

    fn parse(&self, lang: LanguageId, file: &RepoPath, bytes: &[u8]) -> ParsedFile<FileData> {
        macro_rules! parse_arm {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $mv:ident) => {
                if lang == $krate::ID {
                    return wrap_data!($var, lower_file(&$krate::$ty, file, bytes));
                }
            };
        }
        for_each_lang!(parse_arm);
        let _ = (file, bytes);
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
        macro_rules! insert_arm {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $models:expr) => {
                if lang == $krate::ID {
                    slots
                        .$slot
                        .insert_with(&$krate::$ty, file, tier, unwrap_data!($var, data));
                    return;
                }
            };
        }
        for_each_lang!(insert_arm);
        let _ = (slots, file, tier, data);
    }

    fn remove(&self, slots: &mut LangSlots, lang: LanguageId, file: &RepoPath) {
        macro_rules! remove_arm {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $models:expr) => {
                if lang == $krate::ID {
                    slots.$slot.remove_with(&$krate::$ty, file);
                    return;
                }
            };
        }
        for_each_lang!(remove_arm);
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
        macro_rules! same_arm {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $models:expr) => {
                same &= a.$slot.same(&b.$slot);
            };
        }
        for_each_lang!(same_arm);
        let _ = (a, b);
        same
    }

    fn watches_provider(&self, lang: LanguageId, provider: Option<LanguageId>) -> bool {
        macro_rules! watch_arm {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $models:expr) => {
                if lang == $krate::ID {
                    return $krate::$ty.watches_provider(provider);
                }
            };
        }
        for_each_lang!(watch_arm);
        provider == Some(lang)
    }

    fn impact_since(
        &self,
        lang: LanguageId,
        before: CatalogCx<'_, Self>,
        after: CatalogCx<'_, Self>,
        delta: &LanguageDelta,
    ) -> Impact {
        macro_rules! impact_arm {
            ($krate:ident, $ty:ident, $slot:ident, $var:tt, $mv:ident) => {
                if lang == $krate::ID {
                    let b = before
                        .slots
                        .$slot
                        .cx_from(before, model_view!($mv, before.models));
                    let a = after
                        .slots
                        .$slot
                        .cx_from(after, model_view!($mv, after.models));
                    return ael_ast::core::language::impact_since(&$krate::$ty, &b, &a, delta);
                }
            };
        }
        for_each_lang!(impact_arm);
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
        macro_rules! match_arm {
            ($id:path, $model:path, $field:ident) => {
                if id == $id {
                    return models.$field.matches(path);
                }
            };
        }
        for_each_model!(match_arm);
        false
    }

    fn model_references(&self, id: ProjectModelId, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        macro_rules! ref_arm {
            ($id:path, $model:path, $field:ident) => {
                if id == $id {
                    return $model
                        .referenced_manifests(path, bytes)
                        .into_iter()
                        .filter(|p| ael_ast::in_repo_scope(p))
                        .collect();
                }
            };
        }
        for_each_model!(ref_arm);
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
        macro_rules! insert_arm {
            ($id:path, $model:path, $field:ident) => {
                if owners.contains(&$id) && models.$field.insert_manifest(&models.sources, &path) {
                    changed.insert($id);
                }
            };
        }
        for_each_model!(insert_arm);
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
        macro_rules! remove_arm {
            ($id:path, $model:path, $field:ident) => {
                if owners.contains(&$id) && models.$field.remove_manifest(path) {
                    changed.insert($id);
                }
            };
        }
        for_each_model!(remove_arm);
        changed
    }

    fn model_fingerprint(&self, models: &BuiltinModels, id: ProjectModelId) -> [u8; 32] {
        macro_rules! fp_arm {
            ($id:path, $model:path, $field:ident) => {
                if id == $id {
                    return models.$field.fingerprint();
                }
            };
        }
        for_each_model!(fp_arm);
        [0; 32]
    }

    fn model_project_name(
        &self,
        models: &BuiltinModels,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Option<String> {
        let mut best: Option<ael_ast::core::NameCandidate> = None;
        macro_rules! name_arm {
            ($id:path, $model:path, $field:ident) => {
                if enabled.contains(&$id)
                    && let Some(c) = models.$field.project_name()
                    && best.as_ref().is_none_or(|b| c.priority < b.priority)
                {
                    best = Some(c);
                }
            };
        }
        for_each_model!(name_arm);
        best.map(|c| c.name)
    }

    fn model_build_units(
        &self,
        models: &BuiltinModels,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Vec<CoreBuildUnit> {
        let mut units = Vec::new();
        macro_rules! unit_arm {
            ($id:path, $model:path, $field:ident) => {
                if enabled.contains(&$id) {
                    units.extend(models.$field.build_units());
                }
            };
        }
        for_each_model!(unit_arm);
        units
    }

    fn model_conventions(
        &self,
        models: &BuiltinModels,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Vec<Conventions> {
        let mut out = Vec::new();
        macro_rules! conv_arm {
            ($id:path, $model:path, $field:ident) => {
                if enabled.contains(&$id) {
                    out.push(models.$field.conventions());
                }
            };
        }
        for_each_model!(conv_arm);
        out
    }

    fn model_issues<'a>(
        &self,
        models: &'a BuiltinModels,
        enabled: &'a BTreeSet<ProjectModelId>,
    ) -> Vec<&'a ManifestIssue> {
        let mut out = Vec::new();
        macro_rules! issue_arm {
            ($id:path, $model:path, $field:ident) => {
                if enabled.contains(&$id) {
                    out.extend(models.$field.issues());
                }
            };
        }
        for_each_model!(issue_arm);
        out
    }
}

pub fn builtins() -> &'static Registry {
    static BUILTINS: LazyLock<Registry> = LazyLock::new(|| Registry::new(Builtins));
    &BUILTINS
}
