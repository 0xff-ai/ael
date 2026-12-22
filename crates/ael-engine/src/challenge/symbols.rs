//! Public callables related to directly bound operations.
use ael_ast::model::LanguageId;
use ael_ast::paths::dir_of;
use ael_ast::{IgnoreFilter, Role, SymbolIndex, SymbolKind, SymbolSpan};
use ael_model::{EntityKey, EntityKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::bound::{AnchorResolution, BoundWorkspace};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SymbolFinding {
    pub component: String,
    pub qualified: String,
    pub file: String,
    pub line: usize,
    pub related_to: Vec<EntityKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct ReceiverIdentity {
    language: String,
    scope: String,
    receiver: String,
}

struct Seed<'a> {
    span: &'a SymbolSpan,
    entity: EntityKey,
    receiver_identity: Option<ReceiverIdentity>,
}

fn is_excluded_file(index: &SymbolIndex, custom_ignore: &IgnoreFilter, file: &str) -> bool {
    custom_ignore.is_ignored(file)
        || index.is_generated(file)
        || index.is_test_file(file)
        || matches!(index.role(file), Some(Role::Test | Role::Irrelevant))
}

fn is_eligible_span(span: &SymbolSpan) -> bool {
    span.as_decl().is_some()
        && span.kind().is_callable()
        && span.is_public()
        && span.is_production()
        && !span.is_test()
        && !span.is_test_entry()
}

impl ReceiverIdentity {
    fn of(span: &SymbolSpan) -> Option<Self> {
        if span.kind() != SymbolKind::Method {
            return None;
        }
        let (receiver, _) = span.qualified.rsplit_once("::")?;
        if receiver.is_empty() {
            return None;
        }
        let language = span.language().map_or("", |id| id.as_str());
        let scope = match language {
            "rust" | "go" | "csharp" => dir_of(span.file.as_str()),
            _ => span.file.as_str(),
        };
        Some(Self {
            language: language.to_owned(),
            scope: scope.to_owned(),
            receiver: receiver.to_owned(),
        })
    }
}

fn component_for_span(
    bound: &BoundWorkspace<'_>,
    span: &SymbolSpan,
    focus: &BTreeSet<String>,
) -> Option<String> {
    let mut ids: Vec<&str> = bound
        .symbol_owners(span)
        .into_iter()
        .map(|key| key.id.as_str())
        .filter(|id| focus.is_empty() || focus.contains(*id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        focus.is_empty().then(|| "unowned".to_owned())
    } else {
        Some(ids.join(", "))
    }
}

fn is_c_family(span: &SymbolSpan) -> bool {
    span.language()
        .is_some_and(|id| matches!(id.as_str(), "c" | "cuda"))
}

pub(super) fn collect<'a>(
    bound: &BoundWorkspace<'a>,
    custom_ignore: &IgnoreFilter,
    focus: &BTreeSet<String>,
    changes: Option<&super::Changes>,
) -> Vec<SymbolFinding> {
    let index = bound.index();
    let graph = bound.graph();

    let mut bound_code = BTreeSet::new();
    let mut bound_callables = BTreeSet::new();
    let mut seeds = Vec::new();
    let mut seen_seeds = BTreeSet::new();
    for (entity, binding) in &graph.impl_bindings {
        let owned = bound.owned_files_for_entity(entity);
        for sym in binding.symbol_refs() {
            let (resolution, _) = AnchorResolution::resolve_scoped_ref(index, owned, sym);
            let AnchorResolution::Unique(span) = resolution else {
                continue;
            };
            let file = span.file.as_str();
            bound_code.insert((file, span.bytes));
            if !span.kind().is_callable() {
                continue;
            }
            bound_callables.insert((file, span.qualified.as_str()));
            if entity.kind != EntityKind::Operation
                || !span.is_production()
                || span.is_test()
                || is_excluded_file(index, custom_ignore, span.file.as_str())
            {
                continue;
            }
            if !seen_seeds.insert((entity, file, span.bytes)) {
                continue;
            }
            seeds.push(Seed {
                span,
                entity: entity.clone(),
                receiver_identity: ReceiverIdentity::of(span),
            });
        }
    }

    let is_bound = |span: &SymbolSpan| {
        let file = span.file.as_str();
        bound_code.contains(&(file, span.bytes))
            || bound_callables.contains(&(file, span.qualified.as_str()))
    };
    let mut seeds_by_file: BTreeMap<&str, Vec<&Seed<'a>>> = BTreeMap::new();
    let mut seeds_by_receiver: BTreeMap<ReceiverIdentity, Vec<&Seed<'a>>> = BTreeMap::new();
    for seed in &seeds {
        seeds_by_file
            .entry(seed.span.file.as_str())
            .or_default()
            .push(seed);
        if let Some(identity) = &seed.receiver_identity {
            seeds_by_receiver
                .entry(identity.clone())
                .or_default()
                .push(seed);
        }
    }

    let mut by_file_qualified: BTreeMap<(String, String), Vec<&'a SymbolSpan>> = BTreeMap::new();
    let mut c_defined_in_scope: BTreeSet<(LanguageId, String)> = BTreeSet::new();
    for file in index.parsed_files() {
        if is_excluded_file(index, custom_ignore, file) {
            continue;
        }
        let file_is_anchored = seeds_by_file.contains_key(file);
        for span in index.file(file) {
            if !is_eligible_span(span) {
                continue;
            }
            if is_c_family(span)
                && span.is_definition()
                && let Some(lang) = span.language()
                && component_for_span(bound, span, focus).is_some()
                && (file_is_anchored || is_bound(span))
            {
                c_defined_in_scope.insert((lang, span.name.clone()));
            }
            by_file_qualified
                .entry((file.to_owned(), span.qualified.clone()))
                .or_default()
                .push(span);
        }
    }

    let mut findings = Vec::new();
    for ((file, _qualified), spans) in by_file_qualified {
        let span = spans
            .into_iter()
            .min_by_key(|s| (!s.is_definition(), s.start_line(), s.bytes.start))
            .unwrap();
        if is_c_family(span)
            && !span.is_definition()
            && span
                .language()
                .is_some_and(|lang| c_defined_in_scope.contains(&(lang, span.name.clone())))
        {
            continue;
        }
        if is_bound(span) {
            continue;
        }

        let Some(component) = component_for_span(bound, span, focus) else {
            continue;
        };
        let receiver_id = ReceiverIdentity::of(span);
        let related_to: BTreeSet<_> = match receiver_id {
            Some(receiver) => seeds_by_receiver
                .get(&receiver)
                .into_iter()
                .flatten()
                .map(|seed| seed.entity.clone())
                .collect(),
            None if span.kind() != SymbolKind::Method => seeds_by_file
                .get(file.as_str())
                .into_iter()
                .flatten()
                .filter(|seed| {
                    seed.span.kind() != SymbolKind::Method
                        && related_names(&span.name, &seed.span.name)
                })
                .map(|seed| seed.entity.clone())
                .collect(),
            None => continue,
        };
        if related_to.is_empty()
            || changes
                .is_some_and(|c| !c.files.contains(&file) && c.entities.is_disjoint(&related_to))
        {
            continue;
        }
        findings.push(SymbolFinding {
            component,
            qualified: span.qualified.clone(),
            file,
            line: span.start_line(),
            related_to: related_to.into_iter().collect(),
        });
    }
    findings
}

// A wrapper may add an options suffix to the public entry point.
fn related_names(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.strip_prefix(short)
        .and_then(|s| s.chars().next())
        .is_some_and(|c| c == '_' || c.is_uppercase())
}
