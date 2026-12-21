use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use ael_ast::{SymbolIndex, SymbolSpan};
use ael_model::{EntityKey, Pinfile, SymbolRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::fidelity::IndexFidelity;
use crate::scan::DEFAULT_SCAN_LIMIT;
use crate::shell::quote;
use crate::vet::PagedSection;

#[derive(Clone, Copy)]
pub(crate) enum AnchorScope<'a> {
    Code(&'a BTreeSet<String>),
    Verification,
}

fn same_declaration(a: &SymbolSpan, b: &SymbolSpan) -> bool {
    a.file.as_str() == b.file.as_str()
        && a.canonical_name() == b.canonical_name()
        && a.start_line() == b.start_line()
        && a.end_line() == b.end_line()
        && a.bytes == b.bytes
}

impl AnchorScope<'_> {
    fn resolve<'a>(
        self,
        index: &'a SymbolIndex,
        reference: &SymbolRef,
    ) -> (AnchorResolution<'a>, Vec<&'a SymbolSpan>) {
        match self {
            Self::Code(files) => AnchorResolution::resolve_scoped_ref(index, files, reference),
            Self::Verification => AnchorResolution::resolve_verification(index, reference),
        }
    }

    pub(crate) fn recipe(self, index: &SymbolIndex, span: &SymbolSpan) -> Option<String> {
        let flat_namespace = span.language().is_some_and(|lang| {
            ael_langs::builtins()
                .meta_expect(lang)
                .capabilities
                .flat_namespace
        });
        let bare = SymbolRef::new(&span.name);
        if !flat_namespace
            && let (AnchorResolution::Unique(found), matches) = self.resolve(index, &bare)
            && matches.len() == 1
            && same_declaration(found, span)
        {
            return Some(format!("impl.symbol({})", quoted(&span.name)));
        }

        self.file_symbol_recipe(index, span)
    }

    fn file_symbol_recipe(self, index: &SymbolIndex, span: &SymbolSpan) -> Option<String> {
        for name in [&span.name, &span.qualified] {
            let scoped = SymbolRef::in_file(name, span.file.as_str());
            if let (AnchorResolution::Unique(found), _) = self.resolve(index, &scoped)
                && same_declaration(found, span)
            {
                return Some(format!(
                    "impl.symbol({}, file={})",
                    quoted(name),
                    quoted(span.file.as_str())
                ));
            }
        }
        None
    }

    pub(crate) fn near_symbols(self, index: &SymbolIndex, missing: &SymbolRef) -> Vec<String> {
        match self {
            Self::Code(files) => self.rank_symbols(
                index,
                missing,
                files.iter().flat_map(|file| index.file(file)),
            ),
            Self::Verification => self.rank_symbols(
                index,
                missing,
                index
                    .verification_files()
                    .flat_map(|file| index.file_verification_spans(file)),
            ),
        }
    }

    pub(crate) fn near_files(self, index: &SymbolIndex, missing: &str) -> Vec<String> {
        match self {
            Self::Code(files) => near_files(missing, files.iter().map(String::as_str)),
            Self::Verification => near_files(missing, index.verification_files()),
        }
    }

    fn rank_symbols<'a>(
        self,
        index: &SymbolIndex,
        missing: &SymbolRef,
        spans: impl IntoIterator<Item = &'a SymbolSpan>,
    ) -> Vec<String> {
        let name = missing.name.rsplit([':', '.']).next().expect("symbol name");
        let declarations: Vec<&SymbolSpan> = spans
            .into_iter()
            .filter(|span| span.as_decl().is_some())
            .collect();
        // When the name exists but is ambiguous, a near name would point at a different
        // declaration; only the exact name's own recipes are useful.
        let exact = declarations.iter().any(|span| span.name == name);
        let declarations = declarations
            .into_iter()
            .filter(|span| !exact || span.name == name);
        rank_recipes(
            name,
            declarations.map(|span| (span.name.as_str(), span)),
            |span| {
                let other_file = missing.file.as_deref() != Some(span.file.as_str());
                self.recipe(index, span).map(|recipe| (other_file, recipe))
            },
        )
    }
}

/// Compute the paste-ready anchor recipe for one declaration across the repository,
/// reusing a pre-verified file-qualified fallback name to avoid rescanning the file.
pub(crate) fn code_recipe_for_span_with_file_fallback(
    index: &SymbolIndex,
    span: &SymbolSpan,
    file_recipe_name: &str,
) -> String {
    let flat_namespace = span.language().is_some_and(|lang| {
        ael_langs::builtins()
            .meta_expect(lang)
            .capabilities
            .flat_namespace
    });
    let all_files = BTreeSet::new();
    let scope = AnchorScope::Code(&all_files);
    let bare = SymbolRef::new(&span.name);
    if !flat_namespace
        && let (AnchorResolution::Unique(found), matches) = scope.resolve(index, &bare)
        && matches.len() == 1
        && same_declaration(found, span)
    {
        return format!("impl.symbol({})", quoted(&span.name));
    }
    format!(
        "impl.symbol({}, file={})",
        quoted(file_recipe_name),
        quoted(span.file.as_str())
    )
}

fn near_files<'a>(missing: &str, paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    rank_recipes(
        missing,
        paths.into_iter().map(|path| (path, path)),
        |path| Some((false, file_recipe(path))),
    )
}

pub(crate) fn near_labels(
    index: &SymbolIndex,
    files: &BTreeSet<String>,
    missing: &str,
) -> Vec<String> {
    let labels = files.iter().flat_map(|file| index.file_labels(file));
    rank_recipes(
        missing,
        labels.map(|label| (label.tag.as_str(), label.tag.as_str())),
        |tag| Some((false, format!("impl.label({})", quoted(tag)))),
    )
}

fn rank_recipes<'a, T>(
    missing: &str,
    candidates: impl IntoIterator<Item = (&'a str, T)>,
    recipe: impl Fn(T) -> Option<(bool, String)>,
) -> Vec<String> {
    let length = missing.chars().count();
    let max_distance = (length / 3 + 1).min(3);
    let mut closest = BTreeSet::new();
    for (name, value) in candidates {
        if length.abs_diff(name.chars().count()) > max_distance {
            continue;
        }
        let distance = strsim::osa_distance(missing, name);
        if distance <= max_distance
            && let Some((other_file, recipe)) = recipe(value)
        {
            closest.insert((distance, other_file, recipe));
            if closest.len() > 2 {
                closest.pop_last();
            }
        }
    }
    closest.into_iter().map(|(_, _, recipe)| recipe).collect()
}

pub(crate) fn recipe_guidance(candidates: &[String]) -> String {
    let Some(first) = candidates.first() else {
        return String::new();
    };
    format!("\n    near: {}\n    fix: {first}", candidates.join(", "))
}

pub(crate) type AnchorTestLinks = BTreeMap<String, BTreeMap<String, LinkKind>>;

/// Options controlling structured `ael scan --anchors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorScanOptions {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub match_name: Option<String>,
    #[serde(default)]
    pub exact: bool,
    #[serde(default)]
    pub internal: bool,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_anchor_limit")]
    pub limit: usize,
    #[serde(default)]
    pub git_window: Option<usize>,
}

const fn default_anchor_limit() -> usize {
    DEFAULT_SCAN_LIMIT
}

impl Default for AnchorScanOptions {
    fn default() -> Self {
        Self {
            path: None,
            match_name: None,
            exact: false,
            internal: false,
            offset: 0,
            limit: DEFAULT_SCAN_LIMIT,
            git_window: None,
        }
    }
}

/// Role of an existing spec binding referencing a symbol or label.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AnchorBindingKind {
    Code,
    Verifier,
}

/// Pin state for an anchored symbol or label in `ael scan --anchors`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AnchorPinStatus {
    Unavailable,
    Match,
    Unpinned,
    Drifted,
}

/// Existing entity binding referencing an indexed declaration or label.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct BoundByEntry {
    pub entity: EntityKey,
    pub kind: AnchorBindingKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_state: Option<AnchorPinStatus>,
}

/// Uniqueness of an indexed declaration for `impl.symbol(...)` binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnchorResolutionStatus {
    Unique,
    Ambiguous,
    Unbindable,
}

/// One indexed declaration candidate returned by `ael scan --anchors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorDeclRow {
    pub file: String,
    pub qualified: String,
    pub name: String,
    pub kind: String,
    pub line_start: usize,
    pub line_end: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub visibility: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    pub is_test_entry: bool,
    pub resolution_status: AnchorResolutionStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colliding_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bound_by: Vec<BoundByEntry>,
}

/// One `@ael-label` anchor candidate in scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorLabelRow {
    pub file: String,
    pub tag: String,
    pub line_start: usize,
    pub line_end: usize,
    pub recipe: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bound_by: Vec<BoundByEntry>,
}

/// One individual test verifier candidate linked to the scoped target(s).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorVerifierRow {
    pub link_kind: LinkKind,
    pub file: String,
    pub qualified: String,
    pub line_start: usize,
    pub is_test_entry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    pub bound_by: Vec<EntityKey>,
}

/// Test-role file with zero indexed test entries (e.g. macro-generated test suites).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MacroTestSuiteRow {
    pub file: String,
    pub note: String,
    pub recipe: String,
}

/// Candidate test verifiers ranked by the strongest evidence linking them to the queried target(s).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorTestCandidates {
    pub verifiers: Vec<AnchorVerifierRow>,
    pub verifiers_total: usize,
    pub verifiers_remaining: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macro_suites: Vec<MacroTestSuiteRow>,
    #[serde(default)]
    pub macro_suites_total: usize,
}

/// Suggestions for a scoped miss, separate from the requested declarations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorRecovery {
    pub elsewhere_exact: Vec<AnchorDeclRow>,
    pub nearby_names: Vec<String>,
}

/// Structured, paginated report returned by `ael scan --anchors`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorScanReport {
    pub offset: usize,
    pub total: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_command: Option<String>,
    pub scope: String,
    pub files_scanned: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unbound_symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub non_ast_recipes: Vec<String>,
    pub declarations: PagedSection<AnchorDeclRow>,
    #[serde(default)]
    pub hidden_internal_declarations: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<AnchorRecovery>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<AnchorLabelRow>,
    #[serde(default)]
    pub labels_total: usize,
    pub test_candidates: AnchorTestCandidates,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fidelity: Option<IndexFidelity>,
}

/// Collect reverse lookup from `(file, byte_start, byte_end)` to entities binding that symbol.
pub(crate) fn symbol_bound_by_map(
    bound: Option<&BoundWorkspace<'_>>,
    pin: Option<&Pinfile>,
) -> BTreeMap<(String, usize, usize), Vec<BoundByEntry>> {
    let mut map: BTreeMap<(String, usize, usize), BTreeSet<BoundByEntry>> = BTreeMap::new();
    let Some(bound) = bound else {
        return BTreeMap::new();
    };
    for (entity, binding) in &bound.graph().impl_bindings {
        let code_files = bound.owned_files_for_entity(entity);
        for anchor in &binding.code {
            let ael_model::CodeRef::Symbol(sym_ref) = anchor else {
                continue;
            };
            let (res, _) = AnchorResolution::resolve_scoped_ref(bound.index(), code_files, sym_ref);
            if let AnchorResolution::Unique(span) = res {
                let pin_state = crate::drift::pin::compare_code_symbol_pin(pin, entity, span);
                map.entry((span.file.to_string(), span.bytes.start, span.bytes.end))
                    .or_default()
                    .insert(BoundByEntry {
                        entity: entity.clone(),
                        kind: AnchorBindingKind::Code,
                        pin_state,
                    });
            }
        }
        for verifier in &binding.verifiers {
            let ael_model::VerifierRef::Symbol(sym_ref) = verifier else {
                continue;
            };
            let (res, _) = AnchorResolution::resolve_verification(bound.index(), sym_ref);
            if let AnchorResolution::Unique(span) = res {
                let pin_state = crate::drift::pin::compare_verifier_symbol_pin(pin, entity, span);
                map.entry((span.file.to_string(), span.bytes.start, span.bytes.end))
                    .or_default()
                    .insert(BoundByEntry {
                        entity: entity.clone(),
                        kind: AnchorBindingKind::Verifier,
                        pin_state,
                    });
            }
        }
    }
    map.into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect()
}

pub(crate) fn label_bound_by_map(
    bound: Option<&BoundWorkspace<'_>>,
    pin: Option<&Pinfile>,
) -> BTreeMap<(String, String), Vec<BoundByEntry>> {
    let mut map: BTreeMap<(String, String), BTreeSet<BoundByEntry>> = BTreeMap::new();
    let Some(bound) = bound else {
        return BTreeMap::new();
    };
    for (entity, binding) in &bound.graph().impl_bindings {
        let files = bound.owned_files_for_entity(entity);
        for anchor in &binding.code {
            let ael_model::CodeRef::Label(lbl) = anchor else {
                continue;
            };
            let matches = bound.index().resolve_label(files, &lbl.tag);
            if !matches.is_empty() {
                let pin_state =
                    crate::drift::pin::compare_label_pin(pin, entity, &lbl.tag, &matches);
                for span in matches {
                    map.entry((span.file.to_string(), lbl.tag.clone()))
                        .or_default()
                        .insert(BoundByEntry {
                            entity: entity.clone(),
                            kind: AnchorBindingKind::Code,
                            pin_state,
                        });
                }
            }
        }
        for verifier in &binding.verifiers {
            let ael_model::VerifierRef::Label(lbl) = verifier else {
                continue;
            };
            let scoped = bound.verifier_scoped_files(entity);
            let matches = bound.index().resolve_label(&scoped, &lbl.tag);
            if !matches.is_empty() {
                let pin_state =
                    crate::drift::pin::compare_label_pin(pin, entity, &lbl.tag, &matches);
                for span in matches {
                    map.entry((span.file.to_string(), lbl.tag.clone()))
                        .or_default()
                        .insert(BoundByEntry {
                            entity: entity.clone(),
                            kind: AnchorBindingKind::Verifier,
                            pin_state,
                        });
                }
            }
        }
    }
    map.into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect()
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Inline,
    DirectImport,
    Cochange,
    Sibling,
}

impl LinkKind {
    fn title(self) -> &'static str {
        match self {
            Self::Inline => "inline test symbols",
            Self::DirectImport => "importing tests",
            Self::Sibling => "sibling tests",
            Self::Cochange => "co-changed tests",
        }
    }
}

type SymbolBindings = BTreeMap<(String, usize, usize), Vec<BoundByEntry>>;

fn bindings_for(bindings: &SymbolBindings, span: &SymbolSpan) -> Vec<BoundByEntry> {
    bindings
        .get(&(span.file.to_string(), span.bytes.start, span.bytes.end))
        .cloned()
        .unwrap_or_default()
}

fn declaration(
    index: &SymbolIndex,
    span: &SymbolSpan,
    bindings: &SymbolBindings,
    require_file: bool,
) -> AnchorDeclRow {
    let all_files = BTreeSet::new();
    let (scope, matches) = if span.is_test() || !index.contains_file(span.file.as_str()) {
        (
            AnchorScope::Verification,
            index.resolve_verification_target_in(None, &span.name),
        )
    } else {
        (
            AnchorScope::Code(&all_files),
            index.resolve(&span.name).collect(),
        )
    };
    let recipe = if require_file {
        scope.file_symbol_recipe(index, span)
    } else {
        scope.recipe(index, span)
    };
    let colliding_files: Vec<_> = matches
        .into_iter()
        .filter(|other| !same_declaration(other, span))
        .map(|other| format!("{}:{}", other.file, other.start_line()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let resolution_status = match (&recipe, colliding_files.is_empty()) {
        (Some(_), true) => AnchorResolutionStatus::Unique,
        (Some(_), false) => AnchorResolutionStatus::Ambiguous,
        (None, _) => AnchorResolutionStatus::Unbindable,
    };
    let visibility = if span.is_test() {
        "test"
    } else if span.is_public() {
        "pub"
    } else if span.is_restricted() {
        "internal"
    } else {
        "private"
    };
    AnchorDeclRow {
        file: span.file.to_string(),
        qualified: span.qualified.clone(),
        name: span.name.clone(),
        kind: format!("{:?}", span.kind()).to_ascii_lowercase(),
        line_start: span.start_line(),
        line_end: span.end_line(),
        byte_start: span.bytes.start,
        byte_end: span.bytes.end,
        visibility: visibility.to_owned(),
        signature: span.signature().map(str::to_owned),
        is_test_entry: span.is_test_entry(),
        resolution_status,
        colliding_files,
        recipe,
        bound_by: bindings_for(bindings, span),
    }
}

/// The offset counts rows across sections in render order. Only materialize the
/// intersection of each section with this page, including on verifier-only pages.
struct Window {
    skip: usize,
    remaining: usize,
}

impl Window {
    fn take<'a, T>(&mut self, rows: &'a [T]) -> &'a [T] {
        let start = self.skip.min(rows.len());
        self.skip -= start;
        let count = self.remaining.min(rows.len() - start);
        self.remaining -= count;
        &rows[start..start + count]
    }
}

impl AnchorScanOptions {
    fn continuation(&self, next_offset: usize) -> String {
        let mut cmd = String::from("ael scan --anchors");
        if let Some(p) = self.path.as_deref().filter(|s| !s.is_empty()) {
            let _ = write!(cmd, " --path {}", quote(p));
        }
        if let Some(m) = self.match_name.as_deref().filter(|s| !s.is_empty()) {
            let flag = if self.exact { "--exact" } else { "--match" };
            let _ = write!(cmd, " {flag} {}", quote(m));
        }
        if self.internal {
            cmd.push_str(" --internal");
        }
        if let Some(window) = self.git_window {
            let _ = write!(cmd, " --git-window {window}");
        }
        let _ = write!(cmd, " --offset {next_offset} --limit {}", self.limit);
        cmd
    }
}

struct Verifier<'a> {
    link_kind: LinkKind,
    file: &'a str,
    span: Option<&'a SymbolSpan>,
}

impl Verifier<'_> {
    fn row(&self, index: &SymbolIndex, bindings: &SymbolBindings) -> AnchorVerifierRow {
        AnchorVerifierRow {
            link_kind: self.link_kind,
            file: self.file.to_owned(),
            qualified: self
                .span
                .map_or_else(|| self.file.to_owned(), |s| s.qualified.clone()),
            line_start: self.span.map_or(1, SymbolSpan::start_line),
            is_test_entry: self.span.is_some_and(SymbolSpan::is_test_entry),
            recipe: self.span.map_or_else(
                || Some(file_recipe(self.file)),
                |s| AnchorScope::Verification.recipe(index, s),
            ),
            bound_by: self.span.map_or_else(Vec::new, |s| {
                bindings_for(bindings, s)
                    .into_iter()
                    .filter(|b| b.kind == AnchorBindingKind::Verifier)
                    .map(|b| b.entity)
                    .collect()
            }),
        }
    }
}

const VERIFIER_PREVIEW: usize = 5;

fn name_rank(span: &SymbolSpan, name: &str) -> Option<u8> {
    if span.qualified == name {
        Some(0)
    } else if span.name == name {
        Some(1)
    } else if span
        .qualified
        .strip_suffix(name)
        .is_some_and(|p| p.ends_with("::") || p.ends_with('.'))
    {
        Some(2)
    } else if span.qualified.contains(name) || span.name.contains(name) {
        Some(3)
    } else {
        None
    }
}

fn exact_matches<'a>(index: &'a SymbolIndex, name: &str) -> Vec<&'a SymbolSpan> {
    let mut hits: Vec<_> = index
        .resolve(name)
        .chain(index.resolve_verification_target_in(None, name))
        .filter(|s| s.as_decl().is_some() && name_rank(s, name).is_some_and(|rank| rank <= 1))
        .collect();
    hits.sort_by_key(|s| {
        (
            name_rank(s, name),
            !s.kind().is_callable(),
            s.file.as_str(),
            s.bytes.start,
        )
    });
    hits.dedup_by(|a, b| same_declaration(a, b));
    hits
}

fn recovery(
    index: &SymbolIndex,
    file: &str,
    name: &str,
    bindings: &SymbolBindings,
) -> AnchorRecovery {
    let elsewhere_exact = exact_matches(index, name)
        .into_iter()
        .filter(|s| s.file.as_str() != file)
        .take(5)
        .map(|s| declaration(index, s, bindings, true))
        .collect();
    let leaf = name.rsplit([':', '.']).next().expect("symbol name");
    let nearby = rank_recipes(
        leaf,
        index
            .file_all_spans(file)
            .iter()
            .filter(|s| s.as_decl().is_some() && s.name != leaf)
            .map(|s| (s.name.as_str(), &s.qualified)),
        |qualified| Some((false, qualified.clone())),
    );
    AnchorRecovery {
        elsewhere_exact,
        nearby_names: nearby,
    }
}

pub(crate) struct AnchorSelection<'a> {
    decls: Vec<&'a SymbolSpan>,
    labels: Vec<&'a ael_ast::LabelSpan>,
    non_ast: Vec<&'a String>,
    suites: BTreeSet<&'a str>,
    hidden_internal_declarations: usize,
    pub sources: BTreeSet<&'a str>,
    linked: bool,
}

pub(crate) fn select_anchors<'a>(
    index: &'a SymbolIndex,
    target_files: &'a [String],
    opts: &AnchorScanOptions,
) -> AnchorSelection<'a> {
    let mut decls = Vec::new();
    let mut hidden_internal_declarations = 0;
    let mut labels = Vec::new();
    let mut non_ast = Vec::new();
    let mut suites = BTreeSet::new();
    let name = opts.match_name.as_deref().filter(|s| !s.is_empty());
    let matches = |s: &SymbolSpan| {
        name.is_none_or(|n| name_rank(s, n).is_some_and(|r| !opts.exact || r <= 1))
    };
    let mut selected = BTreeSet::new();

    for file in target_files {
        if ael_langs::builtins()
            .language_for_path(Path::new(file))
            .is_none()
        {
            non_ast.push(file);
            continue;
        }
        let prod = index.contains_file(file);
        let spans = if prod {
            index.file(file)
        } else {
            index.file_verification_spans(file)
        };
        if name.is_none()
            && index.role(file) == Some(ael_ast::Role::Test)
            && !spans.iter().any(|s| s.as_decl().is_some() && s.is_test())
        {
            suites.insert(file.as_str());
        }
        for span in spans.iter().filter(|s| s.as_decl().is_some() && matches(s)) {
            if prod && span.is_test() {
                continue;
            }
            if prod && !opts.internal && !opts.exact && span.is_restricted() {
                hidden_internal_declarations += 1;
            } else {
                if prod {
                    selected.insert(file.as_str());
                }
                decls.push(span);
            }
        }
        labels.extend(index.file_labels(file).iter().filter(|l| {
            name.is_none_or(|n| {
                if opts.exact {
                    l.tag == n
                } else {
                    l.tag.contains(n)
                }
            })
        }));
    }

    let linked = name.is_some() && !selected.is_empty();
    if !linked && (name.is_none() || target_files.len() == 1) {
        selected.extend(
            target_files
                .iter()
                .filter(|f| index.contains_file(f))
                .map(String::as_str),
        );
    }
    AnchorSelection {
        decls,
        labels,
        non_ast,
        suites,
        hidden_internal_declarations,
        sources: selected,
        linked,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_anchor_scan_report(
    index: &SymbolIndex,
    bound: Option<&BoundWorkspace<'_>>,
    pin: Option<&Pinfile>,
    target_files: &[String],
    scope_label: String,
    owners: Vec<String>,
    unbound_symbols: Vec<String>,
    selection: AnchorSelection<'_>,
    test_links_by_file: &AnchorTestLinks,
    opts: &AnchorScanOptions,
    fidelity: Option<IndexFidelity>,
) -> AnchorScanReport {
    let AnchorSelection {
        mut decls,
        mut labels,
        non_ast,
        mut suites,
        hidden_internal_declarations,
        sources,
        linked,
    } = selection;
    let mut verifiers = Vec::new();
    let mut linked_files = BTreeMap::new();
    let name = opts.match_name.as_deref().filter(|s| !s.is_empty());
    let matches = |s: &SymbolSpan| {
        name.is_none_or(|n| name_rank(s, n).is_some_and(|r| !opts.exact || r <= 1))
    };
    // Links are file-level evidence. A matched production declaration selects
    // the file's tests regardless of their names. With no production hit a
    // scoped query can still look up a test by its own name.
    for file in sources {
        if index.contains_file(file) {
            verifiers.extend(
                index
                    .file(file)
                    .iter()
                    .filter(|s| s.is_test() && s.as_decl().is_some() && (linked || matches(s)))
                    .map(|span| Verifier {
                        link_kind: LinkKind::Inline,
                        file,
                        span: Some(span),
                    }),
            );
        }
        if let Some(links) = test_links_by_file.get(file) {
            for (test, &kind) in links {
                if linked || target_files.binary_search(test).is_err() {
                    let best = linked_files.entry(test.as_str()).or_insert(kind);
                    *best = (*best).min(kind);
                }
            }
        }
    }

    for (file, link_kind) in linked_files {
        let mut spans = index.file_test_entries(file);
        if spans.is_empty() {
            if index.role(file) != Some(ael_ast::Role::Test) {
                if linked || name.is_none_or(|n| file.contains(n)) {
                    verifiers.push(Verifier {
                        link_kind,
                        file,
                        span: None,
                    });
                }
                continue;
            }
            spans.extend(
                index
                    .file_verification_spans(file)
                    .iter()
                    .filter(|s| s.as_decl().is_some() && s.is_test()),
            );
            if spans.is_empty() {
                suites.insert(file);
            }
        }
        verifiers.extend(
            spans
                .into_iter()
                .filter(|s| linked || matches(s))
                .filter(|s| {
                    target_files
                        .binary_search_by(|f| f.as_str().cmp(file))
                        .is_err()
                        || !matches(s)
                })
                .map(|span| Verifier {
                    link_kind,
                    file,
                    span: Some(span),
                }),
        );
    }
    decls.sort_by_key(|s| {
        (
            name.and_then(|n| name_rank(s, n)),
            !s.kind().is_callable(),
            s.file.as_str(),
            !s.is_public(),
            s.bytes.start,
            &s.qualified,
        )
    });
    labels.sort_by_key(|l| (l.file.as_str(), l.line, &l.tag));
    verifiers.sort_by_key(|v| {
        (
            v.link_kind,
            !v.span.is_some_and(SymbolSpan::is_test_entry),
            v.file,
            v.span.map(|s| s.bytes.start),
        )
    });
    let suites: Vec<_> = suites.into_iter().collect();
    let total = non_ast.len() + decls.len() + labels.len() + verifiers.len() + suites.len();
    let offset = opts.offset.min(total);
    let limit = if opts.limit == 0 { total } else { opts.limit };
    let verifier_start = non_ast.len() + decls.len() + labels.len();
    let verifier_end = verifier_start + verifiers.len();
    let mut next = offset.saturating_add(limit).min(total);
    if linked && offset < verifier_end {
        let cap = offset.max(verifier_start).saturating_add(VERIFIER_PREVIEW);
        if cap < verifier_end {
            next = next.min(cap);
        }
    }
    let bound_symbols = symbol_bound_by_map(bound, pin);
    let recovery = match (name, target_files) {
        (Some(n), [file]) if decls.is_empty() && opts.path.is_some() && scope_label == *file => {
            Some(recovery(index, file, n, &bound_symbols))
        }
        _ => None,
    };
    let mut page = Window {
        skip: offset,
        remaining: next - offset,
    };
    let non_ast_recipes = page.take(&non_ast).iter().map(|f| file_recipe(f)).collect();
    let declarations = PagedSection {
        total: decls.len(),
        offset: page.skip.min(decls.len()),
        limit: opts.limit,
        items: page
            .take(&decls)
            .iter()
            .map(|s| declaration(index, s, &bound_symbols, false))
            .collect(),
        next_command: None,
    };
    let labels_total = labels.len();
    let bound_labels = label_bound_by_map(bound, pin);
    let labels = page
        .take(&labels)
        .iter()
        .map(|l| AnchorLabelRow {
            file: l.file.to_string(),
            tag: l.tag.clone(),
            line_start: l.line,
            line_end: l.line,
            recipe: format!("impl.label({})", quoted(&l.tag)),
            bound_by: bound_labels
                .get(&(l.file.to_string(), l.tag.clone()))
                .cloned()
                .unwrap_or_default(),
        })
        .collect();
    let test_candidates = AnchorTestCandidates {
        verifiers_total: verifiers.len(),
        verifiers_remaining: verifier_end.saturating_sub(next.max(verifier_start)),
        verifiers: page.take(&verifiers).iter().map(|v| v.row(index, &bound_symbols)).collect(),
        macro_suites_total: suites.len(),
        macro_suites: page.take(&suites).iter().map(|file| MacroTestSuiteRow {
            file: (*file).to_owned(),
            note: "0 indexed test entries (macro-generated or unindexed suite); bind in `verifiers` with `impl.file` (never `@ael-label` in test-role files)".to_owned(),
            recipe: format!("impl.file({}, purpose = \"<name the assertion>\")", quoted(file)),
        }).collect(),
    };
    AnchorScanReport {
        offset,
        total,
        next_command: (next < total).then(|| opts.continuation(next)),
        scope: scope_label,
        files_scanned: target_files.len(),
        owners,
        unbound_symbols,
        non_ast_recipes,
        declarations,
        hidden_internal_declarations,
        recovery,
        labels,
        labels_total,
        test_candidates,
        fidelity,
    }
}

fn render_recovery(out: &mut String, recovery: &AnchorRecovery) {
    if !recovery.elsewhere_exact.is_empty() {
        out.push_str("\n# exact matches elsewhere:\n");
        for row in &recovery.elsewhere_exact {
            let _ = writeln!(
                out,
                "{}:{} ({}) {}",
                row.file,
                row.line_start,
                row.visibility,
                row.recipe.as_deref().unwrap_or("(unbindable)")
            );
        }
    }
    if !recovery.nearby_names.is_empty() {
        let _ = writeln!(out, "nearby names: {}", recovery.nearby_names.join(", "));
    }
}

/// Render a structured [`AnchorScanReport`] as compact Markdown.
#[must_use]
pub fn render_anchor_scan_markdown(report: &AnchorScanReport) -> String {
    let mut out = String::new();
    if let Some(banner) = report
        .fidelity
        .as_ref()
        .and_then(IndexFidelity::warning_banner)
    {
        let _ = writeln!(out, "{banner}\n");
    }
    let owner = if report.owners.is_empty() {
        "unavailable".to_owned()
    } else {
        report.owners.join(", ")
    };
    let _ = writeln!(
        out,
        "Scope: {} ({} file{} scanned, showing {}-{} of {} declarations)",
        report.scope,
        report.files_scanned,
        if report.files_scanned == 1 { "" } else { "s" },
        if report.declarations.items.is_empty() {
            0
        } else {
            report.declarations.offset + 1
        },
        report.declarations.offset + report.declarations.items.len(),
        report.declarations.total
    );
    let _ = writeln!(out, "owner: {owner}");
    if report.hidden_internal_declarations > 0 {
        let _ = writeln!(
            out,
            "note: {} internal declaration{} hidden; pass `--internal` to include them.",
            report.hidden_internal_declarations,
            if report.hidden_internal_declarations == 1 {
                ""
            } else {
                "s"
            }
        );
    }
    if !report.unbound_symbols.is_empty() {
        let _ = writeln!(
            out,
            "unbound symbols (bind/unbound-symbol): {}",
            report.unbound_symbols.join(", ")
        );
    }
    for recipe in &report.non_ast_recipes {
        let _ = writeln!(out, "{recipe}  # non-AST file");
    }

    if report.declarations.items.is_empty() {
        if report.declarations.total == 0 && report.non_ast_recipes.is_empty() {
            out.push_str("# no matching indexed declaration\n");
        }
    } else {
        out.push_str("\n# declarations:\n");
        for row in &report.declarations.items {
            let status = match row.resolution_status {
                AnchorResolutionStatus::Unique => "unique".to_owned(),
                AnchorResolutionStatus::Ambiguous => {
                    format!(
                        "ambiguous (collides with {})",
                        row.colliding_files.join(", ")
                    )
                }
                AnchorResolutionStatus::Unbindable => "unbindable".to_owned(),
            };
            let sig = row
                .signature
                .as_deref()
                .map(|s| format!("  {s}"))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "- {}:{} {} `{}` ({}){sig}",
                row.file, row.line_start, row.kind, row.qualified, row.visibility
            );
            let mut meta = vec![format!("status: {status}")];
            if row.is_test_entry {
                meta.push("candidate test entry".to_owned());
            }
            if !row.bound_by.is_empty() {
                let bindings: Vec<String> = row
                    .bound_by
                    .iter()
                    .map(|b| {
                        let kind = match b.kind {
                            AnchorBindingKind::Code => "code",
                            AnchorBindingKind::Verifier => "verifier",
                        };
                        match b.pin_state {
                            Some(pin) => format!("{} ({kind}, pin: {pin:?})", b.entity),
                            None => format!("{} ({kind})", b.entity),
                        }
                    })
                    .collect();
                meta.push(format!("bound by: {}", bindings.join(", ")));
            }
            let _ = writeln!(out, "  {}", meta.join(" | "));
            if let Some(recipe) = &row.recipe {
                let _ = writeln!(out, "  {recipe}");
            }
        }
    }

    if let Some(recovery) = &report.recovery {
        render_recovery(&mut out, recovery);
    }
    if !report.labels.is_empty() {
        out.push_str("\n# labels:\n");
        for lbl in &report.labels {
            let _ = writeln!(out, "{}  # {}:{}", lbl.recipe, lbl.file, lbl.line_start);
        }
    }

    let mut seen_files = BTreeSet::new();
    let mut group = None;
    for entry in &report.test_candidates.verifiers {
        if group != Some(entry.link_kind) {
            group = Some(entry.link_kind);
            let _ = writeln!(out, "\n# {}:", entry.link_kind.title());
        }
        if entry.link_kind != LinkKind::Inline
            && entry
                .recipe
                .as_ref()
                .is_none_or(|r| r != &file_recipe(&entry.file))
            && seen_files.insert(entry.file.as_str())
        {
            let _ = writeln!(out, "{}  # linked test file", file_recipe(&entry.file));
        }
        let kind_note = if entry.is_test_entry {
            "candidate test"
        } else {
            "test-role helper / file"
        };
        let recipe = entry.recipe.as_deref().unwrap_or("(ambiguous)");
        let _ = writeln!(
            out,
            "- {}:{} `{}` [{kind_note}] -> {recipe}",
            entry.file, entry.line_start, entry.qualified
        );
    }
    if !report.test_candidates.macro_suites.is_empty() {
        out.push_str("\n# macro / unindexed test suites:\n");
        for suite in &report.test_candidates.macro_suites {
            let _ = writeln!(out, "- {} — {}", suite.file, suite.note);
            let _ = writeln!(out, "  {}", suite.recipe);
        }
    }
    let remaining = report.test_candidates.verifiers_remaining;
    if remaining > 0 {
        let _ = writeln!(out, "+{remaining} more verifiers");
    }
    if let Some(next) = &report.next_command {
        let _ = writeln!(out, "\nNext page: `{next}`");
    }
    out
}

pub(crate) fn file_recipe(path: &str) -> String {
    format!("impl.file({})", quoted(path))
}

fn quoted(value: &str) -> Value {
    Value::String(value.to_owned())
}
