//! Semantic neighborhood expansion and memoized transitive operation footprints on
//! [`ContextBuilder`].

use std::collections::BTreeSet;
use std::str::FromStr;

use ael_ast::{SymbolSpan, normalize_repo_path};
use ael_model::views::ContextScope;
use ael_model::views::context::ContextNeighborhood;
use ael_model::{EntityKey, EntityKind};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::context::{BuiltContext, ContextBuilder};
use crate::target::TargetSpec;

impl ContextBuilder<'_> {
    fn query_path_exists(&self, path: &str) -> bool {
        let normalized = normalize_repo_path(path);
        self.bound.repo_files().contains(normalized.as_ref())
            || self.bound.index().contains_file(normalized.as_ref())
            || self.bound.index().role(normalized.as_ref()).is_some()
            || self
                .bound
                .repo_root()
                .is_some_and(|root| root.join(normalized.as_ref()).exists())
    }

    fn resolve_query_roots(&self, query: &str) -> Vec<EntityKey> {
        let graph = self.bound.graph();
        if let Some(entity) = graph.resolve_exact(query) {
            return vec![entity.key.clone()];
        }
        let searched: Vec<EntityKey> = graph
            .search(query)
            .into_iter()
            .map(|hit| hit.key.clone())
            .collect();
        if !searched.is_empty() {
            return searched;
        }
        if EntityKey::from_str(query.trim()).is_ok() {
            return Vec::new();
        }
        let index = self.bound.index();
        let spec =
            TargetSpec::parse_with_index(query, |path| self.query_path_exists(path), Some(index));
        match &spec {
            TargetSpec::Symbol(_) => match spec.resolve(index) {
                Ok(target) => target
                    .symbol
                    .map(|span| entities_for_symbol_span(self.bound, span))
                    .unwrap_or_default(),
                Err(error) if error.code == ael_model::views::ItemErrorCode::AmbiguousTarget => {
                    let mut keys = BTreeSet::new();
                    for span in index.exact_name_candidates(query) {
                        if span.as_decl().is_some() {
                            keys.extend(entities_for_symbol_span(self.bound, span));
                        }
                    }
                    keys.into_iter().collect()
                }
                Err(_) => Vec::new(),
            },
            TargetSpec::File(path) | TargetSpec::FileSymbol { file: path, .. } => {
                if !self.query_path_exists(path) {
                    return Vec::new();
                }
                match spec.resolve(index) {
                    Ok(target) => {
                        if let Some(span) = target.symbol {
                            entities_for_symbol_span(self.bound, span)
                        } else {
                            let normalized = normalize_repo_path(&target.file);
                            entities_for_file(self.bound, normalized.as_ref())
                        }
                    }
                    Err(_) => Vec::new(),
                }
            }
        }
    }

    pub(crate) fn expand_neighborhood(
        &self,
        queries: &[String],
        explicit_scope: Option<ContextScope>,
    ) -> (BTreeSet<EntityKey>, BuiltContext) {
        let graph = self.bound.graph();
        let root_keys: BTreeSet<_> = queries
            .iter()
            .flat_map(|query| self.resolve_query_roots(query))
            .collect();
        let scope = explicit_scope.unwrap_or(if root_keys.len() == 1 {
            ContextScope::Essential
        } else {
            ContextScope::Full
        });
        let mut neighborhood = ContextNeighborhood::new(graph, root_keys.clone());
        let inner = neighborhood.project(graph, &graph.forbidden_component_origins(), scope);
        let full_neighbor_count = neighborhood
            .keys(ContextScope::Full)
            .filter(|key| !root_keys.contains(key) && graph.entities.contains_key(*key))
            .count();
        let root_edges = root_keys
            .iter()
            .flat_map(|key| graph.outgoing(key).iter().chain(graph.incoming(key)))
            .cloned()
            .collect();
        let direct_invariants = neighborhood.direct_invariants;
        let entity_distance = neighborhood.entity_distance;

        let envelope = BuiltContext {
            envelope: inner,
            root_edges,
            full_neighbor_count,
            direct_invariants,
            entity_distance,
        };

        (root_keys, envelope)
    }
}

/// Collect entities whose code anchors or verifier bindings resolve to `span`.
fn entities_for_symbol_span(bound: &BoundWorkspace<'_>, span: &SymbolSpan) -> Vec<EntityKey> {
    let mut keys: BTreeSet<EntityKey> = bound
        .concrete_owners(span)
        .chain(bound.symbol_owners(span))
        .cloned()
        .collect();
    keys.extend(bound.verifier_entities_for_span(span.file.as_str(), span, false));
    if keys.is_empty() {
        keys.extend(
            bound
                .primary_file_components(span.file.as_str())
                .into_iter()
                .cloned(),
        );
        keys.extend(
            entities_bound_to_file(bound, span.file.as_str())
                .into_iter()
                .filter(|key| key.kind == EntityKind::Operation),
        );
    }
    keys.into_iter().collect()
}

/// Collect entities directly bound to `file`, plus its owning component(s).
fn entities_for_file(bound: &BoundWorkspace<'_>, file: &str) -> Vec<EntityKey> {
    let normalized = normalize_repo_path(file);
    let mut keys = entities_bound_to_file(bound, normalized.as_ref());
    keys.extend(
        bound
            .file_components(normalized.as_ref())
            .into_iter()
            .cloned(),
    );
    keys.extend(
        bound
            .entities_for_verifier_path(normalized.as_ref(), bound.index())
            .into_iter()
            .map(|entity| entity.key.clone()),
    );
    keys.into_iter().collect()
}

fn entities_bound_to_file(bound: &BoundWorkspace<'_>, file: &str) -> BTreeSet<EntityKey> {
    let graph = bound.graph();
    let normalized = normalize_repo_path(file);
    let file = normalized.as_ref();
    graph
        .impl_bindings
        .iter()
        .filter(|(entity_key, binding)| {
            binding.symbol_refs().any(|symbol| {
                match bound.resolve_symbol_for(entity_key, symbol).0 {
                    AnchorResolution::Unique(span) => span.file.as_str() == file,
                    AnchorResolution::Missing | AnchorResolution::Ambiguous => {
                        bound.pinned_code_file(entity_key, symbol) == Some(file)
                    }
                }
            }) || binding
                .file_refs()
                .any(|file_ref| normalize_repo_path(&file_ref.path).as_ref() == file)
        })
        .map(|(entity_key, _)| entity_key.clone())
        .collect()
}
