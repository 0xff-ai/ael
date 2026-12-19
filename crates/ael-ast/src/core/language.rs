//! Typed parsing, project context, and incremental import resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use derive_more::Deref;

use crate::RepoPath;
use crate::core::id::{LanguageId, ProjectModelId};
use crate::core::import::{ExternalImport, ImportRef};
use crate::core::project_model::ScopedModels;
use crate::core::registry::LanguageMeta;
use crate::model::{DeclKind, SignatureMode, SourceRootHint, SymbolSpan, TypeOnlyOrigin};
use crate::resolve::{FileChange, FileFlags, ProbeStatus, ResolutionOutcome, Tier};

/// Language-owned Tree-sitter comment, label-scope, hidden-literal, and contract-signature rules.
pub struct SyntaxRules {
    pub comment_kinds: &'static [&'static str],
    pub label_scope_kinds: &'static [&'static str],
    pub hidden_literal_kinds: &'static [&'static str],
    pub signature_mode: fn(DeclKind) -> SignatureMode,
    pub hash_contract: Option<fn(tree_sitter::Node<'_>, &[u8]) -> String>,
}

impl SyntaxRules {
    pub const DEFAULT: Self = Self {
        comment_kinds: &["comment"],
        label_scope_kinds: &[],
        hidden_literal_kinds: &[],
        signature_mode: |_| SignatureMode::Header,
        hash_contract: None,
    };
}

/// Single-file Tree-sitter extraction output returned by [`Language::extract`].
pub struct Extracted<F> {
    pub spans: Vec<SymbolSpan>,
    pub data: F,
    pub flags: FileFlags,
}

impl<F> Extracted<F> {
    pub fn new(spans: Vec<SymbolSpan>, data: F) -> Self {
        Self {
            spans,
            data,
            flags: FileFlags::EMPTY,
        }
    }
}

/// Conservative invalidation scope computed across two index generations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Impact {
    None,
    Files(BTreeSet<RepoPath>),
    Language(LanguageId),
    All,
}

/// Per-language delta passed to [`Language::impact_since`].
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct LanguageDelta {
    pub files: BTreeMap<RepoPath, FileChange>,
    pub probes: BTreeSet<RepoPath>,
    pub models: BTreeSet<ProjectModelId>,
    pub config_changed: bool,
}

impl LanguageDelta {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && self.probes.is_empty()
            && self.models.is_empty()
            && !self.config_changed
    }
}

/// Read-only repository file view exposed to [`Language::resolve`].
pub trait CoreFileView {
    fn tier(&self, path: &str) -> Option<Tier>;
    fn contains_production(&self, path: &str) -> bool;
    fn has_indexed(&self, path: &str) -> bool;
    fn probe(&self, path: &str) -> ProbeStatus;
    fn dir_files<'a>(&'a self, dir: &'a str) -> Box<dyn Iterator<Item = &'a str> + 'a>;
    fn production_files_for(&self, lang: LanguageId) -> Box<dyn Iterator<Item = &str> + '_>;
    fn production_files(&self) -> Box<dyn Iterator<Item = &str> + '_>;
    fn files_with_suffix(&self, suffix: &str) -> Vec<String>;
    fn file_spans(&self, path: &str) -> &[SymbolSpan];
    fn file_verification_spans(&self, path: &str) -> &[SymbolSpan];
    fn resolve<'a>(&'a self, name: &str) -> Box<dyn Iterator<Item = &'a SymbolSpan> + 'a>;
}

/// Typed resolution context giving a [`Language`] access to its cross-file `State`,
/// per-file `FileData`, declared [`ProjectModel`]s, and configured `source_roots`.
#[derive(Deref)]
pub struct ResolveCx<'a, L: Language + ?Sized> {
    #[deref]
    pub state: &'a L::State,
    pub(super) file_data: &'a BTreeMap<RepoPath, (Tier, Arc<L::FileData>)>,
    pub files: &'a dyn CoreFileView,
    pub models: ScopedModels<'a>,
    pub roots: &'a [RepoPath],
    pub checkout_root: Option<&'a Path>,
}

impl<'a, L: Language + ?Sized> ResolveCx<'a, L> {
    /// Borrow the cached typed `FileData` for an indexed `file` in this language's slot.
    pub fn file_data(&self, file: &str) -> Option<&'a L::FileData> {
        self.file_data.get(file).map(|(_, data)| data.as_ref())
    }

    /// True if `file` is indexed in this language's slot (either tier).
    pub fn has_slot_file(&self, file: &str) -> bool {
        self.file_data.contains_key(file)
    }

    /// Iterate all indexed files in this language's slot with their tier and cached `FileData`.
    pub fn slot_files(&self) -> impl Iterator<Item = (&'a str, Tier, &'a L::FileData)> {
        self.file_data
            .iter()
            .map(|(path, (tier, data))| (path.as_str(), *tier, data.as_ref()))
    }

    /// Search importer-relative directory first, then configured `source_roots` (recording provenance),
    /// then default fallback roots, deduplicating by first occurrence.
    pub fn search_roots<'p>(
        &'a self,
        first: Option<&'p str>,
        defaults: impl IntoIterator<Item = &'p str>,
    ) -> impl Iterator<Item = (&'p str, Option<&'a RepoPath>)>
    where
        'a: 'p,
    {
        let mut seen = BTreeSet::new();
        first
            .into_iter()
            .map(|dir| (dir, None))
            .chain(self.roots.iter().map(|root| (root.as_str(), Some(root))))
            .chain(defaults.into_iter().map(|dir| (dir, None)))
            .filter(move |(dir, _)| seen.insert(*dir))
    }
}

/// Self-contained language pack contract: owns syntax metadata, pure single-file parsing,
/// reversible per-repo lookup state, and import resolution.
pub trait Language: Send + Sync + 'static {
    type FileData: Default + PartialEq + Send + Sync + 'static;
    type State: Default + Clone + Send + Sync + 'static;

    fn meta(&self) -> &'static LanguageMeta;

    fn syntax(&self) -> &'static SyntaxRules {
        &SyntaxRules::DEFAULT
    }

    fn models(&self) -> &'static [ProjectModelId] {
        &[]
    }

    fn watches_provider(&self, provider: Option<LanguageId>) -> bool {
        provider == Some(self.meta().id)
    }

    /// Tree-sitter grammar used to parse `path`.
    fn grammar(&self, path: &Path) -> tree_sitter::Language;

    /// Extract symbols, per-file routing data, and language-specific file flags from a parsed tree.
    fn extract(
        &self,
        file: &RepoPath,
        source: &str,
        tree: &tree_sitter::Tree,
    ) -> Extracted<Self::FileData>;

    fn insert(
        &self,
        _state: &mut Self::State,
        _file: &RepoPath,
        _tier: Tier,
        _data: &Self::FileData,
    ) {
    }

    fn remove(
        &self,
        _state: &mut Self::State,
        _file: &RepoPath,
        _tier: Tier,
        _data: &Self::FileData,
    ) {
    }

    fn same_state(&self, _a: &Self::State, _b: &Self::State) -> bool {
        true
    }

    fn resolve(
        &self,
        _cx: &ResolveCx<'_, Self>,
        _span: &SymbolSpan,
        _import: &ImportRef,
    ) -> ResolutionOutcome {
        ResolutionOutcome::default()
    }

    fn resolve_for_scan(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        self.resolve(cx, span, import)
    }

    /// Whether `resolve` or companion hooks dynamically query `CoreFileView::probe`.
    fn probes_during_resolve(&self) -> bool {
        false
    }

    fn probe_candidates(&self, _cx: &ResolveCx<'_, Self>, _span: &SymbolSpan) -> Vec<String> {
        Vec::new()
    }

    fn import_names(
        &self,
        _cx: &ResolveCx<'_, Self>,
        _span: &SymbolSpan,
    ) -> Option<BTreeSet<String>> {
        None
    }

    fn import_type_only_origin(
        &self,
        _cx: &ResolveCx<'_, Self>,
        _span: &SymbolSpan,
    ) -> TypeOnlyOrigin {
        TypeOnlyOrigin::Ordinary
    }

    fn unresolved_source_root_hint(
        &self,
        _cx: &ResolveCx<'_, Self>,
        _ext: &ExternalImport,
    ) -> Option<SourceRootHint> {
        None
    }

    fn recheck_direct_callers_on_provider_edit(&self) -> bool {
        false
    }

    fn invalidate_models(&self, _state: &mut Self::State) {}

    fn production_files_changed(&self, _state: &mut Self::State) {}

    fn impact_since(
        &self,
        before: &ResolveCx<'_, Self>,
        after: &ResolveCx<'_, Self>,
        delta: &LanguageDelta,
    ) -> Impact {
        let id = self.meta().id;
        if before.roots != after.roots {
            return Impact::Language(id);
        }
        let callers = after
            .files
            .production_files_for(id)
            .filter(|file| import_routes_changed(self, before, after, delta, file))
            .map(RepoPath::new)
            .collect();
        Impact::Files(callers)
    }
}

fn import_routes_changed<L: Language + ?Sized>(
    lang: &L,
    before: &ResolveCx<'_, L>,
    after: &ResolveCx<'_, L>,
    delta: &LanguageDelta,
    file: &str,
) -> bool {
    fn imports<'a>(
        files: &'a dyn CoreFileView,
        file: &str,
    ) -> impl Iterator<Item = &'a SymbolSpan> {
        files
            .file_spans(file)
            .iter()
            .filter(|span| span.is_import())
    }
    let mut previous = imports(before.files, file);
    for span in imports(after.files, file) {
        let Some(old_span) = previous.next() else {
            return true;
        };
        let relative = span.is_relative_import();
        if delta.is_empty() && !relative {
            continue;
        }
        let (Some(import), Some(old_import)) = (span.import_ref(), old_span.import_ref()) else {
            return true;
        };
        let current = lang.resolve(after, span, import);
        let resolved = &current.resolution;
        if lang.recheck_direct_callers_on_provider_edit()
            && resolved
                .files
                .iter()
                .any(|target| delta.files.contains_key(target.file.as_str()))
        {
            return true;
        }
        if relative && resolved.files.is_empty() && resolved.external.is_empty() {
            return true;
        }
        if !delta.is_empty()
            && (current != lang.resolve(before, old_span, old_import)
                || lang.import_type_only_origin(after, span)
                    != lang.import_type_only_origin(before, old_span))
        {
            return true;
        }
    }
    previous.next().is_some()
}
