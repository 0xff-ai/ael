//! Import-level reference and re-export resolver (`ael scan --refs`).
//!
//! Operates strictly on AEL's deterministic import and re-export resolvers without fabricating
//! an LSP call graph. Surfaces resolution precision, first forwarding hops, and honest
//! language-level blind spots on every query — including empty results.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use ael_ast::{
    IgnoreFilter, ImportMention, ImportRoute, Role, SymbolDetails, SymbolIndex, SymbolKind,
    SymbolSpan, TypeOnlyOrigin, normalize_repo_path,
};
use ael_model::ImportPrecisionKind;
use ael_model::views::{ImportAvailability, ObservedImportersSummaryDto};
use serde::{Deserialize, Serialize};

use crate::Findings;
use crate::anchor_recipe::span_visibility;
use crate::bound::BoundWorkspace;
use crate::error::{EngineError, EngineResult};
use crate::features::language_capabilities;
use crate::fidelity::{ResolutionIssueCounts, import_selects_symbols};
use crate::shell::quote;
use crate::{ResolvedTarget, TargetSpec};

/// Traversal direction for `ael scan --refs`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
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
    pub canonical: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution_note: Option<String>,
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
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::Display,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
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
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::Display,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum RefPrecision {
    Symbol,
    EnclosingType,
    FileFallback,
    DirectInclude,
    TransitiveInclude,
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
    /// One-based UTF-8 byte column for a precise use, not a line-level import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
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

/// Structured report returned by `ael scan --refs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RefsScanReport {
    pub target: RefTargetInfo,
    pub direction: RefsDirection,
    pub incoming_production: Findings<RefSiteRow>,
    pub incoming_tests: Findings<RefSiteRow>,
    #[serde(default)]
    pub file_leads: Findings<RefSiteRow>,
    pub outgoing: Findings<RefSiteRow>,
    pub honesty: RefsHonesty,
}

fn owners_for<'s>(
    bound: Option<&BoundWorkspace<'_>>,
    file: &str,
    spans: impl IntoIterator<Item = &'s SymbolSpan>,
) -> Vec<String> {
    let Some(bound) = bound else {
        return Vec::new();
    };
    let mut owners = BTreeSet::new();
    for span in spans {
        if span.is_import() {
            let all = bound.file_components(file);
            if all.len() > 1 {
                owners.extend(
                    bound
                        .attribute_mixed_import(file, span, &all, &mut Default::default())
                        .0,
                );
            } else {
                owners.extend(all);
            }
        } else {
            owners.extend(bound.symbol_owners(span));
        }
    }
    if owners.is_empty() {
        owners = bound.file_components(file);
    }
    owners.into_iter().map(ToString::to_string).collect()
}

fn lang_meta_for_file(index: &SymbolIndex, file: &str) -> Option<&'static ael_ast::LanguageMeta> {
    index
        .language_for_file(file)
        .map(|id| ael_langs::builtins().meta_expect(id))
}

fn file_import_caps(index: &SymbolIndex, file: &str) -> (bool, bool) {
    lang_meta_for_file(index, file).map_or((false, false), |m| {
        (
            m.capabilities.symbol_level_imports(),
            m.capabilities.has_transitive_includes(),
        )
    })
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
    matches!(
        index.import_type_only_origin(imp),
        TypeOnlyOrigin::ExplicitTypeDeclaration | TypeOnlyOrigin::ProvenTypingGuard
    )
    .then_some(true)
}

fn imported_name(imp: &SymbolSpan) -> String {
    imp.import_ref()
        .map(|r| r.specifier.to_string())
        .unwrap_or_else(|| imp.name.clone())
}

fn first_hop(dest: &ael_ast::ResolvedImportTarget) -> Option<RefFirstHop> {
    dest.via_reexport.as_ref().map(|hop| RefFirstHop {
        file: hop.file.clone(),
        line: hop.line,
    })
}

fn import_outcome(
    index: &SymbolIndex,
    counts: &mut ResolutionIssueCounts,
    counted: &mut BTreeSet<(String, usize, usize)>,
    file: &str,
    imp: &SymbolSpan,
) -> ael_ast::resolve::ResolutionOutcome {
    let outcome = index.resolve_import_for_scan_outcome(imp);
    if counted.insert((file.to_owned(), imp.start_line(), imp.bytes.start)) {
        counts.record_outcome(imp, &outcome);
    }
    outcome
}

fn alias_for_import(imp: &SymbolSpan, imported_name: &str) -> Option<String> {
    let local = imp.import_binding()?.local_name.as_deref()?;
    let base = imported_name
        .rsplit([':', '.', '/'])
        .next()
        .unwrap_or(imported_name);
    (local != "*" && local != base && local != imported_name).then(|| local.to_owned())
}

pub(crate) fn import_mentions_decl(
    imp: &SymbolSpan,
    names: Option<&BTreeSet<String>>,
    decl: &SymbolSpan,
) -> ImportMention {
    names.map_or_else(
        || imp.import_mentions(&decl.name),
        |names| ImportMention {
            matches: if imp.uses_canonical_names() {
                names.contains(decl.canonical_name().as_ref())
            } else {
                names.contains(&decl.qualified)
            },
            precise: true,
        },
    )
}

/// Count production importing files and precision across `index` for each declaration in `decls`.
pub(crate) fn count_production_symbol_importers<'a>(
    index: &'a SymbolIndex,
    decls: &BTreeMap<&'a str, Vec<&'a SymbolSpan>>,
) -> BTreeMap<&'a SymbolSpan, (usize, bool)> {
    let mut importers: BTreeMap<&SymbolSpan, (BTreeSet<&str>, bool)> = BTreeMap::new();
    for file in index.parsed_files() {
        for imp in index.file_imports(file) {
            let resolution = index.resolve_import(imp);
            for target in resolution.direct_files(imp) {
                if target.file == file && !imp.uses_canonical_names() {
                    continue;
                }
                let names = resolution.names.get(&target.file);
                for &decl in decls.get(target.file.as_str()).into_iter().flatten() {
                    // Go and Python imports read package-level names: `store.Get` is
                    // not `Client::Get`.
                    let mention = import_mentions_decl(imp, names, decl);
                    if mention.matches {
                        let entry = importers
                            .entry(decl)
                            .or_insert_with(|| (BTreeSet::new(), true));
                        entry.0.insert(file);
                        entry.1 &= mention.precise;
                    }
                }
            }
        }
    }
    importers
        .into_iter()
        .map(|(k, (files, all_precise))| (k, (files.len(), all_precise)))
        .collect()
}

fn match_symbol_precision(
    imp: &SymbolSpan,
    names: Option<&BTreeSet<String>>,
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
    let by_owner = decl.kind() == SymbolKind::Method && !imp.uses_canonical_names();
    let (mention, precise) = if by_owner {
        let (parent, _) = decl.qualified.rsplit_once("::")?;
        let leaf = parent.rsplit("::").next().unwrap();
        let mention = names.map_or_else(
            || imp.import_mentions(leaf),
            |names| ImportMention {
                matches: names.contains(parent) || names.contains(leaf),
                precise: true,
            },
        );
        (mention, RefPrecision::EnclosingType)
    } else {
        (import_mentions_decl(imp, names, decl), RefPrecision::Symbol)
    };
    mention.matches.then_some(if mention.precise {
        precise
    } else {
        RefPrecision::FileFallback
    })
}

/// Production files include inline tests. Standalone tests may also be ignored by the workspace.
fn import_sources(index: &SymbolIndex) -> impl Iterator<Item = (&str, bool, &[SymbolSpan])> {
    let tests: BTreeSet<_> = index
        .verification_files()
        .chain(index.test_role_files())
        .filter(|file| !index.contains_file(file))
        .collect();
    index
        .parsed_files()
        .map(|file| (file, false, index.file(file)))
        .chain(
            tests
                .into_iter()
                .map(|file| (file, true, index.file_verification_imports(file))),
        )
}

struct TargetLangInfo {
    meta: Option<&'static ael_ast::LanguageMeta>,
    import_precision: Option<ImportPrecisionKind>,
    known_limits: Vec<String>,
    unsupported: bool,
    supports_symbol: bool,
    has_transitive: bool,
}

impl TargetLangInfo {
    fn for_file(index: &SymbolIndex, file: &str) -> Self {
        let meta = lang_meta_for_file(index, file)
            .or_else(|| ael_langs::builtins().language_for_path(Path::new(file)));
        let caps = meta.map(|m| language_capabilities(m.capabilities));
        let import_precision = caps.as_ref().map(|c| c.import_precision);
        let unsupported = import_precision == Some(ImportPrecisionKind::None);
        let known_limits = caps.map(|c| c.known_limits).unwrap_or_default();
        Self {
            meta,
            import_precision,
            known_limits,
            unsupported,
            supports_symbol: meta.is_some_and(|m| m.capabilities.symbol_level_imports()),
            has_transitive: meta.is_some_and(|m| m.capabilities.has_transitive_includes()),
        }
    }

    fn scope_note(&self) -> &'static str {
        if self.unsupported {
            "Import resolution is unsupported for this language pack; results are empty because imports are not resolved, not because no references exist."
        } else {
            "Import-level only — does not prove runtime invocation, trait/dynamic dispatch, macros, or out-of-repo consumers."
        }
    }
}

struct ImporterSite<'a> {
    source_file: &'a str,
    is_test: bool,
    imp: &'a SymbolSpan,
    dest_names: Option<BTreeSet<String>>,
    route: ImportRoute,
    file_supports_symbol: bool,
    file_has_transitive_includes: bool,
}

struct ResolvedImportVisit<'a, 'r> {
    source_file: &'a str,
    standalone_test: bool,
    is_test: bool,
    imp: &'a SymbolSpan,
    file_supports_symbol: bool,
    file_has_transitive: bool,
    outcome: &'r ael_ast::resolve::ResolutionOutcome,
    dest: &'r ael_ast::ResolvedImportTarget,
    dest_file: std::borrow::Cow<'r, str>,
    route: ImportRoute,
}

fn visit_resolved_imports<'a>(
    index: &'a SymbolIndex,
    counts: &mut ResolutionIssueCounts,
    mut counted: Option<&mut BTreeSet<(String, usize, usize)>>,
    mut visit: impl FnMut(ResolvedImportVisit<'a, '_>),
) {
    for (source_file, standalone_test, spans) in import_sources(index) {
        let (file_supports_symbol, file_has_transitive) = file_import_caps(index, source_file);
        for imp in spans.iter().filter(|span| span.is_import()) {
            let is_test = standalone_test || imp.is_test();
            let outcome = match counted.as_deref_mut() {
                Some(set) => import_outcome(index, counts, set, source_file, imp),
                None => {
                    let outcome = index.resolve_import_for_scan_outcome(imp);
                    counts.record_outcome(imp, &outcome);
                    outcome
                }
            };
            for (dest, route) in outcome.resolution.reachable_files(imp) {
                let dest_file = normalize_repo_path(&dest.file);
                visit(ResolvedImportVisit {
                    source_file,
                    standalone_test,
                    is_test,
                    imp,
                    file_supports_symbol,
                    file_has_transitive,
                    outcome: &outcome,
                    dest,
                    dest_file,
                    route,
                });
            }
        }
    }
}

/// Reverse import-site map built once per multi-target batch for bounded importer summaries.
pub(crate) struct ImporterIndex<'a> {
    sites: BTreeMap<String, Vec<ImporterSite<'a>>>,
    issues: ResolutionIssueCounts,
}

impl<'a> ImporterIndex<'a> {
    /// Scan every indexed import once, retaining only lightweight destination-scoped references.
    #[must_use]
    pub(crate) fn build(index: &'a SymbolIndex) -> Self {
        let mut sites: BTreeMap<String, Vec<ImporterSite<'a>>> = BTreeMap::new();
        let mut issues = ResolutionIssueCounts::default();
        visit_resolved_imports(index, &mut issues, None, |site| {
            let dest_names = site.outcome.resolution.names.get(&site.dest.file).cloned();
            sites
                .entry(site.dest_file.into_owned())
                .or_default()
                .push(ImporterSite {
                    source_file: site.source_file,
                    is_test: site.is_test,
                    imp: site.imp,
                    dest_names,
                    route: site.route,
                    file_supports_symbol: site.file_supports_symbol,
                    file_has_transitive_includes: site.file_has_transitive,
                });
        });
        Self { sites, issues }
    }

    /// Bounded summary of import-level consumers for one symbol or file from the cached map.
    #[must_use]
    pub(crate) fn summary(
        &self,
        index: &SymbolIndex,
        target_file: &str,
        target_decl: Option<&SymbolSpan>,
    ) -> ObservedImportersSummaryDto {
        let info = TargetLangInfo::for_file(index, target_file);
        if info.unsupported {
            return unsupported_importers_summary(&info);
        }
        let mut acc = ImporterSummaryAcc::default();
        for site in self.sites.get(target_file).into_iter().flatten() {
            acc.record(
                target_file,
                target_decl,
                info.supports_symbol,
                site.source_file,
                site.is_test,
                site.imp,
                site.dest_names.as_ref(),
                site.route,
                site.file_supports_symbol,
                site.file_has_transitive_includes,
            );
        }
        acc.finish(index, target_file, &info, self.issues.any_issues())
    }
}

/// Single-target importer summary without cloning or indexing unrelated repository files.
pub(crate) fn summarize_importers_direct(
    index: &SymbolIndex,
    target_file: &str,
    target_decl: Option<&SymbolSpan>,
) -> ObservedImportersSummaryDto {
    let info = TargetLangInfo::for_file(index, target_file);
    if info.unsupported {
        return unsupported_importers_summary(&info);
    }
    let mut issues = ResolutionIssueCounts::default();
    let mut acc = ImporterSummaryAcc::default();
    visit_resolved_imports(index, &mut issues, None, |site| {
        if site.dest_file != target_file {
            return;
        }
        acc.record(
            target_file,
            target_decl,
            info.supports_symbol,
            site.source_file,
            site.is_test,
            site.imp,
            site.outcome.resolution.names.get(&site.dest.file),
            site.route,
            site.file_supports_symbol,
            site.file_has_transitive,
        );
    });
    acc.finish(index, target_file, &info, issues.any_issues())
}

fn unsupported_importers_summary(info: &TargetLangInfo) -> ObservedImportersSummaryDto {
    let mut note = info.scope_note().to_owned();
    if !info.known_limits.is_empty() {
        let _ = write!(note, " Known limits: {}.", info.known_limits.join("; "));
    }
    ObservedImportersSummaryDto {
        production_count: 0,
        test_count: 0,
        samples: Vec::new(),
        note,
        availability: Some(ImportAvailability::Unsupported),
    }
}

fn reference_column(imp: &SymbolSpan) -> Option<usize> {
    match &imp.details {
        SymbolDetails::Import(details) if imp.uses_canonical_names() => Some(details.column),
        _ => None,
    }
}

fn location(file: &str, line: usize, column: Option<usize>) -> String {
    match column {
        Some(column) => format!("{file}:{line}:{column}"),
        None => format!("{file}:{line}"),
    }
}

// Canonical uses within one file are symbol references, not file imports.
fn include_same_file(imp: &SymbolSpan, is_test: bool, is_symbol: bool) -> bool {
    if imp.uses_canonical_names() {
        is_symbol
    } else {
        is_test
    }
}

#[derive(Default)]
struct ImporterSummaryAcc {
    production_count: usize,
    test_count: usize,
    samples: Vec<String>,
    seen: BTreeSet<(String, usize, Option<usize>, bool)>,
}

impl ImporterSummaryAcc {
    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        target_file: &str,
        target_decl: Option<&SymbolSpan>,
        target_supports_symbol: bool,
        source_file: &str,
        is_test: bool,
        imp: &SymbolSpan,
        names: Option<&BTreeSet<String>>,
        route: ImportRoute,
        file_supports_symbol: bool,
        file_has_transitive_includes: bool,
    ) {
        if source_file == target_file && !include_same_file(imp, is_test, target_decl.is_some()) {
            return;
        }
        if let Some(decl) = target_decl
            && match_symbol_precision(
                imp,
                names,
                decl,
                target_supports_symbol && file_supports_symbol,
                file_has_transitive_includes,
                route,
            )
            .is_none()
        {
            return;
        }
        let line = imp.start_line();
        let column = reference_column(imp);
        if !self
            .seen
            .insert((source_file.to_owned(), line, column, is_test))
        {
            return;
        }
        if is_test {
            self.test_count += 1;
        } else {
            self.production_count += 1;
        }
        if self.samples.len() < 5 {
            self.samples.push(location(source_file, line, column));
        }
    }

    fn finish(
        mut self,
        index: &SymbolIndex,
        target_file: &str,
        info: &TargetLangInfo,
        partial: bool,
    ) -> ObservedImportersSummaryDto {
        if index.contains_file(target_file)
            && !info.meta.is_some_and(|m| {
                m.capabilities.imports == ael_ast::ImportSupport::CanonicalReferences
            })
            && let Some(first_test) = index.file_test_entries(target_file).first()
        {
            self.test_count += 1;
            if self.samples.len() < 5 {
                self.samples
                    .push(format!("{target_file}:{}", first_test.start_line()));
            }
        }
        let mut note = info.scope_note().to_owned();
        if partial {
            note.push_str(" Resolution issues were observed; counts are a lower bound.");
        }
        if !info.known_limits.is_empty() {
            let _ = write!(note, " Known limits: {}.", info.known_limits.join("; "));
        }
        ObservedImportersSummaryDto {
            production_count: self.production_count,
            test_count: self.test_count,
            samples: self.samples,
            note,
            availability: Some(if partial {
                ImportAvailability::Partial
            } else {
                ImportAvailability::Available
            }),
        }
    }
}

/// Build an honest import-level reference report for `opts.target`.
pub(crate) fn build_refs_report(
    root: &Path,
    index: &SymbolIndex,
    bound: Option<&BoundWorkspace<'_>>,
    ignore: &IgnoreFilter,
    opts: &RefsScanOptions,
) -> EngineResult<RefsScanReport> {
    let mut spec = TargetSpec::parse_with_index(
        &opts.target,
        |path| root.join(path).symlink_metadata().is_ok(),
        Some(index),
    );
    if let TargetSpec::File(file) | TargetSpec::FileSymbol { file, .. } = &mut spec {
        *file = crate::target::resolve_workspace_path(root, None, file)
            .map_err(|error| EngineError::InvalidInput(error.message))?
            .0;
    }
    let resolved = spec
        .resolve(index)
        .map_err(|error| EngineError::InvalidInput(error.message))?;
    if !index.contains_file(&resolved.file)
        && index
            .role(&resolved.file)
            .is_none_or(|r| r == Role::Irrelevant)
    {
        return Err(EngineError::InvalidInput(format!(
            "File `{}` is not indexed. Check `ael scan --section fidelity`.",
            resolved.file
        )));
    }
    let ResolvedTarget {
        file: target_file,
        symbol: target_decl,
        canonical,
        resolution_note,
    } = resolved;
    let is_symbol_target = target_decl.is_some();
    let is_method = target_decl.is_some_and(|s| s.kind() == SymbolKind::Method);

    let lang_info = TargetLangInfo::for_file(index, &target_file);

    let target_info = RefTargetInfo {
        kind: if is_symbol_target {
            RefTargetKind::Symbol
        } else {
            RefTargetKind::File
        },
        canonical,
        resolution_note,
        file: target_file.clone(),
        qualified: target_decl.map(|s| s.qualified.clone()),
        symbol_kind: target_decl.map(|s| s.kind().as_str().to_owned()),
        line_start: target_decl.map(SymbolSpan::start_line),
        line_end: target_decl.map(SymbolSpan::end_line),
        visibility: target_decl.map(|s| span_visibility(s).to_owned()),
        owners: owners_for(bound, &target_file, target_decl),
        language: lang_info.meta.map(|m| m.id.to_string()),
        import_precision: lang_info.import_precision,
    };

    let mut counts = ResolutionIssueCounts::default();
    let mut counted_imports = BTreeSet::new();
    let mut file_leads = Vec::new();
    let mut incoming_prod = Vec::new();
    let mut incoming_tests = Vec::new();
    let mut outgoing = Vec::new();

    if matches!(opts.direction, RefsDirection::In | RefsDirection::Both) && !lang_info.unsupported {
        visit_resolved_imports(index, &mut counts, Some(&mut counted_imports), |site| {
            if site.dest_file != target_file {
                return;
            }
            if site.source_file == target_file
                && !include_same_file(site.imp, site.is_test, is_symbol_target)
            {
                return;
            }
            let matched = match target_decl {
                Some(decl) => match_symbol_precision(
                    site.imp,
                    site.outcome.resolution.names.get(&site.dest.file),
                    decl,
                    lang_info.supports_symbol && site.file_supports_symbol,
                    site.file_has_transitive,
                    site.route,
                ),
                None => Some(file_precision(
                    site.imp,
                    &site.outcome.resolution,
                    site.route,
                    site.file_has_transitive,
                )),
            };
            let (precision, rows) = match matched {
                Some(precision) => (
                    precision,
                    if site.is_test {
                        &mut incoming_tests
                    } else {
                        &mut incoming_prod
                    },
                ),
                None if is_method && !site.imp.uses_canonical_names() => {
                    (RefPrecision::FileFallback, &mut file_leads)
                }
                None => return,
            };
            let imported = imported_name(site.imp);
            let owners = if site.standalone_test {
                Vec::new()
            } else if site.is_test && site.imp.uses_canonical_names() {
                // Inline tests are siblings of the file's production declarations.
                bound
                    .into_iter()
                    .flat_map(|b| b.file_default_owners(site.source_file))
                    .map(ToString::to_string)
                    .collect()
            } else {
                let caller = site.imp.uses_canonical_names().then_some(site.imp);
                owners_for(bound, site.source_file, caller)
            };
            rows.push(RefSiteRow {
                file: site.source_file.to_owned(),
                line: site.imp.start_line(),
                column: reference_column(site.imp),
                is_test: site.is_test,
                is_ignored_test: site.standalone_test && ignore.is_ignored(site.source_file),
                local_alias: alias_for_import(site.imp, &imported),
                imported_name: imported,
                first_hop: first_hop(site.dest),
                type_only: type_only_flag(index, site.imp),
                route_kind: site.route.into(),
                precision,
                owners,
                file_scoped: false,
            });
        });
    }

    if matches!(opts.direction, RefsDirection::Out | RefsDirection::Both) && !lang_info.unsupported
    {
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
            let outcome =
                import_outcome(index, &mut counts, &mut counted_imports, &target_file, imp);
            let imported = imported_name(imp);
            for (dest, route) in outcome.resolution.reachable_files(imp) {
                if dest.file == target_file && imp.uses_canonical_names() && !is_symbol_target {
                    continue;
                }
                let precision =
                    file_precision(imp, &outcome.resolution, route, lang_info.has_transitive);
                let selected = outcome
                    .resolution
                    .names
                    .get(&dest.file)
                    .filter(|_| imp.uses_canonical_names())
                    .into_iter()
                    .flat_map(|names| {
                        index.file_all_spans(&dest.file).iter().filter(move |decl| {
                            decl.as_decl().is_some()
                                && !decl.is_test_entry()
                                && names.contains(decl.canonical_name().as_ref())
                        })
                    });
                outgoing.push(RefSiteRow {
                    file: dest.file.clone(),
                    line: imp.start_line(),
                    column: reference_column(imp),
                    is_test: is_test_import,
                    is_ignored_test: false,
                    local_alias: alias_for_import(imp, &imported),
                    imported_name: imported.clone(),
                    first_hop: first_hop(dest),
                    type_only: type_only_flag(index, imp),
                    route_kind: route.into(),
                    precision,
                    owners: owners_for(bound, &dest.file, selected),
                    file_scoped: is_symbol_target,
                });
            }
        }
    }

    let sort_rows = |rows: &mut Vec<RefSiteRow>| {
        rows.sort_by(|a, b| {
            (
                &a.file,
                a.line,
                a.column,
                &a.imported_name,
                a.route_kind,
                a.precision,
            )
                .cmp(&(
                    &b.file,
                    b.line,
                    b.column,
                    &b.imported_name,
                    b.route_kind,
                    b.precision,
                ))
        });
        rows.dedup();
    };
    sort_rows(&mut file_leads);
    sort_rows(&mut incoming_prod);
    sort_rows(&mut incoming_tests);
    sort_rows(&mut outgoing);

    let scope_note = lang_info.scope_note().to_owned();
    let honesty = RefsHonesty {
        scope_note,
        target_language_precision: lang_info.import_precision,
        known_limits: lang_info.known_limits,
        resolution_counts: counts,
        unsupported_language: lang_info.unsupported,
    };

    Ok(RefsScanReport {
        target: target_info,
        direction: opts.direction,
        incoming_production: incoming_prod.into(),
        file_leads: file_leads.into(),
        incoming_tests: incoming_tests.into(),
        outgoing: outgoing.into(),
        honesty,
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
    let _ = writeln!(
        out,
        "Contract: `ael contract {}`",
        quote(&report.target.canonical)
    );
    if let Some(note) = &report.target.resolution_note {
        let _ = writeln!(out, "{note}");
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

    let mut write_section = |title: &str, rows: &Findings<RefSiteRow>, source: Option<&str>| {
        let _ = writeln!(out, "\n{title} ({})", rows.total);
        if rows.items.is_empty() {
            out.push_str("- None observed.\n");
            return;
        }
        for row in &rows.items {
            let mut tags = vec![match row.precision {
                RefPrecision::EnclosingType => "enclosing type".to_owned(),
                RefPrecision::FileFallback => "file only".to_owned(),
                other => other.to_string(),
            }];
            if row.route_kind != RefRouteKind::Direct {
                tags.push(row.route_kind.to_string());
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
            let destination = source
                .map(|_| format!(" -> {}", row.file))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "- {} import `{}`{alias}{destination}{hop} [{}]",
                location(source.unwrap_or(&row.file), row.line, row.column),
                row.imported_name,
                tags.join(", ")
            );
        }
    };

    if matches!(report.direction, RefsDirection::In | RefsDirection::Both) {
        write_section("Production importers", &report.incoming_production, None);
        write_section("Test importers", &report.incoming_tests, None);
        if report.file_leads.total > 0 {
            write_section(
                "Other imports of this file (leads only)",
                &report.file_leads,
                None,
            );
        }
    }
    if matches!(report.direction, RefsDirection::Out | RefsDirection::Both) {
        write_section(
            "Outgoing imports",
            &report.outgoing,
            Some(&report.target.file),
        );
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
