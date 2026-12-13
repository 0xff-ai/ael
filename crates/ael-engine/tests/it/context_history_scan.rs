use std::collections::BTreeSet;
use std::fmt::Write as _;

use ael_ast::SymbolIndex;
use ael_engine::context::ContextBuilder;
use ael_engine::{
    AnchorLockKind, BoundWorkspace, ContextEnvelope, ContextOptions, DEFAULT_HISTORY_COMMIT_LIMIT,
    Engine, EngineConfig, HistoryGitProvenance, HistoryReport, ProvenanceEvent, RepoScan,
    ScanOptions, ShowEntityDetail, ShowReport, SnippetOptions, TokenBudget, UnresolvedAnchor,
    effective_ignore_filter, init_workspace_with_auto_ignores,
};
use ael_model::{
    CodeRef, Confidentiality, DataIntegrity, Effect, EntityKey, EntityKind, FileRef, GlobRef,
    Graph, ImplBinding, InvariantRef, Privilege, SecurityBinding, VerifierRef, Workspace,
};
use ael_testkit::TestRepo;
use rstest::rstest;
use serde_json::json;

use crate::{bind_owns, empty_bind, entity, graph as build_graph, impl_bind};

/// Shorthand [`EntityKey`] construction inside assertions.
fn key(kind: EntityKind, id: &str) -> EntityKey {
    EntityKey::new(kind, id)
}

/// Entity keys present in a built envelope, for set-membership assertions.
fn present(env: &ContextEnvelope) -> BTreeSet<EntityKey> {
    env.entities.iter().map(|e| e.key.clone()).collect()
}

fn build_context(
    bound: &BoundWorkspace<'_>,
    queries: &[String],
    options: &ContextOptions,
) -> ContextEnvelope {
    ContextBuilder::new(bound, *options).build(queries)
}

/// Build the envelope for one query with default options.
fn ctx(bound: &BoundWorkspace<'_>, query: &str) -> ContextEnvelope {
    ctx_with(bound, query, ContextOptions::default())
}

/// Build the envelope for one query with explicit snippet and budget options.
fn ctx_with(bound: &BoundWorkspace<'_>, query: &str, options: ContextOptions) -> ContextEnvelope {
    build_context(bound, &[query.to_owned()], &options)
}

/// Build a context envelope from a live [`Engine`], as `ael inspect` does.
fn inspect(engine: &mut Engine, queries: &[&str], options: ContextOptions) -> ContextEnvelope {
    let queries: Vec<String> = queries.iter().map(|q| (*q).to_owned()).collect();
    engine.context(&queries, &options).expect("context")
}

/// Repo with `.ael/kcl.mod` enabling `packs`, the `system.k` body, files, and a ready [`Engine`].
fn engine_with_packs(
    spec_body: &str,
    files: &[(&str, &str)],
    packs: &[&str],
) -> (TestRepo, Engine) {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", packs).spec("system.k", spec_body);
    for (path, body) in files {
        repo.write(path, body);
    }
    let engine = Engine::new(EngineConfig::new(repo.root())).expect("engine");
    (repo, engine)
}

/// [`engine_with_packs`] with no optional ontology packs enabled.
fn engine_with(spec_body: &str, files: &[(&str, &str)]) -> (TestRepo, Engine) {
    engine_with_packs(spec_body, files, &[])
}

/// Parsed rows from `ael scan --jsonl`.
fn jsonl_rows(jsonl: &str) -> Vec<serde_json::Value> {
    jsonl
        .lines()
        .map(|line| serde_json::from_str(line).expect("jsonl row"))
        .collect()
}

/// Assert a Markdown rendering contract: `present` phrases appear, `absent` phrases do not.
fn assert_md(md: &str, present: &[&str], absent: &[&str]) {
    for needle in present {
        assert!(md.contains(needle), "missing {needle:?} in:\n{md}");
    }
    for needle in absent {
        assert!(!md.contains(needle), "unexpected {needle:?} in:\n{md}");
    }
}

/// Render `ShowReport::Query` for one component, as `ael show` does.
fn render_show_query(graph: &Graph, id: &str) -> String {
    let entity = graph.entities[&key(EntityKind::Component, id)].clone();
    ShowReport::Query {
        query: id.to_owned(),
        matches: vec![ShowEntityDetail::from_graph(graph, &entity)],
        compile_errors: Vec::new(),
    }
    .render_markdown()
}

/// `security.Bind` overlay granting `privilege` to `target`.
fn security_bind(target: EntityKey, privilege: Privilege) -> SecurityBinding {
    SecurityBinding {
        target,
        privilege: Some(privilege),
        integrity: None,
        confidentiality: None,
        sanitizes: Vec::new(),
        loc: None,
    }
}

const KCL_IMPORTS: &str = "import ael\nimport ael.impl\nimport ael.ref";

/// Prefix a spec body with the `ael`, `ael.impl`, and `ael.ref` imports every fixture needs.
fn kcl(body: &str) -> String {
    format!("{KCL_IMPORTS}\n\n{body}")
}

/// Prefix a spec body with the `ael` and `ael.ref` imports.
fn kcl_arch(body: &str) -> String {
    format!("import ael\nimport ael.ref\n\n{body}")
}

/// Prefix a spec body with only the `ael` import.
fn kcl_core(body: &str) -> String {
    format!("import ael\n\n{body}")
}

/// One `ael.Component` declaration with the fixture title, for specs that only vary a statement.
fn component_spec(id: &str, statement: &str) -> String {
    kcl_core(&format!(
        "ael.Component(\"{id}\") {{\n    title = \"Fixture\", statement = \"{statement}\"\n}}\n"
    ))
}

#[test]
fn context_builds_transitive_footprints_snippets_and_respects_token_budget() {
    let repo = TestRepo::non_git();
    let mut long_fn = String::from("pub fn entry_fn() {\n");
    for i in 0..35 {
        let _ = writeln!(long_fn, "    let step_{i} = {i};");
    }
    long_fn.push_str("}\npub fn leaf_fn() {}\n");
    repo.write("src/lib.rs", &long_fn);

    let index = SymbolIndex::build(repo.root(), &[]);
    let graph = Graph::build_with_overlays(
        vec![
            entity(json!({"kind": "component", "id": "core", "statement": "Core component."})),
            entity(json!({
                "kind": "state",
                "id": "core::ledger",
                "component": {"kind": "component", "id": "core"},
                "form": "log",
                "statement": "Append-only ledger."
            })),
            entity(json!({
                "kind": "config",
                "id": "core::sync_mode",
                "component": {"kind": "component", "id": "core"},
                "set_at": "boot",
                "values": ["strict", "relaxed"],
                "default": "strict",
                "statement": "Synchronization mode."
            })),
            entity(json!({
                "kind": "operation",
                "id": "core::leaf",
                "component": {"kind": "component", "id": "core"},
                "statement": "Leaf operation.",
                "writes": [{"kind": "state", "id": "core::ledger"}],
                "effects": ["blocking"],
                "when": [{"config": {"kind": "config", "id": "core::sync_mode"}, "any_of": ["strict"]}]
            })),
            entity(json!({
                "kind": "operation",
                "id": "core::entry",
                "component": {"kind": "component", "id": "core"},
                "statement": "Entry operation.",
                "calls": [{"kind": "operation", "id": "core::leaf"}],
                "effects": ["allocates"]
            })),
            entity(json!({
                "kind": "invariant",
                "id": "durability",
                "category": "safety",
                "statement": "Ledger writes must flush before ack.",
                "scope": [{"kind": "state", "id": "core::ledger"}]
            })),
        ],
        vec![
            impl_bind(EntityKind::Component, "core", &["src/lib.rs"], &[]),
            impl_bind(
                EntityKind::Operation,
                "core::leaf",
                &[],
                &["src/lib.rs#leaf_fn"],
            ),
            impl_bind(
                EntityKind::Operation,
                "core::entry",
                &[],
                &["src/lib.rs#entry_fn", "entry_fn"],
            ),
        ],
        Vec::new(),
        BTreeSet::new(),
        Vec::new(),
    );

    // Full envelope with snippets.
    let opts = ContextOptions {
        snippets: Some(SnippetOptions {
            max_lines: 6,
            max_total_bytes: 1024,
        }),
        budget: TokenBudget::DEFAULT,
    };
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    let env = build_context(&bound, &["operation.core::entry".into()], &opts);
    assert!(!env.truncated);
    assert_eq!(env.snippets.len(), 1); // scoped to direct anchors of `operation.core::entry` (entry_fn deduplicated across 2 anchors)
    let entry_fp = env
        .operation_footprints
        .iter()
        .find(|fp| fp.operation == EntityKey::new(EntityKind::Operation, "core::entry"))
        .expect("entry footprint");
    assert!(
        entry_fp
            .transitive_writes
            .contains(&EntityKey::new(EntityKind::State, "core::ledger"))
    );
    assert!(entry_fp.transitive_effects.contains(&Effect::Blocking));
    assert!(entry_fp.transitive_effects.contains(&Effect::Allocates));
    assert_eq!(entry_fp.config_gates.len(), 1);

    let md = env.render_markdown();
    assert!(md.contains("blocking (transitive)"));
    assert!(md.contains("config.core::sync_mode in [strict]"));
    assert!(md.contains("invariant.durability"));
    assert!(!md.contains("- `operation.core::entry` `when`:"));
    assert!(!md.contains("- `operation.core::leaf` `when`:"));

    // Tight budget triggers shedding and clamping while respecting `max_tokens`.
    let tight = build_context(
        &bound,
        &["operation.core::entry".into()],
        &ContextOptions {
            snippets: Some(SnippetOptions::default()),
            budget: TokenBudget::from_max(90),
        },
    );
    assert!(tight.truncated);
    assert!(TokenBudget::estimate(&tight.render_markdown()) <= 90);

    // Unresolved anchor reporting.
    let broken_graph = Graph::build_with_overlays(
        vec![entity(json!({
            "kind": "operation",
            "id": "none::missing_op",
            "component": {"kind": "component", "id": "none"},
            "statement": "Missing operation."
        }))],
        vec![impl_bind(
            EntityKind::Operation,
            "none::missing_op",
            &[],
            &["no_such_symbol"],
        )],
        Vec::new(),
        BTreeSet::new(),
        Vec::new(),
    );
    let empty_idx = SymbolIndex::default();
    let env_missing = build_context(
        &BoundWorkspace::new(repo.root(), &broken_graph, &empty_idx),
        &["operation.none::missing_op".into()],
        &ContextOptions::default(),
    );
    assert_eq!(
        env_missing.unresolved_anchors,
        vec![UnresolvedAnchor {
            entity: EntityKey::new(EntityKind::Operation, "none::missing_op"),
            anchor: "no_such_symbol".to_string()
        }]
    );
}

#[test]
fn scan_escapes_globs_and_emits_file_anchors() {
    let make_cmp = |id: &str, owns: &[String]| {
        (
            entity(json!({
                "kind": "component",
                "id": id,
                "statement": format!("Component {id}.")
            })),
            ImplBinding {
                owns: owns.iter().map(GlobRef::new).collect(),
                ..empty_bind(EntityKind::Component, id)
            },
        )
    };

    // 1. Escaped `[id]` directory and literal file globs verified through real SymbolBindings.
    let glob_repo = TestRepo::non_git();
    glob_repo
        .write("src/routes/[id]/page.ts", "export function renderId() {}\n")
        .write("src/routes/i/page.ts", "export function renderI() {}\n")
        .write("src/routes/[id].ts", "export function flatId() {}\n")
        .write("src/routes/i.ts", "export function flatI() {}\n");

    let glob_index = SymbolIndex::build(glob_repo.root(), &[]);
    let glob_scan = RepoScan::from_index(&glob_index);
    assert!(
        glob_scan
            .groups
            .items
            .iter()
            .any(|g| g.group == "src/routes/[id]"),
        "{:?}",
        glob_scan.groups.items
    );

    let (c1, b1) = make_cmp("route_id_dir", &["src/routes/[[]id[]]/**".to_string()]);
    let (c2, b2) = make_cmp("route_id_file", &["src/routes/[[]id[]].ts".to_string()]);
    let graph = Graph::build_with_overlays(
        vec![c1, c2],
        vec![b1, b2],
        Vec::new(),
        BTreeSet::new(),
        Vec::new(),
    );
    let bindings = BoundWorkspace::in_memory(&graph, &glob_index);
    let owners_of = |path: &str| -> Vec<String> {
        bindings
            .entities_for_path(path)
            .into_iter()
            .map(|e| e.key.id.as_str().to_string())
            .collect()
    };
    assert_eq!(owners_of("src/routes/[id]/page.ts"), vec!["route_id_dir"]);
    assert!(owners_of("src/routes/i/page.ts").is_empty());
    assert_eq!(owners_of("src/routes/[id].ts"), vec!["route_id_file"]);
    assert!(owners_of("src/routes/i.ts").is_empty());

    // 2. `--symbols` toggle includes/omits per-declaration table cleanly.
    let anchor_repo = TestRepo::non_git();
    for rel in [
        "src/store/index.ts",
        "src/store/read.ts",
        "src/store/write.ts",
        "src/store/nested/read.ts",
    ] {
        anchor_repo.write(rel, "export function run() {}\n");
    }
    let mut engine =
        ael_engine::Engine::new(ael_engine::EngineConfig::new(anchor_repo.root())).unwrap();
    let default_scan = engine.scan().unwrap();
    assert!(default_scan.symbols.is_none());
    assert!(
        !default_scan
            .render_markdown()
            .contains("## Public declarations")
    );

    let sym_scan = engine
        .scan_report(&ael_engine::ScanOptions {
            symbols: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(sym_scan.symbols.as_ref().unwrap().total, 4);
    assert!(
        sym_scan
            .render_markdown()
            .contains("## Public declarations")
    );
}

#[test]
fn binary_search_token_budget_sheds_tiers_and_preserves_roots_and_invariants() {
    let repo = TestRepo::non_git();
    let mut entities = vec![
        entity(json!({"kind": "component", "id": "root", "statement": "Primary root component"})),
        entity(json!({
            "kind": "invariant",
            "id": "core_safety",
            "statement": "Root invariant must never be shed under budget pressure",
            "scope": [{ "kind": "component", "id": "root" }]
        })),
    ];
    for i in 0..24 {
        entities.push(entity(json!({
            "kind": "state",
            "id": format!("root::state_{i:02}"),
            "component": { "kind": "component", "id": "root" },
            "form": "store",
            "statement": format!("Detailed architectural state store #{i} with enough prose to consume token budget cleanly across multiple lines.")
        })));
    }
    let graph = Graph::build_with_overlays(
        entities,
        vec![impl_bind(EntityKind::Component, "root", &["src/**"], &[])],
        Vec::new(),
        BTreeSet::new(),
        Vec::new(),
    );
    let index = SymbolIndex::default();

    let env = build_context(
        &BoundWorkspace::new(repo.root(), &graph, &index),
        &["component.root".to_string()],
        &ContextOptions {
            snippets: None,
            budget: TokenBudget::from_max(260),
        },
    );
    assert!(env.truncated);
    assert!(env.estimated_tokens <= 260, "got {}", env.estimated_tokens);
    assert!(
        env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Component, "root"))
    );
    assert!(
        env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Invariant, "core_safety"))
    );
    let kept_states = env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::State)
        .count();
    assert!(
        kept_states > 0 && kept_states < 24,
        "expected partial shedding of states, kept {kept_states}"
    );

    // Budget shedding must also drop verbose non-root Requirements before clamping hides the root.
    let mut req_entities = vec![entity(json!({
        "kind": "component",
        "id": "focus",
        "statement": "Primary requested component.",
        "satisfies": (0..8)
            .map(|i| json!({"kind": "requirement", "id": format!("req_{i:02}")}))
            .collect::<Vec<_>>()
    }))];
    for i in 0..8 {
        req_entities.push(entity(json!({
            "kind": "requirement",
            "id": format!("req_{i:02}"),
            "statement": format!("Verbose requirement #{i} repeating lots of context words to consume budget space rapidly across paragraphs and clauses.")
        })));
    }
    let req_graph = Graph::build(req_entities, Vec::new());
    let req_env = build_context(
        &BoundWorkspace::new(repo.root(), &req_graph, &index),
        &["component.focus".to_string()],
        &ContextOptions {
            snippets: None,
            budget: TokenBudget::from_max(120),
        },
    );
    let req_md = req_env.render_markdown();
    assert!(
        req_md.contains("component.focus"),
        "requested root must remain visible under tight budget:\n{req_md}"
    );
    let kept_reqs = req_env
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Requirement)
        .count();
    assert!(
        kept_reqs < 8,
        "non-root requirements must shed, kept {kept_reqs}"
    );
}

#[test]
fn hub_context_skips_uses_peer_internals_and_protects_root_owned_states() {
    let repo = TestRepo::non_git();
    let mut entities = vec![
        entity(json!({
            "kind": "component",
            "id": "dispatch",
            "statement": "Central command dispatcher",
            "uses": [
                { "kind": "component", "id": "peer_a" },
                { "kind": "component", "id": "peer_b" }
            ]
        })),
        entity(json!({
            "kind": "state",
            "id": "dispatch::dispatch_state",
            "component": { "kind": "component", "id": "dispatch" },
            "form": "store",
            "statement": "Dispatch command table owned by root."
        })),
        entity(json!({
            "kind": "decision",
            "id": "dispatch_dec",
            "governs": [{ "kind": "component", "id": "dispatch" }],
            "statement": "Single-threaded dispatch loop",
            "rationale": "Avoids lock contention on the command hot path."
        })),
        entity(
            json!({"kind": "component", "id": "peer_a", "statement": "Networking peer component"}),
        ),
        entity(json!({
            "kind": "decision",
            "id": "peer_a_internal_dec",
            "governs": [{ "kind": "component", "id": "peer_a" }],
            "statement": "Dedicated IO threads for socket reads",
            "rationale": "Peer-internal design decision."
        })),
        entity(json!({
            "kind": "invariant",
            "id": "peer_a_inv",
            "statement": "Peer cross-cutting invariant must remain visible.",
            "scope": [{ "kind": "component", "id": "peer_a" }]
        })),
        entity(json!({
            "kind": "component",
            "id": "peer_b",
            "statement": "Persistence peer with lengthy summary to consume budget cleanly across lines."
        })),
    ];
    for i in 0..8 {
        entities.push(entity(json!({
            "kind": "component",
            "id": format!("extra_peer_{i}"),
            "statement": format!("Extra peer #{i} with enough description prose to trigger Phase A shedding under tight budget."),
            "uses": [{ "kind": "component", "id": "dispatch" }]
        })));
    }
    let graph = Graph::build(entities, Vec::new());
    let index = SymbolIndex::default();

    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    // 1. Unbounded: peer_a's internal decision and private invariant are NOT pulled.
    let full = build_context(
        &bound,
        &["component.dispatch".to_string()],
        &ContextOptions {
            snippets: None,
            budget: TokenBudget::Unlimited,
        },
    );
    assert!(
        full.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Decision, "dispatch_dec"))
    );
    assert!(
        !full
            .entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Invariant, "peer_a_inv")),
        "uses-only peer's private invariant must not flood hub context"
    );
    assert!(
        !full
            .entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Decision, "peer_a_internal_dec")),
        "uses-only peer's internal decision must not flood hub context"
    );

    // 2. Under tight budget: peer components are shed before root-owned state or root decision.
    let tight = build_context(
        &bound,
        &["component.dispatch".to_string()],
        &ContextOptions {
            snippets: None,
            budget: TokenBudget::from_max(220),
        },
    );
    assert!(tight.truncated);
    assert!(tight.estimated_tokens <= 220);
    assert!(
        tight
            .entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::State, "dispatch::dispatch_state")),
        "root-owned state must survive Phase A peer shedding"
    );
    assert!(
        tight
            .entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Decision, "dispatch_dec")),
        "root decision must survive budget shedding"
    );
    let kept_components = tight
        .entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Component)
        .count();
    assert!(
        kept_components < 11,
        "expected peer components to be shed first, kept {kept_components}"
    );
}

#[test]
fn context_scopes_uses_forbids_and_flow_steps_to_the_first_hop() {
    let (_repo, mut engine) = engine_with(
        &kcl(r#"
ael.Interface("rdb_format") { mechanism = "format", title = "Fixture", statement = "Snapshot format." }

ael.Component("keyspace") { title = "Fixture", statement = "Keyspace." }

ael.Component("rdb") {
    title = "Fixture", statement = "Snapshot writer."
    implements = [ref.interface("rdb_format")]
    uses = [ael.Use(ref.component("keyspace")) {
        purpose = "Peer-only purpose should stay compact when rdb is not root."
    }]
}

ael.Operation(ref.component("rdb"), "bgsave") {
    title = "Fixture", statement = "Dump RDB snapshot."
    calls = [ref.component("rdb").operation("internal_flush")]
    preserves = [ref.invariant("rdb_internal_inv")]
}

ael.Operation(ref.component("rdb"), "internal_flush") {
    title = "Fixture", statement = "Internal flush helper."
}

ael.Invariant("rdb_internal_inv") {
    category = "safety"
    title = "Fixture", statement = "Internal RDB invariant."
    scope = [ref.component("rdb")]
}

ael.Component("replication") {
    title = "Fixture", statement = "Primary-to-replica streaming."
    uses = [
        ref.component("keyspace"),
        ael.Use(ref.component("rdb")) {
            purpose = "Streams full RDB snapshots on PSYNC2 fallback."
            via = [ref.interface("rdb_format")]
            parts = [ref.component("rdb").operation("bgsave")]
        }
    ]
}

ael.Constraint("pci_isolation") {
    category = "security"
    title = "Fixture", statement = "Only card_vault touches raw PANs."
    scope = [ref.component("card_vault")]
}

ael.Component("card_vault") {
    title = "Fixture", statement = "PCI enclave detokenizing card numbers."
    preserves = [ref.invariant("card_vault_inv")]
}

ael.Invariant("card_vault_inv") {
    category = "security"
    title = "Fixture", statement = "PANs never leave the PCI enclave."
    scope = [ref.component("card_vault")]
}

ael.Component("billing") {
    title = "Fixture", statement = "Invoice calculation subsystem."
    forbids = [ael.Forbid(ref.component("card_vault")) {
        per = [ref.constraint("pci_isolation")]
        reason = "Billing works on opaque tokens only."
    }]
}

ael.Flow("charge_flow") {
    mode = "pipeline"
    title = "Fixture", statement = "Authorize payment."
    steps = [
        ael.Step(ref.component("card_vault")) { action = "Detokenizes PAN inside PCI enclave." },
        "Persists audit record."
    ]
}
"#),
        &[],
    );

    // `Use.via`/`Use.parts` pull the referenced part and interface, never their own hops.
    let env = inspect(
        &mut engine,
        &["component.replication"],
        ContextOptions::default(),
    );
    let pulled = present(&env);
    assert!(pulled.contains(&key(EntityKind::Operation, "rdb::bgsave")));
    assert!(pulled.contains(&key(EntityKind::Interface, "rdb_format")));
    assert!(!pulled.contains(&key(EntityKind::Operation, "rdb::internal_flush")));
    assert!(!pulled.contains(&key(EntityKind::Invariant, "rdb_internal_inv")));
    let rdb_use = env.component_deps[&key(EntityKind::Component, "replication")]
        .uses
        .iter()
        .find(|u| u.target.key() == key(EntityKind::Component, "rdb"))
        .expect("declared use edge");
    assert_eq!((rdb_use.via.len(), rdb_use.parts.len()), (1, 1));
    assert_eq!(
        rdb_use.via[0].key(),
        key(EntityKind::Interface, "rdb_format")
    );
    assert_eq!(
        rdb_use.parts[0].key(),
        key(EntityKind::Operation, "rdb::bgsave")
    );
    let md = env.render_markdown();
    assert_md(&md, &["via: `interface.rdb_format`"], &[]);
    assert_md(&md, &["parts: `operation.rdb::bgsave`"], &[]);
    assert_md(&md, &[], &["Peer-only purpose"]);
    let graph = engine.cached_workspace().expect("workspace").graph.clone();
    let show = render_show_query(&graph, "replication");
    assert_md(&show, &["parts: operation.rdb::bgsave]"], &[]);

    // `Forbid.per` never widens the first hop, and both `context` and `show` annotate it.
    let billing = inspect(
        &mut engine,
        &["component.billing"],
        ContextOptions::default(),
    );
    let billing_keys = present(&billing);
    assert!(!billing_keys.contains(&key(EntityKind::Component, "card_vault")));
    assert!(!billing_keys.contains(&key(EntityKind::Constraint, "pci_isolation")));
    assert!(!billing_keys.contains(&key(EntityKind::Invariant, "card_vault_inv")));
    let forbid = billing.component_deps[&key(EntityKind::Component, "billing")]
        .forbids
        .first()
        .expect("declared forbid edge");
    assert_eq!(forbid.key(), key(EntityKind::Component, "card_vault"));
    assert_eq!(forbid.per.len(), 1);
    assert_eq!(
        forbid.per[0].key(),
        key(EntityKind::Constraint, "pci_isolation")
    );
    assert_eq!(
        forbid.reason.as_deref(),
        Some("Billing works on opaque tokens only.")
    );
    let billing_md = billing.render_markdown();
    assert_md(&billing_md, &["[per: `constraint.pci_isolation`]"], &[]);
    let show = render_show_query(&graph, "billing");
    assert_md(&show, &["[per: constraint.pci_isolation]"], &[]);

    // A `Flow` step renders its action next to the typed target.
    let flow = inspect(
        &mut engine,
        &["flow.charge_flow"],
        ContextOptions::default(),
    );
    let flow_md = flow.render_markdown();
    assert_md(&flow_md, &["— Detokenizes PAN inside PCI enclave."], &[]);
}

#[test]
fn inspect_keeps_the_trigger_gate_and_failure_handler_with_each_recovery_path() {
    let (_repo, mut engine) = engine_with(
        &kcl_arch(
            r#"
ael.Component("store") { title = "Store", statement = "Stores records." }
_store = ref.component("store")
ael.State(_store, "data") { title = "Data", statement = "Contains committed records.", form = "store" }
ael.Config(_store, "source") {
    title = "Restore source", statement = "Selects the recovery path."
    values = ["log", "snapshot"]
}
ael.Operation(_store, "start") { title = "Start", statement = "Open the store." }
ael.Operation(_store, "replay") { title = "Replay", statement = "Read committed entries." }
ael.Operation(_store, "stop") { title = "Stop", statement = "Leave the store offline." }
ael.Flow("replay") {
    mode = "recovery", title = "Replay", statement = "Rebuild through the last valid record."
    trigger = _store.operation("start")
    when = [ael.ConfigGate { config = _store.config("source"), any_of = ["log"] }]
    recovers = [_store.state("data")]
    steps = [ael.Step(_store.operation("replay")) {
        action = "Check each record."
        on_error = _store.operation("stop")
    }]
}
ael.Flow("restore") {
    mode = "recovery", title = "Restore", statement = "Return to the latest snapshot."
    trigger = "Cold start"
    when = [ael.ConfigGate { config = _store.config("source"), any_of = ["snapshot"] }]
    recovers = [_store.state("data")]
    steps = ["Load the last complete image."]
}
"#,
        ),
        &[],
    );
    let env = inspect(
        &mut engine,
        &["flow.replay", "flow.restore"],
        ContextOptions::default(),
    );
    let md = env.render_markdown();
    let flows = md.split_once("### Flows").unwrap().1;
    let (replay, restore) = flows.split_once("`flow.restore`").unwrap();
    assert_md(
        replay,
        &[
            "Rebuild through the last valid record.",
            "`operation.store::start`",
            "config.store::source in [log]",
            "`state.store::data`",
            "`operation.store::replay` — Check each record.",
            "`on_error`",
            "`operation.store::stop`",
        ],
        &["Cold start", "source in [snapshot]"],
    );
    assert_md(
        restore,
        &[
            "Return to the latest snapshot.",
            "Cold start",
            "config.store::source in [snapshot]",
            "`state.store::data`",
            "Load the last complete image.",
        ],
        &["`on_error`", "source in [log]"],
    );
}

#[test]
fn inspect_does_not_make_callee_conditions_prerequisites_of_the_caller() {
    let (_repo, mut engine) = engine_with(
        &kcl_arch(
            r#"
ael.Component("store") { title = "Store", statement = "Stores records." }
_store = ref.component("store")
ael.Config(_store, "source") {
    title = "Source", statement = "Selects the recovery path."
    values = ["log", "snapshot"]
}
ael.Operation(_store, "start") {
    title = "Start", statement = "Open the store."
    calls = [_store.operation("select")]
}
ael.Operation(_store, "select") {
    title = "Select", statement = "Use the configured source."
    calls = [_store.operation("replay"), _store.operation("restore")]
}
ael.Operation(_store, "replay") {
    title = "Replay", statement = "Read the journal."
    when = [ael.ConfigGate { config = _store.config("source"), any_of = ["log"] }]
}
ael.Operation(_store, "restore") {
    title = "Restore", statement = "Read a snapshot."
    when = [ael.ConfigGate { config = _store.config("source"), any_of = ["snapshot"] }]
}
"#,
        ),
        &[],
    );
    let outer = inspect(
        &mut engine,
        &["operation.store::start"],
        ContextOptions::default(),
    );
    let start = key(EntityKind::Operation, "store::start");
    assert!(outer.config_gates.iter().all(|entry| entry.entity != start));
    let footprint = outer
        .operation_footprints
        .iter()
        .find(|f| f.operation == start)
        .unwrap();
    assert_eq!(footprint.config_gates.len(), 2);
    let summary = outer.render_markdown();
    assert_md(
        &summary,
        &["source in [log]", "source in [snapshot]"],
        &["`when`", " && "],
    );

    let inner = inspect(
        &mut engine,
        &["operation.store::select"],
        ContextOptions::default(),
    );
    let md = inner.render_markdown();
    assert_eq!(inner.config_gates.len(), 2);
    assert_eq!(md.matches("`when`").count(), 2, "{md}");
    for value in ["log", "snapshot"] {
        assert_eq!(
            md.matches(&format!("source in [{value}]")).count(),
            1,
            "{md}"
        );
    }
}

#[test]
fn inspect_keeps_exceptions_and_evidence_on_the_claim_they_qualify() {
    let (_repo, mut engine) = engine_with(
        &kcl_arch(
            r#"
ael.Component("service") { title = "Service", statement = "Imports batches." }
ael.Assumption("barriers") {
    title = "Storage barriers", statement = "The device honors sync requests."
    status = "challenged"
    if_broken = "Power loss may erase a confirmed batch."
}
ael.Invariant("durability") {
    title = "Durability", category = "consistency", statement = "Confirmation follows sync."
    description = "Applies only to completed imports."
    assumes = [ref.assumption("barriers")]
    scope = [ref.component("service")]
}
ael.Operation(ref.component("service"), "import") {
    title = "Import", statement = "Accept a batch."
    description = "An empty batch returns without confirmation."
    preserves = [ref.invariant("durability")]
    effects = { forbids = ["unsafe"] }
}
"#,
        ),
        &[],
    );
    let env = inspect(
        &mut engine,
        &["operation.service::import"],
        ContextOptions::default(),
    );
    let md = env.render_markdown();
    assert_md(
        &md,
        &[
            "Applies only to completed imports.",
            "`assumes`: `assumption.barriers`",
            "challenged",
            "Power loss may erase a confirmed batch.",
            "An empty batch returns without confirmation.",
            "`preserves`: `invariant.durability`",
        ],
        &[],
    );
    assert_eq!(md.matches("[unsafe]").count(), 1, "{md}");
}

#[test]
fn inspect_shows_the_qualifications_of_the_requested_entity() {
    let (_repo, mut engine) = engine_with(
        &kcl(r#"
ael.Component("store") {
    title = "Store", statement = "Serves balances."
    description = "Offline copies serve the most recent snapshot."
}
ael.Config(ref.component("store"), "mode") {
    title = "Mode", statement = "Selects the balance source."
    description = "Online reads use the journal.\nOffline reads exclude pending batches."
}
ael.State(ref.component("store"), "cache") {
    title = "Balances", statement = "Caches account balances.", form = "cache"
    consistency = "Readers share the same snapshot."
    invalidation = "Discard all entries on reconnect."
    description = "Empty accounts have no cache entry."
}
ael.Requirement("available") {
    title = "Availability", statement = "Reads remain available offline."
    description = "Only accounts present at the previous sync are readable."
}
ael.Requirement("fresh") {
    title = "Freshness", statement = "Reads reflect all committed entries."
}
ael.Tradeoff("staleness") {
    title = "Freshness", statement = "Offline reads can return stale balances."
    description = "A new snapshot ends the stale period."
    rationale = "Clients can still show the last known balance."
    sides = [
        ael.TradeoffSide { item = ref.requirement("available"), direction = "improves", explanation = "No connection needed." }
        ael.TradeoffSide { item = ref.requirement("fresh"), direction = "degrades", explanation = "Later entries can be missing." }
    ]
}
"#),
        &[],
    );
    for budget in [TokenBudget::default(), TokenBudget::Unlimited] {
        let env = inspect(
            &mut engine,
            &[
                "component.store",
                "config.store::mode",
                "state.store::cache",
                "requirement.available",
                "tradeoff.staleness",
            ],
            ContextOptions {
                budget,
                snippets: None,
            },
        );
        let md = env.render_markdown();
        for fact in [
            "Only accounts present at the previous sync are readable.",
            "Offline reads exclude pending batches.",
            "Empty accounts have no cache entry.",
            "Readers share the same snapshot.",
            "Discard all entries on reconnect.",
            "Offline copies serve the most recent snapshot.",
            "A new snapshot ends the stale period.",
        ] {
            assert_eq!(md.matches(fact).count(), 1, "{fact}\n{md}");
        }
    }
}

#[test]
fn inspect_pairs_each_verifier_purpose_with_its_claim() {
    let (_repo, mut engine) = engine_with(
        &kcl(r#"
ael.Requirement("reject") { title = "Reject", statement = "Reject unbalanced batches." }
ael.Requirement("atomic") { title = "Atomic", statement = "A rejected batch leaves no entries." }
impl.Bind(ref.requirement("reject")) {
    verified_by = [
        impl.file("tests/batch.tcl", purpose = "Checks the response code.")
        impl.file("tests/batch.tcl", purpose = "Checks the reported imbalance.")
        impl.symbol("reject_invalid", file = "tests/import.rs", purpose = "Checks the error type.")
    ]
}
impl.Bind(ref.requirement("atomic")) {
    verified_by = [impl.file("tests/batch.tcl", purpose = "Reads the journal after rejection.")]
}
"#),
        &[
            ("tests/batch.tcl", "test reject {}"),
            ("tests/import.rs", "#[test]\nfn reject_invalid() {}\n"),
        ],
    );
    for budget in [TokenBudget::default(), TokenBudget::Unlimited] {
        let env = inspect(
            &mut engine,
            &["requirement.reject", "requirement.atomic"],
            ContextOptions {
                budget,
                snippets: None,
            },
        );
        let md = env.render_markdown();
        assert_eq!(md.matches("tests/batch.tcl").count(), 1, "{md}");
        assert_eq!(
            md.matches("tests/import.rs#reject_invalid").count(),
            1,
            "{md}"
        );
        let verifier = md
            .lines()
            .find(|line| line.contains("#reject_invalid"))
            .unwrap();
        assert_eq!(verifier.matches("tests/import.rs:2-2").count(), 1, "{md}");
        for (claim, purpose) in [
            ("requirement.reject", "Checks the response code."),
            ("requirement.reject", "Checks the reported imbalance."),
            ("requirement.reject", "Checks the error type."),
            ("requirement.atomic", "Reads the journal after rejection."),
        ] {
            let rows = md
                .lines()
                .filter(|line| line.contains(purpose))
                .collect::<Vec<_>>();
            assert_eq!(rows.len(), 1, "{md}");
            assert_eq!(rows[0].split('`').nth(1), Some(claim), "{md}");
        }
        assert_md(
            &md,
            &[
                "Reject unbalanced batches.",
                "A rejected batch leaves no entries.",
                "tests/import.rs:2-2",
            ],
            &[],
        );
    }
}

#[test]
fn inspect_groups_code_purposes_separately_from_test_purposes_before_and_after_lock() {
    let (_repo, mut engine) = engine_with(
        &kcl(r#"
ael.Component("store") { title = "Store", statement = "Keeps accepted batches." }
impl.Bind(ref.component("store")) {
    owns = [impl.glob("src/**")]
    code = [
        impl.symbol("submit", file = "src/store.rs", purpose = "Validates the batch.")
        impl.symbol("submit", file = "src/store.rs", purpose = "Chooses the storage path.")
        impl.label("boundary", purpose = "Checks the limit.")
    ]
    verified_by = [impl.label("boundary", purpose = "Asserts the batch fits.")]
}
"#),
        &[(
            "src/store.rs",
            "pub fn submit() {\n    // @ael-label boundary\n}\n",
        )],
    );
    for locked in [false, true] {
        if locked {
            engine.lock().unwrap();
        }
        let env = inspect(&mut engine, &["component.store"], ContextOptions::default());
        let md = env.render_markdown();
        let (evidence, code) = md.split_once("## Anchors & behavior").unwrap();
        assert_eq!(code.matches("src/store.rs#submit").count(), 1, "{md}");
        assert_eq!(code.matches("@ael-label boundary").count(), 1, "{md}");
        for marker in ["#submit", "@ael-label boundary"] {
            let row = code.lines().find(|line| line.contains(marker)).unwrap();
            assert_eq!(row.matches("src/store.rs").count(), 1, "{row}");
            if marker == "#submit" {
                assert!(row.contains("1-3"), "{row}");
            }
        }
        assert_md(
            code,
            &[
                "Validates the batch.",
                "Chooses the storage path.",
                "Checks the limit.",
            ],
            &["Asserts the batch fits."],
        );
        assert_md(
            evidence,
            &["Asserts the batch fits."],
            &["Checks the limit."],
        );
        assert_eq!(code.contains("[LOCKED: signature]"), locked, "{md}");
    }
}

#[test]
fn inspect_preserves_claims_and_locations_under_pressure_from_long_purposes() {
    let code = "Chooses the storage path. ".repeat(120);
    let evidence = "Reads back the submitted batch. ".repeat(50);
    let spec = kcl(&format!(
        r#"
ael.Requirement("readback") {{ title = "Readback", statement = "Committed batches are visible." }}
ael.Component("store") {{
    title = "Store", statement = "Keeps accepted batches."
    satisfies = [ref.requirement("readback")]
}}
impl.Bind(ref.component("store")) {{
    code = [impl.symbol("submit", file = "src/store.rs", purpose = "{code}")]
}}
impl.Bind(ref.requirement("readback")) {{
    verified_by = [impl.file("tests/submit.tcl", purpose = "{evidence}")]
}}
"#
    ));
    let (_repo, mut engine) = engine_with(
        &spec,
        &[
            ("src/store.rs", "pub fn submit() {}\n"),
            ("tests/submit.tcl", "test readback {}"),
        ],
    );
    for (limit, hidden) in [
        (0, &[][..]),
        (900, &["code purposes"][..]),
        (300, &["code purposes", "verifier purposes"][..]),
    ] {
        let env = inspect(
            &mut engine,
            &["component.store", "requirement.readback"],
            ContextOptions {
                budget: TokenBudget::from_max(limit),
                snippets: None,
            },
        );
        let md = env.render_markdown();
        assert!(!env.hard_clamped, "{md}");
        assert_md(
            &md,
            &[
                "Committed batches are visible.",
                "src/store.rs#submit",
                "tests/submit.tcl",
            ],
            &[],
        );
        for (kind, text) in [("code purposes", &code), ("verifier purposes", &evidence)] {
            let omitted = hidden.contains(&kind);
            assert_eq!(md.contains(text.trim()), !omitted, "{md}");
            assert_eq!(
                env.omitted.iter().any(|o| o.kind == kind && o.count == 1),
                omitted,
                "{md}"
            );
        }
        assert_eq!(md.contains("--max-tokens 0"), !hidden.is_empty(), "{md}");
    }
}

#[test]
fn context_projects_bounds_and_sheds_dangling_bindings() {
    let repo = TestRepo::non_git();
    let mut entities = vec![
        entity(json!({"kind": "component", "id": "root", "statement": "Root component."})),
        entity(
            json!({"kind": "measure", "id": "latency_p99", "unit": "ms", "statement": "Tail read latency."}),
        ),
        entity(json!({
            "kind": "requirement",
            "id": "fast_reads",
            "statement": "Reads complete within 50ms at p99.",
            "bounds": [{"measure": {"kind": "measure", "id": "latency_p99"}, "op": "<=", "limit": 50.0}]
        })),
        entity(json!({
            "kind": "component",
            "id": "api",
            "statement": "RPC gateway.",
            "implements": [{"kind": "interface", "id": "wire_proto"}]
        })),
        entity(json!({
            "kind": "interface",
            "id": "wire_proto",
            "mechanism": "wire",
            "statement": "Client-server binary RPC protocol."
        })),
    ];
    let mut impl_bindings = vec![
        impl_bind(EntityKind::Component, "root", &["src/root.rs"], &[]),
        ImplBinding {
            code: vec![CodeRef::File(FileRef::new("proto/rpc.proto"))],
            ..empty_bind(EntityKind::Interface, "wire_proto")
        },
    ];
    let mut security_bindings = vec![security_bind(
        key(EntityKind::Component, "root"),
        Privilege::Privileged,
    )];
    let measured = |metric: &str, bench: String| ImplBinding {
        verified_by: vec![VerifierRef::File(FileRef::new(bench))],
        ..empty_bind(EntityKind::Measure, metric)
    };

    for i in 0..12 {
        let metric = format!("metric_{i:02}");
        let peer = format!("peer_{i:02}");
        entities.extend([
            entity(json!({
                "kind": "measure",
                "id": metric,
                "unit": "ms",
                "scope": [{"kind": "component", "id": "root"}],
                "statement": format!("Performance measure #{i} consuming token budget.")
            })),
            entity(json!({
                "kind": "requirement",
                "id": format!("req_{i:02}"),
                "statement": format!("SLO requirement #{i}."),
                "bounds": [{
                    "measure": {"kind": "measure", "id": metric},
                    "op": "<=",
                    "limit": 100.0
                }]
            })),
            entity(json!({
                "kind": "component",
                "id": peer,
                "statement": format!("Peer component #{i} forcing shedding."),
                "uses": [{"kind": "component", "id": "root"}]
            })),
        ]);
        impl_bindings.push(measured(&metric, format!("benches/m_{i:02}.rs")));
        impl_bindings.push(bind_owns(&peer, &[&format!("src/{peer}.rs")]));
        security_bindings.push(security_bind(
            key(EntityKind::Component, &peer),
            Privilege::Untrusted,
        ));
    }

    let graph = Graph::build_with_overlays(
        entities,
        impl_bindings,
        security_bindings,
        BTreeSet::new(),
        Vec::new(),
    );
    let index = SymbolIndex::default();
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);

    // A targeted Requirement keeps its bounds; a targeted Interface keeps its file anchor.
    let req = ctx(&bound, "requirement.fast_reads");
    let bounds = &req.entity_bounds[&key(EntityKind::Requirement, "fast_reads")];
    assert_eq!(bounds.len(), 1);
    assert_eq!(
        bounds[0].bound.measure,
        key(EntityKind::Measure, "latency_p99")
    );
    let iface = ctx(&bound, "interface.wire_proto");
    let iface_key = key(EntityKind::Interface, "wire_proto");
    assert!(present(&iface).contains(&iface_key));
    assert!(present(&iface).contains(&key(EntityKind::Component, "api")));
    assert_eq!(
        iface.impl_bindings[&iface_key].code,
        [CodeRef::File(FileRef::new("proto/rpc.proto"))]
    );

    // Shedding never leaves bindings or bounds pointing at entities it dropped.
    let env = ctx_with(
        &bound,
        "component.root",
        ContextOptions {
            snippets: None,
            budget: TokenBudget::from_max(220),
        },
    );
    assert!(env.truncated);
    let kept = present(&env);
    assert!(kept.len() < 25, "expected shedding, kept {}", kept.len());
    let mut dangling: Vec<&EntityKey> = Vec::new();
    dangling.extend(env.impl_bindings.keys().filter(|k| !kept.contains(*k)));
    dangling.extend(env.security_bindings.keys().filter(|k| !kept.contains(*k)));
    dangling.extend(env.measure_bounds.keys().filter(|k| !kept.contains(*k)));
    assert!(
        dangling.is_empty(),
        "dangling entries for shed entities: {dangling:?}"
    );
}

#[test]
fn snippet_byte_truncation_matches_end_line_and_respects_tiny_budget() {
    let repo = TestRepo::non_git();
    repo.write(
        "src/lib.rs",
        "pub fn demo() {\n    let alpha = 1;\n    let beta = 2;\n    let gamma = 3;\n    let delta = 4;\n}\n",
    );
    let index = SymbolIndex::build(repo.root(), &[]);
    let graph = build_graph(
        vec![
            entity(json!({"kind": "component", "id": "core", "statement": "Core component."})),
            entity(json!({
                "kind": "operation",
                "id": "core::demo",
                "component": {"kind": "component", "id": "core"},
                "statement": "Demo op."
            })),
        ],
        vec![
            impl_bind(EntityKind::Component, "core", &["src/lib.rs"], &[]),
            impl_bind(
                EntityKind::Operation,
                "core::demo",
                &[],
                &["src/lib.rs#demo"],
            ),
        ],
    );
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);

    // Byte truncation keeps `end_line` on the last line actually present in `body`, including
    // when the budget is smaller than the truncation marker itself.
    for max_total_bytes in [55_usize, 10] {
        let env = ctx_with(
            &bound,
            "operation.core::demo",
            ContextOptions {
                snippets: Some(SnippetOptions {
                    max_lines: 40,
                    max_total_bytes,
                }),
                budget: TokenBudget::Unlimited,
            },
        );
        assert_eq!(env.snippets.len(), 1, "{max_total_bytes}");
        let snip = &env.snippets[0];
        assert!(snip.truncated, "{max_total_bytes}");
        assert!(snip.body.len() <= max_total_bytes, "{snip:?}");
        let body_lines = snip
            .body
            .lines()
            .filter(|l| !l.starts_with("// ... truncated"));
        assert_eq!(
            snip.end_line,
            snip.start_line + body_lines.count() - 1,
            "{snip:?}"
        );
    }
}

#[test]
fn context_renders_security_bindings_and_state_phases() {
    let (_repo, mut engine) = engine_with_packs(
        &kcl(r#"import packs.security as security

ael.Component("vault") {
    title = "Fixture", statement = "Secret storage boundary."
    implements = [ref.interface("vault_api")]
}

ael.Interface("vault_api") {
    mechanism = "wire"
    title = "Fixture", statement = "Authenticated RPC endpoint."
}

ael.State(ref.component("vault"), "keys") {
    form = "store"
    phases = ["active", "rotating", "revoked"]
    title = "Fixture", statement = "Keyring records."
}

ael.Invariant("no_raw_key_leak") {
    category = "security"
    title = "Fixture", statement = "Raw key bytes must never cross unencrypted boundaries."
    scope = [ref.component("vault")]
}

ael.Operation(ref.component("vault"), "unseal") {
    title = "Fixture", statement = "Validate caller token and unseal key."
}

security.Bind(ref.component("vault")) { privilege = "privileged" }
security.Bind(ref.interface("vault_api")) { integrity = "untrusted", confidentiality = "internal" }
security.Bind(ref.component("vault").state("keys")) { integrity = "trusted", confidentiality = "secret" }
security.Bind(ref.component("vault").operation("unseal")) { sanitizes = [ref.invariant("no_raw_key_leak")] }
"#),
        &[],
        &["security"],
    );
    let opts = ContextOptions {
        snippets: None,
        budget: TokenBudget::Unlimited,
    };
    let env = inspect(&mut engine, &["component.vault"], opts);
    let binding = |kind, id| &env.security_bindings[&key(kind, id)];
    assert_eq!(
        binding(EntityKind::Component, "vault").privilege,
        Some(Privilege::Privileged)
    );
    let api = binding(EntityKind::Interface, "vault_api");
    assert_eq!(
        (api.integrity, api.confidentiality),
        (
            Some(DataIntegrity::Untrusted),
            Some(Confidentiality::Internal)
        )
    );
    let keys = binding(EntityKind::State, "vault::keys");
    assert_eq!(
        (keys.integrity, keys.confidentiality),
        (Some(DataIntegrity::Trusted), Some(Confidentiality::Secret))
    );
    assert_eq!(
        binding(EntityKind::Operation, "vault::unseal").sanitizes,
        [InvariantRef::new("no_raw_key_leak").unwrap()]
    );
    let state = env
        .entities
        .iter()
        .find(|e| e.key == key(EntityKind::State, "vault::keys"))
        .and_then(ael_model::Entity::as_state)
        .expect("state entity");
    assert_eq!(state.phases, ["active", "rotating", "revoked"]);
    let md = env.render_markdown();
    assert_md(&md, &["`phases`: [active, rotating, revoked]"], &[]);
}

#[test]
fn context_test_file_checks_reverse_lookup_locked_badges_and_config_description() {
    let (mut repo, mut engine) = engine_with(
        &kcl(r#"
ael.Component("ledger") {
    title = "Fixture", statement = "Double-entry ledger."
}

ael.Invariant("wal_before_balance") {
    category  = "safety"
    title = "Fixture", statement = "WAL record must flush before balance update."
    scope     = [ref.component("ledger")]
}

ael.Operation(ref.component("ledger"), "transfer") {
    title = "Fixture", statement = "Transfer funds between accounts."
    preserves = [ref.invariant("wal_before_balance")]
}

ael.Config(ref.component("ledger"), "fsync_mode") {
    title = "Fixture", statement = "Controls WAL durability fsync behavior."
    description = "Sync every commit to durable disk.\nSecond line omitted from 1-line summary."
}

impl.Bind(ref.component("ledger").operation("transfer")) {
    code = [impl.symbol("Ledger::transfer")]
}

impl.Bind(ref.invariant("wal_before_balance")) {
    verified_by = [
        impl.symbol("test_wal_before_balance"),
        impl.label("wal_barrier"),
        impl.file("proofs/wal.tla"),
    ]
}
"#),
        &[
            (
                "src/ledger/mod.rs",
                concat!(
                    "pub struct Ledger;\n\nimpl Ledger {\n",
                    "    pub fn transfer(&self, amount: u64) -> u64 {\n",
                    "        // @ael-label wal_barrier\n",
                    "        if amount == 0 {\n            return 0;\n        }\n        amount\n",
                    "    }\n}\n",
                ),
            ),
            (
                "tests/ledger_tests.rs",
                "#[test]\nfn test_wal_before_balance() {\n    assert_eq!(1, 1);\n}\n",
            ),
            ("proofs/wal.tla", "---- MODULE wal ----\n====\n"),
        ],
    );
    repo.commit("baseline");
    engine.lock().expect("lockfile generation");

    // The invariant's context marks the locked check, label and code anchors.
    let inv_key = key(EntityKind::Invariant, "wal_before_balance");
    let test_env = engine
        .context(&[inv_key.to_string()], &ContextOptions::default())
        .unwrap();
    for (kind, file) in [
        (AnchorLockKind::Verifier, "tests/ledger_tests.rs"),
        (AnchorLockKind::Label, "src/ledger/mod.rs"),
    ] {
        assert!(
            test_env
                .resolved_anchors
                .iter()
                .any(|a| a.entity == inv_key && a.locked == Some(kind) && a.file == file),
            "missing {kind:?} anchor at {file}: {:?}",
            test_env.resolved_anchors
        );
    }
    assert_md(
        &test_env.render_markdown(),
        &[
            "[LOCKED: verifier]",
            "[LOCKED: label]",
            "[LOCKED: signature]",
        ],
        &[],
    );

    // The verifier reverse lookup on the test file also surfaces the invariant.
    let index = engine.cached_index().unwrap();
    let graph = &engine.cached_workspace().unwrap().graph;
    assert!(
        BoundWorkspace::new(repo.root(), graph, index)
            .entities_for_verifier_path("tests/ledger_tests.rs", index)
            .iter()
            .any(|e| e.key == inv_key)
    );

    // Component context truncates a multi-line Config `description` to one line.
    let cmp_env = engine
        .context(&["component.ledger".to_owned()], &ContextOptions::default())
        .unwrap();
    assert_md(
        &cmp_env.render_markdown(),
        &["`description`: Sync every commit to durable disk."],
        &["Second line omitted from 1-line summary."],
    );
}

#[test]
fn inspect_scopes_snippets_caps_related_anchors_and_enforced_effects() {
    let (_repo, mut engine) = engine_with(
        &kcl(r#"import ext.ops

ael.Component("core") {
    title = "Fixture", statement = "Core engine."
    preserves = [ref.invariant("no_blocking")]
}
ops.GuardedOp(ref.component("core"), "hot_path") {
    title = "Fixture", statement = "Hot request path."
    sla_tier = "tier0"
    effects = { forbids = ["blocking"] }
}
ael.Invariant("no_blocking") {
    category = "safety"
    title = "Fixture", statement = "Hot path must never block."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**")]
    code = [impl.symbol("h${i}", file = "src/other.rs") for i in range(1, 8)]
}
impl.Bind(ref.component("core").operation("hot_path")) {
    code = [impl.symbol("hot_fn", file = "src/hot.rs")]
}
impl.Bind(ref.invariant("no_blocking")) {
    verified_by = [impl.symbol("test_no_blocking")]
}

ael.Flow("hot_loop") {
    mode = "loop"
    title = "Fixture", statement = "Latency-critical loop whose long explanation is shed under a tight budget without dropping its forbidden effect."
    steps = [ref.component("core").operation("hot_path")]
    effects = ael.EffectSpec { forbids = ["io"] }
}
"#),
        &[
            (
                ".ael/ext/ops.k",
                &kcl_core(
                    "schema GuardedOp[_owner: ael.ComponentRef, _id: str](ael.Operation):\n    id = \"${_owner.id}::${_id}\"\n    component = _owner\n    sla_tier: str\n",
                ),
            ),
            ("src/hot.rs", "pub fn hot_fn() -> u32 { 7 }\n"),
            ("src/plain.rs", "pub fn plain_helper() -> u32 { 1 }\n"),
            (
                "src/other.rs",
                "pub fn h1() {}\npub fn h2() {}\npub fn h3() {}\npub fn h4() {}\npub fn h5() {}\npub fn h6() {}\npub fn h7() {}\n",
            ),
            ("tests/hot_test.rs", "#[test]\nfn test_no_blocking() {}\n"),
        ],
    );
    engine.lock().unwrap();

    // `--snippets` renders ONLY the operation's own anchor, caps related anchors at 5, and
    // records the remainder in the `omitted` ledger.
    let opts = ContextOptions {
        snippets: Some(SnippetOptions::default()),
        budget: TokenBudget::DEFAULT,
    };
    let env = inspect(&mut engine, &["operation.core::hot_path"], opts);
    assert_eq!(env.snippets.len(), 1);
    assert_eq!(env.snippets[0].file, "src/hot.rs");
    assert!(env.snippets[0].body.contains("pub fn hot_fn"));
    assert!(
        env.omitted
            .iter()
            .any(|o| o.kind == "related anchors" && o.count == 3),
        "expected 3 omitted related anchors: {:?}",
        env.omitted
    );
    assert_eq!(env.render_markdown().matches("--max-tokens 0").count(), 1);
    assert_md(
        &env.render_markdown(),
        &[
            "## Must not violate",
            "## Anchors & behavior",
            "forbids effects: [blocking]",
            "`sla_tier`: tier0",
        ],
        &[],
    );

    // `--max-tokens 0` disables the related anchor cap cleanly.
    let opts = ContextOptions {
        snippets: None,
        budget: TokenBudget::Unlimited,
    };
    let unlimited = inspect(&mut engine, &["operation.core::hot_path"], opts);
    assert!(unlimited.omitted.is_empty(), "{:?}", unlimited.omitted);

    // An enforced `Flow.effects.forbids` survives budget shedding.
    let opts = ContextOptions {
        snippets: None,
        budget: TokenBudget::from_max(250),
    };
    let tight = inspect(&mut engine, &["flow.hot_loop"], opts);
    assert!(present(&tight).contains(&key(EntityKind::Flow, "hot_loop")));
    let md = tight.render_markdown();
    assert_md(&md, &["`flow.hot_loop` forbids effects: [io]"], &[]);
}

#[test]
fn inspect_renders_inherited_forbids_and_ranks_root_checks_ahead_of_cap() {
    let peers: Vec<String> = (0..12).map(|i| format!("aaa_peer_test_{i:02}")).collect();
    let extra_tests: String = peers
        .iter()
        .map(|p| format!("#[test]\nfn {p}() {{}}\n"))
        .collect();
    let extra_verifiers: String = peers
        .iter()
        .map(|p| format!("impl.symbol(\"tests::peer_tests::{p}\"), "))
        .collect();
    let (_repo, mut engine) = engine_with(
        &format!(
            r#"{KCL_IMPORTS}

ael.Component("net") {{ title = "Fixture", statement = "Network transport." }}
impl.Bind(ref.component("net")) {{ owns = [impl.glob("src/net/**")] }}

ael.Component("storage") {{
    title = "Fixture", statement = "Durable storage parent."
    forbids = [ael.Forbid(ref.component("net")) {{ reason = "Storage must stay offline." }}]
}}

ael.Component("writer") {{
    parent = ref.component("storage")
    title = "Fixture", statement = "WAL writer child component."
    preserves = [ref.invariant("wal_order")]
}}
ael.Operation(ref.component("writer"), "append") {{
    title = "Fixture", statement = "Appends WAL entries."
    preserves = [ref.invariant("wal_order")]
}}
impl.Bind(ref.component("writer").operation("append")) {{
    code = [impl.symbol("writer::append")]
    verified_by = [impl.symbol("tests::writer_tests::zzz_writer_append_durable")]
}}

ael.Invariant("wal_order") {{
    category = "safety"
    title = "Fixture", statement = "WAL appends precede visibility."
    scope = [ref.component("writer"), ref.component("net")]
}}
impl.Bind(ref.invariant("wal_order")) {{
    verified_by = [{extra_verifiers}]
}}
"#
        ),
        &[
            ("src/net/http.rs", "pub fn send() {}\n"),
            ("tests/peer_tests.rs", &extra_tests),
            (
                "tests/writer_tests.rs",
                "#[test]\nfn zzz_writer_append_durable() {}\n",
            ),
        ],
    );
    let env = inspect(
        &mut engine,
        &["component.writer", "operation.writer::append"],
        ContextOptions::default(),
    );

    // An ancestor-declared forbid is effective on the child.
    let inherited = &env.effective_forbids[&key(EntityKind::Component, "writer")];
    assert!(
        inherited.iter().any(|rule| {
            rule.target == key(EntityKind::Component, "net")
                && rule.declared_by.as_ref() == Some(&key(EntityKind::Component, "storage"))
                && rule.reason.as_deref() == Some("Storage must stay offline.")
        }),
        "{inherited:?}"
    );

    // The root operation's verifier outranks 12 alphabetically earlier peer verifiers.
    assert!(
        env.resolved_anchors
            .iter()
            .any(|anchor| anchor.file == "tests/writer_tests.rs"),
        "{:?}",
        env.resolved_anchors
    );
    assert!(!env.hard_clamped, "normal context must not hard-clamp");
}

#[test]
fn init_seeds_fixture_generated_and_extra_ignores_but_keeps_barrels_owned() {
    let repo = TestRepo::non_git();
    for (path, body) in [
        ("src/app.ts", "export function run() { return 1; }\n"),
        ("src/adapter/bun/index.ts", "export { run } from './run';\n"),
        ("src/adapter/types.ts", "export type R = string;\n"),
        (
            "src/adapter/ambient.d.ts",
            "declare const ambient: string;\n",
        ),
        ("src/adapter/fixtures/data.ts", "export const data = 1;\n"),
        ("fixtures/sample.ts", "export const x = 1;\n"),
        ("src/types.d.ts", "export type T = string;\n"),
        ("vite.config.ts", "export default {};\n"),
    ] {
        repo.write(path, body);
    }

    let report = init_workspace_with_auto_ignores(
        repo.root(),
        Some("demo"),
        &[],
        &["scratch/**".to_owned()],
    )
    .unwrap();
    assert!(!report.created_files.iter().any(|p| p.ends_with("system.k")));

    let ignores = ael_kcl::load_ignore_patterns(&repo.path(".ael")).unwrap();
    let filter = effective_ignore_filter(&ignores);
    for kept in [
        "src/app.ts",
        "src/adapter/bun/index.ts",
        "src/adapter/types.ts",
    ] {
        assert!(!filter.is_ignored(kept), "{kept} in {ignores:?}");
    }
    for ignored in [
        "src/adapter/ambient.d.ts",
        "src/adapter/fixtures/data.ts",
        "src/types.d.ts",
        "fixtures/sample.ts",
        "vite.config.ts",
    ] {
        assert!(filter.is_ignored(ignored), "{ignored} in {ignores:?}");
    }

    // A second init refuses cleanly instead of overwriting the manifest.
    assert!(init_workspace_with_auto_ignores(repo.root(), Some("demo"), &[], &[]).is_err());
}

/// `ael history` resolves aliases to the renamed entity, surfaces governing decisions and
/// assumptions, and reads provenance from both ASCII and non-ASCII `.ael/` spec filenames.
#[rstest]
#[case::ascii_spec_file("system.k")]
#[case::utf8_spec_file("café.k")]
fn history_walks_aliases_decisions_assumptions_and_spec_filenames(#[case] spec_file: &str) {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(spec_file, &component_spec("old_store", "Initial store."));
    repo.commit("introduce old_store");
    repo.spec(
        spec_file,
        &kcl_arch(
            r#"
ael.Component("storage") {
    aliases = ["old_store"]
    title = "Fixture", statement = "Renamed durable storage."
    rationale = "Clarity across subsystems."
}

ael.Assumption("disk_sync") {
    title = "Fixture", statement = "fsync is durable."
    if_broken = "Committed writes could vanish."
}

ael.Decision("use_wal") {
    title = "Fixture", statement = "Append-only WAL."
    rationale = "Crash recovery in O(log)."
    rejected_alternatives = {"in_place": "Torn writes on crash."}
    governs = [ref.component("storage")]
    assumes = [ref.assumption("disk_sync")]
}
"#,
        ),
    );
    repo.commit("rename old_store to storage");

    let ws = ael_kcl::load_workspace(repo.root()).unwrap();
    let report =
        HistoryReport::build(repo.root(), &ws, "old_store", DEFAULT_HISTORY_COMMIT_LIMIT).unwrap();
    assert_eq!(report.entity, key(EntityKind::Component, "storage"));
    assert_eq!(report.headline.as_deref(), Some("Renamed durable storage."));
    assert_eq!(
        report.rationale.as_deref(),
        Some("Clarity across subsystems.")
    );
    assert_eq!(report.governing_decisions.len(), 1);
    assert_eq!(report.governing_decisions[0].statement, "Append-only WAL.");
    assert_eq!(report.assumptions.len(), 1);
    assert_eq!(report.assumptions[0].statement, "fsync is durable.");
    let events: BTreeSet<ProvenanceEvent> = report.git.commits().iter().map(|c| c.event).collect();
    assert_eq!(
        events,
        BTreeSet::from([ProvenanceEvent::Introduced, ProvenanceEvent::Renamed]),
        "both the rename and the introduction must be traced: {:?}",
        report.git
    );
    assert_md(&report.render_markdown(), &["fsync is durable."], &[]);

    // A Decision's own history surfaces its rejected alternatives.
    let decision = HistoryReport::build(
        repo.root(),
        &ws,
        "decision.use_wal",
        DEFAULT_HISTORY_COMMIT_LIMIT,
    )
    .unwrap();
    assert_eq!(
        decision
            .rejected_alternatives
            .get("in_place")
            .map(String::as_str),
        Some("Torn writes on crash.")
    );
    let decision_md = decision.render_markdown();
    assert_md(&decision_md, &["Rejected alternatives", "in_place"], &[]);

    // A non-Git directory degrades to `HistoryGitProvenance::Unavailable`.
    let non_git = TestRepo::non_git();
    let ng_report = HistoryReport::build(
        non_git.root(),
        &Workspace {
            graph: ws.graph,
            ..Workspace::default()
        },
        "component.storage",
        5,
    )
    .unwrap();
    assert!(matches!(
        ng_report.git,
        HistoryGitProvenance::Unavailable(_)
    ));
}

#[test]
fn history_orders_commits_by_utc_time_and_skips_per_file_treesame_merges() {
    // 1. A `+02:00` commit whose local wall clock sorts later still precedes the newer `+00:00`
    //    commit, an unchanged-declaration commit is dropped, and display timezones are preserved.
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("a_svc.k", &component_spec("svc", "Initial service."))
        .spec(
            "z_obsolete.k",
            &component_spec("obsolete", "Temporary component."),
        );
    // 2026-01-01T12:00:00+02:00 = 10:00 UTC, lexicographically greater than "11:00:00+00:00".
    repo.commit_at("introduce svc", 1_767_261_600, 7_200);
    repo.spec("a_svc.k", &component_spec("svc", "Updated service."));
    repo.commit_at(
        "amend svc\n\nDetailed multi-line commit body for history test.",
        1_767_265_200,
        0,
    );
    repo.spec(
        "a_svc.k",
        &kcl_core(
            "ael.Component(\"svc\") {\n    title = \"Fixture\", statement = \"Updated service.\"\n}\n\nael.Component(\"neighbor\") {\n    title = \"Fixture\", statement = \"Unrelated sibling.\"\n}\n",
        ),
    )
    .remove(".ael/z_obsolete.k");
    repo.commit_at("add neighbor and delete obsolete", 1_767_267_000, 0);

    let ws = ael_kcl::load_workspace(repo.root()).unwrap();
    let report = HistoryReport::build(
        repo.root(),
        &ws,
        "component.svc",
        DEFAULT_HISTORY_COMMIT_LIMIT,
    )
    .unwrap();
    let commits = report.git.commits();
    let subjects: Vec<&str> = commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(
        subjects,
        ["amend svc", "introduce svc"],
        "the newer UTC commit (+00:00) must sort before the older one (+02:00): {subjects:?}"
    );
    assert!(
        commits[1].date.ends_with("+02:00"),
        "ISO display timezone must be preserved: {}",
        commits[1].date
    );
    // History prints the subject only by default and the body under `full`.
    let md = report.render_markdown();
    assert_md(&md, &[], &["Detailed multi-line commit body"]);
    let full = report.render_markdown_with_options(true);
    assert_md(&full, &["Detailed multi-line commit body"], &[]);

    // 2. A clean merge whose `.ael/b.k` matches the feature parent is per-file TREESAME.
    let mut merged = TestRepo::new();
    merged
        .with_kcl_mod("repo", &[])
        .spec("a.k", &component_spec("alpha", "Alpha v1."))
        .spec("b.k", &component_spec("beta", "Beta v1."));
    merged.commit("base commit");
    merged.git(&["checkout", "-b", "feature"]);
    merged.spec("b.k", &component_spec("beta", "Beta v2 on feature."));
    merged.commit("update beta on feature");
    merged.git(&["checkout", "main"]);
    merged.spec("a.k", &component_spec("alpha", "Alpha v2 on main."));
    merged.commit("update alpha on main");
    merged.git(&["merge", "--no-ff", "feature", "-m", "merge feature"]);

    let ws = ael_kcl::load_workspace(merged.root()).unwrap();
    let report = HistoryReport::build(
        merged.root(),
        &ws,
        "component.beta",
        DEFAULT_HISTORY_COMMIT_LIMIT,
    )
    .unwrap();
    let subjects: Vec<&str> = report
        .git
        .commits()
        .iter()
        .map(|c| c.subject.as_str())
        .collect();
    assert!(
        !subjects.contains(&"merge feature"),
        "a clean merge where .ael/b.k matches parent 2 is TREESAME: {subjects:?}"
    );
    assert!(subjects.contains(&"update beta on feature"), "{subjects:?}");
    assert!(subjects.contains(&"base commit"), "{subjects:?}");
    let base = report
        .git
        .commits()
        .iter()
        .find(|c| c.subject == "base commit")
        .expect("base commit");
    assert_eq!(base.files, [".ael/b.k"]);
}

#[test]
fn scan_report_scopes_sections_and_renders_anchor_recipes() {
    let repo = TestRepo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n")
        .write("crates/journal/Cargo.toml", "[package]\nname = \"journal\"\n")
        .write(
            "crates/journal/src/manager.rs",
            "pub struct Manager;\nimpl Manager { pub(crate) fn maintenance(&mut self) {} }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn journal_inline_test() {}\n}\n",
        )
        .write("crates/billing/Cargo.toml", "[package]\nname = \"billing\"\n")
        .write("crates/billing/src/invoice.rs", "pub fn create_invoice() {}\n")
        // Import graph: `src/base` <-> `src/core` is a cycle; the rest are neutral one-way edges.
        .write("src/api/main.ts", "import { base } from '../base/main';\n")
        .write(
            "src/base/main.ts",
            "import { core } from '../core/main';\nexport const base = 1;\n",
        )
        .write(
            "src/core/main.ts",
            "import { base } from '../base/main';\nexport const core = 1;\n",
        )
        .write("src/ui/main.ts", "import { core } from '../core/main';\n")
        // Rust files exposing the `--anchors` recipe surface.
        .write("src/rust.rs", "pub mod core;\n")
        .write(
            "src/rust/core.rs",
            "pub fn compute() -> i32 { 42 }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn inline_test() { assert_eq!(super::compute(), 42); }\n}\n",
        )
        .write(
            "tests/integration.rs",
            "use crate::rust::core::compute;\n#[test]\nfn external_test() { assert_eq!(compute(), 42); }\n",
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // A bare scan stays compact: no raw test dump and no reversed "candidate forbids" table.
    let bare = engine.scan().unwrap();
    assert!(bare.tests.is_none(), "default scan must omit test dump");
    assert_md(&bare.render_markdown(), &[], &["Candidate forbids"]);
    assert_eq!(bare.cycles.len(), 1);
    assert_eq!(bare.cycles[0].groups, ["src/base", "src/core"]);
    for (from, to) in [("src/api", "src/base"), ("src/ui", "src/core")] {
        assert!(
            bare.one_way_edges
                .items
                .iter()
                .any(|e| e.from == from && e.to == to),
            "missing neutral edge {from} -> {to}: {:?}",
            bare.one_way_edges.items
        );
    }

    // Paging emits the exact continuation command.
    let paged = engine
        .scan_report(&ScanOptions {
            section: Some("groups".to_owned()),
            offset: 0,
            limit: 2,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(paged.groups.items.len(), 2);
    assert!(paged.groups.total > 2);
    assert_eq!(
        paged.groups.next_command.as_deref(),
        Some("ael scan --section groups --offset 2 --limit 2")
    );

    // `--path` scopes every section, `--symbols --internal --tests` widen the inventory.
    let scoped = engine
        .scan_report(&ScanOptions {
            path: Some("crates/journal".to_owned()),
            symbols: true,
            internal: true,
            tests: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(scoped.group_by, "unit");
    let groups: Vec<&str> = scoped
        .groups
        .items
        .iter()
        .map(|g| g.group.as_str())
        .collect();
    assert_eq!(groups, ["crates/journal"]);
    let symbols = &scoped.symbols.as_ref().unwrap().items;
    assert!(
        symbols
            .iter()
            .any(|s| s.symbol.contains("Manager::maintenance") && s.internal),
        "{symbols:?}"
    );
    assert!(
        !symbols.iter().any(|s| s.file.starts_with("crates/billing")),
        "path filter must exclude crates/billing: {symbols:?}"
    );
    let tests = scoped.tests.as_ref().unwrap();
    assert!(
        tests.items.iter().any(|t| t
            .sample_symbols
            .iter()
            .any(|s| s.contains("journal_inline_test"))),
        "{:?}",
        tests.items
    );

    // Serde round-trip produces identical Markdown.
    let roundtripped: RepoScan =
        serde_json::from_str(&serde_json::to_string(&scoped).unwrap()).unwrap();
    assert_eq!(roundtripped.render_markdown(), scoped.render_markdown());

    // `--jsonl` streams normalized relational rows.
    let jsonl = engine
        .scan_jsonl(&ScanOptions {
            internal: true,
            ..Default::default()
        })
        .unwrap();
    let rows = jsonl_rows(&jsonl);
    for record_type in ["unit", "file", "symbol"] {
        assert!(
            rows.iter().any(|row| row["record_type"] == record_type),
            "missing {record_type} row: {jsonl}"
        );
    }

    // A grouped `use` on one line emits exactly one deduplicated import row, and `--git-window 0`
    // says Git history is disabled.
    repo.write("src/caller.rs", "use crate::util::{alpha, beta};\n")
        .write("src/util.rs", "pub fn alpha() {}\npub fn beta() {}\n");
    let jsonl = engine
        .scan_jsonl(&ScanOptions {
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    let imports = jsonl_rows(&jsonl)
        .iter()
        .filter(|row| {
            row["record_type"] == "import"
                && row["from"] == "src/caller.rs"
                && row["to"] == "src/util.rs"
        })
        .count();
    assert_eq!(imports, 1, "{jsonl}");
    let disabled = engine
        .scan_report(&ScanOptions {
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    assert!(disabled.git.disabled, "git window 0 must disable Git");
    assert_md(&disabled.render_markdown(), &["**Git:** disabled"], &[]);

    // The `--anchors` recipe names the inline tests, the importing test file, and never the
    // source file itself as a whole-file verifier.
    let anchors = engine
        .scan_anchors("src/rust/core.rs", None, false, 0)
        .unwrap();
    assert_md(
        &anchors,
        &[
            "# inline test symbols:",
            "inline_test",
            "# importing tests:",
            "impl.file(\"tests/integration.rs\")",
        ],
        &["impl.file(\"src/rust/core.rs\")"],
    );
    // A production file with inline `#[cfg(test)]` that imports it must NEVER be suggested.
    repo.write(
        "src/caller_prod.rs",
        "use crate::rust::core::compute;\npub fn call() -> i32 { compute() }\n#[cfg(test)]\nmod tests { #[test] fn caller_test() {} }\n",
    );
    let anchors = engine
        .scan_anchors("src/rust/core.rs", None, false, 0)
        .unwrap();
    assert_md(&anchors, &[], &["src/caller_prod.rs"]);

    // A broken `.ael/` must NOT fail `scan` — owners fall back cleanly to empty.
    repo.spec("system.k", "not valid kcl {{{");
    let broken = engine
        .scan()
        .expect("scan must succeed even with broken .ael/");
    assert!(broken.groups.items.iter().all(|g| g.owners.is_empty()));
}

#[test]
fn scan_makes_each_nested_go_module_and_named_python_project_a_build_unit() {
    let repo = TestRepo::new();
    repo.write("go.mod", "module example.com/root\n\ngo 1.22\n")
        .write("cmd/main.go", "package main\n\nfunc main() {}\n")
        .write(
            "server/go.mod",
            "module example.com/root/server\n\ngo 1.22\n",
        )
        .write("server/api/api.go", "package api\n\nfunc Serve() {}\n")
        .write("server/store/store.go", "package store\n\nfunc Open() {}\n")
        .write("examples/demo/go.mod", "module example.com/demo\n")
        .write("examples/demo/main.go", "package main\n\nfunc main() {}\n")
        .write(
            "libs/core/pyproject.toml",
            "[project]\nname = \"acme-core\"\n",
        )
        .write(
            "libs/core/acme_core/models.py",
            "def load():\n    return 1\n",
        )
        .write(
            "libs/tools/pyproject.toml",
            "[tool.ruff]\nline-length = 100\n",
        )
        .write("libs/tools/run.py", "def run():\n    return 2\n");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scan = engine
        .scan_report(&ael_engine::ScanOptions::default())
        .unwrap();
    let units: Vec<(ael_engine::BuildUnitKind, &str, &str)> = scan
        .build_units
        .items
        .iter()
        .map(|unit| (unit.kind, unit.root.as_str(), unit.name.as_str()))
        .collect();
    assert_eq!(
        units,
        [
            (ael_engine::BuildUnitKind::Go, ".", "example.com/root"),
            (ael_engine::BuildUnitKind::Python, "libs/core", "acme-core"),
            (
                ael_engine::BuildUnitKind::Go,
                "server",
                "example.com/root/server"
            ),
        ],
        "a module under an ignored directory and a project without a name are not units"
    );
    assert_eq!(scan.group_by, "unit");
    let groups: Vec<(&str, usize)> = scan
        .groups
        .items
        .iter()
        .map(|row| (row.group.as_str(), row.files))
        .collect();
    assert_eq!(
        groups.iter().find(|(group, _)| *group == "server"),
        Some(&("server", 2)),
        "{groups:?}"
    );
    assert!(
        groups
            .iter()
            .all(|(group, _)| !group.starts_with("server/")),
        "{groups:?}"
    );

    let jsonl = engine
        .scan_jsonl(&ael_engine::ScanOptions::default())
        .unwrap();
    let unit_of = |path: &str| {
        jsonl
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .find(|row| row["record_type"] == "file" && row["file"] == path)
            .map(|row| row["unit"].clone())
    };
    assert_eq!(
        unit_of("server/store/store.go"),
        Some(json!("example.com/root/server"))
    );
    assert_eq!(
        unit_of("libs/core/acme_core/models.py"),
        Some(json!("acme-core"))
    );
    assert_eq!(unit_of("cmd/main.go"), Some(json!("example.com/root")));
}

#[test]
fn scan_counts_go_and_python_importers_per_package_level_name() {
    let repo = TestRepo::new();
    repo.write("go.mod", "module example.com/app\n")
        .write(
            "store/store.go",
            "package store\n\nfunc Get() {}\n\ntype Client struct{}\n\nfunc (c *Client) Get() {}\n\ntype Unused struct{}\n",
        )
        .write(
            "api/api.go",
            "package api\n\nimport \"example.com/app/store\"\n\nfunc Serve() { store.Get() }\n",
        )
        .write(
            "web/web.go",
            "package web\n\nimport \"example.com/app/store\"\n\nfunc Handle(c *store.Client) { store.Get() }\n",
        )
        .write(
            "py/conf.py",
            "class Config:\n    def load(self):\n        pass\n\ndef load():\n    pass\n",
        )
        .write("py/app.py", "from py.conf import Config\n\ndef run():\n    Config.load()\n");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scan = engine
        .scan_report(&ael_engine::ScanOptions {
            symbols: true,
            limit: 100,
            ..Default::default()
        })
        .unwrap();
    let rows: BTreeSet<(&str, usize, &str)> = scan
        .symbols
        .as_ref()
        .unwrap()
        .items
        .iter()
        .filter(|row| matches!(row.file.as_str(), "store/store.go" | "py/conf.py"))
        .map(|row| {
            (
                row.symbol.as_str(),
                row.importer_count,
                row.precision.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        BTreeSet::from([
            ("Get", 2, "symbol-level"),
            ("Client", 1, "symbol-level"),
            ("Client::Get", 0, "symbol-level"),
            ("Unused", 0, "symbol-level"),
            ("Config", 1, "symbol-level"),
            ("Config::load", 0, "symbol-level"),
            ("load", 0, "symbol-level"),
        ])
    );
}

#[test]
fn scan_leaves_generated_go_symbols_out_of_counts_and_lists_but_indexes_them() {
    let repo = TestRepo::new();
    repo.write("go.mod", "module example.com/app\n")
        .write(
            "api/rpc.pb.go",
            "// Copyright the authors.\n\n// Code generated by protoc-gen-go. DO NOT EDIT.\n// source: rpc.proto\n\npackage api\n\ntype KVServer interface{}\n\nfunc NewKV() {}\n",
        )
        .write(
            "api/serve.go",
            "package api\n\n// Code generated by nothing. DO NOT EDIT.\nfunc Serve() {}\n",
        );

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scan = engine
        .scan_report(&ael_engine::ScanOptions {
            symbols: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!((scan.public_type_count, scan.public_fn_count), (0, 1));
    let symbols: Vec<&str> = scan
        .symbols
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|row| row.symbol.as_str())
        .collect();
    assert_eq!(
        symbols,
        ["Serve"],
        "a header after the package clause does not mark a file generated"
    );
    let summary = scan.ignore_summary.as_deref().unwrap_or_default();
    assert!(summary.contains("1 generated file"), "{summary}");
    assert_eq!(scan.file_count, 2, "generated files stay in scope");

    let jsonl = engine
        .scan_jsonl(&ael_engine::ScanOptions::default())
        .unwrap();
    assert!(!jsonl.contains("\"symbol\":\"KVServer\""), "{jsonl}");

    let index = SymbolIndex::build(repo.root(), &[]);
    assert!(index.is_generated("api/rpc.pb.go"));
    assert!(
        index
            .file("api/rpc.pb.go")
            .iter()
            .any(|span| span.qualified == "KVServer" && span.is_public_declaration()),
        "generated declarations stay indexed for anchors"
    );
}
