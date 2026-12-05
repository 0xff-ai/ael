//! Read-only inventory of indexed source clusters, ownership globs, scoped anchors, and tests.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use ael_ast::model::{TypeScriptBindings, TypeScriptExports};
use ael_ast::paths::{dir_of, escape_glob_path};
use ael_ast::{ImportRef, LanguageId, SymbolIndex, SymbolSpan, normalize_repo_path};
use askama::Template;
use serde::{Deserialize, Serialize};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::render::code_list;
use crate::scaffold::{subsystem_group_for_file, suggested_ignore_for_path};

/// Coarse directed cross-subsystem import summary surfaced in full-repo `ael scan` to make
/// one-way layers, leaf subsystems, and foundation layers immediately visible for `forbids`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SubsystemEdgeSummary {
    pub subsystem: String,
    pub imports: BTreeSet<String>,
    pub imported_by: BTreeSet<String>,
}

/// A resolved import target ranked by how many distinct production files import it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ImportHub {
    pub file: String,
    pub importer_count: usize,
}

/// A proposed boundary in the reverse direction of an observed one-way import edge.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
pub struct CandidateForbid {
    pub from: String,
    pub to: String,
}

/// A public declaration that is imported or re-exported directly, or a colocated test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScanEntrypoint {
    pub file: String,
    pub symbol: String,
    pub importer_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<ScanTestAnchor>,
}

/// A file-qualified verification target associated with an entrypoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScanTestAnchor {
    pub file: String,
    pub symbol: String,
}

/// Cluster inventory for a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ClusterScan {
    pub directory: String,
    pub owns_globs: Vec<String>,
    pub file_count: usize,
    pub total_lines: usize,
    pub public_types_count: usize,
    pub public_functions_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub external_dir_imports: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default)]
    pub test_count: usize,
}

/// Per-module symbol and import inventory row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ModuleScan {
    pub module: String,
    pub file: String,
    pub owns_glob: String,
    pub lines: usize,
    pub public_types: BTreeSet<String>,
    pub public_functions: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub internal_symbols: BTreeSet<String>,
    pub crate_imports: BTreeSet<String>,
}

/// Inventory sorted by module and file, emitting escaped ownership globs and file-qualified anchors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct RepoScan {
    pub clusters: Vec<ClusterScan>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<ModuleScan>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub tests: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub unresolved_symbol_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored_patterns: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggested_ignores: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subsystem_edges: Vec<SubsystemEdgeSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hubs: Vec<ImportHub>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidate_forbids: Vec<CandidateForbid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entrypoints: Vec<ScanEntrypoint>,
    #[serde(skip)]
    test_files: Vec<(String, String)>,
}

struct ClusterAcc {
    files: BTreeMap<String, usize>,
    public_types_count: usize,
    public_functions_count: usize,
    external_dir_imports: BTreeSet<String>,
}

impl RepoScan {
    /// Build a language-agnostic repository scan using [`SymbolIndex::resolve_import_targets`],
    /// [`SymbolIndex::file_line_counts`], [`escape_glob_path`], and shortest unique `::`-aligned
    /// anchors (with `impl.symbol("<qualified>", file = "<file>")` fallback).
    #[must_use]
    pub fn from_index(index: &SymbolIndex) -> Self {
        Self::from_index_with_options(index, false)
    }

    /// Build a repository scan, optionally surfacing visibility-labeled internal declarations
    /// (such as Rust `pub(crate)` / `pub(super)` items) alongside public declarations.
    #[must_use]
    pub fn from_index_with_options(index: &SymbolIndex, include_internal: bool) -> Self {
        let file_max_lines = index.file_line_counts();
        let mut modules: BTreeMap<(&str, &str), ModuleScan> = BTreeMap::new();
        let mut file_primary_module: BTreeMap<&str, &str> = BTreeMap::new();
        let mut lang_set: BTreeSet<&'static str> = BTreeSet::new();
        let mut suggested_ignores = BTreeSet::new();
        let production_subsystems: BTreeMap<_, _> = index
            .files()
            .filter_map(|file| {
                if let Some(ignore) = suggested_ignore_for_path(file) {
                    suggested_ignores.insert(ignore);
                    return None;
                }
                Some((file, subsystem_group_for_file(file)))
            })
            .collect();

        for span in index.spans().iter().filter(|span| span.is_module()) {
            let (module, file) = (span.module_path.as_str(), span.file.as_str());
            if let Some(lang) = LanguageId::from_path(std::path::Path::new(file)) {
                lang_set.insert(lang.display_name());
            }
            let lines = file_max_lines
                .get(file)
                .copied()
                .unwrap_or_else(|| span.end_line().saturating_sub(span.start_line()) + 1);
            file_primary_module
                .entry(file)
                .and_modify(|existing| {
                    if module.len() < existing.len() {
                        *existing = module;
                    }
                })
                .or_insert(module);
            modules.entry((module, file)).or_insert_with(|| ModuleScan {
                module: module.to_string(),
                file: file.to_string(),
                owns_glob: suggested_owns_glob(file),
                lines,
                public_types: BTreeSet::new(),
                public_functions: BTreeSet::new(),
                internal_symbols: BTreeSet::new(),
                crate_imports: BTreeSet::new(),
            });
        }

        let mut tests = BTreeSet::new();
        let mut test_files: Vec<(String, String)> = Vec::new();
        let mut unresolved_symbol_count = 0;
        let mut cluster_external_dirs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut sub_imports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut boundary_imports = BoundaryImports::new();
        let mut importers: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();

        for span in index.spans() {
            let Some(module) = modules.get_mut(&(span.module_path.as_str(), span.file.as_str()))
            else {
                continue;
            };
            if span.is_import() {
                let src_file = span.file.as_str();
                let src_dir = dir_of(src_file);
                let src_sub = production_subsystems.get(src_file).copied();
                for target_file in index.resolve_import_targets(span) {
                    let norm_target = normalize_repo_path(&target_file);
                    if let Some(&target_mod) = file_primary_module.get(norm_target.as_ref())
                        && target_mod != span.module_path
                    {
                        module.crate_imports.insert(target_mod.to_string());
                    }
                    let dst_dir = dir_of(norm_target.as_ref());
                    if dst_dir != src_dir {
                        cluster_external_dirs
                            .entry(src_dir.to_string())
                            .or_default()
                            .insert(dst_dir.to_string());
                    }
                    if let (Some(src_sub), Some(&dst_sub)) =
                        (src_sub, production_subsystems.get(norm_target.as_ref()))
                    {
                        if norm_target != src_file {
                            importers
                                .entry(norm_target.into_owned())
                                .or_default()
                                .insert(src_file);
                        }
                        if dst_sub != src_sub && src_sub != "." && dst_sub != "." {
                            sub_imports
                                .entry(src_sub.to_owned())
                                .or_default()
                                .insert(dst_sub.to_owned());
                        }
                        if src_sub != "." && dst_sub != "." {
                            record_boundary_import(
                                &mut boundary_imports,
                                src_file,
                                src_sub,
                                dst_sub,
                            );
                            let src_cluster = child_cluster_for_file(src_file).unwrap_or(src_sub);
                            let dst_cluster =
                                child_cluster_for_file(&target_file).unwrap_or(dst_sub);
                            if src_sub == dst_sub {
                                if src_cluster != src_sub && dst_cluster != dst_sub {
                                    record_boundary_import(
                                        &mut boundary_imports,
                                        src_file,
                                        src_cluster,
                                        dst_cluster,
                                    );
                                }
                            } else {
                                for (from, to) in [
                                    (src_cluster, dst_sub),
                                    (src_sub, dst_cluster),
                                    (src_cluster, dst_cluster),
                                ] {
                                    record_boundary_import(
                                        &mut boundary_imports,
                                        src_file,
                                        from,
                                        to,
                                    );
                                }
                            }
                        }
                    }
                }
                continue;
            }
            if !span.is_public_declaration() {
                if include_internal
                    && let Some(vis) = restricted_rust_visibility(span)
                    && let Some(anchor) = scoped_declaration_anchor(index, span)
                {
                    module.internal_symbols.insert(format!("{vis} {anchor}"));
                }
                continue;
            }
            let Some(anchor) = scoped_declaration_anchor(index, span) else {
                unresolved_symbol_count += 1;
                continue;
            };
            if span.kind().is_type() {
                module.public_types.insert(anchor);
            } else {
                module.public_functions.insert(anchor);
            }
        }

        // Collect all repo-wide test targets (including tests under ignored production paths).
        for span in index.verification_spans() {
            if span.is_test() {
                let canonical = span.canonical_name().into_owned();
                if tests.insert(canonical.clone()) {
                    test_files.push((span.file.as_str().to_string(), canonical));
                }
            }
        }

        let mut cluster_map: BTreeMap<String, ClusterAcc> = BTreeMap::new();
        for m in modules.values() {
            let dir = dir_of(&m.file).to_string();
            let acc = cluster_map
                .entry(dir.clone())
                .or_insert_with(|| ClusterAcc {
                    files: BTreeMap::new(),
                    public_types_count: 0,
                    public_functions_count: 0,
                    external_dir_imports: cluster_external_dirs.remove(&dir).unwrap_or_default(),
                });
            let lines = file_max_lines
                .get(m.file.as_str())
                .copied()
                .unwrap_or(m.lines);
            acc.files.insert(m.file.clone(), lines);
            acc.public_types_count += m.public_types.len();
            acc.public_functions_count += m.public_functions.len();
        }

        let all_cluster_dirs: BTreeSet<String> = cluster_map.keys().cloned().collect();
        let mut dir_has_child: BTreeSet<String> = BTreeSet::new();
        for directory in &all_cluster_dirs {
            let has_child = if directory == "." {
                all_cluster_dirs.iter().any(|d| d != ".")
            } else {
                let prefix = format!("{directory}/");
                all_cluster_dirs.iter().any(|d| d.starts_with(&prefix))
            };
            if has_child {
                dir_has_child.insert(directory.clone());
            }
        }

        // Attribute each detected test to the deepest matching cluster directory (or matching crate
        // root `crates/<name>/...` when tests live in sibling `tests/` directories).
        let mut cluster_test_counts: BTreeMap<String, usize> = BTreeMap::new();
        for (test_file, _) in &test_files {
            if let Some(cluster_dir) = attribute_test_to_cluster(test_file, &all_cluster_dirs) {
                *cluster_test_counts.entry(cluster_dir).or_default() += 1;
            }
        }

        let mut clusters = Vec::new();
        for (directory, acc) in cluster_map {
            let file_count = acc.files.len();
            let total_lines = acc.files.values().copied().sum();
            let files: Vec<String> = acc.files.into_keys().collect();

            let has_child_cluster = dir_has_child.contains(&directory);
            let owns_globs = if directory == "." || has_child_cluster {
                files.iter().map(|f| escape_glob_path(f)).collect()
            } else {
                vec![format!("{}/**", escape_glob_path(&directory))]
            };
            let test_count = cluster_test_counts.remove(&directory).unwrap_or(0);

            clusters.push(ClusterScan {
                directory,
                owns_globs,
                file_count,
                total_lines,
                public_types_count: acc.public_types_count,
                public_functions_count: acc.public_functions_count,
                files,
                external_dir_imports: acc.external_dir_imports,
                owner: None,
                test_count,
            });
        }

        let mut module_list: Vec<ModuleScan> = modules.into_values().collect();
        for m in &mut module_list {
            let dir = dir_of(&m.file);
            if dir == "." || dir_has_child.contains(dir) {
                m.owns_glob = escape_glob_path(&m.file);
            }
        }

        let mut candidate_forbids = reverse_one_way_edges(&boundary_imports);
        let all_candidates: BTreeSet<_> = candidate_forbids.iter().cloned().collect();
        candidate_forbids.retain(|edge| {
            let from_path = format!("{}/_", edge.from);
            let to_path = format!("{}/_", edge.to);
            let from_root = subsystem_group_for_file(&from_path);
            let to_root = subsystem_group_for_file(&to_path);
            (from_root, to_root) == (edge.from.as_str(), edge.to.as_str())
                || !all_candidates.contains(&CandidateForbid {
                    from: from_root.to_owned(),
                    to: to_root.to_owned(),
                })
        });
        let mut sub_imported_by = BTreeMap::<String, BTreeSet<String>>::new();
        for (src, targets) in &sub_imports {
            for target in targets {
                sub_imported_by
                    .entry(target.clone())
                    .or_default()
                    .insert(src.clone());
            }
        }
        let active_subsystems: BTreeSet<String> = sub_imports
            .keys()
            .chain(sub_imported_by.keys())
            .cloned()
            .collect();
        let subsystem_edges: Vec<SubsystemEdgeSummary> = active_subsystems
            .into_iter()
            .map(|subsystem| SubsystemEdgeSummary {
                imports: sub_imports.remove(&subsystem).unwrap_or_default(),
                imported_by: sub_imported_by.remove(&subsystem).unwrap_or_default(),
                subsystem,
            })
            .collect();
        let mut hubs: Vec<_> = importers
            .into_iter()
            .map(|(file, sources)| ImportHub {
                file,
                importer_count: sources.len(),
            })
            .collect();
        hubs.sort_by(|a, b| {
            b.importer_count
                .cmp(&a.importer_count)
                .then_with(|| a.file.cmp(&b.file))
        });

        Self {
            message: module_list
                .is_empty()
                .then(|| "No supported source files indexed.".to_string()),
            clusters,
            modules: module_list,
            tests,
            unresolved_symbol_count,
            languages: lang_set.into_iter().map(str::to_owned).collect(),
            ignored_patterns: Vec::new(),
            suggested_ignores: suggested_ignores.into_iter().collect(),
            subsystem_edges,
            hubs,
            candidate_forbids,
            entrypoints: find_entrypoints(index, |file| production_subsystems.contains_key(file)),
            test_files,
        }
    }

    /// Return a path-scoped copy of this scan filtered to `path_prefix` (for both Markdown and
    /// JSON callers), recomputing cluster counts and filtering inline/colocated tests by file path.
    #[must_use]
    pub fn filtered_for_path(&self, path_prefix: &str) -> Self {
        let norm = normalize_repo_path(path_prefix.trim())
            .trim_end_matches('/')
            .to_string();
        if norm.is_empty() {
            return self.clone();
        }
        let modules: Vec<ModuleScan> = self
            .modules
            .iter()
            .filter(|m| path_matches_prefix(&m.file, &norm))
            .cloned()
            .collect();
        let matched_files: BTreeSet<&str> = modules.iter().map(|m| m.file.as_str()).collect();

        let filtered_test_files: Vec<(String, String)> = self
            .test_files
            .iter()
            .filter(|(file, _)| path_matches_prefix(file, &norm))
            .cloned()
            .collect();
        let tests: BTreeSet<String> = if !self.test_files.is_empty() {
            filtered_test_files
                .iter()
                .map(|(_, name)| name.clone())
                .collect()
        } else {
            let colon_prefix = norm.replace('/', "::");
            self.tests
                .iter()
                .filter(|name| name.starts_with(&colon_prefix))
                .cloned()
                .collect()
        };

        let mut mod_by_file: BTreeMap<&str, (usize, usize, usize)> = BTreeMap::new();
        for m in &modules {
            let entry = mod_by_file
                .entry(m.file.as_str())
                .or_insert((m.lines, 0, 0));
            entry.0 = entry.0.max(m.lines);
            entry.1 += m.public_types.len();
            entry.2 += m.public_functions.len();
        }

        let surviving_dirs: BTreeSet<String> = self
            .clusters
            .iter()
            .filter(|c| c.files.iter().any(|f| matched_files.contains(f.as_str())))
            .map(|c| c.directory.clone())
            .collect();
        let mut cluster_test_counts: BTreeMap<String, usize> = BTreeMap::new();
        for (tf, _) in &filtered_test_files {
            if let Some(dir) = attribute_test_to_cluster(tf, &surviving_dirs) {
                *cluster_test_counts.entry(dir).or_default() += 1;
            }
        }

        let clusters: Vec<ClusterScan> = self
            .clusters
            .iter()
            .filter_map(|c| {
                let files: Vec<String> = c
                    .files
                    .iter()
                    .filter(|f| matched_files.contains(f.as_str()))
                    .cloned()
                    .collect();
                if files.is_empty() {
                    return None;
                }
                let total_lines = files
                    .iter()
                    .filter_map(|f| mod_by_file.get(f.as_str()).map(|v| v.0))
                    .sum();
                let public_types_count = files
                    .iter()
                    .filter_map(|f| mod_by_file.get(f.as_str()).map(|v| v.1))
                    .sum();
                let public_functions_count = files
                    .iter()
                    .filter_map(|f| mod_by_file.get(f.as_str()).map(|v| v.2))
                    .sum();
                let test_count = cluster_test_counts.get(&c.directory).copied().unwrap_or(0);
                Some(ClusterScan {
                    directory: c.directory.clone(),
                    owns_globs: c.owns_globs.clone(),
                    file_count: files.len(),
                    total_lines,
                    public_types_count,
                    public_functions_count,
                    files,
                    external_dir_imports: c.external_dir_imports.clone(),
                    owner: c.owner.clone(),
                    test_count,
                })
            })
            .collect();

        let mut lang_set: BTreeSet<&'static str> = BTreeSet::new();
        for m in &modules {
            if let Some(lang) = LanguageId::from_path(std::path::Path::new(&m.file)) {
                lang_set.insert(lang.display_name());
            }
        }
        let suggested_ignores: Vec<String> = self
            .suggested_ignores
            .iter()
            .filter(|p| {
                let base = p.trim_end_matches("/**");
                path_matches_prefix(base, &norm)
            })
            .cloned()
            .collect();

        let touches_scope = |subsystem: &str| {
            path_matches_prefix(subsystem, &norm) || path_matches_prefix(&norm, subsystem)
        };
        let subsystem_edges = self
            .subsystem_edges
            .iter()
            .filter_map(|row| {
                let keep = |peer: &&String| touches_scope(&row.subsystem) || touches_scope(peer);
                let imports: BTreeSet<_> = row.imports.iter().filter(keep).cloned().collect();
                let imported_by: BTreeSet<_> =
                    row.imported_by.iter().filter(keep).cloned().collect();
                (!imports.is_empty() || !imported_by.is_empty()).then(|| SubsystemEdgeSummary {
                    subsystem: row.subsystem.clone(),
                    imports,
                    imported_by,
                })
            })
            .collect();

        Self {
            clusters,
            modules,
            tests,
            message: self.message.clone(),
            unresolved_symbol_count: self.unresolved_symbol_count,
            languages: lang_set.into_iter().map(str::to_owned).collect(),
            ignored_patterns: self.ignored_patterns.clone(),
            suggested_ignores,
            subsystem_edges,
            hubs: self
                .hubs
                .iter()
                .filter(|hub| path_matches_prefix(&hub.file, &norm))
                .cloned()
                .collect(),
            candidate_forbids: self
                .candidate_forbids
                .iter()
                .filter(|edge| touches_scope(&edge.from) || touches_scope(&edge.to))
                .cloned()
                .collect(),
            entrypoints: self
                .entrypoints
                .iter()
                .filter(|entry| path_matches_prefix(&entry.file, &norm))
                .cloned()
                .collect(),
            test_files: filtered_test_files,
        }
    }

    /// Project the scan to cluster counts and import summaries for compact JSON.
    /// Apply path filtering and ownership enrichment before projecting.
    #[must_use]
    pub fn without_symbols(&self) -> Self {
        Self {
            clusters: self
                .clusters
                .iter()
                .map(|cluster| ClusterScan {
                    files: Vec::new(),
                    ..cluster.clone()
                })
                .collect(),
            modules: Vec::new(),
            tests: BTreeSet::new(),
            message: self.message.clone(),
            unresolved_symbol_count: self.unresolved_symbol_count,
            languages: self.languages.clone(),
            ignored_patterns: self.ignored_patterns.clone(),
            suggested_ignores: self.suggested_ignores.clone(),
            subsystem_edges: self.subsystem_edges.clone(),
            hubs: self.hubs.clone(),
            candidate_forbids: self.candidate_forbids.clone(),
            entrypoints: representative_entrypoints(&self.entrypoints)
                .cloned()
                .collect(),
            test_files: Vec::new(),
        }
    }

    /// Attach configured `[ael] ignore` patterns from `.ael/kcl.mod`.
    pub fn with_ignored_patterns(mut self, ignored: Vec<String>) -> Self {
        self.ignored_patterns = ignored;
        self
    }

    /// Best-effort enrichment of each cluster's `owner` column from a compiled [`BoundWorkspace`].
    pub fn enrich_ownership(&mut self, bound: &BoundWorkspace<'_>) {
        for cluster in &mut self.clusters {
            let mut owners: BTreeSet<String> = BTreeSet::new();
            let mut owned_files = 0usize;
            for file in &cluster.files {
                let cmps = bound.file_components(file);
                if !cmps.is_empty() {
                    owned_files += 1;
                    for cmp in cmps {
                        owners.insert(cmp.to_string());
                    }
                }
            }
            cluster.owner = Some(if owned_files == 0 {
                "unowned".to_string()
            } else if owned_files < cluster.files.len() {
                "partial".to_string()
            } else if owners.len() == 1 {
                owners.into_iter().next().unwrap_or_else(|| "—".to_string())
            } else {
                "mixed".to_string()
            });
        }
    }

    /// Render the compact 1-screen cluster map as Markdown.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        self.render_markdown_filtered(false, None)
    }

    /// Render Markdown with optional per-symbol and test details.
    #[must_use]
    pub fn render_markdown_with_options(&self, include_symbols: bool) -> String {
        self.render_markdown_filtered(include_symbols, None)
    }

    /// Render Markdown with optional per-symbol details and optional repo-relative `--path` prefix
    /// filter (filters `self` by `path_prefix` first).
    #[must_use]
    pub fn render_markdown_filtered(
        &self,
        include_symbols: bool,
        path_prefix: Option<&str>,
    ) -> String {
        let norm_prefix = path_prefix
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| normalize_repo_path(p).trim_end_matches('/').to_string());
        if let Some(prefix) = norm_prefix.as_deref() {
            self.filtered_for_path(prefix)
                .render_markdown_scoped(include_symbols, Some(prefix))
        } else {
            self.render_markdown_scoped(include_symbols, None)
        }
    }

    /// Render Markdown for an already-scoped [`RepoScan`] without re-filtering (safe after
    /// JSON/daemon deserialization where internal `test_files` metadata is skipped).
    #[must_use]
    pub fn render_markdown_scoped(
        &self,
        include_symbols: bool,
        path_label: Option<&str>,
    ) -> String {
        let norm_prefix = path_label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| normalize_repo_path(p).trim_end_matches('/').to_string());
        let view = self;

        let file_count: usize = view.clusters.iter().map(|c| c.file_count).sum();
        let total_lines: usize = view.clusters.iter().map(|c| c.total_lines).sum();
        let total_types: usize = view.clusters.iter().map(|c| c.public_types_count).sum();
        let total_fns: usize = view.clusters.iter().map(|c| c.public_functions_count).sum();
        let languages = if view.languages.is_empty() {
            "none".to_string()
        } else {
            view.languages.join(", ")
        };

        let ignore_summary = build_ignore_summary(&view.ignored_patterns, &view.suggested_ignores);

        let compact = !include_symbols && view.clusters.len() > 12;
        let mut displayed_clusters: Vec<_> = view.clusters.iter().collect();
        if compact {
            displayed_clusters
                .sort_by_key(|cluster| (Reverse(cluster.file_count), &cluster.directory));
            displayed_clusters.truncate(8);
        }
        let cluster_rows: Vec<ClusterRowView<'_>> = displayed_clusters
            .into_iter()
            .map(|c| ClusterRowView {
                directory: &c.directory,
                file_count: c.file_count,
                total_lines: c.total_lines,
                public_summary: format!(
                    "{}t / {}f",
                    c.public_types_count, c.public_functions_count
                ),
                owner: c.owner.as_deref().unwrap_or("—"),
                imports: format_capped_list(&c.external_dir_imports, 3, "—"),
                test_count: c.test_count,
            })
            .collect();

        let modules: Vec<ModuleRowView<'_>> = if include_symbols {
            view.modules
                .iter()
                .map(|m| ModuleRowView {
                    module: &m.module,
                    file: &m.file,
                    lines: m.lines,
                    owns_glob: &m.owns_glob,
                    public_types: format_backtick_list(&m.public_types),
                    public_functions: format_backtick_list(&m.public_functions),
                    internal_symbols: format_backtick_list(&m.internal_symbols),
                    imports: format_backtick_list(&m.crate_imports),
                })
                .collect()
        } else {
            Vec::new()
        };

        let filtered_tests: Vec<&str> = if include_symbols {
            view.tests.iter().map(String::as_str).collect()
        } else {
            Vec::new()
        };

        let subsystem_edges = if norm_prefix.is_none() && !compact {
            view.subsystem_edges
                .iter()
                .map(|edge| SubsystemEdgeRowView {
                    subsystem: &edge.subsystem,
                    imports: format_capped_list(&edge.imports, 6, "— (foundation)"),
                    imported_by: format_capped_list(&edge.imported_by, 6, "— (leaf)"),
                })
                .collect()
        } else {
            Vec::new()
        };
        let limit = if compact {
            10
        } else {
            view.candidate_forbids.len()
        };
        let candidate_forbids = view.candidate_forbids.iter().take(limit).collect();
        let entrypoints = if include_symbols {
            view.entrypoints.iter().collect()
        } else if compact {
            let mut shown_subsystems = BTreeSet::new();
            let (subsystems, remaining): (Vec<_>, Vec<_>) =
                representative_entrypoints(&view.entrypoints).partition(|entry| {
                    shown_subsystems.insert(subsystem_group_for_file(&entry.file))
                });
            subsystems.into_iter().chain(remaining).take(11).collect()
        } else {
            representative_entrypoints(&view.entrypoints).collect()
        };

        let tpl = ScanTemplate {
            cluster_count: view.clusters.len(),
            file_count,
            total_lines,
            empty_message: view.message.as_deref(),
            languages,
            total_types,
            total_fns,
            total_tests: view.tests.len(),
            ignore_summary,
            omitted_clusters: view.clusters.len() - cluster_rows.len(),
            clusters: cluster_rows,
            subsystem_edges,
            hubs: &view.hubs[..view.hubs.len().min(if compact { 3 } else { 10 })],
            entrypoints,
            candidate_forbids,
            include_symbols,
            path_prefix: norm_prefix.as_deref(),
            modules,
            filtered_tests,
            unresolved_symbol_count: view.unresolved_symbol_count,
        };
        let mut rendered = tpl.render().expect("scan.md template rendering");
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        rendered
    }
}

#[derive(Template)]
#[template(path = "scan.md", escape = "none")]
struct ScanTemplate<'a> {
    cluster_count: usize,
    file_count: usize,
    total_lines: usize,
    empty_message: Option<&'a str>,
    languages: String,
    total_types: usize,
    total_fns: usize,
    total_tests: usize,
    ignore_summary: Option<String>,
    clusters: Vec<ClusterRowView<'a>>,
    subsystem_edges: Vec<SubsystemEdgeRowView<'a>>,
    hubs: &'a [ImportHub],
    candidate_forbids: Vec<&'a CandidateForbid>,
    entrypoints: Vec<&'a ScanEntrypoint>,
    omitted_clusters: usize,
    include_symbols: bool,
    path_prefix: Option<&'a str>,
    modules: Vec<ModuleRowView<'a>>,
    filtered_tests: Vec<&'a str>,
    unresolved_symbol_count: usize,
}

struct ClusterRowView<'a> {
    directory: &'a str,
    file_count: usize,
    total_lines: usize,
    public_summary: String,
    owner: &'a str,
    imports: String,
    test_count: usize,
}

struct SubsystemEdgeRowView<'a> {
    subsystem: &'a str,
    imports: String,
    imported_by: String,
}

fn format_capped_list(items: &BTreeSet<String>, max_shown: usize, empty_label: &str) -> String {
    if items.is_empty() {
        return empty_label.to_string();
    }
    let shown = code_list(items.iter().take(max_shown));
    if items.len() > max_shown {
        format!("{shown} +{}", items.len() - max_shown)
    } else {
        shown
    }
}

struct ModuleRowView<'a> {
    module: &'a str,
    file: &'a str,
    lines: usize,
    owns_glob: &'a str,
    public_types: Option<String>,
    public_functions: Option<String>,
    internal_symbols: Option<String>,
    imports: Option<String>,
}

/// Extract Rust restricted visibility (`pub(crate)`, `pub(super)`, `pub(in ...)`) from a
/// non-public definition's normalized signature header.
fn restricted_rust_visibility(span: &SymbolSpan) -> Option<&str> {
    let decl = span.as_decl()?;
    if decl.is_public || decl.is_test || !decl.is_definition {
        return None;
    }
    let sig = decl.signature.as_deref()?;
    if !sig.starts_with("pub(") {
        return None;
    }
    let close = sig.find(')')?;
    Some(&sig[..=close])
}

fn format_backtick_list(items: &BTreeSet<String>) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    Some(code_list(items))
}

fn path_matches_prefix(file: &str, prefix: &str) -> bool {
    file == prefix
        || file
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) type BoundaryImports<'a> = BTreeMap<String, BTreeMap<String, BTreeSet<&'a str>>>;

pub(crate) fn record_boundary_import<'a>(
    imports: &mut BoundaryImports<'a>,
    file: &'a str,
    from: &str,
    to: &str,
) {
    if from != to {
        imports
            .entry(from.to_owned())
            .or_default()
            .entry(to.to_owned())
            .or_default()
            .insert(file);
    }
}

pub(crate) fn reverse_one_way_edges(imports: &BoundaryImports<'_>) -> Vec<CandidateForbid> {
    let mut forbids = Vec::new();
    for (from, targets) in imports {
        for (to, files) in targets {
            if !imports
                .get(to)
                .is_some_and(|reverse| reverse.contains_key(from))
            {
                forbids.push((
                    Reverse(files.len()),
                    CandidateForbid {
                        from: to.clone(),
                        to: from.clone(),
                    },
                ));
            }
        }
    }
    forbids.sort_unstable();
    forbids.into_iter().map(|(_, forbid)| forbid).collect()
}

fn child_cluster_for_file(file: &str) -> Option<&str> {
    let root = subsystem_group_for_file(file);
    let rest = file.strip_prefix(root)?.strip_prefix('/')?;
    let (child, _) = rest.split_once('/')?;
    Some(&file[..root.len() + 1 + child.len()])
}

pub(crate) fn find_entrypoints(
    index: &SymbolIndex,
    include_file: impl Fn(&str) -> bool,
) -> Vec<ScanEntrypoint> {
    let mut tests = BTreeMap::new();
    for test in index
        .verification_spans()
        .iter()
        .filter(|span| span.is_test())
    {
        let file = test.file.as_str();
        let symbol = test.canonical_name();
        if index
            .resolve_verification_target_in(Some(file), &symbol)
            .len()
            == 1
        {
            tests.entry(file).or_insert_with(|| ScanTestAnchor {
                file: file.to_owned(),
                symbol: symbol.into_owned(),
            });
        }
    }

    let mut colocated = BTreeMap::new();
    let mut declarations = BTreeMap::<&str, Vec<_>>::new();
    for span in index.spans().iter().filter(|span| {
        span.is_public_declaration() && !span.is_test() && span.qualified == span.name
    }) {
        let file = span.file.as_str();
        if include_file(file) {
            declarations.entry(file).or_default().push(span);
        }
    }
    for file in index.files().filter(|file| include_file(file)) {
        if let Some(test) = matching_test(file, &tests) {
            colocated.insert(file, test);
        }
    }

    let mut importers = BTreeMap::<_, BTreeSet<_>>::new();
    let mut forwarded_tests = BTreeMap::new();
    for file in index.files().filter(|file| include_file(file)) {
        for import in index.file_imports(file) {
            let reexport = import.import_binding().is_some_and(|b| b.is_reexport)
                || matches!(
                    import.import_ref(),
                    Some(ImportRef::TypeScriptPath {
                        bindings: Some(TypeScriptBindings::Reexport(_)),
                        ..
                    })
                );
            for target in index.resolve_import_targets(import) {
                if target == file {
                    continue;
                }
                for &decl in declarations.get(target.as_str()).into_iter().flatten() {
                    if !import_mentions(import, &decl.name) {
                        continue;
                    }
                    importers.entry(decl).or_default().insert(file);
                    if reexport && let Some(test) = colocated.get(file) {
                        forwarded_tests.entry(decl).or_insert(*test);
                    }
                }
            }
        }
    }

    let mut entries = Vec::new();
    for (file, spans) in declarations {
        for span in spans {
            let importer_count = importers.get(span).map_or(0, BTreeSet::len);
            let test = colocated.get(file).or_else(|| forwarded_tests.get(span));
            if importer_count == 0 && test.is_none() {
                continue;
            }
            if index.resolve_scoped_in(&BTreeSet::new(), Some(file), &span.qualified) == [span] {
                entries.push((
                    !span.kind().is_callable(),
                    ScanEntrypoint {
                        file: file.to_owned(),
                        symbol: span.qualified.clone(),
                        importer_count,
                        test: test.map(|test| (*test).clone()),
                    },
                ));
            }
        }
    }
    entries.sort_by(|(a_type, a), (b_type, b)| {
        (Reverse(a.importer_count), a_type, &a.file, &a.symbol).cmp(&(
            Reverse(b.importer_count),
            b_type,
            &b.file,
            &b.symbol,
        ))
    });
    entries.into_iter().map(|(_, entry)| entry).collect()
}

fn representative_entrypoints(entries: &[ScanEntrypoint]) -> impl Iterator<Item = &ScanEntrypoint> {
    let mut directories = BTreeSet::new();
    let (paired, unpaired) = entries
        .iter()
        .partition::<Vec<_>, _>(|entry| entry.test.is_some());
    paired
        .into_iter()
        .chain(unpaired)
        .filter(move |entry| directories.insert(dir_of(&entry.file)))
}

fn matching_test<'a>(
    file: &str,
    tests: &'a BTreeMap<&str, ScanTestAnchor>,
) -> Option<&'a ScanTestAnchor> {
    let (stem, ext) = file.rsplit_once('.')?;
    let (dir, basename) = stem.rsplit_once('/').unwrap_or(("", stem));
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    tests.get(file).or_else(|| {
        [
            format!("{stem}.test.{ext}"),
            format!("{stem}.spec.{ext}"),
            format!("{stem}_test.{ext}"),
            format!("{prefix}test_{basename}.{ext}"),
        ]
        .iter()
        .find_map(|test| tests.get(test.as_str()))
    })
}

fn import_mentions(import: &SymbolSpan, name: &str) -> bool {
    match import.import_ref() {
        Some(ImportRef::TypeScriptPath {
            bindings: Some(bindings),
            ..
        }) => match bindings {
            TypeScriptBindings::Import(names) => names.iter().any(|n| n == name || n == "*"),
            TypeScriptBindings::Reexport(TypeScriptExports::Named(names)) => names
                .iter()
                .any(|n| n.source.as_deref().is_none_or(|source| source == name)),
            TypeScriptBindings::Reexport(TypeScriptExports::Star) => true,
        },
        Some(ImportRef::RustPath(path)) => path
            .rsplit("::")
            .next()
            .is_some_and(|last| last == name || last == "*"),
        _ => true,
    }
}

fn build_ignore_summary(configured: &[String], suggested: &[String]) -> Option<String> {
    let mut parts = Vec::new();
    if !configured.is_empty() {
        parts.push(format!(
            "configured `[ael] ignore`: {}",
            code_list(configured)
        ));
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

fn attribute_test_to_cluster(test_file: &str, clusters: &BTreeSet<String>) -> Option<String> {
    let test_dir = dir_of(test_file);
    // 1. Exact or ancestor cluster directory match.
    let mut best: Option<&String> = None;
    for dir in clusters {
        let matches = if dir == "." {
            test_dir == "."
        } else {
            test_dir == dir.as_str()
                || test_dir
                    .strip_prefix(dir.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        };
        if matches && best.is_none_or(|b| dir.len() > b.len()) {
            best = Some(dir);
        }
    }
    if let Some(dir) = best {
        return Some(dir.clone());
    }
    // 2. Sibling `tests/` directory under the same package/crate root (e.g. `crates/foo/tests/...`
    //    -> `crates/foo/src`).
    if let Some((pkg_root, _)) = test_file.split_once("/tests/") {
        let src_dir = format!("{pkg_root}/src");
        if clusters.contains(&src_dir) {
            return Some(src_dir);
        }
        let prefix = format!("{pkg_root}/");
        if let Some(first) = clusters.iter().find(|d| d.starts_with(&prefix)) {
            return Some(first.clone());
        }
    }
    None
}

fn suggested_owns_glob(file: &str) -> String {
    for lang in LanguageId::ALL {
        for suffix in lang.dir_entry_suffixes() {
            if let Some(dir) = file.strip_suffix(suffix) {
                return format!("{}/**", escape_glob_path(dir));
            }
        }
    }
    escape_glob_path(file)
}

/// Emit the shortest unique `::`-aligned module-qualified anchor (e.g. `wal::Wal::append` or
/// `pager::flush`), falling back to `impl.symbol("<qualified>", file = "<file>")` when canonical
/// names collide across files.
fn scoped_declaration_anchor(index: &SymbolIndex, span: &SymbolSpan) -> Option<String> {
    let min_len = span.qualified.len();
    let suffixes = span.anchor_suffixes();

    let empty_scope = BTreeSet::new();
    for cand in suffixes
        .iter()
        .map(String::as_str)
        .filter(|c| c.len() > min_len)
        .chain(
            suffixes
                .iter()
                .map(String::as_str)
                .filter(|c| c.len() == min_len),
        )
    {
        let (resolution, _) = AnchorResolution::resolve_scoped(index, &empty_scope, cand);
        if matches!(resolution, AnchorResolution::Unique(s) if s == span) {
            return Some(cand.to_string());
        }
    }

    let sym_ref = ael_model::SymbolRef::in_file(&span.qualified, span.file.as_str());
    let (resolution, _) = AnchorResolution::resolve_scoped_ref(index, &empty_scope, &sym_ref);
    if matches!(resolution, AnchorResolution::Unique(s) if s == span) {
        return Some(format!(
            "impl.symbol(\"{}\", file = \"{}\")",
            span.qualified, span.file
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_pairs_public_entrypoints_with_colocated_tests_through_reexports() {
        let repo = ael_testkit::TestRepo::non_git();
        repo.write(
            "src/middleware/auth/index.ts",
            "export { verify } from './verify';",
        )
        .write(
            "src/middleware/auth/verify.ts",
            "export function verify() {}",
        )
        .write(
            "src/middleware/auth/index.test.ts",
            "it('verifies tokens', () => {});",
        )
        .write(
            "src/middleware/other/index.ts",
            "export function other() {}",
        )
        .write(
            "src/api/main.ts",
            "import { verify } from '../middleware/auth';",
        );

        let scan = RepoScan::from_index(&SymbolIndex::build(repo.root(), &[]));
        let compact = scan.render_markdown();
        assert!(
            compact.contains("verify.ts") && compact.contains("auth/index.test.ts"),
            "{compact}"
        );
        assert!(!compact.contains("other/index.ts"), "{compact}");
        let scoped = scan.render_markdown_filtered(true, Some("src/middleware/auth/verify.ts"));
        assert!(scoped.contains("index.test::verifies_tokens"), "{scoped}");
    }

    #[test]
    fn scan_ranks_one_way_sibling_edges_and_omits_mutual_edges() {
        let repo = ael_testkit::TestRepo::non_git();
        repo.write("src/pkg/base/main.ts", "export const base = 1;")
            .write(
                "src/pkg/worker/a.ts",
                "import { base } from '../base/main';",
            )
            .write(
                "src/pkg/worker/b.ts",
                "import { base } from '../base/main';",
            )
            .write("src/pkg/ui/a.ts", "import { base } from '../base/main';")
            .write("src/pkg/left/a.ts", "import '../right/a';")
            .write("src/pkg/right/a.ts", "import '../left/a';");
        let scan = RepoScan::from_index(&SymbolIndex::build(repo.root(), &[]));
        assert_eq!(
            scan.candidate_forbids,
            [
                CandidateForbid {
                    from: "src/pkg/base".into(),
                    to: "src/pkg/worker".into()
                },
                CandidateForbid {
                    from: "src/pkg/base".into(),
                    to: "src/pkg/ui".into()
                },
            ]
        );
    }

    #[test]
    fn barrel_module_owns_glob_matches_parent_cluster_when_child_clusters_exist() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(tmp.path().join("src/auth")).expect("mkdir");
        std::fs::write(
            tmp.path().join("src/index.ts"),
            "export * from \"./auth/tokens\";\n",
        )
        .expect("write index.ts");
        std::fs::write(
            tmp.path().join("src/auth/tokens.ts"),
            "export const MAX_LEN = 64;\nexport function verify(): boolean { return true; }\n",
        )
        .expect("write tokens.ts");
        let index = SymbolIndex::build(tmp.path(), &[]);
        let scan = RepoScan::from_index(&index);
        let src_cluster = scan
            .clusters
            .iter()
            .find(|c| c.directory == "src")
            .expect("src cluster");
        let index_mod = scan
            .modules
            .iter()
            .find(|m| m.file == "src/index.ts")
            .expect("index.ts module");
        assert_eq!(src_cluster.owns_globs, vec!["src/index.ts"]);
        assert_eq!(index_mod.owns_glob, "src/index.ts");
        assert!(
            index
                .spans()
                .iter()
                .any(|s| s.qualified == "MAX_LEN" && s.is_public()),
            "exported TS const should remain indexed and anchorable"
        );
    }

    #[test]
    fn subsystem_import_direction_highlights_leaf_and_foundation_layers() {
        let tmp = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(tmp.path().join("src/utils")).expect("mkdir utils");
        std::fs::create_dir_all(tmp.path().join("src/middleware/auth")).expect("mkdir mw");
        std::fs::create_dir_all(tmp.path().join("src/adapter/bun")).expect("mkdir adapter");
        std::fs::write(
            tmp.path().join("src/utils/hash.ts"),
            "export function hash(s: string): string { return s; }\n",
        )
        .expect("write utils");
        std::fs::write(
            tmp.path().join("src/middleware/auth/index.ts"),
            "import { hash } from '../../utils/hash';\nexport function auth(s: string) { return hash(s); }\n",
        )
        .expect("write mw");
        std::fs::write(
            tmp.path().join("src/adapter/bun/index.ts"),
            "import { hash } from '../../utils/hash';\nexport function bunServe(s: string) { return hash(s); }\n",
        )
        .expect("write adapter");

        let index = SymbolIndex::build(tmp.path(), &[]);
        let scan = RepoScan::from_index(&index);
        let md = scan.render_markdown();
        assert!(
            md.contains("## Subsystem import direction (candidate `forbids` boundaries)"),
            "expected subsystem direction table in full scan:\n{md}"
        );
        assert!(
            md.contains("| `src/adapter` | `src/utils` | — (leaf) |"),
            "adapter should appear as a leaf subsystem:\n{md}"
        );
        assert!(
            md.contains("| `src/utils` | — (foundation) | `src/adapter`, `src/middleware` |"),
            "utils should appear as a foundation subsystem:\n{md}"
        );
        // Path-scoped scans omit the repo-wide subsystem direction table to stay concise.
        let scoped_md = scan.render_markdown_filtered(true, Some("src/middleware"));
        assert!(
            !scoped_md.contains("## Subsystem import direction"),
            "scoped scan should omit repo-wide subsystem table:\n{scoped_md}"
        );
    }
}
