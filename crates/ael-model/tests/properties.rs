use std::collections::{BTreeMap, BTreeSet};

use ael_model::{
    Entity, EntityChange, EntityKey, EntityKind, Graph, LockedEntity, LockedFile, LockedLabel,
    LockedSignature, LockedSymbol, Lockfile, Rule, TokenBudget,
};
use hegel::Database;
use hegel::TestCase;
use hegel::generators as gs;
use serde_json::{Map, Value, json};

const TRUNCATION_MARKER: &str = "\n... [TRUNCATED]\n";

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
// TokenBudget::clamp properties
// ---------------------------------------------------------------------------

#[hegel::test(database = Database::Disabled)]
fn token_budget_clamp_respects_limit_and_utf8_boundaries(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(400));
    let max_tokens = tc.draw(gs::integers::<usize>().max_value(120));

    let budget = TokenBudget::from_max(max_tokens);
    let expected_estimate = text.chars().count().div_ceil(4);
    assert_eq!(TokenBudget::estimate(&text), expected_estimate);

    if max_tokens == 0 {
        assert_eq!(budget, TokenBudget::Unlimited);
        assert_eq!(budget.limit(), None);
        let (out, truncated) = budget.clamp(&text);
        assert_eq!(out, text);
        assert!(!truncated);
        return;
    }

    assert_eq!(budget.limit(), Some(max_tokens));
    let (out, truncated) = budget.clamp(&text);

    assert!(
        TokenBudget::estimate(&out) <= max_tokens,
        "clamped estimate {} exceeded limit {}",
        TokenBudget::estimate(&out),
        max_tokens
    );
    assert!(out.is_char_boundary(out.len()));

    if expected_estimate <= max_tokens {
        assert_eq!(out, text);
        assert!(!truncated);
    } else {
        assert!(truncated);
        let max_chars = max_tokens * 4;
        let marker_chars = TRUNCATION_MARKER.chars().count();
        assert!(out.chars().count() <= max_chars);
        if max_chars <= marker_chars {
            let expected: String = text.chars().take(max_chars).collect();
            assert_eq!(out, expected);
        } else {
            assert!(
                out.contains(TRUNCATION_MARKER),
                "expected truncation marker in clamped output"
            );
        }
    }
}

#[hegel::test(database = Database::Disabled)]
fn token_budget_clamp_preserves_footer_only_when_room_allows(tc: TestCase) {
    let line_count = tc.draw(gs::integers::<usize>().min_value(3).max_value(20));
    let mut body_lines = Vec::with_capacity(line_count);
    for _ in 0..line_count {
        let line = tc.draw(gs::text().min_size(8).max_size(40));
        body_lines.push(line.replace('\n', " "));
    }
    let body = body_lines.join("\n");

    let footer_prefix = if tc.draw(gs::booleans()) {
        "_Omitted: "
    } else {
        "_Truncated to "
    };
    let footer_detail = tc
        .draw(gs::text().min_size(1).max_size(30))
        .replace(['\n', '_'], "x");
    let trailing_newlines = if tc.draw(gs::booleans()) { "\n" } else { "" };
    let footer_with_nl = format!("\n{footer_prefix}{footer_detail}_{trailing_newlines}");
    let full_text = format!("{body}{footer_with_nl}");

    let marker_chars = TRUNCATION_MARKER.chars().count();
    let footer_chars = footer_with_nl.chars().count();
    let threshold_chars = marker_chars + footer_chars + 16;

    // Pick budgets around the threshold, below marker_chars, and within budget.
    let full_tokens = TokenBudget::estimate(&full_text);
    let max_tokens = tc.draw(
        gs::integers::<usize>()
            .min_value(1)
            .max_value(full_tokens.saturating_add(4)),
    );

    let budget = TokenBudget::from_max(max_tokens);
    let (out, truncated) = budget.clamp(&full_text);

    assert!(TokenBudget::estimate(&out) <= max_tokens);
    if full_tokens <= max_tokens {
        assert_eq!(out, full_text);
        assert!(!truncated);
        return;
    }

    assert!(truncated);
    let max_chars = max_tokens * 4;
    if max_chars > threshold_chars {
        assert!(
            out.ends_with(&footer_with_nl),
            "expected footer {footer_with_nl:?} to be preserved at max_chars={max_chars} > threshold={threshold_chars}, got {out:?}"
        );
        assert!(out.contains(TRUNCATION_MARKER));
    } else if max_chars > marker_chars {
        assert!(
            out.ends_with(TRUNCATION_MARKER),
            "expected plain truncation marker at max_chars={max_chars} <= threshold={threshold_chars}, got {out:?}"
        );
    } else {
        let expected: String = full_text.chars().take(max_chars).collect();
        assert_eq!(out, expected);
    }
}

#[hegel::test(database = Database::Disabled)]
fn token_budget_clamp_ignores_non_footer_last_lines(tc: TestCase) {
    let body_line = tc
        .draw(gs::text().min_size(40).max_size(100))
        .replace('\n', "a");
    let tail_kind = tc.draw(gs::integers::<u8>().max_value(2));
    let tail = match tail_kind {
        0 => "regular trailing line without underscore",
        1 => "_Omitted: missing closing underscore",
        _ => "_OtherPrefix: looks italic_",
    };
    let text = format!("{body_line}\n{body_line}\n{tail}");
    let full_tokens = TokenBudget::estimate(&text);
    let min_tokens = (TRUNCATION_MARKER.chars().count() / 4) + 2;
    if full_tokens <= min_tokens {
        return;
    }
    let max_tokens = tc.draw(
        gs::integers::<usize>()
            .min_value(min_tokens)
            .max_value(full_tokens - 1),
    );
    let (out, truncated) = TokenBudget::from_max(max_tokens).clamp(&text);
    assert!(truncated);
    assert!(TokenBudget::estimate(&out) <= max_tokens);
    assert!(
        out.ends_with(TRUNCATION_MARKER),
        "non-footer tail must not be preserved: got {out:?}"
    );
}

#[test]
fn token_budget_exact_boundary_cases() {
    let footer = "\n_Omitted: 2 items_";
    let marker_chars = TRUNCATION_MARKER.chars().count(); // 17
    let footer_chars = footer.chars().count(); // 19
    // threshold_chars = 17 + 19 + 16 = 52 -> 52 / 4 = 13 tokens (equal => no footer), 14 tokens (56 > 52 => footer preserved)
    let threshold_chars = marker_chars + footer_chars + 16;
    assert_eq!(threshold_chars % 4, 0);
    let at_threshold_tokens = threshold_chars / 4;
    let above_threshold_tokens = at_threshold_tokens + 1;

    let body = "alpha line of text\nbeta line of text\ngamma line of text\ndelta line of text\nepsilon line of text";
    let full = format!("{body}{footer}");
    assert!(TokenBudget::estimate(&full) > above_threshold_tokens);

    let (at_out, at_trunc) = TokenBudget::from_max(at_threshold_tokens).clamp(&full);
    assert!(at_trunc);
    assert!(TokenBudget::estimate(&at_out) <= at_threshold_tokens);
    assert!(at_out.ends_with(TRUNCATION_MARKER));

    let (above_out, above_trunc) = TokenBudget::from_max(above_threshold_tokens).clamp(&full);
    assert!(above_trunc);
    assert!(TokenBudget::estimate(&above_out) <= above_threshold_tokens);
    assert!(above_out.ends_with(footer));
    assert!(above_out.contains(TRUNCATION_MARKER));

    // Single-line text starting with _Omitted: has no newline separator so is not split as footer.
    let single_line = format!("_Omitted: {}_", "x".repeat(100));
    let (single_out, single_trunc) = TokenBudget::from_max(12).clamp(&single_line);
    assert!(single_trunc);
    assert!(single_out.ends_with(TRUNCATION_MARKER));

    // Exact estimate boundary: estimate == max_tokens must not truncate.
    let exact = "abcd".repeat(5); // 20 chars => estimate 5
    assert_eq!(TokenBudget::estimate(&exact), 5);
    let (unchanged, trunc) = TokenBudget::from_max(5).clamp(&exact);
    assert_eq!(unchanged, exact);
    assert!(!trunc);

    // Exact marker boundary: max_chars == 16 <= 17 (4 tokens) vs max_chars == 20 > 17 (5 tokens).
    let long = "a".repeat(80);
    let (tiny, tiny_trunc) = TokenBudget::from_max(4).clamp(&long);
    assert!(tiny_trunc);
    assert_eq!(tiny.len(), 16);
    assert!(!tiny.contains(TRUNCATION_MARKER));

    let (with_marker, marker_trunc) = TokenBudget::from_max(5).clamp(&long);
    assert!(marker_trunc);
    assert!(with_marker.ends_with(TRUNCATION_MARKER));
    assert!(TokenBudget::estimate(&with_marker) <= 5);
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
    assert_eq!(g1.alias_index, g2.alias_index);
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
            .get(&Rule::ModelDuplicateId)
            .copied()
            .unwrap_or(0),
        expected_dups
    );
}

// ---------------------------------------------------------------------------
// Lockfile JSON round-trip property
// ---------------------------------------------------------------------------

#[hegel::test(database = Database::Disabled)]
fn lockfile_json_roundtrip_preserves_exact_equality(tc: TestCase) {
    let entity_count = tc.draw(gs::integers::<usize>().max_value(5));
    let mut lockfile = Lockfile::new();

    for _ in 0..entity_count {
        let kind = draw_entity_kind(&tc);
        let id = draw_valid_id(&tc);
        let key = EntityKey::new(kind, &id);

        let mut locked = LockedEntity::default();

        let sig_count = tc.draw(gs::integers::<usize>().max_value(3));
        for _ in 0..sig_count {
            let sym = tc.draw(gs::from_regex("[a-z_]{1,12}(::[a-z_]{1,10})?"));
            let file = tc.draw(gs::from_regex("src/[a-z_]{1,10}\\.rs"));
            let signature_hash = tc.draw(gs::optional(gs::from_regex("[0-9a-f]{8,16}")));
            locked.signatures.insert(
                sym,
                LockedSignature {
                    file,
                    signature_hash,
                },
            );
        }

        let vf_count = tc.draw(gs::integers::<usize>().max_value(2));
        for _ in 0..vf_count {
            let file = tc.draw(gs::from_regex("tests/[a-z_]{1,10}\\.rs"));
            let content_hash = tc.draw(gs::from_regex("[0-9a-f]{8,16}"));
            locked
                .verifier_files
                .insert(file, LockedFile { content_hash });
        }

        let vs_count = tc.draw(gs::integers::<usize>().max_value(2));
        for _ in 0..vs_count {
            let sym = tc.draw(gs::from_regex("tests::[a-z_]{1,12}"));
            let file = tc.draw(gs::from_regex("tests/[a-z_]{1,10}\\.rs"));
            let signature_hash = tc.draw(gs::optional(gs::from_regex("[0-9a-f]{8,16}")));
            let body_hash = tc.draw(gs::optional(gs::from_regex("[0-9a-f]{8,16}")));
            locked.verifier_symbols.insert(
                sym,
                LockedSymbol {
                    file,
                    signature_hash,
                    body_hash,
                },
            );
        }

        let label_count = tc.draw(gs::integers::<usize>().max_value(2));
        for _ in 0..label_count {
            let tag = tc.draw(gs::from_regex("[a-z][a-z0-9_-]{0,10}"));
            let scope_hashes = tc.draw(gs::vecs(gs::from_regex("[0-9a-f]{8,16}")).max_size(3));
            locked.labels.insert(tag, LockedLabel { scope_hashes });
        }

        lockfile.entities.insert(key, locked);
    }

    let json = serde_json::to_string_pretty(&lockfile).expect("serialize Lockfile");
    let decoded: Lockfile = serde_json::from_str(&json).expect("deserialize Lockfile");
    assert_eq!(decoded, lockfile);

    let expected_sigs: usize = lockfile.entities.values().map(|e| e.signatures.len()).sum();
    let expected_verifiers: usize = lockfile
        .entities
        .values()
        .map(|e| e.verifier_symbols.len() + e.verifier_files.len())
        .sum();
    let expected_labels: usize = lockfile.entities.values().map(|e| e.labels.len()).sum();
    assert_eq!(decoded.total_signatures(), expected_sigs);
    assert_eq!(decoded.total_verifiers(), expected_verifiers);
    assert_eq!(decoded.total_labels(), expected_labels);
}
