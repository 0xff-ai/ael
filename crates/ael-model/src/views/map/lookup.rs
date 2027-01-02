//! What `ael map <keyword>...` answers: one component, or the entities that match best.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::bm25::{self, Document};
use super::{CorpusStatus, one_line};
use crate::context::Term;
use crate::entity::{CodeRef, Entity, EntityBody, EntityKey, EntityKind, Regime};
use crate::graph::{EdgeRel, Graph};
use crate::pin::Pinfile;
use crate::workspace::Workspace;

/// The caller picks from the matches, so the list stays short enough to read whole.
const MAX_MATCHES: usize = 10;
/// Matches that score below this share of the best one are left out.
const SCORE_CUTOFF: f64 = 0.25;

/// Weight of a word by the field it occurs in.
const NAME_WEIGHT: f64 = 4.0;
const STATEMENT_WEIGHT: f64 = 2.0;
const DETAIL_WEIGHT: f64 = 1.0;

/// A component by exact ID, or a ranked search.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "view", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum MapLookup {
    Component(Box<ComponentNeighborhood>),
    Search(MapSearch),
}

/// One component with the IDs of everything directly related to it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ComponentNeighborhood {
    /// Component ID, without `component.`. The component lists below use the same form.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The statement on one line.
    pub statement: String,
    /// Globs of the files the component owns.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owns: Vec<String>,
    /// Child components.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub contains: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub used_by: BTreeSet<String>,
    /// Component IDs, and qualified keys of externs and interfaces.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub uses: BTreeSet<String>,
    /// Components and externs it must not import, including those its ancestors forbid.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub forbids: BTreeSet<String>,
    /// IDs of operations, without `operation.`. The lists below drop their kind the same way.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub operations: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub states: BTreeSet<String>,
    /// Flows with a step in, or triggered by, the component or one of its operations or states.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub flows: BTreeSet<String>,
    /// Invariants scoped to the component or one of its ancestors.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub invariants: BTreeSet<String>,
    /// Decisions that affect the component or one of its ancestors.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub decisions: BTreeSet<String>,
    pub corpus_status: CorpusStatus,
}

/// The entities that match a list of keywords, best first.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapSearch {
    pub keywords: Vec<String>,
    /// Keywords that occur in no entity and no term.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmatched: Vec<String>,
    /// Glossary terms whose title or `avoid` list contains a keyword.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<Term>,
    pub matches: Vec<MapMatch>,
    /// How many weaker matches were left out.
    pub omitted: usize,
    pub corpus_status: CorpusStatus,
}

/// An entity that matches, and where to look for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MapMatch {
    /// Qualified entity key.
    pub entity: String,
    /// The statement on one line.
    pub statement: String,
    /// Regimes in which an invariant holds; any one is enough. Empty means it always holds.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub holds_in: BTreeSet<Regime>,
    /// Code bound to the entity itself. Empty for kinds that bind none, such as decisions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<CodeLocation>,
    /// The components it belongs to or applies to, when `code` names no file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ComponentLocation>,
}

/// Code bound to an entity, grouped by file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CodeLocation {
    /// File or glob. A symbol has the file recorded when it was last pinned, and none before that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Symbols and packages. Empty when the whole path is bound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<String>,
}

/// A component and the files it owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ComponentLocation {
    /// Component ID, without `component.`.
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owns: Vec<String>,
}

impl MapLookup {
    /// Look up `query` in the compiled spec: the ID of a component returns its neighborhood, and
    /// anything else is split at whitespace into keywords and ranked. The ID of an entity of
    /// another kind ranks that entity first.
    ///
    /// `pins` only supplies the files of bound symbols.
    #[must_use]
    pub fn from_workspace(ws: &Workspace, pins: Option<&Pinfile>, query: &str) -> Self {
        let id = query.trim();
        let id = id.strip_prefix("component.").unwrap_or(id);
        EntityKey::try_new(EntityKind::Component, id)
            .ok()
            .and_then(|key| ws.graph.entities.get(&key))
            .map_or_else(
                || Self::Search(MapSearch::from_workspace(ws, pins, query)),
                |component| {
                    Self::Component(Box::new(ComponentNeighborhood::from_component(
                        ws, component,
                    )))
                },
            )
    }
}

impl ComponentNeighborhood {
    fn from_component(ws: &Workspace, component: &Entity) -> Self {
        let graph = &ws.graph;
        let key = &component.key;
        let ancestors = graph.component_ancestors(key);
        let sources = |target: &EntityKey, rel: &EdgeRel, kind: EntityKind| {
            graph
                .incoming(target)
                .iter()
                .filter(move |edge| edge.rel == *rel && edge.src.kind == kind)
                .map(|edge| edge.src.id.to_string())
                .collect::<BTreeSet<_>>()
        };
        let operations = sources(key, &EdgeRel::Owner, EntityKind::Operation);
        let states = sources(key, &EdgeRel::Owner, EntityKind::State);
        let mut flows = sources(key, &EdgeRel::Steps, EntityKind::Flow);
        flows.append(&mut sources(key, &EdgeRel::TriggeredBy, EntityKind::Flow));
        for operation in &operations {
            let operation = EntityKey::new(EntityKind::Operation, operation);
            flows.append(&mut sources(&operation, &EdgeRel::Steps, EntityKind::Flow));
            flows.append(&mut sources(
                &operation,
                &EdgeRel::TriggeredBy,
                EntityKind::Flow,
            ));
        }
        for state in &states {
            let state = EntityKey::new(EntityKind::State, state);
            flows.append(&mut sources(
                &state,
                &EdgeRel::TriggeredBy,
                EntityKind::Flow,
            ));
        }
        Self {
            id: key.id.to_string(),
            title: component.title.clone(),
            parent: ancestors.get(1).map(|parent| parent.id.to_string()),
            statement: one_line(&component.statement),
            owns: owned_globs(graph, key),
            contains: sources(key, &EdgeRel::Parent, EntityKind::Component),
            used_by: sources(key, &EdgeRel::Uses, EntityKind::Component),
            uses: component
                .as_component()
                .into_iter()
                .flat_map(|spec| &spec.uses)
                .map(|used| match used.key() {
                    key if key.kind == EntityKind::Component => key.id.to_string(),
                    key => key.to_string(),
                })
                .collect(),
            forbids: ancestors
                .iter()
                .filter_map(|ancestor| graph.entities.get(ancestor)?.as_component())
                .flat_map(|spec| &spec.forbids)
                .map(|forbid| match forbid.key() {
                    key if key.kind == EntityKind::Component => key.id.to_string(),
                    key => key.to_string(),
                })
                .collect(),
            operations,
            states,
            flows,
            invariants: ancestors
                .iter()
                .flat_map(|scope| sources(scope, &EdgeRel::Scope, EntityKind::Invariant))
                .collect(),
            decisions: graph
                .decisions_for(key)
                .into_iter()
                .map(|decision| decision.key.id.to_string())
                .collect(),
            corpus_status: CorpusStatus::of(ws),
        }
    }
}

impl MapSearch {
    fn from_workspace(ws: &Workspace, pins: Option<&Pinfile>, query: &str) -> Self {
        let graph = &ws.graph;
        let keywords: Vec<(String, BTreeSet<String>)> = query
            .split_whitespace()
            .map(|keyword| (keyword.to_owned(), bm25::stems(keyword).collect()))
            .collect();
        let stems = keywords
            .iter()
            .flat_map(|(_, stems)| stems.iter().cloned())
            .collect();
        let (mut ranked, mut found) = bm25::rank(
            graph.entities.values().map(|entity| Document {
                key: &entity.key,
                fields: searchable_fields(graph, entity),
            }),
            &stems,
        );

        let mut terms = Vec::new();
        for term in &ws.context.terms {
            let names = std::iter::once(&term.title).chain(&term.avoid);
            let named: BTreeSet<String> = names.flat_map(|name| bm25::stems(name)).collect();
            let mut shared = named.intersection(&stems).peekable();
            if shared.peek().is_some() {
                found.extend(shared.cloned());
                terms.push(term.clone());
            }
        }

        let total = ranked.len();
        let threshold = ranked.first().map_or(0.0, |(_, best)| best * SCORE_CUTOFF);
        let exact = graph.resolve_exact(query.trim()).map(|entity| &entity.key);
        ranked.retain(|(key, score)| *score >= threshold || Some(*key) == exact);
        // A stable sort, so the others keep their order.
        ranked.sort_by_key(|(key, _)| Some(*key) != exact);
        ranked.truncate(MAX_MATCHES);
        let matches: Vec<MapMatch> = ranked
            .iter()
            .map(|(key, _)| MapMatch::from_entity(graph, pins, &graph.entities[*key]))
            .collect();
        Self {
            unmatched: keywords
                .iter()
                .filter(|(_, stems)| stems.is_disjoint(&found))
                .map(|(keyword, _)| keyword.clone())
                .collect(),
            keywords: keywords.into_iter().map(|(keyword, _)| keyword).collect(),
            terms,
            omitted: total - matches.len(),
            matches,
            corpus_status: CorpusStatus::of(ws),
        }
    }
}

impl MapMatch {
    fn from_entity(graph: &Graph, pins: Option<&Pinfile>, entity: &Entity) -> Self {
        let code = code_locations(graph, pins, &entity.key);
        let components = if code.iter().all(|location| location.path.is_none()) {
            related_components(graph, &entity.key)
                .into_iter()
                .map(|key| ComponentLocation {
                    owns: owned_globs(graph, &key),
                    id: key.id.to_string(),
                })
                .collect()
        } else {
            Vec::new()
        };
        Self {
            entity: entity.key.to_string(),
            statement: one_line(&entity.statement),
            holds_in: entity.holds_in().clone(),
            code,
            components,
        }
    }
}

fn owned_globs(graph: &Graph, component: &EntityKey) -> Vec<String> {
    graph
        .owned_globs(component)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// The code bound to `key`, in path order. Symbols without a pinned file come first.
fn code_locations(graph: &Graph, pins: Option<&Pinfile>, key: &EntityKey) -> Vec<CodeLocation> {
    let pinned = pins.and_then(|pins| pins.entry_for(key, graph));
    let mut anchors_by_path: BTreeMap<Option<String>, Vec<String>> = BTreeMap::new();
    for code in graph.code_refs(key) {
        let (path, anchor) = match code {
            CodeRef::Symbol(symbol) => (
                pinned.and_then(|entry| entry.code_file(symbol)),
                Some(&symbol.name),
            ),
            CodeRef::File(file) => (Some(file.path.as_str()), None),
            CodeRef::Glob(glob) => (Some(glob.pattern.as_str()), None),
            CodeRef::Package(package) => (None, Some(&package.name)),
        };
        anchors_by_path
            .entry(path.map(str::to_owned))
            .or_default()
            .extend(anchor.cloned());
    }
    anchors_by_path
        .into_iter()
        .map(|(path, anchors)| CodeLocation { path, anchors })
        .collect()
}

/// The components that own `key`, that it applies to, or that own an entity which serves it.
fn related_components(graph: &Graph, key: &EntityKey) -> BTreeSet<EntityKey> {
    if let Some(owner) = graph.owning_component(key) {
        return [owner].into();
    }
    let applies_to = graph.outgoing(key).iter().filter_map(|edge| {
        matches!(
            edge.rel,
            EdgeRel::Scope | EdgeRel::Affects | EdgeRel::Steps | EdgeRel::TriggeredBy
        )
        .then_some(&edge.dst)
    });
    let served_by = graph.incoming(key).iter().filter_map(|edge| {
        matches!(
            edge.rel,
            EdgeRel::Implements | EdgeRel::Satisfies | EdgeRel::Preserves
        )
        .then_some(&edge.src)
    });
    applies_to
        .chain(served_by)
        .filter_map(|related| graph.owning_component(related))
        .collect()
}

/// The text of `entity`, its owner, and its bindings, by weight. IDs of other related entities are
/// left out: they would match every keyword that names a neighbor.
fn searchable_fields(graph: &Graph, entity: &Entity) -> Vec<(f64, String)> {
    let mut detail: Vec<&str> = Vec::new();
    detail.extend(entity.description.as_deref());
    detail.extend(entity.rationale.as_deref());
    let owner_id = entity.owner().map(|owner| owner.key().id);
    detail.extend(owner_id.as_deref());
    match &entity.body {
        EntityBody::Component(spec) => {
            detail.extend(spec.uses.iter().filter_map(|used| used.purpose.as_deref()));
            detail.extend(
                spec.forbids
                    .iter()
                    .filter_map(|forbid| forbid.reason.as_deref()),
            );
        }
        EntityBody::Interface(spec) => {
            detail.extend(spec.compatibility.as_deref());
        }
        EntityBody::State(spec) => {
            detail.extend(spec.guarantees.answers().map(|(_, answer)| answer));
            for phase in &spec.phases {
                detail.push(&phase.name);
                detail.extend(phase.statement.as_deref());
            }
        }
        EntityBody::Operation(spec) => {
            detail.extend(spec.pre.iter().chain(&spec.post).map(String::as_str));
            for (name, description) in &spec.errors {
                detail.extend([name.as_str(), description]);
            }
        }
        EntityBody::Flow(spec) => {
            detail.extend(
                spec.triggered_by
                    .iter()
                    .filter_map(|trigger| trigger.condition.as_deref()),
            );
            detail.extend(spec.steps.iter().filter_map(|step| step.action.as_deref()));
        }
        EntityBody::Decision(spec) => {
            for (alternative, reason) in &spec.rejected_alternatives {
                detail.extend([alternative.as_str(), reason]);
            }
        }
        EntityBody::Tradeoff(spec) => {
            detail.extend(spec.sides.iter().map(|side| side.explanation.as_str()));
        }
        EntityBody::Assumption(spec) => detail.push(&spec.if_broken),
        _ => {}
    }
    let mut detail = detail.join("\n");
    if let Some(binding) = graph.impl_bindings.get(&entity.key) {
        let mut push = |text: &str| {
            detail.push('\n');
            detail.push_str(text);
        };
        for code in &binding.code {
            match code {
                CodeRef::Symbol(symbol) => push(&symbol.name),
                CodeRef::File(file) => push(&file.path),
                CodeRef::Glob(glob) => push(&glob.pattern),
                CodeRef::Package(package) => push(&package.name),
            }
            code.purpose().into_iter().for_each(&mut push);
        }
        for verifier in &binding.verifiers {
            push(&verifier.display_target());
            verifier.purpose().into_iter().for_each(&mut push);
        }
        binding.gaps.iter().for_each(|gap| push(&gap.reason));
    }
    vec![
        (NAME_WEIGHT, format!("{} {}", entity.key.id, entity.title)),
        (STATEMENT_WEIGHT, entity.statement.clone()),
        (DETAIL_WEIGHT, detail),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{GlobRef, ImplBinding, PinnedEntity, PinnedSignature, SymbolRef, WorkspaceContext};

    fn entity(value: Value) -> Entity {
        let mut fields = value.as_object().unwrap().clone();
        fields.entry("title").or_insert_with(|| json!("Fixture"));
        Entity::from_raw_map(fields).unwrap()
    }

    fn component(id: &str) -> Value {
        json!({"kind": "component", "id": id})
    }

    fn bind(target: &str, code: CodeRef) -> ImplBinding {
        ImplBinding {
            target: target.parse().unwrap(),
            code: vec![code],
            verifiers: Vec::new(),
            gaps: Vec::new(),
            loc: None,
        }
    }

    fn workspace(entities: Vec<Value>, bindings: Vec<ImplBinding>) -> Workspace {
        Workspace {
            graph: Graph::build_with_overlays(
                entities.into_iter().map(entity).collect(),
                bindings,
                vec![],
                BTreeSet::new(),
                vec![],
            ),
            ..Workspace::default()
        }
    }

    fn scheduler_workspace() -> Workspace {
        let mut ws = workspace(
            vec![
                json!({"kind": "component", "id": "runtime", "statement": "Async runtime.", "forbids": [component("cli")]}),
                json!({
                    "kind": "component", "id": "scheduler", "parent": component("runtime"),
                    "statement": "Drives tasks.", "uses": [component("io"), {"kind": "interface", "id": "wire"}],
                    "forbids": [{"kind": "component", "id": "net", "reason": "Independent of the reactor."}]
                }),
                json!({"kind": "component", "id": "io", "parent": component("runtime"), "statement": "Handles files."}),
                json!({"kind": "component", "id": "net", "statement": "Handles sockets."}),
                json!({"kind": "interface", "id": "wire", "mechanism": "wire", "statement": "Frames bytes."}),
                json!({"kind": "component", "id": "cli", "statement": "Parses arguments."}),
                json!({"kind": "operation", "id": "pollReadyTasks", "owner": component("scheduler"), "statement": "Runs whatever is ready."}),
                json!({
                    "kind": "state", "id": "run_queue", "owner": component("scheduler"),
                    "statement": "Ready task slots.",
                    "guarantees": {"durability": "None.", "isolation": "Single worker."}
                }),
                json!({"kind": "flow", "id": "wakeup", "statement": "Wakes a sleeper.", "steps": [{"run": {"kind": "operation", "id": "pollReadyTasks"}}]}),
                json!({
                    "kind": "flow", "id": "backlog_drain",
                    "statement": "Drains queued work.",
                    "triggered_by": [{"kind": "state", "id": "run_queue", "condition": "queue exceeds threshold"}],
                    "steps": [{"action": "Flushes excess entries."}]
                }),
                json!({"kind": "invariant", "id": "no_starvation", "scope": [component("runtime")], "statement": "Every task gets polled eventually."}),
                json!({"kind": "decision", "id": "one_queue", "affects": [component("scheduler")], "statement": "Keep a single queue."}),
            ],
            vec![
                bind(
                    "component.scheduler",
                    CodeRef::Glob(GlobRef::new("src/sched/**")),
                ),
                bind(
                    "operation.pollReadyTasks",
                    CodeRef::Symbol(SymbolRef::new("Scheduler::poll")),
                ),
            ],
        );
        ws.context = WorkspaceContext {
            system: None,
            terms: vec![Term {
                title: "Fairness".into(),
                statement: "Balanced scheduling.".into(),
                avoid: vec!["equity".into()],
                loc: None,
            }],
        };
        ws
    }

    fn search(ws: &Workspace, pins: Option<&Pinfile>, query: &str) -> MapSearch {
        match MapLookup::from_workspace(ws, pins, query) {
            MapLookup::Search(search) => search,
            MapLookup::Component(component) => panic!("{query} is component {}", component.id),
        }
    }

    fn matched(ws: &Workspace, query: &str) -> Vec<String> {
        let matches = search(ws, None, query).matches;
        matches.into_iter().map(|found| found.entity).collect()
    }

    #[test]
    fn keywords_match_whole_words_of_identifiers_and_prose_in_any_inflection() {
        let ws = scheduler_workspace();
        // `pollReadyTasks` in an ID and `polled` in a statement. A name outranks a statement.
        for query in ["poll", "polling", "POLLED"] {
            assert_eq!(
                matched(&ws, query),
                ["operation.pollReadyTasks", "invariant.no_starvation"],
                "{query}"
            );
        }
        // Part of a word is no match: `Parses` contains `ses`.
        assert!(matched(&ws, "ses").is_empty());
        // Reasons, trigger conditions, and bound code count too, but the ID of a neighbor does not.
        assert_eq!(matched(&ws, "reactor"), ["component.scheduler"]);
        assert_eq!(matched(&ws, "sched"), ["component.scheduler"]);
        assert_eq!(matched(&ws, "sockets"), ["component.net"]);
        assert_eq!(matched(&ws, "threshold"), ["flow.backlog_drain"]);
    }

    #[test]
    fn an_unmatched_keyword_is_reported_and_leaves_the_ranking_alone() {
        let ws = scheduler_workspace();
        let plain = search(&ws, None, "poll queue");
        assert!(plain.unmatched.is_empty());
        let extra = search(&ws, None, "  poll stall queue ");
        assert_eq!(extra.keywords, ["poll", "stall", "queue"]);
        assert_eq!(extra.unmatched, ["stall"]);
        assert_eq!(json!(extra.matches), json!(plain.matches));

        // A synonym that the glossary rejects finds the term to search for instead.
        let synonym = search(&ws, None, "equity");
        assert_eq!(synonym.terms, ws.context.terms);
        assert!(synonym.unmatched.is_empty() && synonym.matches.is_empty());
    }

    #[test]
    fn a_match_points_at_its_own_code_or_at_the_components_it_applies_to() {
        let ws = scheduler_workspace();
        let operation = "operation.pollReadyTasks";
        let mut pins = Pinfile::new();
        let mut pinned = PinnedEntity::default();
        pinned.signatures.insert(
            "crate::sched::Scheduler::poll".into(),
            PinnedSignature {
                header_hash: None,
                file: "src/sched/poll.rs".into(),
                signature_hash: None,
            },
        );
        pins.entities.insert(operation.parse().unwrap(), pinned);

        for (pins, path) in [(None, None), (Some(&pins), Some("src/sched/poll.rs"))] {
            let found = search(&ws, pins, operation).matches.remove(0);
            assert_eq!(found.entity, operation);
            assert_eq!(
                found.code,
                [CodeLocation {
                    path: path.map(str::to_owned),
                    anchors: vec!["Scheduler::poll".into()],
                }]
            );
            assert_eq!(found.components.is_empty(), path.is_some());
        }
        for (query, entity) in [
            ("single queue", "decision.one_queue"),
            ("sleeper", "flow.wakeup"),
            ("threshold", "flow.backlog_drain"),
        ] {
            let found = search(&ws, None, query).matches.remove(0);
            assert_eq!(found.entity, entity);
            assert!(found.code.is_empty());
            assert_eq!(
                found.components,
                [ComponentLocation {
                    id: "scheduler".into(),
                    owns: vec!["src/sched/**".into()],
                }]
            );
        }
    }

    #[test]
    fn a_component_id_returns_what_surrounds_the_component() {
        let ws = scheduler_workspace();
        for query in ["scheduler", " component.scheduler "] {
            let lookup = MapLookup::from_workspace(&ws, None, query);
            assert_eq!(
                serde_json::to_value(lookup).unwrap(),
                json!({
                    "view": "component",
                    "id": "scheduler",
                    "title": "Fixture",
                    "parent": "runtime",
                    "statement": "Drives tasks.",
                    "owns": ["src/sched/**"],
                    "uses": ["interface.wire", "io"],
                    "forbids": ["cli", "net"],
                    "operations": ["pollReadyTasks"],
                    "states": ["run_queue"],
                    "flows": ["backlog_drain", "wakeup"],
                    "invariants": ["no_starvation"],
                    "decisions": ["one_queue"],
                    "corpus_status": "complete"
                }),
                "{query}"
            );
        }
        let MapLookup::Component(io) = MapLookup::from_workspace(&ws, None, "io") else {
            panic!("io is a component")
        };
        assert_eq!(io.used_by, ["scheduler".to_owned()].into());
    }

    #[test]
    fn the_list_is_capped_drops_weak_matches_and_breaks_ties_by_key() {
        let mut entities: Vec<Value> = (0..12)
            .rev()
            .map(|n| json!({"kind": "requirement", "id": format!("lock_{n:02}"), "statement": "Same."}))
            .collect();
        entities.push(json!({
            "kind": "requirement", "id": "weak", "statement": "Same.",
            "description": format!("lock {}", "padding ".repeat(400))
        }));
        let ws = workspace(entities, vec![]);
        let found = search(&ws, None, "lock");
        let expected: Vec<String> = (0..10)
            .map(|n| format!("requirement.lock_{n:02}"))
            .collect();
        assert_eq!(matched(&ws, "lock"), expected);
        assert_eq!(found.omitted, 3);
        // The exact ID of an entity comes first, whatever the others score.
        assert_eq!(matched(&ws, "lock_11")[0], "requirement.lock_11");
        assert_eq!(
            matched(&ws, "requirement.lock_11")[0],
            "requirement.lock_11"
        );

        assert!(!matched(&ws, "lock").contains(&"requirement.weak".to_owned()));
        let empty = search(&workspace(vec![], vec![]), None, "lock");
        assert_eq!((empty.matches.len(), empty.omitted), (0, 0));
        assert_eq!(empty.unmatched, ["lock"]);
    }
}
