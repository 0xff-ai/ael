use std::collections::{BTreeMap, BTreeSet};

use ael_model::{
    Entity, EntityChange, EntityKey, EntityKind, Graph, Pinfile, PinnedEntity, PinnedFile,
    PinnedLabel, PinnedSignature, PinnedSymbol, Rule,
};
use hegel::Database;
use hegel::TestCase;
use hegel::generators as gs;
use serde_json::{Map, Value, json};

fn draw_entity_kind(tc: &TestCase) -> EntityKind {
    let idx = tc.draw(gs::integers::<usize>().max_value(EntityKind::ALL.len() - 1));
    EntityKind::ALL[idx]
}

fn draw_valid_id(tc: &TestCase) -> String {
    tc.draw(gs::from_regex(
        "[a-z][a-z0-9_.-]{0,18}(::[a-z][a-z0-9_-]{0,10})?",
    ))
}

fn make_component(id: &str, title: &str, statement: &str, uses: &[&str]) -> Entity {
    let mut map = Map::new();
    map.insert("kind".to_string(), json!("component"));
    map.insert("id".to_string(), json!(id));
    map.insert("title".to_string(), json!(title));
    map.insert("statement".to_string(), json!(statement));
    if !uses.is_empty() {
        let refs: Vec<Value> = uses
            .iter()
            .map(|target| json!({ "kind": "component", "id": target }))
            .collect();
        map.insert("uses".to_string(), Value::Array(refs));
    }
    Entity::from_raw_map(map).expect("valid component entity")
}

fn make_invariant(id: &str, title: &str, statement: &str) -> Entity {
    let mut map = Map::new();
    map.insert("kind".to_string(), json!("invariant"));
    map.insert("id".to_string(), json!(id));
    map.insert("title".to_string(), json!(title));
    map.insert("statement".to_string(), json!(statement));
    Entity::from_raw_map(map).expect("valid invariant entity")
}

fn make_entity_for_kind(kind: EntityKind, id: &str, title: &str, statement: &str) -> Entity {
    match kind {
        EntityKind::Component => make_component(id, title, statement, &[]),
        EntityKind::Invariant => make_invariant(id, title, statement),
        EntityKind::Requirement
        | EntityKind::Constraint
        | EntityKind::Measure
        | EntityKind::Interface
        | EntityKind::Decision
        | EntityKind::Tradeoff
        | EntityKind::Assumption => {
            let mut map = Map::new();
            map.insert("kind".to_string(), json!(kind.as_str()));
            map.insert("id".to_string(), json!(id));
            map.insert("title".to_string(), json!(title));
            map.insert("statement".to_string(), json!(statement));
            Entity::from_raw_map(map).expect("valid entity")
        }
        _ => make_component(id, title, statement, &[]),
    }
}

fn rule_multiset(graph: &Graph) -> BTreeMap<Rule, usize> {
    let mut counts = BTreeMap::new();
    for diag in &graph.diagnostics {
        *counts.entry(diag.rule).or_insert(0) += 1;
    }
    counts
}

// ---------------------------------------------------------------------------
// EntityKey parse / display / normalization properties
// ---------------------------------------------------------------------------

#[hegel::test(database = Database::Disabled)]
fn entity_key_display_parse_roundtrip_and_colon_normalization(tc: TestCase) {
    let kind = draw_entity_kind(&tc);
    let id = draw_valid_id(&tc);
    let key = EntityKey::new(kind, &id);

    let displayed = key.to_string();
    assert_eq!(displayed, format!("{kind}.{id}"));
    assert_eq!(displayed.parse::<EntityKey>(), Ok(key.clone()));

    let colon_form = format!("{kind}:{id}");
    let parsed_colon = colon_form.parse::<EntityKey>();
    assert_eq!(parsed_colon, Ok(key.clone()));
    assert_eq!(parsed_colon.unwrap().to_string(), displayed);

    let upper_kind_form = format!("{}.{}", kind.as_str().to_ascii_uppercase(), id);
    assert_eq!(upper_kind_form.parse::<EntityKey>(), Ok(key));
}

#[hegel::test(database = Database::Disabled)]
fn entity_key_rejects_empty_id_and_missing_separator(tc: TestCase) {
    let kind = draw_entity_kind(&tc);
    assert!(format!("{kind}.").parse::<EntityKey>().is_err());
    assert!(format!("{kind}:").parse::<EntityKey>().is_err());
    assert!(kind.as_str().parse::<EntityKey>().is_err());
    assert!(EntityKey::try_new(kind, "").is_err());
}

// ---------------------------------------------------------------------------
// GraphDiffer::diff properties (self-diff, swap symmetry, determinism)
// ---------------------------------------------------------------------------

fn draw_entity_specs(tc: &TestCase) -> Vec<Entity> {
    let count = tc.draw(gs::integers::<usize>().max_value(7));
    let mut seen = BTreeSet::new();
    let mut entities = Vec::new();
    let pool = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];
    let kinds = [
        EntityKind::Component,
        EntityKind::Invariant,
        EntityKind::Requirement,
        EntityKind::Decision,
    ];
    for _ in 0..count {
        let kind_idx = tc.draw(gs::integers::<usize>().max_value(kinds.len() - 1));
        let id_idx = tc.draw(gs::integers::<usize>().max_value(pool.len() - 1));
        let kind = kinds[kind_idx];
        let id = pool[id_idx];
        let key = EntityKey::new(kind, id);
        if !seen.insert(key) {
            continue;
        }
        let title = tc.draw(gs::from_regex("[A-Z][a-z]{2,10}"));
        let statement = tc.draw(gs::from_regex("[a-z ]{4,24}"));
        entities.push(make_entity_for_kind(kind, id, &title, &statement));
    }
    entities
}

#[hegel::test(database = Database::Disabled)]
fn graph_diff_self_is_empty_and_deterministic(tc: TestCase) {
    let entities = draw_entity_specs(&tc);
    let graph = Graph::build(entities, Vec::new());

    let self_diff = graph.diff(&graph, &[]);
    assert!(self_diff.changes.is_empty());
    assert!(self_diff.breaking_changes.is_empty());
    assert!(self_diff.contract_text_changes.is_empty());
    assert!(self_diff.impacted_invariants.is_empty());
    assert!(self_diff.impacted_decisions.is_empty());
}

#[hegel::test(database = Database::Disabled)]
fn graph_diff_swap_inverts_added_removed_and_is_deterministic(tc: TestCase) {
    let entities_a = draw_entity_specs(&tc);
    let entities_b = draw_entity_specs(&tc);
    let graph_a = Graph::build(entities_a, Vec::new());
    let graph_b = Graph::build(entities_b, Vec::new());

    let diff_ab = graph_a.diff(&graph_b, &[]);
    let diff_ab_again = graph_a.diff(&graph_b, &[]);
    assert_eq!(diff_ab, diff_ab_again);

    let diff_ba = graph_b.diff(&graph_a, &[]);

    let added_ab: BTreeSet<EntityKey> = diff_ab
        .changes
        .iter()
        .filter_map(|c| match c {
            EntityChange::Added { key, .. } => Some(key.clone()),
            _ => None,
        })
        .collect();
    let removed_ab: BTreeSet<EntityKey> = diff_ab
        .changes
        .iter()
        .filter_map(|c| match c {
            EntityChange::Removed { key, .. } => Some(key.clone()),
            _ => None,
        })
        .collect();
    let added_ba: BTreeSet<EntityKey> = diff_ba
        .changes
        .iter()
        .filter_map(|c| match c {
            EntityChange::Added { key, .. } => Some(key.clone()),
            _ => None,
        })
        .collect();
    let removed_ba: BTreeSet<EntityKey> = diff_ba
        .changes
        .iter()
        .filter_map(|c| match c {
            EntityChange::Removed { key, .. } => Some(key.clone()),
            _ => None,
        })
        .collect();

    assert_eq!(added_ab, removed_ba);
    assert_eq!(removed_ab, added_ba);

    type FieldDelta = (String, Option<Value>, Option<Value>);
    let amended_ab: BTreeMap<EntityKey, Vec<FieldDelta>> = diff_ab
        .changes
        .iter()
        .filter_map(|c| match c {
            EntityChange::Amended { key, fields, .. } => Some((
                key.clone(),
                fields
                    .iter()
                    .map(|f| (f.field.clone(), f.before.clone(), f.after.clone()))
                    .collect(),
            )),
            _ => None,
        })
        .collect();
    let amended_ba: BTreeMap<EntityKey, Vec<FieldDelta>> = diff_ba
        .changes
        .iter()
        .filter_map(|c| match c {
            EntityChange::Amended { key, fields, .. } => Some((
                key.clone(),
                fields
                    .iter()
                    .map(|f| (f.field.clone(), f.after.clone(), f.before.clone()))
                    .collect(),
            )),
            _ => None,
        })
        .collect();

    assert_eq!(amended_ab, amended_ba);
}

// ---------------------------------------------------------------------------
// Graph::build order-independence properties
// ---------------------------------------------------------------------------

#[hegel::test(database = Database::Disabled)]
fn graph_build_is_order_independent_for_unique_keys(tc: TestCase) {
    let ids = ["c0", "c1", "c2", "c3", "c4"];
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(ids.len()));
    let mut entities = Vec::with_capacity(count);
    for (idx, id) in ids.iter().take(count).enumerate() {
        let mut uses = Vec::new();
        for (target_idx, target_id) in ids.iter().take(count).enumerate() {
            if target_idx != idx && tc.draw(gs::booleans()) {
                uses.push(*target_id);
            }
        }
        entities.push(make_component(id, id, "Component spec.", &uses));
    }

    let order: Vec<usize> = tc.draw(gs::permutations((0..count).collect::<Vec<_>>()));
    let permuted: Vec<Entity> = order.into_iter().map(|i| entities[i].clone()).collect();

    let g1 = Graph::build(entities, Vec::new());
    let g2 = Graph::build(permuted, Vec::new());

    assert_eq!(g1.entities, g2.entities);
    assert_eq!(g1.forward, g2.forward);
    assert_eq!(g1.reverse, g2.reverse);
    assert_eq!(rule_multiset(&g1), rule_multiset(&g2));
}

#[hegel::test(database = Database::Disabled)]
fn graph_build_duplicate_key_diagnostic_multiset_is_order_independent(tc: TestCase) {
    let pool = ["dup_a", "dup_b", "dup_c"];
    let count = tc.draw(gs::integers::<usize>().min_value(2).max_value(8));
    let mut entities = Vec::with_capacity(count);
    for _ in 0..count {
        let idx = tc.draw(gs::integers::<usize>().max_value(pool.len() - 1));
        let id = pool[idx];
        entities.push(make_component(id, id, "Duplicate fixture.", &[]));
    }

    let order: Vec<usize> = tc.draw(gs::permutations((0..count).collect::<Vec<_>>()));
    let permuted: Vec<Entity> = order.into_iter().map(|i| entities[i].clone()).collect();

    let g1 = Graph::build(entities.clone(), Vec::new());
    let g2 = Graph::build(permuted, Vec::new());

    let unique_count: BTreeSet<EntityKey> = entities.iter().map(|e| e.key.clone()).collect();
    let expected_dups = count - unique_count.len();

    assert_eq!(rule_multiset(&g1), rule_multiset(&g2));
    assert_eq!(
        rule_multiset(&g1)
            .get(&Rule::SpecDuplicateId)
            .copied()
            .unwrap_or(0),
        expected_dups
    );
}

// ---------------------------------------------------------------------------
// Pinfile JSON round-trip property
// ---------------------------------------------------------------------------

#[hegel::test(database = Database::Disabled)]
fn pinfile_json_roundtrip_preserves_exact_equality(tc: TestCase) {
    let entity_count = tc.draw(gs::integers::<usize>().max_value(5));
    let mut pinfile = Pinfile::new();

    for _ in 0..entity_count {
        let kind = draw_entity_kind(&tc);
        let id = draw_valid_id(&tc);
        let key = EntityKey::new(kind, &id);

        let mut pinned = PinnedEntity::default();

        let sig_count = tc.draw(gs::integers::<usize>().max_value(3));
        for _ in 0..sig_count {
            let sym = tc.draw(gs::from_regex("[a-z_]{1,12}(::[a-z_]{1,10})?"));
            let file = tc.draw(gs::from_regex("src/[a-z_]{1,10}\\.rs"));
            let signature_hash = tc.draw(gs::optional(gs::from_regex("[0-9a-f]{8,16}")));
            pinned.signatures.insert(
                sym,
                PinnedSignature {
                    header_hash: None,
                    file,
                    signature_hash,
                    signature_text: None,
                },
            );
        }

        let vf_count = tc.draw(gs::integers::<usize>().max_value(2));
        for _ in 0..vf_count {
            let file = tc.draw(gs::from_regex("tests/[a-z_]{1,10}\\.rs"));
            let content_hash = tc.draw(gs::from_regex("[0-9a-f]{8,16}"));
            pinned
                .verifier_files
                .insert(file, PinnedFile { content_hash });
        }

        let vs_count = tc.draw(gs::integers::<usize>().max_value(2));
        for _ in 0..vs_count {
            let sym = tc.draw(gs::from_regex("tests::[a-z_]{1,12}"));
            let file = tc.draw(gs::from_regex("tests/[a-z_]{1,10}\\.rs"));
            let signature_hash = tc.draw(gs::optional(gs::from_regex("[0-9a-f]{8,16}")));
            let body_hash = tc.draw(gs::optional(gs::from_regex("[0-9a-f]{8,16}")));
            pinned.verifier_symbols.insert(
                sym,
                PinnedSymbol {
                    file,
                    signature_hash,
                    body_hash,
                    verifier_summary: None,
                },
            );
        }

        let label_count = tc.draw(gs::integers::<usize>().max_value(2));
        for _ in 0..label_count {
            let tag = tc.draw(gs::from_regex("[a-z][a-z0-9_-]{0,10}"));
            let scope_hashes = tc.draw(gs::vecs(gs::from_regex("[0-9a-f]{8,16}")).max_size(3));
            pinned.labels.insert(tag, PinnedLabel { scope_hashes });
        }

        pinfile.entities.insert(key, pinned);
    }

    let json = serde_json::to_string_pretty(&pinfile).expect("serialize Pinfile");
    let decoded: Pinfile = serde_json::from_str(&json).expect("deserialize Pinfile");
    assert_eq!(decoded, pinfile);

    let expected_sigs: usize = pinfile.entities.values().map(|e| e.signatures.len()).sum();
    let expected_verifiers: usize = pinfile
        .entities
        .values()
        .map(|e| e.verifier_symbols.len() + e.verifier_files.len())
        .sum();
    let expected_labels: usize = pinfile.entities.values().map(|e| e.labels.len()).sum();
    assert_eq!(decoded.total_signatures(), expected_sigs);
    assert_eq!(decoded.total_verifiers(), expected_verifiers);
    assert_eq!(decoded.total_labels(), expected_labels);
}
