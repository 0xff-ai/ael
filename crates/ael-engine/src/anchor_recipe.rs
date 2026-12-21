use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use ael_ast::{SymbolIndex, SymbolSpan};
use ael_model::{EntityKey, Pinfile, SymbolRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::fidelity::IndexFidelity;
use crate::git::DEFAULT_GIT_WINDOW;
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

fn same_row_declaration(other: &SymbolSpan, row: &AnchorDeclRow, canonical: &str) -> bool {
    other.file.as_str() == row.file.as_str()
        && other.canonical_name().as_ref() == canonical
        && other.start_line() == row.line_start
        && other.end_line() == row.line_end
        && other.bytes.start == row.byte_start
        && other.bytes.end == row.byte_end
}

fn bounded_page<T>(items: Vec<T>, offset: usize, limit: usize) -> (Vec<T>, usize) {
    let total = items.len();
    let start = offset.min(total);
    let count = if limit == 0 { total } else { limit };
    let page = items.into_iter().skip(start).take(count).collect();
    (page, total)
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

/// Context about tests linked to a target file for `ael scan --anchors`.
#[derive(Debug, Default)]
pub(crate) struct AnchorTestLinks {
    pub importing_tests: Vec<String>,
    pub cochanged_tests: Vec<String>,
    pub sibling_tests: Vec<String>,
}

/// Options controlling structured `ael scan --anchors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnchorScanOptions {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub match_name: Option<String>,
    #[serde(default)]
    pub internal: bool,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_anchor_limit")]
    pub limit: usize,
    #[serde(default = "default_anchor_git_window")]
    pub git_window: usize,
}

const fn default_anchor_limit() -> usize {
    DEFAULT_SCAN_LIMIT
}

const fn default_anchor_git_window() -> usize {
    DEFAULT_GIT_WINDOW
}

impl Default for AnchorScanOptions {
    fn default() -> Self {
        Self {
            path: None,
            match_name: None,
            internal: false,
            offset: 0,
            limit: DEFAULT_SCAN_LIMIT,
            git_window: DEFAULT_GIT_WINDOW,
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
pub struct TestCandidateEntry {
    pub file: String,
    pub qualified: String,
    pub line_start: usize,
    pub is_test_entry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bound_by: Vec<BoundByEntry>,
}

/// Test-role file with zero indexed test entries (e.g. macro-generated test suites).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MacroTestSuiteRow {
    pub file: String,
    pub note: String,
    pub recipe: String,
}

/// Candidate test verifiers grouped by the evidence linking them to the queried target(s).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorTestCandidates {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inline_tests: Vec<TestCandidateEntry>,
    #[serde(default)]
    pub inline_tests_total: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub importing_tests: Vec<TestCandidateEntry>,
    #[serde(default)]
    pub importing_tests_total: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cochanged_tests: Vec<TestCandidateEntry>,
    #[serde(default)]
    pub cochanged_tests_total: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sibling_tests: Vec<TestCandidateEntry>,
    #[serde(default)]
    pub sibling_tests_total: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bound_verifiers: Vec<TestCandidateEntry>,
    #[serde(default)]
    pub bound_verifiers_total: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macro_suites: Vec<MacroTestSuiteRow>,
    #[serde(default)]
    pub macro_suites_total: usize,
}

/// Structured, paginated report returned by `ael scan --anchors`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorScanReport {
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

/// Callable-first declaration ordering tier for `ael scan --anchors`.
fn anchor_decl_sort_tier(row: &AnchorDeclRow) -> u8 {
    let callable = matches!(row.kind.as_str(), "function" | "method");
    let public = row.visibility == "pub";
    match (callable, public) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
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
    test_links_by_file: &BTreeMap<String, AnchorTestLinks>,
    opts: &AnchorScanOptions,
    fidelity: Option<IndexFidelity>,
) -> AnchorScanReport {
    let bound_symbols = symbol_bound_by_map(bound, pin);
    let bound_labels = label_bound_by_map(bound, pin);
    let all_files = BTreeSet::new();

    struct PendingDecl {
        row: AnchorDeclRow,
        canonical: String,
        is_prod: bool,
    }

    let mut pending_decls = Vec::new();
    let mut hidden_internal_declarations = 0usize;
    let mut label_rows = Vec::new();
    let mut non_ast_recipes = Vec::new();
    let mut inline_tests = Vec::new();
    let mut importing_test_files = BTreeSet::new();
    let mut cochanged_test_files = BTreeSet::new();
    let mut sibling_test_files = BTreeSet::new();
    let mut seen_inline = BTreeSet::new();
    let mut seen_bound_verifiers = BTreeSet::new();
    let mut bound_verifiers = Vec::new();

    let match_name = opts.match_name.as_deref().filter(|s| !s.is_empty());

    for file in target_files {
        if ael_langs::builtins()
            .language_for_path(Path::new(file))
            .is_none()
        {
            non_ast_recipes.push(file_recipe(file));
            continue;
        }
        let is_prod = index.contains_file(file);
        let (scope, spans) = if is_prod {
            (AnchorScope::Code(&all_files), index.file(file))
        } else {
            (
                AnchorScope::Verification,
                index.file_verification_spans(file),
            )
        };

        for span in spans.iter().filter(|span| span.as_decl().is_some()) {
            if is_prod && span.is_test() {
                if match_name.is_none_or(|n| span.qualified.contains(n) || span.name.contains(n))
                    && seen_inline.insert((file.clone(), span.bytes.start, span.bytes.end))
                {
                    let key = (span.file.to_string(), span.bytes.start, span.bytes.end);
                    let bound_by = bound_symbols.get(&key).cloned().unwrap_or_default();
                    let entry = TestCandidateEntry {
                        file: file.clone(),
                        qualified: span.qualified.clone(),
                        line_start: span.start_line(),
                        is_test_entry: span.is_test_entry(),
                        recipe: AnchorScope::Verification.recipe(index, span),
                        bound_by: bound_by.clone(),
                    };
                    if bound_by
                        .iter()
                        .any(|b| b.kind == AnchorBindingKind::Verifier)
                        && seen_bound_verifiers.insert(key)
                    {
                        bound_verifiers.push(entry.clone());
                    }
                    inline_tests.push(entry);
                }
                continue;
            }
            if is_prod && !opts.internal && span.is_restricted() {
                if match_name.is_none_or(|n| span.qualified.contains(n) || span.name.contains(n)) {
                    hidden_internal_declarations += 1;
                }
                continue;
            }
            if match_name.is_some_and(|n| !span.qualified.contains(n) && !span.name.contains(n)) {
                continue;
            }

            let recipe = scope.recipe(index, span);
            let resolution_status = if recipe.is_some() {
                AnchorResolutionStatus::Unique
            } else {
                AnchorResolutionStatus::Unbindable
            };
            let visibility = if span.is_test() {
                "test"
            } else if span.is_public() {
                "pub"
            } else if span.is_restricted() {
                "internal"
            } else {
                "private"
            }
            .to_owned();

            let key = (span.file.to_string(), span.bytes.start, span.bytes.end);
            let bound_by = bound_symbols.get(&key).cloned().unwrap_or_default();

            pending_decls.push(PendingDecl {
                canonical: span.canonical_name().into_owned(),
                is_prod,
                row: AnchorDeclRow {
                    file: file.clone(),
                    qualified: span.qualified.clone(),
                    name: span.name.clone(),
                    kind: format!("{:?}", span.kind()).to_ascii_lowercase(),
                    line_start: span.start_line(),
                    line_end: span.end_line(),
                    byte_start: span.bytes.start,
                    byte_end: span.bytes.end,
                    visibility,
                    signature: span.signature().map(str::to_owned),
                    is_test_entry: span.is_test_entry(),
                    resolution_status,
                    colliding_files: Vec::new(),
                    recipe,
                    bound_by,
                },
            });
        }

        for label in index.file_labels(file) {
            if match_name.is_none_or(|n| label.tag.contains(n)) {
                let bound_by = bound_labels
                    .get(&(file.clone(), label.tag.clone()))
                    .cloned()
                    .unwrap_or_default();
                label_rows.push(AnchorLabelRow {
                    file: file.clone(),
                    tag: label.tag.clone(),
                    line_start: label.line,
                    line_end: label.line,
                    recipe: format!("impl.label({})", quoted(&label.tag)),
                    bound_by,
                });
            }
        }

        if let Some(links) = test_links_by_file.get(file) {
            for tf in &links.importing_tests {
                if tf != file {
                    importing_test_files.insert(tf.clone());
                }
            }
            for tf in &links.cochanged_tests {
                if tf != file {
                    cochanged_test_files.insert(tf.clone());
                }
            }
            for tf in &links.sibling_tests {
                if tf != file {
                    sibling_test_files.insert(tf.clone());
                }
            }
        }
    }

    pending_decls.sort_by(|a, b| {
        (
            &a.row.file,
            anchor_decl_sort_tier(&a.row),
            a.row.line_start,
            a.row.byte_start,
            &a.row.qualified,
        )
            .cmp(&(
                &b.row.file,
                anchor_decl_sort_tier(&b.row),
                b.row.line_start,
                b.row.byte_start,
                &b.row.qualified,
            ))
    });
    label_rows
        .sort_by(|a, b| (&a.file, a.line_start, &a.tag).cmp(&(&b.file, b.line_start, &b.tag)));

    // Compute collision evidence lazily only for the paginated declaration slice.
    let total_decls = pending_decls.len();
    let start = opts.offset.min(total_decls);
    let count = if opts.limit == 0 {
        total_decls
    } else {
        opts.limit
    };
    let end = (start + count).min(total_decls);
    for pending in &mut pending_decls[start..end] {
        let bare_matches: Vec<&SymbolSpan> = if pending.is_prod {
            index.resolve(&pending.row.name).collect()
        } else {
            index.resolve_verification_target_in(None, &pending.row.name)
        };
        pending.row.colliding_files = bare_matches
            .iter()
            .filter(|&&other| !same_row_declaration(other, &pending.row, &pending.canonical))
            .map(|other| format!("{}:{}", other.file, other.start_line()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        pending.row.resolution_status =
            match (&pending.row.recipe, pending.row.colliding_files.is_empty()) {
                (Some(_), true) => AnchorResolutionStatus::Unique,
                (Some(_), false) => AnchorResolutionStatus::Ambiguous,
                (None, _) => AnchorResolutionStatus::Unbindable,
            };
    }
    let decl_rows: Vec<AnchorDeclRow> = pending_decls.into_iter().map(|p| p.row).collect();

    let mut macro_suites_map: BTreeMap<String, MacroTestSuiteRow> = BTreeMap::new();
    let expand_test_files = |files: &BTreeSet<String>,
                             macro_suites: &mut BTreeMap<String, MacroTestSuiteRow>,
                             bound_verifiers: &mut Vec<TestCandidateEntry>,
                             seen_bound: &mut BTreeSet<(String, usize, usize)>|
     -> Vec<TestCandidateEntry> {
        let mut out = Vec::new();
        for tf in files {
            let entries = index.file_test_entries(tf);
            if entries.is_empty() {
                if index.role(tf) == Some(ael_ast::Role::Test) {
                    let helpers: Vec<&SymbolSpan> = index
                        .file_verification_spans(tf)
                        .iter()
                        .filter(|span| span.as_decl().is_some() && span.is_test())
                        .collect();
                    if helpers.is_empty() {
                        macro_suites
                            .entry(tf.clone())
                            .or_insert_with(|| MacroTestSuiteRow {
                                file: tf.clone(),
                                note: "0 indexed test entries (macro-generated or unindexed suite); bind in `verifiers` with `impl.file` (never `@ael-label` in test-role files)".to_owned(),
                                recipe: format!(
                                    "impl.file({}, purpose = \"<name the assertion>\")",
                                    quoted(tf)
                                ),
                            });
                    } else {
                        for span in helpers {
                            if match_name.is_some_and(|n| {
                                !span.qualified.contains(n) && !span.name.contains(n)
                            }) {
                                continue;
                            }
                            let key = (span.file.to_string(), span.bytes.start, span.bytes.end);
                            let bound_by = bound_symbols.get(&key).cloned().unwrap_or_default();
                            let entry = TestCandidateEntry {
                                file: tf.clone(),
                                qualified: span.qualified.clone(),
                                line_start: span.start_line(),
                                is_test_entry: span.is_test_entry(),
                                recipe: AnchorScope::Verification.recipe(index, span),
                                bound_by: bound_by.clone(),
                            };
                            if bound_by
                                .iter()
                                .any(|b| b.kind == AnchorBindingKind::Verifier)
                                && seen_bound.insert(key)
                            {
                                bound_verifiers.push(entry.clone());
                            }
                            out.push(entry);
                        }
                    }
                } else {
                    if match_name.is_some_and(|n| !tf.contains(n)) {
                        continue;
                    }
                    // Non-AST test files (e.g. `.tcl`, `.sh`) have no indexed symbols; surface
                    // their exact `impl.file(...)` recipe directly in the linked test group.
                    out.push(TestCandidateEntry {
                        file: tf.clone(),
                        qualified: tf.clone(),
                        line_start: 1,
                        is_test_entry: false,
                        recipe: Some(file_recipe(tf)),
                        bound_by: Vec::new(),
                    });
                }
                continue;
            }
            for span in entries {
                if match_name.is_some_and(|n| !span.qualified.contains(n) && !span.name.contains(n))
                {
                    continue;
                }
                let key = (span.file.to_string(), span.bytes.start, span.bytes.end);
                let bound_by = bound_symbols.get(&key).cloned().unwrap_or_default();
                let entry = TestCandidateEntry {
                    file: tf.clone(),
                    qualified: span.qualified.clone(),
                    line_start: span.start_line(),
                    is_test_entry: true,
                    recipe: AnchorScope::Verification.recipe(index, span),
                    bound_by: bound_by.clone(),
                };
                if bound_by
                    .iter()
                    .any(|b| b.kind == AnchorBindingKind::Verifier)
                    && seen_bound.insert(key)
                {
                    bound_verifiers.push(entry.clone());
                }
                out.push(entry);
            }
        }
        out.sort_by(|a, b| {
            (&a.file, a.line_start, &a.qualified).cmp(&(&b.file, b.line_start, &b.qualified))
        });
        out
    };

    // Also inspect any directly queried Role::Test files with zero indexed test entries.
    for file in target_files {
        if index.role(file) == Some(ael_ast::Role::Test)
            && index.file_test_entries(file).is_empty()
            && !index
                .file_verification_spans(file)
                .iter()
                .any(|span| span.as_decl().is_some() && span.is_test())
        {
            macro_suites_map
                .entry(file.clone())
                .or_insert_with(|| MacroTestSuiteRow {
                    file: file.clone(),
                    note: "0 indexed test entries (macro-generated or unindexed suite); bind in `verifiers` with `impl.file` (never `@ael-label` in test-role files)".to_owned(),
                    recipe: format!(
                        "impl.file({}, purpose = \"<name the assertion>\")",
                        quoted(file)
                    ),
                });
        }
    }

    let importing_tests = expand_test_files(
        &importing_test_files,
        &mut macro_suites_map,
        &mut bound_verifiers,
        &mut seen_bound_verifiers,
    );
    let cochanged_tests = expand_test_files(
        &cochanged_test_files,
        &mut macro_suites_map,
        &mut bound_verifiers,
        &mut seen_bound_verifiers,
    );
    let sibling_tests = expand_test_files(
        &sibling_test_files,
        &mut macro_suites_map,
        &mut bound_verifiers,
        &mut seen_bound_verifiers,
    );
    inline_tests.sort_by(|a, b| {
        (&a.file, a.line_start, &a.qualified).cmp(&(&b.file, b.line_start, &b.qualified))
    });
    bound_verifiers.sort_by(|a, b| {
        (&a.file, a.line_start, &a.qualified).cmp(&(&b.file, b.line_start, &b.qualified))
    });

    let (labels, labels_total) = bounded_page(label_rows, opts.offset, opts.limit);
    let (inline_tests, inline_tests_total) = bounded_page(inline_tests, opts.offset, opts.limit);
    let (importing_tests, importing_tests_total) =
        bounded_page(importing_tests, opts.offset, opts.limit);
    let (cochanged_tests, cochanged_tests_total) =
        bounded_page(cochanged_tests, opts.offset, opts.limit);
    let (sibling_tests, sibling_tests_total) = bounded_page(sibling_tests, opts.offset, opts.limit);
    let (bound_verifiers, bound_verifiers_total) =
        bounded_page(bound_verifiers, opts.offset, opts.limit);
    let (macro_suites, macro_suites_total) = bounded_page(
        macro_suites_map.into_values().collect(),
        opts.offset,
        opts.limit,
    );

    let declarations = PagedSection::paginate_with_command(
        decl_rows,
        opts.offset,
        opts.limit,
        |next_offset, limit| {
            let mut cmd = String::from("ael scan --anchors");
            if let Some(p) = opts.path.as_deref().filter(|s| !s.is_empty()) {
                let _ = write!(cmd, " --path {}", quote(p));
            }
            if let Some(m) = opts.match_name.as_deref().filter(|s| !s.is_empty()) {
                let _ = write!(cmd, " --match {}", quote(m));
            }
            if opts.internal {
                cmd.push_str(" --internal");
            }
            if opts.git_window != DEFAULT_GIT_WINDOW {
                let _ = write!(cmd, " --git-window {}", opts.git_window);
            }
            let _ = write!(cmd, " --offset {next_offset} --limit {limit}");
            cmd
        },
    );

    AnchorScanReport {
        scope: scope_label,
        files_scanned: target_files.len(),
        owners,
        unbound_symbols,
        non_ast_recipes,
        declarations,
        hidden_internal_declarations,
        labels,
        labels_total,
        test_candidates: AnchorTestCandidates {
            inline_tests,
            inline_tests_total,
            importing_tests,
            importing_tests_total,
            cochanged_tests,
            cochanged_tests_total,
            sibling_tests,
            sibling_tests_total,
            bound_verifiers,
            bound_verifiers_total,
            macro_suites,
            macro_suites_total,
        },
        fidelity,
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
        if report.non_ast_recipes.is_empty() {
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
        if let Some(next) = &report.declarations.next_command {
            let _ = writeln!(out, "\nNext page: `{next}`");
        }
    }

    if !report.labels.is_empty() {
        out.push_str("\n# labels:\n");
        for lbl in &report.labels {
            let _ = writeln!(out, "{}  # {}:{}", lbl.recipe, lbl.file, lbl.line_start);
        }
    }

    let write_test_group = |out: &mut String,
                            title: &str,
                            entries: &[TestCandidateEntry],
                            show_file_fallback: bool| {
        if entries.is_empty() {
            return;
        }
        let _ = writeln!(out, "\n# {title}:");
        let mut seen_files = BTreeSet::new();
        for entry in entries {
            if show_file_fallback && seen_files.insert(entry.file.as_str()) {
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
    };
    write_test_group(
        &mut out,
        "inline test symbols",
        &report.test_candidates.inline_tests,
        false,
    );
    write_test_group(
        &mut out,
        "importing tests",
        &report.test_candidates.importing_tests,
        true,
    );
    write_test_group(
        &mut out,
        "co-changed tests",
        &report.test_candidates.cochanged_tests,
        true,
    );
    write_test_group(
        &mut out,
        "sibling tests",
        &report.test_candidates.sibling_tests,
        true,
    );
    if !report.test_candidates.macro_suites.is_empty() {
        out.push_str("\n# macro / unindexed test suites:\n");
        for suite in &report.test_candidates.macro_suites {
            let _ = writeln!(out, "- {} — {}", suite.file, suite.note);
            let _ = writeln!(out, "  {}", suite.recipe);
        }
    }
    out
}

pub(crate) fn file_recipe(path: &str) -> String {
    format!("impl.file({})", quoted(path))
}

fn quoted(value: &str) -> Value {
    Value::String(value.to_owned())
}
