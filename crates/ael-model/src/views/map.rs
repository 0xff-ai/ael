//! Pure-Rust system map projection shared between `ael-engine` and `ael-wasm`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::reference_ids;
use crate::context::WorkspaceContext;
use crate::entity::{
    CodeRef, ComponentSpec, Effect, EffectSpec, Entity, EntityBody, EntityKey, EntityKind,
    EntityLayer, Regime,
};
use crate::graph::{Graph, ParsedBound};
use crate::workspace::Workspace;

/// Whether all available spec directories compiled successfully.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum CorpusStatus {
    Complete,
    Partial,
}

/// Whether `.ael/ael.pins` could be read. The map does not compare it with the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum MapPinStatus {
    Present,
    Missing,
    Unreadable,
}

impl MapPinStatus {
    /// Human-readable status label rendered in the system map header.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Missing => "missing",
            Self::Unreadable => "unreadable",
        }
    }
}

/// A component with local details: its place in the tree, its boundaries, and its statement.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapComponent {
    /// Direct forbid targets that permit explicit TypeScript type-only declarations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids_allowing_explicit_type_only_imports: Vec<String>,
    /// Component ID, without `component.`.
    pub id: String,
    /// Parent component ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Globs of the files the component owns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owns: Vec<String>,
    /// IDs of the components it declares forbidden.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids: Vec<String>,
    /// The statement on one line.
    pub statement: String,
}

/// A constraint or a system-wide invariant.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapRule {
    pub entity: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// The statement on one line.
    pub statement: String,
    /// Component IDs, and qualified keys of other kinds. Empty when the rule covers the system.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// A description can qualify the statement with runtime exceptions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Regimes in which the rule holds; any one is enough. Empty means it always holds.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub holds_in: BTreeSet<Regime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<ParsedBound>,
}

/// Effects an operation or flow forbids.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapEffectForbid {
    pub entity: String,
    pub effects: Vec<Effect>,
}

/// A matched entity that is not already rendered as a component, constraint, or invariant.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapMatchedEntity {
    pub entity: String,
    pub kind: EntityKind,
    pub title: String,
    /// The statement on one line.
    pub statement: String,
    /// Owning component ID, without `component.`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Declaration source location formatted as `file:line`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loc: Option<String>,
}

/// Counts cover all compiled entities, independent of the navigation limit.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapFacets {
    pub intent: usize,
    pub architecture: usize,
    pub behavior: usize,
    pub reasoning: usize,
    pub requirements: MapIds,
    pub decisions: MapIds,
    pub flows: MapIds,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapIds {
    pub ids: Vec<String>,
    pub omitted: usize,
}

impl MapFacets {
    fn record(&mut self, key: &EntityKey) {
        match key.kind.layer() {
            EntityLayer::Intent => self.intent += 1,
            EntityLayer::Architecture => self.architecture += 1,
            EntityLayer::Behavior => self.behavior += 1,
            EntityLayer::Reasoning => self.reasoning += 1,
        }
        let list = match key.kind {
            EntityKind::Requirement => &mut self.requirements,
            EntityKind::Decision => &mut self.decisions,
            EntityKind::Flow => &mut self.flows,
            _ => return,
        };
        // The graph iterates in key order.
        if list.ids.len() < 12 {
            list.ids.push(key.id.to_string());
        } else {
            list.omitted += 1;
        }
    }
}

/// The system map: workspace Context, components with what they own and forbid, then rules across them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapReport {
    /// `ael.System.title` when declared; otherwise the single root component's ID or `Repository`.
    pub system: String,
    /// Optional workspace Context (`ael.System` and `ael.Term`), omitted when empty.
    #[serde(default, skip_serializing_if = "WorkspaceContext::is_empty")]
    pub context: WorkspaceContext,
    pub corpus_status: CorpusStatus,
    pub total_entities: usize,
    pub facets: MapFacets,
    pub unverified_gaps: usize,
    pub pin_status: MapPinStatus,
    /// Detailed components, each subtree after its parent.
    pub components: Vec<MapComponent>,
    /// External components without declared forbids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_components: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<MapRule>,
    /// System-wide and cross-cutting invariants: unscoped, spanning multiple components, or scoped
    /// to a single root component.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<MapRule>,
    /// How many invariants are scoped below the system and left out of `invariants`.
    pub local_invariants: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden_effects: Vec<MapEffectForbid>,
    /// The trimmed keyword filter, when the map is filtered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Matched entities not already rendered as components, constraints, or invariants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched_entities: Vec<MapMatchedEntity>,
}

impl MapReport {
    /// Project the compiled spec, including the healthy entities of a partial workspace.
    #[must_use]
    pub fn from_workspace(ws: &Workspace, pin_status: MapPinStatus) -> Self {
        Self::from_workspace_filtered(ws, pin_status, None)
    }

    /// Project the compiled spec, optionally keeping only entities matching `query`.
    #[must_use]
    pub fn from_workspace_filtered(
        ws: &Workspace,
        pin_status: MapPinStatus,
        query: Option<&str>,
    ) -> Self {
        let graph = &ws.graph;
        let roots = graph.root_components();
        let trimmed = query.map(str::trim).filter(|q| !q.is_empty());
        let tokens: Vec<String> = trimmed
            .map(|q| q.split_ascii_whitespace().map(str::to_lowercase).collect())
            .unwrap_or_default();
        let filtered = !tokens.is_empty();
        let (match_counts, context) = if filtered {
            let mut match_counts = match_entities(graph, &tokens);
            let mut system_match = ws.context.system.as_ref().and_then(|s| {
                let haystack = [
                    Some(s.title.as_str()),
                    Some(s.statement.as_str()),
                    s.description.as_deref(),
                    s.rationale.as_deref(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n")
                .to_lowercase();
                let count = token_match_count(&haystack, &tokens);
                (count > 0).then_some(count)
            });
            let mut term_matches: Vec<(usize, usize)> = ws
                .context
                .terms
                .iter()
                .enumerate()
                .filter_map(|(idx, t)| {
                    let haystack = [t.title.as_str(), t.statement.as_str()]
                        .into_iter()
                        .chain(t.avoid.iter().map(String::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                        .to_lowercase();
                    let count = token_match_count(&haystack, &tokens);
                    (count > 0).then_some((idx, count))
                })
                .collect();
            let all_tokens = tokens.len();
            let has_all = match_counts
                .values()
                .copied()
                .chain(system_match)
                .chain(term_matches.iter().map(|&(_, count)| count))
                .any(|count| count == all_tokens);
            let keep = |count: usize| !has_all || count == all_tokens;
            match_counts.retain(|_, count| keep(*count));
            system_match = system_match.filter(|&count| keep(count));
            term_matches.retain(|&(_, count)| keep(count));
            let context = WorkspaceContext {
                system: system_match.and_then(|_| ws.context.system.clone()),
                terms: term_matches
                    .into_iter()
                    .map(|(idx, _)| ws.context.terms[idx].clone())
                    .collect(),
            };
            (match_counts, context)
        } else {
            (BTreeMap::new(), ws.context.clone())
        };
        let matched_keys: BTreeSet<EntityKey> = match_counts.keys().cloned().collect();
        let kept_components = if filtered {
            kept_components(graph, &matched_keys)
        } else {
            BTreeSet::new()
        };
        let system = ws
            .context
            .system
            .as_ref()
            .map(|sys| sys.title.clone())
            .unwrap_or_else(|| match roots.as_slice() {
                [root] => root.key.id.to_string(),
                _ => "Repository".to_owned(),
            });
        let mut map = Self {
            system,
            context,
            corpus_status: if ws.compile_errors().is_empty() {
                CorpusStatus::Complete
            } else {
                CorpusStatus::Partial
            },
            total_entities: graph.entities.len(),
            facets: MapFacets::default(),
            unverified_gaps: graph.impl_bindings.values().map(|b| b.gaps.len()).sum(),
            pin_status,
            components: Vec::new(),
            external_components: Vec::new(),
            constraints: Vec::new(),
            invariants: Vec::new(),
            local_invariants: 0,
            forbidden_effects: Vec::new(),
            query: if filtered {
                trimmed.map(str::to_owned)
            } else {
                None
            },
            matched_entities: Vec::new(),
        };

        for (key, entity) in &graph.entities {
            map.facets.record(key);
            let included = !filtered || matched_keys.contains(key);
            match &entity.body {
                EntityBody::Component(spec) if spec.is_external() && spec.forbids.is_empty() => {
                    if included {
                        map.external_components.push(key.id.to_string());
                    }
                }
                EntityBody::Component(spec) => {
                    if !filtered || kept_components.contains(key) {
                        map.components
                            .push(MapComponent::from_spec(graph, entity, spec));
                    }
                }
                EntityBody::Constraint(spec) if included => {
                    map.constraints.push(MapRule::from_entity(
                        graph,
                        entity,
                        spec.category.as_ref(),
                        compact_scope(&spec.scope, &roots),
                    ));
                }
                EntityBody::Invariant(spec) => {
                    if !filtered
                        && !(spec.scope.is_empty()
                            || spec.scope.len() >= 2
                            || (roots.len() == 1 && spec.scope.contains(&roots[0].key)))
                    {
                        map.local_invariants += 1;
                    } else if included {
                        map.invariants.push(MapRule::from_entity(
                            graph,
                            entity,
                            spec.category.as_ref(),
                            compact_scope(&spec.scope, &roots),
                        ));
                    }
                }
                EntityBody::Operation(spec) if included => {
                    map.record_forbidden_effects(entity, &spec.effects);
                }
                EntityBody::Flow(spec) if included => {
                    map.record_forbidden_effects(entity, &spec.effects);
                }
                _ => {}
            }
        }

        if filtered {
            map.matched_entities = matched_entities(graph, &matched_keys, &match_counts);
        }
        order_components(&mut map.components);
        map
    }

    fn record_forbidden_effects(&mut self, entity: &Entity, spec: &EffectSpec) {
        if !spec.forbids.is_empty() {
            self.forbidden_effects.push(MapEffectForbid {
                entity: entity.key.to_string(),
                effects: spec.forbids.iter().copied().collect(),
            });
        }
    }
}

impl MapComponent {
    fn from_spec(graph: &Graph, entity: &Entity, spec: &ComponentSpec) -> Self {
        Self {
            forbids_allowing_explicit_type_only_imports: spec
                .forbids
                .iter()
                .filter(|f| f.allow_explicit_type_only_imports)
                .map(|f| f.key().id.to_string())
                .collect(),
            id: entity.key.id.to_string(),
            parent: spec
                .parent
                .as_ref()
                .map(|parent| parent.key().id.to_string()),
            owns: graph
                .owned_globs(&entity.key)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            forbids: spec
                .forbids
                .iter()
                .map(|forbid| forbid.key().id.to_string())
                .collect(),
            statement: one_line(&entity.statement),
        }
    }
}

impl MapRule {
    fn from_entity(graph: &Graph, entity: &Entity, category: &str, scope: &[EntityKey]) -> Self {
        Self {
            entity: entity.key.to_string(),
            category: category.to_owned(),
            statement: one_line(&entity.statement),
            description: entity.description.as_deref().map(one_line),
            holds_in: entity.holds_in().clone(),
            assumes: entity
                .as_invariant()
                .map(|inv| reference_ids(&inv.assumes))
                .unwrap_or_default(),
            bounds: graph.bounds_for_entity(&entity.key),
            scope: scope
                .iter()
                .map(|key| {
                    if key.kind == EntityKind::Component {
                        key.id.to_string()
                    } else {
                        key.to_string()
                    }
                })
                .collect(),
        }
    }
}

const MAX_MATCHED_ENTITIES: usize = 40;

fn match_entities(graph: &Graph, tokens: &[String]) -> BTreeMap<EntityKey, usize> {
    let mut counts = BTreeMap::new();
    for (key, entity) in &graph.entities {
        let haystack = search_haystack(graph, entity);
        let count = token_match_count(&haystack, tokens);
        if count > 0 {
            counts.insert(key.clone(), count);
        }
    }
    counts
}

fn token_match_count(haystack: &str, tokens: &[String]) -> usize {
    tokens
        .iter()
        .filter(|token| haystack.contains(token.as_str()))
        .count()
}

fn kept_components(graph: &Graph, matched: &BTreeSet<EntityKey>) -> BTreeSet<EntityKey> {
    let mut kept = BTreeSet::new();
    for key in matched {
        if let Some(owner) = graph.owning_component(key) {
            kept.insert(owner);
        }
    }
    let owners: Vec<EntityKey> = kept.iter().cloned().collect();
    for key in owners {
        kept.extend(graph.component_ancestors(&key));
    }
    kept
}

fn matched_entities(
    graph: &Graph,
    matched: &BTreeSet<EntityKey>,
    counts: &BTreeMap<EntityKey, usize>,
) -> Vec<MapMatchedEntity> {
    let mut candidates: Vec<&Entity> = matched
        .iter()
        .filter(|key| {
            !matches!(
                key.kind,
                EntityKind::Component | EntityKind::Constraint | EntityKind::Invariant
            )
        })
        .filter_map(|key| graph.entities.get(key))
        .collect();
    if candidates.len() > MAX_MATCHED_ENTITIES {
        // Candidates arrive in key order, so a stable count sort keeps key order within ties.
        candidates.sort_by(|a, b| counts.get(&b.key).cmp(&counts.get(&a.key)));
        candidates.truncate(MAX_MATCHED_ENTITIES);
        candidates.sort_by(|a, b| a.key.cmp(&b.key));
    }
    candidates
        .into_iter()
        .map(|entity| MapMatchedEntity {
            entity: entity.key.to_string(),
            kind: entity.key.kind,
            title: entity.title.clone(),
            statement: one_line(&entity.statement),
            owner: graph
                .owning_component(&entity.key)
                .map(|owner| owner.id.to_string()),
            loc: entity
                .loc
                .as_ref()
                .map(|loc| format!("{}:{}", loc.file.display(), loc.line)),
        })
        .collect()
}

fn search_haystack(graph: &Graph, entity: &Entity) -> String {
    let mut haystack = String::new();
    let mut push = |text: &str| {
        haystack.push_str(text);
        haystack.push('\n');
    };
    push(&entity.key.to_string());
    push(&entity.title);
    push(&entity.statement);
    if let Some(description) = entity.description.as_deref() {
        push(description);
    }
    if let Some(rationale) = entity.rationale.as_deref() {
        push(rationale);
    }
    match &entity.body {
        EntityBody::Component(spec) => {
            for forbid in &spec.forbids {
                push(&forbid.key().to_string());
                if let Some(reason) = forbid.reason.as_deref() {
                    push(reason);
                }
            }
        }
        EntityBody::Operation(spec) => {
            for condition in spec.pre.iter().chain(&spec.post) {
                push(condition);
            }
            for (name, description) in &spec.errors {
                push(name);
                push(description);
            }
        }
        EntityBody::Decision(spec) => {
            for (alternative, reason) in &spec.rejected_alternatives {
                push(alternative);
                push(reason);
            }
        }
        EntityBody::Assumption(spec) => push(&spec.if_broken),
        _ => {}
    }
    if let Some(binding) = graph.impl_bindings.get(&entity.key) {
        for code in &binding.code {
            match code {
                CodeRef::Package(_) => continue,
                CodeRef::Symbol(symbol) => push(&symbol.name),
                CodeRef::Label(label) => push(&label.tag),
                CodeRef::File(_) => {}
                CodeRef::Glob(glob) => push(&glob.pattern),
            }
            if let Some(path) = code.file_path() {
                push(path);
            }
            if let Some(purpose) = code.purpose() {
                push(purpose);
            }
        }
        for gap in &binding.gaps {
            push(&gap.reason);
        }
        for verifier in &binding.verifiers {
            push(&verifier.display_target());
            if let Some(path) = verifier.file_path() {
                push(path);
            }
            if let Some(purpose) = verifier.purpose() {
                push(purpose);
            }
        }
    }
    haystack.to_lowercase()
}

fn order_components(components: &mut [MapComponent]) {
    let parents: BTreeMap<_, _> = components
        .iter()
        .map(|component| (component.id.clone(), component.parent.clone()))
        .collect();
    components.sort_by_cached_key(|component| {
        let mut path = vec![component.id.clone()];
        while let Some(Some(parent)) = parents.get(path.last().expect("starts with component ID")) {
            if path.contains(parent) || !parents.contains_key(parent) {
                break;
            }
            path.push(parent.clone());
        }
        path.reverse();
        path
    });
}

fn compact_scope<'a>(scope: &'a [EntityKey], roots: &[&Entity]) -> &'a [EntityKey] {
    if scope.len() == roots.len() && roots.iter().all(|root| scope.contains(&root.key)) {
        &[]
    } else {
        scope
    }
}

/// Collapse runs of ASCII/Unicode whitespace into single spaces for one-line summaries.
#[must_use]
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{GlobRef, ImplBinding, SourceLoc, SystemContext, Term};

    fn entity(value: Value, loc: Option<(&str, u64)>) -> Entity {
        let mut fields = value.as_object().unwrap().clone();
        fields.entry("title").or_insert_with(|| json!("Fixture"));
        let mut e = Entity::from_raw_map(fields).unwrap();
        e.loc = loc.map(|(file, line)| SourceLoc {
            file: file.into(),
            line,
        });
        e
    }

    fn comp(id: &str) -> Value {
        json!({"kind": "component", "id": id})
    }

    fn comp_ids(map: &MapReport) -> Vec<&str> {
        map.components.iter().map(|c| c.id.as_str()).collect()
    }

    fn matched_ids(map: &MapReport) -> Vec<&str> {
        map.matched_entities
            .iter()
            .map(|m| m.entity.as_str())
            .collect()
    }

    fn filtered(ws: &Workspace, query: &str) -> MapReport {
        MapReport::from_workspace_filtered(ws, MapPinStatus::Present, Some(query))
    }

    fn scheduler_workspace() -> Workspace {
        let scheduler = entity(
            json!({
                "kind": "component",
                "id": "scheduler",
                "parent": comp("runtime"),
                "statement": "Drives task polling.",
                "forbids": [{"target": comp("io"), "reason": "Independent of reactor."}]
            }),
            Some((".ael/arch.k", 10)),
        );
        let binding = ImplBinding {
            target: scheduler.key.clone(),
            code: vec![CodeRef::Glob(GlobRef::new("src/task-pool/**"))],
            verifiers: Vec::new(),
            gaps: Vec::new(),
            loc: None,
        };
        let entities = vec![
            entity(
                json!({"kind": "component", "id": "runtime", "statement": "Async runtime."}),
                Some((".ael/arch.k", 1)),
            ),
            scheduler,
            entity(
                json!({"kind": "component", "id": "io", "parent": comp("runtime"), "statement": "Handles I/O."}),
                Some((".ael/arch.k", 20)),
            ),
            entity(
                json!({"kind": "invariant", "id": "scheduler_local", "scope": [comp("scheduler")], "statement": "Scheduler keeps its local contract."}),
                Some((".ael/intent.k", 5)),
            ),
            entity(
                json!({"kind": "invariant", "id": "runtime_global", "statement": "Always valid."}),
                Some((".ael/intent.k", 6)),
            ),
            entity(
                json!({"kind": "operation", "id": "poll_tasks", "component": comp("scheduler"), "statement": "Poll scheduler tasks.", "effects": {"forbids": ["io"]}}),
                Some((".ael/behavior.k", 42)),
            ),
            entity(
                json!({"kind": "decision", "id": "single_threaded", "statement": "Keep scheduler single-threaded."}),
                Some((".ael/reasoning.k", 17)),
            ),
            entity(
                json!({"kind": "requirement", "id": "fairness", "statement": "Scheduler fairness."}),
                Some((".ael/intent.k", 9)),
            ),
        ];
        Workspace {
            graph: Graph::build_with_overlays(
                entities,
                vec![binding],
                vec![],
                Default::default(),
                vec![],
            ),
            context: WorkspaceContext {
                system: Some(SystemContext {
                    title: "Scheduler Service".into(),
                    statement: "Runs scheduler work.".into(),
                    description: Some("Background scheduling service.".into()),
                    rationale: None,
                    loc: None,
                }),
                terms: vec![
                    Term {
                        title: "Scheduler".into(),
                        statement: "Drives task polling.".into(),
                        avoid: vec![],
                        loc: None,
                    },
                    Term {
                        title: "Fairness".into(),
                        statement: "Balanced scheduling.".into(),
                        avoid: vec!["starvation".into()],
                        loc: None,
                    },
                ],
            },
            ..Workspace::default()
        }
    }

    #[test]
    fn map_filter_unfiltered_parity_and_zero_matches() {
        let ws = scheduler_workspace();
        let plain = MapReport::from_workspace(&ws, MapPinStatus::Present);
        let wire = serde_json::to_value(&plain).unwrap();
        assert_eq!(plain.context, ws.context);
        assert_eq!(
            wire,
            serde_json::to_value(MapReport::from_workspace_filtered(
                &ws,
                MapPinStatus::Present,
                None
            ))
            .unwrap()
        );
        assert_eq!(wire, serde_json::to_value(filtered(&ws, " \t ")).unwrap());
        assert!(wire.get("query").is_none() && wire.get("matched_entities").is_none());

        let zero = filtered(&ws, "nothingmatches");
        assert_eq!(zero.query.as_deref(), Some("nothingmatches"));
        assert!(
            zero.components.is_empty()
                && zero.constraints.is_empty()
                && zero.invariants.is_empty()
                && zero.matched_entities.is_empty()
                && zero.context.is_empty()
        );
    }

    #[test]
    fn map_filter_keeps_ancestors_local_invariants_entities_and_context() {
        let ws = scheduler_workspace();
        let map = filtered(&ws, "  scheduler  ");
        assert_eq!(map.query.as_deref(), Some("scheduler"));
        assert_eq!(comp_ids(&map), ["runtime", "scheduler"]);
        assert_eq!(map.local_invariants, 0);
        assert_eq!(
            map.invariants
                .iter()
                .map(|r| r.entity.as_str())
                .collect::<Vec<_>>(),
            ["invariant.scheduler_local"]
        );
        assert_eq!(
            map.matched_entities
                .iter()
                .map(|m| (m.entity.as_str(), m.owner.as_deref(), m.loc.as_deref()))
                .collect::<Vec<_>>(),
            [
                ("requirement.fairness", None, Some(".ael/intent.k:9")),
                (
                    "operation.poll_tasks",
                    Some("scheduler"),
                    Some(".ael/behavior.k:42")
                ),
                (
                    "decision.single_threaded",
                    None,
                    Some(".ael/reasoning.k:17")
                ),
            ]
        );
        assert_eq!(
            serde_json::to_value(&map.forbidden_effects).unwrap(),
            json!([{"entity": "operation.poll_tasks", "effects": ["io"]}])
        );

        let by_term = filtered(&ws, "starvation");
        assert_eq!(by_term.system, "Scheduler Service");
        assert!(by_term.context.system.is_none());
        assert_eq!(
            by_term
                .context
                .terms
                .iter()
                .map(|t| t.title.as_str())
                .collect::<Vec<_>>(),
            ["Fairness"]
        );

        let by_system = filtered(&ws, "background scheduling");
        assert!(by_system.context.system.is_some() && by_system.context.terms.is_empty());
    }

    #[test]
    fn map_filter_matches_tokens_across_fields_and_bindings() {
        let ws = scheduler_workspace();
        // Every token must match.
        let all = filtered(&ws, "scheduler poll");
        assert_eq!(matched_ids(&all), ["operation.poll_tasks"]);
        assert_eq!(comp_ids(&all), ["runtime", "scheduler"]);
        // No entity matches both tokens, so either one is enough.
        assert_eq!(
            matched_ids(&filtered(&ws, "poll fairness")),
            ["requirement.fairness", "operation.poll_tasks"]
        );
        // Structured fields and `impl.Bind` globs are searched too.
        for query in ["task-pool", "reactor"] {
            assert_eq!(
                comp_ids(&filtered(&ws, query)),
                ["runtime", "scheduler"],
                "{query}"
            );
        }
    }
}
