//! Non-blocking prompts to review implementation details in authored claims.

use ael_ast::{SymbolIndex, SymbolKind};
use ael_model::{EdgeRel, Entity, EntityKind, Graph, StepTarget, Workspace, entity::FlowTrigger};
use itertools::Itertools as _;
use serde_json::Value;

use super::DepthAdvisory;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SymbolConfidence {
    #[default]
    Indexed,
    Heuristic,
}

const POSIX_AND_STD_ALLOWLIST: &[&str] = &[
    "O_NOFOLLOW",
    "O_NONBLOCK",
    "O_APPEND",
    "O_CREAT",
    "O_EXCL",
    "O_RDONLY",
    "O_WRONLY",
    "O_RDWR",
    "SIGINT",
    "SIGTERM",
    "SIGHUP",
    "SIGKILL",
    "SIGUSR1",
    "SIGUSR2",
    "EAGAIN",
    "EBUSY",
    "ECANCELED",
    "EPERM",
    "ERANGE",
    "EEXIST",
    "ENOENT",
    "EINVAL",
    "ENOMEM",
    "EIO",
    "XDG_RUNTIME_DIR",
    "XDG_STATE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "RTLD_NOW",
    "RTLD_LOCAL",
    "RTLD_GLOBAL",
    "NULL",
    "EOF",
    "STDIN",
    "STDOUT",
    "STDERR",
];
struct KnownSpecTerms(BTreeSet<String>);
impl KnownSpecTerms {
    fn new(graph: &Graph) -> Self {
        let mut terms = BTreeSet::new();
        for e in graph.entities.values() {
            terms.insert(e.key.id.to_string());
            if let Some((_, slug)) = e.key.id.rsplit_once("::") {
                terms.insert(slug.to_owned());
            }
            if let Some(c) = e.as_config() {
                terms.extend(c.values.iter().cloned());
            }
            for g in e.config_gates() {
                terms.extend(g.any_of.iter().cloned());
            }
        }
        Self(terms)
    }
}

pub(super) fn collect(workspace: &Workspace, index: &SymbolIndex, out: &mut Vec<DepthAdvisory>) {
    let terms = KnownSpecTerms::new(&workspace.graph);
    for entity in workspace.graph.entities.values() {
        let mut visit = scan(
            index,
            &terms,
            Some(entity.key.kind),
            |field, symbols, confidence| {
                out.push(DepthAdvisory::SymbolInProse {
                    entity: entity.key.clone(),
                    field,
                    symbols,
                    confidence,
                });
            },
        );
        visit_documented(
            &entity.title,
            &entity.statement,
            entity.description.as_deref(),
            entity.rationale.as_deref(),
            &mut visit,
        );
        visit_fields(&workspace.graph, entity, visit);
    }
    for change in &workspace.active_changes {
        let mut visit = scan(index, &terms, None, |field, symbols, confidence| {
            out.push(DepthAdvisory::ChangeSymbolInProse {
                change: change.id.clone(),
                field,
                symbols,
                confidence,
            });
        });
        visit_documented(
            &change.title,
            &change.statement,
            change.description.as_deref(),
            Some(&change.rationale),
            &mut visit,
        );
        for (i, waiver) in change.waivers.iter().enumerate() {
            visit(&format!("waivers[{i}].reason"), &waiver.reason);
        }
    }
}

fn scan(
    index: &SymbolIndex,
    terms: &KnownSpecTerms,
    entity_kind: Option<EntityKind>,
    mut emit: impl FnMut(String, Vec<String>, SymbolConfidence),
) -> impl FnMut(&str, &str) {
    move |field, text| {
        let own = field
            .strip_prefix("impl.Bind.code[symbol:")
            .and_then(|s| s.strip_suffix("].purpose"))
            .and_then(|s| s.rsplit(['#', ':']).next());
        let mut indexed = Vec::new();
        let mut heuristic = Vec::new();
        let text = text.replace("->", "→");
        let mut start = 0;
        for (end, delimiter) in text
            .match_indices(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '.' | '→'))
            .chain(std::iter::once((text.len(), "")))
        {
            let quoted = text[..start].ends_with('`');
            let word = text[start..end].trim_matches('.');
            start = end + delimiter.len();
            if Some(word) == own {
                continue;
            }
            if let Some(tier) = confidence(word, &text[end..], quoted, terms, index, entity_kind) {
                let hits = match tier {
                    SymbolConfidence::Indexed => &mut indexed,
                    SymbolConfidence::Heuristic => &mut heuristic,
                };
                let token = word.replace('→', "->");
                if !hits.contains(&token) {
                    hits.push(token);
                }
            }
        }
        for (tier, hits) in [
            (SymbolConfidence::Indexed, indexed),
            (SymbolConfidence::Heuristic, heuristic),
        ] {
            if !hits.is_empty() {
                emit(field.to_owned(), hits, tier);
            }
        }
    }
}

fn is_public_api_type(index: &SymbolIndex, word: &str) -> bool {
    index.resolve(word).any(|span| {
        span.as_decl().is_some_and(|decl| decl.is_public)
            && matches!(
                span.kind(),
                SymbolKind::Struct
                    | SymbolKind::Enum
                    | SymbolKind::Trait
                    | SymbolKind::Interface
                    | SymbolKind::Class
                    | SymbolKind::TypeAlias
            )
    })
}

const COMMON_ENGLISH_TERMS: &[&str] = &[
    "dispatch",
    "process",
    "validate",
    "compile",
    "resolve",
    "connect",
    "execute",
    "publish",
    "request",
    "respond",
    "refresh",
    "compute",
    "extract",
    "inspect",
    "reconcile",
    "history",
    "contract",
    "shutdown",
    "startup",
    "recover",
    "restart",
    "forward",
    "deliver",
    "collect",
    "protect",
    "enforce",
    "convert",
    "replace",
    "acquire",
    "release",
    "cleanup",
    "rollback",
    "snapshot",
    "migrate",
    "monitor",
    "schedule",
    "trigger",
    "handler",
    "manager",
    "builder",
    "scanner",
    "checker",
    "adapter",
    "context",
    "wrapper",
    "storage",
    "network",
    "session",
    "channel",
    "command",
    "message",
    "payload",
    "pointer",
    "counter",
    "version",
    "default",
    "timeout",
    "latency",
    "failure",
    "success",
    "boolean",
    "integer",
    "strings",
    "options",
    "records",
    "headers",
    "buffers",
    "sockets",
    "threads",
    "workers",
    "clients",
    "servers",
    "masters",
    "replica",
    "cluster",
];

fn is_lowercase_code_function(word: &str, index: &SymbolIndex) -> bool {
    word.len() >= 7
        && word
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !COMMON_ENGLISH_TERMS.contains(&word)
        && index.resolve(word).any(|span| {
            span.as_decl().is_some()
                && matches!(span.kind(), SymbolKind::Function | SymbolKind::Method)
        })
}

fn confidence(
    word: &str,
    suffix: &str,
    quoted: bool,
    terms: &KnownSpecTerms,
    index: &SymbolIndex,
    entity_kind: Option<EntityKind>,
) -> Option<SymbolConfidence> {
    use SymbolConfidence::{Heuristic, Indexed};
    let leaf = word.rsplit(['.', '→']).next().unwrap();
    if !leaf
        .trim_start_matches('_')
        .starts_with(char::is_alphabetic)
    {
        return None;
    }
    if leaf != word {
        if word.rsplit_once('.').is_some_and(|(_, ext)| ext == leaf)
            && matches!(
                leaf,
                "lock"
                    | "sock"
                    | "mod"
                    | "rs"
                    | "c"
                    | "h"
                    | "ts"
                    | "tsx"
                    | "js"
                    | "mjs"
                    | "py"
                    | "go"
                    | "k"
                    | "tcl"
                    | "md"
                    | "json"
                    | "jsonl"
                    | "toml"
                    | "yml"
                    | "yaml"
                    | "sh"
                    | "wasm"
                    | "txt"
                    | "conf"
            )
        {
            return None;
        }
        return Some(Indexed);
    }
    if terms.0.contains(word) || POSIX_AND_STD_ALLOWLIST.contains(&word) {
        return None;
    }
    if matches!(
        entity_kind,
        Some(
            EntityKind::Interface
                | EntityKind::State
                | EntityKind::Component
                | EntityKind::Constraint
                | EntityKind::Decision
                | EntityKind::Requirement
        )
    ) && is_public_api_type(index, word)
    {
        return None;
    }
    if is_lowercase_code_function(word, index) {
        return Some(Indexed);
    }
    let snake = word.trim_matches('_').contains('_');
    let call = suffix.starts_with('(');
    if (quoted || snake || call || word.chars().skip(1).any(char::is_uppercase))
        && index.resolve(word).next().is_some()
    {
        return Some(Indexed);
    }
    if suffix.starts_with("()") {
        return Some(Heuristic);
    }
    if snake && word.bytes().all(|c| !c.is_ascii_lowercase()) {
        return Some(Indexed);
    }
    snake.then_some(Heuristic)
}

fn visit_documented(
    title: &str,
    statement: &str,
    description: Option<&str>,
    rationale: Option<&str>,
    mut visit: impl FnMut(&str, &str),
) {
    visit("title", title);
    visit("statement", statement);
    if let Some(text) = description {
        visit("description", text);
    }
    if let Some(text) = rationale {
        visit("rationale", text);
    }
}

fn visit_fields(graph: &Graph, entity: &Entity, mut visit: impl FnMut(&str, &str)) {
    for (i, bound) in entity.bounds().iter().enumerate() {
        if let Some(text) = &bound.workload {
            visit(&format!("bounds[{i}].workload"), text);
        }
    }
    if let Some(component) = entity.as_component() {
        if let Some(text) = &component.runtime
            && has_multiple_words(text)
        {
            visit("runtime", text);
        }
        for (i, dependency) in component.uses.iter().enumerate() {
            if let Some(text) = &dependency.purpose {
                visit(&format!("uses[{i}].purpose"), text);
            }
        }
        for (i, forbid) in component.forbids.iter().enumerate() {
            if let Some(text) = &forbid.reason {
                visit(&format!("forbids[{i}].reason"), text);
            }
        }
    }
    if let Some(interface) = entity.as_interface() {
        if let Some(text) = &interface.compatibility {
            visit("compatibility", text);
        }
        if let Some(text) = &interface.delivery {
            visit("delivery", text);
        }
    }
    if let Some(op) = entity.as_operation() {
        for (field, entries) in [("pre", &op.pre), ("post", &op.post)] {
            for (i, text) in entries.iter().enumerate() {
                visit(&format!("{field}[{i}]"), text);
            }
        }
        for (code, text) in &op.errors {
            visit(&format!("errors.{code}"), text);
        }
    }
    if let Some(flow) = entity.as_flow() {
        if let Some(FlowTrigger::Prose(text)) = &flow.trigger {
            visit("trigger", text);
        }
        for (i, step) in flow.steps.iter().enumerate() {
            if let StepTarget::Prose(text) = &step.target {
                visit(&format!("steps[{i}]"), text);
            }
            if let Some(action) = &step.action {
                visit(&format!("steps[{i}].action"), action);
            }
        }
    }
    if let Some(state) = entity.as_state() {
        if let Some(text) = &state.invalidation {
            visit("invalidation", text);
        }
        if let Some(text) = &state.consistency {
            visit("consistency", text);
        }
        for (i, transition) in state.transitions.iter().enumerate() {
            if let Some(text) = &transition.condition {
                visit(&format!("transitions[{i}].condition"), text);
            }
        }
    }
    if let Some(assumption) = entity.as_assumption() {
        visit("if_broken", &assumption.if_broken);
    }
    if let Some(decision) = entity.as_decision() {
        for (key, text) in &decision.rejected_alternatives {
            visit(&format!("rejected_alternatives.{key}"), text);
        }
    }
    if let Some(tradeoff) = entity.as_tradeoff() {
        for (i, side) in tradeoff.sides.iter().enumerate() {
            visit(&format!("sides[{i}].explanation"), &side.explanation);
        }
    }
    if let Some(binding) = graph.impl_bindings.get(&entity.key) {
        for (glob, purpose) in &binding.own_purposes {
            visit(&format!("impl.Bind.owns[{glob}].purpose"), purpose);
        }
        for (role, anchors) in [
            ("code", &binding.code),
            ("verified_by", &binding.verified_by),
        ] {
            for anchor in anchors {
                if let Some(text) = anchor.purpose() {
                    visit(&format!("impl.Bind.{role}[{anchor}].purpose"), text);
                }
            }
        }
    }
    for (field, value) in &entity.extra {
        visit_extra(field, value, &mut visit);
    }
}

// Runtime and extension strings can be identifiers or enum values on their own.
fn has_multiple_words(text: &str) -> bool {
    text.split_whitespace().nth(1).is_some()
}

fn visit_extra(field: &str, value: &Value, visit: &mut impl FnMut(&str, &str)) {
    match value {
        Value::Object(entries) => {
            for (name, value) in entries {
                visit_extra(&format!("{field}.{name}"), value, visit);
            }
        }
        Value::Array(values) => {
            for (i, value) in values.iter().enumerate() {
                visit_extra(&format!("{field}[{i}]"), value, visit);
            }
        }
        Value::String(text) if has_multiple_words(text) => visit(field, text),
        _ => {}
    }
}

#[must_use]
pub fn relations(kind: EntityKind) -> String {
    kind.known_fields()
        .iter()
        .copied()
        .filter(|field| {
            !matches!(
                field.parse::<EdgeRel>(),
                Ok(EdgeRel::Extra(_) | EdgeRel::Component | EdgeRel::Parent) | Err(_)
            )
        })
        .join(", ")
}
