use std::collections::BTreeSet;
use std::fmt::Write as _;

use ael_ast::SymbolIndex;
use ael_engine::context::ContextBuilder;
use ael_engine::{
    BoundWorkspace, ContextEnvelope, ContextOptions, DEFAULT_HISTORY_COMMIT_LIMIT,
    EditContractItem, HistoryGitProvenance, HistoryReport, ProvenanceEvent, RepoScan,
    SnippetOptions, TokenBudget, UnresolvedAnchor, effective_ignore_filter,
    init_workspace_with_auto_ignores,
};
use ael_model::{
    CodeRef, Confidentiality, DataIntegrity, Effect, EntityKey, EntityKind, FileRef,
    GlobRef, Graph, ImplBinding, InvariantRef, Privilege, Rule, SecurityBinding, Severity,
    VerifierRef, Workspace,
};
use ael_testkit::TestRepo;
use serde_json::json;

use crate::{empty_bind, entity, impl_bind};

fn build_context(
    bound: &BoundWorkspace<'_>,
    queries: &[String],
    options: &ContextOptions,
) -> ContextEnvelope {
    ContextBuilder::new(bound, *options).build(queries)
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
fn history_walks_decisions_assumptions_notes_and_git_alias_provenance() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).spec(
        "system.k",
        "import ael\n\nael.Component(\"old_store\") {\n    title = \"Fixture\", statement = \"Initial store.\"\n}\n",
    );
    repo.commit("introduce old_store");

    // Rename `old_store` -> `storage` with alias and governing decision + assumption.
    repo.spec(
        "system.k",
        r#"import ael
import ael.ref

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
    );
    repo.commit("rename old_store to storage");

    let ws = ael_kcl::load_workspace(repo.root()).unwrap();
    let report =
        HistoryReport::build(repo.root(), &ws, "old_store", DEFAULT_HISTORY_COMMIT_LIMIT).unwrap();
    assert_eq!(
        report.entity,
        EntityKey::new(EntityKind::Component, "storage")
    );
    assert_eq!(report.headline.as_deref(), Some("Renamed durable storage."));
    assert_eq!(
        report.rationale.as_deref(),
        Some("Clarity across subsystems.")
    );
    assert_eq!(report.governing_decisions.len(), 1);
    assert_eq!(report.governing_decisions[0].statement, "Append-only WAL.");
    assert_eq!(report.assumptions.len(), 1);
    assert_eq!(
        report.git.commits().len(),
        2,
        "expected both rename and introduction commits across alias, got {:?}",
        report.git
    );
    assert!(
        report
            .git
            .commits()
            .iter()
            .any(|c| c.event == ProvenanceEvent::Renamed)
    );
    assert!(
        report
            .git
            .commits()
            .iter()
            .any(|c| c.event == ProvenanceEvent::Introduced)
    );

    let md = report.render_markdown();
    for needle in [
        "Renamed durable storage.",
        "Clarity across subsystems.",
        "Append-only WAL.",
        "Crash recovery in O(log).",
        "fsync is durable.",
    ] {
        assert!(md.contains(needle), "missing {needle:?} in:\n{md}");
    }

    // Non-Git directory gracefully returns HistoryGitProvenance::Unavailable.
    let non_git = TestRepo::non_git();
    let non_git_ws = Workspace {
        graph: ws.graph,
        ..Workspace::default()
    };
    let ng_report =
        HistoryReport::build(non_git.root(), &non_git_ws, "component.storage", 5).unwrap();
    assert!(matches!(
        ng_report.git,
        HistoryGitProvenance::Unavailable(_)
    ));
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
    assert!(!default_scan.render_markdown().contains("## Public declarations"));

    let sym_scan = engine
        .scan_report(&ael_engine::ScanOptions {
            symbols: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(sym_scan.symbols.as_ref().unwrap().total, 4);
    assert!(sym_scan.render_markdown().contains("## Public declarations"));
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
fn context_renders_forbids_without_pulling_forbidden_peer_invariants() {
    let repo = TestRepo::non_git();
    let graph = Graph::build(
        vec![
            entity(json!({
                "kind": "component",
                "id": "journal",
                "statement": "Write-ahead log",
                "forbids": [{ "kind": "component", "id": "tx" }]
            })),
            entity(json!({"kind": "component", "id": "tx", "statement": "Transaction layer"})),
            entity(json!({
                "kind": "invariant",
                "id": "tx_only_inv",
                "statement": "Optimistic tx invariant",
                "scope": [{ "kind": "component", "id": "tx" }]
            })),
        ],
        Vec::new(),
    );

    let empty_idx = SymbolIndex::default();
    let env = build_context(
        &BoundWorkspace::new(repo.root(), &graph, &empty_idx),
        &["component.journal".to_string()],
        &ContextOptions::default(),
    );
    assert!(
        !env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Component, "tx"))
    );
    assert!(
        !env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Invariant, "tx_only_inv"))
    );
    let journal_deps = env
        .component_deps
        .get(&EntityKey::new(EntityKind::Component, "journal"))
        .unwrap();
    assert!(
        journal_deps
            .forbids
            .iter()
            .any(|f| f.key() == EntityKey::new(EntityKind::Component, "tx"))
    );
}

#[test]
fn cross_file_anchor_does_not_hijack_glob_owned_component() {
    let mut index = SymbolIndex::default();
    index.insert("src/hono.ts", "export class Hono {}\n");
    index.insert("src/router.ts", "export class Router {}\n");

    let graph = Graph::build_with_overlays(
        vec![
            entity(json!({"kind": "component", "id": "core", "statement": "Core component."})),
            entity(
                json!({"kind": "component", "id": "routing", "statement": "Routing component."}),
            ),
            entity(json!({
                "kind": "config",
                "id": "routing::router_opt",
                "component": { "kind": "component", "id": "routing" },
                "statement": "Router option."
            })),
        ],
        vec![
            impl_bind(EntityKind::Component, "core", &["src/hono.ts"], &[]),
            impl_bind(EntityKind::Component, "routing", &["src/router.ts"], &[]),
            impl_bind(
                EntityKind::Config,
                "routing::router_opt",
                &[],
                &["src/hono.ts#Hono"],
            ),
        ],
        Vec::new(),
        BTreeSet::new(),
        Vec::new(),
    );
    let bindings = BoundWorkspace::in_memory(&graph, &index);
    let file_cmps: Vec<&EntityKey> = bindings
        .file_components("src/hono.ts")
        .into_iter()
        .collect();
    assert_eq!(
        file_cmps,
        vec![&EntityKey::new(EntityKind::Component, "core")]
    );
    assert!(
        bindings
            .entities_for_path("src/hono.ts")
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Config, "routing::router_opt"))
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
fn context_renders_requirement_with_bounds_and_interface_sections() {
    let repo = TestRepo::non_git();
    let graph = Graph::build_with_overlays(
        vec![
            entity(json!({
                "kind": "measure",
                "id": "latency_p99",
                "unit": "ms",
                "statement": "Tail read latency."
            })),
            entity(json!({
                "kind": "requirement",
                "id": "fast_reads",
                "statement": "Reads complete within 50ms at p99.",
                "rationale": "Interactive UI responsiveness.",
                "priority": "p0",
                "bounds": [{
                    "measure": {"kind": "measure", "id": "latency_p99"},
                    "op": "<=",
                    "limit": 50.0
                }]
            })),
            entity(json!({
                "kind": "interface",
                "id": "wire_proto",
                "mechanism": "wire",
                "compatibility": "backward-compatible within major version",
                "delivery": "at-least-once",
                "statement": "Client-server binary RPC protocol."
            })),
            entity(json!({
                "kind": "component",
                "id": "api",
                "statement": "RPC gateway.",
                "implements": [{"kind": "interface", "id": "wire_proto"}]
            })),
        ],
        vec![ImplBinding {
            code: vec![CodeRef::File(FileRef::new("proto/rpc.proto"))],
            ..empty_bind(EntityKind::Interface, "wire_proto")
        }],
        Vec::new(),
        BTreeSet::new(),
        Vec::new(),
    );
    let index = SymbolIndex::default();

    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    // 1. Targeting Requirement captures bounds in ContextEnvelope and renders unformatted IDs.
    let req_env = build_context(
        &bound,
        &["requirement.fast_reads".to_string()],
        &ContextOptions::default(),
    );
    let req_key = EntityKey::new(EntityKind::Requirement, "fast_reads");
    let bounds = req_env
        .entity_bounds
        .get(&req_key)
        .expect("entity_bounds must include Requirement bounds");
    assert_eq!(bounds.len(), 1);
    assert_eq!(
        bounds[0].bound.measure,
        EntityKey::new(EntityKind::Measure, "latency_p99")
    );
    let req_md = req_env.render_markdown();
    assert!(req_md.contains("requirement.fast_reads"));
    assert!(req_md.contains("measure.latency_p99"));

    // 2. Targeting Interface captures entity + implementer + file anchor and renders IDs.
    let iface_env = build_context(
        &bound,
        &["interface.wire_proto".to_string()],
        &ContextOptions::default(),
    );
    let iface_key = EntityKey::new(EntityKind::Interface, "wire_proto");
    assert!(iface_env.entities.iter().any(|e| e.key == iface_key));
    assert!(
        iface_env
            .entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Component, "api"))
    );
    assert!(iface_env.impl_bindings.contains_key(&iface_key));
    let iface_md = iface_env.render_markdown();
    assert!(iface_md.contains("interface.wire_proto"));
    assert!(iface_md.contains("component.api"));
    assert!(iface_md.contains("proto/rpc.proto"));
}

#[test]
fn budget_shedding_prunes_dangling_bindings_and_measure_bounds() {
    let repo = TestRepo::non_git();
    let mut entities = vec![entity(json!({
        "kind": "component",
        "id": "root",
        "statement": "Primary root component."
    }))];
    let mut impl_bindings = vec![impl_bind(
        EntityKind::Component,
        "root",
        &["src/root.rs"],
        &[],
    )];
    let mut security_bindings = vec![SecurityBinding {
        target: EntityKey::new(EntityKind::Component, "root"),
        privilege: Some(Privilege::Privileged),
        integrity: None,
        confidentiality: None,
        sanitizes: Vec::new(),
        loc: None,
    }];

    for i in 0..12 {
        let msr_id = format!("metric_{i:02}");
        entities.push(entity(json!({
            "kind": "measure",
            "id": msr_id,
            "unit": "ms",
            "scope": [{"kind": "component", "id": "root"}],
            "statement": format!("Performance measure #{i} with enough detail to consume token budget during shedding.")
        })));
        entities.push(entity(json!({
            "kind": "requirement",
            "id": format!("req_{i:02}"),
            "statement": format!("SLO requirement #{i}."),
            "bounds": [{
                "measure": {"kind": "measure", "id": format!("metric_{i:02}")},
                "op": "<=",
                "limit": 100.0
            }]
        })));
        impl_bindings.push(ImplBinding {
            verified_by: vec![VerifierRef::File(FileRef::new(format!(
                "benches/m_{i:02}.rs"
            )))],
            ..empty_bind(EntityKind::Measure, &format!("metric_{i:02}"))
        });

        let peer_id = format!("peer_{i:02}");
        entities.push(entity(json!({
            "kind": "component",
            "id": peer_id,
            "statement": format!("Peer component #{i} with detailed summary to force shedding."),
            "uses": [{"kind": "component", "id": "root"}]
        })));
        impl_bindings.push(impl_bind(
            EntityKind::Component,
            &format!("peer_{i:02}"),
            &[&format!("src/peer_{i:02}.rs")],
            &[],
        ));
        security_bindings.push(SecurityBinding {
            target: EntityKey::new(EntityKind::Component, format!("peer_{i:02}")),
            privilege: Some(Privilege::Untrusted),
            integrity: None,
            confidentiality: None,
            sanitizes: Vec::new(),
            loc: None,
        });
    }

    let graph = Graph::build_with_overlays(
        entities,
        impl_bindings,
        security_bindings,
        BTreeSet::new(),
        Vec::new(),
    );
    let empty_idx = SymbolIndex::default();
    let env = build_context(
        &BoundWorkspace::new(repo.root(), &graph, &empty_idx),
        &["component.root".to_string()],
        &ContextOptions {
            snippets: None,
            budget: TokenBudget::from_max(220),
        },
    );
    assert!(env.truncated);

    let kept_keys: BTreeSet<&EntityKey> = env.entities.iter().map(|e| &e.key).collect();
    assert!(
        kept_keys.len() < 25,
        "expected shedding to drop measures and peers, kept {}",
        kept_keys.len()
    );
    for (label, keys) in [
        (
            "impl_bindings",
            env.impl_bindings.keys().collect::<Vec<_>>(),
        ),
        (
            "security_bindings",
            env.security_bindings.keys().collect::<Vec<_>>(),
        ),
        (
            "measure_bounds",
            env.measure_bounds.keys().collect::<Vec<_>>(),
        ),
    ] {
        for key in keys {
            assert!(
                kept_keys.contains(key),
                "dangling {label} entry for shed entity {key}"
            );
        }
    }
}

#[test]
fn history_sorts_cross_timezone_commits_by_unix_timestamp_and_resets_deleted_file_hunks() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "a_svc.k",
            "import ael\n\nael.Component(\"svc\") {\n    title = \"Fixture\", statement = \"Initial service.\"\n}\n",
        )
        .spec(
            "z_obsolete.k",
            "import ael\n\nael.Component(\"obsolete\") {\n    title = \"Fixture\", statement = \"Temporary component.\"\n}\n",
        );
    // 2026-01-01T12:00:00+02:00 (10:00 UTC — lexicographically > "11:00:00+00:00"!).
    repo.commit_at("introduce svc", 1_767_261_600, 7_200);

    // 2026-01-01T11:00:00+00:00 (strictly newer than commit 1 despite smaller local wall-clock hour).
    repo.spec(
        "a_svc.k",
        "import ael\n\nael.Component(\"svc\") {\n    title = \"Fixture\", statement = \"Updated service.\"\n}\n",
    );
    repo.commit_at("amend svc", 1_767_265_200, 0);

    // 2026-01-01T11:30:00+00:00: add unrelated sibling + delete `.ael/z_obsolete.k`.
    repo.spec(
        "a_svc.k",
        "import ael\n\nael.Component(\"svc\") {\n    title = \"Fixture\", statement = \"Updated service.\"\n}\n\nael.Component(\"neighbor\") {\n    title = \"Fixture\", statement = \"Unrelated sibling.\"\n}\n",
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
    assert_eq!(
        commits.len(),
        2,
        "expected only introduce + amend commits for svc, got: {commits:?}"
    );
    assert_eq!(
        commits[0].subject, "amend svc",
        "newer UTC commit (+00:00) must sort before older UTC commit (+02:00): {commits:?}"
    );
    assert_eq!(commits[1].subject, "introduce svc");
    assert!(
        commits[1].date.ends_with("+02:00"),
        "ISO display date timezone must be preserved, got: {}",
        commits[1].date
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
    let graph = Graph::build_with_overlays(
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
        Vec::new(),
        BTreeSet::new(),
        Vec::new(),
    );

    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    // Byte truncation mid-function must update `end_line` to the actual truncated line count.
    let env = build_context(
        &bound,
        &["operation.core::demo".to_string()],
        &ContextOptions {
            snippets: Some(SnippetOptions {
                max_lines: 40,
                max_total_bytes: 55,
            }),
            budget: TokenBudget::Unlimited,
        },
    );
    assert_eq!(env.snippets.len(), 1);
    let snip = &env.snippets[0];
    assert!(snip.truncated);
    assert!(snip.body.len() <= 55);
    let actual_source_lines = snip
        .body
        .lines()
        .filter(|l| !l.starts_with("// ... truncated"))
        .count();
    assert_eq!(
        snip.end_line,
        snip.start_line + actual_source_lines.saturating_sub(1),
        "truncated end_line must match actual source lines in body: {snip:?}"
    );

    // Tiny byte budget (< marker length) must still be respected.
    let tiny = build_context(
        &bound,
        &["operation.core::demo".to_string()],
        &ContextOptions {
            snippets: Some(SnippetOptions {
                max_lines: 40,
                max_total_bytes: 10,
            }),
            budget: TokenBudget::Unlimited,
        },
    );
    assert_eq!(tiny.snippets.len(), 1);
    assert!(tiny.snippets[0].body.len() <= 10);
    assert!(tiny.snippets[0].truncated);
}

#[test]
fn history_handles_non_ascii_utf8_ael_filenames() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("utf8_repo", &[]).spec(
        "café.k",
        "import ael\n\nael.Component(\"espresso\") {\n    title = \"Fixture\", statement = \"Initial statement.\"\n}\n",
    );
    repo.commit("feat: add espresso");

    repo.spec(
        "café.k",
        "import ael\n\nael.Component(\"espresso\") {\n    title = \"Fixture\", statement = \"Amended statement for café.\"\n}\n",
    );
    repo.commit("docs: amend espresso");

    let ws = ael_kcl::load_workspace(repo.root()).unwrap();
    let report = HistoryReport::build(repo.root(), &ws, "component.espresso", 10).unwrap();
    assert!(
        report.git.commits().len() >= 2,
        "expected both introduced and amended commits for UTF-8 `.ael/café.k`, got: {:?}",
        report.git.commits()
    );
}

#[test]
fn init_workspace_with_auto_ignores_seeds_fixture_generated_and_extra_ignores() {
    let repo = TestRepo::non_git();
    repo.write("src/app.ts", "export function run() { return 1; }\n")
        .write("fixtures/sample.ts", "export const x = 1;\n")
        .write("src/types.d.ts", "export type T = string;\n")
        .write("vite.config.ts", "export default {};\n");

    let report = init_workspace_with_auto_ignores(
        repo.root(),
        Some("demo"),
        &[],
        &["scratch/**".to_owned()],
    )
    .unwrap();
    assert!(repo.path(".ael/kcl.mod").is_file());
    assert!(!repo.path(".ael/system.k").exists());
    assert!(!report.created_files.iter().any(|p| p.ends_with("system.k")));

    let manifest = std::fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    assert!(manifest.contains("fixtures/**"), "{manifest}");
    assert!(manifest.contains("src/types.d.ts"), "{manifest}");
    assert!(manifest.contains("vite.config.ts"), "{manifest}");
    assert!(manifest.contains("scratch/**"), "{manifest}");

    // Refuses cleanly to overwrite an existing `.ael/kcl.mod`.
    assert!(init_workspace_with_auto_ignores(repo.root(), Some("demo"), &[], &[]).is_err());
}

#[test]
fn context_renders_security_bindings_state_phases_and_decision_rejected_alternatives() {
    let repo = TestRepo::non_git();
    let graph = Graph::build_with_overlays(
        vec![
            entity(json!({
                "kind": "component",
                "id": "vault",
                "statement": "Secret storage boundary.",
                "implements": [{"kind": "interface", "id": "vault_api"}]
            })),
            entity(json!({
                "kind": "interface",
                "id": "vault_api",
                "mechanism": "wire",
                "statement": "Authenticated RPC endpoint."
            })),
            entity(json!({
                "kind": "state",
                "id": "vault::keys",
                "component": {"kind": "component", "id": "vault"},
                "form": "store",
                "phases": ["active", "rotating", "revoked"],
                "statement": "Keyring records."
            })),
            entity(json!({
                "kind": "invariant",
                "id": "no_raw_key_leak",
                "category": "security",
                "statement": "Raw key bytes must never cross unencrypted boundaries.",
                "scope": [{"kind": "component", "id": "vault"}]
            })),
            entity(json!({
                "kind": "operation",
                "id": "vault::unseal",
                "component": {"kind": "component", "id": "vault"},
                "statement": "Validate caller token and unseal key."
            })),
            entity(json!({
                "kind": "decision",
                "id": "envelope_encryption",
                "statement": "Use envelope encryption with rotating KEKs.",
                "rationale": "Limits blast radius on key compromise.",
                "rejected_alternatives": {
                    "static_master_key": "Cannot rotate without re-encrypting every record."
                },
                "governs": [{"kind": "component", "id": "vault"}]
            })),
        ],
        Vec::new(),
        vec![
            SecurityBinding {
                target: EntityKey::new(EntityKind::Component, "vault"),
                privilege: Some(Privilege::Privileged),
                integrity: None,
                confidentiality: None,
                sanitizes: Vec::new(),
                loc: None,
            },
            SecurityBinding {
                target: EntityKey::new(EntityKind::Interface, "vault_api"),
                privilege: None,
                integrity: Some(DataIntegrity::Untrusted),
                confidentiality: Some(Confidentiality::Internal),
                sanitizes: Vec::new(),
                loc: None,
            },
            SecurityBinding {
                target: EntityKey::new(EntityKind::State, "vault::keys"),
                privilege: None,
                integrity: Some(DataIntegrity::Trusted),
                confidentiality: Some(Confidentiality::Secret),
                sanitizes: Vec::new(),
                loc: None,
            },
            SecurityBinding {
                target: EntityKey::new(EntityKind::Operation, "vault::unseal"),
                privilege: None,
                integrity: None,
                confidentiality: None,
                sanitizes: vec![InvariantRef::new("no_raw_key_leak").unwrap()],
                loc: None,
            },
        ],
        BTreeSet::new(),
        Vec::new(),
    );

    let empty_idx = SymbolIndex::default();
    let env = build_context(
        &BoundWorkspace::new(repo.root(), &graph, &empty_idx),
        &["component.vault".to_string()],
        &ContextOptions {
            snippets: None,
            budget: TokenBudget::Unlimited,
        },
    );
    let md = env.render_markdown();
    for needle in [
        "`security.privilege`: privileged",
        "`security.integrity`: untrusted",
        "`security.confidentiality`: internal",
        "`security.integrity`: trusted",
        "`security.confidentiality`: secret",
        "`security.sanitizes`: `invariant.no_raw_key_leak`",
        "`phases`: [active, rotating, revoked]",
        "`rejected_alternatives`: `static_master_key`: Cannot rotate without re-encrypting every record.",
    ] {
        assert!(md.contains(needle), "missing {needle:?} in:\n{md}");
    }

    // Verify `HistoryReport::build` surfaces `rejected_alternatives` directly on Decision entities.
    let ws = Workspace {
        graph,
        ..Workspace::default()
    };
    let history =
        HistoryReport::build(repo.root(), &ws, "decision.envelope_encryption", 0).unwrap();
    assert_eq!(
        history
            .rejected_alternatives
            .get("static_master_key")
            .map(String::as_str),
        Some("Cannot rotate without re-encrypting every record.")
    );
    let history_md = history.render_markdown();
    assert!(history_md.contains("Rejected alternatives"), "{history_md}");
    assert!(history_md.contains("static_master_key"), "{history_md}");
}

#[test]
fn history_merge_commit_applies_per_file_treesame_and_tracks_only_matching_files() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "a.k",
            "import ael\n\nael.Component(\"alpha\") {\n    title = \"Fixture\", statement = \"Alpha v1.\"\n}\n",
        )
        .spec(
            "b.k",
            "import ael\n\nael.Component(\"beta\") {\n    title = \"Fixture\", statement = \"Beta v1.\"\n}\n",
        );
    repo.commit("base commit");

    // Feature branch updates `.ael/b.k` only.
    repo.git(&["checkout", "-b", "feature"]);
    repo.spec(
        "b.k",
        "import ael\n\nael.Component(\"beta\") {\n    title = \"Fixture\", statement = \"Beta v2 on feature.\"\n}\n",
    );
    repo.commit("update beta on feature");

    // Main branch updates `.ael/a.k` only so merging `feature` differs from both parents,
    // while `.ael/b.k` in the merge matches parent 2 (`feature`).
    repo.git(&["checkout", "main"]);
    repo.spec(
        "a.k",
        "import ael\n\nael.Component(\"alpha\") {\n    title = \"Fixture\", statement = \"Alpha v2 on main.\"\n}\n",
    );
    repo.commit("update alpha on main");
    repo.git(&[
        "merge",
        "--no-ff",
        "feature",
        "-m",
        "merge feature into main",
    ]);

    let ws = ael_kcl::load_workspace(repo.root()).unwrap();
    let report = HistoryReport::build(
        repo.root(),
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
        !subjects.contains(&"merge feature into main"),
        "clean merge commit where .ael/b.k matches parent 2 must be skipped by per-file TREESAME, got: {subjects:?}"
    );
    assert!(subjects.contains(&"update beta on feature"), "{subjects:?}");
    assert!(subjects.contains(&"base commit"), "{subjects:?}");
    let base = report
        .git
        .commits()
        .iter()
        .find(|c| c.subject == "base commit")
        .expect("base commit");
    assert_eq!(base.files, vec![".ael/b.k".to_string()]);
}

#[test]
fn context_and_show_render_use_purpose_via_parts_without_second_hop_flood() {
    let repo = TestRepo::non_git();
    let index = SymbolIndex::default();

    let entities = vec![
        entity(json!({
            "kind": "interface",
            "id": "rdb_format",
            "mechanism": "format",
            "statement": "Compact binary snapshot format."
        })),
        entity(json!({
            "kind": "component",
            "id": "keyspace",
            "statement": "In-memory keyspace."
        })),
        entity(json!({
            "kind": "component",
            "id": "rdb",
            "statement": "Point-in-time snapshot writer.",
            "implements": [{ "kind": "interface", "id": "rdb_format" }],
            "uses": [{
                "target": { "kind": "component", "id": "keyspace" },
                "purpose": "Peer-only purpose should stay compact when rdb is not root."
            }]
        })),
        entity(json!({
            "kind": "operation",
            "id": "rdb::bgsave",
            "component": { "kind": "component", "id": "rdb" },
            "statement": "Fork and dump RDB snapshot.",
            "calls": [{ "kind": "operation", "id": "rdb::internal_flush" }],
            "preserves": [{ "kind": "invariant", "id": "rdb_internal_inv" }]
        })),
        entity(json!({
            "kind": "operation",
            "id": "rdb::internal_flush",
            "component": { "kind": "component", "id": "rdb" },
            "statement": "Internal flush helper."
        })),
        entity(json!({
            "kind": "invariant",
            "id": "rdb_internal_inv",
            "category": "safety",
            "statement": "Internal RDB invariant not directly linked to replication.",
            "scope": [{ "kind": "component", "id": "rdb" }]
        })),
        entity(json!({
            "kind": "component",
            "id": "replication",
            "statement": "Primary-to-replica streaming.",
            "uses": [
                { "kind": "component", "id": "keyspace" },
                {
                    "target": { "kind": "component", "id": "rdb" },
                    "purpose": "Streams full RDB snapshots on PSYNC2 fallback.",
                    "via": [{ "kind": "interface", "id": "rdb_format" }],
                    "parts": [{ "kind": "operation", "id": "rdb::bgsave" }]
                }
            ]
        })),
    ];
    let graph = Graph::build(entities, Vec::new());
    assert!(!graph.has_errors(), "{:#?}", graph.diagnostics);

    let env = build_context(
        &BoundWorkspace::new(repo.root(), &graph, &index),
        &["component.replication".to_string()],
        &ContextOptions::default(),
    );

    // 1st-hop includes referenced part and via interface, without pulling part's 2nd-hop invariant
    // or transitive internal callee into the budget.
    assert!(
        env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Operation, "rdb::bgsave"))
    );
    assert!(
        env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Interface, "rdb_format"))
    );
    assert!(
        !env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Invariant, "rdb_internal_inv")),
        "Use.parts must not flood 2nd-hop peer invariants into context"
    );
    assert!(
        !env.entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Operation, "rdb::internal_flush")),
        "Use.parts must not expand peer operation transitive callees into context"
    );

    let md = env.render_markdown();
    assert!(
        md.contains("Streams full RDB snapshots on PSYNC2 fallback."),
        "root component context should render Use.purpose:\n{md}"
    );
    assert!(
        md.contains("via: `interface.rdb_format`; parts: `operation.rdb::bgsave`"),
        "root component context should render Use.via and Use.parts:\n{md}"
    );
    assert!(
        !md.contains("Peer-only purpose should stay compact"),
        "non-root peer components should keep compact 1-line uses:\n{md}"
    );

    // `ShowReport::Query` renders inline use context on outgoing `--uses-->` edges.
    let repl_key = EntityKey::new(EntityKind::Component, "replication");
    let show = ael_engine::ShowReport::Query {
        query: "replication".to_string(),
        matches: vec![ael_engine::ShowEntityDetail {
            entity: graph.entities[&repl_key].clone(),
            impl_binding: None,
            security_binding: None,
            bounds: Vec::new(),
            tradeoffs: Vec::new(),
            outgoing: graph.outgoing(&repl_key).to_vec(),
            incoming: graph.incoming(&repl_key).to_vec(),
        }],
        compile_errors: Vec::new(),
    };
    let show_md = show.render_markdown();
    assert!(
        show_md.contains("--uses--> component.rdb [via: interface.rdb_format; parts: operation.rdb::bgsave] — Streams full RDB snapshots on PSYNC2 fallback."),
        "show output should annotate outgoing --uses--> edge:\n{show_md}"
    );
}

#[test]
fn context_and_show_render_forbid_context_and_flow_step_statement() {
    let repo = TestRepo::non_git();
    let index = SymbolIndex::default();

    let entities = vec![
        entity(json!({
            "kind": "constraint",
            "id": "pci_isolation",
            "category": "security",
            "statement": "Only card_vault touches raw PANs.",
            "scope": [{ "kind": "component", "id": "card_vault" }]
        })),
        entity(json!({
            "kind": "component",
            "id": "card_vault",
            "statement": "PCI enclave detokenizing card numbers."
        })),
        entity(json!({
            "kind": "component",
            "id": "billing",
            "statement": "Invoice calculation subsystem.",
            "forbids": [{
                "target": { "kind": "component", "id": "card_vault" },
                "per": [{ "kind": "constraint", "id": "pci_isolation" }],
                "reason": "Billing works on opaque tokens only."
            }]
        })),
        entity(json!({
            "kind": "flow",
            "id": "charge_flow",
            "mode": "pipeline",
            "statement": "Authorize payment.",
            "steps": [
                {
                    "target": { "kind": "component", "id": "card_vault" },
                    "action": "Detokenizes PAN inside PCI enclave."
                },
                "Persists audit record."
            ]
        })),
    ];
    let graph = Graph::build(entities, Vec::new());
    assert!(!graph.has_errors(), "{:#?}", graph.diagnostics);

    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    let billing_env = build_context(
        &bound,
        &["component.billing".to_string()],
        &ContextOptions::default(),
    );
    // `ForbidsPer` must not pull unrelated constraints into 1st-hop expansion.
    assert!(
        !billing_env
            .entities
            .iter()
            .any(|e| e.key == EntityKey::new(EntityKind::Constraint, "pci_isolation")),
        "ForbidsPer must not pull forbidden-edge rule refs into 1st-hop expansion"
    );
    let billing_md = billing_env.render_markdown();
    assert!(
        billing_md.contains("`component.card_vault` [per: `constraint.pci_isolation`] — Billing works on opaque tokens only."),
        "root component context should render annotated forbids:\n{billing_md}"
    );

    let flow_env = build_context(
        &bound,
        &["flow.charge_flow".to_string()],
        &ContextOptions::default(),
    );
    let flow_md = flow_env.render_markdown();
    assert!(
        flow_md.contains("- `component.card_vault` — Detokenizes PAN inside PCI enclave."),
        "context should render Step.action alongside typed target:\n{flow_md}"
    );

    let billing_key = EntityKey::new(EntityKind::Component, "billing");
    let show = ael_engine::ShowReport::Query {
        query: "billing".to_string(),
        matches: vec![ael_engine::ShowEntityDetail {
            entity: graph.entities[&billing_key].clone(),
            impl_binding: None,
            security_binding: None,
            bounds: Vec::new(),
            tradeoffs: Vec::new(),
            outgoing: graph.outgoing(&billing_key).to_vec(),
            incoming: graph.incoming(&billing_key).to_vec(),
        }],
        compile_errors: Vec::new(),
    };
    let show_md = show.render_markdown();
    assert!(
        show_md.contains("--forbids--> component.card_vault [per: constraint.pci_isolation] — Billing works on opaque tokens only."),
        "show output should annotate outgoing --forbids--> edge:\n{show_md}"
    );
}

#[test]
fn context_test_file_checks_reverse_lookup_locked_badges_and_config_description() {
    use ael_engine::context::AnchorLockKind;
    use ael_engine::{Engine, EngineConfig};

    let mut repo = TestRepo::new();
    repo.with_kcl_mod("ledger_repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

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
    set_at      = "boot"
    values      = ["strict", "relaxed"]
    default     = "strict"
}

ael.Decision("wal_format") {
    title = "Fixture", statement = "Use append-only binary WAL records."
    rationale = "Avoids write amplification and crash-recovery ambiguity."
    governs   = [ref.component("ledger")]
    rejected_alternatives = {
        "json_lines": "Too slow to parse during crash recovery."
    }
}

impl.Bind(ref.component("ledger")) {
    owns = [impl.glob("src/ledger/**")]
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
"#,
        )
        .write(
            "src/ledger/mod.rs",
            r#"pub struct Ledger;

impl Ledger {
    pub fn transfer(&self, amount: u64) -> u64 {
        // @ael-label wal_barrier
        if amount == 0 {
            return 0;
        }
        amount
    }
}
"#,
        )
        .write(
            "tests/ledger_tests.rs",
            r#"#[test]
fn test_wal_before_balance() {
    assert_eq!(1, 1);
}
"#,
        )
        .write("proofs/wal.tla", "---- MODULE wal ----\n====\n");
    repo.commit("baseline");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().expect("lockfile generation");

    // 1. The contract of a test file names the invariant whose verifiers it holds.
    let inv_key = EntityKey::new(EntityKind::Invariant, "wal_before_balance");
    let contracts = engine
        .edit_contracts(&[
            "tests/ledger_tests.rs".to_string(),
            "proofs/wal.tla".to_string(),
        ])
        .unwrap();
    let [
        EditContractItem::Ok {
            contract: test_contract,
            ..
        },
        EditContractItem::Ok {
            contract: proof_contract,
            ..
        },
    ] = contracts.items.as_slice()
    else {
        panic!("expected two contracts: {contracts:?}");
    };
    assert!(
        test_contract
            .verifiers
            .iter()
            .any(|c| c.entity == inv_key.to_string() && c.target == "test_wal_before_balance"),
        "test-file contract must list the invariant check, got: {:?}",
        test_contract.verifiers
    );

    // 2. An exact `VerifierRef::File` path is a verifier of the invariant too.
    assert!(
        proof_contract
            .verifiers
            .iter()
            .any(|c| c.entity == inv_key.to_string() && c.kind == "file"),
        "proof-file contract must list the invariant check, got: {:?}",
        proof_contract.verifiers
    );

    // The invariant's context still marks the locked check, label and code anchors.
    let test_env = engine
        .context(&[inv_key.to_string()], &ContextOptions::default())
        .unwrap();
    assert!(
        test_env.resolved_anchors.iter().any(|a| {
            a.entity == inv_key
                && a.file == "tests/ledger_tests.rs"
                && a.locked == Some(AnchorLockKind::Verifier)
        }),
        "expected locked check anchor for test_wal_before_balance, got: {:?}",
        test_env.resolved_anchors
    );
    assert!(
        test_env
            .resolved_anchors
            .iter()
            .any(|a| a.entity == inv_key && a.locked == Some(AnchorLockKind::Label)),
        "expected locked label anchor for wal_barrier, got: {:?}",
        test_env.resolved_anchors
    );
    let test_md = test_env.render_markdown();
    assert!(
        test_md.contains("[LOCKED: verifier]"),
        "expected [LOCKED: verifier] badge in markdown:\n{test_md}"
    );
    assert!(
        test_md.contains("[LOCKED: label]"),
        "expected [LOCKED: label] badge in markdown:\n{test_md}"
    );
    assert!(
        test_md.contains("[LOCKED: signature]"),
        "expected [LOCKED: signature] badge in markdown:\n{test_md}"
    );

    // 3. The verifier reverse lookup on the test file also surfaces the invariant.
    let index = engine.cached_index().unwrap();
    let graph = &engine.cached_workspace().unwrap().graph;
    assert!(
        BoundWorkspace::new(repo.root(), graph, index)
            .entities_for_verifier_path("tests/ledger_tests.rs", index)
            .iter()
            .any(|e| e.key == inv_key)
    );

    // 4. Component context surfaces Decision `rejected_alternatives` and 1-line Config `description`.
    let cmp_env = engine
        .context(
            &["component.ledger".to_string()],
            &ContextOptions::default(),
        )
        .unwrap();
    let cmp_md = cmp_env.render_markdown();
    assert!(
        cmp_md.contains(
            "`rejected_alternatives`: `json_lines`: Too slow to parse during crash recovery."
        ),
        "expected concise rejected_alternatives on governing decision:\n{cmp_md}"
    );
    assert!(
        cmp_md.contains("`description`: Sync every commit to durable disk."),
        "expected 1-line Config.description:\n{cmp_md}"
    );
    assert!(
        !cmp_md.contains("Second line omitted from 1-line summary."),
        "Config.description should remain 1-line:\n{cmp_md}"
    );
}

#[test]
fn inspect_scopes_snippets_caps_related_anchors_renders_extras_and_omitted_ledger() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "ext/ops.k",
            r#"import ael

schema GuardedOp[_owner: ael.ComponentRef, _id: str](ael.Operation):
    id = "${_owner.id}::${_id}"
    component = _owner
    sla_tier: str
"#,
        )
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref
import ext.ops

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
    code = [
        impl.symbol("h1", file = "src/other.rs")
        impl.symbol("h2", file = "src/other.rs")
        impl.symbol("h3", file = "src/other.rs")
        impl.symbol("h4", file = "src/other.rs")
        impl.symbol("h5", file = "src/other.rs")
        impl.symbol("h6", file = "src/other.rs")
        impl.symbol("h7", file = "src/other.rs")
    ]
}
impl.Bind(ref.component("core").operation("hot_path")) {
    code = [impl.symbol("hot_fn", file = "src/hot.rs")]
}
impl.Bind(ref.invariant("no_blocking")) {
    verified_by = [impl.symbol("test_no_blocking")]
}
"#,
        )
        .write("src/hot.rs", "pub fn hot_fn() -> u32 { 7 }\n")
        .write("src/plain.rs", "pub fn plain_helper() -> u32 { 1 }\n")
        .write(
            "src/other.rs",
            "pub fn h1() {}\npub fn h2() {}\npub fn h3() {}\npub fn h4() {}\npub fn h5() {}\npub fn h6() {}\npub fn h7() {}\n",
        )
        .write("tests/hot_test.rs", "#[test]\nfn test_no_blocking() {}\n");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    repo.commit("baseline\n\nDetailed multi-line commit body for history test.");

    // 1. `--snippets` on the operation renders ONLY its own `hot_fn` snippet, caps related
    //    anchors at 5, records `omitted`, and surfaces `effects.forbids` + `.ael/ext/*.k` `sla_tier`.
    let env = engine
        .context(
            &["operation.core::hot_path".to_string()],
            &ContextOptions {
                snippets: Some(SnippetOptions::default()),
                budget: TokenBudget::DEFAULT,
            },
        )
        .unwrap();
    assert_eq!(env.snippets.len(), 1);
    assert_eq!(env.snippets[0].file, "src/hot.rs");
    assert!(
        env.omitted
            .iter()
            .any(|o| o.kind == "related anchors" && o.count == 3),
        "expected 3 omitted related anchors under finite budget: {:?}",
        env.omitted
    );
    let md = env.render_markdown();
    assert!(md.contains("## Must not violate"), "{md}");
    assert!(md.contains("## Verify after editing"), "{md}");
    assert!(md.contains("## Anchors & behavior"), "{md}");
    assert!(md.contains("forbids effects: [blocking]"), "{md}");
    assert!(md.contains("`sla_tier`: tier0"), "{md}");
    assert!(md.contains("pub fn hot_fn"), "{md}");
    assert!(md.contains("Omitted: 3 related anchors"), "{md}");

    // 2. `--max-tokens 0` disables the related anchor cap cleanly.
    let unlimited = engine
        .context(
            &["operation.core::hot_path".to_string()],
            &ContextOptions {
                snippets: None,
                budget: TokenBudget::Unlimited,
            },
        )
        .unwrap();
    assert!(unlimited.omitted.is_empty(), "{:?}", unlimited.omitted);

    // 3. History prints 1-line commit subject by default and full body only when `full = true`.
    let history = engine.history("component.core", 10).unwrap();
    let compact_hist = history.render_markdown();
    assert!(
        compact_hist.starts_with("# History: `component.core`"),
        "{compact_hist}"
    );
    assert!(
        compact_hist.contains("Defined at:** `.ael/system.k:"),
        "{compact_hist}"
    );
    assert!(
        !compact_hist.contains("Detailed multi-line commit body"),
        "{compact_hist}"
    );
    let full_hist = history.render_markdown_with_options(true);
    assert!(
        full_hist.contains("Detailed multi-line commit body"),
        "{full_hist}"
    );
}

#[test]
fn scan_renders_compact_model_aware_table_and_path_filtered_symbols() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("auth") { title = "Fixture", statement = "Auth." }
impl.Bind(ref.component("auth")) { owns = [impl.glob("src/auth/**")] }
"#,
        )
        .write("src/auth/token.rs", "pub fn verify_token() {}\n")
        .write("src/billing/invoice.rs", "pub fn create_invoice() {}\n")
        .write("tests/auth_test.rs", "#[test]\nfn test_verify_token() {}\n");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scan = engine.scan().unwrap();
    let compact = scan.render_markdown();
    assert!(
        compact.contains("| Group | Files | LOC | Pub T/F | Ca | Ce | I | Cycle | Commits |"),
        "{compact}"
    );
    assert!(!compact.contains("Candidate forbids"), "{compact}");
    assert!(
        !compact.contains("impl.symbol(\"tests::auth_test::test_verify_token\")"),
        "bare scan must omit raw test dump:\n{compact}"
    );

    let filtered = engine
        .scan_report(&ael_engine::ScanOptions {
            path: Some("src/auth".to_owned()),
            symbols: true,
            ..Default::default()
        })
        .unwrap()
        .render_markdown();
    assert!(filtered.contains("verify_token"), "{filtered}");
    assert!(
        !filtered.contains("create_invoice"),
        "path filter must exclude src/billing:\n{filtered}"
    );

    // Broken `.ael/` must NOT fail `scan` — owners fall back cleanly to empty.
    repo.spec("system.k", "not valid kcl {{{");
    let broken_scan = engine
        .scan()
        .expect("scan must succeed even with broken .ael/");
    assert!(
        broken_scan
            .groups
            .items
            .iter()
            .all(|g| g.owners.is_empty())
    );
}

#[test]
fn inspect_renders_inherited_forbids_and_ranks_root_checks_ahead_of_cap() {
    let mut repo = TestRepo::new();
    let mut extra_tests = String::new();
    let mut extra_verifiers = String::new();
    for i in 0..12 {
        extra_tests.push_str(&format!("#[test]\nfn aaa_peer_test_{i:02}() {{}}\n"));
        extra_verifiers.push_str(&format!(
            "impl.symbol(\"tests::peer_tests::aaa_peer_test_{i:02}\"), "
        ));
    }

    repo.with_kcl_mod("repo", &[])
        .write("src/storage/writer.rs", "pub fn append() {}\n")
        .write("src/net/http.rs", "pub fn send() {}\n")
        .write("tests/peer_tests.rs", &extra_tests)
        .write(
            "tests/writer_tests.rs",
            "#[test]\nfn zzz_writer_append_durable() {}\n",
        )
        .spec(
            "system.k",
            &format!(
                r#"import ael
import ael.impl
import ael.ref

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
impl.Bind(ref.component("writer")) {{ owns = [impl.glob("src/storage/**")] }}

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
        );
    repo.commit("init");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let env = engine
        .context(
            &[
                "component.writer".to_string(),
                "operation.writer::append".to_string(),
            ],
            &ContextOptions::default(),
        )
        .unwrap();
    let md = env.render_markdown();

    assert!(
        md.contains("`component.writer` forbids `component.net` (inherited from `component.storage`): Storage must stay offline."),
        "context must include ancestor-inherited forbids:\n{md}"
    );
    assert!(
        md.contains("zzz_writer_append_durable"),
        "root operation verifier must rank ahead of 12 alphabetically earlier verifiers:\n{md}"
    );
    assert!(
        !env.hard_clamped,
        "normal context must not hard-clamp:\n{md}"
    );
}

#[test]
fn body_only_edit_passes_and_relocated_locked_symbol_needs_lock() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("src/lib.rs", "pub fn run() -> i32 { 1 }\n")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run." }
ael.Decision("single_path") {
    title = "Fixture", statement = "Keep execution single-threaded."
    rationale = "Avoids lock contention."
    governs = [ref.component("core"), ref.component("core").operation("run")]
    rejected_alternatives = { thread_pool = "Unnecessary complexity." }
}
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run")] }
"#,
        );
    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    repo.commit("v1");

    // Body-only edit to locked symbol `run`: the lock holds no code bodies.
    repo.write("src/lib.rs", "pub fn run() -> i32 { 2 }\n");
    let mut fresh = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let strict = ael_engine::CheckOptions {
        strict: true,
        ..Default::default()
    };
    let rep = fresh.check(&strict).unwrap();
    assert!(
        rep.passed() && rep.diagnostics().is_empty(),
        "a body-only edit to a locked symbol must pass strict check:\n{}",
        rep.render_text()
    );

    // Relocating a locked symbol with an unchanged signature is `drift/needs-lock`: a warning
    // whose text omits decision blocks while JSON keeps `governing_decisions`.
    repo.write("src/lib.rs", "mod moved;\npub use moved::run;\n")
        .write("src/moved.rs", "pub fn run() -> i32 { 1 }\n");
    let moved = fresh
        .check(&ael_engine::CheckOptions {
            strict: false,
            ..Default::default()
        })
        .unwrap();
    assert!(moved.passed(), "needs-lock is a warning");
    let [diag] = moved.diagnostics() else {
        panic!("expected one diagnostic:\n{}", moved.render_text());
    };
    assert_eq!(diag.rule, Rule::DriftNeedsLock);
    assert_eq!(diag.severity, Severity::Warning);
    assert!(
        diag.message
            .contains("moved from `src/lib.rs` to `src/moved.rs`")
    );
    assert!(
        !diag.governing_decisions.is_empty(),
        "JSON diagnostic must still retain governing_decisions"
    );
    let rendered = moved.render_text();
    assert!(
        !rendered.contains("decision.single_path"),
        "needs-lock text must omit bulky decision blocks:\n{rendered}"
    );
    assert!(!fresh.check(&strict).unwrap().passed());
}

#[test]
fn inspect_retains_enforced_flow_forbidden_effects_even_when_flow_shed() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("src/engine.rs", "pub fn tick() {}\npub fn helper() {}\n")
        .write("src/other.rs", "pub fn noop() {}\n")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("engine") { title = "Fixture", statement = "Core loop engine." }
impl.Bind(ref.component("engine")) { owns = [impl.glob("src/engine.rs")] }

ael.Component("other") { title = "Fixture", statement = "Other subsystem." }
impl.Bind(ref.component("other")) { owns = [impl.glob("src/other.rs")] }

ael.Operation(ref.component("engine"), "tick") {
    title = "Fixture", statement = "Executes one hot-loop tick."
}
impl.Bind(ref.component("engine").operation("tick")) { code = [impl.symbol("engine::tick")] }

ael.Flow("hot_loop") {
    mode = "loop"
    title = "Fixture", statement = "Latency-critical main tick loop with a long explanation that can be shed under tight token budgets without dropping its forbidden effect."
    steps = [ref.component("engine").operation("tick")]
    effects = ael.EffectSpec { forbids = ["io"] }
}
"#,
        );
    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let env = engine
        .context(
            &[
                "component.engine".to_string(),
                "operation.engine::tick".to_string(),
            ],
            &ael_engine::ContextOptions {
                snippets: None,
                budget: ael_engine::TokenBudget::from_max(250),
            },
        )
        .unwrap();
    let md = env.render_markdown();
    assert!(
        md.contains("`flow.hot_loop` forbids effects: [io]"),
        "context must retain enforced flow forbidden effects even under tight budget:\n{md}"
    );
}

#[test]
fn scan_report_scopes_path_internal_symbols_tests_and_jsonl() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .write(
        "crates/journal/Cargo.toml",
        "[package]\nname = \"journal\"\nversion = \"0.1.0\"\n",
    )
    .write(
        "crates/journal/src/manager.rs",
        "pub struct Manager;\nimpl Manager { pub(crate) fn maintenance(&mut self) {} }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn journal_inline_test() {}\n}\n",
    )
    .write(
        "crates/billing/Cargo.toml",
        "[package]\nname = \"billing\"\nversion = \"0.1.0\"\n",
    )
    .write(
        "crates/billing/src/invoice.rs",
        "pub fn create_invoice() {}\n",
    );

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scoped = engine
        .scan_report(&ael_engine::ScanOptions {
            path: Some("crates/journal".to_owned()),
            symbols: true,
            internal: true,
            tests: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(scoped.group_by, "unit");
    assert_eq!(scoped.groups.items.len(), 1);
    assert_eq!(scoped.groups.items[0].group, "crates/journal");

    let syms = scoped.symbols.as_ref().unwrap();
    assert!(
        syms.items
            .iter()
            .any(|s| s.symbol.contains("Manager::maintenance") && s.internal),
        "expected pub(crate) Manager::maintenance: {:?}",
        syms.items
    );
    let tests = scoped.tests.as_ref().unwrap();
    assert!(
        tests
            .items
            .iter()
            .any(|t| t.sample_symbols.iter().any(|s| s.contains("journal_inline_test"))),
        "expected inline test in --tests: {:?}",
        tests.items
    );

    // Serde round-trip produces identical Markdown.
    let roundtripped: ael_engine::RepoScan =
        serde_json::from_str(&serde_json::to_string(&scoped).unwrap()).unwrap();
    assert_eq!(roundtripped.render_markdown(), scoped.render_markdown());

    // `--jsonl` streams normalized relational rows.
    let jsonl = engine
        .scan_jsonl(&ael_engine::ScanOptions {
            internal: true,
            ..Default::default()
        })
        .unwrap();
    let types: BTreeSet<String> = jsonl
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["record_type"].as_str().unwrap().to_owned())
        .collect();
    assert!(types.contains("unit"), "{types:?}");
    assert!(types.contains("file"), "{types:?}");
    assert!(types.contains("symbol"), "{types:?}");
}

#[test]
fn scan_makes_each_nested_go_module_and_named_python_project_a_build_unit() {
    let repo = TestRepo::new();
    repo.write("go.mod", "module example.com/root\n\ngo 1.22\n")
        .write("cmd/main.go", "package main\n\nfunc main() {}\n")
        .write("server/go.mod", "module example.com/root/server\n\ngo 1.22\n")
        .write("server/api/api.go", "package api\n\nfunc Serve() {}\n")
        .write("server/store/store.go", "package store\n\nfunc Open() {}\n")
        .write("examples/demo/go.mod", "module example.com/demo\n")
        .write("examples/demo/main.go", "package main\n\nfunc main() {}\n")
        .write("libs/core/pyproject.toml", "[project]\nname = \"acme-core\"\n")
        .write("libs/core/acme_core/models.py", "def load():\n    return 1\n")
        .write("libs/tools/pyproject.toml", "[tool.ruff]\nline-length = 100\n")
        .write("libs/tools/run.py", "def run():\n    return 2\n");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scan = engine.scan_report(&ael_engine::ScanOptions::default()).unwrap();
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
    assert!(groups.iter().all(|(group, _)| !group.starts_with("server/")), "{groups:?}");

    let jsonl = engine.scan_jsonl(&ael_engine::ScanOptions::default()).unwrap();
    let unit_of = |path: &str| {
        jsonl
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .find(|row| row["record_type"] == "file" && row["file"] == path)
            .map(|row| row["unit"].clone())
    };
    assert_eq!(unit_of("server/store/store.go"), Some(json!("example.com/root/server")));
    assert_eq!(unit_of("libs/core/acme_core/models.py"), Some(json!("acme-core")));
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
        .map(|row| (row.symbol.as_str(), row.importer_count, row.precision.as_str()))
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

    let jsonl = engine.scan_jsonl(&ael_engine::ScanOptions::default()).unwrap();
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

#[test]
fn init_auto_ignores_keep_barrels_owned_and_ignore_declarations_configs_and_fixtures() {
    let repo = TestRepo::non_git();
    repo.write(
        "src/api/handler.ts",
        "import { run } from '../adapter/bun';\nexport function handle() { return run(); }\n",
    )
    .write("src/adapter/bun/index.ts", "export { run } from './run';\n")
    .write(
        "src/adapter/bun/run.ts",
        "export function run() { return 1; }\n",
    )
    .write(
        "src/adapter/types.ts",
        "export type { Result } from './result';\n",
    )
    .write("src/adapter/result.ts", "export type Result = number;\n")
    .write(
        "src/adapter/ambient.d.ts",
        "declare const ambient: string;\n",
    )
    .write("vite.config.ts", "export default {};\n")
    .write("src/adapter/fixtures/data.ts", "export const data = 1;\n");

    init_workspace_with_auto_ignores(repo.root(), Some("barrel"), &[], &[]).unwrap();

    let ignores = ael_kcl::load_ignore_patterns(&repo.path(".ael")).unwrap();
    let filter = effective_ignore_filter(&ignores);
    assert!(
        !filter.is_ignored("src/adapter/bun/index.ts"),
        "{ignores:?}"
    );
    assert!(!filter.is_ignored("src/adapter/types.ts"), "{ignores:?}");
    assert!(filter.is_ignored("src/adapter/ambient.d.ts"), "{ignores:?}");
    assert!(filter.is_ignored("vite.config.ts"), "{ignores:?}");
    assert!(
        filter.is_ignored("src/adapter/fixtures/data.ts"),
        "{ignores:?}"
    );
}

#[test]
fn scan_does_not_self_pair_inline_rust_tests_and_discovers_importing_tests() {
    let repo = TestRepo::non_git();
    repo.write("src/lib.rs", "pub mod core;\n")
        .write(
            "src/core.rs",
            "pub fn compute() -> i32 { 42 }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn inline_test() { assert_eq!(super::compute(), 42); }\n}\n",
        )
        .write(
            "tests/integration.rs",
            "use crate::core::compute;\n#[test]\nfn external_test() { assert_eq!(compute(), 42); }\n",
        );

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let anchors = engine
        .scan_anchors("src/core.rs", None, false, 0)
        .unwrap();
    assert!(anchors.contains("# inline test symbols:"), "{anchors}");
    assert!(anchors.contains("inline_test"), "{anchors}");
    assert!(anchors.contains("# importing tests:"), "{anchors}");
    assert!(anchors.contains("impl.file(\"tests/integration.rs\")"), "{anchors}");
    assert!(
        !anchors.contains("impl.file(\"src/core.rs\")"),
        "must never emit whole-file self-binding for inline tests:\n{anchors}"
    );

    // A production file containing inline `#[cfg(test)]` that imports `src/core.rs` must NEVER be
    // suggested as an `impl.file` verifier for `src/core.rs`!
    repo.write(
        "src/caller.rs",
        "use crate::core::compute;\npub fn call() -> i32 { compute() }\n#[cfg(test)]\nmod tests { #[test] fn caller_test() {} }\n",
    );
    let anchors_after = engine
        .scan_anchors("src/core.rs", None, false, 0)
        .unwrap();
    assert!(
        !anchors_after.contains("src/caller.rs"),
        "production file with inline #[cfg(test)] must not be suggested as a verifier:\n{anchors_after}"
    );
}

#[test]
fn scan_jsonl_deduplicates_grouped_imports_and_respects_git_window_zero() {
    let repo = TestRepo::non_git();
    repo.write(
        "src/lib.rs",
        "pub mod util;\nuse crate::util::{alpha, beta};\npub fn run() { alpha(); beta(); }\n",
    )
    .write("src/util.rs", "pub fn alpha() {}\npub fn beta() {}\n");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scan = engine
        .scan_report(&ael_engine::ScanOptions {
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    assert!(scan.git.disabled);
    assert!(scan.render_markdown().contains("**Git:** disabled"));

    let jsonl = engine
        .scan_jsonl(&ael_engine::ScanOptions {
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    let import_rows: Vec<serde_json::Value> = jsonl
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .filter(|v| v["record_type"] == "import" && v["from"] == "src/lib.rs" && v["to"] == "src/util.rs")
        .collect();
    assert_eq!(
        import_rows.len(),
        1,
        "grouped `use` on the same line must emit one deduplicated import row: {import_rows:?}"
    );
}

#[test]
fn scan_detects_cycles_instability_neutral_one_way_edges_and_paging() {
    let repo = TestRepo::non_git();
    repo.write("src/api/main.ts", "import { base } from '../base/main';\n")
        .write(
            "src/base/main.ts",
            "import { core } from '../core/main';\nexport const base = 1;\n",
        )
        .write(
            "src/core/main.ts",
            "import { base } from '../base/main';\nexport const core = 1;\n",
        )
        .write("src/ui/main.ts", "import { core } from '../core/main';\n");

    let mut engine = ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap();
    let scan = engine.scan().unwrap();
    // `src/base` <-> `src/core` form a Tarjan SCC cycle!
    assert_eq!(scan.cycles.len(), 1);
    assert_eq!(scan.cycles[0].groups, vec!["src/base", "src/core"]);
    // Neutral one-way edges (NOT reversed "candidate forbids").
    assert!(
        scan.one_way_edges
            .items
            .iter()
            .any(|e| e.from == "src/api" && e.to == "src/base"),
        "{:?}",
        scan.one_way_edges.items
    );
    assert!(
        scan.one_way_edges
            .items
            .iter()
            .any(|e| e.from == "src/ui" && e.to == "src/core"),
        "{:?}",
        scan.one_way_edges.items
    );
    assert!(scan.tests.is_none(), "default scan must omit test dump");

    // Paging with --limit 2 emits exact continuation command.
    let paged = engine
        .scan_report(&ael_engine::ScanOptions {
            section: Some("groups".to_owned()),
            offset: 0,
            limit: 2,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(paged.groups.items.len(), 2);
    assert_eq!(paged.groups.total, 4);
    assert_eq!(
        paged.groups.next_command.as_deref(),
        Some("ael scan --section groups --offset 2 --limit 2")
    );
}
