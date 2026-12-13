//! Non-blocking prompts to review implementation details in authored claims.

use ael_ast::SymbolIndex;
use ael_model::{EdgeRel, Entity, EntityKind, Graph, StepTarget, Workspace, entity::FlowTrigger};
use itertools::Itertools as _;
use serde_json::Value;

use super::DepthAdvisory;

pub(super) fn collect(workspace: &Workspace, index: &SymbolIndex, out: &mut Vec<DepthAdvisory>) {
    for entity in workspace.graph.entities.values() {
        let mut visit = scan(index, |field, symbols| {
            out.push(DepthAdvisory::SymbolInProse {
                entity: entity.key.clone(),
                field,
                symbols,
            });
        });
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
        let mut visit = scan(index, |field, symbols| {
            out.push(DepthAdvisory::ChangeSymbolInProse {
                change: change.id.clone(),
                field,
                symbols,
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

fn scan(index: &SymbolIndex, mut emit: impl FnMut(String, Vec<String>)) -> impl FnMut(&str, &str) {
    move |field, text| {
        let symbols = symbols_in(text, index);
        if !symbols.is_empty() {
            emit(field.to_owned(), symbols);
        }
    }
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

fn symbols_in(text: &str, index: &SymbolIndex) -> Vec<String> {
    let separator = |c: char| !c.is_alphanumeric() && !matches!(c, '_' | '.');
    let mut start = 0;
    text.match_indices(separator)
        .chain(std::iter::once((text.len(), "")))
        .filter_map(|(end, delimiter)| {
            let word = text[start..end].trim_matches('.');
            start = end + delimiter.len();
            looks_like_symbol(word, &text[end..], index).then_some(word)
        })
        .unique()
        .map(str::to_owned)
        .collect()
}

// Members and macros need not be indexed. An empty argument list is a strong
// hint. For other calls require a declaration to avoid e.g. O(n) and write(2).
fn looks_like_symbol(word: &str, suffix: &str, index: &SymbolIndex) -> bool {
    let leaf = word.rsplit('.').next().unwrap();
    let name = leaf.trim_matches('_');
    if !name.starts_with(char::is_alphabetic) {
        return false;
    }
    name.contains('_')
        || suffix.starts_with("()")
        || ((suffix.starts_with('(') || name.chars().skip(1).any(char::is_uppercase))
            && index.resolve(leaf).next().is_some())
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

pub(super) fn relations(kind: EntityKind) -> String {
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
