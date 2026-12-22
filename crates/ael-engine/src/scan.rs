//! Neutral, bounded, section-paginated repository fact queries (`ael scan`) and `--jsonl` export.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::CoreFileView;
use ael_ast::paths::dir_of;
use ael_ast::{ImportMention, SymbolIndex, SymbolSpan, normalize_repo_path};
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;
use crate::error::{EngineError, EngineResult};
use crate::fidelity::IndexFidelity;
use crate::git::{DEFAULT_GIT_WINDOW, GitBehaviorReport, GitHistoryStatus};
use crate::ignore::suggested_ignore_for_path;
use crate::manifests::{BuildUnit, ManifestFacts};
use crate::render::code_list;
use crate::shell::quote;

/// Paginated slice of a ranked section, preserving total row count and continuation metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "PagedSection_{T}")]
pub struct PagedSection<T> {
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub items: Vec<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_command: Option<String>,
}

impl<T> Default for PagedSection<T> {
    fn default() -> Self {
        Self {
            total: 0,
            offset: 0,
            limit: 0,
            items: Vec::new(),
            next_command: None,
        }
    }
}

impl<T> PagedSection<T> {
    #[must_use]
    pub fn paginate(
        all: Vec<T>,
        offset: usize,
        limit: usize,
        section: &str,
        continuation_prefix: &str,
        extra_flags: &str,
    ) -> Self {
        Self::paginate_with_command(all, offset, limit, |next_offset, limit| {
            format!(
                "{continuation_prefix} --section {} --offset {next_offset} --limit {limit}{extra_flags}",
                quote(section)
            )
        })
    }

    #[must_use]
    pub fn paginate_with_command(
        all: Vec<T>,
        offset: usize,
        limit: usize,
        build_next: impl FnOnce(usize, usize) -> String,
    ) -> Self {
        let total = all.len();
        let start = offset.min(total);
        let count = if limit == 0 { total } else { limit };
        let items: Vec<_> = all.into_iter().skip(start).take(count).collect();
        let next_offset = start + items.len();
        let next_command = (next_offset < total).then(|| build_next(next_offset, limit));
        Self {
            total,
            offset: start,
            limit,
            items,
            next_command,
        }
    }
}

/// Granularity of an observed import edge between two components or groups.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::Display,
    strum::AsRefStr,
    schemars::JsonSchema,
)]
pub enum EdgePrecision {
    #[serde(rename = "file-level")]
    #[strum(serialize = "file-level")]
    FileLevel,
    #[serde(rename = "file-level (direct-include on C)")]
    #[strum(serialize = "file-level (direct-include on C)")]
    FileLevelDirectIncludeC,
}

impl EdgePrecision {
    #[must_use]
    pub const fn for_c_presence(has_transitive_includes: bool) -> Self {
        if has_transitive_includes {
            Self::FileLevelDirectIncludeC
        } else {
            Self::FileLevel
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.as_ref()
    }
}

impl PartialEq<str> for EdgePrecision {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for EdgePrecision {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Round `num / den` to two decimal places (`0.0` when `den == 0`).
#[must_use]
fn round_hundredths(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        (num as f64 / den as f64 * 100.0).round() / 100.0
    }
}

/// Robert C. Martin instability metric `fan_out / (fan_in + fan_out)` rounded to hundredths.
#[must_use]
fn instability(fan_in: usize, fan_out: usize) -> f64 {
    round_hundredths(fan_out, fan_in + fan_out)
}

fn file_pair(a: &str, b: &str) -> (String, String) {
    (a.min(b).to_owned(), a.max(b).to_owned())
}

struct DependencyGraph<'a>(petgraph::graphmap::DiGraphMap<&'a str, ()>);

impl<'a> DependencyGraph<'a> {
    fn new(nodes: &'a BTreeSet<String>, edges: impl Iterator<Item = &'a (String, String)>) -> Self {
        let mut graph = petgraph::graphmap::DiGraphMap::new();
        for (from, to) in edges {
            if nodes.contains(from) && nodes.contains(to) {
                graph.add_edge(from.as_str(), to.as_str(), ());
            }
        }
        Self(graph)
    }

    fn degrees(&self, node: &'a str) -> (usize, usize) {
        (
            self.0.neighbors_directed(node, petgraph::Incoming).count(),
            self.0.neighbors(node).count(),
        )
    }

    fn cycles(&self) -> Vec<(Vec<String>, usize)> {
        let mut cycles = Vec::new();
        for mut members in petgraph::algo::tarjan_scc(&self.0) {
            if members.len() < 2 {
                continue;
            }
            members.sort_unstable();
            let edges = members
                .iter()
                .flat_map(|node| self.0.neighbors(node))
                .filter(|other| members.binary_search(other).is_ok())
                .count();
            cycles.push((
                members.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                edges,
            ));
        }
        cycles.sort_by(|(a, _), (b, _)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        cycles
    }
}

struct SectionPages {
    selected: Option<&'static str>,
    offset: usize,
    limit: usize,
    extra_flags: String,
}

impl SectionPages {
    fn page<T>(&self, section: &str, rows: Vec<T>) -> PagedSection<T> {
        let offset = if self.selected == Some(section) {
            self.offset
        } else {
            0
        };
        PagedSection::paginate(
            rows,
            offset,
            self.limit,
            section,
            "ael scan",
            &self.extra_flags,
        )
    }
}

const SUMMARY_DIRECTORY_LIMIT: usize = 5;

/// Default row cap per ranked table in `ael scan`.
pub const DEFAULT_SCAN_LIMIT: usize = 15;

/// Valid `--section` values for `ael scan`.
pub const SCAN_SECTIONS: &[&str] = &[
    "units", "files", "groups", "one-way", "external", "hotspots", "cochange", "symbols", "tests",
    "fidelity",
];

/// Grouping granularity for `ael scan`.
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
pub enum ScanGroupBy {
    /// Use `unit` when a multi-unit manifest exists, otherwise `dir`.
    #[default]
    Auto,
    Unit,
    Dir,
    File,
}

impl ScanGroupBy {
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.as_ref()
    }

    fn label(self, file: &str, manifests: &ManifestFacts) -> String {
        match self {
            Self::File => file.to_owned(),
            Self::Unit => manifests
                .unit_for_file(file)
                .map(|u| {
                    if u.root == "." {
                        dir_of(file).to_owned()
                    } else {
                        u.root.clone()
                    }
                })
                .unwrap_or_else(|| dir_of(file).to_owned()),
            Self::Dir | Self::Auto => dir_of(file).to_owned(),
        }
    }
}

impl PartialEq<str> for ScanGroupBy {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ScanGroupBy {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Options controlling `Engine::scan_report`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanOptions {
    #[serde(default)]
    pub group_by: ScanGroupBy,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_scan_limit")]
    pub limit: usize,
    #[serde(default)]
    pub symbols: bool,
    #[serde(default)]
    pub internal: bool,
    #[serde(default)]
    pub tests: bool,
    #[serde(default)]
    pub include_boundary_edges: bool,
    #[serde(default = "default_git_window")]
    pub git_window: usize,
}

const fn default_scan_limit() -> usize {
    DEFAULT_SCAN_LIMIT
}

const fn default_git_window() -> usize {
    DEFAULT_GIT_WINDOW
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            group_by: ScanGroupBy::Auto,
            path: None,
            section: None,
            offset: 0,
            limit: DEFAULT_SCAN_LIMIT,
            symbols: false,
            internal: false,
            tests: false,
            include_boundary_edges: false,
            git_window: DEFAULT_GIT_WINDOW,
        }
    }
}

/// A bounded inventory of indexed production source, without inferred architecture.
#[derive(Debug)]
pub struct ScanSummary {
    pub file_count: usize,
    pub language_count: usize,
    pub symbol_count: usize,
    pub directory_count: usize,
    /// Distinct directed pairs of directories connected by a resolved import.
    pub edge_count: usize,
    /// Up to five directories ordered by descending file count, then path.
    pub top_directories: Vec<(String, usize)>,
}

/// Summarize the live AST index without compiling or writing a workspace.
pub fn scan_summary(root: &Path) -> anyhow::Result<ScanSummary> {
    let config = crate::session::discovery_config(root)?;
    let index = crate::GitRepo::new(root).index_worktree(&config)?;
    let mut directories = BTreeMap::<_, Vec<_>>::new();
    let mut file_count = 0;
    for file in index.parsed_files() {
        directories.entry(dir_of(file)).or_default().push(file);
        file_count += 1;
    }
    let mut edge_count = 0;
    let mut destinations = BTreeSet::new();
    for (&source, files) in &directories {
        for span in files.iter().flat_map(|file| index.file_imports(file)) {
            for target in index.resolve_import(span).direct_files(span) {
                let target = normalize_repo_path(&target.file);
                let destination = dir_of(&target);
                if source != destination
                    && let Some((&directory, _)) = directories.get_key_value(destination)
                {
                    destinations.insert(directory);
                }
            }
        }
        edge_count += destinations.len();
        destinations.clear();
    }
    let symbol_count = index
        .spans()
        .iter()
        .filter(|span| span.is_production() && !span.is_import() && !span.is_module())
        .count();
    let directory_count = directories.len();
    let mut top: Vec<_> = directories
        .into_iter()
        .map(|(dir, files)| (dir, files.len()))
        .collect();
    top.sort_unstable_by_key(|&(path, count)| (Reverse(count), path));
    Ok(ScanSummary {
        file_count,
        language_count: index.indexed_languages().len(),
        symbol_count,
        directory_count,
        edge_count,
        top_directories: top
            .into_iter()
            .take(SUMMARY_DIRECTORY_LIMIT)
            .map(|(path, count)| (path.to_owned(), count))
            .collect(),
    })
}

/// Normalize and validate `--section` for `ael scan`.
pub fn normalize_scan_section(raw: &str) -> EngineResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "units" | "build-units" | "build_units" => Ok("units"),
        "files" => Ok("files"),
        "groups" => Ok("groups"),
        "one-way" | "one_way" | "one-way-edges" => Ok("one-way"),
        "external" | "external-imports" | "external_imports" => Ok("external"),
        "hotspots" => Ok("hotspots"),
        "cochange" | "co-change" => Ok("cochange"),
        "symbols" => Ok("symbols"),
        "tests" => Ok("tests"),
        "fidelity" => Ok("fidelity"),
        other => Err(EngineError::InvalidInput(format!(
            "unknown --section `{other}`. Valid scan sections: {}. For a file inventory use `ael scan --section files`.",
            SCAN_SECTIONS.join(", ")
        ))),
    }
}

/// Metrics for one grouped slice (unit, directory, or file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GroupScanRow {
    pub group: String,
    pub files: usize,
    pub loc: usize,
    pub public_types: usize,
    pub public_fns: usize,
    pub fan_in: usize,
    pub fan_out: usize,
    pub instability: f64,
    pub in_cycle: bool,
    pub commits: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<String>,
}

/// Strongly connected component (import cycle) of 2+ groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GroupCycle {
    pub groups: Vec<String>,
    pub crossing_edges: usize,
}

/// Neutral one-way directed import edge between two groups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct NeutralOneWayEdge {
    pub from: String,
    pub to: String,
    pub importing_files: usize,
    pub samples: Vec<String>,
    pub precision: EdgePrecision,
}

/// Raw external package/module/header imports observed in a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GroupExternalImports {
    pub group: String,
    pub imports: Vec<String>,
    #[serde(default)]
    pub total_imports: usize,
}

/// Git churn hotspot ranked by `commits * loc`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GitHotspotRow {
    pub file: String,
    pub loc: usize,
    pub commits: usize,
    pub score: usize,
}

/// Git co-change pair with `has_import` indicator (`false` listed first).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScanCoChangeRow {
    pub file_a: String,
    pub file_b: String,
    pub shared_commits: usize,
    pub jaccard: f64,
    pub has_import: bool,
}

/// Ranked public (or internal) declaration surfaced via `--symbols`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScanSymbolRow {
    pub file: String,
    pub symbol: String,
    pub kind: String,
    pub line: usize,
    pub internal: bool,
    pub importer_count: usize,
    pub precision: String,
}

/// Detected test file and its linked production targets surfaced via `--tests`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScanTestLinkRow {
    pub test_file: String,
    pub test_symbols: usize,
    #[serde(default)]
    pub test_entries: usize,
    #[serde(default)]
    pub is_macro_or_unindexed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_recipe: Option<String>,
    pub sample_symbols: Vec<String>,
    pub imports_prod: Vec<String>,
}

/// One file in the ownership denominator, including explicitly tracked assets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScanFileRow {
    pub file: String,
    pub role: String,
    pub language: Option<String>,
    pub components: Vec<String>,
    pub indexed: bool,
}

/// Bounded, neutral repository scan report (`ael scan`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RepoScan {
    pub group_by: ScanGroupBy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_section: Option<String>,
    pub languages: Vec<String>,
    pub file_count: usize,
    pub total_lines: usize,
    pub public_type_count: usize,
    pub public_fn_count: usize,
    pub has_c_files: bool,
    pub git: GitHistoryStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configured_ignores: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggested_ignores: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ignore_summary: Option<String>,
    pub manifests: ManifestFacts,
    pub build_units: PagedSection<BuildUnit>,
    pub groups: PagedSection<GroupScanRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cycles: Vec<GroupCycle>,
    pub one_way_edges: PagedSection<NeutralOneWayEdge>,
    pub external_imports: PagedSection<GroupExternalImports>,
    pub hotspots: PagedSection<GitHotspotRow>,
    pub cochanges: PagedSection<ScanCoChangeRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<PagedSection<ScanFileRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbols: Option<PagedSection<ScanSymbolRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<PagedSection<ScanTestLinkRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fidelity: Option<IndexFidelity>,
}

fn matches_prefix(file: &str, prefix: Option<&str>) -> bool {
    let Some(prefix) = prefix
        .map(|p| p.trim_end_matches('/'))
        .filter(|p| !p.is_empty())
    else {
        return true;
    };
    file == prefix
        || file
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn uses_history(section: Option<&str>) -> bool {
    matches!(section, None | Some("groups" | "hotspots" | "cochange"))
}

impl RepoScan {
    #[must_use]
    pub fn uses_history(&self) -> bool {
        uses_history(self.selected_section.as_deref())
    }
}

impl ScanOptions {
    pub(crate) fn selected_section(&self) -> EngineResult<Option<&'static str>> {
        match (self.section.as_deref(), self.symbols, self.tests) {
            (Some(raw), symbols, tests) => {
                let section = normalize_scan_section(raw)?;
                for (enabled, shortcut) in [(symbols, "symbols"), (tests, "tests")] {
                    if enabled && section != shortcut {
                        return Err(EngineError::InvalidInput(format!(
                            "`--section {section}` conflicts with `--{shortcut}`"
                        )));
                    }
                }
                Ok(Some(section))
            }
            (None, true, false) => Ok(Some("symbols")),
            (None, false, true) => Ok(Some("tests")),
            _ => Ok(None),
        }
    }

    fn continuation_flags(&self) -> String {
        let mut out = String::new();
        if self.group_by != ScanGroupBy::Auto {
            out.push_str(" --group-by ");
            out.push_str(self.group_by.as_str());
        }
        if let Some(path) = self.path.as_deref().filter(|p| !p.is_empty()) {
            out.push_str(" --path ");
            out.push_str(&quote(path));
        }
        if self.internal {
            out.push_str(" --internal");
        }
        if self.include_boundary_edges {
            out.push_str(" --include-boundary-edges");
        }
        if self.git_window != DEFAULT_GIT_WINDOW {
            out.push_str(&format!(" --git-window {}", self.git_window));
        }
        out
    }
}

const MAX_SHOWN_CONFIGURED_IGNORES: usize = 8;

fn build_ignore_summary(configured: &[String], suggested: &[String]) -> Option<String> {
    let mut parts = Vec::new();
    if !configured.is_empty() {
        let shown = code_list(configured.iter().take(MAX_SHOWN_CONFIGURED_IGNORES));
        let more = configured
            .len()
            .checked_sub(MAX_SHOWN_CONFIGURED_IGNORES)
            .filter(|&n| n > 0)
            .map(|n| format!(" (+{n} more)"))
            .unwrap_or_default();
        parts.push(format!("configured `[ael] ignore`: {shown}{more}"));
    }
    if !suggested.is_empty() {
        let shown = code_list(suggested.iter().take(4));
        let more = suggested
            .len()
            .checked_sub(4)
            .filter(|&n| n > 0)
            .map(|n| format!(" (+{n} more)"))
            .unwrap_or_default();
        parts.push(format!("suggested ignores: {shown}{more}"));
    }
    (!parts.is_empty()).then(|| parts.join(" | "))
}

struct ScanScope<'a> {
    index: &'a SymbolIndex,
    path_prefix: Option<String>,
    files: Vec<&'a str>,
    set: BTreeSet<&'a str>,
}

impl<'a> ScanScope<'a> {
    fn new(index: &'a SymbolIndex, opts: &ScanOptions) -> Self {
        let path_prefix = opts
            .path
            .as_deref()
            .map(|p| normalize_repo_path(p).trim_end_matches('/').to_owned())
            .filter(|p| !p.is_empty() && p != ".");
        let files: Vec<&str> = index
            .parsed_files()
            .filter(|f| matches_prefix(f, path_prefix.as_deref()))
            .collect();
        let set: BTreeSet<&str> = files.iter().copied().collect();
        Self {
            index,
            path_prefix,
            files,
            set,
        }
    }

    fn units<'m>(&self, manifests: &'m ManifestFacts) -> impl Iterator<Item = &'m BuildUnit> {
        manifests.units.iter().filter(|unit| {
            self.path_prefix.as_deref().is_none_or(|path| {
                manifests
                    .unit_for_file(path)
                    .is_some_and(|owner| owner.root == unit.root)
                    || matches_prefix(&unit.root, Some(path))
            })
        })
    }

    fn symbols(&self, internal: bool) -> impl Iterator<Item = &'a SymbolSpan> {
        self.index.spans().iter().filter(move |span| {
            let file = span.file.as_str();
            self.set.contains(file)
                && span.is_production()
                && !span.is_test()
                && !self.index.is_generated(file)
                && (span.is_public_declaration()
                    || (internal && span.kind().is_coverage_symbol() && span.is_restricted()))
        })
    }
}

/// Append the count of generated files, whose symbols scan leaves out, to the ignore summary.
fn with_generated_note(summary: Option<String>, generated: usize) -> Option<String> {
    if generated == 0 {
        return summary;
    }
    let files = if generated == 1 { "file" } else { "files" };
    let note = format!(
        "{generated} generated {files} (`// Code generated ... DO NOT EDIT.`) owned and checked, \
         symbols not counted or listed"
    );
    Some(match summary {
        Some(summary) => format!("{summary} | {note}"),
        None => note,
    })
}

/// Discover verification-only test files that import a given production file (never self-pairing
/// and never treating production files that happen to contain inline `#[cfg(test)]` as test files).
/// Includes `Role::Test` files even when they contain zero indexed test entries (e.g. macro suites).
pub(crate) fn test_to_prod_import_links(index: &SymbolIndex) -> BTreeMap<String, BTreeSet<String>> {
    let mut by_test: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let candidate_files: BTreeSet<&str> = index
        .verification_files()
        .chain(index.test_role_files())
        .collect();
    for test_file in candidate_files {
        // Production files with inline `#[cfg(test)]` are NOT external verifiers for other files.
        if index.contains_file(test_file) {
            continue;
        }
        let is_test_role = index.role(test_file) == Some(ael_ast::Role::Test);
        let has_test = is_test_role
            || index
                .file_verification_spans(test_file)
                .iter()
                .any(SymbolSpan::is_test);
        if !has_test {
            continue;
        }
        let imports = index.file_verification_imports(test_file);
        for import in imports {
            for target in index.resolve_import(import).direct_files(import) {
                let prod_file = normalize_repo_path(&target.file);
                if prod_file != test_file && index.contains_file(&prod_file) {
                    by_test
                        .entry(test_file.to_owned())
                        .or_default()
                        .insert(prod_file.into_owned());
                }
            }
        }
    }
    by_test
}

/// Non-self sibling test filenames matching `file` (never returning `file` itself).
pub(crate) fn sibling_test_files(index: &SymbolIndex, file: &str) -> Vec<String> {
    index
        .sibling_test_paths(file)
        .into_iter()
        .filter(|c| c != file && index.has_indexed(c))
        .collect()
}

impl RepoScan {
    /// Simple convenience builder for unit tests without manifests/Git.
    #[must_use]
    pub fn from_index(index: &SymbolIndex) -> Self {
        Self::build(
            index,
            &ManifestFacts::default(),
            &GitBehaviorReport::default(),
            None,
            &[],
            &ScanOptions::default(),
        )
        .expect("default scan options are valid")
    }

    /// Build a bounded, neutral repository scan from the live index, manifests, Git behavior, and
    /// optional compiled ownership.
    pub fn build(
        index: &SymbolIndex,
        manifests: &ManifestFacts,
        git: &GitBehaviorReport,
        bound: Option<&BoundWorkspace<'_>>,
        configured_ignores: &[String],
        opts: &ScanOptions,
    ) -> EngineResult<Self> {
        Self::build_with_assets(index, manifests, git, bound, configured_ignores, opts, &[])
    }

    pub(crate) fn build_with_assets(
        index: &SymbolIndex,
        manifests: &ManifestFacts,
        git: &GitBehaviorReport,
        bound: Option<&BoundWorkspace<'_>>,
        configured_ignores: &[String],
        opts: &ScanOptions,
        assets: &[&str],
    ) -> EngineResult<Self> {
        let selected = opts.selected_section()?;
        let wants = |section| selected.is_none_or(|s| s == section);
        let groups = wants("groups");
        let edges = groups || wants("one-way");
        let imports = edges || wants("external") || wants("cochange");
        let pages = SectionPages {
            selected,
            offset: opts.offset,
            limit: opts.limit,
            extra_flags: opts.continuation_flags(),
        };
        let scope = ScanScope::new(index, opts);
        let files = (selected == Some("files")).then(|| {
            let paths: BTreeSet<_> = scope
                .files
                .iter()
                .chain(assets)
                .copied()
                .filter(|f| matches_prefix(f, scope.path_prefix.as_deref()))
                .collect();
            let page = pages.page("files", paths.into_iter().collect());
            let items = page
                .items
                .into_iter()
                .map(|file| {
                    let role = index.role(file);
                    ScanFileRow {
                        file: file.to_owned(),
                        language: ael_langs::builtins()
                            .language_for_path(Path::new(file))
                            .map(|l| l.display_name.to_owned()),
                        role: match role {
                            Some(ael_ast::Role::Production) => "production",
                            Some(ael_ast::Role::Test) => "test",
                            Some(ael_ast::Role::Irrelevant) => "irrelevant",
                            None => "asset",
                        }
                        .to_owned(),
                        components: bound
                            .into_iter()
                            .flat_map(|b| b.primary_file_components(file))
                            .map(|k| k.id.as_str().to_owned())
                            .collect(),
                        indexed: matches!(
                            role,
                            Some(ael_ast::Role::Production | ael_ast::Role::Test)
                        ),
                    }
                })
                .collect();
            PagedSection {
                items,
                total: page.total,
                offset: page.offset,
                limit: page.limit,
                next_command: page.next_command,
            }
        });

        let resolved_mode = match opts.group_by {
            ScanGroupBy::Auto => {
                if manifests.units.len() > 1 {
                    ScanGroupBy::Unit
                } else {
                    ScanGroupBy::Dir
                }
            }
            explicit => explicit,
        };

        let line_counts = index.file_line_counts();

        let mut languages_set = BTreeSet::new();
        let mut total_lines = 0usize;
        let mut suggested_set = BTreeSet::new();
        let mut file_to_group: BTreeMap<&str, String> = BTreeMap::new();
        let mut group_files: BTreeMap<String, Vec<&str>> = BTreeMap::new();

        let mut has_c_files = false;
        for &file in &scope.files {
            if let Some(meta) = ael_langs::builtins().language_for_path(Path::new(file)) {
                has_c_files |= meta.capabilities.has_transitive_includes();
                languages_set.insert(meta.display_name.to_owned());
            }
            total_lines += line_counts.get(file).copied().unwrap_or(0);
            if let Some(glob) = suggested_ignore_for_path(file, index) {
                suggested_set.insert(glob);
            }
            if !imports {
                continue;
            }
            let grp = resolved_mode.label(file, manifests);
            file_to_group.insert(file, grp.clone());
            group_files.entry(grp).or_default().push(file);
        }

        let edge_precision = EdgePrecision::for_c_presence(has_c_files);

        // Public type & fn counts per group + overall.
        let mut public_type_count = 0usize;
        let mut public_fn_count = 0usize;
        let mut group_types: BTreeMap<String, usize> = BTreeMap::new();
        let mut group_fns: BTreeMap<String, usize> = BTreeMap::new();
        if groups || selected == Some("symbols") || opts.symbols {
            for span in scope.symbols(false) {
                if span.kind().is_callable() {
                    public_fn_count += 1;
                    if groups {
                        let grp = &file_to_group[span.file.as_str()];
                        *group_fns.entry(grp.clone()).or_insert(0) += 1;
                    }
                } else {
                    public_type_count += 1;
                    if groups {
                        let grp = &file_to_group[span.file.as_str()];
                        *group_types.entry(grp.clone()).or_insert(0) += 1;
                    }
                }
            }
        }
        let edge_scope = match (scope.path_prefix.as_deref(), opts.include_boundary_edges) {
            (None, _) => "repo-wide".to_owned(),
            (Some(_), false) => "within --path".to_owned(),
            (Some(_), true) => "within --path + boundary-crossing".to_owned(),
        };

        // Keep scoped files first so their import sites lead the boundary edge samples.
        let boundary_scope = scope.path_prefix.is_some() && opts.include_boundary_edges;
        let mut import_files = std::borrow::Cow::Borrowed(scope.files.as_slice());
        if edges && boundary_scope {
            for file in index
                .parsed_files()
                .filter(|file| !scope.set.contains(file))
            {
                file_to_group.insert(file, resolved_mode.label(file, manifests));
                import_files.to_mut().push(file);
            }
        }

        // Directed group-to-group imports (file-level; direct-include only on C),
        // undirected direct file links for co-change `has_import`, and raw external imports per group.
        let mut group_edges: BTreeMap<(String, String), Vec<&str>> = BTreeMap::new();
        let mut direct_file_links: BTreeSet<(String, String)> = BTreeSet::new();
        let mut group_externals: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

        let resolve_file = |file: &str| {
            let in_scope = !boundary_scope || scope.set.contains(file);
            let src_grp = &file_to_group[file];
            let mut externals = Vec::new();
            let mut links = Vec::new();
            let mut dst_groups = BTreeSet::new();
            for span in index.file_imports(file) {
                let res = index.resolve_import_for_scan(span);
                if in_scope && wants("external") {
                    for ext in res.direct_external(span) {
                        externals.push(ext.import.specifier().to_owned());
                    }
                }
                if !edges && !wants("cochange") {
                    continue;
                }
                for target in res.direct_files(span) {
                    let target_file = normalize_repo_path(&target.file);
                    if target_file == file
                        || (!in_scope && !scope.set.contains(target_file.as_ref()))
                    {
                        continue;
                    }
                    if in_scope && wants("cochange") {
                        links.push(file_pair(file, &target_file));
                    }
                    if !edges {
                        continue;
                    }
                    if let Some(dst_grp) = file_to_group.get(target_file.as_ref())
                        && dst_grp != src_grp
                    {
                        dst_groups.insert(dst_grp.as_str());
                    }
                }
            }
            (src_grp.as_str(), externals, links, dst_groups)
        };
        let per_file = if imports {
            crate::maybe_par_map(&import_files, |&file| (file, resolve_file(file)))
        } else {
            Vec::new()
        };

        for (file, (src_grp, externals, links, dst_groups)) in per_file {
            if !externals.is_empty() {
                group_externals
                    .entry(src_grp.to_owned())
                    .or_default()
                    .extend(externals);
            }
            direct_file_links.extend(links);
            for dst_grp in dst_groups {
                group_edges
                    .entry((src_grp.to_owned(), dst_grp.to_owned()))
                    .or_default()
                    .push(file);
            }
        }

        // Adjacency, fan-in, fan-out, and Tarjan SCCs.
        let mut group_rows = Vec::new();
        let mut cycles = Vec::new();
        if groups {
            let all_groups: BTreeSet<String> = group_files.keys().cloned().collect();
            let dependencies = DependencyGraph::new(&all_groups, group_edges.keys());
            let mut cycle_members = BTreeSet::<String>::new();
            for (scc, crossing_edges) in dependencies.cycles() {
                cycle_members.extend(scc.iter().cloned());
                cycles.push(GroupCycle {
                    groups: scc,
                    crossing_edges,
                });
            }

            // Group rows ranked by descending LOC, then files, then name.
            for (grp, files) in &group_files {
                let loc: usize = files
                    .iter()
                    .map(|f| line_counts.get(f).copied().unwrap_or(0))
                    .sum();
                let commits: usize = if git.status.has_usable_history() {
                    files
                        .iter()
                        .map(|f| git.file_commits.get(*f).copied().unwrap_or(0))
                        .sum()
                } else {
                    0
                };
                let (fan_in, fan_out) = dependencies.degrees(grp);
                let instability = instability(fan_in, fan_out);
                let mut owners_set = BTreeSet::new();
                if let Some(bound) = bound {
                    for f in files {
                        for owner in bound.file_components(f) {
                            owners_set.insert(owner.id.as_str().to_owned());
                        }
                    }
                }
                group_rows.push(GroupScanRow {
                    group: grp.clone(),
                    files: files.len(),
                    loc,
                    public_types: group_types.get(grp).copied().unwrap_or(0),
                    public_fns: group_fns.get(grp).copied().unwrap_or(0),
                    fan_in,
                    fan_out,
                    instability,
                    in_cycle: cycle_members.contains(grp),
                    commits,
                    owners: owners_set.into_iter().collect(),
                });
            }
            group_rows.sort_by(|a, b| {
                Reverse(a.loc)
                    .cmp(&Reverse(b.loc))
                    .then_with(|| Reverse(a.files).cmp(&Reverse(b.files)))
                    .then_with(|| a.group.cmp(&b.group))
            });
        }
        let mut one_way = Vec::new();
        if wants("one-way") {
            // Neutral one-way edges. When boundary-crossing edges are requested under `--path`,
            // report every cross-boundary direction even when the pair is reciprocal (the reverse
            // endpoint may live outside the scoped group set).
            for ((from, to), files) in &group_edges {
                let reciprocal = group_edges.contains_key(&(to.clone(), from.clone()));
                let crosses_boundary = boundary_scope
                    && (!group_files.contains_key(from) || !group_files.contains_key(to));
                if !reciprocal || crosses_boundary {
                    one_way.push(NeutralOneWayEdge {
                        from: from.clone(),
                        to: to.clone(),
                        importing_files: files.len(),
                        samples: files
                            .iter()
                            .take(3)
                            .map(|file| (*file).to_owned())
                            .collect(),
                        precision: edge_precision,
                    });
                }
            }
            one_way.sort_by(|a, b| {
                Reverse(a.importing_files)
                    .cmp(&Reverse(b.importing_files))
                    .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
            });
        }
        // Raw external imports per group (capped to 8 displayed targets per row when bounded).
        const MAX_EXTERNAL_TARGETS_PER_ROW: usize = 8;
        let mut external_rows: Vec<GroupExternalImports> = group_externals
            .into_iter()
            .filter(|(_, imps)| !imps.is_empty())
            .map(|(group, imps)| {
                let total_imports = imps.len();
                let imports = if opts.limit == 0 {
                    imps.into_iter().collect()
                } else {
                    imps.into_iter()
                        .take(MAX_EXTERNAL_TARGETS_PER_ROW)
                        .collect()
                };
                GroupExternalImports {
                    group,
                    imports,
                    total_imports,
                }
            })
            .collect();
        external_rows.sort_by(|a, b| {
            Reverse(a.total_imports)
                .cmp(&Reverse(b.total_imports))
                .then_with(|| a.group.cmp(&b.group))
        });

        // Git hotspots & co-change (hidden coupling `has_import = false` first!).
        let mut hotspots = Vec::new();
        let mut cochanges = Vec::new();
        if wants("hotspots") && git.status.has_usable_history() {
            for &file in &scope.files {
                let commits = git.file_commits.get(file).copied().unwrap_or(0);
                if commits == 0 {
                    continue;
                }
                let loc = line_counts.get(file).copied().unwrap_or(0);
                hotspots.push(GitHotspotRow {
                    file: file.to_owned(),
                    loc,
                    commits,
                    score: commits.saturating_mul(loc.max(1)),
                });
            }
            hotspots.sort_by(|a, b| {
                Reverse(a.score)
                    .cmp(&Reverse(b.score))
                    .then_with(|| Reverse(a.commits).cmp(&Reverse(b.commits)))
                    .then_with(|| a.file.cmp(&b.file))
            });
        }
        if wants("cochange") && git.status.has_usable_history() {
            for pair in &git.cochanges {
                if !scope.set.contains(pair.file_a.as_str())
                    || !scope.set.contains(pair.file_b.as_str())
                {
                    continue;
                }
                let key = file_pair(&pair.file_a, &pair.file_b);
                let has_import = direct_file_links.contains(&key);
                cochanges.push(ScanCoChangeRow {
                    file_a: pair.file_a.clone(),
                    file_b: pair.file_b.clone(),
                    shared_commits: pair.shared_commits,
                    jaccard: pair.jaccard,
                    has_import,
                });
            }
            cochanges.sort_by(|a, b| {
                a.has_import
                    .cmp(&b.has_import)
                    .then_with(|| Reverse(a.shared_commits).cmp(&Reverse(b.shared_commits)))
                    .then_with(|| b.jaccard.total_cmp(&a.jaccard))
                    .then_with(|| (&a.file_a, &a.file_b).cmp(&(&b.file_a, &b.file_b)))
            });
        }

        // Opt-in `--symbols`.
        let symbols = if selected.map_or(opts.symbols, |s| s == "symbols") {
            let mut decls: BTreeMap<&str, Vec<&SymbolSpan>> = BTreeMap::new();
            for span in scope.symbols(opts.internal) {
                decls.entry(span.file.as_str()).or_default().push(span);
            }
            let mut importers: BTreeMap<(&str, &str), (BTreeSet<&str>, bool)> = BTreeMap::new();
            for file in index.parsed_files() {
                for imp in index.file_imports(file) {
                    let resolution = index.resolve_import(imp);
                    for target in resolution.direct_files(imp) {
                        if target.file == file {
                            continue;
                        }
                        let names = resolution.names.get(&target.file);
                        for &decl in decls.get(target.file.as_str()).into_iter().flatten() {
                            // Go and Python imports read package-level names: `store.Get` is
                            // not `Client::Get`.
                            let mention = names.map_or_else(
                                || imp.import_mentions(&decl.name),
                                |names| ImportMention {
                                    matches: names.contains(&decl.qualified),
                                    precise: true,
                                },
                            );
                            if mention.matches {
                                let entry = importers
                                    .entry((decl.file.as_str(), decl.qualified.as_str()))
                                    .or_insert_with(|| (BTreeSet::new(), true));
                                entry.0.insert(file);
                                entry.1 &= mention.precise;
                            }
                        }
                    }
                }
            }
            let mut rows = Vec::new();
            for (file, spans) in decls {
                let supports_symbol_level = ael_langs::builtins()
                    .language_for_path(Path::new(file))
                    .is_some_and(|meta| meta.capabilities.symbol_level_imports());
                for span in spans {
                    let (count, all_precise) = importers
                        .get(&(file, span.qualified.as_str()))
                        .map_or((0, supports_symbol_level), |(s, p)| (s.len(), *p));
                    let precision = if supports_symbol_level && all_precise {
                        "symbol-level".to_owned()
                    } else if supports_symbol_level {
                        "file-level (glob fallback)".to_owned()
                    } else {
                        "file-level".to_owned()
                    };
                    rows.push(ScanSymbolRow {
                        file: file.to_owned(),
                        symbol: span.qualified.clone(),
                        kind: format!("{:?}", span.kind()).to_ascii_lowercase(),
                        line: span.start_line(),
                        internal: span.is_restricted(),
                        importer_count: count,
                        precision,
                    });
                }
            }
            rows.sort_by(|a, b| {
                Reverse(a.importer_count)
                    .cmp(&Reverse(b.importer_count))
                    .then_with(|| (&a.file, &a.symbol).cmp(&(&b.file, &b.symbol)))
            });
            Some(pages.page("symbols", rows))
        } else {
            None
        };

        // Opt-in `--tests` (no test dump by default!).
        let tests = if selected.map_or(opts.tests, |s| s == "tests") {
            let links = test_to_prod_import_links(index);
            let mut rows = Vec::new();
            let all_test_files: BTreeSet<&str> = index
                .verification_files()
                .chain(index.test_role_files())
                .collect();
            for test_file in all_test_files {
                let is_test_role = index.role(test_file) == Some(ael_ast::Role::Test);
                let test_spans: Vec<&SymbolSpan> = index
                    .file_verification_spans(test_file)
                    .iter()
                    .filter(|s| s.is_test())
                    .collect();
                let test_entries = index.file_test_entries(test_file).len();
                let is_macro_or_unindexed =
                    is_test_role && test_entries == 0 && test_spans.is_empty();
                if test_spans.is_empty() && !is_macro_or_unindexed {
                    continue;
                }
                let linked_prods: Vec<String> = links
                    .get(test_file)
                    .into_iter()
                    .flatten()
                    .filter(|p| scope.set.contains(p.as_str()))
                    .cloned()
                    .collect();
                if scope.path_prefix.is_some()
                    && !matches_prefix(test_file, scope.path_prefix.as_deref())
                    && linked_prods.is_empty()
                {
                    continue;
                }
                let sample_symbols = test_spans
                    .iter()
                    .take(3)
                    .map(|s| s.canonical_name().into_owned())
                    .collect();
                let recommended_recipe =
                    is_macro_or_unindexed.then(|| crate::anchor_recipe::suite_recipe(test_file));
                rows.push(ScanTestLinkRow {
                    test_file: test_file.to_owned(),
                    test_symbols: test_spans.len(),
                    test_entries,
                    is_macro_or_unindexed,
                    recommended_recipe,
                    sample_symbols,
                    imports_prod: linked_prods,
                });
            }
            rows.sort_by(|a, b| {
                Reverse(a.imports_prod.len())
                    .cmp(&Reverse(b.imports_prod.len()))
                    .then_with(|| Reverse(a.test_entries).cmp(&Reverse(b.test_entries)))
                    .then_with(|| Reverse(a.test_symbols).cmp(&Reverse(b.test_symbols)))
                    .then_with(|| a.test_file.cmp(&b.test_file))
            });
            Some(pages.page("tests", rows))
        } else {
            None
        };

        let suggested_ignores: Vec<String> = suggested_set.into_iter().collect();
        let generated = scope
            .files
            .iter()
            .filter(|file| index.is_generated(file))
            .count();
        let ignore_summary = with_generated_note(
            build_ignore_summary(configured_ignores, &suggested_ignores),
            generated,
        );

        let units = if wants("units") {
            scope.units(manifests).cloned().collect()
        } else {
            Vec::new()
        };
        Ok(Self {
            group_by: resolved_mode,
            path_prefix: scope.path_prefix,
            edge_scope: Some(edge_scope),
            selected_section: pages.selected.map(str::to_owned),
            languages: languages_set.into_iter().collect(),
            file_count: files.as_ref().map_or(scope.files.len(), |page| page.total),
            files,
            total_lines,
            public_type_count,
            public_fn_count,
            has_c_files,
            git: git.status.clone(),
            configured_ignores: configured_ignores.to_vec(),
            suggested_ignores,
            ignore_summary,
            manifests: manifests.clone(),
            build_units: pages.page("units", units),
            groups: pages.page("groups", group_rows),
            cycles,
            one_way_edges: pages.page("one-way", one_way),
            external_imports: pages.page("external", external_rows),
            hotspots: pages.page("hotspots", hotspots),
            cochanges: pages.page("cochange", cochanges),
            symbols,
            tests,
            fidelity: None,
        })
    }
}

#[derive(Serialize)]
#[serde(tag = "record_type", rename_all = "snake_case")]
enum ScanJsonlRecord<'a> {
    Unit {
        name: &'a str,
        kind: &'a str,
        root: &'a str,
        exports: &'a [String],
    },
    File {
        file: &'a str,
        dir: &'a str,
        unit: Option<&'a str>,
        language: &'a str,
        loc: usize,
        commits: usize,
    },
    Ownership {
        file: &'a str,
        component: &'a str,
    },
    Import {
        from: &'a str,
        to: &'a str,
        line: usize,
        via_reexport: bool,
    },
    ExternalImport {
        file: &'a str,
        target: &'a str,
        line: usize,
    },
    Symbol {
        file: &'a ael_ast::RepoPath,
        symbol: &'a str,
        kind: &'static str,
        line: usize,
        internal: bool,
    },
    TestLink {
        test_file: &'a str,
        prod_file: &'a str,
        kind: &'static str,
    },
    Cochange {
        file_a: &'a str,
        file_b: &'a str,
        shared_commits: usize,
        jaccard: f64,
    },
}

/// Stream normalized relational rows as NDJSON (`--jsonl`) for ad-hoc `jq`/Python/SQLite slicing.
///
/// Emits `record_type` ∈ `unit`, `file`, `import`, `external_import`, `symbol`, `test_link`,
/// `cochange`, `ownership`.
#[must_use]
pub fn render_scan_jsonl(
    index: &SymbolIndex,
    manifests: &ManifestFacts,
    git: &GitBehaviorReport,
    bound: Option<&BoundWorkspace<'_>>,
    opts: &ScanOptions,
) -> String {
    use std::fmt::Write as _;

    let scope = ScanScope::new(index, opts);
    let line_counts = index.file_line_counts();

    let mut out = String::new();
    let mut emit = |record: ScanJsonlRecord<'_>| {
        let line = serde_json::to_string(&record).expect("scan JSONL record is serializable");
        let _ = writeln!(out, "{line}");
    };

    // 1. unit
    for unit in scope.units(manifests) {
        emit(ScanJsonlRecord::Unit {
            name: &unit.name,
            kind: &unit.kind,
            root: &unit.root,
            exports: &unit.exports,
        });
    }

    // 2. file + 3. import + 4. external_import + 8. ownership
    for &file in &scope.files {
        let lang = ael_langs::builtins()
            .language_for_path(Path::new(file))
            .map(|meta| meta.display_name)
            .unwrap_or("unknown");
        let loc = line_counts.get(file).copied().unwrap_or(0);
        let commits = git.file_commits.get(file).copied().unwrap_or(0);
        let unit = manifests.unit_for_file(file).map(|u| u.name.as_str());
        emit(ScanJsonlRecord::File {
            file,
            dir: dir_of(file),
            unit,
            language: lang,
            loc,
            commits,
        });

        if let Some(bound) = bound {
            for owner in bound.file_components(file) {
                emit(ScanJsonlRecord::Ownership {
                    file,
                    component: owner.id.as_str(),
                });
            }
        }

        let mut seen_imports: BTreeSet<(String, usize, bool)> = BTreeSet::new();
        let mut seen_externals: BTreeSet<(String, usize)> = BTreeSet::new();
        for span in index.file_imports(file) {
            let res = index.resolve_import_for_scan(span);
            let line = span.start_line();
            for target in res.direct_files(span) {
                let via_reexport = target.via_reexport.is_some();
                let dst = normalize_repo_path(&target.file);
                if dst != file && seen_imports.insert((dst.as_ref().to_owned(), line, via_reexport))
                {
                    emit(ScanJsonlRecord::Import {
                        from: file,
                        to: dst.as_ref(),
                        line,
                        via_reexport,
                    });
                }
            }
            for ext in res.direct_external(span) {
                let spec = ext.import.specifier();
                if seen_externals.insert((spec.to_owned(), line)) {
                    emit(ScanJsonlRecord::ExternalImport {
                        file,
                        target: spec,
                        line,
                    });
                }
            }
        }
    }

    // 5. symbol
    for span in scope.symbols(opts.internal) {
        emit(ScanJsonlRecord::Symbol {
            file: &span.file,
            symbol: &span.qualified,
            kind: span.kind().as_str(),
            line: span.start_line(),
            internal: span.is_restricted(),
        });
    }

    // 6. test_link
    let links = test_to_prod_import_links(index);
    for (test_file, prods) in &links {
        for prod in prods {
            if scope.set.contains(prod.as_str()) {
                emit(ScanJsonlRecord::TestLink {
                    test_file,
                    prod_file: prod,
                    kind: "import",
                });
            }
        }
    }

    // 7. cochange
    if git.status.has_usable_history() {
        for pair in &git.cochanges {
            if scope.set.contains(pair.file_a.as_str()) && scope.set.contains(pair.file_b.as_str())
            {
                emit(ScanJsonlRecord::Cochange {
                    file_a: &pair.file_a,
                    file_b: &pair.file_b,
                    shared_commits: pair.shared_commits,
                    jaccard: pair.jaccard,
                });
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ael_testkit::TestRepo;

    #[test]
    fn sibling_discovery_uses_index_membership_even_for_empty_test_files() {
        let mut index = ael_langs::builtins().new_index();
        index.insert("pkg/example.ts", "");
        index.insert_test("pkg/example.test.ts", "");
        index.insert_test("other/example.spec.ts", "");
        assert_eq!(
            sibling_test_files(&index, "pkg/example.ts"),
            ["pkg/example.test.ts"]
        );
    }

    #[test]
    fn rust_imports_count_packages_without_local_or_std_aliases() {
        let repo = TestRepo::non_git();
        repo.write(
            "src/lib.rs",
            r#"
mod docs;
mod types;
pub use types::Mode;
use std::{env, fmt};
use crate::docs as guide;
use serde_json as json;
fn run(_: fmt::Result) { guide::read(); docs::read(); env::args(); json::to_string(&1); }
mod nested {
    use crate::*;
    use Mode as Local;
    fn run() { ::env::lookup(); }
}
"#,
        )
        .write("src/types.rs", "pub enum Mode { On, Off }");
        let mut index = ael_langs::builtins().build_index(repo.root(), &[]);
        index.insert_test("src/docs/mod.rs", "pub fn read() {}");
        let scan = RepoScan::from_index(&index);
        assert_eq!(
            scan.external_imports.items[0].imports,
            ["env", "serde_json"]
        );
    }

    #[test]
    fn scan_and_jsonl_count_only_direct_c_headers() {
        let repo = TestRepo::non_git();
        repo.write("app/main.c", "#include \"../api/public.h\"\n")
            .write(
                "api/public.h",
                "#include \"../base/types.h\"\n#include <stdio.h>\n",
            )
            .write("base/types.h", "typedef int item;\n");
        let index = ael_langs::builtins().build_index(repo.root(), &[]);
        let scan = RepoScan::from_index(&index);
        assert_eq!(scan.one_way_edges.items.len(), 2);
        let [external] = scan.external_imports.items.as_slice() else {
            panic!("only the API imports a system header");
        };
        assert_eq!(external.group, "api");
        assert_eq!(external.imports, ["stdio.h"]);

        let stream = render_scan_jsonl(
            &index,
            &ManifestFacts::default(),
            &GitBehaviorReport::default(),
            None,
            &ScanOptions::default(),
        );
        let rows: Vec<serde_json::Value> = stream
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let imports: Vec<_> = rows
            .iter()
            .filter(|row| row["from"] == "app/main.c")
            .collect();
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[0]["to"], "api/public.h");
        assert_eq!(
            rows.iter()
                .filter(|row| row["record_type"] == "external_import")
                .count(),
            1
        );
    }

    #[test]
    fn build_ignore_summary_truncates_long_configured_ignore_lists() {
        let configured: Vec<String> = (1..=12).map(|i| format!("src/ignored_{i:02}.c")).collect();
        let summary = build_ignore_summary(&configured, &[]).expect("summary");
        assert!(summary.contains("`src/ignored_01.c`"), "{summary}");
        assert!(summary.contains("`src/ignored_08.c`"), "{summary}");
        assert!(summary.contains("(+4 more)"), "{summary}");
        assert!(!summary.contains("src/ignored_09.c"), "{summary}");
        assert!(!summary.contains("src/ignored_12.c"), "{summary}");
    }
}
