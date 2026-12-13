//! Live reflexion-model reconciliation (`ael reconcile`) comparing any compiling `.ael/` draft
//! against live AST imports and Git co-change.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::paths::dir_of;
use ael_ast::{IgnoreFilter, LanguageId, SymbolIndex, normalize_repo_path};
use ael_model::views::{DependencyDto, DependencyUsage};
use ael_model::{EntityKey, EntityKind, Workspace};
use askama::Template;
use itertools::Itertools as _;
use serde::{Deserialize, Serialize};

use crate::bound::{BoundWorkspace, ImportPrecedence};
use crate::error::{EngineError, EngineResult};
use crate::git::{DEFAULT_GIT_WINDOW, GitBehaviorReport, GitHistoryStatus};
use crate::ignore::is_cochanged_test_candidate;
use crate::shell::quote;

/// Default row cap per ranked section in `ael reconcile`.
pub const DEFAULT_RECONCILE_LIMIT: usize = 20;

/// Valid `--section` values for `ael reconcile`.
pub const RECONCILE_SECTIONS: &[&str] = &[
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

/// Options controlling `Engine::reconcile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileOptions {
    pub components: Vec<String>,
    pub section: Option<String>,
    pub offset: usize,
    pub limit: usize,
    pub git_window: usize,
}

impl Default for ReconcileOptions {
    fn default() -> Self {
        Self {
            components: Vec::new(),
            section: None,
            offset: 0,
            limit: DEFAULT_RECONCILE_LIMIT,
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
        let items: Vec<T> = if limit == 0 {
            all.into_iter().skip(start).collect()
        } else {
            all.into_iter().skip(start).take(limit).collect()
        };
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
pub struct ReconcileEdgeRow {
    pub from: String,
    pub to: String,
    pub importing_files: usize,
    #[serde(default)]
    pub transitive: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<String>,
    pub precision: EdgePrecision,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(flatten)]
    pub usage: DependencyUsage,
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
    #[serde(flatten)]
    pub usage: DependencyUsage,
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

/// Full structured report for `ael reconcile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ReconcileReport {
    pub empty_spec: bool,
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
    pub agreements: PagedSection<ReconcileEdgeRow>,
    pub divergences: PagedSection<ReconcileEdgeRow>,
    pub absences: PagedSection<DeclaredEdgeRow>,
    pub failing_forbids: PagedSection<FailingForbidRow>,
    pub one_way_edges: PagedSection<ReconcileEdgeRow>,
    pub cross_boundary_cochange: PagedSection<CrossBoundaryCoChangeRow>,
    pub prod_test_cochange: Vec<ProdTestCoChangeRow>,
    pub cohesion: PagedSection<ComponentCohesionRow>,
    pub cycles: Vec<ComponentCycle>,
}

/// Normalize and validate `--section` for `ael reconcile`.
pub fn normalize_reconcile_section(raw: &str) -> EngineResult<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "coverage" => Ok("coverage"),
        "multi-owned" | "multi_owned" => Ok("multi-owned"),
        "agreements" => Ok("agreements"),
        "divergences" => Ok("divergences"),
        "absences" => Ok("absences"),
        "failing-forbids" | "forbids" | "failing_forbids" => Ok("failing-forbids"),
        "one-way" | "one_way" | "one-way-edges" => Ok("one-way"),
        "cochange" | "co-change" => Ok("cochange"),
        "cohesion" => Ok("cohesion"),
        other => Err(EngineError::InvalidInput(format!(
            "unknown --section `{other}`; expected one of: {}",
            RECONCILE_SECTIONS.join(", ")
        ))),
    }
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

fn format_extra_flags(opts: &ReconcileOptions) -> String {
    let mut out = String::new();
    for cmp in &opts.components {
        out.push_str(" --component ");
        out.push_str(&quote(cmp));
    }
    if opts.git_window != DEFAULT_GIT_WINDOW {
        out.push_str(&format!(" --git-window {}", opts.git_window));
    }
    out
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

impl ReconcileReport {
    /// Build a reconcile report for an empty workspace (zero `.k` files or zero entities).
    pub fn build_empty(
        index: &SymbolIndex,
        ignored_files: usize,
        git: &GitBehaviorReport,
        opts: &ReconcileOptions,
    ) -> EngineResult<Self> {
        let selected_section = opts
            .section
            .as_deref()
            .map(normalize_reconcile_section)
            .transpose()?
            .map(str::to_owned);
        if !opts.components.is_empty() {
            return Err(EngineError::InvalidInput(format!(
                "unknown --component `{}`: workspace has no declared components yet",
                opts.components[0]
            )));
        }
        let unowned: Vec<String> = index.parsed_files().map(str::to_owned).collect();
        let unowned_count = unowned.len();
        let has_c_files = index.indexed_languages().contains(&LanguageId::C);
        let extra = format_extra_flags(opts);
        let offset = if selected_section.as_deref() == Some("coverage") {
            opts.offset
        } else {
            0
        };
        Ok(Self {
            empty_spec: true,
            has_c_files,
            component_count: 0,
            owned_files: 0,
            unowned_files: unowned_count,
            multi_owned_files: 0,
            ignored_files,
            git: git.status.clone(),
            focus_components: Vec::new(),
            selected_section,
            unowned_prefixes: PagedSection::paginate(
                rollup_unowned_prefixes(&unowned),
                offset,
                opts.limit,
                "coverage",
                "ael reconcile",
                &extra,
            ),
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
        opts: &ReconcileOptions,
    ) -> EngineResult<Self> {
        let graph = &ws.graph;
        let selected_section = opts
            .section
            .as_deref()
            .map(normalize_reconcile_section)
            .transpose()?
            .map(str::to_owned);

        // Collect all declared components, separating internal vs external components.
        let mut all_components: BTreeSet<String> = BTreeSet::new();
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
                all_components.insert(id.clone());
                component_keys.insert(id, entity.key.clone());
            }
        }

        if all_components.is_empty() {
            return Self::build_empty(index, ignored_files, git, opts);
        }

        // Validate `--component` flags.
        let mut focus_set: BTreeSet<String> = BTreeSet::new();
        for raw in &opts.components {
            let id = raw.strip_prefix("component.").unwrap_or(raw.as_str());
            if !all_components.contains(id) {
                return Err(EngineError::InvalidInput(format!(
                    "unknown --component `{raw}`; declared components: {}",
                    all_components.iter().join(", ")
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

        // 2. Declared `uses` edges. Calls supply context without changing import classification.
        let mut declared_uses = BTreeMap::new();
        for (id, key) in &component_keys {
            for (target, edge) in DependencyDto::for_component(graph, key, None) {
                declared_uses.insert((id.clone(), target.id.to_string()), edge);
            }
        }

        #[derive(Default)]
        struct DirectEdgeAcc {
            files: BTreeSet<String>,
            samples: Vec<String>,
            has_c_source: bool,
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
                let mut direct_target_comps: BTreeSet<String> = BTreeSet::new();
                let mut transitive_target_comps: BTreeSet<String> = BTreeSet::new();

                // External components declared in `.ael/`
                for ext in &resolution.external {
                    if is_c && ext.via_reexport.is_some() {
                        continue;
                    }
                    for (cmp_key, hit) in bound.import_components_with_paths(span, None) {
                        if graph
                            .entities
                            .get(cmp_key)
                            .and_then(|e| e.as_component())
                            .is_some_and(|c| c.external)
                            && hit.precedence == ImportPrecedence::Primary
                        {
                            direct_target_comps.insert(cmp_key.id.as_str().to_owned());
                        }
                    }
                }

                // Workspace file targets
                for target in &resolution.files {
                    let target_file = normalize_repo_path(&target.file);
                    if target_file == file {
                        continue;
                    }
                    let is_transitive_c = is_c && target.via_reexport.is_some();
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

        let edge_precision = EdgePrecision::for_c_presence;

        // 4. Agreements, Divergences, Absences.
        let mut agreements = Vec::new();
        let mut divergences = Vec::new();
        let mut absences = Vec::new();

        for ((from, to), dependency) in &declared_uses {
            if !touches_focus(from, to) {
                continue;
            }
            let transitive = transitive_only
                .get(&(from.clone(), to.clone()))
                .map_or(0, BTreeSet::len);
            if let Some(acc) = direct_edges.get(&(from.clone(), to.clone())) {
                agreements.push(ReconcileEdgeRow {
                    from: from.clone(),
                    to: to.clone(),
                    importing_files: acc.files.len(),
                    transitive,
                    samples: acc.samples.clone(),
                    precision: edge_precision(acc.has_c_source),
                    purpose: dependency.purpose.clone(),
                    usage: dependency.usage.clone(),
                });
            } else {
                absences.push(DeclaredEdgeRow {
                    from: from.clone(),
                    to: to.clone(),
                    transitive,
                    purpose: dependency.purpose.clone(),
                    usage: dependency.usage.clone(),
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
                divergences.push(ReconcileEdgeRow {
                    from: from.clone(),
                    to: to.clone(),
                    importing_files: acc.files.len(),
                    transitive,
                    samples: acc.samples.clone(),
                    precision: edge_precision(acc.has_c_source),
                    purpose: None,
                    usage: DependencyUsage::default(),
                });
            }
        }

        agreements.sort_by(|a, b| {
            Reverse(a.importing_files)
                .cmp(&Reverse(b.importing_files))
                .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
        });
        divergences.sort_by(|a, b| {
            Reverse(a.importing_files)
                .cmp(&Reverse(b.importing_files))
                .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
        });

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
                one_way_edges.push(ReconcileEdgeRow {
                    from: from.clone(),
                    to: to.clone(),
                    importing_files: acc.files.len(),
                    transitive,
                    samples: acc.samples.clone(),
                    precision: edge_precision(acc.has_c_source),
                    purpose: None,
                    usage: DependencyUsage::default(),
                });
            }
        }
        one_way_edges.sort_by(|a, b| {
            Reverse(a.importing_files)
                .cmp(&Reverse(b.importing_files))
                .then_with(|| (&a.from, &a.to).cmp(&(&b.from, &b.to)))
        });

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

        let extra = format_extra_flags(opts);
        let section_offset = |name: &str| -> usize {
            if selected_section.as_deref() == Some(name) {
                opts.offset
            } else {
                0
            }
        };

        Ok(Self {
            empty_spec: false,
            has_c_files,
            component_count: all_components.len(),
            owned_files,
            unowned_files: unowned_list.len(),
            multi_owned_files: multi_owned_all.len(),
            ignored_files,
            git: git.status.clone(),
            focus_components: focus_set.into_iter().collect(),
            selected_section: selected_section.clone(),
            unowned_prefixes: PagedSection::paginate(
                rollup_unowned_prefixes(&unowned_list),
                section_offset("coverage"),
                opts.limit,
                "coverage",
                "ael reconcile",
                &extra,
            ),
            multi_owned: PagedSection::paginate(
                multi_owned_all,
                section_offset("multi-owned"),
                opts.limit,
                "multi-owned",
                "ael reconcile",
                &extra,
            ),
            agreements: PagedSection::paginate(
                agreements,
                section_offset("agreements"),
                opts.limit,
                "agreements",
                "ael reconcile",
                &extra,
            ),
            divergences: PagedSection::paginate(
                divergences,
                section_offset("divergences"),
                opts.limit,
                "divergences",
                "ael reconcile",
                &extra,
            ),
            absences: PagedSection::paginate(
                absences,
                section_offset("absences"),
                opts.limit,
                "absences",
                "ael reconcile",
                &extra,
            ),
            failing_forbids: PagedSection::paginate(
                failing_forbids,
                section_offset("failing-forbids"),
                opts.limit,
                "failing-forbids",
                "ael reconcile",
                &extra,
            ),
            one_way_edges: PagedSection::paginate(
                one_way_edges,
                section_offset("one-way"),
                opts.limit,
                "one-way",
                "ael reconcile",
                &extra,
            ),
            cross_boundary_cochange: PagedSection::paginate(
                cross_boundary_cochange,
                section_offset("cochange"),
                opts.limit,
                "cochange",
                "ael reconcile",
                &extra,
            ),
            prod_test_cochange,
            cohesion: PagedSection::paginate(
                cohesion_rows,
                section_offset("cohesion"),
                opts.limit,
                "cohesion",
                "ael reconcile",
                &extra,
            ),
            cycles,
        })
    }

    /// Render the reconcile report as compact Markdown.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let show = |name: &str| -> bool {
            self.selected_section
                .as_deref()
                .is_none_or(|sel| sel == name)
        };
        let template = ReconcileTemplate {
            report: self,
            show_coverage: show("coverage")
                || self.selected_section.as_deref() == Some("multi-owned"),
            show_agreements: !self.empty_spec && show("agreements"),
            show_divergences: !self.empty_spec
                && show("divergences")
                && (self.selected_section.is_some() || self.divergences.total > 0),
            show_absences: !self.empty_spec
                && show("absences")
                && (self.selected_section.is_some() || self.absences.total > 0),
            show_forbids: !self.empty_spec
                && show("failing-forbids")
                && (self.selected_section.is_some() || self.failing_forbids.total > 0),
            show_one_way: !self.empty_spec
                && show("one-way")
                && (self.selected_section.is_some()
                    || self.one_way_edges.total > 0 && self.one_way_edges.total <= 4),
            show_cochange: !self.empty_spec
                && self.git.has_usable_history()
                && show("cochange")
                && (self.selected_section.is_some()
                    || self.cross_boundary_cochange.total > 0
                    || !self.prod_test_cochange.is_empty()),
            show_cohesion: !self.empty_spec && show("cohesion"),
        };
        template.render().expect("reconcile template renders")
    }
}

#[derive(Template)]
#[template(path = "reconcile.md", escape = "none")]
struct ReconcileTemplate<'a> {
    report: &'a ReconcileReport,
    show_coverage: bool,
    show_agreements: bool,
    show_divergences: bool,
    show_absences: bool,
    show_forbids: bool,
    show_one_way: bool,
    show_cochange: bool,
    show_cohesion: bool,
}

#[cfg(test)]
mod tests {
    use ael_testkit::TestRepo;

    use crate::{Engine, EngineConfig, ReconcileOptions, init_workspace_with_auto_ignores};

    /// Prefix a spec body with the `ael`, `ael.impl`, and `ael.ref` imports every fixture needs.
    fn kcl(body: &str) -> String {
        format!("import ael\nimport ael.impl\nimport ael.ref\n\n{body}")
    }

    /// Prefix a `change.Change` body with the `ael.change` and `ael.ref` imports.
    fn kcl_change(body: &str) -> String {
        format!("import ael.change\nimport ael.ref\n\n{body}")
    }

    fn dependency_fixture() -> (TestRepo, String) {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("dependency_parts", &[])
            .write(
                "src/api.ts",
                "import { put } from './storage';\nexport function submit() { put(); }\n",
            )
            .write("src/retry.ts", "export function retry() {}\n")
            .write("src/storage.ts", "export function put() {}\n")
            .write("src/other.ts", "export function read() {}\n");
        let spec = kcl(r#"
ael.Component("api") {
    title = "API", statement = "Accept jobs."
    uses = [
        ael.Use(ref.component("storage")) {
            purpose = "Keep accepted jobs."
            via = [ref.interface("jobs")]
            parts = [
                ref.component("storage").operation("put")
                ref.component("storage").operation("list")
                ref.component("storage").state("journal")
                ref.component("storage").config("retention")
            ]
        }
        ref.component("other")
    ]
}
ael.Component("storage") {
    title = "Store", statement = "Persist jobs."
    implements = [ref.interface("jobs")]
}
ael.Component("archive") {
    title = "Archive", statement = "Archive jobs."
    parent = ref.component("storage")
}
ael.Component("other") { title = "Other", statement = "Audit jobs." }
ael.Interface("jobs") { title = "Jobs", mechanism = "api", statement = "Submit a job." }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/api.ts"), impl.glob("src/retry.ts")] }
impl.Bind(ref.component("storage")) { owns = [impl.glob("src/storage.ts")] }
impl.Bind(ref.component("other")) { owns = [impl.glob("src/other.ts")] }
ael.Config(ref.component("storage"), "retention") { title = "Retention", statement = "Set the expiration age." }
ael.State(ref.component("storage"), "journal") { title = "Log", form = "log", statement = "Accepted jobs." }
ael.Operation(ref.component("storage"), "put") {
    title = "Save", statement = "Save a job."
    calls = [ref.component("storage").operation("sync")]
}
ael.Operation(ref.component("storage"), "sync") { title = "Sync", statement = "Sync the log." }
ael.Operation(ref.component("storage"), "list") { title = "List", statement = "Show jobs." }
ael.Operation(ref.component("archive"), "append") { title = "Archive", statement = "Archive a job." }
ael.Operation(ref.component("other"), "audit") { title = "Audit", statement = "Record the event." }
ael.Operation(ref.component("api"), "submit") {
    title = "Submit", statement = "Take a new job."
    calls = [
        ref.component("storage").operation("put")
        ref.component("archive").operation("append")
        ref.component("other").operation("audit")
    ]
}
ael.Operation(ref.component("api"), "retry") {
    title = "Retry", statement = "Resubmit a job."
    calls = [ref.component("storage").operation("put")]
}
impl.Bind(ref.component("api").operation("submit")) { code = [impl.symbol("submit")] }
impl.Bind(ref.component("api").operation("retry")) { code = [impl.symbol("retry")] }
"#);
        (repo, spec)
    }

    #[test]
    fn declared_parts_and_direct_calls_keep_their_origins_in_reconcile_and_contract() {
        let (repo, spec) = dependency_fixture();
        repo.spec("system.k", &spec);
        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let options = ReconcileOptions {
            git_window: 0,
            ..Default::default()
        };
        let report = engine.reconcile(&options).unwrap();
        let [agreement] = report.agreements.items.as_slice() else {
            panic!("{report:?}")
        };
        let [absence] = report.absences.items.as_slice() else {
            panic!("{report:?}")
        };
        let store = serde_json::to_value(agreement).unwrap();
        let other = serde_json::to_value(absence).unwrap();
        let submit = "operation.api::submit";
        let put = "operation.storage::put";
        let append = "operation.archive::append";
        let parts = &store["parts"];
        assert_eq!(store["purpose"], "Keep accepted jobs.");
        assert_eq!(store["via"][0], "interface.jobs");
        assert_eq!(parts[put]["declared"], true);
        assert_eq!(
            parts[put]["called_by"],
            serde_json::json!(["operation.api::retry", submit])
        );
        assert_eq!(parts[append]["declared"], false);
        assert_eq!(parts[append]["called_by"][0], submit);
        for id in [
            "operation.storage::list",
            "state.storage::journal",
            "config.storage::retention",
        ] {
            assert_eq!(parts[id]["declared"], true);
            assert!(parts[id].get("called_by").is_none());
        }
        assert_eq!(parts.as_object().unwrap().len(), 5);
        assert_eq!(
            other["parts"]["operation.other::audit"]["called_by"][0],
            submit
        );
        assert!(other.get("via").is_none());
        assert_eq!(absence.transitive, 0);
        let batch = engine.edit_contracts(&["src/api.ts".into()]).unwrap();
        let contract = &serde_json::to_value(&batch).unwrap()["items"][0]["contract"];
        assert_eq!(
            contract["uses"],
            serde_json::json!(["component.other", "component.storage"])
        );
        let dependency = &contract["dependencies"][1];
        assert_eq!(dependency["from"], "component.api");
        assert_eq!(dependency["to"], "component.storage");
        assert_eq!(
            dependency["parts"][put]["called_by"],
            serde_json::json!([submit])
        );
        assert_eq!(dependency["parts"][append], parts[append]);
        assert!(dependency["parts"].get("operation.storage::sync").is_none());
        let markdown = batch.render_markdown();
        let uses = markdown
            .split_once("## Dependencies")
            .unwrap()
            .1
            .split("##")
            .next()
            .unwrap();
        assert_eq!(uses.matches(put).count(), 1);
        assert!(uses.matches("component.api").count() <= 1, "{uses}");
        assert!(
            report
                .render_markdown()
                .contains("Agreements: 1 declared edges")
        );
        let agreements = engine
            .reconcile(&ReconcileOptions {
                section: Some("agreements".into()),
                ..options.clone()
            })
            .unwrap();
        for markdown in [agreements.render_markdown(), batch.render_markdown()] {
            for name in [
                "interface.jobs",
                "state.storage::journal",
                "config.storage::retention",
                "declared",
                "called by",
            ] {
                assert!(markdown.contains(name), "{name}\n{markdown}");
            }
        }
        let without_call = spec.replace(
            "        ref.component(\"archive\").operation(\"append\")\n",
            "",
        );
        repo.spec("system.k", &without_call);
        let revised = engine.reconcile(&options).unwrap();
        let after = serde_json::to_value(&revised.agreements.items[0]).unwrap();
        assert!(after["parts"].get(append).is_none());
        assert_eq!(after["parts"][put], parts[put]);
    }

    #[test]
    fn calls_use_the_nearest_declared_provider_and_never_create_dependencies() {
        let (repo, spec) = dependency_fixture();
        // Declare the child separately and leave the auditor undeclared.
        let split = spec.replace(
            "        ref.component(\"other\")\n",
            "        ref.component(\"archive\")\n",
        );
        repo.spec("system.k", &split);
        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine.reconcile(&ReconcileOptions::default()).unwrap();
        let append = "operation.archive::append";
        assert!(!report.agreements.items[0].usage.parts.contains_key(append));
        let [archive] = report.absences.items.as_slice() else {
            panic!("{report:?}")
        };
        assert_eq!(archive.to, "archive");
        assert!(
            archive.usage.parts[append]
                .called_by
                .contains("operation.api::submit")
        );
        let batch = engine.edit_contracts(&["src/api.ts".into()]).unwrap();
        let [crate::EditContractItem::Ok { contract, .. }] = batch.items.as_slice() else {
            panic!("{batch:?}")
        };
        assert_eq!(contract.uses, ["component.archive", "component.storage"]);
        assert_eq!(contract.dependencies[0].usage, archive.usage);
    }

    #[test]
    fn reconcile_handles_empty_workspace_without_k_files() {
        let repo = TestRepo::non_git();
        repo.write("src/api/handler.ts", "export function handle() {}\n")
            .write("src/db/store.ts", "export function save() {}\n");
        init_workspace_with_auto_ignores(repo.root(), Some("empty_demo"), &[], &[]).unwrap();

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine.reconcile(&ReconcileOptions::default()).unwrap();
        assert!(report.empty_spec);
        assert_eq!(report.component_count, 0);
        assert_eq!(report.unowned_files, 2);
        assert_eq!(report.unowned_prefixes.total, 2);
        let md = report.render_markdown();
        assert!(md.starts_with("# AEL reconcile"), "{md}");
        assert!(
            md.contains("## Coverage") && !md.contains("## Agreements"),
            "{md}"
        );
    }

    #[test]
    fn reconcile_distinguishes_c_direct_includes_from_transitive_while_preserving_forbids_parity() {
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
        let report = engine.reconcile(&ReconcileOptions::default()).unwrap();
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

        // Iterative re-reconcile after a `.ael/` edit keeps SymbolIndex warm.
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
        let second = engine.reconcile(&ReconcileOptions::default()).unwrap();
        assert_eq!(second.agreements.items.len(), 2);
    }

    #[test]
    fn reconcile_supports_partial_draft_component_focus_and_section_paging() {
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
        let full = engine.reconcile(&ReconcileOptions::default()).unwrap();
        assert_eq!(full.unowned_files, 1);
        assert_eq!(full.divergences.total, 2);

        // Page divergences with limit=1 and verify continuation command.
        let page1 = engine
            .reconcile(&ReconcileOptions {
                section: Some("divergences".to_owned()),
                offset: 0,
                limit: 1,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(page1.divergences.items.len(), 1);
        assert_eq!(
            page1.divergences.next_command.as_deref(),
            Some("ael reconcile --section divergences --offset 1 --limit 1")
        );

        // Unknown section returns InvalidInput.
        assert!(
            engine
                .reconcile(&ReconcileOptions {
                    section: Some("nonexistent".to_owned()),
                    ..Default::default()
                })
                .is_err()
        );
    }

    #[test]
    fn reconcile_honors_active_change_waivers_on_failing_forbids() {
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
        let before = engine.reconcile(&ReconcileOptions::default()).unwrap();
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
        let after = engine.reconcile(&ReconcileOptions::default()).unwrap();
        assert_eq!(
            after.failing_forbids.total, 0,
            "active Change waiver must suppress waived forbid in reconcile: {:?}",
            after.failing_forbids.items
        );
    }

    #[test]
    fn reconcile_uses_primary_owners_for_nested_globs_cohesion_none_and_excludes_externals() {
        let repo = TestRepo::non_git();
        repo.write("src/core/root.ts", "export const r = 1;\n")
            .write(
                "src/core/sub/a.ts",
                "import { b } from './b';\nimport axios from 'axios';\nexport const a = b + Number(Boolean(axios));\n",
            )
            .write("src/core/sub/b.ts", "export const b = 2;\n");
        init_workspace_with_auto_ignores(repo.root(), Some("nested_demo"), &[], &[]).unwrap();
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("core") {
    title = "Core"
    statement = "Core parent."
}
ael.Component("core_sub") {
    title = "Core Sub"
    statement = "Nested child subsystem."
    parent = ref.component("core")
    uses = [ref.component("axios")]
}
ael.Component("axios") {
    title = "Axios"
    statement = "External HTTP client."
    external = True
}

impl.Bind(ref.component("core")) { owns = [impl.glob("src/core/**")] }
impl.Bind(ref.component("core_sub")) { owns = [impl.glob("src/core/sub/**")] }
impl.Bind(ref.component("axios")) { packages = ["axios"] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine
            .reconcile(&ReconcileOptions {
                git_window: 0,
                ..Default::default()
            })
            .unwrap();
        // Nested parent+child globs must NOT be flagged as multi-owned or create spurious divergences.
        assert_eq!(
            report.multi_owned_files, 0,
            "{:?}",
            report.multi_owned.items
        );
        assert!(
            report.divergences.items.is_empty(),
            "nested child must not diverge against parent: {:?}",
            report.divergences.items
        );
        // External component `axios` must not appear in neutral one-way edges.
        assert!(
            report
                .one_way_edges
                .items
                .iter()
                .all(|e| e.to != "axios" && e.from != "axios"),
            "{:?}",
            report.one_way_edges.items
        );
        // `core` has 1 primary file (`src/core/root.ts`) and 0/0 edges -> cohesion is None (`—`).
        let core_row = report
            .cohesion
            .items
            .iter()
            .find(|r| r.component == "core")
            .unwrap();
        assert_eq!(core_row.owned_files, 1);
        assert_eq!(core_row.cohesion, None);
        let sub_row = report
            .cohesion
            .items
            .iter()
            .find(|r| r.component == "core_sub")
            .unwrap();
        assert_eq!(sub_row.owned_files, 2);

        assert!(report.render_markdown().contains("**Git:** disabled"));
    }

    #[test]
    fn reconcile_flags_sibling_catchall_overlap_and_uses_per_edge_precision() {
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
            .reconcile(&ReconcileOptions {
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
    fn reconcile_and_anchors_exclude_ignored_prod_files_and_include_non_indexed_tcl_tests() {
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
        let report = engine.reconcile(&ReconcileOptions::default()).unwrap();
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
    fn reconcile_notes_umbrella_header_mediated_c_absences() {
        let repo = TestRepo::new();
        repo.with_kcl_mod("c_umbrella", &[]);
        repo.write("src/b.h", "int b_fn(void);\n");
        repo.write("src/server.h", "#include \"b.h\"\n");
        repo.write(
            "src/a.c",
            "#include \"server.h\"\nint a_fn(void) { return b_fn(); }\n",
        );
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("comp_a") {
    title = "A"
    statement = "Calls B through umbrella header."
    uses = [ael.Use(ref.component("comp_b")) { purpose = "Runtime call via server.h." }]
}
ael.Component("comp_b") { title = "B", statement = "B header." }
ael.Component("umbrella") { title = "Umbrella", statement = "Shared header." }

impl.Bind(ref.component("comp_a")) { owns = [impl.glob("src/a.c")] }
impl.Bind(ref.component("comp_b")) { owns = [impl.glob("src/b.h")] }
impl.Bind(ref.component("umbrella")) { owns = [impl.glob("src/server.h")] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine
            .reconcile(&ReconcileOptions {
                git_window: 0,
                ..Default::default()
            })
            .unwrap();
        let absence = report
            .absences
            .items
            .iter()
            .find(|row| row.from == "comp_a" && row.to == "comp_b")
            .expect("comp_a -> comp_b absence");
        assert_eq!(absence.transitive, 1);

        assert!(
            report
                .render_markdown()
                .contains("0 direct, 1 transitive *(likely umbrella-header mediated)*")
        );
    }
}
