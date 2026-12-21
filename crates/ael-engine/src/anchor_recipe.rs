use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::Path;

use ael_ast::{ByteSpan, SymbolIndex, SymbolSpan};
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

    fn bare_recipe(self, index: &SymbolIndex, span: &SymbolSpan) -> Option<String> {
        let flat_namespace = span.language().is_some_and(|lang| {
            ael_langs::builtins()
                .meta_expect(lang)
                .capabilities
                .flat_namespace
        });
        let bare = SymbolRef::new(&span.name);
        (!flat_namespace)
            .then(|| self.resolve(index, &bare))
            .and_then(|(res, matches)| match res {
                AnchorResolution::Unique(found)
                    if matches.len() == 1 && same_declaration(found, span) =>
                {
                    Some(format!("impl.symbol({})", quoted(&span.name)))
                }
                _ => None,
            })
    }

    pub(crate) fn recipe(self, index: &SymbolIndex, span: &SymbolSpan) -> Option<String> {
        self.bare_recipe(index, span)
            .or_else(|| self.file_symbol_recipe(index, span))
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
    let all_files = BTreeSet::new();
    AnchorScope::Code(&all_files)
        .bare_recipe(index, span)
        .unwrap_or_else(|| {
            format!(
                "impl.symbol({}, file={})",
                quoted(file_recipe_name),
                quoted(span.file.as_str())
            )
        })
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
    pub targets: Vec<String>,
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
            targets: Vec::new(),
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

impl AnchorPinStatus {
    pub(crate) const fn into_pin_state(self) -> ael_model::PinState {
        match self {
            Self::Unavailable => ael_model::PinState::Unavailable,
            Self::Match => ael_model::PinState::Match,
            Self::Unpinned => ael_model::PinState::Unpinned,
            Self::Drifted => ael_model::PinState::SignatureChanged,
        }
    }
}

pub(crate) fn span_visibility(span: &SymbolSpan) -> &'static str {
    if span.is_test() {
        "test"
    } else if span.is_public() {
        "pub"
    } else if span.is_restricted() {
        "internal"
    } else {
        "private"
    }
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, strum::Display,
)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum AnchorTargetStatus {
    Resolved,
    Ambiguous,
    NotFound,
    InvalidTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorTargetResult {
    pub target: String,
    pub status: AnchorTargetStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_recipe: Option<String>,
    pub declarations: Vec<AnchorDeclRow>,
    pub verifiers: Vec<AnchorVerifierRow>,
    pub verifiers_remaining: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<AnchorRecovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Structured, paginated report returned by `ael scan --anchors`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchorScanReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<AnchorTargetResult>,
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

#[derive(Default)]
struct SymbolBindings<'a>(BTreeMap<(&'a str, ByteSpan), BTreeSet<BoundByEntry>>);

impl<'a> SymbolBindings<'a> {
    fn build(bound: Option<&BoundWorkspace<'a>>, pin: Option<&Pinfile>) -> Self {
        let mut result = Self::default();
        let Some(bound) = bound else { return result };
        for (entity, binding) in &bound.graph().impl_bindings {
            let mut record = |scope: AnchorScope<'_>, reference: &SymbolRef| {
                let (AnchorResolution::Unique(span), _) = scope.resolve(bound.index(), reference)
                else {
                    return;
                };
                let (kind, pin_state) = match scope {
                    AnchorScope::Code(_) => (
                        AnchorBindingKind::Code,
                        crate::drift::pin::compare_code_symbol_pin(pin, entity, span),
                    ),
                    AnchorScope::Verification => (
                        AnchorBindingKind::Verifier,
                        crate::drift::pin::compare_verifier_symbol_pin(pin, entity, span),
                    ),
                };
                result
                    .0
                    .entry((span.file.as_str(), span.bytes))
                    .or_default()
                    .insert(BoundByEntry {
                        entity: entity.clone(),
                        kind,
                        pin_state,
                    });
            };
            let scope = AnchorScope::Code(bound.owned_files_for_entity(entity));
            for symbol in binding.symbol_refs() {
                record(scope, symbol);
            }
            for verifier in &binding.verifiers {
                if let ael_model::VerifierRef::Symbol(symbol) = verifier {
                    record(AnchorScope::Verification, symbol);
                }
            }
        }
        result
    }

    fn for_span<'b>(&'b self, span: &'b SymbolSpan) -> impl Iterator<Item = &'b BoundByEntry> {
        self.0
            .get(&(span.file.as_str(), span.bytes))
            .into_iter()
            .flatten()
    }
}

fn label_bound_by_map(
    bound: Option<&BoundWorkspace<'_>>,
    pin: Option<&Pinfile>,
) -> BTreeMap<(String, String), Vec<BoundByEntry>> {
    let mut map: BTreeMap<(String, String), BTreeSet<BoundByEntry>> = BTreeMap::new();
    let Some(bound) = bound else {
        return BTreeMap::new();
    };
    for (entity, binding) in &bound.graph().impl_bindings {
        let mut record = |kind, files: &BTreeSet<String>, tag: &str| {
            let matches = bound.index().resolve_label(files, tag);
            let pin_state = crate::drift::pin::compare_label_pin(pin, entity, tag, &matches);
            for span in matches {
                map.entry((span.file.to_string(), tag.to_owned()))
                    .or_default()
                    .insert(BoundByEntry {
                        entity: entity.clone(),
                        kind,
                        pin_state,
                    });
            }
        };
        let files = bound.owned_files_for_entity(entity);
        for label in binding.code_label_refs() {
            record(AnchorBindingKind::Code, files, &label.tag);
        }
        for verifier in &binding.verifiers {
            if let ael_model::VerifierRef::Label(label) = verifier {
                record(
                    AnchorBindingKind::Verifier,
                    &bound.verifier_scoped_files(entity),
                    &label.tag,
                );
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

impl AnchorDeclRow {
    fn from_span(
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
        let visibility = span_visibility(span);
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
            bound_by: bindings.for_span(span).cloned().collect(),
        }
    }
}

/// The offset counts rows across sections in render order. Only materialize the
/// intersection of each section with this page, including on verifier-only pages.
struct Window {
    skip: usize,
    remaining: usize,
    total: usize,
    shown: usize,
    preview: usize,
}

impl Window {
    fn new(opts: &AnchorScanOptions) -> Self {
        Self {
            skip: opts.offset,
            remaining: if opts.limit == 0 {
                usize::MAX
            } else {
                opts.limit
            },
            total: 0,
            shown: 0,
            preview: if opts.limit == 0 {
                usize::MAX
            } else {
                VERIFIER_PREVIEW
            },
        }
    }

    fn continuation(&self, opts: &AnchorScanOptions) -> Option<String> {
        let next = opts.offset + self.shown;
        (next < self.total).then(|| opts.continuation(next))
    }

    // Batch declarations and errors come first. Interleave the verifier lists
    // in input order so the cursor is independent of page size.
    fn batch_verifiers(&mut self, counts: &[usize]) -> Vec<std::ops::Range<usize>> {
        self.total += counts.iter().sum::<usize>();
        let mut ranges = vec![0..0; counts.len()];
        let mut active: VecDeque<_> = (0..counts.len()).filter(|&i| counts[i] != 0).collect();
        while let Some(i) = active.pop_front() {
            let range = &mut ranges[i];
            if self.remaining == 0 || range.len() == self.preview {
                break;
            }
            if self.skip > 0 {
                self.skip -= 1;
                range.start += 1;
            } else {
                self.remaining -= 1;
                self.shown += 1;
            }
            range.end += 1;
            if range.end < counts[i] {
                active.push_back(i);
            }
        }
        ranges
    }

    fn verifiers<'a, T>(&mut self, all: &'a [T], preview: bool) -> (&'a [T], usize) {
        let available = all.len().saturating_sub(self.skip);
        if preview && available > self.preview {
            self.remaining = self.remaining.min(self.preview);
        }
        let visible = self.take(all);
        (visible, available - visible.len())
    }

    fn take<'a, T>(&mut self, rows: &'a [T]) -> &'a [T] {
        let start = self.skip.min(rows.len());
        self.skip -= start;
        let count = self.remaining.min(rows.len() - start);
        self.remaining -= count;
        self.total += rows.len();
        self.shown += count;
        &rows[start..start + count]
    }
}

impl AnchorScanOptions {
    fn name(&self) -> Option<&str> {
        self.match_name.as_deref().filter(|name| !name.is_empty())
    }

    fn matches(&self, span: &SymbolSpan) -> bool {
        self.name().is_none_or(|name| {
            if self.exact {
                is_exact(span, name)
            } else {
                name_rank(span, name).is_some()
            }
        })
    }

    fn continuation(&self, next_offset: usize) -> String {
        let mut cmd = String::from("ael scan --anchors");
        let mut option = |flag: &str, value: &str| {
            let separator = if value.starts_with('-') { '=' } else { ' ' };
            let _ = write!(cmd, " {flag}{separator}{}", quote(value));
        };
        if let Some(p) = self.path.as_deref().filter(|s| !s.is_empty()) {
            option("--path", p);
        }
        if let Some(m) = self.name() {
            let flag = if self.exact { "--exact" } else { "--match" };
            option(flag, m);
        }
        for target in &self.targets {
            option("--target", target);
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
                || {
                    Some(if index.role(self.file) == Some(ael_ast::Role::Test) {
                        suite_recipe(self.file)
                    } else {
                        file_recipe(self.file)
                    })
                },
                |s| AnchorScope::Verification.recipe(index, s),
            ),
            bound_by: self.span.map_or_else(Vec::new, |s| {
                bindings
                    .for_span(s)
                    .filter(|b| b.kind == AnchorBindingKind::Verifier)
                    .map(|b| b.entity.clone())
                    .collect()
            }),
        }
    }
}

const VERIFIER_PREVIEW: usize = 5;

fn name_rank(span: &SymbolSpan, name: &str) -> Option<u8> {
    if span.qualified == name || (span.name != name && span.matches_anchor(name)) {
        Some(0)
    } else if span.name == name {
        Some(1)
    } else if span.matches_package_anchor(name)
        || span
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

fn is_exact(span: &SymbolSpan, name: &str) -> bool {
    span.name == name || span.matches_anchor(name) || span.matches_package_anchor(name)
}

fn file_spans<'a>(index: &'a SymbolIndex, file: &str) -> &'a [SymbolSpan] {
    if index.contains_file(file) {
        index.file(file)
    } else {
        index.file_verification_spans(file)
    }
}

fn rank_declarations(decls: &mut [&SymbolSpan], name: Option<&str>) {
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
}

fn exact_matches<'a>(index: &'a SymbolIndex, name: &str) -> Vec<&'a SymbolSpan> {
    let mut hits: Vec<_> = index
        .exact_name_candidates(name)
        .filter(|s| s.as_decl().is_some() && is_exact(s, name))
        .collect();
    rank_declarations(&mut hits, Some(name));
    hits.dedup_by(|a, b| same_declaration(a, b));
    hits
}

impl AnchorRecovery {
    fn render(&self, out: &mut String) {
        if !self.elsewhere_exact.is_empty() {
            out.push_str("# exact matches elsewhere:\n");
            for row in &self.elsewhere_exact {
                let _ = writeln!(
                    out,
                    "# {}:{} ({}) {}",
                    row.file,
                    row.line_start,
                    row.visibility,
                    row.recipe.as_deref().unwrap_or("(unbindable)")
                );
            }
        }
        if !self.nearby_names.is_empty() {
            let _ = writeln!(out, "# nearby names: {}", self.nearby_names.join(", "));
        }
    }

    fn find(
        index: &SymbolIndex,
        file: &str,
        name: &str,
        bindings: &SymbolBindings,
        include_internal: bool,
    ) -> AnchorRecovery {
        let elsewhere_exact = exact_matches(index, name)
            .into_iter()
            .filter(|s| s.file.as_str() != file)
            .take(5)
            .map(|s| AnchorDeclRow::from_span(index, s, bindings, true))
            .collect();
        let leaf = name.rsplit([':', '.']).next().expect("symbol name");
        let nearby = rank_recipes(
            leaf,
            file_spans(index, file)
                .iter()
                .filter(|s| {
                    s.as_decl().is_some()
                        && s.name != leaf
                        && (include_internal || !s.is_restricted())
                })
                .map(|s| (s.name.as_str(), &s.qualified)),
            |qualified| Some((false, qualified.clone())),
        );
        AnchorRecovery {
            elsewhere_exact,
            nearby_names: nearby,
        }
    }
}

pub(crate) struct Target<'a> {
    spec: &'a str,
    non_ast: Option<String>,
    status: AnchorTargetStatus,
    decls: Vec<&'a SymbolSpan>,
    miss: Option<(String, &'a str)>,
}

// A hash can be part of a filename or a private method. Prefer an
// existing file boundary over a path-like prefix on a scoped miss.
fn target_file_prefix<'a>(files: &ael_ast::RepoFiles, spec: &'a str) -> Option<&'a str> {
    let mut prefixes = spec
        .rmatch_indices('#')
        .map(|(i, _)| &spec[..i])
        .filter(|p| !p.is_empty() && !p.contains("::"));
    prefixes
        .clone()
        .find(|p| files.contains(p))
        .or_else(|| prefixes.clone().find(|p| p.contains(['/', '.'])))
        .or_else(|| prefixes.next_back())
}

impl<'a> Target<'a> {
    pub(crate) fn resolve(
        index: &'a SymbolIndex,
        files: &ael_ast::RepoFiles,
        spec: &'a str,
    ) -> Self {
        use AnchorTargetStatus::{Ambiguous, InvalidTarget, NotFound, Resolved};
        let invalid = Self {
            spec,
            status: InvalidTarget,
            non_ast: None,
            decls: Vec::new(),
            miss: None,
        };
        if spec.trim().is_empty() {
            return invalid;
        }
        let (file, name) = if files.contains(spec) {
            (Some(spec), None)
        } else if let Some(file) = target_file_prefix(files, spec) {
            let name = &spec[file.len() + 1..];
            if name.trim().is_empty() {
                return invalid;
            }
            (Some(file), Some(name))
        } else if spec.contains(['/', '\\']) {
            (Some(spec), None)
        } else {
            (None, Some(spec))
        };
        let Ok(file) = file.map(ael_ast::RepoPath::parse_normalized).transpose() else {
            return invalid;
        };
        if let Some(path) = &file
            && name.is_none()
            && files.contains(path.as_str())
            && ael_langs::builtins()
                .language_for_path(Path::new(path.as_str()))
                .is_none()
        {
            return Self {
                status: Resolved,
                non_ast: Some(path.to_string()),
                ..invalid
            };
        }
        let decls = match (&file, name) {
            (Some(path), name) => {
                let production = index.contains_file(path.as_str());
                let mut hits: Vec<_> = file_spans(index, path.as_str())
                    .iter()
                    .filter(|s| s.as_decl().is_some())
                    .filter(|s| match name {
                        Some(n) => is_exact(s, n),
                        None => !production || !s.is_test(),
                    })
                    .collect();
                rank_declarations(&mut hits, name);
                hits
            }
            (None, Some(name)) => exact_matches(index, name),
            (None, None) => unreachable!(),
        };
        let status = match decls.len() {
            0 => NotFound,
            1 => Resolved,
            _ if name.is_none() => Resolved,
            _ => Ambiguous,
        };
        let miss = if status == NotFound {
            file.zip(name).map(|(f, n)| (f.to_string(), n))
        } else {
            None
        };
        Self {
            spec,
            non_ast: None,
            status,
            decls,
            miss,
        }
    }

    pub(crate) fn sources<'s>(
        &'s self,
        index: &'s SymbolIndex,
    ) -> impl Iterator<Item = &'a str> + 's {
        self.decls
            .iter()
            .filter(|s| !s.is_test() && index.contains_file(s.file.as_str()))
            .map(|s| s.file.as_str())
    }
}

pub(crate) fn batch_report(
    index: &SymbolIndex,
    opts: &AnchorScanOptions,
    queries: &[Target<'_>],
    links: &AnchorTestLinks,
    bound: Option<&BoundWorkspace<'_>>,
    pin: Option<&Pinfile>,
    fidelity: IndexFidelity,
) -> AnchorScanReport {
    let bindings = &SymbolBindings::build(bound, pin);
    let mut page = Window::new(opts);
    let mut evidence = BTreeMap::new();
    let mut files = BTreeSet::new();
    let mut results = Vec::new();
    let mut counts = Vec::new();
    for query in queries {
        files.extend(query.non_ast.as_deref());
        files.extend(query.decls.iter().map(|s| s.file.as_str()));
        let sources: BTreeSet<_> = query.sources(index).collect();
        let tests = evidence.entry(sources).or_insert_with_key(|sources| {
            std::rc::Rc::new(linked_verifiers(index, links, sources, &[], opts, true))
        });
        // Each miss or whole-file recipe consumes one slot.
        let standalone = query.decls.is_empty() && !page.take(&[()]).is_empty();
        let decls = page.take(&query.decls);
        results.push((query, standalone, decls, tests.clone()));
        counts.push(tests.len());
    }
    let mut targets = Vec::new();
    for ((query, standalone, decls, tests), range) in
        results.into_iter().zip(page.batch_verifiers(&counts))
    {
        let verifiers_remaining = tests.len() - range.end;
        let visible = &tests[range];
        if !standalone && decls.is_empty() && visible.is_empty() {
            continue;
        }
        targets.push(AnchorTargetResult {
            target: query.spec.to_owned(),
            status: query.status,
            file_recipe: query.non_ast.as_deref().map(file_recipe),
            declarations: decls
                .iter()
                .map(|s| AnchorDeclRow::from_span(index, s, bindings, false))
                .collect(),
            verifiers: visible.iter().map(|v| v.row(index, bindings)).collect(),
            verifiers_remaining,
            recovery: query
                .miss
                .as_ref()
                .map(|(file, name)| AnchorRecovery::find(index, file, name, bindings, true)),
            error: match query.status {
                AnchorTargetStatus::InvalidTarget => {
                    Some("expected a repository file, file#symbol or symbol".to_owned())
                }
                AnchorTargetStatus::NotFound => Some("no indexed declaration found".to_owned()),
                _ => None,
            },
        });
    }
    AnchorScanReport {
        offset: opts.offset.min(page.total),
        total: page.total,
        next_command: page.continuation(opts),
        targets,
        files_scanned: files.len(),
        scope: "batch".to_owned(),
        fidelity: Some(fidelity),
        ..AnchorScanReport::default()
    }
}

pub(crate) struct AnchorSelection<'a> {
    index: &'a SymbolIndex,
    opts: &'a AnchorScanOptions,
    scope: &'a [String],
    single_file: bool,
    decls: Vec<&'a SymbolSpan>,
    labels: Vec<&'a ael_ast::LabelSpan>,
    non_ast: Vec<&'a String>,
    suites: BTreeSet<&'a str>,
    hidden_internal_declarations: usize,
    pub sources: BTreeSet<&'a str>,
    linked: bool,
}

impl<'a> AnchorSelection<'a> {
    pub(crate) fn new(
        index: &'a SymbolIndex,
        scope: &'a [String],
        single_file: bool,
        opts: &'a AnchorScanOptions,
    ) -> Self {
        // Exact postings narrow declaration work. Ownership and verifier deduplication
        // still describe the entire requested scope.
        let hits = opts
            .match_name
            .as_deref()
            .filter(|_| opts.exact && !single_file)
            .map(|name| {
                exact_matches(index, name)
                    .into_iter()
                    .map(|s| s.file.as_str())
                    .chain(
                        index
                            .resolve_label(&BTreeSet::new(), name)
                            .into_iter()
                            .map(|l| l.file.as_str()),
                    )
                    .collect::<BTreeSet<_>>()
            });
        let target_files = scope
            .iter()
            .filter(|file| hits.as_ref().is_none_or(|h| h.contains(file.as_str())));
        let mut decls = Vec::new();
        let mut hidden_internal_declarations = 0;
        let mut labels = Vec::new();
        let mut non_ast = Vec::new();
        let mut suites = BTreeSet::new();
        let name = opts.name();
        let mut selected = BTreeSet::new();
        let mut inline_matches = BTreeSet::new();

        for file in target_files.clone() {
            if ael_langs::builtins()
                .language_for_path(Path::new(file))
                .is_none()
            {
                non_ast.push(file);
                continue;
            }
            let prod = index.contains_file(file);
            let spans = file_spans(index, file);
            if name.is_none()
                && index.role(file) == Some(ael_ast::Role::Test)
                && !spans.iter().any(|s| s.as_decl().is_some() && s.is_test())
            {
                suites.insert(file.as_str());
            }
            for span in spans
                .iter()
                .filter(|s| s.as_decl().is_some() && opts.matches(s))
            {
                if prod && span.is_test() {
                    if opts.exact {
                        decls.push(span);
                    } else if name.is_some() {
                        inline_matches.insert(file.as_str());
                    }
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
        if !linked {
            selected.extend(inline_matches);
        }
        if name.is_none() || (!opts.exact && !linked && scope.len() == 1) {
            selected.extend(
                target_files
                    .filter(|f| index.contains_file(f))
                    .map(String::as_str),
            );
        }
        Self {
            index,
            opts,
            scope,
            single_file,
            decls,
            labels,
            non_ast,
            suites,
            hidden_internal_declarations,
            sources: selected,
            linked,
        }
    }

    pub(crate) fn report(
        mut self,
        scope_label: String,
        bound: Option<&BoundWorkspace<'_>>,
        pin: Option<&Pinfile>,
        test_links_by_file: &'a AnchorTestLinks,
        fidelity: IndexFidelity,
    ) -> AnchorScanReport {
        let index = self.index;
        let opts = self.opts;
        let mut owners = BTreeSet::new();
        let mut unbound_symbols = BTreeSet::new();
        if let Some(bound) = bound {
            for file in self.scope {
                if !self.single_file
                    || index.contains_file(file)
                    || index.verification_files().any(|f| f == file)
                {
                    owners.extend(
                        bound
                            .file_components(file)
                            .into_iter()
                            .map(ToString::to_string),
                    );
                }
                if self.single_file && index.contains_file(file) {
                    unbound_symbols.extend(crate::contract::unbound_symbols(bound, file));
                }
            }
        }
        let name = opts.name();
        let mut verifiers = linked_verifiers(
            index,
            test_links_by_file,
            &self.sources,
            self.scope,
            opts,
            self.linked,
        );
        verifiers.retain(|v| {
            if v.span.is_none() && index.role(v.file) == Some(ael_ast::Role::Test) {
                self.suites.insert(v.file);
                false
            } else {
                true
            }
        });
        rank_declarations(&mut self.decls, name);
        self.labels
            .sort_by_key(|l| (l.file.as_str(), l.line, &l.tag));
        let suites: Vec<_> = self.suites.into_iter().collect();
        let bound_symbols = SymbolBindings::build(bound, pin);
        let recovery = match (name, self.scope) {
            (Some(n), [file])
                if self.decls.is_empty()
                    && self.hidden_internal_declarations == 0
                    && verifiers.is_empty()
                    && self.labels.is_empty()
                    && opts.path.is_some()
                    && scope_label == *file =>
            {
                Some(AnchorRecovery::find(
                    index,
                    file,
                    n,
                    &bound_symbols,
                    opts.internal || opts.exact,
                ))
            }
            _ => None,
        };
        let mut page = Window::new(opts);
        let non_ast_recipes = page
            .take(&self.non_ast)
            .iter()
            .map(|f| file_recipe(f))
            .collect();
        let declarations = PagedSection {
            total: self.decls.len(),
            offset: page.skip.min(self.decls.len()),
            limit: opts.limit,
            items: page
                .take(&self.decls)
                .iter()
                .map(|s| AnchorDeclRow::from_span(index, s, &bound_symbols, false))
                .collect(),
            next_command: None,
        };
        let labels_total = self.labels.len();
        let bound_labels = label_bound_by_map(bound, pin);
        let labels = page
            .take(&self.labels)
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
        let (visible, verifiers_remaining) = page.verifiers(&verifiers, self.linked);
        let test_candidates = AnchorTestCandidates {
        verifiers_total: verifiers.len(),
        verifiers_remaining,
        verifiers: visible.iter().map(|v| v.row(index, &bound_symbols)).collect(),
        macro_suites_total: suites.len(),
        macro_suites: page.take(&suites).iter().map(|file| MacroTestSuiteRow {
            file: (*file).to_owned(),
            note: "0 indexed test entries (macro-generated or unindexed suite); bind in `verifiers` with `impl.file` (never `@ael-label` in test-role files)".to_owned(),
            recipe: suite_recipe(file),
        }).collect(),
    };
        AnchorScanReport {
            targets: Vec::new(),
            offset: opts.offset.min(page.total),
            total: page.total,
            next_command: page.continuation(opts),
            scope: scope_label,
            files_scanned: self.scope.len(),
            owners: owners.into_iter().collect(),
            unbound_symbols: unbound_symbols.into_iter().collect(),
            non_ast_recipes,
            declarations,
            hidden_internal_declarations: self.hidden_internal_declarations,
            recovery,
            labels,
            labels_total,
            test_candidates,
            fidelity: Some(fidelity),
        }
    }
}

fn linked_verifiers<'a>(
    index: &'a SymbolIndex,
    test_links_by_file: &'a AnchorTestLinks,
    sources: &BTreeSet<&'a str>,
    target_files: &[String],
    opts: &AnchorScanOptions,
    linked: bool,
) -> Vec<Verifier<'a>> {
    let mut verifiers = Vec::new();
    let mut linked_files = BTreeMap::new();
    let name = opts.name();
    // Links are file-level evidence. A matched production declaration selects
    // the file's tests regardless of their names. With no production hit a
    // scoped query can still look up a test by its own name.
    for &file in sources {
        if index.contains_file(file) {
            verifiers.extend(
                index
                    .file(file)
                    .iter()
                    .filter(|s| s.is_test() && s.as_decl().is_some())
                    .filter(|s| {
                        if opts.exact {
                            !opts.matches(s)
                        } else {
                            linked || opts.matches(s)
                        }
                    })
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
                verifiers.push(Verifier {
                    link_kind,
                    file,
                    span: None,
                });
            }
        }
        verifiers.extend(
            spans
                .into_iter()
                .filter(|s| linked || opts.matches(s))
                .filter(|s| {
                    target_files
                        .binary_search_by(|f| f.as_str().cmp(file))
                        .is_err()
                        || !opts.matches(s)
                })
                .map(|span| Verifier {
                    link_kind,
                    file,
                    span: Some(span),
                }),
        );
    }
    verifiers.sort_by_key(|v| {
        (
            v.link_kind,
            !v.span.is_some_and(SymbolSpan::is_test_entry),
            v.file,
            v.span.map(|s| s.bytes.start),
        )
    });
    verifiers
}

impl AnchorScanReport {
    fn render_banner(&self, out: &mut String) {
        if let Some(banner) = self
            .fidelity
            .as_ref()
            .and_then(IndexFidelity::warning_banner)
        {
            let _ = writeln!(out, "{banner}");
        }
    }

    fn past_end(&self) -> bool {
        self.total > 0 && self.offset == self.total
    }

    fn render_targets(&self, out: &mut String, compact: bool) {
        for result in &self.targets {
            let _ = writeln!(out, "# {} ({})", result.target, result.status);
            if let Some(error) = &result.error {
                let _ = writeln!(out, "# {error}");
            }
            if let Some(recipe) = &result.file_recipe {
                let _ = writeln!(out, "{recipe}");
            }
            for row in &result.declarations {
                if compact {
                    write_recipe(out, row.recipe.as_deref(), &row.qualified);
                } else {
                    let _ = writeln!(
                        out,
                        "{}  # {}:{} {} ({})",
                        row.recipe.as_deref().unwrap_or("(unbindable)"),
                        row.file,
                        row.line_start,
                        row.qualified,
                        row.visibility
                    );
                }
            }
            for row in &result.verifiers {
                if compact {
                    write_recipe(out, row.recipe.as_deref(), &row.qualified);
                } else {
                    let _ = writeln!(
                        out,
                        "{}  # {}",
                        row.recipe.as_deref().unwrap_or("(ambiguous)"),
                        row.link_kind.title()
                    );
                }
            }
            if result.verifiers_remaining > 0 {
                let _ = writeln!(out, "# +{} more verifiers", result.verifiers_remaining);
            }
            if let Some(recovery) = &result.recovery {
                recovery.render(out);
            }
        }
    }

    /// Render each visible recipe on its own line. Keep misses distinct from
    /// paste-ready results and preserve the projection on the next page.
    #[must_use]
    pub fn render_compact(&self) -> String {
        let mut out = String::new();
        self.render_banner(&mut out);
        if self.past_end() {
            out.push_str("# No more anchor results.\n");
        } else if self.hidden_internal_declarations > 0 {
            let _ = writeln!(
                out,
                "# {} hidden, use `--internal` to include them.",
                self.hidden_internal_declarations
            );
        } else if self.total == 0 {
            out.push_str("# no matching indexed declaration\n");
        }
        if let Some(recovery) = &self.recovery {
            recovery.render(&mut out);
        }
        for recipe in &self.non_ast_recipes {
            let _ = writeln!(out, "{recipe}");
        }
        for row in &self.declarations.items {
            write_recipe(&mut out, row.recipe.as_deref(), &row.qualified);
        }
        for label in &self.labels {
            let _ = writeln!(out, "{}", label.recipe);
        }
        for verifier in &self.test_candidates.verifiers {
            write_recipe(&mut out, verifier.recipe.as_deref(), &verifier.qualified);
        }
        for suite in &self.test_candidates.macro_suites {
            let _ = writeln!(out, "{}", suite.recipe);
        }
        self.render_targets(&mut out, true);
        if let Some(next) = &self.next_command {
            let _ = writeln!(out, "# Next page: `{next} --compact`");
        }
        out
    }
}

fn write_recipe(out: &mut String, recipe: Option<&str>, name: &str) {
    if let Some(recipe) = recipe {
        let _ = writeln!(out, "{recipe}");
    } else {
        let _ = writeln!(out, "# unbindable: {name}");
    }
}

/// Render a structured [`AnchorScanReport`] as Markdown.
#[must_use]
pub fn render_anchor_scan_markdown(report: &AnchorScanReport) -> String {
    let mut out = String::new();
    report.render_banner(&mut out);
    if report.past_end() {
        out.push_str("# No more anchor results.\n");
        return out;
    }
    if !report.targets.is_empty() {
        report.render_targets(&mut out, false);
        if let Some(next) = &report.next_command {
            let _ = writeln!(out, "\nNext page: `{next}`");
        }
        return out;
    }
    let owner = if report.owners.is_empty() {
        "unavailable".to_owned()
    } else {
        report.owners.join(", ")
    };
    let decls = &report.declarations;
    let (first, last) = if decls.items.is_empty() {
        (0, 0)
    } else {
        (decls.offset + 1, decls.offset + decls.items.len())
    };
    let _ = writeln!(
        out,
        "Scope: {} ({} file{} scanned, showing {first}-{last} of {} declarations)",
        report.scope,
        report.files_scanned,
        if report.files_scanned == 1 { "" } else { "s" },
        decls.total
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
        if report.declarations.total == 0
            && report.hidden_internal_declarations == 0
            && report.non_ast_recipes.is_empty()
        {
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
        recovery.render(&mut out);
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

pub(crate) fn suite_recipe(file: &str) -> String {
    format!(
        "impl.file({}, purpose = \"<name the assertion>\")",
        quoted(file)
    )
}

pub(crate) fn file_recipe(path: &str) -> String {
    format!("impl.file({})", quoted(path))
}

fn quoted(value: &str) -> Value {
    Value::String(value.to_owned())
}
