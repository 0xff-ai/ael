//! Typed parsing, project context, and incremental import resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use derive_more::Deref;

use crate::RepoPath;
use crate::core::id::{LanguageId, ProjectModelId};
use crate::core::import::{ExternalImport, ImportRef};
use crate::core::project_model::ModelStore;
use crate::core::registry::LanguageMeta;
use crate::model::{DeclKind, SignatureMode, SourceRootHint, SymbolKind, SymbolSpan};
use crate::resolve::{FileChange, FileFlags, ResolutionOutcome, Role};
use crate::signature_compat::SignatureCompat;

/// Language-owned Tree-sitter comment, label-scope, hidden-literal, and contract-signature rules.
pub struct SyntaxRules {
    pub comment_kinds: &'static [&'static str],
    pub label_scope_kinds: &'static [&'static str],
    pub anonymous_scope_kinds: &'static [&'static str],
    pub hidden_literal_kinds: &'static [&'static str],
    pub signature_mode: fn(DeclKind) -> SignatureMode,
    pub hash_contract: Option<fn(tree_sitter::Node<'_>, &[u8]) -> blake3::Hash>,
    /// For languages where leaf tokens alone lose meaningful separators. Also applies to labels.
    pub hash_body: Option<fn(tree_sitter::Node<'_>, &[u8]) -> blake3::Hash>,
}

impl SyntaxRules {
    pub const DEFAULT: Self = Self {
        comment_kinds: &["comment"],
        label_scope_kinds: &[],
        anonymous_scope_kinds: &[],
        hidden_literal_kinds: &[],
        signature_mode: |_| SignatureMode::Header,
        hash_contract: None,
        hash_body: None,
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
#[derive(Clone, Copy)]
pub struct FilesView<'a>(pub(crate) &'a crate::SymbolIndex);

/// Typed resolution context giving a [`Language`] access to its cross-file `State`,
/// per-file `FileData`, registered project models, and configured `source_roots`.
#[derive(Deref)]
pub struct ResolveCx<'a, L: Language + ?Sized> {
    #[deref]
    pub state: &'a L::State,
    pub file_data: &'a BTreeMap<RepoPath, (Role, Arc<L::FileData>)>,
    pub files: FilesView<'a>,
    pub models: &'a ModelStore,
    pub roots: &'a [RepoPath],
    pub checkout_root: Option<&'a Path>,
}

impl<'a, L: Language + ?Sized> ResolveCx<'a, L> {
    /// Borrow the cached typed `FileData` for an indexed `file` in this language's slot.
    pub fn file_data(&self, file: &str) -> Option<&'a L::FileData> {
        self.file_data.get(file).map(|(_, data)| data.as_ref())
    }

    /// True if `file` is indexed in this language's slot (production or test).
    pub fn has_slot_file(&self, file: &str) -> bool {
        self.file_data.contains_key(file)
    }

    /// Iterate all indexed files in this language's slot with their role and cached `FileData`.
    pub fn slot_files(&self) -> impl Iterator<Item = (&'a str, Role, &'a L::FileData)> {
        self.file_data
            .iter()
            .map(|(path, (role, data))| (path.as_str(), *role, data.as_ref()))
    }

    /// Search importer-relative directory first, then configured `source_roots` (recording provenance),
    /// then default fallback roots, deduplicating by first occurrence.
    pub fn search_roots<'b, 'p>(
        &'b self,
        first: Option<&'p str>,
        defaults: impl IntoIterator<Item = &'p str>,
    ) -> impl Iterator<Item = (&'p str, Option<&'a RepoPath>)>
    where
        'a: 'p,
        'b: 'p,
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

/// Language pack contract registered into a [`Registry`](crate::core::Registry).
///
/// The registry owns the single-pass Tree-sitter lowering pipeline: UTF-8 lossy decoding (emitting
/// a `LowerIssue` on invalid bytes), parsing with [`Self::grammar`], `@ael-label` extraction using
/// [`Self::syntax`], binding each returned [`SymbolSpan`] to [`Self::meta`], hashing the source
/// bytes, and caching the typed result across revisions.
///
/// Implementations supply metadata, pure AST extraction, optional lazy per-repo lookup state, and
/// import resolution hooks.
pub trait Language: Send + Sync + 'static {
    /// Typed per-file output produced by [`Self::extract`] and cached across revisions by content
    /// hash. [`Default`] is used if Tree-sitter returns no syntax tree.
    type FileData: Default + PartialEq + Send + Sync + 'static;

    /// Per-repository lookup state reset on file edits and invalidated via [`Self::invalidate`].
    /// Use `()` when stateless.
    type State: Default + Clone + Send + Sync + 'static;

    /// Static descriptor declaring the language ID, file extensions, capabilities, and maturity.
    fn meta(&self) -> &'static LanguageMeta;

    /// Classify a repo-relative path for this language using loaded project models (e.g. Cargo,
    /// Foundry) and language-idiomatic path rules. Works for both indexed and prospective paths,
    /// keeping `extract()` and `LoweringCache` pure and model-independent.
    fn classify_path(&self, _path: &RepoPath, _models: &ModelStore) -> Role {
        Role::Production
    }

    /// Explain a change between stored signatures when both headers are understood.
    fn classify_signature(
        &self,
        _kind: SymbolKind,
        _before: &str,
        _after: &str,
    ) -> Option<SignatureCompat> {
        None
    }

    /// Optional advisory hook for `ael init` / `ael scan`: suggest an explicit `[ael] ignore`
    /// glob for generated, tool-config, or vendored files owned by this ecosystem.
    fn suggested_ignore(&self, _path: &RepoPath, _models: &ModelStore) -> Option<String> {
        None
    }

    /// Tree-sitter comment, label-scope, hidden-literal, and contract-signature rules.
    ///
    /// Used by the registry for `@ael-label` extraction; packs with custom rules should also pass
    /// `self.syntax()` to their `SpanBuilder`.
    fn syntax(&self) -> &'static SyntaxRules {
        &SyntaxRules::DEFAULT
    }

    /// Tree-sitter grammar used to parse `path`.
    ///
    /// Receives the repository-relative path so multi-grammar packs (such as TypeScript vs. TSX)
    /// can pick the right grammar by extension.
    fn grammar(&self, path: &Path) -> tree_sitter::Language;

    /// Parse once for declarations, labels and syntax diagnostics. Any grammar recovery
    /// must preserve byte and line offsets into the original source.
    fn parse_source(&self, path: &Path, source: &str) -> Option<tree_sitter::Tree> {
        crate::parse_tree(&self.grammar(path), source)
    }

    /// Pure single-file extraction from an already-parsed Tree-sitter tree.
    ///
    /// Return symbols, typed [`Self::FileData`], and any language-specific `FileFlags` (such as
    /// `GENERATED`). The registry extracts `@ael-label` anchors and binds each span's language
    /// metadata automatically.
    fn extract(
        &self,
        file: &RepoPath,
        source: &str,
        tree: &tree_sitter::Tree,
    ) -> Extracted<Self::FileData>;

    /// Rebind declarations and references if a project model changed their namespace.
    /// Runs on insertion and after manifest edits, never on the shared lowering cache.
    fn rebind(
        &self,
        _file: &RepoPath,
        _models: &ModelStore,
        _data: &Self::FileData,
    ) -> Option<Extracted<Self::FileData>> {
        None
    }

    /// Project declarations whose owners can live in other files. Return only changed
    /// file spans, after the entire batch has its current roles and canonical names.
    fn link_declarations(&self, _cx: &ResolveCx<'_, Self>) -> Vec<(String, Vec<SymbolSpan>)> {
        Vec::new()
    }

    /// Clear or rebuild derived caches in [`Self::State`] after a model in
    /// [`LanguageMeta::models`] or a watched external production file changes.
    fn invalidate(&self, state: &mut Self::State) {
        *state = Self::State::default();
    }

    /// Resolve an import span against repository files, models, and configured `source_roots`.
    fn resolve(
        &self,
        _cx: &ResolveCx<'_, Self>,
        _span: &SymbolSpan,
        _import: &ImportRef,
    ) -> ResolutionOutcome {
        ResolutionOutcome::default()
    }

    /// Optional set of symbol names imported by `span`, when the language tracks symbol-level
    /// imports.
    fn import_names(
        &self,
        _cx: &ResolveCx<'_, Self>,
        _span: &SymbolSpan,
    ) -> Option<BTreeSet<String>> {
        None
    }

    /// Suggest a missing `[ael.source_roots]` entry for an unresolved external import.
    fn unresolved_source_root_hint(
        &self,
        _cx: &ResolveCx<'_, Self>,
        _ext: &ExternalImport,
    ) -> Option<SourceRootHint> {
        None
    }
}

pub fn impact_since<L: Language + ?Sized>(
    lang: &L,
    before: &ResolveCx<'_, L>,
    after: &ResolveCx<'_, L>,
    delta: &LanguageDelta,
) -> Impact {
    let id = lang.meta().id;
    if before.roots != after.roots {
        return Impact::Language(id);
    }
    let callers = after
        .files
        .production_files_for(id)
        .filter(|file| import_routes_changed(lang, before, after, delta, file))
        .map(RepoPath::new)
        .collect();
    Impact::Files(callers)
}

fn import_routes_changed<L: Language + ?Sized>(
    lang: &L,
    before: &ResolveCx<'_, L>,
    after: &ResolveCx<'_, L>,
    delta: &LanguageDelta,
    file: &str,
) -> bool {
    fn imports<'a>(files: FilesView<'a>, file: &str) -> impl Iterator<Item = &'a SymbolSpan> {
        files
            .file_spans(file)
            .iter()
            .filter(|span| span.is_import() && span.is_production())
    }
    let mut previous = imports(before.files, file);
    for span in imports(after.files, file) {
        let Some(old_span) = previous.next() else {
            return true;
        };
        let relative = span
            .import_ref()
            .is_some_and(|c| c.flags.contains(crate::core::ImportFlags::RELATIVE));
        if delta.is_empty() && !relative {
            continue;
        }
        let (Some(import), Some(old_import)) = (span.import_ref(), old_span.import_ref()) else {
            return true;
        };
        let current = lang.resolve(after, span, import);
        let resolved = &current.resolution;
        if lang
            .meta()
            .capabilities
            .recheck_direct_callers_on_provider_edit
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
        if !delta.is_empty() && current != lang.resolve(before, old_span, old_import) {
            return true;
        }
    }
    previous.next().is_some()
}
