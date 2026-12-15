//! Compare the spec with live imports and Git co-change and flag modeling issues.

mod evidence;
use ael_model::views::contract::UnverifiedGap;
pub use evidence::{FileClaim, FileEvidence, Question};

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::model::ImportRoute;
use ael_ast::paths::dir_of;
use ael_ast::{IgnoreFilter, LanguageId, SymbolIndex, normalize_repo_path};
use ael_model::{EntityKey, EntityKind, Graph, Workspace};
use itertools::Itertools as _;
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;
use crate::error::{EngineError, EngineResult};
use crate::git::{DEFAULT_GIT_WINDOW, GitBehaviorReport, GitHistoryStatus};
use crate::ignore::is_cochanged_test_candidate;
use crate::shell::quote;

/// Default row cap per ranked section in `ael vet`.
pub const DEFAULT_VET_LIMIT: usize = 20;

/// Valid `--section` values for `ael vet`.
pub const VET_SECTIONS: &[&str] = &[
    "gaps",
    "questions",
    "evidence",
    "coverage",
    "multi-owned",
    "agreements",
    "divergences",
    "absences",
    "failing-forbids",
    "one-way",
    "cochange",
    "cohesion",
];

/// Options controlling `Engine::vet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VetOptions {
    pub components: Vec<String>,
    pub section: Option<String>,
    pub offset: usize,
    pub limit: usize,
    pub git_window: usize,
}

impl Default for VetOptions {
    fn default() -> Self {
        Self {
            components: Vec::new(),
            section: None,
            offset: 0,
            limit: DEFAULT_VET_LIMIT,
            git_window: DEFAULT_GIT_WINDOW,
        }
    }
}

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
        let total = all.len();
        let start = offset.min(total);
        let count = if limit == 0 { total } else { limit };
        let items: Vec<_> = all.into_iter().skip(start).take(count).collect();
        let next_offset = start + items.len();
        let next_command = (next_offset < total).then(|| {
            format!(
                "{continuation_prefix} --section {} --offset {next_offset} --limit {limit}{extra_flags}",
                quote(section)
            )
        });
        Self {
            total,
            offset: start,
            limit,
            items,
            next_command,
        }
    }
}

/// Unowned production files rolled up by directory prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UnownedPrefixRow {
    pub prefix: String,
    pub file_count: usize,
    pub samples: Vec<String>,
}

/// Production file matched by more than one component's `owns` globs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct MultiOwnedFile {
    pub file: String,
    pub components: Vec<String>,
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
    pub const fn for_c_presence(has_c_source: bool) -> Self {
        if has_c_source {
            Self::FileLevelDirectIncludeC
        } else {
            Self::FileLevel
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FileLevel => "file-level",
            Self::FileLevelDirectIncludeC => "file-level (direct-include on C)",
        }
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
pub(crate) fn round_hundredths(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        (num as f64 / den as f64 * 100.0).round() / 100.0
    }
}

/// Robert C. Martin instability metric `fan_out / (fan_in + fan_out)` rounded to hundredths.
#[must_use]
pub(crate) fn instability(fan_in: usize, fan_out: usize) -> f64 {
    round_hundredths(fan_out, fan_in + fan_out)
}

/// Observed component-to-component import edge (agreement, divergence, or neutral one-way edge).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VetEdgeRow {
    pub from: String,
    pub to: String,
    pub importing_files: usize,
    #[serde(default)]
    pub transitive: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<String>,
    pub precision: EdgePrecision,
}

/// Declared `uses` edge with zero direct observed imports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DeclaredEdgeRow {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub transitive: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

/// Declared `forbids` edge currently violated by live imports (exact `ael check` semantics).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FailingForbidRow {
    pub from: String,
    pub to: String,
    pub violation_count: usize,
    pub samples: Vec<String>,
}

/// Production file pair co-changing across component boundaries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CrossBoundaryCoChangeRow {
    pub file_a: String,
    pub component_a: String,
    pub file_b: String,
    pub component_b: String,
    pub shared_commits: usize,
    pub jaccard: f64,
    pub has_import: bool,
}

/// Production-to-test file pair frequently co-changing in Git history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ProdTestCoChangeRow {
    pub component: String,
    pub prod_file: String,
    pub test_file: String,
    pub shared_commits: usize,
    pub jaccard: f64,
}

/// Per-component cohesion, coupling, and instability metrics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ComponentCohesionRow {
    pub component: String,
    pub owned_files: usize,
    pub internal_edges: usize,
    pub external_edges: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cohesion: Option<f64>,
    pub fan_in: usize,
    pub fan_out: usize,
    pub instability: f64,
    pub in_cycle: bool,
}

/// Strongly connected component (import cycle) of 2+ declared components.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ComponentCycle {
    pub components: Vec<String>,
    pub crossing_edges: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DepthAdvisory {
    NoTransitions { entity: EntityKey },
    IsolatedPhase { entity: EntityKey, phase: String },
    CatchallComponent { entity: EntityKey, glob: String },
}

const CATCHALL_CONTAINER_ROOTS: &[&str] = &[
    "src/",
    "lib/",
    "pkg/",
    "internal/",
    "cmd/",
    "crates/",
    "packages/",
    "app/",
    "apps/",
    "services/",
    "modules/",
];

fn is_recursive_wildcard_tail(tail: &str) -> bool {
    tail == "**" || tail.starts_with("**/")
}

/// Directory prefix claimed recursively by a `**` glob (`"foo/bar/**"` -> `Some("foo/bar/")`,
/// `"**/*.go"` -> `Some("")`).
fn recursive_glob_prefix(glob: &str) -> Option<&str> {
    let glob = glob.trim_start_matches("./");
    if is_recursive_wildcard_tail(glob) {
        return Some("");
    }
    let idx = glob.find("/**")?;
    let tail = &glob[idx + 1..];
    is_recursive_wildcard_tail(tail).then_some(&glob[..=idx])
}

/// Directory prefix when `glob` is a catch-all over a top-level container root (`*`, `**`,
/// `src/*`, `src/**/*.go`, `internal/**`, ...) or a nested monorepo container root
/// (`control-plane/internal/**`, `services/api/src/**/*.ts`, ...).
fn catchall_root_prefix(glob: &str) -> Option<&str> {
    let glob = glob.trim_start_matches("./");
    if glob == "*" || is_recursive_wildcard_tail(glob) {
        return Some("");
    }
    for root in CATCHALL_CONTAINER_ROOTS {
        if let Some(tail) = glob.strip_prefix(root)
            && (tail == "*" || is_recursive_wildcard_tail(tail))
        {
            return Some(root);
        }
    }
    // Nested monorepo container roots require a recursive `**` tail so single-segment
    // entrypoint globs like `ui/src/*.ts` stay allowed.
    let prefix = recursive_glob_prefix(glob)?;
    CATCHALL_CONTAINER_ROOTS
        .iter()
        .any(|root| {
            prefix
                .strip_suffix(root)
                .is_some_and(|head| head.ends_with('/'))
        })
        .then_some(prefix)
}

fn is_component_descendant(graph: &Graph, candidate: &EntityKey, ancestor: &EntityKey) -> bool {
    let mut current = graph
        .entities
        .get(candidate)
        .and_then(|entity| entity.as_component())
        .and_then(|comp| comp.parent.as_ref());
    let mut visited = BTreeSet::new();
    while let Some(parent) = current {
        let parent_key = parent.key();
        if parent_key == *ancestor {
            return true;
        }
        if !visited.insert(parent_key.clone()) {
            break;
        }
        current = graph
            .entities
            .get(&parent_key)
            .and_then(|entity| entity.as_component())
            .and_then(|comp| comp.parent.as_ref());
    }
    false
}

impl DepthAdvisory {
    /// Slug and one-sentence statement of every advisory, in report order. `ael doc rules`
    /// prints this table, and [`Self::slug`] reads it.
    pub const TABLE: [(&'static str, &'static str); 3] = [
        (
            "depth/no-transitions",
            "Reported when a `State` declares `phases` but no `transitions`.",
        ),
        (
            "depth/isolated-phase",
            "Reported when a `State` has `transitions` but one of its `phases` is neither the `from` nor the `to` of any of them.",
        ),
        (
            "depth/catchall-component",
            "Reported when an internal component owns a catch-all glob (such as `*`, `**`, `src/**`, `internal/**`, or `<service>/internal/**`) while another component owns narrower paths beneath it, or a recursive `**` glob spanning a non-descendant component's territory.",
        ),
    ];

    /// This advisory's slug, taken from [`Self::TABLE`].
    #[must_use]
    pub const fn slug(&self) -> &'static str {
        match self {
            Self::NoTransitions { .. } => Self::TABLE[0].0,
            Self::IsolatedPhase { .. } => Self::TABLE[1].0,
            Self::CatchallComponent { .. } => Self::TABLE[2].0,
        }
    }

    fn collect(graph: &Graph, subjects: &BTreeSet<&EntityKey>) -> Vec<Self> {
        let mut advisories = Vec::new();
        for entity in subjects.iter().filter_map(|key| graph.entities.get(*key)) {
            if let Some(comp) = entity.as_component().filter(|comp| !comp.external) {
                for glob in graph.owned_globs(&entity.key) {
                    let is_root_catchall = comp.parent.is_none()
                        && catchall_root_prefix(glob).is_some_and(|root_prefix| {
                            graph.entities.values().any(|other| {
                                other.key != entity.key
                                    && other.as_component().is_some_and(|c| !c.external)
                                    && graph.owned_globs(&other.key).iter().any(|other_glob| {
                                        let trimmed = other_glob.trim_start_matches("./");
                                        trimmed.starts_with(root_prefix)
                                            && catchall_root_prefix(trimmed) != Some(root_prefix)
                                    })
                            })
                        });
                    let is_sibling_recursive_catchall = !is_root_catchall
                        && recursive_glob_prefix(glob).is_some_and(|prefix| {
                            graph.entities.values().any(|other| {
                                other.key != entity.key
                                    && other.as_component().is_some_and(|c| !c.external)
                                    && !is_component_descendant(graph, &other.key, &entity.key)
                                    && graph.owned_globs(&other.key).iter().any(|other_glob| {
                                        let trimmed = other_glob.trim_start_matches("./");
                                        trimmed.starts_with(prefix)
                                            && recursive_glob_prefix(trimmed) != Some(prefix)
                                            && catchall_root_prefix(trimmed) != Some(prefix)
                                    })
                            })
                        });
                    if is_root_catchall || is_sibling_recursive_catchall {
                        advisories.push(Self::CatchallComponent {
                            entity: entity.key.clone(),
                            glob: glob.clone(),
                        });
                    }
                }
            }
            let Some(state) = entity.as_state().filter(|state| !state.phases.is_empty()) else {
                continue;
            };
            if state.transitions.is_empty() {
                advisories.push(Self::NoTransitions {
                    entity: entity.key.clone(),
                });
                continue;
            }
            let connected: BTreeSet<_> = state
                .transitions
                .iter()
                .flat_map(|transition| [&transition.from, &transition.to])
                .collect();
            let phases: BTreeSet<_> = state.phases.iter().collect();
            advisories.extend(
                phases
                    .difference(&connected)
                    .map(|phase| Self::IsolatedPhase {
                        entity: entity.key.clone(),
                        phase: (*phase).clone(),
                    }),
            );
        }
        advisories
    }
}

impl std::fmt::Display for DepthAdvisory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let slug = self.slug();
        match self {
            Self::NoTransitions { entity } => {
                write!(f, "{slug}: {entity} declares phases but has no transitions")
            }
            Self::IsolatedPhase { entity, phase } => write!(
                f,
                "{slug}: {entity} phase {phase:?} has no incoming or outgoing transition"
            ),
            Self::CatchallComponent { entity, glob } => write!(
                f,
                "{slug}: {entity} owns top-level catch-all glob {glob:?} while other components own narrower paths beneath it; split distinct concerns into separate components instead of wrapping a directory"
            ),
        }
    }
}

/// Full structured report for `ael vet`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VetReport {
    pub empty_spec: bool,
    pub gaps: PagedSection<UnverifiedGap>,
    pub questions: PagedSection<Question>,
    pub evidence: PagedSection<FileEvidence>,
    pub advisories: Vec<DepthAdvisory>,
    pub has_c_files: bool,
    pub component_count: usize,
    pub owned_files: usize,
    pub unowned_files: usize,
    pub multi_owned_files: usize,
    pub ignored_files: usize,
    pub git: GitHistoryStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus_components: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_section: Option<String>,
    pub unowned_prefixes: PagedSection<UnownedPrefixRow>,
    pub multi_owned: PagedSection<MultiOwnedFile>,
    pub agreements: PagedSection<VetEdgeRow>,
    pub divergences: PagedSection<VetEdgeRow>,
    pub absences: PagedSection<DeclaredEdgeRow>,
    pub failing_forbids: PagedSection<FailingForbidRow>,
    pub one_way_edges: PagedSection<VetEdgeRow>,
    pub cross_boundary_cochange: PagedSection<CrossBoundaryCoChangeRow>,
    pub prod_test_cochange: Vec<ProdTestCoChangeRow>,
    pub cohesion: PagedSection<ComponentCohesionRow>,
    pub cycles: Vec<ComponentCycle>,
}

/// Normalize and validate `--section` for `ael vet`.
pub fn normalize_vet_section(raw: &str) -> EngineResult<&'static str> {
    let normalized = raw.trim().to_ascii_lowercase();
    let name = match normalized.as_str() {
        "multi_owned" => "multi-owned",
        "forbids" | "failing_forbids" => "failing-forbids",
        "one_way" | "one-way-edges" => "one-way",
        "co-change" => "cochange",
        other => other,
    };
    VET_SECTIONS
        .iter()
        .copied()
        .find(|&section| section == name)
        .ok_or_else(|| {
            EngineError::InvalidInput(format!(
                "unknown --section `{name}`; expected one of: {}",
                VET_SECTIONS.join(", ")
            ))
        })
}

/// Compute Tarjan strongly connected components with size > 1 over a directed adjacency map.
#[must_use]
pub(crate) fn tarjan_sccs(
    nodes: &BTreeSet<String>,
    edges: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Vec<String>> {
    let mut graph = petgraph::graphmap::DiGraphMap::<&str, ()>::with_capacity(nodes.len(), 0);
    for node in nodes {
        graph.add_node(node.as_str());
    }
    for (from, targets) in edges {
        for to in targets {
            graph.add_edge(from.as_str(), to.as_str(), ());
        }
    }
    let mut sccs: Vec<Vec<String>> = petgraph::algo::tarjan_scc(&graph)
        .into_iter()
        .filter(|component| component.len() > 1)
        .map(|component| {
            let mut sorted: Vec<String> = component.into_iter().map(str::to_owned).collect();
            sorted.sort();
            sorted
        })
        .collect();
    sccs.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    sccs
}

#[derive(Default)]
struct DirectEdgeAcc {
    files: BTreeSet<String>,
    samples: Vec<String>,
    has_c_source: bool,
}

impl DirectEdgeAcc {
    fn row(&self, from: &str, to: &str, transitive: usize) -> VetEdgeRow {
        VetEdgeRow {
            from: from.to_owned(),
            to: to.to_owned(),
            importing_files: self.files.len(),
            transitive,
            samples: self.samples.clone(),
            precision: EdgePrecision::for_c_presence(self.has_c_source),
        }
    }
}

fn compare_observed_edges(a: &VetEdgeRow, b: &VetEdgeRow) -> std::cmp::Ordering {
    Reverse(a.importing_files)
        .cmp(&Reverse(b.importing_files))
        .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
}

pub(crate) struct SectionPages {
    pub(crate) command: &'static str,
    pub(crate) selected: Option<&'static str>,
    pub(crate) offset: usize,
    pub(crate) limit: usize,
    pub(crate) extra_flags: String,
}

impl SectionPages {
    fn for_vet(opts: &VetOptions) -> EngineResult<Self> {
        let selected = opts
            .section
            .as_deref()
            .map(normalize_vet_section)
            .transpose()?;

        let mut extra_flags = String::new();
        for component in &opts.components {
            extra_flags.push_str(" --component ");
            extra_flags.push_str(&quote(component));
        }
        if opts.git_window != DEFAULT_GIT_WINDOW {
            extra_flags.push_str(&format!(" --git-window {}", opts.git_window));
        }
        Ok(Self {
            command: "ael vet",
            selected,
            offset: opts.offset,
            limit: opts.limit,
            extra_flags,
        })
    }

    pub(crate) fn page<T>(&self, section: &str, rows: Vec<T>) -> PagedSection<T> {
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
            self.command,
            &self.extra_flags,
        )
    }
}

fn rollup_unowned_prefixes(unowned: &[String]) -> Vec<UnownedPrefixRow> {
    let mut by_dir: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in unowned {
        by_dir
            .entry(dir_of(file).to_owned())
            .or_default()
            .push(file.clone());
    }
    let mut rows: Vec<UnownedPrefixRow> = by_dir
        .into_iter()
        .map(|(prefix, mut files)| {
            files.sort();
            let file_count = files.len();
            let samples = files.into_iter().take(3).collect();
            UnownedPrefixRow {
                prefix,
                file_count,
                samples,
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        Reverse(a.file_count)
            .cmp(&Reverse(b.file_count))
            .then_with(|| a.prefix.cmp(&b.prefix))
    });
    rows
}

impl VetReport {
    /// Build a vet report for an empty workspace (zero `.k` files or zero entities).
    pub fn build_empty(
        index: &SymbolIndex,
        ignored_files: usize,
        git: &GitBehaviorReport,
        opts: &VetOptions,
    ) -> EngineResult<Self> {
        let pages = SectionPages::for_vet(opts)?;
        if let Some(component) = opts.components.first() {
            return Err(EngineError::InvalidInput(format!(
                "unknown --component `{component}`: workspace has no declared components yet"
            )));
        }
        let unowned: Vec<String> = index.parsed_files().map(str::to_owned).collect();
        let unowned_count = unowned.len();
        let has_c_files = index.indexed_languages().contains(&LanguageId::C);
        Ok(Self {
            empty_spec: true,
            gaps: PagedSection::default(),
            questions: PagedSection::default(),
            evidence: PagedSection::default(),
            advisories: Vec::new(),
            has_c_files,
            component_count: 0,
            owned_files: 0,
            unowned_files: unowned_count,
            multi_owned_files: 0,
            ignored_files,
            git: git.status.clone(),
            focus_components: Vec::new(),
            selected_section: pages.selected.map(str::to_owned),
            unowned_prefixes: pages.page("coverage", rollup_unowned_prefixes(&unowned)),
            multi_owned: PagedSection::default(),
            agreements: PagedSection::default(),
            divergences: PagedSection::default(),
            absences: PagedSection::default(),
            failing_forbids: PagedSection::default(),
            one_way_edges: PagedSection::default(),
            cross_boundary_cochange: PagedSection::default(),
            prod_test_cochange: Vec::new(),
            cohesion: PagedSection::default(),
            cycles: Vec::new(),
        })
    }

    /// Build a live reflexion report comparing a compiled workspace against AST imports and Git.
    pub fn build(
        ws: &Workspace,
        bound: &BoundWorkspace<'_>,
        index: &SymbolIndex,
        custom_ignore: &IgnoreFilter,
        ignored_files: usize,
        git: &GitBehaviorReport,
        opts: &VetOptions,
    ) -> EngineResult<Self> {
        let graph = &ws.graph;

        // Collect all declared components, separating internal vs external components.
        let mut internal_components: BTreeSet<String> = BTreeSet::new();
        let mut external_components: BTreeSet<String> = BTreeSet::new();
        let mut component_keys: BTreeMap<String, EntityKey> = BTreeMap::new();
        for entity in graph.entities.values() {
            if entity.key.kind == EntityKind::Component {
                let id = entity.key.id.as_str().to_owned();
                if entity.as_component().is_some_and(|c| c.external) {
                    external_components.insert(id.clone());
                } else {
                    internal_components.insert(id.clone());
                }
                component_keys.insert(id, entity.key.clone());
            }
        }

        if graph.entities.is_empty() {
            return Self::build_empty(index, ignored_files, git, opts);
        }

        let pages = SectionPages::for_vet(opts)?;

        // Validate `--component` flags.
        let mut focus_set: BTreeSet<String> = BTreeSet::new();
        for raw in &opts.components {
            let id = raw.strip_prefix("component.").unwrap_or(raw.as_str());
            if !component_keys.contains_key(id) {
                return Err(EngineError::InvalidInput(format!(
                    "unknown --component `{raw}`; declared components: {}",
                    component_keys.keys().join(", ")
                )));
            }
            focus_set.insert(id.to_owned());
        }

        let has_c_files = index.indexed_languages().contains(&LanguageId::C);

        // Precompute component ancestors so parent/child nesting is distinguished from
        // genuinely ambiguous sibling overlaps in `multi_owned`.
        let ancestors_by_comp: BTreeMap<EntityKey, BTreeSet<EntityKey>> = component_keys
            .values()
            .map(|key| {
                (
                    key.clone(),
                    graph.component_ancestors(key).into_iter().collect(),
                )
            })
            .collect();
        let has_unrelated_owners = |owners: &[EntityKey]| -> bool {
            for (i, a) in owners.iter().enumerate() {
                let a_anc = ancestors_by_comp.get(a);
                for b in &owners[i + 1..] {
                    let b_anc = ancestors_by_comp.get(b);
                    let related = a_anc.is_some_and(|set| set.contains(b))
                        || b_anc.is_some_and(|set| set.contains(a));
                    if !related {
                        return true;
                    }
                }
            }
            false
        };

        // 1. Ownership coverage using Primary (most-specific) owners for file counts, edges,
        //    cohesion, and co-change; `multi_owned` checks all matching owners and flags any file
        //    owned by two or more components not related by `Component.parent`.
        let mut file_owners: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut primary_owned_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut owned_files = 0usize;
        let mut unowned_list = Vec::new();
        let mut multi_owned_all = Vec::new();
        for file in index.parsed_files() {
            let owners: Vec<String> = bound
                .primary_file_components(file)
                .into_iter()
                .map(|k| k.id.as_str().to_owned())
                .collect();
            if owners.is_empty() {
                unowned_list.push(file.to_owned());
            } else {
                owned_files += 1;
                for owner in &owners {
                    *primary_owned_counts.entry(owner.clone()).or_insert(0) += 1;
                }
                let all_owners: Vec<EntityKey> =
                    bound.file_components(file).into_iter().cloned().collect();
                if all_owners.len() > 1 && has_unrelated_owners(&all_owners) {
                    let all_ids: Vec<String> = all_owners
                        .iter()
                        .map(|k| k.id.as_str().to_owned())
                        .collect();
                    if focus_set.is_empty() || all_ids.iter().any(|o| focus_set.contains(o)) {
                        multi_owned_all.push(MultiOwnedFile {
                            file: file.to_owned(),
                            components: all_ids,
                        });
                    }
                }
                file_owners.insert(file.to_owned(), owners);
            }
        }

        // 2. Declared `uses` edges (with purpose).
        let mut declared_uses: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
        for (id, key) in &component_keys {
            if let Some(cmp) = graph.entities.get(key).and_then(|e| e.as_component()) {
                for use_spec in &cmp.uses {
                    declared_uses.insert(
                        (id.clone(), use_spec.target.key().id.as_str().to_owned()),
                        use_spec.purpose.clone(),
                    );
                }
            }
        }

        // 3. Observed imports (with C direct-include vs transitive separation).
        let mut direct_edges: BTreeMap<(String, String), DirectEdgeAcc> = BTreeMap::new();
        // Transitive-only C hits: (from, to) -> distinct importing files
        let mut transitive_only: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
        // Direct file-to-file import pairs (undirected) for co-change `has_import`
        let mut direct_file_links: BTreeSet<(String, String)> = BTreeSet::new();
        // Per-component internal vs external file-level import edges
        let mut internal_edges_by_comp: BTreeMap<String, usize> = BTreeMap::new();
        let mut external_edges_by_comp: BTreeMap<String, usize> = BTreeMap::new();

        for file in index.parsed_files() {
            let is_c = LanguageId::from_path(Path::new(file)) == Some(LanguageId::C);
            let src_owners = bound.primary_file_components(file);
            for span in index.file_imports(file) {
                let resolution = index.resolve_import(span);
                let mut direct_target_comps: BTreeSet<String> = bound
                    .project_external_imports(resolution.direct_external(span))
                    .into_keys()
                    .map(|key| key.id.as_str().to_owned())
                    .collect();
                let mut transitive_target_comps: BTreeSet<String> = BTreeSet::new();

                for (target, route) in resolution.reachable_files(span) {
                    let target_file = normalize_repo_path(&target.file);
                    if target_file == file {
                        continue;
                    }
                    let is_transitive_c = route == ImportRoute::TransitiveInclude;
                    if !is_transitive_c {
                        let pair = if file < target_file.as_ref() {
                            (file.to_owned(), target_file.as_ref().to_owned())
                        } else {
                            (target_file.as_ref().to_owned(), file.to_owned())
                        };
                        direct_file_links.insert(pair);
                    }
                    let dst_owners = bound.primary_file_components(&target_file);
                    if dst_owners.is_empty() {
                        continue;
                    }
                    for dst in dst_owners {
                        if is_transitive_c {
                            transitive_target_comps.insert(dst.id.as_str().to_owned());
                        } else {
                            direct_target_comps.insert(dst.id.as_str().to_owned());
                        }
                    }
                }

                for src in &src_owners {
                    let src_id = src.id.as_str();
                    for dst_id in &direct_target_comps {
                        if dst_id == src_id {
                            *internal_edges_by_comp.entry(src_id.to_owned()).or_insert(0) += 1;
                            continue;
                        }
                        // Skip ancestor/descendant self-containment if src and dst share the same file.
                        *external_edges_by_comp.entry(src_id.to_owned()).or_insert(0) += 1;
                        let entry = direct_edges
                            .entry((src_id.to_owned(), dst_id.clone()))
                            .or_default();
                        entry.files.insert(file.to_owned());
                        entry.has_c_source |= is_c;
                        let sample = format!("{file}:{}", span.start_line());
                        if entry.samples.len() < 3 && !entry.samples.contains(&sample) {
                            entry.samples.push(sample);
                        }
                    }
                    for dst_id in &transitive_target_comps {
                        if dst_id != src_id && !direct_target_comps.contains(dst_id) {
                            transitive_only
                                .entry((src_id.to_owned(), dst_id.clone()))
                                .or_default()
                                .insert(file.to_owned());
                        }
                    }
                }
            }
        }

        // Helper for `--component` focus filter: include rows touching any focused component.
        let touches_focus = |from: &str, to: &str| -> bool {
            focus_set.is_empty() || focus_set.contains(from) || focus_set.contains(to)
        };
        let mut focus_neighborhood: BTreeSet<String> = focus_set.clone();
        if !focus_set.is_empty() {
            for (from, to) in direct_edges.keys().chain(declared_uses.keys()) {
                if focus_set.contains(from) {
                    focus_neighborhood.insert(to.clone());
                }
                if focus_set.contains(to) {
                    focus_neighborhood.insert(from.clone());
                }
            }
        }

        // 4. Agreements, Divergences, Absences.
        let mut agreements = Vec::new();
        let mut divergences = Vec::new();
        let mut absences = Vec::new();

        for ((from, to), purpose) in &declared_uses {
            if !touches_focus(from, to) {
                continue;
            }
            let transitive = transitive_only
                .get(&(from.clone(), to.clone()))
                .map_or(0, BTreeSet::len);
            if let Some(acc) = direct_edges.get(&(from.clone(), to.clone())) {
                agreements.push(acc.row(from, to, transitive));
            } else {
                absences.push(DeclaredEdgeRow {
                    from: from.clone(),
                    to: to.clone(),
                    transitive,
                    purpose: purpose.clone(),
                });
            }
        }

        for ((from, to), acc) in &direct_edges {
            if !touches_focus(from, to) {
                continue;
            }
            if !declared_uses.contains_key(&(from.clone(), to.clone())) {
                let transitive = transitive_only
                    .get(&(from.clone(), to.clone()))
                    .map_or(0, BTreeSet::len);
                divergences.push(acc.row(from, to, transitive));
            }
        }

        agreements.sort_by(compare_observed_edges);
        divergences.sort_by(compare_observed_edges);

        // 5. Failing `forbids` (exact `ael check` semantics including active `Change` waivers!).
        let mut forbid_groups: BTreeMap<(String, String), (usize, Vec<String>)> = BTreeMap::new();
        for (from, to, loc) in bound.forbidden_import_violations(ws) {
            if !touches_focus(&from, &to) {
                continue;
            }
            let entry = forbid_groups.entry((from, to)).or_default();
            entry.0 += 1;
            let sample = format!("{}:{}", loc.file.display(), loc.line);
            if entry.1.len() < 3 && !entry.1.contains(&sample) {
                entry.1.push(sample);
            }
        }
        let mut failing_forbids: Vec<FailingForbidRow> = forbid_groups
            .into_iter()
            .map(
                |((from, to), (violation_count, samples))| FailingForbidRow {
                    from,
                    to,
                    violation_count,
                    samples,
                },
            )
            .collect();
        failing_forbids.sort_by(|a, b| {
            Reverse(a.violation_count)
                .cmp(&Reverse(b.violation_count))
                .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
        });

        // 6. Neutral one-way edges (internal components only — external deps are leaf packages).
        let mut one_way_edges = Vec::new();
        for ((from, to), acc) in &direct_edges {
            if external_components.contains(from) || external_components.contains(to) {
                continue;
            }
            if !touches_focus(from, to) {
                continue;
            }
            if !direct_edges.contains_key(&(to.clone(), from.clone())) {
                let transitive = transitive_only
                    .get(&(from.clone(), to.clone()))
                    .map_or(0, BTreeSet::len);
                one_way_edges.push(acc.row(from, to, transitive));
            }
        }
        one_way_edges.sort_by(compare_observed_edges);

        // 7. Cross-boundary Git co-change (prod-to-prod + prod-to-test).
        let mut cross_boundary_cochange = Vec::new();
        let mut prod_test_by_comp: BTreeMap<String, Vec<ProdTestCoChangeRow>> = BTreeMap::new();
        if git.status.has_usable_history() {
            for pair in &git.cochanges {
                let a_is_prod = index.contains_file(&pair.file_a);
                let b_is_prod = index.contains_file(&pair.file_b);
                if a_is_prod && b_is_prod {
                    let owners_a = file_owners.get(&pair.file_a);
                    let owners_b = file_owners.get(&pair.file_b);
                    if let (Some(oa), Some(ob)) = (owners_a, owners_b) {
                        let comp_a = &oa[0];
                        let comp_b = &ob[0];
                        if comp_a != comp_b && touches_focus(comp_a, comp_b) {
                            let file_key = if pair.file_a < pair.file_b {
                                (pair.file_a.clone(), pair.file_b.clone())
                            } else {
                                (pair.file_b.clone(), pair.file_a.clone())
                            };
                            let has_import = direct_file_links.contains(&file_key);
                            cross_boundary_cochange.push(CrossBoundaryCoChangeRow {
                                file_a: pair.file_a.clone(),
                                component_a: comp_a.clone(),
                                file_b: pair.file_b.clone(),
                                component_b: comp_b.clone(),
                                shared_commits: pair.shared_commits,
                                jaccard: pair.jaccard,
                                has_import,
                            });
                        }
                    }
                } else if a_is_prod
                    && !b_is_prod
                    && is_cochanged_test_candidate(&pair.file_b, custom_ignore)
                {
                    if let Some(owners) = file_owners.get(&pair.file_a) {
                        let comp = &owners[0];
                        if focus_set.is_empty() || focus_set.contains(comp) {
                            prod_test_by_comp.entry(comp.clone()).or_default().push(
                                ProdTestCoChangeRow {
                                    component: comp.clone(),
                                    prod_file: pair.file_a.clone(),
                                    test_file: pair.file_b.clone(),
                                    shared_commits: pair.shared_commits,
                                    jaccard: pair.jaccard,
                                },
                            );
                        }
                    }
                } else if b_is_prod
                    && !a_is_prod
                    && is_cochanged_test_candidate(&pair.file_a, custom_ignore)
                    && let Some(owners) = file_owners.get(&pair.file_b)
                {
                    let comp = &owners[0];
                    if focus_set.is_empty() || focus_set.contains(comp) {
                        prod_test_by_comp.entry(comp.clone()).or_default().push(
                            ProdTestCoChangeRow {
                                component: comp.clone(),
                                prod_file: pair.file_b.clone(),
                                test_file: pair.file_a.clone(),
                                shared_commits: pair.shared_commits,
                                jaccard: pair.jaccard,
                            },
                        );
                    }
                }
            }
        }
        // `has_import = false` listed FIRST!
        cross_boundary_cochange.sort_by(|a, b| {
            a.has_import
                .cmp(&b.has_import)
                .then_with(|| Reverse(a.shared_commits).cmp(&Reverse(b.shared_commits)))
                .then_with(|| b.jaccard.total_cmp(&a.jaccard))
                .then_with(|| (&a.file_a, &a.file_b).cmp(&(&b.file_a, &b.file_b)))
        });
        let mut prod_test_cochange = Vec::new();
        for (_, mut rows) in prod_test_by_comp {
            rows.sort_by(|a, b| {
                Reverse(a.shared_commits)
                    .cmp(&Reverse(b.shared_commits))
                    .then_with(|| b.jaccard.total_cmp(&a.jaccard))
            });
            prod_test_cochange.extend(rows.into_iter().take(2));
        }

        // 8. Component cohesion, fan-in/fan-out, instability, and Tarjan SCC cycles (internal only).
        let mut adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut rev_adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (from, to) in direct_edges.keys() {
            if external_components.contains(from) || external_components.contains(to) {
                continue;
            }
            adj.entry(from.clone()).or_default().insert(to.clone());
            rev_adj.entry(to.clone()).or_default().insert(from.clone());
        }
        let raw_sccs = tarjan_sccs(&internal_components, &adj);
        let mut cycle_members: BTreeSet<String> = BTreeSet::new();
        let mut cycles = Vec::new();
        for scc in raw_sccs {
            if !focus_set.is_empty() && !scc.iter().any(|c| focus_set.contains(c)) {
                continue;
            }
            let scc_set: BTreeSet<&str> = scc.iter().map(String::as_str).collect();
            let crossing_edges = direct_edges
                .keys()
                .filter(|(f, t)| scc_set.contains(f.as_str()) && scc_set.contains(t.as_str()))
                .count();
            for c in &scc {
                cycle_members.insert(c.clone());
            }
            cycles.push(ComponentCycle {
                components: scc,
                crossing_edges,
            });
        }

        let mut cohesion_rows = Vec::new();
        for id in &internal_components {
            if !focus_set.is_empty() && !focus_neighborhood.contains(id) {
                continue;
            }
            let owned = primary_owned_counts.get(id).copied().unwrap_or(0);
            let e_in = internal_edges_by_comp.get(id).copied().unwrap_or(0);
            let e_out = external_edges_by_comp.get(id).copied().unwrap_or(0);
            let cohesion = (e_in + e_out > 0).then(|| round_hundredths(e_in, e_in + e_out));
            let fan_in = rev_adj.get(id).map_or(0, BTreeSet::len);
            let fan_out = adj.get(id).map_or(0, BTreeSet::len);
            let instability = instability(fan_in, fan_out);
            cohesion_rows.push(ComponentCohesionRow {
                component: id.clone(),
                owned_files: owned,
                internal_edges: e_in,
                external_edges: e_out,
                cohesion,
                fan_in,
                fan_out,
                instability,
                in_cycle: cycle_members.contains(id),
            });
        }
        cohesion_rows.sort_by(|a, b| {
            Reverse(a.external_edges)
                .cmp(&Reverse(b.external_edges))
                .then_with(|| a.component.cmp(&b.component))
        });

        let review =
            evidence::Review::collect(bound, &focus_set, pages.selected == Some("questions"));
        Ok(Self {
            empty_spec: false,
            gaps: pages.page("gaps", review.gaps),
            questions: pages.page("questions", review.questions),
            evidence: pages.page("evidence", review.evidence),
            advisories: review.advisories,
            has_c_files,
            component_count: component_keys.len(),
            owned_files,
            unowned_files: unowned_list.len(),
            multi_owned_files: multi_owned_all.len(),
            ignored_files,
            git: git.status.clone(),
            focus_components: focus_set.into_iter().collect(),
            selected_section: pages.selected.map(str::to_owned),
            unowned_prefixes: pages.page("coverage", rollup_unowned_prefixes(&unowned_list)),
            multi_owned: pages.page("multi-owned", multi_owned_all),
            agreements: pages.page("agreements", agreements),
            divergences: pages.page("divergences", divergences),
            absences: pages.page("absences", absences),
            failing_forbids: pages.page("failing-forbids", failing_forbids),
            one_way_edges: pages.page("one-way", one_way_edges),
            cross_boundary_cochange: pages.page("cochange", cross_boundary_cochange),
            prod_test_cochange,
            cohesion: pages.page("cohesion", cohesion_rows),
            cycles,
        })
    }
}

#[cfg(test)]
mod tests {
    use ael_testkit::TestRepo;

    use crate::{Engine, EngineConfig, VetOptions, init_workspace_with_auto_ignores};

    /// Prefix a spec body with the `ael`, `ael.impl`, and `ael.ref` imports every fixture needs.
    fn kcl(body: &str) -> String {
        format!("import ael\nimport ael.impl\nimport ael.ref\n\n{body}")
    }

    /// Prefix a `change.Change` body with the `ael.change` and `ael.ref` imports.
    fn kcl_change(body: &str) -> String {
        format!("import ael.change\nimport ael.ref\n\n{body}")
    }

    #[test]
    fn vet_distinguishes_c_direct_includes_from_transitive_while_preserving_forbids_parity() {
        let repo = TestRepo::non_git();
        // `app/main.c` includes `umbrella/server.h`, which includes `base/ae.h`.
        // So `app -> umbrella` is DIRECT, while `app -> base` is TRANSITIVE only!
        repo.write("src/base/ae.h", "void ae(void);\n")
            .write("src/umbrella/server.h", "#include \"../base/ae.h\"\n")
            .write("src/app/main.c", "#include \"../umbrella/server.h\"\n");
        init_workspace_with_auto_ignores(repo.root(), Some("c_demo"), &[], &[]).unwrap();
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("app") {
    title = "App"
    statement = "Application entrypoint."
    uses = [ref.component("umbrella")]
    forbids = [ref.component("base")]
}
ael.Component("umbrella") {
    title = "Umbrella"
    statement = "Shared umbrella header."
    uses = [ref.component("base")]
}
ael.Component("base") {
    title = "Base"
    statement = "Low-level base."
}

impl.Bind(ref.component("app")) { owns = [impl.glob("src/app/**")] }
impl.Bind(ref.component("umbrella")) { owns = [impl.glob("src/umbrella/**")] }
impl.Bind(ref.component("base")) { owns = [impl.glob("src/base/**")] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine.vet(&VetOptions::default()).unwrap();
        assert!(!report.empty_spec);
        assert!(report.has_c_files);
        // `app -> base` is transitive-only, so it must NOT appear in direct Divergences!
        assert!(
            report.divergences.items.is_empty(),
            "C transitive include must not pollute direct divergences: {:?}",
            report.divergences.items
        );
        // `app -> umbrella` and `umbrella -> base` ARE direct agreements.
        assert_eq!(report.agreements.items.len(), 2);
        // Failing `forbids` MUST retain exact `ael check` transitive semantics and catch `app -> base`!
        assert_eq!(
            report.failing_forbids.items.len(),
            1,
            "failing forbids must match ael check transitive semantics: {:?}",
            report.failing_forbids.items
        );
        assert_eq!(report.failing_forbids.items[0].from, "app");
        assert_eq!(report.failing_forbids.items[0].to, "base");

        // Iterative re-vet after a `.ael/` edit keeps SymbolIndex warm.
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("app") {
    title = "App"
    statement = "Updated statement."
    uses = [ref.component("umbrella")]
    forbids = [ref.component("base")]
}
ael.Component("umbrella") {
    title = "Umbrella"
    statement = "Shared umbrella header."
    uses = [ref.component("base")]
}
ael.Component("base") {
    title = "Base"
    statement = "Low-level base."
}

impl.Bind(ref.component("app")) { owns = [impl.glob("src/app/**")] }
impl.Bind(ref.component("umbrella")) { owns = [impl.glob("src/umbrella/**")] }
impl.Bind(ref.component("base")) { owns = [impl.glob("src/base/**")] }
"#),
        );
        let second = engine.vet(&VetOptions::default()).unwrap();
        assert_eq!(second.agreements.items.len(), 2);
    }

    #[test]
    fn vet_supports_partial_draft_component_focus_and_section_paging() {
        let repo = TestRepo::non_git();
        repo.write(
            "src/api/a.ts",
            "import { b } from '../core/b';\nimport { c } from '../util/c';\nexport const a = b + c;\n",
        )
        .write("src/core/b.ts", "export const b = 1;\n")
        .write("src/util/c.ts", "export const c = 2;\n")
        .write("src/extra/d.ts", "export const d = 3;\n");
        init_workspace_with_auto_ignores(repo.root(), Some("partial_demo"), &[], &[]).unwrap();
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("api") { title = "API", statement = "HTTP layer." }
ael.Component("core") { title = "Core", statement = "Core domain." }
ael.Component("util") { title = "Util", statement = "Helpers." }

impl.Bind(ref.component("api")) { owns = [impl.glob("src/api/**")] }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/core/**")] }
impl.Bind(ref.component("util")) { owns = [impl.glob("src/util/**")] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let full = engine.vet(&VetOptions::default()).unwrap();
        assert_eq!(full.unowned_files, 1);
        assert_eq!(full.divergences.total, 2);

        // Page divergences with limit=1 and verify continuation command.
        let page1 = engine
            .vet(&VetOptions {
                section: Some("divergences".to_owned()),
                offset: 0,
                limit: 1,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page1.divergences.items.len(), 1);
        assert_eq!(
            page1.divergences.next_command.as_deref(),
            Some("ael vet --section divergences --offset 1 --limit 1")
        );

        // Unknown section returns InvalidInput.
        assert!(
            engine
                .vet(&VetOptions {
                    section: Some("nonexistent".to_owned()),
                    ..Default::default()
                })
                .is_err()
        );
    }

    #[test]
    fn vet_honors_active_change_waivers_on_failing_forbids() {
        let mut repo = TestRepo::new();
        repo.write(
            "src/app/main.ts",
            "import { secret } from '../db/secret';\nexport const x = secret;\n",
        )
        .write("src/db/secret.ts", "export const secret = 1;\n");
        init_workspace_with_auto_ignores(repo.root(), Some("waiver_demo"), &[], &[]).unwrap();
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("app") {
    title = "App"
    statement = "Application layer."
    forbids = [ref.component("db")]
}
ael.Component("db") {
    title = "DB"
    statement = "Database layer."
}

impl.Bind(ref.component("app")) { owns = [impl.glob("src/app/**")] }
impl.Bind(ref.component("db")) { owns = [impl.glob("src/db/**")] }
"#),
        );
        repo.commit("initial");

        // Without waiver: Failing forbids reports `app -> db`.
        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let before = engine.vet(&VetOptions::default()).unwrap();
        assert_eq!(before.failing_forbids.total, 1);

        // With active Change waiver: Failing forbids is empty (matching `ael check`).
        repo.spec(
            "changes/migrate_db.k",
            &kcl_change(
                r#"
change.Change("migrate_db") {
    title = "Migrate DB boundary"
    statement = "Temporarily waive legacy app -> db import while migrating."
    rationale = "Tracked DB boundary migration."
    base = "HEAD"
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("app")]
            reason = "Tracked migration"
        }
    ]
}
"#,
            ),
        );
        let after = engine.vet(&VetOptions::default()).unwrap();
        assert_eq!(
            after.failing_forbids.total, 0,
            "active Change waiver must suppress waived forbid in vet: {:?}",
            after.failing_forbids.items
        );
    }

    #[test]
    fn vet_flags_sibling_catchall_overlap_and_uses_per_edge_precision() {
        let repo = TestRepo::new();
        repo.with_kcl_mod("mixed_repo", &[]);
        repo.write("src/core/a.ts", "export const a = 1;\n");
        repo.write(
            "src/api/index.ts",
            "import { a } from '../core/a';\nexport const v = a;\n",
        );
        repo.write("native/b.h", "int b(void);\n");
        repo.write(
            "native/a.c",
            "#include \"b.h\"\nint a(void) { return b(); }\n",
        );
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("core") { title = "Core", statement = "Core TS." }
ael.Component("api") { title = "API", statement = "API TS." }
ael.Component("catchall") { title = "Catchall", statement = "Sibling catchall." }
ael.Component("native_a") { title = "Native A", statement = "C caller." }
ael.Component("native_b") { title = "Native B", statement = "C callee." }

impl.Bind(ref.component("core")) { owns = [impl.glob("src/core/**")] }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/api/**")] }
impl.Bind(ref.component("catchall")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("native_a")) { owns = [impl.glob("native/a.c")] }
impl.Bind(ref.component("native_b")) { owns = [impl.glob("native/b.h")] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine
            .vet(&VetOptions {
                git_window: 0,
                ..Default::default()
            })
            .unwrap();

        // Sibling `catchall` owning `src/**` overlaps `core` and `api` -> must be reported!
        assert_eq!(
            report.multi_owned_files, 2,
            "{:?}",
            report.multi_owned.items
        );
        assert!(
            report
                .multi_owned
                .items
                .iter()
                .any(|m| m.file == "src/core/a.ts"
                    && m.components.contains(&"catchall".to_string())
                    && m.components.contains(&"core".to_string())),
            "{:?}",
            report.multi_owned.items
        );

        // Per-edge precision: TS edge is "file-level", C edge is "file-level (direct-include on C)".
        let ts_edge = report
            .divergences
            .items
            .iter()
            .find(|e| e.from == "api" && e.to == "core")
            .expect("api -> core TS divergence");
        assert_eq!(ts_edge.precision, "file-level");

        let c_edge = report
            .divergences
            .items
            .iter()
            .find(|e| e.from == "native_a" && e.to == "native_b")
            .expect("native_a -> native_b C divergence");
        assert_eq!(c_edge.precision, "file-level (direct-include on C)");
    }

    #[test]
    fn vet_and_anchors_exclude_ignored_prod_files_and_include_non_indexed_tcl_tests() {
        let mut repo = TestRepo::new();
        repo.with_kcl_mod("c_slice", &[]);
        // Append `[ael] ignore` excluding `src/other.c`.
        let kcl_mod = std::fs::read_to_string(repo.root().join(".ael/kcl.mod")).unwrap();
        std::fs::write(
            repo.root().join(".ael/kcl.mod"),
            format!("{kcl_mod}\n[ael]\nignore = [\"src/other.c\"]\n"),
        )
        .unwrap();
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("comp_a") { title = "A", statement = "A component." }
impl.Bind(ref.component("comp_a")) { owns = [impl.glob("src/a.c")] }
"#),
        );
        for i in 0..6 {
            repo.write("src/a.c", &format!("int a(void) {{ return {i}; }}\n"));
            repo.write(
                "src/other.c",
                &format!("int other(void) {{ return {i}; }}\n"),
            );
            repo.write("tests/integration/a.tcl", &format!("test a_{i} {{}}\n"));
            repo.commit(&format!("commit {i}"));
        }

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine.vet(&VetOptions::default()).unwrap();
        assert!(
            report
                .prod_test_cochange
                .iter()
                .all(|row| row.test_file != "src/other.c"),
            "ignored production file must not appear as co-changed test: {:?}",
            report.prod_test_cochange
        );
        assert!(
            report
                .prod_test_cochange
                .iter()
                .any(|row| row.test_file == "tests/integration/a.tcl"),
            "non-indexed .tcl test must appear as co-changed test: {:?}",
            report.prod_test_cochange
        );

        let anchors = engine.scan_anchors("src/a.c", None, false, 300).unwrap();
        assert!(
            !anchors.contains("src/other.c"),
            "ignored production file must not appear in --anchors: {anchors}"
        );
        assert!(
            anchors.contains("tests/integration/a.tcl"),
            "non-indexed .tcl test must appear in --anchors: {anchors}"
        );
    }

    #[test]
    fn vet_catchall_detects_monorepo_container_roots_extension_globs_and_sibling_recursive_overlaps()
     {
        let repo = TestRepo::new();
        repo.with_kcl_mod("monorepo_catchall", &[]);
        repo.write("internal/root.go", "package internal\n");
        repo.write("internal/auth/auth.go", "package auth\n");
        repo.write("control-plane/internal/app.go", "package internal\n");
        repo.write("control-plane/internal/store/db.go", "package store\n");
        repo.write("src/root.go", "package src\n");
        repo.write("src/api/handler.go", "package api\n");
        repo.write("custom/deliverable/base.go", "package deliverable\n");
        repo.write("custom/deliverable/eng/run.go", "package eng\n");
        repo.write("ui/src/main.ts", "export const main = 1;\n");
        repo.write("ui/src/ael/client.ts", "export const client = 1;\n");
        repo.write("src/plugins/registry.ts", "export const reg = 1;\n");
        repo.write("src/plugins/oauth/mod.ts", "export const oauth = 1;\n");
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("go_internal") { title = "Internal", statement = "Top-level internal catchall." }
ael.Component("go_auth") { title = "Auth", parent = ref.component("go_internal"), statement = "Auth pkg." }
impl.Bind(ref.component("go_internal")) { owns = [impl.glob("internal/**")] }
impl.Bind(ref.component("go_auth")) { owns = [impl.glob("internal/auth/*.go")] }

ael.Component("cp_internal") { title = "Control Plane Internal", statement = "Nested container root catchall." }
ael.Component("cp_store") { title = "Control Plane Store", parent = ref.component("cp_internal"), statement = "Store pkg." }
impl.Bind(ref.component("cp_internal")) { owns = [impl.glob("control-plane/internal/**")] }
impl.Bind(ref.component("cp_store")) { owns = [impl.glob("control-plane/internal/store/*.go")] }

ael.Component("src_go") { title = "Src Go", statement = "Extension recursive catchall." }
ael.Component("src_api") { title = "Src API", parent = ref.component("src_go"), statement = "API pkg." }
impl.Bind(ref.component("src_go")) { owns = [impl.glob("src/**/*.go")] }
impl.Bind(ref.component("src_api")) { owns = [impl.glob("src/api/*.go")] }

ael.Component("deliverable_all") { title = "Deliverable", statement = "Sibling recursive catchall." }
ael.Component("deliverable_eng") { title = "Engineering", statement = "Independent sibling component." }
impl.Bind(ref.component("deliverable_all")) { owns = [impl.glob("custom/deliverable/**")] }
impl.Bind(ref.component("deliverable_eng")) { owns = [impl.glob("custom/deliverable/eng/*.go")] }

ael.Component("ui_shell") { title = "UI Shell", statement = "Single-segment root entrypoints." }
ael.Component("ui_ael") { title = "UI AEL", statement = "UI AEL slice." }
impl.Bind(ref.component("ui_shell")) { owns = [impl.glob("ui/src/*.ts")] }
impl.Bind(ref.component("ui_ael")) { owns = [impl.glob("ui/src/ael/**")] }

ael.Component("plugins") { title = "Plugins", statement = "Extensible plugin tree." }
ael.Component("oauth_plugin") { title = "OAuth Plugin", parent = ref.component("plugins"), statement = "OAuth child plugin." }
impl.Bind(ref.component("plugins")) { owns = [impl.glob("src/plugins/**")] }
impl.Bind(ref.component("oauth_plugin")) { owns = [impl.glob("src/plugins/oauth/**")] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine
            .vet(&VetOptions {
                git_window: 0,
                ..Default::default()
            })
            .unwrap();

        let flagged: std::collections::BTreeSet<(String, String)> = report
            .advisories
            .iter()
            .filter_map(|advisory| match advisory {
                super::DepthAdvisory::CatchallComponent { entity, glob } => {
                    Some((entity.id.as_str().to_owned(), glob.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            flagged,
            std::collections::BTreeSet::from([
                ("go_internal".to_owned(), "internal/**".to_owned()),
                (
                    "cp_internal".to_owned(),
                    "control-plane/internal/**".to_owned()
                ),
                ("src_go".to_owned(), "src/**/*.go".to_owned()),
                (
                    "deliverable_all".to_owned(),
                    "custom/deliverable/**".to_owned()
                ),
            ]),
            "unexpected catchall advisories: {:?}",
            report.advisories
        );
    }
}
