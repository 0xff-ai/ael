use super::DepthAdvisory;
use ael_model::{EdgeRel, Entity, EntityKind, Graph};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DensityMetrics {
    pub entities: usize,
    pub operations: usize,
    pub typed_edges: usize,
    /// `round(typed_edges * 10 / max(entities, 1))`, rendered as `X.Y`.
    pub edges_per_entity_tenths: usize,
    pub avg_statement_words: usize,
    pub operations_with_typed_edges: usize,
    pub prose_only_operations: usize,
    pub indexed_symbol_hits: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProseDensityReason {
    LongStatement,
    ProseOnlyOperation,
}

impl ProseDensityReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LongStatement => "long_statement",
            Self::ProseOnlyOperation => "prose_only_operation",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RedundantPurposeReason {
    Boilerplate,
    RepeatsStatement,
}

impl RedundantPurposeReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Boilerplate => "boilerplate",
            Self::RepeatsStatement => "repeats_statement",
        }
    }
}

const STOP: &[&str] = &[
    "a", "an", "the", "to", "of", "in", "on", "for", "by", "with", "from", "at", "as", "is", "are",
    "be", "been", "that", "this", "it", "its", "or", "and", "not", "into", "onto", "per", "all",
    "any", "each",
];
fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(str::to_ascii_lowercase)
        .filter(|w| !STOP.contains(&w.as_str()))
        .collect()
}
fn overlap(a: &str, b: &str, min: usize, threshold: usize) -> Option<usize> {
    let (a, b) = (words(a), words(b));
    if a.len().min(b.len()) < min {
        return None;
    }
    let common = a.intersection(&b).count();
    let total = a.len() + b.len() - common;
    (common * 100 >= threshold * total).then_some((common * 100 + total / 2) / total)
}
fn purpose_reason(entity: &Entity, text: &str) -> Option<RedundantPurposeReason> {
    let slug = entity
        .key
        .id
        .rsplit("::")
        .next()
        .unwrap()
        .to_ascii_lowercase();
    let normalized = text.trim().trim_end_matches('.').to_ascii_lowercase();
    if matches!(
        normalized.as_str(),
        "implements the operation" | "implements this operation" | "entry point"
    ) || normalized == format!("implements {slug}")
        || normalized == format!("handles {slug}")
    {
        Some(RedundantPurposeReason::Boilerplate)
    } else if text.trim() == entity.statement.trim()
        || overlap(text, &entity.statement, 4, 75).is_some()
    {
        Some(RedundantPurposeReason::RepeatsStatement)
    } else {
        None
    }
}

fn universal(text: &str, literals: &BTreeSet<String>) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut keyword = None;
    let mut start = 0;
    let separator = |c: char| !c.is_ascii_alphanumeric() && c != '_';
    for (end, delimiter) in lower
        .match_indices(separator)
        .chain(std::iter::once((lower.len(), "")))
    {
        let word = &lower[start..end];
        let prefix = &lower[..start];
        start = end + delimiter.len();
        match word {
            // A deadline for the promised action does not limit which calls it covers.
            "before" if lower[end..].trim_start().split(separator).next() == Some("returning") => {}
            "unless" | "except" | "when" | "if" | "while" | "only" | "until" | "after"
            | "before" | "during" => return None,
            "always" | "every" | "unconditionally" => {
                let quoted = matches!(delimiter, "'" | "\"" | "`") && prefix.ends_with(delimiter);
                if !quoted && !prefix.ends_with('=') && !literals.contains(word) {
                    keyword.get_or_insert(word);
                }
            }
            _ => {}
        }
    }
    keyword.map(str::to_owned)
}

fn claims(graph: &Graph, e: &Entity, literals: &BTreeSet<String>, out: &mut Vec<DepthAdvisory>) {
    let edges = graph.outgoing(&e.key);
    let scoped = e.key.kind == EntityKind::Invariant
        && edges
            .iter()
            .any(|edge| edge.rel == EdgeRel::Scope && edge.dst.kind == EntityKind::Operation);
    let qualified =
        !e.config_gates().is_empty() || edges.iter().any(|edge| edge.rel == EdgeRel::Assumes);
    let posts = e
        .as_operation()
        .into_iter()
        .flat_map(|op| op.post.iter())
        .enumerate()
        .map(|(i, text)| (format!("post[{i}]"), text));
    for (field, text) in std::iter::once(("statement".to_string(), &e.statement)).chain(posts) {
        if !qualified
            && (scoped || field != "statement")
            && let Some(keyword) = universal(text, literals)
        {
            out.push(DepthAdvisory::UnqualifiedUniversal {
                entity: e.key.clone(),
                field: field.clone(),
                keyword,
            });
        }
        for edge in edges {
            if (edge.rel == EdgeRel::When
                || (edge.rel == EdgeRel::Preserves && e.as_operation().is_some()))
                && let Some(target) = graph.entities.get(&edge.dst)
                && let Some(overlap_pct) = overlap(text, &target.statement, 6, 72)
            {
                out.push(DepthAdvisory::DuplicateClaim {
                    source: e.key.clone(),
                    source_field: field.clone(),
                    target: edge.dst.clone(),
                    overlap_pct,
                });
            }
        }
    }
}

pub(super) fn collect(graph: &Graph, out: &mut Vec<DepthAdvisory>) -> DensityMetrics {
    use DepthAdvisory as A;
    let literals = super::prose::config_literals(graph)
        .map(|value| value.to_ascii_lowercase())
        .collect();
    let entities = graph.entities.len();
    let typed_edges = graph.forward.values().map(Vec::len).sum::<usize>();
    let mut metrics = DensityMetrics {
        entities,
        typed_edges,
        edges_per_entity_tenths: (typed_edges * 10 + entities / 2) / entities.max(1),
        indexed_symbol_hits: out.iter().filter(|a| a.is_indexed_symbol()).count(),
        ..Default::default()
    };
    let mut total = 0;
    let mut components = BTreeMap::new();
    for e in graph.entities.values() {
        let entity = &e.key;
        let words = e.statement.split_whitespace().count();
        total += words;
        let mut clauses = 0;
        let mut start = true;
        for token in e.statement.split_whitespace() {
            if start {
                clauses += 1;
            }
            start = token.ends_with(['.', '!', '?']);
        }
        if words > 50 || clauses > 2 {
            out.push(A::ProseDensity {
                entity: entity.clone(),
                reason: ProseDensityReason::LongStatement,
                words,
                clauses,
            });
        }
        let binding = graph.impl_bindings.get(entity);
        if let Some(b) = binding {
            let code = b
                .code
                .iter()
                .filter_map(|a| Some((a.to_string(), a.purpose()?)));
            for (anchor, text) in code.chain(
                b.own_purposes
                    .iter()
                    .map(|(glob, text)| (glob.to_string(), text.as_str())),
            ) {
                if let Some(reason) = purpose_reason(e, text) {
                    out.push(A::RedundantPurpose {
                        entity: entity.clone(),
                        anchor,
                        reason,
                    });
                }
            }
        }
        claims(graph, e, &literals, out);
        if let Some(op) = e.as_operation() {
            metrics.operations += 1;
            let (count, bare) = components
                .entry(op.component.key())
                .or_insert((0usize, 0usize));
            *count += 1;
            let unlinked = op.preserves.is_empty()
                && op.satisfies.is_empty()
                && op.when.is_empty()
                && op.interface.is_none();
            if unlinked && op.errors.is_empty() && binding.is_none_or(|b| b.code.len() <= 1) {
                *bare += 1;
            }
            if unlinked
                && op.calls.is_empty()
                && op.reads.is_empty()
                && op.writes.is_empty()
                && op.effects.is_empty()
            {
                metrics.prose_only_operations += 1;
                let clauses = op.pre.len() + op.post.len() + op.errors.len();
                if clauses >= 3 {
                    out.push(A::ProseDensity {
                        entity: entity.clone(),
                        reason: ProseDensityReason::ProseOnlyOperation,
                        words,
                        clauses,
                    });
                }
            } else {
                metrics.operations_with_typed_edges += 1;
            }
        }
    }
    for (component, (operation_count, bare_single_symbol_ops)) in components {
        if operation_count >= 5 && bare_single_symbol_ops * 5 >= operation_count * 4 {
            out.push(A::OverGranularOps {
                component,
                operation_count,
                bare_single_symbol_ops,
            });
        }
    }
    metrics.avg_statement_words = (total + entities / 2) / entities.max(1);
    metrics
}
impl DensityMetrics {
    pub(super) fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}
impl std::fmt::Display for DensityMetrics {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let m = self;
        write!(
            f,
            "density: {} entities | {}.{} edges/entity | {} avg words/stmt | {}/{} ops typed ({} prose-only)",
            m.entities,
            m.edges_per_entity_tenths / 10,
            m.edges_per_entity_tenths % 10,
            m.avg_statement_words,
            m.operations_with_typed_edges,
            m.operations,
            m.prose_only_operations
        )
    }
}
