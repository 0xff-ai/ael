//! Zero-erasure language catalog contract, static metadata schema, and [`Registry`] wrapper.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use crate::RepoPath;
use crate::core::id::{LanguageId, ProjectModelId};
use crate::core::import::{ExternalImport, ImportRef};
use crate::core::language::{CoreFileView, Impact, Language, LanguageDelta, ResolveCx};
use crate::core::project_model::{
    Conventions, CoreBuildUnit, ManifestIssue, ManifestPattern, ManifestSet, ModelSlot,
    ProjectModel,
};
use crate::model::{
    LabelSpan, LanguageCapabilities, LanguageMaturity, SourceRootHint, SymbolSpan, TypeOnlyOrigin,
};
use crate::query::{extract_comment_labels_from_tree, parse_tree};
use crate::resolve::{FileFlags, LowerIssue, ResolutionOutcome, Tier};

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

/// Static descriptor for a language pack.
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

/// Content-hashable, strongly typed single-file parse output cached across revisions.
pub struct ParsedFile<F> {
    pub file: RepoPath,
    pub language: LanguageId,
    pub flags: FileFlags,
    pub digest: blake3::Hash,
    pub spans: Arc<[SymbolSpan]>,
    pub labels: Arc<[LabelSpan]>,
    pub issues: Vec<LowerIssue>,
    pub data: Arc<F>,
}

impl<F> Clone for ParsedFile<F> {
    fn clone(&self) -> Self {
        Self {
            file: self.file.clone(),
            language: self.language,
            flags: self.flags,
            digest: self.digest,
            spans: self.spans.clone(),
            labels: self.labels.clone(),
            issues: self.issues.clone(),
            data: self.data.clone(),
        }
    }
}

/// Strongly typed per-language state and per-file routing data slot.
pub struct Slot<S, F> {
    pub state: S,
    pub data: BTreeMap<RepoPath, (Tier, Arc<F>)>,
}

impl<S: Clone, F> Clone for Slot<S, F> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
            data: self.data.clone(),
        }
    }
}

impl<S: Default, F> Default for Slot<S, F> {
    fn default() -> Self {
        Self {
            state: S::default(),
            data: BTreeMap::new(),
        }
    }
}

impl<S, F: PartialEq> Slot<S, F> {
    pub fn insert_with<L>(&mut self, lang: &L, file: &RepoPath, tier: Tier, data: Arc<F>)
    where
        L: Language<State = S, FileData = F>,
    {
        self.remove_with(lang, file);
        lang.insert(&mut self.state, file, tier, &data);
        self.data.insert(file.clone(), (tier, data));
    }

    pub fn remove_with<L>(&mut self, lang: &L, file: &RepoPath)
    where
        L: Language<State = S, FileData = F>,
    {
        if let Some((tier, data)) = self.data.remove(file) {
            lang.remove(&mut self.state, file, tier, &data);
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        self.data.len() == other.data.len()
            && self
                .data
                .iter()
                .zip(&other.data)
                .all(|((pa, (ta, da)), (pb, (tb, db)))| {
                    pa == pb && ta == tb && (Arc::ptr_eq(da, db) || da == db)
                })
    }
}

/// Single-pass Tree-sitter lowering helper used by [`Catalog::parse`] implementations.
pub fn lower_file<L: Language>(lang: &L, file: &RepoPath, bytes: &[u8]) -> ParsedFile<L::FileData> {
    let meta = lang.meta();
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
    let (mut spans, labels, data) = if let Some(tree) = parse_tree(&lang.grammar(path), &source) {
        let extracted = lang.extract(file, &source, &tree);
        flags.insert(extracted.flags);
        let labels =
            extract_comment_labels_from_tree(tree.root_node(), path, &source, lang.syntax());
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
    ParsedFile {
        file: file.clone(),
        language: meta.id,
        flags,
        digest: blake3::hash(bytes),
        spans: spans.into(),
        labels: labels.into(),
        issues,
        data: Arc::new(data),
    }
}

impl<F> ParsedFile<F> {
    pub fn map_data<U>(self, f: impl FnOnce(Arc<F>) -> Arc<U>) -> ParsedFile<U> {
        ParsedFile {
            file: self.file,
            language: self.language,
            flags: self.flags,
            digest: self.digest,
            spans: self.spans,
            labels: self.labels,
            issues: self.issues,
            data: f(self.data),
        }
    }
}

/// Pure metadata describing a catalog's registered languages and manifest patterns.
#[derive(Debug, Clone)]
pub struct CatalogSchema {
    pub languages: Vec<&'static LanguageMeta>,
    pub language_models: BTreeMap<LanguageId, &'static [ProjectModelId]>,
    pub manifests: Vec<ManifestPattern>,
    pub fingerprint: [u8; 32],
}

impl CatalogSchema {
    pub fn language_for_path(&self, path: &Path) -> Option<&'static LanguageMeta> {
        language_for_path_in(&self.languages, path)
    }

    pub fn recognizes_path(&self, path: &Path) -> bool {
        self.language_for_path(path).is_some()
    }

    pub fn matches_manifest(&self, path: &str) -> bool {
        self.manifests.iter().any(|p| p.matches(path))
    }

    pub fn meta(&self, id: LanguageId) -> Option<&'static LanguageMeta> {
        self.languages.iter().copied().find(|m| m.id == id)
    }

    pub fn language_id(&self, raw: &str) -> Option<LanguageId> {
        self.languages
            .iter()
            .map(|m| m.id)
            .find(|id| id.as_str() == raw)
    }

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
            || self.languages.iter().any(|meta| {
                meta.conventions
                    .auto_ignore_tool_configs
                    .iter()
                    .any(|rule| rule.host_language == host.id.as_str() && rule.file_stem == stem)
                    && enabled(meta.id)
            })
    }
}

/// Read-only view passed to [`Catalog`] resolution hooks.
#[derive(Clone, Copy)]
pub struct CatalogCx<'a, C: Catalog + ?Sized> {
    pub slots: &'a C::Slots,
    pub models: &'a C::Models,
    pub files: &'a dyn CoreFileView,
    pub roots: &'a [RepoPath],
    pub checkout_root: Option<&'a Path>,
}

/// Closed-dispatch language and project-model catalog with zero type erasure.
pub trait Catalog: Send + Sync + 'static {
    type FileData: PartialEq + Send + Sync + 'static;
    type Slots: Default + Clone + Send + Sync + 'static;
    type Models: Default + Clone + Send + Sync + 'static;

    fn schema(&self) -> CatalogSchema;
    fn parse(&self, lang: LanguageId, file: &RepoPath, bytes: &[u8]) -> ParsedFile<Self::FileData>;

    fn insert(
        &self,
        slots: &mut Self::Slots,
        lang: LanguageId,
        file: &RepoPath,
        tier: Tier,
        data: &Arc<Self::FileData>,
    );
    fn remove(&self, slots: &mut Self::Slots, lang: LanguageId, file: &RepoPath);
    fn invalidate_models(&self, slots: &mut Self::Slots, changed: &BTreeSet<ProjectModelId>);
    fn invalidate_all(&self, slots: &mut Self::Slots);
    fn same_slots(&self, a: &Self::Slots, b: &Self::Slots) -> bool;

    fn watches_provider(&self, lang: LanguageId, provider: Option<LanguageId>) -> bool;
    fn impact_since(
        &self,
        lang: LanguageId,
        before: CatalogCx<'_, Self>,
        after: CatalogCx<'_, Self>,
        delta: &LanguageDelta,
    ) -> Impact;
    fn resolve(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome;
    fn resolve_for_scan(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome;
    fn probe_candidates(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Vec<String>;
    fn import_names(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Option<BTreeSet<String>>;
    fn import_type_only_origin(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan)
    -> TypeOnlyOrigin;
    fn unresolved_source_root_hint(
        &self,
        cx: CatalogCx<'_, Self>,
        ext: &ExternalImport,
    ) -> Option<SourceRootHint>;

    fn model_matches(&self, models: &Self::Models, id: ProjectModelId, path: &str) -> bool;
    fn model_primary(&self, id: ProjectModelId, path: &str) -> bool;
    fn model_root_filenames(&self) -> BTreeSet<&'static str>;
    fn model_references(&self, id: ProjectModelId, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath>;
    fn model_insert_manifest(
        &self,
        models: &mut Self::Models,
        owners: &BTreeSet<ProjectModelId>,
        path: RepoPath,
        bytes: Arc<[u8]>,
    ) -> BTreeSet<ProjectModelId>;
    fn model_remove_manifest(
        &self,
        models: &mut Self::Models,
        owners: &BTreeSet<ProjectModelId>,
        path: &str,
    ) -> BTreeSet<ProjectModelId>;
    fn model_fingerprint(&self, models: &Self::Models, id: ProjectModelId) -> [u8; 32];
    fn model_project_name(
        &self,
        models: &Self::Models,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Option<String>;
    fn model_build_units(
        &self,
        models: &Self::Models,
        enabled: &BTreeSet<ProjectModelId>,
        has_production_descendant: &dyn Fn(&str) -> bool,
    ) -> Vec<CoreBuildUnit>;
    fn model_conventions(
        &self,
        models: &Self::Models,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Vec<Conventions>;
    fn model_issues<'a>(
        &self,
        models: &'a Self::Models,
        enabled: &'a BTreeSet<ProjectModelId>,
    ) -> Vec<&'a ManifestIssue>;
}

/// Static wrapper around a [`Catalog`] and its precomputed [`CatalogSchema`].
pub struct Registry<C: Catalog> {
    catalog: C,
    schema: CatalogSchema,
}

impl<C: Catalog> Registry<C> {
    pub fn new(catalog: C) -> Self {
        let schema = catalog.schema();
        Self { catalog, schema }
    }

    pub fn catalog(&self) -> &C {
        &self.catalog
    }

    pub fn schema(&self) -> &CatalogSchema {
        &self.schema
    }

    /// Construct an empty in-memory [`crate::SymbolIndex`].
    #[must_use]
    pub fn new_index(&'static self) -> crate::SymbolIndex<C> {
        crate::SymbolIndex::new(self)
    }

    /// Build a [`crate::SymbolIndex`] from `repo_root` with `ignore_paths`.
    #[must_use]
    pub fn build_index(
        &'static self,
        repo_root: &Path,
        ignore_paths: &[String],
    ) -> crate::SymbolIndex<C> {
        let config = self.config_from_ignore_patterns(ignore_paths);
        crate::SymbolIndex::build_with_registry(repo_root, &config, self)
    }

    #[must_use]
    pub fn default_config(&self) -> crate::IndexConfig {
        crate::IndexConfig::new(&self.schema)
    }

    #[must_use]
    pub fn config_from_ignore_filter(&self, ignore: crate::IgnoreFilter) -> crate::IndexConfig {
        crate::IndexConfig::from_ignore_filter_in(&self.schema, ignore)
    }

    #[must_use]
    pub fn config_from_ignore_patterns(&self, patterns: &[String]) -> crate::IndexConfig {
        crate::IndexConfig::from_ignore_patterns_in(&self.schema, patterns)
    }

    #[must_use]
    pub fn default_languages(&self) -> crate::EnabledLanguages {
        crate::EnabledLanguages {
            catalog: self.bind(&BTreeSet::new()).expect("valid stable catalog"),
        }
    }

    pub fn bind_languages(
        &self,
        requested: &BTreeSet<String>,
    ) -> Result<crate::EnabledLanguages, CatalogBindError> {
        self.bind(requested)
            .map(|catalog| crate::EnabledLanguages { catalog })
    }

    pub fn select_languages(
        &self,
        selected: BTreeSet<LanguageId>,
    ) -> Result<crate::EnabledLanguages, CatalogBindError> {
        self.select(selected)
            .map(|catalog| crate::EnabledLanguages { catalog })
    }

    #[must_use]
    pub fn default_conventions(&self) -> crate::EffectiveConventions {
        crate::EffectiveConventions::for_languages(&self.default_languages(), [])
    }

    #[must_use]
    pub fn manifests_only(&'static self, root: &Path) -> (crate::SymbolIndex<C>, crate::RepoFiles) {
        crate::SymbolIndex::manifests_only_in(root, self)
    }

    #[must_use]
    pub fn root_project_name(&'static self, source: &crate::DirSource) -> Option<String> {
        crate::SymbolIndex::root_project_name_in(source, self)
    }

    pub fn inventory_entry(
        &self,
        bytes: &[u8],
    ) -> Result<Option<RepoPath>, crate::InvalidRepoPath> {
        RepoPath::inventory_entry_in(bytes, &self.schema)
    }

    #[must_use]
    pub fn classify_repo_path(&self, file: &str) -> crate::RepoFileKind {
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

    #[must_use]
    pub fn repo_files(&'static self, repo_root: &Path) -> crate::RepoFiles {
        use crate::SourceSet as _;
        crate::DirSource::with_schema(repo_root, self.schema.clone())
            .repo_files()
            .unwrap_or_default()
    }

    #[must_use]
    pub fn supported_source(&self, file: &str) -> bool {
        crate::in_repo_scope(file)
            && self
                .language_for_path(Path::new(file))
                .is_some_and(LanguageMeta::is_default_enabled)
    }

    #[must_use]
    pub fn auto_ignored(&self, path: &str, enabled: impl Fn(LanguageId) -> bool) -> bool {
        self.schema.auto_ignored(path, enabled)
    }

    #[must_use]
    pub fn meta_expect(&self, id: LanguageId) -> &'static LanguageMeta {
        self.meta(id)
            .unwrap_or_else(|| panic!("unknown language `{id}`"))
    }

    pub fn lower(&self, path: &RepoPath, bytes: &[u8]) -> Option<ParsedFile<C::FileData>> {
        let meta = self.language_for_path(Path::new(path.as_str()))?;
        Some(self.parse(meta.id, path, bytes))
    }

    pub fn languages(&self) -> impl Iterator<Item = &'static LanguageMeta> + '_ {
        self.schema.languages.iter().copied()
    }

    pub fn meta(&self, id: LanguageId) -> Option<&'static LanguageMeta> {
        self.schema.meta(id)
    }

    pub fn language_id(&self, raw: &str) -> Option<LanguageId> {
        self.schema.language_id(raw)
    }

    pub fn matches_manifest(&self, path: &str) -> bool {
        self.schema.matches_manifest(path)
    }

    pub fn matches_manifest_for(&self, path: &str, enabled: &crate::EnabledLanguages) -> bool {
        let models = C::Models::default();
        enabled
            .catalog
            .enabled_models()
            .iter()
            .any(|id| self.catalog.model_matches(&models, *id, path))
    }

    pub fn recognizes_path(&self, path: &Path) -> bool {
        self.schema.recognizes_path(path)
    }

    pub fn language_for_path(&self, path: &Path) -> Option<&'static LanguageMeta> {
        self.schema.language_for_path(path)
    }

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
        select_enabled(&self.schema, ids)
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        self.schema.fingerprint
    }

    pub fn parse(
        &self,
        lang: LanguageId,
        path: &RepoPath,
        bytes: &[u8],
    ) -> ParsedFile<C::FileData> {
        self.catalog.parse(lang, path, bytes)
    }

    pub fn extract_file(&self, path: &Path, source: &str) -> (Vec<SymbolSpan>, Vec<LabelSpan>) {
        let Some(meta) = self.language_for_path(path) else {
            return Default::default();
        };
        let parsed = self.parse(meta.id, &RepoPath::from_path(path), source.as_bytes());
        (parsed.spans.to_vec(), parsed.labels.to_vec())
    }

    pub fn extract_symbols(&self, path: &Path, source: &str) -> Vec<SymbolSpan> {
        self.extract_file(path, source).0
    }

    pub fn extract_labels(&self, path: &Path, source: &str) -> Vec<LabelSpan> {
        self.extract_file(path, source).1
    }
}

pub fn select_enabled(
    schema: &CatalogSchema,
    ids: BTreeSet<LanguageId>,
) -> Result<EnabledCatalog, CatalogBindError> {
    if let Some(id) = ids.iter().find(|&&id| schema.meta(id).is_none()) {
        return Err(CatalogBindError::UnknownLanguage(id.to_string()));
    }
    let mut catalog = EnabledCatalog {
        registry_fingerprint: schema.fingerprint,
        all_languages: schema.languages.clone(),
        active: ids,
        ..Default::default()
    };
    for &meta in &schema.languages {
        let second = meta.id;
        if !catalog.contains(second) {
            continue;
        }
        catalog.metadata.insert(second, meta);
        if let Some(&models) = schema.language_models.get(&second) {
            catalog.models.extend(models);
        }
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

/// Pure, non-generic snapshot of enabled language metadata.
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
        language_for_path_in(&self.all_languages, path)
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

    pub fn auto_ignored(&self, path: &str, enabled: impl Fn(LanguageId) -> bool) -> bool {
        let Some(host) = self.registered_for_path(Path::new(path)) else {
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
            || self.all_languages.iter().any(|meta| {
                meta.conventions
                    .auto_ignore_tool_configs
                    .iter()
                    .any(|rule| rule.host_language == host.id.as_str() && rule.file_stem == stem)
                    && enabled(meta.id)
            })
    }
}

fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

fn language_for_path_in(
    languages: &[&'static LanguageMeta],
    path: &Path,
) -> Option<&'static LanguageMeta> {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && let Some(&meta) = languages.iter().find(|m| m.exact_filenames.contains(&name))
    {
        return Some(meta);
    }
    let ext = extension(path)?;
    languages
        .iter()
        .copied()
        .find(|m| m.extensions.iter().any(|x| x.eq_ignore_ascii_case(&ext)))
}

/// Hash a catalog's language descriptors and manifest patterns into a deterministic fingerprint.
pub fn hash_schema(
    languages: &[&'static LanguageMeta],
    language_models: &BTreeMap<LanguageId, &'static [ProjectModelId]>,
    manifests: &[ManifestPattern],
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    for meta in languages {
        let models = language_models.get(&meta.id).copied().unwrap_or(&[]);
        h.update(format!("{meta:?}{models:?}").as_bytes());
    }
    h.update(format!("{manifests:?}").as_bytes());
    *h.finalize().as_bytes()
}

/// Collect root manifest filenames from a slice of [`ManifestPattern`]s.
pub fn root_filenames_of(patterns: &[ManifestPattern]) -> BTreeSet<&'static str> {
    patterns
        .iter()
        .filter_map(|pattern| match *pattern {
            ManifestPattern::Exact(name) | ManifestPattern::RootExact(name) => Some(name),
            ManifestPattern::PrefixSuffix { .. } => None,
        })
        .collect()
}

/// Zero-erasure single-language catalog for standalone pack tests (no project model).
#[derive(Clone, Default)]
pub struct SinglePack<L>(pub L);

impl<L> Catalog for SinglePack<L>
where
    L: Language + Send + Sync + 'static,
    for<'a> L::Models<'a>: Default,
{
    type FileData = L::FileData;
    type Slots = Slot<L::State, L::FileData>;
    type Models = ();

    fn schema(&self) -> CatalogSchema {
        let languages = vec![self.0.meta()];
        let language_models = BTreeMap::new();
        let manifests = Vec::new();
        let fingerprint = hash_schema(&languages, &language_models, &manifests);
        CatalogSchema {
            languages,
            language_models,
            manifests,
            fingerprint,
        }
    }

    fn parse(&self, _: LanguageId, file: &RepoPath, bytes: &[u8]) -> ParsedFile<Self::FileData> {
        lower_file(&self.0, file, bytes)
    }

    fn insert(
        &self,
        slots: &mut Self::Slots,
        _: LanguageId,
        file: &RepoPath,
        tier: Tier,
        data: &Arc<Self::FileData>,
    ) {
        slots.insert_with(&self.0, file, tier, data.clone());
    }

    fn remove(&self, slots: &mut Self::Slots, _: LanguageId, file: &RepoPath) {
        slots.remove_with(&self.0, file);
    }

    fn invalidate_models(&self, slots: &mut Self::Slots, _: &BTreeSet<ProjectModelId>) {
        self.0.invalidate(&mut slots.state);
    }

    fn invalidate_all(&self, slots: &mut Self::Slots) {
        self.0.invalidate(&mut slots.state);
    }

    fn same_slots(&self, a: &Self::Slots, b: &Self::Slots) -> bool {
        a.same(b)
    }

    fn watches_provider(&self, _: LanguageId, provider: Option<LanguageId>) -> bool {
        self.0.watches_provider(provider)
    }

    fn impact_since(
        &self,
        _: LanguageId,
        before: CatalogCx<'_, Self>,
        after: CatalogCx<'_, Self>,
        delta: &LanguageDelta,
    ) -> Impact {
        fn mk<'a, L>(cx: CatalogCx<'a, SinglePack<L>>) -> ResolveCx<'a, L, L::Models<'a>>
        where
            L: Language + Send + Sync + 'static,
            for<'b> L::Models<'b>: Default,
        {
            ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: L::Models::default(),
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            }
        }
        super::language::impact_since(&self.0, &mk(before), &mk(after), delta)
    }

    fn resolve(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        self.0.resolve(
            &ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: L::Models::default(),
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            },
            span,
            import,
        )
    }

    fn resolve_for_scan(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        self.0.resolve_for_scan(
            &ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: L::Models::default(),
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            },
            span,
            import,
        )
    }

    fn probe_candidates(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Vec<String> {
        self.0.probe_candidates(
            &ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: L::Models::default(),
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            },
            span,
        )
    }

    fn import_names(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Option<BTreeSet<String>> {
        self.0.import_names(
            &ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: L::Models::default(),
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            },
            span,
        )
    }

    fn import_type_only_origin(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
    ) -> TypeOnlyOrigin {
        self.0.import_type_only_origin(
            &ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: L::Models::default(),
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            },
            span,
        )
    }

    fn unresolved_source_root_hint(
        &self,
        cx: CatalogCx<'_, Self>,
        ext: &ExternalImport,
    ) -> Option<SourceRootHint> {
        self.0.unresolved_source_root_hint(
            &ResolveCx {
                state: &cx.slots.state,
                file_data: &cx.slots.data,
                files: cx.files,
                models: L::Models::default(),
                roots: cx.roots,
                checkout_root: cx.checkout_root,
            },
            ext,
        )
    }

    fn model_matches(&self, _: &(), _: ProjectModelId, _: &str) -> bool {
        false
    }
    fn model_primary(&self, _: ProjectModelId, _: &str) -> bool {
        false
    }
    fn model_root_filenames(&self) -> BTreeSet<&'static str> {
        BTreeSet::new()
    }
    fn model_references(&self, _: ProjectModelId, _: &RepoPath, _: &[u8]) -> Vec<RepoPath> {
        Vec::new()
    }
    fn model_insert_manifest(
        &self,
        _: &mut (),
        _: &BTreeSet<ProjectModelId>,
        _: RepoPath,
        _: Arc<[u8]>,
    ) -> BTreeSet<ProjectModelId> {
        BTreeSet::new()
    }
    fn model_remove_manifest(
        &self,
        _: &mut (),
        _: &BTreeSet<ProjectModelId>,
        _: &str,
    ) -> BTreeSet<ProjectModelId> {
        BTreeSet::new()
    }
    fn model_fingerprint(&self, _: &(), _: ProjectModelId) -> [u8; 32] {
        [0; 32]
    }
    fn model_project_name(&self, _: &(), _: &BTreeSet<ProjectModelId>) -> Option<String> {
        None
    }
    fn model_build_units(
        &self,
        _: &(),
        _: &BTreeSet<ProjectModelId>,
        _: &dyn Fn(&str) -> bool,
    ) -> Vec<CoreBuildUnit> {
        Vec::new()
    }
    fn model_conventions(&self, _: &(), _: &BTreeSet<ProjectModelId>) -> Vec<Conventions> {
        Vec::new()
    }
    fn model_issues<'a>(
        &self,
        _: &'a (),
        _: &'a BTreeSet<ProjectModelId>,
    ) -> Vec<&'a ManifestIssue> {
        Vec::new()
    }
}

/// Zero-erasure single-language catalog with one typed [`ProjectModel`].
#[derive(Clone, Default)]
pub struct SinglePackWithModel<L, M> {
    pub lang: L,
    pub model: M,
}

#[derive(Clone)]
pub struct OneModelStore<M: ProjectModel> {
    pub slot: ModelSlot<M>,
    pub sources: ManifestSet,
}

impl<M: ProjectModel> Default for OneModelStore<M> {
    fn default() -> Self {
        Self {
            slot: ModelSlot::default(),
            sources: ManifestSet::new(),
        }
    }
}

impl<L, M> SinglePackWithModel<L, M>
where
    L: Language + Send + Sync + 'static,
    M: ProjectModel,
{
    fn cx<'a>(cx: CatalogCx<'a, Self>) -> ResolveCx<'a, L, L::Models<'a>>
    where
        Self: Catalog<Slots = Slot<L::State, L::FileData>, Models = OneModelStore<M>>,
        for<'b> L::Models<'b>: From<&'b crate::core::project_model::ModelLoad<M::Loaded>>,
    {
        ResolveCx {
            state: &cx.slots.state,
            file_data: &cx.slots.data,
            files: cx.files,
            models: cx.models.slot.loaded().into(),
            roots: cx.roots,
            checkout_root: cx.checkout_root,
        }
    }
}

/// Helper to build a [`Catalog`] for one language and one model without boilerplate.
impl<L, M> Catalog for SinglePackWithModel<L, M>
where
    L: Language + Send + Sync + 'static,
    M: ProjectModel,
    for<'b> L::Models<'b>: From<&'b crate::core::project_model::ModelLoad<M::Loaded>>,
{
    type FileData = L::FileData;
    type Slots = Slot<L::State, L::FileData>;
    type Models = OneModelStore<M>;

    fn schema(&self) -> CatalogSchema {
        let languages = vec![self.lang.meta()];
        let mut language_models = BTreeMap::new();
        language_models.insert(self.lang.meta().id, self.lang.models());
        let manifests = self.model.manifests().to_vec();
        let fingerprint = hash_schema(&languages, &language_models, &manifests);
        CatalogSchema {
            languages,
            language_models,
            manifests,
            fingerprint,
        }
    }

    fn parse(&self, _: LanguageId, file: &RepoPath, bytes: &[u8]) -> ParsedFile<Self::FileData> {
        lower_file(&self.lang, file, bytes)
    }

    fn insert(
        &self,
        slots: &mut Self::Slots,
        _: LanguageId,
        file: &RepoPath,
        tier: Tier,
        data: &Arc<Self::FileData>,
    ) {
        slots.insert_with(&self.lang, file, tier, data.clone());
    }

    fn remove(&self, slots: &mut Self::Slots, _: LanguageId, file: &RepoPath) {
        slots.remove_with(&self.lang, file);
    }

    fn invalidate_models(&self, slots: &mut Self::Slots, changed: &BTreeSet<ProjectModelId>) {
        if changed.contains(&self.model.id()) {
            self.lang.invalidate(&mut slots.state);
        }
    }

    fn invalidate_all(&self, slots: &mut Self::Slots) {
        self.lang.invalidate(&mut slots.state);
    }

    fn same_slots(&self, a: &Self::Slots, b: &Self::Slots) -> bool {
        a.same(b)
    }

    fn watches_provider(&self, _: LanguageId, provider: Option<LanguageId>) -> bool {
        self.lang.watches_provider(provider)
    }

    fn impact_since(
        &self,
        _: LanguageId,
        before: CatalogCx<'_, Self>,
        after: CatalogCx<'_, Self>,
        delta: &LanguageDelta,
    ) -> Impact {
        super::language::impact_since(&self.lang, &Self::cx(before), &Self::cx(after), delta)
    }

    fn resolve(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        self.lang.resolve(&Self::cx(cx), span, import)
    }

    fn resolve_for_scan(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        self.lang.resolve_for_scan(&Self::cx(cx), span, import)
    }

    fn probe_candidates(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Vec<String> {
        self.lang.probe_candidates(&Self::cx(cx), span)
    }

    fn import_names(&self, cx: CatalogCx<'_, Self>, span: &SymbolSpan) -> Option<BTreeSet<String>> {
        self.lang.import_names(&Self::cx(cx), span)
    }

    fn import_type_only_origin(
        &self,
        cx: CatalogCx<'_, Self>,
        span: &SymbolSpan,
    ) -> TypeOnlyOrigin {
        self.lang.import_type_only_origin(&Self::cx(cx), span)
    }

    fn unresolved_source_root_hint(
        &self,
        cx: CatalogCx<'_, Self>,
        ext: &ExternalImport,
    ) -> Option<SourceRootHint> {
        self.lang.unresolved_source_root_hint(&Self::cx(cx), ext)
    }

    fn model_matches(&self, models: &Self::Models, id: ProjectModelId, path: &str) -> bool {
        id == self.model.id() && models.slot.matches(path)
    }

    fn model_primary(&self, id: ProjectModelId, path: &str) -> bool {
        id == self.model.id() && self.model.manifests().iter().any(|p| p.matches(path))
    }

    fn model_root_filenames(&self) -> BTreeSet<&'static str> {
        root_filenames_of(self.model.manifests())
    }

    fn model_references(&self, id: ProjectModelId, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        if id == self.model.id() {
            self.model
                .referenced_manifests(path, bytes)
                .into_iter()
                .filter(|p| crate::paths::in_repo_scope(p))
                .collect()
        } else {
            Vec::new()
        }
    }

    fn model_insert_manifest(
        &self,
        models: &mut Self::Models,
        owners: &BTreeSet<ProjectModelId>,
        path: RepoPath,
        bytes: Arc<[u8]>,
    ) -> BTreeSet<ProjectModelId> {
        models.sources.insert(path.clone(), bytes);
        let mut changed = BTreeSet::new();
        if owners.contains(&self.model.id()) && models.slot.insert_manifest(&models.sources, &path)
        {
            changed.insert(self.model.id());
        }
        changed
    }

    fn model_remove_manifest(
        &self,
        models: &mut Self::Models,
        owners: &BTreeSet<ProjectModelId>,
        path: &str,
    ) -> BTreeSet<ProjectModelId> {
        models.sources.remove(path);
        let mut changed = BTreeSet::new();
        if owners.contains(&self.model.id()) && models.slot.remove_manifest(path) {
            changed.insert(self.model.id());
        }
        changed
    }

    fn model_fingerprint(&self, models: &Self::Models, _: ProjectModelId) -> [u8; 32] {
        models.slot.fingerprint()
    }

    fn model_project_name(
        &self,
        models: &Self::Models,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Option<String> {
        enabled
            .contains(&self.model.id())
            .then(|| models.slot.project_name().map(|c| c.name))
            .flatten()
    }

    fn model_build_units(
        &self,
        models: &Self::Models,
        enabled: &BTreeSet<ProjectModelId>,
        has_production_descendant: &dyn Fn(&str) -> bool,
    ) -> Vec<CoreBuildUnit> {
        if !enabled.contains(&self.model.id()) {
            return Vec::new();
        }
        models
            .slot
            .build_units()
            .into_iter()
            .filter(|u| {
                u.inclusion == crate::core::project_model::UnitInclusion::Always
                    || has_production_descendant(&u.root)
            })
            .collect()
    }

    fn model_conventions(
        &self,
        models: &Self::Models,
        enabled: &BTreeSet<ProjectModelId>,
    ) -> Vec<Conventions> {
        enabled
            .contains(&self.model.id())
            .then(|| models.slot.conventions())
            .into_iter()
            .collect()
    }

    fn model_issues<'a>(
        &self,
        models: &'a Self::Models,
        enabled: &'a BTreeSet<ProjectModelId>,
    ) -> Vec<&'a ManifestIssue> {
        if enabled.contains(&self.model.id()) {
            models.slot.issues().iter().collect()
        } else {
            Vec::new()
        }
    }
}
