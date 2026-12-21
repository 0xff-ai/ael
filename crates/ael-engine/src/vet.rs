//! Compare the spec with live imports and Git co-change and flag modeling issues.

mod evidence;
mod obligations;
mod surfaces;
use ael_model::views::contract::UnverifiedGap;
pub use evidence::{FileEvidence, Question};
pub use obligations::{
    EvidencePrecision, ObligationCodeAnchor, ObligationRow, ObligationStatus,
    ObligationVerifierKind, ObligationVerifierRow, RealizerCoverageSummary, RealizerEvidenceRow,
};
pub use surfaces::{SurfaceCandidateRow, SurfaceGroupRow, SurfaceTier};

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::model::ImportRoute;
use ael_ast::paths::dir_of;
use ael_ast::{IgnoreFilter, SymbolIndex, normalize_repo_path};
use ael_model::{EntityKey, EntityKind, Graph, Pinfile, Workspace};
use itertools::Itertools as _;
use serde::{Deserialize, Serialize};

use crate::bound::BoundWorkspace;
use crate::error::{EngineError, EngineResult};
use crate::fidelity::IndexFidelity;
use crate::git::{DEFAULT_GIT_WINDOW, GitBehaviorReport, GitHistoryStatus};
use crate::ignore::is_cochanged_test_candidate;
use crate::shell::quote;

/// Default row cap per ranked section in `ael vet`.
pub const DEFAULT_VET_LIMIT: usize = 20;

/// Valid `--section` values for `ael vet`.
pub const VET_SECTIONS: &[&str] = &[
    "obligations",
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
    "surfaces",
];

/// Options controlling `Engine::vet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VetOptions {
    /// Select compact Markdown previews. Structured reports retain complete groups.
    pub compact: bool,
    pub components: Vec<String>,
    pub section: Option<String>,
    #[serde(default)]
    pub statuses: Vec<ObligationStatus>,
    pub offset: usize,
    pub limit: usize,
    pub git_window: usize,
    #[serde(default)]
    pub changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<crate::git::GitRev>,
}

impl Default for VetOptions {
    fn default() -> Self {
        Self {
            compact: false,
            components: Vec::new(),
            section: None,
            statuses: Vec::new(),
            offset: 0,
            limit: DEFAULT_VET_LIMIT,
            git_window: DEFAULT_GIT_WINDOW,
            changed: false,
            base: None,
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

/// Unowned production files rolled up by directory prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UnownedPrefixRow {
    pub prefix: String,
    pub file_count: usize,
    pub samples: Vec<String>,
}

/// Production file matched by more than one component's `code` globs.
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

fn catchall_root_prefix(glob: &str) -> Option<&str> {
    let glob = glob.trim_start_matches("./");
    ["", "src/", "lib/", "pkg/", "crates/", "packages/", "app/"]
        .into_iter()
        .find(|prefix| matches!(glob.strip_prefix(prefix), Some("*" | "**")))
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
            "Reported when a top-level internal component owns a catch-all glob such as `*`, `**` or `src/**` while another component owns narrower paths beneath it.",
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
            if entity
                .as_component()
                .is_some_and(|comp| comp.parent.is_none() && !comp.external)
            {
                for glob in graph.owned_globs(&entity.key) {
                    let Some(root_prefix) = catchall_root_prefix(glob) else {
                        continue;
                    };
                    let has_narrower_other = graph.entities.values().any(|other| {
                        other.key != entity.key
                            && other.as_component().is_some_and(|c| !c.external)
                            && graph.owned_globs(&other.key).iter().any(|other_glob| {
                                let trimmed = other_glob.trim_start_matches("./");
                                trimmed.starts_with(root_prefix)
                                    && catchall_root_prefix(trimmed) != Some(root_prefix)
                            })
                    });
                    if has_narrower_other {
                        advisories.push(Self::CatchallComponent {
                            entity: entity.key.clone(),
                            glob: glob.to_owned(),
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

/// Section dependencies are shared by the request planner, collectors and wire projection.
pub(crate) struct VetPlan<'a> {
    selected: Option<&'a str>,
}

impl VetPlan<'_> {
    fn includes(&self, section: &str) -> bool {
        self.selected
            .is_none_or(|s| s == section || (s == "coverage" && section == "multi-owned"))
    }

    fn imports(&self) -> bool {
        matches!(
            self.selected,
            None | Some(
                "agreements" | "divergences" | "absences" | "one-way" | "cochange" | "cohesion"
            )
        )
    }
}

impl VetOptions {
    /// Apply section selection before the session reads Git history or computes changed entities.
    pub(crate) fn planned(&self) -> EngineResult<Self> {
        let plan = VetPlan {
            selected: self
                .section
                .as_deref()
                .map(normalize_vet_section)
                .transpose()?,
        };
        let mut opts = self.clone();
        if !plan.includes("cochange") {
            opts.git_window = 0;
        }
        opts.changed &= plan.includes("obligations");
        Ok(opts)
    }
}

// Keep the engine's directly accessible pages and the optional wire fields in one
// declaration. Presence depends on the plan, never on a page's length or count.
macro_rules! vet_report {
    ($($section:literal => { $($field:ident: $ty:ty),+ $(,)? }),+ $(,)?) => {
        #[derive(Debug, Clone, Default, PartialEq, Deserialize, schemars::JsonSchema)]
        #[schemars(with = "VetReportWire<'static>")]
        pub struct VetReport {
            pub empty_spec: bool,
            pub has_c_files: bool,
            pub component_count: usize,
            pub ignored_files: usize,
            #[serde(default)]
            pub focus_components: Vec<String>,
            pub selected_section: Option<String>,
            pub fidelity: Option<IndexFidelity>,
            $($(#[serde(default)] pub $field: $ty,)+)+
        }

        #[derive(Serialize, schemars::JsonSchema)]
        #[schemars(rename = "VetReport")]
        struct VetReportWire<'a> {
            empty_spec: bool,
            has_c_files: bool,
            component_count: usize,
            ignored_files: usize,
            #[serde(skip_serializing_if = "<[String]>::is_empty")]
            focus_components: &'a [String],
            #[serde(skip_serializing_if = "Option::is_none")]
            selected_section: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            fidelity: Option<&'a IndexFidelity>,
            $($(#[serde(skip_serializing_if = "Option::is_none")] $field: Option<&'a $ty>,)+)+
        }

        impl Serialize for VetReport {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let plan = VetPlan { selected: self.selected_section.as_deref() };
                VetReportWire {
                    empty_spec: self.empty_spec,
                    has_c_files: self.has_c_files,
                    component_count: self.component_count,
                    ignored_files: self.ignored_files,
                    focus_components: &self.focus_components,
                    selected_section: plan.selected,
                    fidelity: self.fidelity.as_ref(),
                    $($($field: plan.includes($section).then_some(&self.$field),)+)+
                }.serialize(serializer)
            }
        }
    };
}

vet_report! {
    "obligations" => {
        obligations: PagedSection<ObligationRow>,
        status_counts: BTreeMap<ObligationStatus, usize>,
        precision_counts: BTreeMap<EvidencePrecision, usize>,
        omitted_status_counts: BTreeMap<ObligationStatus, usize>,
    },
    "surfaces" => {
        surfaces: PagedSection<SurfaceGroupRow>,
        surfaces_candidate_count: usize,
        surfaces_unbindable_count: usize,
    },
    "gaps" => { gaps: PagedSection<UnverifiedGap> },
    "questions" => { questions: PagedSection<Question>, advisories: Vec<DepthAdvisory> },
    "evidence" => { evidence: PagedSection<FileEvidence> },
    "coverage" => {
        owned_files: usize,
        unowned_files: usize,
        unowned_prefixes: PagedSection<UnownedPrefixRow>,
    },
    "multi-owned" => { multi_owned_files: usize, multi_owned: PagedSection<MultiOwnedFile> },
    "agreements" => { agreements: PagedSection<VetEdgeRow> },
    "divergences" => { divergences: PagedSection<VetEdgeRow> },
    "absences" => { absences: PagedSection<DeclaredEdgeRow> },
    "failing-forbids" => { failing_forbids: PagedSection<FailingForbidRow> },
    "one-way" => { one_way_edges: PagedSection<VetEdgeRow> },
    "cochange" => {
        git: GitHistoryStatus,
        cross_boundary_cochange: PagedSection<CrossBoundaryCoChangeRow>,
        prod_test_cochange: Vec<ProdTestCoChangeRow>,
    },
    "cohesion" => { cohesion: PagedSection<ComponentCohesionRow>, cycles: Vec<ComponentCycle> },
}

/// Normalize and validate `--section` for `ael vet`.
pub fn normalize_vet_section(raw: &str) -> EngineResult<&'static str> {
    let normalized = raw.trim().to_ascii_lowercase();
    let name = match normalized.as_str() {
        "claims" => "obligations",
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

pub(crate) fn file_pair(a: &str, b: &str) -> (String, String) {
    (a.min(b).to_owned(), a.max(b).to_owned())
}

/// Directed edges between internal nodes only. Both report types use the
/// same graph for cycle membership, edge counts and fan-in/fan-out.
pub(crate) struct DependencyGraph<'a>(petgraph::graphmap::DiGraphMap<&'a str, ()>);

impl<'a> DependencyGraph<'a> {
    pub fn new(
        nodes: &'a BTreeSet<String>,
        edges: impl Iterator<Item = &'a (String, String)>,
    ) -> Self {
        let mut graph = petgraph::graphmap::DiGraphMap::new();
        for (from, to) in edges {
            if nodes.contains(from) && nodes.contains(to) {
                graph.add_edge(from.as_str(), to.as_str(), ());
            }
        }
        Self(graph)
    }

    pub fn degrees(&self, node: &'a str) -> (usize, usize) {
        (
            self.0.neighbors_directed(node, petgraph::Incoming).count(),
            self.0.neighbors(node).count(),
        )
    }

    pub fn cycles(&self) -> Vec<(Vec<String>, usize)> {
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

#[derive(Default)]
struct DirectEdgeAcc {
    files: BTreeSet<String>,
    samples: Vec<String>,
    has_transitive_includes: bool,
}

impl DirectEdgeAcc {
    fn row(&self, from: &str, to: &str, transitive: usize) -> VetEdgeRow {
        VetEdgeRow {
            from: from.to_owned(),
            to: to.to_owned(),
            importing_files: self.files.len(),
            transitive,
            samples: self.samples.clone(),
            precision: EdgePrecision::for_c_presence(self.has_transitive_includes),
        }
    }
}

fn compare_observed_edges(a: &VetEdgeRow, b: &VetEdgeRow) -> std::cmp::Ordering {
    Reverse(a.importing_files)
        .cmp(&Reverse(b.importing_files))
        .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
}

#[derive(Clone)]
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
        Ok(Self {
            command: "ael vet",
            selected,
            offset: opts.offset,
            limit: opts.limit,
            extra_flags,
        })
    }

    fn for_cochange(&self, opts: &VetOptions) -> Self {
        let mut pages = self.clone();
        if opts.git_window != DEFAULT_GIT_WINDOW {
            pages
                .extra_flags
                .push_str(&format!(" --git-window {}", opts.git_window));
        }
        pages
    }

    fn for_obligations(&self, opts: &VetOptions) -> Self {
        let mut pages = self.clone();
        let extra_flags = &mut pages.extra_flags;
        for status in &opts.statuses {
            extra_flags.push_str(" --status ");
            extra_flags.push_str(match status {
                ObligationStatus::Broken => "broken",
                ObligationStatus::Missing => "missing",
                ObligationStatus::GapDeclared => "gap-declared",
                ObligationStatus::Partial => "partial",
                ObligationStatus::Indirect => "indirect",
                ObligationStatus::BroadOnly => "broad-only",
                ObligationStatus::Linked => "linked",
            });
        }
        if opts.changed {
            extra_flags.push_str(" --changed");
            if let Some(base) = &opts.base {
                extra_flags.push_str(" --base ");
                extra_flags.push_str(&quote(base.as_str()));
            }
        }
        pages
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

fn has_transitive_includes(index: &SymbolIndex) -> bool {
    index.indexed_languages().iter().any(|&lang| {
        ael_langs::builtins()
            .meta_expect(lang)
            .capabilities
            .has_transitive_includes
    })
}

#[derive(Default)]
struct ObservedImports {
    direct_edges: BTreeMap<(String, String), DirectEdgeAcc>,
    transitive_only: BTreeMap<(String, String), BTreeSet<String>>,
    direct_file_links: BTreeSet<(String, String)>,
    internal_edges_by_comp: BTreeMap<String, usize>,
    external_edges_by_comp: BTreeMap<String, usize>,
}

impl ObservedImports {
    fn collect(bound: &BoundWorkspace<'_>, plan: &VetPlan<'_>) -> Self {
        let index = bound.index();
        let mut observed = Self::default();
        let parsed_files: Vec<&str> = index.parsed_files().collect();
        let resolve_file = |file: &str| {
            let has_transitive_includes = ael_langs::builtins()
                .language_for_path(Path::new(file))
                .is_some_and(|meta| meta.capabilities.has_transitive_includes);
            let src_owners: Vec<&str> = bound
                .primary_file_components(file)
                .into_iter()
                .map(|k| k.id.as_str())
                .collect();
            let mut links = Vec::new();
            let mut span_hits = Vec::new();
            for span in index.file_imports(file) {
                let resolution = index.resolve_import(span);
                let mut direct_target_comps: BTreeSet<&str> = if plan.selected == Some("cochange") {
                    BTreeSet::new()
                } else {
                    bound
                        .project_external_imports(resolution.direct_external(span))
                        .into_keys()
                        .map(|key| key.id.as_str())
                        .collect()
                };
                let mut transitive_target_comps: BTreeSet<&str> = BTreeSet::new();

                for (target, route) in resolution.reachable_files(span) {
                    let target_file = normalize_repo_path(&target.file);
                    if target_file == file {
                        continue;
                    }
                    let is_transitive_c = route == ImportRoute::TransitiveInclude;
                    if plan.includes("cochange") && !is_transitive_c {
                        links.push(file_pair(file, &target_file));
                    }
                    if plan.selected == Some("cochange") {
                        continue;
                    }
                    let dst_owners = bound.primary_file_components(&target_file);
                    if dst_owners.is_empty() {
                        continue;
                    }
                    for dst in dst_owners {
                        if is_transitive_c {
                            transitive_target_comps.insert(dst.id.as_str());
                        } else {
                            direct_target_comps.insert(dst.id.as_str());
                        }
                    }
                }
                if !src_owners.is_empty()
                    && (!direct_target_comps.is_empty() || !transitive_target_comps.is_empty())
                {
                    span_hits.push((
                        span.start_line(),
                        direct_target_comps,
                        transitive_target_comps,
                    ));
                }
            }
            (has_transitive_includes, src_owners, links, span_hits)
        };
        let per_file = crate::maybe_par_map(&parsed_files, |&file| (file, resolve_file(file)));

        for (file, (has_transitive_includes, src_owners, links, span_hits)) in per_file {
            observed.direct_file_links.extend(links);
            for (line, direct_target_comps, transitive_target_comps) in span_hits {
                for &src_id in &src_owners {
                    for &dst_id in &direct_target_comps {
                        if plan.includes("cohesion") {
                            let counts = if dst_id == src_id {
                                &mut observed.internal_edges_by_comp
                            } else {
                                &mut observed.external_edges_by_comp
                            };
                            *counts.entry(src_id.to_owned()).or_insert(0) += 1;
                        }
                        if dst_id == src_id {
                            continue;
                        }
                        let entry = observed
                            .direct_edges
                            .entry((src_id.to_owned(), dst_id.to_owned()))
                            .or_default();
                        if plan.selected == Some("cohesion") {
                            continue;
                        }
                        entry.files.insert(file.to_owned());
                        entry.has_transitive_includes |= has_transitive_includes;
                        let sample = format!("{file}:{line}");
                        if entry.samples.len() < 3 && !entry.samples.contains(&sample) {
                            entry.samples.push(sample);
                        }
                    }
                    for &dst_id in &transitive_target_comps {
                        if dst_id != src_id && !direct_target_comps.contains(dst_id) {
                            observed
                                .transitive_only
                                .entry((src_id.to_owned(), dst_id.to_owned()))
                                .or_default()
                                .insert(file.to_owned());
                        }
                    }
                }
            }
        }

        observed
    }
}

fn focused_subjects<'a>(graph: &'a Graph, focus: &BTreeSet<String>) -> BTreeSet<&'a EntityKey> {
    if focus.is_empty() {
        graph.entities.keys().collect()
    } else {
        graph.applicable_subjects(graph.entities.keys().filter(|key| {
            graph
                .owning_component(key)
                .is_some_and(|owner| focus.contains(owner.id.as_str()))
        }))
    }
}

fn failing_forbids(
    ws: &Workspace,
    bound: &BoundWorkspace<'_>,
    touches_focus: impl Fn(&str, &str) -> bool,
) -> Vec<FailingForbidRow> {
    // Failing `forbids` (exact `ael check` semantics including active `Change` waivers!).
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

    failing_forbids
}

impl VetReport {
    /// Build a vet report for an empty workspace (zero `.k` files or zero entities).
    pub(crate) fn build_empty_with_assets(
        index: &SymbolIndex,
        assets: Vec<&str>,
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
        let plan = VetPlan {
            selected: pages.selected,
        };
        let mut report = Self {
            empty_spec: true,
            has_c_files: has_transitive_includes(index),
            ignored_files,
            selected_section: pages.selected.map(str::to_owned),
            ..Self::default()
        };
        if plan.includes("obligations") {
            report.set_obligations(&pages, Vec::new());
        }
        if plan.includes("cochange") {
            report.git = git.status.clone();
        }
        if plan.includes("coverage") {
            let unowned = index
                .parsed_files()
                .chain(assets)
                .map(str::to_owned)
                .collect_vec();
            report.unowned_files = unowned.len();
            report.unowned_prefixes = pages.page("coverage", rollup_unowned_prefixes(&unowned));
        }
        Ok(report)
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
        Self::build_with_pin(
            ws,
            bound,
            index,
            custom_ignore,
            ignored_files,
            git,
            None,
            opts,
        )
    }

    /// Build a live reflexion report with optional pin state for obligation pin-drift reporting.
    #[allow(clippy::too_many_arguments)]
    pub fn build_with_pin(
        ws: &Workspace,
        bound: &BoundWorkspace<'_>,
        index: &SymbolIndex,
        custom_ignore: &IgnoreFilter,
        ignored_files: usize,
        git: &GitBehaviorReport,
        pin: Option<&Pinfile>,
        opts: &VetOptions,
    ) -> EngineResult<Self> {
        Self::build_with_pin_and_touched(
            ws,
            bound,
            index,
            custom_ignore,
            ignored_files,
            git,
            pin,
            opts,
            None,
        )
    }

    /// Build a live reflexion report with optional touched-entity filtering (`--changed`).
    #[allow(clippy::too_many_arguments)]
    pub fn build_with_pin_and_touched(
        ws: &Workspace,
        bound: &BoundWorkspace<'_>,
        index: &SymbolIndex,
        custom_ignore: &IgnoreFilter,
        ignored_files: usize,
        git: &GitBehaviorReport,
        pin: Option<&Pinfile>,
        opts: &VetOptions,
        touched: Option<&BTreeSet<EntityKey>>,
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

        let pages = SectionPages::for_vet(opts)?;
        let plan = VetPlan {
            selected: pages.selected,
        };
        let needs_owners =
            plan.includes("multi-owned") || plan.includes("cohesion") || plan.includes("cochange");
        let assets = if needs_owners {
            bound.tracked_asset_files(
                &ws.settings.track_assets,
                &IgnoreFilter::new(ws.settings.ignore.clone()),
            )?
        } else {
            Vec::new()
        };
        if graph.entities.is_empty() {
            return Self::build_empty_with_assets(index, assets, ignored_files, git, opts);
        }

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

        let mut report = Self {
            has_c_files: has_transitive_includes(index),
            component_count: component_keys.len(),
            ignored_files,
            selected_section: plan.selected.map(str::to_owned),
            focus_components: focus_set.iter().cloned().collect(),
            ..Self::default()
        };
        if plan.includes("surfaces") {
            let collection = surfaces::collect_surfaces(bound, custom_ignore, &focus_set);
            (
                report.surfaces,
                report.surfaces_unbindable_count,
                report.surfaces_candidate_count,
            ) = surfaces::build_surfaces_page(index, collection, &pages, opts.compact);
        }
        if plan.includes("obligations") {
            let rows =
                obligations::collect_obligations(bound, pin, &focus_set, &opts.statuses, touched);
            report.set_obligations(&pages.for_obligations(opts), rows);
        }
        if plan.selected == Some("gaps") {
            report.gaps = pages.page(
                "gaps",
                UnverifiedGap::collect(graph, focused_subjects(graph, &focus_set)),
            );
        } else if plan.includes("questions") || plan.includes("evidence") {
            let review = evidence::Review::collect(bound, &focus_set, plan.includes("questions"));
            if plan.includes("gaps") {
                report.gaps = pages.page("gaps", review.gaps);
            }
            if plan.includes("questions") {
                report.questions = pages.page("questions", review.questions);
                report.advisories = review.advisories;
            }
            if plan.includes("evidence") {
                report.evidence = pages.page("evidence", review.evidence);
            }
        }
        // Helper for `--component` focus filter: include rows touching any focused component.
        let touches_focus = |from: &str, to: &str| -> bool {
            focus_set.is_empty() || focus_set.contains(from) || focus_set.contains(to)
        };
        if plan.includes("failing-forbids") {
            report.failing_forbids =
                pages.page("failing-forbids", failing_forbids(ws, bound, touches_focus));
        }
        let mut file_owners = BTreeMap::new();
        let mut primary_owned_counts = BTreeMap::new();
        if needs_owners {
            // Precompute component ancestors so parent/child nesting is distinguished from
            // genuinely ambiguous sibling overlaps in `multi_owned`.
            let ancestors_by_comp: BTreeMap<EntityKey, BTreeSet<EntityKey>> = component_keys
                .values()
                .filter(|_| plan.includes("multi-owned"))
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

            let mut owned_files = 0usize;
            let mut unowned_list = Vec::new();
            let mut multi_owned_all = Vec::new();
            let tracked_files: BTreeSet<&str> = index.parsed_files().chain(assets).collect();
            for file in tracked_files {
                let owners: Vec<String> = bound
                    .primary_file_components(file)
                    .into_iter()
                    .map(|k| k.id.as_str().to_owned())
                    .collect();
                if owners.is_empty() {
                    if plan.includes("coverage") {
                        unowned_list.push(file.to_owned());
                    }
                    continue;
                }
                owned_files += 1;
                if plan.includes("cohesion") {
                    for owner in &owners {
                        *primary_owned_counts.entry(owner.clone()).or_insert(0) += 1;
                    }
                }
                if plan.includes("multi-owned") {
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
                }
                if plan.includes("cochange") {
                    file_owners.insert(file, owners[0].clone());
                }
            }

            if plan.includes("coverage") {
                report.owned_files = owned_files;
                report.unowned_files = unowned_list.len();
                report.unowned_prefixes =
                    pages.page("coverage", rollup_unowned_prefixes(&unowned_list));
            }
            if plan.includes("multi-owned") {
                report.multi_owned_files = multi_owned_all.len();
                report.multi_owned = pages.page("multi-owned", multi_owned_all);
            }
        }
        if !plan.imports() {
            return Ok(report);
        }

        // Declared `uses` edges (with purpose).
        let mut declared_uses: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
        if plan.selected != Some("cochange") {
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
        }
        let ObservedImports {
            direct_edges,
            transitive_only,
            direct_file_links,
            internal_edges_by_comp,
            external_edges_by_comp,
        } = ObservedImports::collect(bound, &plan);
        // Agreements, Divergences, Absences.
        let mut agreements = Vec::new();
        let mut divergences = Vec::new();
        let mut absences = Vec::new();

        if plan.includes("agreements") || plan.includes("absences") {
            for ((from, to), purpose) in &declared_uses {
                if !touches_focus(from, to) {
                    continue;
                }
                let transitive = transitive_only
                    .get(&(from.clone(), to.clone()))
                    .map_or(0, BTreeSet::len);
                if let Some(acc) = direct_edges.get(&(from.clone(), to.clone())) {
                    if plan.includes("agreements") {
                        agreements.push(acc.row(from, to, transitive));
                    }
                } else if plan.includes("absences") {
                    absences.push(DeclaredEdgeRow {
                        from: from.clone(),
                        to: to.clone(),
                        transitive,
                        purpose: purpose.clone(),
                    });
                }
            }
        }
        if plan.includes("divergences") || plan.includes("one-way") {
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
        }
        agreements.sort_by(compare_observed_edges);
        divergences.sort_by(compare_observed_edges);

        if plan.includes("one-way") {
            // Neutral one-way edges (internal components only — external deps are leaf packages).
            let one_way_edges = divergences
                .iter()
                .filter(|edge| {
                    !external_components.contains(&edge.from)
                        && !external_components.contains(&edge.to)
                        && !direct_edges.contains_key(&(edge.to.clone(), edge.from.clone()))
                })
                .cloned()
                .collect();

            report.one_way_edges = pages.page("one-way", one_way_edges);
        }
        if plan.includes("agreements") {
            report.agreements = pages.page("agreements", agreements);
        }
        if plan.includes("absences") {
            report.absences = pages.page("absences", absences);
        }
        if plan.includes("divergences") {
            report.divergences = pages.page("divergences", divergences);
        }
        if plan.includes("cochange") {
            // Cross-boundary Git co-change (prod-to-prod + prod-to-test).
            let mut cross_boundary_cochange = Vec::new();
            let mut prod_test_by_comp: BTreeMap<String, Vec<ProdTestCoChangeRow>> = BTreeMap::new();
            if git.status.has_usable_history() {
                for pair in &git.cochanges {
                    let a_is_prod = index.contains_file(&pair.file_a);
                    let b_is_prod = index.contains_file(&pair.file_b);
                    if a_is_prod && b_is_prod {
                        let owners_a = file_owners.get(pair.file_a.as_str());
                        let owners_b = file_owners.get(pair.file_b.as_str());
                        if let (Some(comp_a), Some(comp_b)) = (owners_a, owners_b)
                            && comp_a != comp_b
                            && touches_focus(comp_a, comp_b)
                        {
                            let file_key = file_pair(&pair.file_a, &pair.file_b);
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
                    } else if a_is_prod != b_is_prod {
                        let (prod, test) = if a_is_prod {
                            (&pair.file_a, &pair.file_b)
                        } else {
                            (&pair.file_b, &pair.file_a)
                        };
                        if is_cochanged_test_candidate(test, custom_ignore, index)
                            && let Some(comp) = file_owners.get(prod.as_str())
                            && (focus_set.is_empty() || focus_set.contains(comp))
                        {
                            prod_test_by_comp.entry(comp.clone()).or_default().push(
                                ProdTestCoChangeRow {
                                    component: comp.clone(),
                                    prod_file: prod.clone(),
                                    test_file: test.clone(),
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

            report.git = git.status.clone();
            report.cross_boundary_cochange = pages
                .for_cochange(opts)
                .page("cochange", cross_boundary_cochange);
            report.prod_test_cochange = prod_test_cochange;
        }
        if plan.includes("cohesion") {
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

            // Component cohesion, fan-in/fan-out, instability, and Tarjan SCC cycles (internal only).
            let dependencies = DependencyGraph::new(&internal_components, direct_edges.keys());
            let mut cycle_members: BTreeSet<String> = BTreeSet::new();
            let mut cycles = Vec::new();
            for (scc, crossing_edges) in dependencies.cycles() {
                if !focus_set.is_empty() && !scc.iter().any(|c| focus_set.contains(c)) {
                    continue;
                }
                cycle_members.extend(scc.iter().cloned());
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
                let (fan_in, fan_out) = dependencies.degrees(id);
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

            report.cohesion = pages.page("cohesion", cohesion_rows);
            report.cycles = cycles;
        }
        Ok(report)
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

impl.Bind(ref.component("app")) { code = [impl.glob("src/app/**")] }
impl.Bind(ref.component("umbrella")) { code = [impl.glob("src/umbrella/**")] }
impl.Bind(ref.component("base")) { code = [impl.glob("src/base/**")] }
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

impl.Bind(ref.component("app")) { code = [impl.glob("src/app/**")] }
impl.Bind(ref.component("umbrella")) { code = [impl.glob("src/umbrella/**")] }
impl.Bind(ref.component("base")) { code = [impl.glob("src/base/**")] }
"#),
        );
        let second = engine.vet(&VetOptions::default()).unwrap();
        assert_eq!(second.agreements.items.len(), 2);
    }

    #[test]
    fn vet_keeps_declared_one_way_uses_edges_out_of_neutral_one_way_edges() {
        let repo = TestRepo::non_git();
        repo.write(
            "src/a/main.ts",
            "import { b } from '../b/b';\nimport { c } from '../c/c';\nexport const a = b + c;\n",
        )
        .write("src/b/b.ts", "export const b = 1;\n")
        .write("src/c/c.ts", "export const c = 2;\n");
        init_workspace_with_auto_ignores(repo.root(), Some("oneway_demo"), &[], &[]).unwrap();
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("a") {
    title = "A"
    statement = "Declares use of B only."
    uses = [ref.component("b")]
}
ael.Component("b") { title = "B", statement = "B module." }
ael.Component("c") { title = "C", statement = "C module." }

impl.Bind(ref.component("a")) { code = [impl.glob("src/a/**")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/b/**")] }
impl.Bind(ref.component("c")) { code = [impl.glob("src/c/**")] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine
            .vet(&VetOptions {
                git_window: 0,
                ..Default::default()
            })
            .unwrap();

        // `a -> b` is declared and observed: an agreement, not a neutral one-way edge.
        assert!(
            report
                .agreements
                .items
                .iter()
                .any(|row| row.from == "a" && row.to == "b"),
            "declared a -> b must be an agreement: {:?}",
            report.agreements.items
        );
        assert!(
            !report
                .one_way_edges
                .items
                .iter()
                .any(|row| row.from == "a" && row.to == "b"),
            "declared a -> b must not be a neutral one-way edge: {:?}",
            report.one_way_edges.items
        );
        // `a -> c` is observed but undeclared: still a neutral one-way edge.
        assert!(
            report
                .one_way_edges
                .items
                .iter()
                .any(|row| row.from == "a" && row.to == "c"),
            "undeclared a -> c must stay a neutral one-way edge: {:?}",
            report.one_way_edges.items
        );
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

impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("util")) { code = [impl.glob("src/util/**")] }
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

impl.Bind(ref.component("app")) { code = [impl.glob("src/app/**")] }
impl.Bind(ref.component("db")) { code = [impl.glob("src/db/**")] }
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

impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
impl.Bind(ref.component("catchall")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("native_a")) { code = [impl.glob("native/a.c")] }
impl.Bind(ref.component("native_b")) { code = [impl.glob("native/b.h")] }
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
impl.Bind(ref.component("comp_a")) { code = [impl.glob("src/a.c")] }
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
}
