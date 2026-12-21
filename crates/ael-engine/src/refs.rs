//! Import-level reference and re-export resolver (`ael scan --refs`).
//!
//! Operates strictly on AEL's deterministic import and re-export resolvers without fabricating
//! an LSP call graph. Surfaces resolution precision, first forwarding hops, and honest
//! language-level blind spots on every query — including empty results.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use ael_ast::resolve::ResolutionIssue;
use ael_ast::{
    AnchorTarget, IgnoreFilter, ImportMention, ImportRoute, Role, SymbolIndex, SymbolSpan,
    TypeOnlyOrigin, normalize_repo_path,
};
use ael_model::ImportPrecisionKind;
use ael_model::views::ObservedImportersSummaryDto;
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;
use crate::error::{EngineError, EngineResult};
use crate::features::language_capabilities;
use crate::fidelity::ResolutionIssueCounts;
use crate::scan::DEFAULT_SCAN_LIMIT;
use crate::shell::quote;
use crate::vet::PagedSection;

/// Traversal direction for `ael scan --refs`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    strum::Display,
    strum::AsRefStr,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum RefsDirection {
    #[default]
    In,
    Out,
    Both,
}

/// Options controlling `Engine::scan_refs_report`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefsScanOptions {
    pub target: String,
    #[serde(default)]
    pub direction: RefsDirection,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_refs_limit")]
    pub limit: usize,
}

const fn default_refs_limit() -> usize {
    DEFAULT_SCAN_LIMIT
}

/// Kind of queried target in `ael scan --refs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefTargetKind {
    File,
    Symbol,
}

/// Resolved target metadata for `ael scan --refs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RefTargetInfo {
    pub kind: RefTargetKind,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_start: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_end: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_precision: Option<ImportPrecisionKind>,
}

/// Architectural route kind preserved independently of symbol/file precision.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RefRouteKind {
    Direct,
    Reexport,
    TransitiveInclude,
}

impl From<ImportRoute> for RefRouteKind {
    fn from(route: ImportRoute) -> Self {
        match route {
            ImportRoute::Direct => Self::Direct,
            ImportRoute::Reexport => Self::Reexport,
            ImportRoute::TransitiveInclude => Self::TransitiveInclude,
        }
    }
}

/// Precision at which an import site matched the queried target.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum RefPrecision {
    Symbol,
    FileFallback,
    DirectInclude,
    TransitiveInclude,
    SameFile,
}

/// First forwarding hop traversed by a re-export or transitive include.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct RefFirstHop {
    pub file: String,
    pub line: usize,
}

/// One incoming or outgoing import site returned by `ael scan --refs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RefSiteRow {
    pub file: String,
    pub line: usize,
    pub is_test: bool,
    #[serde(default)]
    pub is_ignored_test: bool,
    pub imported_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_hop: Option<RefFirstHop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_only: Option<bool>,
    pub route_kind: RefRouteKind,
    pub precision: RefPrecision,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
    /// True on outgoing symbol queries when imports are attributed to the enclosing file rather
    /// than individual function bodies.
    #[serde(default)]
    pub file_scoped: bool,
}

/// Mandatory honesty and resolution-uncertainty block attached to every `ael scan --refs` report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RefsHonesty {
    pub scope_note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_language_precision: Option<ImportPrecisionKind>,
    #[serde(default)]
    pub known_limits: Vec<String>,
    pub resolution_counts: ResolutionIssueCounts,
    pub unsupported_language: bool,
}

/// Structured, paginated report returned by `ael scan --refs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RefsScanReport {
    pub target: RefTargetInfo,
    pub direction: RefsDirection,
    pub incoming_production: PagedSection<RefSiteRow>,
    pub incoming_tests: PagedSection<RefSiteRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same_file_tests: Vec<RefSiteRow>,
    pub outgoing: PagedSection<RefSiteRow>,
    pub honesty: RefsHonesty,
}

enum ResolvedTarget<'a> {
    File(String),
    Symbol(&'a SymbolSpan),
}

fn resolve_target<'a>(index: &'a SymbolIndex, raw: &str) -> EngineResult<ResolvedTarget<'a>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::InvalidInput(
            "expected a file path or symbol target for `--refs`".to_owned(),
        ));
    }

    // Exact file path takes precedence over `#` splitting in case a path exists directly.
    let norm = normalize_repo_path(trimmed);
    if index.contains_file(norm.as_ref())
        || index
            .role(norm.as_ref())
            .is_some_and(|r| r != Role::Irrelevant)
    {
        return Ok(ResolvedTarget::File(norm.into_owned()));
    }

    let matches: Vec<&SymbolSpan> = match AnchorTarget::parse(trimmed) {
        AnchorTarget::FileScoped { file, name } => {
            let norm_file = normalize_repo_path(file);
            let mut found = index.resolve_scoped_in(&BTreeSet::new(), Some(&norm_file), name);
            if found.is_empty() {
                found = index.resolve_verification_target_in(Some(&norm_file), name);
            }
            found
        }
        AnchorTarget::Unscoped(sym) => {
            let mut found: Vec<&SymbolSpan> = index.resolve(sym).collect();
            if found.is_empty() {
                found = index.resolve_verification_target_in(None, sym);
            }
            found
        }
    };

    // Deduplicate identical spans (e.g. a symbol appearing in both prod and verification views).
    let mut seen = BTreeSet::new();
    let mut unique: Vec<&SymbolSpan> = Vec::new();
    for span in matches {
        if seen.insert((
            span.file.as_str().to_owned(),
            span.bytes.start,
            span.bytes.end,
        )) {
            unique.push(span);
        }
    }

    match unique.as_slice() {
        [] => Err(EngineError::InvalidInput(format!(
            "target not found in indexed files: `{trimmed}`"
        ))),
        [single] => Ok(ResolvedTarget::Symbol(single)),
        many => {
            let mut candidates: Vec<String> = many
                .iter()
                .map(|s| format!("{}#{}", s.file, s.qualified))
                .collect();
            candidates.sort();
            candidates.dedup();
            Err(EngineError::InvalidInput(format!(
                "ambiguous target `{trimmed}`; qualify as one of:\n  - {}",
                candidates.join("\n  - ")
            )))
        }
    }
}

fn owners_for_file(bound: Option<&BoundWorkspace<'_>>, file: &str) -> Vec<String> {
    let Some(bound) = bound else {
        return Vec::new();
    };
    bound
        .file_components(file)
        .into_iter()
        .map(ToString::to_string)
        .collect()
}

fn owners_for_span(bound: Option<&BoundWorkspace<'_>>, span: &SymbolSpan) -> Vec<String> {
    let Some(bound) = bound else {
        return Vec::new();
    };
    let mut owners: Vec<String> = bound
        .symbol_owners(span)
        .into_iter()
        .map(ToString::to_string)
        .collect();
    if owners.is_empty() {
        owners = owners_for_file(Some(bound), span.file.as_str());
    }
    owners
}

fn import_selects_symbols(imp: &SymbolSpan, resolution: &ael_ast::ImportResolution) -> bool {
    if resolution.names.values().any(|names| !names.is_empty()) {
        return true;
    }
    imp.import_ref()
        .is_some_and(|import| !import.named_symbols.is_empty())
}

fn record_issues(
    counts: &mut ResolutionIssueCounts,
    issues: &[ResolutionIssue],
    resolution: &ael_ast::ImportResolution,
    imp: &SymbolSpan,
) {
    if issues.is_empty() {
        if !resolution.files.is_empty() {
            if import_selects_symbols(imp, resolution) {
                counts.resolved_symbol += 1;
            } else {
                counts.resolved_file += 1;
            }
        }
        return;
    }
    for issue in issues {
        match issue {
            ResolutionIssue::Truncated => counts.truncated += 1,
            ResolutionIssue::Ambiguous { .. } => counts.ambiguous += 1,
            ResolutionIssue::ClaimedLocalMiss { .. } | ResolutionIssue::Unresolved { .. } => {
                counts.unresolved_internal += 1
            }
            ResolutionIssue::Unsupported => counts.unsupported += 1,
        }
    }
}

fn file_precision(
    imp: &SymbolSpan,
    resolution: &ael_ast::ImportResolution,
    route: ImportRoute,
    has_transitive_includes: bool,
) -> RefPrecision {
    match route {
        ImportRoute::TransitiveInclude => RefPrecision::TransitiveInclude,
        _ if has_transitive_includes => RefPrecision::DirectInclude,
        _ if import_selects_symbols(imp, resolution) => RefPrecision::Symbol,
        _ => RefPrecision::FileFallback,
    }
}

fn type_only_flag(index: &SymbolIndex, imp: &SymbolSpan) -> Option<bool> {
    match index.import_type_only_origin(imp) {
        TypeOnlyOrigin::ExplicitTypeDeclaration | TypeOnlyOrigin::ProvenTypingGuard => Some(true),
        TypeOnlyOrigin::Ordinary => None,
    }
}

fn alias_for_import(imp: &SymbolSpan, imported_name: &str) -> Option<String> {
    let local = imp.import_binding()?.local_name.as_deref()?;
    let base = imported_name
        .rsplit([':', '.', '/'])
        .next()
        .unwrap_or(imported_name);
    (local != "*" && local != base && local != imported_name).then(|| local.to_owned())
}

fn match_symbol_precision(
    imp: &SymbolSpan,
    resolution: &ael_ast::ImportResolution,
    target_file: &str,
    decl: &SymbolSpan,
    supports_symbol_imports: bool,
    has_transitive_includes: bool,
    route: ImportRoute,
) -> Option<RefPrecision> {
    if route == ImportRoute::TransitiveInclude {
        return Some(RefPrecision::TransitiveInclude);
    }
    if !supports_symbol_imports {
        return Some(if has_transitive_includes {
            RefPrecision::DirectInclude
        } else {
            RefPrecision::FileFallback
        });
    }
    let names = resolution.names.get(target_file);
    let exact = names.map_or_else(
        || imp.import_mentions(&decl.name),
        |names| ImportMention {
            matches: names.contains(&decl.qualified),
            precise: true,
        },
    );
    if exact.matches {
        return Some(if exact.precise {
            RefPrecision::Symbol
        } else {
            RefPrecision::FileFallback
        });
    }
    // For methods like `Config::reload`, a caller importing the enclosing type `Config`
    // is a file/type-level lead rather than a direct method import.
    if let Some((parent, _)) = decl.qualified.rsplit_once("::") {
        let parent_leaf = parent.rsplit("::").next().unwrap_or(parent);
        let parent_match = names.map_or_else(
            || imp.import_mentions(parent_leaf),
            |names| ImportMention {
                matches: names.contains(parent) || names.contains(parent_leaf),
                precise: false,
            },
        );
        if parent_match.matches {
            return Some(RefPrecision::FileFallback);
        }
    }
    None
}

/// Resolve a contract symbol query across production and verification spans.
///
/// Exact qualified names win over suffix matches (`::name`, `.name`, or bare name).
/// Returns deterministic, deduplicated spans for ambiguity reporting.
pub(crate) fn resolve_contract_symbol<'a>(
    index: &'a SymbolIndex,
    file: Option<&str>,
    name: &str,
) -> Vec<&'a SymbolSpan> {
    let name = name.trim();
    if name.is_empty() {
        return Vec::new();
    }
    let exact_pred =
        |span: &SymbolSpan| span.qualified == name || span.canonical_name().as_ref() == name;
    let suffix_pred = |span: &SymbolSpan| {
        let qualified = span.qualified.as_str();
        let canonical = span.canonical_name();
        let suffix = |text: &str| {
            text == name
                || text
                    .strip_suffix(name)
                    .is_some_and(|prefix| prefix.ends_with("::") || prefix.ends_with('.'))
        };
        span.name == name || suffix(qualified) || suffix(canonical.as_ref())
    };
    let mut exact: Vec<&SymbolSpan> = Vec::new();
    let mut suffix: Vec<&SymbolSpan> = Vec::new();
    let mut seen_exact: BTreeSet<(String, usize, usize)> = BTreeSet::new();
    let mut seen_suffix: BTreeSet<(String, usize, usize)> = BTreeSet::new();
    let mut visit = |span: &'a SymbolSpan| {
        if span.as_decl().is_none() {
            return;
        }
        let key = (
            span.file.as_str().to_owned(),
            span.bytes.start,
            span.bytes.end,
        );
        if exact_pred(span) {
            if seen_exact.insert(key.clone()) {
                exact.push(span);
            }
        } else if suffix_pred(span) && seen_suffix.insert(key) {
            suffix.push(span);
        }
    };
    if let Some(file) = file {
        for span in index
            .file_all_spans(file)
            .iter()
            .chain(index.file_verification_spans(file))
        {
            visit(span);
        }
    } else {
        let mut files: Vec<&str> = index.parsed_files().collect();
        files.extend(index.verification_files());
        files.sort_unstable();
        files.dedup();
        for file in files {
            for span in index
                .file_all_spans(file)
                .iter()
                .chain(index.file_verification_spans(file))
            {
                visit(span);
            }
        }
    }
    let mut matches = if !exact.is_empty() { exact } else { suffix };
    matches.sort_by(|a, b| {
        (a.file.as_str(), a.qualified.as_str(), a.start_line()).cmp(&(
            b.file.as_str(),
            b.qualified.as_str(),
            b.start_line(),
        ))
    });
    matches
}

#[derive(Clone)]
struct ImporterSite {
    source_file: String,
    line: usize,
    is_test: bool,
    imp: SymbolSpan,
    resolution: ael_ast::ImportResolution,
    route: ImportRoute,
    file_supports_symbol: bool,
    file_has_transitive_includes: bool,
}

/// Reverse import-site map built once per snapshot for bounded importer summaries.
pub(crate) struct ImporterIndex {
    sites: BTreeMap<String, Vec<ImporterSite>>,
    same_file_tests: BTreeMap<String, (usize, usize)>,
    issues: ResolutionIssueCounts,
}

impl ResolutionIssueCounts {
    fn any_issues(&self) -> bool {
        self.unresolved_internal > 0
            || self.ambiguous > 0
            || self.truncated > 0
            || self.unsupported > 0
    }
}

impl ImporterIndex {
    /// Scan every indexed import once, keyed by resolved destination file.
    #[must_use]
    pub(crate) fn build(index: &SymbolIndex) -> Self {
        let mut sites: BTreeMap<String, Vec<ImporterSite>> = BTreeMap::new();
        let mut same_file_tests: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut issues = ResolutionIssueCounts::default();
        let mut prod_files: Vec<&str> = index.parsed_files().collect();
        prod_files.sort_unstable();
        for file in &prod_files {
            let file_meta = index
                .language_for_file(file)
                .map(|id| ael_langs::builtins().meta_expect(id));
            let file_supports_symbol =
                file_meta.is_some_and(|m| m.capabilities.symbol_level_imports);
            let file_has_transitive_includes =
                file_meta.is_some_and(|m| m.capabilities.has_transitive_includes);
            let prod_imps: Vec<&SymbolSpan> = index.file_imports(file).collect();
            let inline_test_imps: Vec<&SymbolSpan> = index.file_inline_test_imports(file).collect();
            for (imps, is_test_import) in [(prod_imps, false), (inline_test_imps, true)] {
                for imp in imps {
                    let outcome = index.resolve_import_for_scan_outcome(imp);
                    record_issues(&mut issues, &outcome.issues, &outcome.resolution, imp);
                    let resolution = outcome.resolution.clone();
                    for (dest, route) in resolution.reachable_files(imp) {
                        sites
                            .entry(normalize_repo_path(&dest.file).into_owned())
                            .or_default()
                            .push(ImporterSite {
                                source_file: (*file).to_owned(),
                                line: imp.start_line(),
                                is_test: is_test_import,
                                imp: imp.clone(),
                                resolution: resolution.clone(),
                                route,
                                file_supports_symbol,
                                file_has_transitive_includes,
                            });
                    }
                }
            }
            let inline_entries = index.file_test_entries(file);
            if let Some(first_test) = inline_entries.first() {
                same_file_tests.insert(
                    (*file).to_owned(),
                    (inline_entries.len(), first_test.start_line()),
                );
            }
        }
        let test_files: BTreeSet<&str> = index
            .verification_files()
            .chain(index.test_role_files())
            .filter(|f| !index.contains_file(f))
            .collect();
        for test_file in test_files {
            let file_meta = index
                .language_for_file(test_file)
                .map(|id| ael_langs::builtins().meta_expect(id));
            let file_supports_symbol =
                file_meta.is_some_and(|m| m.capabilities.symbol_level_imports);
            let file_has_transitive_includes =
                file_meta.is_some_and(|m| m.capabilities.has_transitive_includes);
            for imp in index.file_verification_imports(test_file) {
                let outcome = index.resolve_import_for_scan_outcome(imp);
                record_issues(&mut issues, &outcome.issues, &outcome.resolution, imp);
                let resolution = outcome.resolution.clone();
                for (dest, route) in resolution.reachable_files(imp) {
                    sites
                        .entry(normalize_repo_path(&dest.file).into_owned())
                        .or_default()
                        .push(ImporterSite {
                            source_file: test_file.to_owned(),
                            line: imp.start_line(),
                            is_test: true,
                            imp: imp.clone(),
                            resolution: resolution.clone(),
                            route,
                            file_supports_symbol,
                            file_has_transitive_includes,
                        });
                }
            }
        }
        Self {
            sites,
            same_file_tests,
            issues,
        }
    }

    /// Bounded summary of import-level consumers for one symbol or file.
    #[must_use]
    pub(crate) fn summary(
        &self,
        index: &SymbolIndex,
        target_file: &str,
        target_decl: Option<&SymbolSpan>,
    ) -> ObservedImportersSummaryDto {
        let lang_meta = index
            .language_for_file(target_file)
            .map(|id| ael_langs::builtins().meta_expect(id))
            .or_else(|| ael_langs::builtins().language_for_path(Path::new(target_file)));
        let caps = lang_meta.map(|m| language_capabilities(m.id.as_str(), m.capabilities));
        let unsupported = caps
            .as_ref()
            .is_some_and(|c| c.import_precision == ImportPrecisionKind::None);
        let known_limits = caps
            .as_ref()
            .map(|c| c.known_limits.clone())
            .unwrap_or_default();
        let limits_note = if known_limits.is_empty() {
            String::new()
        } else {
            format!(" Known limits: {}.", known_limits.join("; "))
        };
        if unsupported {
            return ObservedImportersSummaryDto {
                production_count: 0,
                test_count: 0,
                samples: Vec::new(),
                note: format!(
                    "Import resolution is unsupported for this language pack; results are empty because imports are not resolved, not because no references exist.{limits_note}"
                ),
                availability: Some("unsupported".to_owned()),
            };
        }
        let target_supports_symbol = lang_meta.is_some_and(|m| m.capabilities.symbol_level_imports);
        let mut production_count = 0usize;
        let mut test_count = 0usize;
        let mut samples = Vec::new();
        let mut seen = BTreeSet::new();
        if let Some(sites) = self.sites.get(target_file) {
            for site in sites {
                if site.source_file == target_file && !site.is_test {
                    continue;
                }
                if let Some(decl) = target_decl
                    && match_symbol_precision(
                        &site.imp,
                        &site.resolution,
                        target_file,
                        decl,
                        target_supports_symbol && site.file_supports_symbol,
                        site.file_has_transitive_includes,
                        site.route,
                    )
                    .is_none()
                {
                    continue;
                }
                let key = (site.source_file.clone(), site.line, site.is_test);
                if !seen.insert(key) {
                    continue;
                }
                if site.is_test {
                    test_count += 1;
                } else {
                    production_count += 1;
                }
                if samples.len() < 5 {
                    samples.push(format!("{}:{}", site.source_file, site.line));
                }
            }
        }
        if let Some((_count, first_line)) = self.same_file_tests.get(target_file) {
            test_count += 1;
            if samples.len() < 5 {
                samples.push(format!("{target_file}:{first_line}"));
            }
        }
        let partial = self.issues.any_issues();
        let availability = if partial {
            Some("partial".to_owned())
        } else {
            Some("available".to_owned())
        };
        let mut note = "Import-level only — does not prove runtime invocation, trait/dynamic dispatch, macros, or out-of-repo consumers.".to_owned();
        if partial {
            note.push_str(" Resolution issues were observed; counts are a lower bound.");
        }
        note.push_str(&limits_note);
        ObservedImportersSummaryDto {
            production_count,
            test_count,
            samples,
            note,
            availability,
        }
    }
}

/// Import-level consumer summary for one resolved symbol (or file when `span` is `None`).
pub(crate) fn observed_importers_summary(
    index: &SymbolIndex,
    _bound: Option<&BoundWorkspace<'_>>,
    _ignore: &IgnoreFilter,
    file: &str,
    span: Option<&SymbolSpan>,
) -> ObservedImportersSummaryDto {
    ImporterIndex::build(index).summary(index, file, span)
}

/// Build an honest import-level reference report for `opts.target`.
pub(crate) fn build_refs_report(
    index: &SymbolIndex,
    bound: Option<&BoundWorkspace<'_>>,
    ignore: &IgnoreFilter,
    opts: &RefsScanOptions,
) -> EngineResult<RefsScanReport> {
    let resolved = resolve_target(index, &opts.target)?;
    build_refs_report_resolved(index, bound, ignore, opts, resolved)
}

fn build_refs_report_resolved(
    index: &SymbolIndex,
    bound: Option<&BoundWorkspace<'_>>,
    ignore: &IgnoreFilter,
    opts: &RefsScanOptions,
    resolved: ResolvedTarget<'_>,
) -> EngineResult<RefsScanReport> {
    let (target_file, target_decl) = match resolved {
        ResolvedTarget::File(ref f) => (f.clone(), None),
        ResolvedTarget::Symbol(span) => (span.file.to_string(), Some(span)),
    };

    let lang_meta = index
        .language_for_file(&target_file)
        .map(|id| ael_langs::builtins().meta_expect(id))
        .or_else(|| ael_langs::builtins().language_for_path(Path::new(&target_file)));
    let caps = lang_meta.map(|m| language_capabilities(m.id.as_str(), m.capabilities));
    let unsupported_language = caps
        .as_ref()
        .is_some_and(|c| c.import_precision == ImportPrecisionKind::None);
    let target_supports_symbol = lang_meta.is_some_and(|m| m.capabilities.symbol_level_imports);
    let target_has_transitive = lang_meta.is_some_and(|m| m.capabilities.has_transitive_includes);

    let target_info = match target_decl {
        Some(span) => {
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
            RefTargetInfo {
                kind: RefTargetKind::Symbol,
                file: target_file.clone(),
                qualified: Some(span.qualified.clone()),
                symbol_kind: Some(format!("{:?}", span.kind()).to_ascii_lowercase()),
                line_start: Some(span.start_line()),
                line_end: Some(span.end_line()),
                visibility: Some(visibility),
                owners: owners_for_span(bound, span),
                language: lang_meta.map(|m| m.id.to_string()),
                import_precision: caps.as_ref().map(|c| c.import_precision),
            }
        }
        None => RefTargetInfo {
            kind: RefTargetKind::File,
            file: target_file.clone(),
            qualified: None,
            symbol_kind: None,
            line_start: None,
            line_end: None,
            visibility: None,
            owners: owners_for_file(bound, &target_file),
            language: lang_meta.map(|m| m.id.to_string()),
            import_precision: caps.as_ref().map(|c| c.import_precision),
        },
    };

    let mut counts = ResolutionIssueCounts::default();
    let mut counted_imports = BTreeSet::new();
    let mut incoming_prod = Vec::new();
    let mut incoming_tests = Vec::new();
    let mut same_file_tests = Vec::new();
    let mut outgoing = Vec::new();

    if matches!(opts.direction, RefsDirection::In | RefsDirection::Both) && !unsupported_language {
        let mut prod_files: Vec<&str> = index.parsed_files().collect();
        prod_files.sort_unstable();

        // Collect production imports and inline test imports from production files.
        for file in &prod_files {
            let file_meta = index
                .language_for_file(file)
                .map(|id| ael_langs::builtins().meta_expect(id));
            let file_supports_symbol =
                file_meta.is_some_and(|m| m.capabilities.symbol_level_imports);
            let file_has_transitive =
                file_meta.is_some_and(|m| m.capabilities.has_transitive_includes);
            let file_owners = owners_for_file(bound, file);

            let prod_imps: Vec<&SymbolSpan> = index.file_imports(file).collect();
            let inline_test_imps: Vec<&SymbolSpan> = index.file_inline_test_imports(file).collect();

            for (imps, is_test_import) in [(prod_imps, false), (inline_test_imps, true)] {
                for imp in imps {
                    let outcome = index.resolve_import_for_scan_outcome(imp);
                    if counted_imports.insert((
                        (*file).to_owned(),
                        imp.start_line(),
                        imp.bytes.start,
                    )) {
                        record_issues(&mut counts, &outcome.issues, &outcome.resolution, imp);
                    }
                    for (dest, route) in outcome.resolution.reachable_files(imp) {
                        if normalize_repo_path(&dest.file) != target_file {
                            continue;
                        }
                        if *file == target_file && !is_test_import {
                            continue;
                        }
                        let precision = match target_decl {
                            Some(decl) => match match_symbol_precision(
                                imp,
                                &outcome.resolution,
                                &dest.file,
                                decl,
                                target_supports_symbol && file_supports_symbol,
                                file_has_transitive,
                                route,
                            ) {
                                Some(p) => p,
                                None => continue,
                            },
                            None => {
                                file_precision(imp, &outcome.resolution, route, file_has_transitive)
                            }
                        };
                        let imported_name = imp
                            .import_ref()
                            .map(|r| r.specifier.to_string())
                            .unwrap_or_else(|| imp.name.clone());
                        let row = RefSiteRow {
                            file: (*file).to_owned(),
                            line: imp.start_line(),
                            is_test: is_test_import,
                            is_ignored_test: false,
                            local_alias: alias_for_import(imp, &imported_name),
                            imported_name,
                            first_hop: dest.via_reexport.as_ref().map(|h| RefFirstHop {
                                file: h.file.clone(),
                                line: h.line,
                            }),
                            type_only: type_only_flag(index, imp),
                            route_kind: route.into(),
                            precision,
                            owners: file_owners.clone(),
                            file_scoped: false,
                        };
                        if is_test_import {
                            incoming_tests.push(row);
                        } else {
                            incoming_prod.push(row);
                        }
                    }
                }
            }
        }

        // Same-file inline tests are a proximity hint, never mixed into incoming import rows.
        if index.contains_file(&target_file) {
            let inline_entries = index.file_test_entries(&target_file);
            if let Some(first_test) = inline_entries.first() {
                same_file_tests.push(RefSiteRow {
                    file: target_file.clone(),
                    line: first_test.start_line(),
                    is_test: true,
                    is_ignored_test: false,
                    imported_name: format!(
                        "{} inline test entry/entries (same file)",
                        inline_entries.len()
                    ),
                    local_alias: None,
                    first_hop: None,
                    type_only: None,
                    route_kind: RefRouteKind::Direct,
                    precision: RefPrecision::SameFile,
                    owners: owners_for_file(bound, &target_file),
                    file_scoped: false,
                });
            }
        }

        // Standalone test files (including ignored test-role files, labeled explicitly).
        let test_files: BTreeSet<&str> = index
            .verification_files()
            .chain(index.test_role_files())
            .filter(|f| !index.contains_file(f))
            .collect();
        for test_file in test_files {
            let is_ignored_test = ignore.is_ignored(test_file);
            let file_meta = index
                .language_for_file(test_file)
                .map(|id| ael_langs::builtins().meta_expect(id));
            let file_supports_symbol =
                file_meta.is_some_and(|m| m.capabilities.symbol_level_imports);
            let file_has_transitive =
                file_meta.is_some_and(|m| m.capabilities.has_transitive_includes);
            for imp in index.file_verification_imports(test_file) {
                let outcome = index.resolve_import_for_scan_outcome(imp);
                if counted_imports.insert((test_file.to_owned(), imp.start_line(), imp.bytes.start))
                {
                    record_issues(&mut counts, &outcome.issues, &outcome.resolution, imp);
                }
                for (dest, route) in outcome.resolution.reachable_files(imp) {
                    if normalize_repo_path(&dest.file) != target_file {
                        continue;
                    }
                    let precision = match target_decl {
                        Some(decl) => match match_symbol_precision(
                            imp,
                            &outcome.resolution,
                            &dest.file,
                            decl,
                            target_supports_symbol && file_supports_symbol,
                            file_has_transitive,
                            route,
                        ) {
                            Some(p) => p,
                            None => continue,
                        },
                        None => {
                            file_precision(imp, &outcome.resolution, route, file_has_transitive)
                        }
                    };
                    let imported_name = imp
                        .import_ref()
                        .map(|r| r.specifier.to_string())
                        .unwrap_or_else(|| imp.name.clone());
                    incoming_tests.push(RefSiteRow {
                        file: test_file.to_owned(),
                        line: imp.start_line(),
                        is_test: true,
                        is_ignored_test,
                        local_alias: alias_for_import(imp, &imported_name),
                        imported_name,
                        first_hop: dest.via_reexport.as_ref().map(|h| RefFirstHop {
                            file: h.file.clone(),
                            line: h.line,
                        }),
                        type_only: type_only_flag(index, imp),
                        route_kind: route.into(),
                        precision,
                        owners: Vec::new(),
                        file_scoped: false,
                    });
                }
            }
        }
    }

    if matches!(opts.direction, RefsDirection::Out | RefsDirection::Both) && !unsupported_language {
        let is_symbol_target = target_decl.is_some();
        let file_imps: Vec<(&SymbolSpan, bool)> = if index.contains_file(&target_file) {
            index
                .file_imports(&target_file)
                .map(|s| (s, false))
                .chain(
                    index
                        .file_inline_test_imports(&target_file)
                        .map(|s| (s, true)),
                )
                .collect()
        } else {
            index
                .file_verification_imports(&target_file)
                .iter()
                .map(|s| (s, true))
                .collect()
        };
        for (imp, is_test_import) in file_imps {
            let outcome = index.resolve_import_for_scan_outcome(imp);
            if counted_imports.insert((target_file.clone(), imp.start_line(), imp.bytes.start)) {
                record_issues(&mut counts, &outcome.issues, &outcome.resolution, imp);
            }
            let imported_name = imp
                .import_ref()
                .map(|r| r.specifier.to_string())
                .unwrap_or_else(|| imp.name.clone());
            for (dest, route) in outcome.resolution.reachable_files(imp) {
                let precision =
                    file_precision(imp, &outcome.resolution, route, target_has_transitive);
                outgoing.push(RefSiteRow {
                    file: dest.file.clone(),
                    line: imp.start_line(),
                    is_test: is_test_import,
                    is_ignored_test: false,
                    local_alias: alias_for_import(imp, &imported_name),
                    imported_name: imported_name.clone(),
                    first_hop: dest.via_reexport.as_ref().map(|h| RefFirstHop {
                        file: h.file.clone(),
                        line: h.line,
                    }),
                    type_only: type_only_flag(index, imp),
                    route_kind: route.into(),
                    precision,
                    owners: owners_for_file(bound, &dest.file),
                    file_scoped: is_symbol_target,
                });
            }
        }
    }

    let sort_rows = |rows: &mut Vec<RefSiteRow>| {
        rows.sort_by(|a, b| {
            (&a.file, a.line, &a.imported_name, a.route_kind, a.precision).cmp(&(
                &b.file,
                b.line,
                &b.imported_name,
                b.route_kind,
                b.precision,
            ))
        });
        rows.dedup();
    };
    sort_rows(&mut incoming_prod);
    sort_rows(&mut incoming_tests);
    sort_rows(&mut same_file_tests);
    sort_rows(&mut outgoing);

    let build_next = |next_offset: usize, limit: usize| {
        let mut cmd = format!("ael scan --refs {}", quote(&opts.target));
        if opts.direction != RefsDirection::In {
            let _ = write!(cmd, " --direction {}", opts.direction);
        }
        let _ = write!(cmd, " --offset {next_offset} --limit {limit}");
        cmd
    };

    let incoming_production =
        PagedSection::paginate_with_command(incoming_prod, opts.offset, opts.limit, build_next);
    let incoming_tests =
        PagedSection::paginate_with_command(incoming_tests, opts.offset, opts.limit, build_next);
    let outgoing =
        PagedSection::paginate_with_command(outgoing, opts.offset, opts.limit, build_next);

    let known_limits = caps
        .as_ref()
        .map(|c| c.known_limits.clone())
        .unwrap_or_default();
    let scope_note = if unsupported_language {
        "Import resolution is unsupported for this language pack; results are empty because imports are not resolved, not because no references exist.".to_owned()
    } else {
        "Import-level only — does not prove runtime invocation, trait/dynamic dispatch, macros, or out-of-repo consumers.".to_owned()
    };

    Ok(RefsScanReport {
        target: target_info,
        direction: opts.direction,
        incoming_production,
        incoming_tests,
        same_file_tests,
        outgoing,
        honesty: RefsHonesty {
            scope_note,
            target_language_precision: caps.map(|c| c.import_precision),
            known_limits,
            resolution_counts: counts,
            unsupported_language,
        },
    })
}

/// Render a structured [`RefsScanReport`] as concise Markdown.
#[must_use]
pub fn render_refs_markdown(report: &RefsScanReport) -> String {
    let mut out = String::new();
    match report.target.kind {
        RefTargetKind::Symbol => {
            let _ = writeln!(
                out,
                "Target: {} ({}, {}) — {}:{}-{}",
                report.target.qualified.as_deref().unwrap_or(""),
                report.target.symbol_kind.as_deref().unwrap_or("symbol"),
                report.target.visibility.as_deref().unwrap_or(""),
                report.target.file,
                report.target.line_start.unwrap_or(1),
                report.target.line_end.unwrap_or(1),
            );
        }
        RefTargetKind::File => {
            let _ = writeln!(out, "Target: {} (file)", report.target.file);
        }
    }
    if !report.target.owners.is_empty() {
        let _ = writeln!(out, "Owner: {}", report.target.owners.join(", "));
    }
    if let Some(precision) = report.target.import_precision {
        let _ = writeln!(
            out,
            "Language: {} (import precision: `{precision}`)",
            report.target.language.as_deref().unwrap_or("unknown")
        );
    }

    let write_section = |out: &mut String, title: &str, page: &PagedSection<RefSiteRow>| {
        let _ = writeln!(out, "\n{title} ({})", page.total);
        if page.items.is_empty() {
            out.push_str("- None observed.\n");
            return;
        }
        for row in &page.items {
            let mut tags = vec![format!("{:?}", row.precision).to_ascii_lowercase()];
            if row.route_kind != RefRouteKind::Direct {
                tags.push(format!("{:?}", row.route_kind).to_ascii_lowercase());
            }
            if row.type_only == Some(true) {
                tags.push("type_only".to_owned());
            }
            if row.is_ignored_test {
                tags.push("ignored_test".to_owned());
            }
            if row.file_scoped {
                tags.push("file_scoped".to_owned());
            }
            if !row.owners.is_empty() {
                tags.push(format!("owner: {}", row.owners.join(", ")));
            }
            let alias = row
                .local_alias
                .as_deref()
                .map(|a| format!(" (alias `{a}`)"))
                .unwrap_or_default();
            let hop = row
                .first_hop
                .as_ref()
                .map(|h| format!(" via {}:{}", h.file, h.line))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "- {}:{} import `{}`{alias}{hop} [{}]",
                row.file,
                row.line,
                row.imported_name,
                tags.join(", ")
            );
        }
        if let Some(next) = &page.next_command {
            let _ = writeln!(out, "\nNext page: `{next}`");
        }
    };

    if matches!(report.direction, RefsDirection::In | RefsDirection::Both) {
        write_section(
            &mut out,
            "Production importers",
            &report.incoming_production,
        );
        write_section(&mut out, "Test importers", &report.incoming_tests);
        if !report.same_file_tests.is_empty() {
            let _ = writeln!(
                out,
                "\nSame-file test proximity (not import evidence) ({})",
                report.same_file_tests.len()
            );
            for row in &report.same_file_tests {
                let _ = writeln!(
                    out,
                    "- {}:{} {} [same_file]",
                    row.file, row.line, row.imported_name
                );
            }
        }
    }
    if matches!(report.direction, RefsDirection::Out | RefsDirection::Both) {
        write_section(&mut out, "Outgoing imports", &report.outgoing);
    }

    let c = &report.honesty.resolution_counts;
    out.push_str("\nResolution honesty\n");
    let _ = writeln!(
        out,
        "- Resolved: {} symbol, {} file | Unresolved internal: {} | Ambiguous: {} | Truncated: {} | Unsupported: {}",
        c.resolved_symbol,
        c.resolved_file,
        c.unresolved_internal,
        c.ambiguous,
        c.truncated,
        c.unsupported
    );
    if !report.honesty.known_limits.is_empty() {
        let _ = writeln!(
            out,
            "- Language limits: {}",
            report.honesty.known_limits.join("; ")
        );
    }
    let _ = writeln!(out, "- Scope: {}", report.honesty.scope_note);
    out
}
