//! Single-authority language and project-model [`Registry`] and bound [`EnabledCatalog`].

use std::any::Any;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use crate::RepoPath;
use crate::core::id::{LanguageId, ProjectModelId};
use crate::core::import::ImportRef;
use crate::core::language::Language;
use crate::core::project_model::{ProjectModel, ProjectModels};
use crate::model::{LanguageCapabilities, LanguageMaturity};
use crate::query::{extract_comment_labels_from_tree, parse_tree};
use crate::resolve::{FileFlags, LowerIssue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolConfigIgnore {
    pub host_language: &'static str,
    pub file_stem: &'static str,
}

impl ToolConfigIgnore {
    pub const fn new(host_language: &'static str, file_stem: &'static str) -> Self {
        Self {
            host_language,
            file_stem,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoreLanguageConventions {
    pub sibling_test_suffixes: &'static [&'static str],
    pub test_globs: &'static [&'static str],
    pub auto_ignore_dirs: &'static [&'static str],
    pub auto_ignore_file_suffixes: &'static [&'static str],
    pub auto_ignore_tool_configs: &'static [ToolConfigIgnore],
}

impl CoreLanguageConventions {
    pub const EMPTY: Self = Self {
        sibling_test_suffixes: &[],
        test_globs: &[],
        auto_ignore_dirs: &[],
        auto_ignore_file_suffixes: &[],
        auto_ignore_tool_configs: &[],
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageMeta {
    pub id: LanguageId,
    pub display_name: &'static str,
    pub code_fence_tag: &'static str,
    pub extensions: &'static [&'static str],
    pub exact_filenames: &'static [&'static str],
    pub dir_entry_suffixes: &'static [&'static str],
    pub accepts_dot_anchor_separator: bool,
    pub accepts_source_roots: bool,
    pub collapse_build_variants: bool,
    pub label_comment_forms: &'static [&'static str],
    pub notes: &'static [&'static str],
    pub capabilities: LanguageCapabilities,
    pub conventions: CoreLanguageConventions,
    pub maturity: LanguageMaturity,
}

impl LanguageMeta {
    pub const fn is_default_enabled(&self) -> bool {
        matches!(self.maturity, LanguageMaturity::Stable)
    }

    pub fn matches_path(&self, path: &Path) -> bool {
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && self.exact_filenames.contains(&name)
        {
            return true;
        }
        extension(path)
            .is_some_and(|ext| self.extensions.iter().any(|x| x.eq_ignore_ascii_case(&ext)))
    }

    /// Intrinsic single-file test classification using universal path rules and this language's `test_globs`.
    pub fn is_test_path(&'static self, path: &Path) -> bool {
        use std::sync::{LazyLock, RwLock};
        type FilterKey = (&'static str, usize, usize);
        static FILTERS: LazyLock<RwLock<BTreeMap<FilterKey, Arc<crate::IgnoreFilter>>>> =
            LazyLock::new(|| RwLock::new(BTreeMap::new()));

        if crate::query::path_is_test_or_bench(path) {
            return true;
        }
        if path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.ends_with(".test") || stem.ends_with(".spec"))
        {
            return true;
        }
        if self.conventions.test_globs.is_empty() {
            return false;
        }
        let key = (
            self.id.as_str(),
            self.conventions.test_globs.as_ptr() as usize,
            self.conventions.test_globs.len(),
        );
        let filter = if let Some(found) = FILTERS.read().unwrap().get(&key).cloned() {
            found
        } else {
            let mut patterns = Vec::new();
            for &pat in self.conventions.test_globs {
                if !patterns.iter().any(|p| p == pat) {
                    patterns.push(pat.to_owned());
                }
            }
            let built = Arc::new(crate::IgnoreFilter::new(patterns));
            FILTERS.write().unwrap().insert(key, built.clone());
            built
        };
        let lossy = path.to_string_lossy();
        let norm = crate::normalize_repo_path(&lossy);
        filter.is_ignored(&norm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogBindError {
    #[error("unknown experimental language `lang:{0}`")]
    UnknownLanguage(String),
    #[error("extension `.{extension}` is claimed by both `{first}` and `{second}`")]
    DuplicateExtension {
        extension: &'static str,
        first: LanguageId,
        second: LanguageId,
    },
    #[error("exact filename `{filename}` is claimed by both `{first}` and `{second}`")]
    DuplicateFilename {
        filename: &'static str,
        first: LanguageId,
        second: LanguageId,
    },
}

/// Content-hashable erased parse output tied to a specific [`Registry`] instance.
#[derive(Clone)]
pub struct ErasedParse {
    pub file: RepoPath,
    pub language: LanguageId,
    pub flags: FileFlags,
    pub digest: blake3::Hash,
    pub spans: Arc<[crate::SymbolSpan]>,
    pub labels: Arc<[crate::LabelSpan]>,
    pub issues: Vec<LowerIssue>,
    pub(crate) registry_id: Arc<()>,
    pub(crate) data: Arc<dyn std::any::Any + Send + Sync>,
}

#[derive(Default)]
pub struct RegistryBuilder {
    identity: Arc<()>,
    slots: Vec<Box<dyn ErasedLang>>,
    models: ProjectModels,
}

impl RegistryBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn model<M: ProjectModel>(&mut self, model: M) {
        self.models.register(model)
    }

    pub fn shared_model<M: ProjectModel>(&mut self, model: M) {
        self.models.register_shared(model)
    }

    pub fn language<L: Language>(&mut self, language: L) {
        assert!(
            !self.slots.iter().any(|s| s.meta().id == language.meta().id),
            "duplicate language"
        );
        self.slots.push(Box::new(LangSlot {
            identity: self.identity.clone(),
            lang: Arc::new(language),
            state: L::State::default(),
            data: BTreeMap::new(),
        }))
    }

    pub fn build(self) -> Registry {
        for s in &self.slots {
            for &id in s.models() {
                assert!(self.models.contains(id), "missing model {id}");
            }
        }
        Registry {
            slots: self.slots,
            models: self.models,
        }
    }
}

pub struct Registry {
    slots: Vec<Box<dyn ErasedLang>>,
    models: ProjectModels,
}

impl Registry {
    /// Construct an empty in-memory [`crate::SymbolIndex`].
    #[must_use]
    pub fn new_index(&'static self) -> crate::SymbolIndex {
        crate::SymbolIndex::new(self)
    }

    /// Build a [`crate::SymbolIndex`] from `repo_root` with `ignore_paths`.
    #[must_use]
    pub fn build_index(
        &'static self,
        repo_root: &Path,
        ignore_paths: &[String],
    ) -> crate::SymbolIndex {
        let config = self.config_from_ignore_patterns(ignore_paths);
        crate::SymbolIndex::build_with_config(repo_root, &config)
    }

    /// Default [`crate::IndexConfig`].
    #[must_use]
    pub fn default_config(&'static self) -> crate::IndexConfig {
        crate::IndexConfig::new(self)
    }

    /// Construct an [`crate::IndexConfig`] from `ignore`.
    #[must_use]
    pub fn config_from_ignore_filter(
        &'static self,
        ignore: crate::IgnoreFilter,
    ) -> crate::IndexConfig {
        crate::IndexConfig::from_ignore_filter_in(self, ignore)
    }

    /// Construct an [`crate::IndexConfig`] from `patterns`.
    #[must_use]
    pub fn config_from_ignore_patterns(&'static self, patterns: &[String]) -> crate::IndexConfig {
        crate::IndexConfig::from_ignore_patterns_in(self, patterns)
    }

    /// Default stable [`crate::EnabledLanguages`].
    #[must_use]
    pub fn default_languages(&'static self) -> crate::EnabledLanguages {
        crate::EnabledLanguages {
            registry: self,
            catalog: self.bind(&BTreeSet::new()).expect("valid stable catalog"),
        }
    }

    /// Bind stable languages plus `requested` experimental language IDs.
    pub fn bind_languages(
        &'static self,
        requested: &BTreeSet<String>,
    ) -> Result<crate::EnabledLanguages, CatalogBindError> {
        self.bind(requested).map(|catalog| crate::EnabledLanguages {
            registry: self,
            catalog,
        })
    }

    /// Select an explicit set of [`LanguageId`]s.
    pub fn select_languages(
        &'static self,
        selected: BTreeSet<LanguageId>,
    ) -> Result<crate::EnabledLanguages, CatalogBindError> {
        self.select(selected)
            .map(|catalog| crate::EnabledLanguages {
                registry: self,
                catalog,
            })
    }

    /// Derive conventions from the registered language packs.
    #[must_use]
    pub fn default_conventions(&'static self) -> crate::EffectiveConventions {
        crate::EffectiveConventions::for_registry(self)
    }

    /// Load only manifest policy inputs under `root`.
    #[must_use]
    pub fn manifests_only(&'static self, root: &Path) -> (crate::SymbolIndex, crate::RepoFiles) {
        crate::SymbolIndex::manifests_only_in(root, self)
    }

    /// Infer a root project name from root manifests in `source`.
    #[must_use]
    pub fn root_project_name(&'static self, source: &crate::DirSource) -> Option<String> {
        crate::SymbolIndex::root_project_name_in(source, self)
    }

    /// Parse a raw inventory path, rejecting non-UTF-8 source/manifest paths.
    pub fn inventory_entry(
        &self,
        bytes: &[u8],
    ) -> Result<Option<RepoPath>, crate::InvalidRepoPath> {
        RepoPath::inventory_entry_in(bytes, self)
    }

    /// Classify a repository-relative path without touching the filesystem.
    #[must_use]
    pub fn classify_repo_path(&'static self, file: &str) -> crate::RepoFileKind {
        let path = Path::new(file);
        let Some(meta) = self.language_for_path(path) else {
            return crate::RepoFileKind::Other;
        };
        if meta.is_test_path(path) {
            crate::RepoFileKind::Test(meta.id)
        } else {
            crate::RepoFileKind::Source(meta.id)
        }
    }

    /// Enumerate all in-scope repository files under `repo_root`.
    #[must_use]
    pub fn repo_files(&'static self, repo_root: &Path) -> crate::RepoFiles {
        use crate::SourceSet as _;
        crate::DirSource::with_registry(repo_root, self)
            .repo_files()
            .unwrap_or_default()
    }

    /// Return whether `file` is an in-scope source file.
    #[must_use]
    pub fn supported_source(&self, file: &str) -> bool {
        crate::in_repo_scope(file)
            && self
                .language_for_path(Path::new(file))
                .is_some_and(LanguageMeta::is_default_enabled)
    }

    /// Whether `path` matches an auto-ignore rule owned by an enabled adapter.
    #[must_use]
    pub fn auto_ignored(&self, path: &str, enabled: impl Fn(LanguageId) -> bool) -> bool {
        let Some(host) = self.language_for_path(Path::new(path)) else {
            return false;
        };
        if !enabled(host.id) {
            return false;
        }
        let name = path.rsplit('/').next().unwrap();
        let Some((stem, _)) = name.rsplit_once('.') else {
            return false;
        };
        host.conventions
            .auto_ignore_file_suffixes
            .iter()
            .any(|suffix| name.ends_with(suffix))
            || self.languages().any(|meta| {
                meta.conventions
                    .auto_ignore_tool_configs
                    .iter()
                    .any(|rule| rule.host_language == host.id.as_str() && rule.file_stem == stem)
                    && enabled(meta.id)
            })
    }

    /// Look up [`LanguageMeta`] for a [`LanguageId`].
    ///
    /// # Panics
    /// Panics if `id` is not registered.
    #[must_use]
    pub fn meta_expect(&self, id: LanguageId) -> &'static LanguageMeta {
        self.meta(id)
            .unwrap_or_else(|| panic!("unknown language `{id}`"))
    }

    pub fn lower(&self, path: &RepoPath, bytes: &[u8]) -> Option<ErasedParse> {
        let meta = self.language_for_path(Path::new(path.as_str()))?;
        Some(self.parse(meta.id, path, bytes))
    }

    pub fn languages(&self) -> impl Iterator<Item = &'static LanguageMeta> + '_ {
        self.slots.iter().map(|s| s.meta())
    }

    pub fn meta(&self, id: LanguageId) -> Option<&'static LanguageMeta> {
        self.languages().find(|m| m.id == id)
    }

    pub fn language_id(&self, raw: &str) -> Option<LanguageId> {
        self.languages().map(|m| m.id).find(|id| id.as_str() == raw)
    }

    pub fn matches_manifest(&self, path: &str) -> bool {
        self.models.matches_manifest(path)
    }

    pub fn matches_manifest_for(&self, path: &str, enabled: &crate::EnabledLanguages) -> bool {
        enabled
            .catalog
            .enabled_models()
            .iter()
            .any(|id| self.models.matches(*id, path))
    }
    pub fn recognizes_path(&self, path: &Path) -> bool {
        self.language_for_path(path).is_some()
    }

    pub fn language_for_path(&self, path: &Path) -> Option<&'static LanguageMeta> {
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Some(meta) = self.languages().find(|m| m.exact_filenames.contains(&name))
        {
            return Some(meta);
        }
        let ext = extension(path)?;
        self.languages()
            .find(|m| m.extensions.iter().any(|x| x.eq_ignore_ascii_case(&ext)))
    }

    /// Bind stable defaults plus explicit experimental language gates.
    pub fn bind(
        &self,
        experimental: &BTreeSet<String>,
    ) -> Result<EnabledCatalog, CatalogBindError> {
        let mut ids: BTreeSet<_> = self
            .languages()
            .filter(|m| m.maturity == LanguageMaturity::Stable)
            .map(|m| m.id)
            .collect();
        for name in experimental {
            ids.insert(
                self.language_id(name)
                    .ok_or_else(|| CatalogBindError::UnknownLanguage(name.clone()))?,
            );
        }
        self.select(ids)
    }

    pub fn select(&self, ids: BTreeSet<LanguageId>) -> Result<EnabledCatalog, CatalogBindError> {
        if let Some(id) = ids.iter().find(|&&id| self.meta(id).is_none()) {
            return Err(CatalogBindError::UnknownLanguage(id.to_string()));
        }
        let mut catalog = EnabledCatalog {
            registry_fingerprint: self.fingerprint(),
            all_languages: self.languages().collect(),
            active: ids,
            ..Default::default()
        };
        for slot in &self.slots {
            let meta = slot.meta();
            let second = meta.id;
            if !catalog.contains(second) {
                continue;
            }
            catalog.metadata.insert(second, meta);
            catalog.models.extend(slot.models());
            for &extension in meta.extensions {
                let key = extension.to_ascii_lowercase();
                if let Some(first) = catalog.by_extension.insert(key, second) {
                    return Err(CatalogBindError::DuplicateExtension {
                        extension,
                        first,
                        second,
                    });
                }
            }
            for &filename in meta.exact_filenames {
                if let Some(first) = catalog.by_filename.insert(filename, second) {
                    return Err(CatalogBindError::DuplicateFilename {
                        filename,
                        first,
                        second,
                    });
                }
            }
        }
        Ok(catalog)
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        for s in &self.slots {
            h.update(format!("{:?}{:?}", s.meta(), s.models()).as_bytes());
        }
        self.models.hash_schema(&mut h);
        *h.finalize().as_bytes()
    }

    pub fn project_models(&self) -> ProjectModels {
        self.models.clone()
    }

    pub fn parse(&self, lang: LanguageId, path: &RepoPath, bytes: &[u8]) -> ErasedParse {
        self.slots
            .iter()
            .find(|s| s.meta().id == lang)
            .unwrap()
            .parse(path, bytes)
    }

    pub fn extract_file(
        &self,
        path: &Path,
        source: &str,
    ) -> (Vec<crate::SymbolSpan>, Vec<crate::LabelSpan>) {
        let Some(meta) = self.language_for_path(path) else {
            return Default::default();
        };
        let parsed = self.parse(meta.id, &RepoPath::from_path(path), source.as_bytes());
        (parsed.spans.to_vec(), parsed.labels.to_vec())
    }

    pub fn extract_symbols(&self, path: &Path, source: &str) -> Vec<crate::SymbolSpan> {
        self.extract_file(path, source).0
    }

    pub fn extract_labels(&self, path: &Path, source: &str) -> Vec<crate::LabelSpan> {
        self.extract_file(path, source).1
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct EnabledCatalog {
    pub(crate) registry_fingerprint: [u8; 32],
    pub(crate) all_languages: Vec<&'static LanguageMeta>,
    pub(crate) metadata: BTreeMap<LanguageId, &'static LanguageMeta>,
    active: BTreeSet<LanguageId>,
    by_filename: BTreeMap<&'static str, LanguageId>,
    by_extension: BTreeMap<String, LanguageId>,
    models: BTreeSet<ProjectModelId>,
}

impl EnabledCatalog {
    pub fn contains(&self, id: LanguageId) -> bool {
        self.active.contains(&id)
    }

    pub fn registered_meta(&self, raw: &str) -> Option<&'static LanguageMeta> {
        self.all_languages
            .iter()
            .copied()
            .find(|m| m.id.as_str() == raw)
    }

    pub fn registered_for_path(&self, path: &Path) -> Option<&'static LanguageMeta> {
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Some(&meta) = self
                .all_languages
                .iter()
                .find(|m| m.exact_filenames.contains(&name))
        {
            return Some(meta);
        }
        let ext = extension(path)?;
        self.all_languages
            .iter()
            .copied()
            .find(|m| m.extensions.iter().any(|x| x.eq_ignore_ascii_case(&ext)))
    }

    pub fn for_path(&self, path: &Path) -> Option<LanguageId> {
        self.by_filename
            .get(path.file_name()?.to_str()?)
            .or_else(|| self.by_extension.get(&extension(path)?))
            .copied()
    }

    pub fn languages(&self) -> &BTreeSet<LanguageId> {
        &self.active
    }

    pub fn enabled_models(&self) -> &BTreeSet<ProjectModelId> {
        &self.models
    }
}

use super::import::ExternalImport;
use super::language::{CoreFileView, Impact, LanguageDelta, ResolveCx};
use crate::model::{SourceRootHint, SymbolSpan, TypeOnlyOrigin};
use crate::resolve::{ResolutionOutcome, Tier};
fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

impl Registry {
    pub(crate) fn new_slots(&self) -> BTreeMap<LanguageId, Box<dyn ErasedLang>> {
        self.slots
            .iter()
            .map(|s| (s.meta().id, s.clone_box()))
            .collect()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SlotView<'a> {
    pub files: &'a dyn CoreFileView,
    pub models: &'a ProjectModels,
    pub roots: &'a [RepoPath],
    pub checkout_root: Option<&'a Path>,
}

struct LangSlot<L: Language> {
    identity: Arc<()>,
    lang: Arc<L>,
    state: L::State,
    data: BTreeMap<RepoPath, (Tier, Arc<L::FileData>)>,
}
impl<L: Language> LangSlot<L> {
    fn cx<'a>(&'a self, v: SlotView<'a>) -> ResolveCx<'a, L> {
        ResolveCx {
            state: &self.state,
            file_data: &self.data,
            files: v.files,
            models: v.models.scoped(self.lang.meta().id, self.lang.models()),
            roots: v.roots,
            checkout_root: v.checkout_root,
        }
    }
}
pub(crate) trait ErasedLang: Any + Send + Sync {
    fn meta(&self) -> &'static LanguageMeta;
    fn models(&self) -> &'static [ProjectModelId];
    fn clone_box(&self) -> Box<dyn ErasedLang>;
    fn parse(&self, path: &RepoPath, bytes: &[u8]) -> ErasedParse;
    fn insert_erased(&mut self, p: &ErasedParse, tier: Tier);
    fn remove(&mut self, file: &RepoPath);
    fn same(&self, other: &dyn ErasedLang) -> bool;
    fn watches_provider(&self, id: Option<LanguageId>) -> bool;
    fn invalidate_models(&mut self);
    fn production_files_changed(&mut self);
    fn impact_since(
        &self,
        old: &dyn ErasedLang,
        before: SlotView,
        after: SlotView,
        delta: &LanguageDelta,
    ) -> Impact;
    fn resolve(&self, v: SlotView, item: &SymbolSpan, import: &ImportRef) -> ResolutionOutcome;
    fn resolve_for_scan(
        &self,
        v: SlotView,
        item: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome;
    fn probes_during_resolve(&self) -> bool;
    fn probe_candidates(&self, v: SlotView, item: &SymbolSpan) -> Vec<String>;
    fn import_names(&self, v: SlotView, item: &SymbolSpan) -> Option<BTreeSet<String>>;
    fn import_type_only_origin(&self, v: SlotView, item: &SymbolSpan) -> TypeOnlyOrigin;
    fn unresolved_source_root_hint(
        &self,
        v: SlotView,
        item: &ExternalImport,
    ) -> Option<SourceRootHint>;
}
impl<L: Language> ErasedLang for LangSlot<L> {
    fn meta(&self) -> &'static LanguageMeta {
        self.lang.meta()
    }
    fn models(&self) -> &'static [ProjectModelId] {
        self.lang.models()
    }
    fn clone_box(&self) -> Box<dyn ErasedLang> {
        Box::new(Self {
            identity: self.identity.clone(),
            lang: self.lang.clone(),
            state: self.state.clone(),
            data: self.data.clone(),
        })
    }
    fn parse(&self, file: &RepoPath, bytes: &[u8]) -> ErasedParse {
        let meta = self.meta();
        let source = String::from_utf8_lossy(bytes);
        let path = Path::new(file.as_str());
        let mut flags = if meta.is_test_path(path) {
            FileFlags::TEST
        } else {
            FileFlags::EMPTY
        };
        let mut issues = Vec::new();
        if matches!(source, Cow::Owned(_)) {
            issues.push(LowerIssue {
                file: file.clone(),
                message: "Invalid UTF-8 bytes were replaced during source analysis".into(),
            });
        }
        let (mut spans, labels, data) =
            if let Some(tree) = parse_tree(&self.lang.grammar(path), &source) {
                let extracted = self.lang.extract(file, &source, &tree);
                flags.insert(extracted.flags);
                let labels = extract_comment_labels_from_tree(
                    tree.root_node(),
                    path,
                    &source,
                    self.lang.syntax(),
                );
                (extracted.spans, labels, extracted.data)
            } else {
                issues.push(LowerIssue {
                    file: file.clone(),
                    message: "Tree-sitter returned no syntax tree".into(),
                });
                (Vec::new(), Vec::new(), L::FileData::default())
            };
        for span in &mut spans {
            span.bind_language(meta);
        }
        ErasedParse {
            file: file.clone(),
            language: meta.id,
            flags,
            digest: blake3::hash(bytes),
            spans: spans.into(),
            labels: labels.into(),
            issues,
            registry_id: self.identity.clone(),
            data: Arc::new(data),
        }
    }
    fn insert_erased(&mut self, p: &ErasedParse, tier: Tier) {
        assert!(
            Arc::ptr_eq(&self.identity, &p.registry_id),
            "foreign registry"
        );
        assert_eq!(p.language, self.meta().id);
        let data = p.data.clone().downcast::<L::FileData>().unwrap();
        self.remove(&p.file);
        self.lang.insert(&mut self.state, &p.file, tier, &data);
        self.data.insert(p.file.clone(), (tier, data));
    }
    fn remove(&mut self, file: &RepoPath) {
        if let Some((tier, data)) = self.data.remove(file) {
            self.lang.remove(&mut self.state, file, tier, &data);
        }
    }
    fn same(&self, other: &dyn ErasedLang) -> bool {
        (other as &dyn Any).downcast_ref::<Self>().is_some_and(|o| {
            Arc::ptr_eq(&self.lang, &o.lang)
                && self.data.len() == o.data.len()
                && self
                    .data
                    .iter()
                    .zip(&o.data)
                    .all(|((pa, (ta, da)), (pb, (tb, db)))| {
                        pa == pb && ta == tb && (Arc::ptr_eq(da, db) || da == db)
                    })
                && self.lang.same_state(&self.state, &o.state)
        })
    }
    fn watches_provider(&self, id: Option<LanguageId>) -> bool {
        self.lang.watches_provider(id)
    }
    fn invalidate_models(&mut self) {
        self.lang.invalidate_models(&mut self.state)
    }
    fn production_files_changed(&mut self) {
        self.lang.production_files_changed(&mut self.state)
    }
    fn impact_since(
        &self,
        old: &dyn ErasedLang,
        before: SlotView,
        after: SlotView,
        delta: &LanguageDelta,
    ) -> Impact {
        let old = (old as &dyn Any).downcast_ref::<Self>().unwrap();
        assert!(Arc::ptr_eq(&self.lang, &old.lang));
        self.lang
            .impact_since(&old.cx(before), &self.cx(after), delta)
    }
    fn resolve(&self, v: SlotView, item: &SymbolSpan, import: &ImportRef) -> ResolutionOutcome {
        self.lang.resolve(&self.cx(v), item, import)
    }
    fn resolve_for_scan(
        &self,
        v: SlotView,
        item: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        self.lang.resolve_for_scan(&self.cx(v), item, import)
    }
    fn probes_during_resolve(&self) -> bool {
        self.lang.probes_during_resolve()
    }
    fn probe_candidates(&self, v: SlotView, item: &SymbolSpan) -> Vec<String> {
        self.lang.probe_candidates(&self.cx(v), item)
    }
    fn import_names(&self, v: SlotView, item: &SymbolSpan) -> Option<BTreeSet<String>> {
        self.lang.import_names(&self.cx(v), item)
    }
    fn import_type_only_origin(&self, v: SlotView, item: &SymbolSpan) -> TypeOnlyOrigin {
        self.lang.import_type_only_origin(&self.cx(v), item)
    }
    fn unresolved_source_root_hint(
        &self,
        v: SlotView,
        item: &ExternalImport,
    ) -> Option<SourceRootHint> {
        self.lang.unresolved_source_root_hint(&self.cx(v), item)
    }
}
impl Clone for Box<dyn ErasedLang> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}
