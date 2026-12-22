use super::Changes;
use crate::{EdgePrecision, bound::BoundWorkspace, error::EngineResult};
use ael_ast::{IndexConfig, model::ImportRoute, normalize_repo_path};
use ael_model::EntityKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BoundaryFinding {
    Undeclared {
        from: String,
        to: String,
        importing_files: usize,
        samples: Vec<String>,
        precision: EdgePrecision,
    },
    Unobserved {
        from: String,
        to: String,
        transitive: usize,
        purpose: Option<String>,
    },
    MultiOwned {
        file: String,
        components: Vec<String>,
    },
    Unowned {
        file: String,
    },
}

pub(super) fn collect(
    bound: &BoundWorkspace<'_>,
    config: &IndexConfig,
    focus: &BTreeSet<String>,
    changes: Option<&Changes>,
) -> EngineResult<Vec<BoundaryFinding>> {
    let graph = bound.graph();
    let mut findings = Vec::new();
    let mut touched = BTreeSet::new();
    let mut ancestors = BTreeMap::new();
    let mut declared = BTreeMap::new();
    for (key, entity) in &graph.entities {
        let Some(component) = entity.as_component() else {
            continue;
        };
        let id = key.id.as_str();
        ancestors.insert(
            key,
            graph
                .component_ancestors(key)
                .into_iter()
                .collect::<BTreeSet<_>>(),
        );
        if changes.is_some_and(|c| c.entities.contains(key)) {
            touched.insert(id);
        }
        for dependency in &component.uses {
            declared.insert(
                (
                    id.to_owned(),
                    dependency.target.key().id.as_str().to_owned(),
                ),
                dependency.purpose.clone(),
            );
        }
    }
    let assets = bound.tracked_asset_files(&config.track_assets, &config.exclude)?;
    let files: BTreeSet<_> = bound.index().parsed_files().chain(assets).collect();
    if let Some(changes) = changes {
        for file in &changes.files {
            touched.extend(
                bound
                    .file_components(file)
                    .into_iter()
                    .map(|key| key.id.as_str()),
            );
        }
    }
    let relevant = |from: &str, to: &str| {
        (focus.is_empty() || focus.contains(from) || focus.contains(to))
            && (changes.is_none() || touched.contains(from) || touched.contains(to))
    };
    if !ancestors.is_empty() {
        let observed = ObservedImports::collect(bound);
        for (pair, edge) in observed.direct_edges {
            if declared.remove(&pair).is_some() {
                continue;
            }
            let (from, to) = pair;
            if relevant(&from, &to) {
                findings.push(BoundaryFinding::Undeclared {
                    from,
                    to,
                    importing_files: edge.files.len(),
                    samples: edge.samples,
                    precision: EdgePrecision::for_c_presence(edge.has_transitive_includes),
                });
            }
        }
        for (pair, purpose) in declared {
            let transitive = observed.transitive_only.get(&pair).map_or(0, BTreeSet::len);
            let (from, to) = pair;
            if relevant(&from, &to) {
                findings.push(BoundaryFinding::Unobserved {
                    from,
                    to,
                    transitive,
                    purpose,
                });
            }
        }
    }
    for file in files {
        let owners: Vec<&EntityKey> = bound.file_components(file).into_iter().collect();
        if !focus.is_empty() && !owners.iter().any(|key| focus.contains(key.id.as_str())) {
            continue;
        }
        if changes.is_some_and(|c| {
            !c.files.contains(file) && !owners.iter().any(|key| c.entities.contains(*key))
        }) {
            continue;
        }
        if owners.is_empty() {
            findings.push(BoundaryFinding::Unowned {
                file: file.to_owned(),
            });
        } else if owners.iter().enumerate().any(|(i, a)| {
            owners[i + 1..]
                .iter()
                .any(|b| !ancestors[a].contains(*b) && !ancestors[b].contains(*a))
        }) {
            findings.push(BoundaryFinding::MultiOwned {
                file: file.to_owned(),
                components: owners.iter().map(|key| key.id.to_string()).collect(),
            });
        }
    }
    Ok(findings)
}

#[derive(Default)]
struct DirectEdgeAcc {
    files: BTreeSet<String>,
    samples: Vec<String>,
    has_transitive_includes: bool,
}

#[derive(Default)]
struct ObservedImports {
    direct_edges: BTreeMap<(String, String), DirectEdgeAcc>,
    transitive_only: BTreeMap<(String, String), BTreeSet<String>>,
}

impl ObservedImports {
    fn collect(bound: &BoundWorkspace<'_>) -> Self {
        let index = bound.index();
        let mut observed = Self::default();
        let parsed_files: Vec<&str> = index.parsed_files().collect();
        let resolve_file = |file: &str| {
            let has_transitive_includes = ael_langs::builtins()
                .language_for_path(Path::new(file))
                .is_some_and(|meta| meta.capabilities.has_transitive_includes());
            let src_owners: Vec<&str> = bound
                .primary_file_components(file)
                .into_iter()
                .map(|k| k.id.as_str())
                .collect();
            let mut span_hits = Vec::new();
            for span in index.file_imports(file) {
                let resolution = index.resolve_import(span);
                let mut direct_target_comps: BTreeSet<&str> = bound
                    .project_external_imports(resolution.direct_external(span))
                    .into_keys()
                    .map(|key| key.id.as_str())
                    .collect();
                let mut transitive_target_comps: BTreeSet<&str> = BTreeSet::new();

                for (target, route) in resolution.reachable_files(span) {
                    let target_file = normalize_repo_path(&target.file);
                    if target_file == file {
                        continue;
                    }
                    let is_transitive_c = route == ImportRoute::TransitiveInclude;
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
            (has_transitive_includes, src_owners, span_hits)
        };
        let per_file = crate::maybe_par_map(&parsed_files, |&file| (file, resolve_file(file)));

        for (file, (has_transitive_includes, src_owners, span_hits)) in per_file {
            for (line, direct_target_comps, transitive_target_comps) in span_hits {
                for &src_id in &src_owners {
                    for &dst_id in &direct_target_comps {
                        if dst_id == src_id {
                            continue;
                        }
                        let entry = observed
                            .direct_edges
                            .entry((src_id.to_owned(), dst_id.to_owned()))
                            .or_default();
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
