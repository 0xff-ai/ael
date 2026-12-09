"""ael3 — Top-level System Map: Intent, Constraints, Invariants, Flows, Decisions, Tradeoffs, and Assumptions."""
import ael
import ael.impl
import ael.ref

# --- Intent & Guarantees ---

ael.Requirement("code_free_comprehension") {
    title = "Code-free comprehension"
    statement = "Humans can understand, review, and steer system changes from `.ael/` diffs, edit contracts, and context slices without reading every line of implementation code."
}

ael.Requirement("extensible_local_schemas") {
    title = "Extensible local schemas"
    statement = "Repositories can specialize core ontology schemas locally under `.ael/ext/*.k` with custom fields and compile-time checks, and opt into built-in packs via `[ael] packs`, without modifying the engine."
}

ael.Requirement("code_drift_grounding") {
    title = "Code drift grounding"
    statement = "The engine mechanically flags unowned production files, broken anchors, missing verifiers, forbidden cross-component imports, anchored signature drift, `@ael-label` critical-section modifications, and `.ael/ael.lock` code/check divergence across Rust, C, TypeScript/TSX, Go, and Python."
}

ael.Requirement("accepted_spec_changes") {
    aliases   = ["role_gated_agent_access"]
    title = "Accepted spec changes"
    statement = "Every entry point treats `.ael/**` as read-only (`model/readonly-spec`, CLI exit code `3`) when the base contains `.ael/`. An architect accepts a spec change with `ael check --yes`, the pre-commit prompt or `git -c ael.architect=true commit`, or `ael mcp --architect`, which also unlocks path-confined `.ael/**/*.k` authoring."
}

ael.Constraint("zero_llm_engine") {
    category  = "policy"
    title = "Zero LLM engine"
    statement = "AEL compiles, validates, diffs, builds context, and checks drift deterministically offline with zero LLM dependency."
    scope     = [ref.component("ael_model"), ref.component("ael_ast"), ref.component("ael_kcl"), ref.component("ael_engine")]
}

ael.Constraint("six_crate_layering") {
    category  = "platform"
    title = "Crate dependency order"
    statement = "Maintain strict downward dependencies across the six production Rust crates (`ael-model`, `ael-ast`, `ael-kcl`, `ael-engine`, `ael-mcp`, `ael-cli`, plus dev-only `ael-testkit`) on Unix (`openat`/`O_NOFOLLOW`, UDS, `flock`) with direct in-process `kcl-lang` and Tree-sitter crates."
    scope     = [
        ref.component("ael_model")
        ref.component("ael_ast")
        ref.component("ael_kcl")
        ref.component("ael_engine")
        ref.component("ael_mcp")
        ref.component("ael_cli")
    ]
}

ael.Invariant("deterministic_graph_compilation") {
    category  = "consistency"
    title = "Deterministic graph compilation"
    statement = "Compiling the same `.ael/` tree produces identical sorted entities, merged overlay bindings, edges, and diagnostics across runs."
    scope     = [ref.component("ael_kcl"), ref.component("ael_model")]
}

ael.Invariant("model_zero_kcl_deps") {
    aliases   = ["graph_zero_kcl_deps"]
    category  = "safety"
    title = "KCL-free model"
    statement = "`ael-model` has zero dependencies on `kcl_*`, `tree-sitter`, or I/O crates so core graph semantics and static rules stay completely KCL- and filesystem-agnostic."
    scope     = [ref.component("ael_model")]
}

ael.Invariant("extensions_preserved") {
    aliases   = ["layer3_subclasses_preserved"]
    category  = "safety"
    title = "Extension field preservation"
    statement = "Repo-local extension subclasses under `.ael/ext/*.k` are statically discovered, referenced via `ael.ref` handles, and generically diffed without losing custom fields."
    scope     = [ref.component("ael_kcl"), ref.component("ael_model")]
    assumes   = [ref.assumption("kcl_instances_includes_subclasses")]
}

ael.Invariant("ontology_model_parity") {
    category  = "safety"
    title = "Ontology model parity"
    statement = "Every core schema, `impl.Bind`, `change.Change`, `security.Bind`, and string union in `ontology/` matches `ael-model` types and the files embedded in `ael-kcl`."
    scope     = [ref.component("ontology"), ref.component("ael_kcl"), ref.component("ael_model")]
}

ael.Invariant("readonly_spec") {
    aliases   = ["coder_readonly_spec"]
    category  = "security"
    title = "Read-only spec"
    statement = "When the base contains `.ael/`, any modified, deleted, or untracked file under `.ael/**` (excluding `.ael/.gen/**`) fails with `model/readonly-spec` (CLI exit code `3`) until an architect accepts it, and MCP spec write/delete/lock tools are blocked without `ael mcp --architect`. Accepting downgrades no other finding."
    scope     = [ref.component("ael_engine"), ref.component("ael_mcp")]
}

ael.Measure("workspace_compile_latency") {
    title = "Workspace compile latency"
    statement = "Wall-clock time for a full three-pass KCL workspace compilation and static rule run."
    scope     = [ref.component("ael_kcl"), ref.component("ael_model")]
    unit      = "ms"
}

# --- External Dependencies & Canonical Ontology ---

ael.Component("kcl_runtime") {
    external  = True
    runtime   = "in_process_rust_crates"
    title = "KCL runtime"
    statement = "Upstream `kcl-lang/kcl` v0.13.3 Rust crates (`kcl-parser`, `kcl-ast`, `kcl-runner`, `kcl-error`)."
}

impl.Bind(ref.component("kcl_runtime")) {
    packages = ["kcl-lang", "kcl-parser", "kcl-ast", "kcl-runner", "kcl-error"]
}

ael.Component("tree_sitter") {
    external  = True
    runtime   = "in_process_c_grammars"
    title = "Tree-sitter"
    statement = "Tree-sitter runtime and language grammars (`tree-sitter-rust`, `tree-sitter-c`, `tree-sitter-typescript`, `tree-sitter-go`, `tree-sitter-python`)."
}

ael.Component("gix") {
    aliases   = ["git_cli"]
    external  = True
    runtime   = "in_process_rust_crate"
    title = "gix"
    statement = "Pure-Rust Git implementation (`gix` / gitoxide) used in-process to read repository snapshots, enumerate tracked and untracked files, inspect diffs, and walk provenance without shelling out to `git`."
}

impl.Bind(ref.component("gix")) {
    packages = ["gix"]
}

ael.Component("rmcp") {
    external  = True
    runtime   = "in_process_rust_crate"
    title = "rmcp"
    statement = "Rust Model Context Protocol SDK (`rmcp`) providing stdio JSON-RPC 2.0 transport and tool/resource dispatch."
}

ael.Component("ontology") {
    title = "Ontology"
    statement = "Canonical KCL ontology (`ontology/ael/`: core, `ael.ref`, `ael.impl`, `ael.change`) and built-in packs (`ontology/packs/security`)."
    satisfies = [ref.requirement("extensible_local_schemas")]
    preserves = [ref.invariant("ontology_model_parity")]
}

# --- Cross-Cutting Pipeline Flow ---

ael.Flow("check_pipeline") {
    title = "Check pipeline"
    statement = "Compile `.ael/`, build and validate the semantic graph, index source ASTs, and reconcile code drift."
    mode      = "pipeline"
    trigger = ref.component("ael_engine").operation("run_check")
    steps   = [
        ref.component("ael_kcl").operation("load_workspace")
        ref.component("ael_model").operation("build_and_check_graph")
        ref.component("ael_ast").operation("extract_and_index")
    ]
    satisfies = [ref.requirement("code_drift_grounding")]
    preserves = [ref.invariant("deterministic_graph_compilation"), ref.invariant("extensions_preserved")]
}

# --- Active Decisions, Tradeoffs, & Assumptions ---

ael.Decision("direct_kcl_rust_crates") {
    title = "Direct KCL Rust crates"
    statement = "Embed `kcl-parser`, `kcl-ast`, and `kcl-runner` directly in-process without a frontend trait or CLI subprocess wrapper."
    rationale = "Real AST access resolves `.ael/ext/*.k` schema inheritance cleanly across files, enforces `model/import-isolation`, and captures exact source spans."
    rejected_alternatives = {
        shell_out_kcl_cli          = "Regex scanning cannot reliably resolve extension schema inheritance across modules or capture spans."
        frontend_trait_abstraction = "Speculative indirection for a single backend (YAGNI)."
    }
    motivated_by = [ref.requirement("extensible_local_schemas")]
    governs      = [ref.component("ael_kcl"), ref.component("kcl_runtime")]
    assumes      = [ref.assumption("kcl_instances_includes_subclasses")]
}

ael.Decision("in_memory_btreemap_graph") {
    title = "In-memory BTreeMap graph"
    statement = "Rebuild an in-memory `BTreeMap` graph per session load (with split workspace/index invalidation in `Engine`) instead of maintaining an external database."
    rationale = "Guarantees deterministic ordering and eliminates schema-migration overhead while keeping full-corpus checks fast."
    rejected_alternatives = {
        sqlite_fts5_index = "Premature persistence overhead before compile latency becomes a measured bottleneck."
    }
    motivated_by = [ref.requirement("code_free_comprehension")]
    governs      = [ref.component("ael_model"), ref.component("ael_engine")]
}

ael.Decision("six_crate_workspace") {
    title = "Six-crate workspace"
    statement = "Split AEL into six focused production crates (`ael-model`, `ael-ast`, `ael-kcl`, `ael-engine`, `ael-mcp`, `ael-cli`) plus a dev-only `ael-testkit` crate with strict downward dependencies."
    rationale = "Enforces `ael-model` KCL/IO isolation and `ael-ast` graph isolation at Cargo compile time, keeps CLI thin, and makes unit and integration testing fast and modular."
    rejected_alternatives = {
        single_monolithic_crate = "Made KCL and AST dependency leakage easy to introduce accidentally."
    }
    motivated_by = [ref.constraint("six_crate_layering")]
    governs      = [
        ref.component("ael_model")
        ref.component("ael_ast")
        ref.component("ael_kcl")
        ref.component("ael_engine")
        ref.component("ael_mcp")
        ref.component("ael_cli")
    ]
}

ael.Decision("overlay_bind_architecture") {
    title = "Overlay bindings"
    statement = "Keep the 13 core entity kinds pure under `import ael`, move code grounding to `impl.Bind(ref)` (`import ael.impl`), move migrations to `ael.change`, and move opt-in security analysis to `packs.security` (`security.Bind(ref)`)."
    rationale = "Prevents core schemas from accumulating domain- or implementation-specific fields, enables deterministic multi-`Bind` merging across files, and keeps security taint analysis cleanly opt-in."
    rejected_alternatives = {
        monolithic_core_fields = "Mixes repo file paths and security taint metadata into every core architecture entity."
    }
    motivated_by = [ref.requirement("extensible_local_schemas"), ref.requirement("code_free_comprehension")]
    governs      = [ref.component("ontology"), ref.component("ael_model"), ref.component("ael_kcl")]
}

ael.Tradeoff("in_memory_rebuild_vs_incremental_cache") {
    title = "Rebuild or incremental cache"
    statement   = "Rebuild the full KCL graph deterministically in memory on every check instead of maintaining an incremental on-disk cache."
    rationale   = "Full deterministic rebuilds eliminate stale-cache bugs and keep compilation self-contained at the cost of re-evaluating KCL on cold CLI runs."
    via         = [ref.component("ael_kcl"), ref.component("ael_engine")]
    sides       = [
        ael.TradeoffSide {
            item        = ref.invariant("deterministic_graph_compilation")
            direction   = "improves"
            explanation = "Stateless compilation guarantees identical graph output without cache invalidation hazards."
        }
        ael.TradeoffSide {
            item        = ref.requirement("code_free_comprehension")
            direction   = "degrades"
            explanation = "Cold CLI invocations pay full KCL evaluation latency on very large corpora."
            measures    = [ref.measure("workspace_compile_latency")]
        }
    ]
}

ael.Assumption("kcl_instances_includes_subclasses") {
    title = "KCL subclass discovery"
    statement = "`ael.Entity.instances(True)` in `kcl-lang` v0.13.3 returns all anonymous instances of core entities and `.ael/ext/*.k` subclasses when evaluated in the collector bundle."
    if_broken = "Extension entities disappear from compiled graphs until collector generation explicitly enumerates subtypes."
}

# --- Verifiers for global invariants ---

impl.Bind(ref.invariant("deterministic_graph_compilation")) {
    verified_by = [
        impl.symbol("fixture_specs::all_four_fixture_specs_compile_with_zero_errors")
        impl.symbol("compiler_pipeline::concurrent_compiles_of_same_ael_dir_do_not_collide_in_gen")
    ]
}

impl.Bind(ref.invariant("model_zero_kcl_deps")) {
    verified_by = [
        impl.file("crates/ael-model/Cargo.toml")
        impl.symbol("tests::static_checks_and_agent_diagnostics_fire_accurately")
    ]
}

impl.Bind(ref.invariant("extensions_preserved")) {
    verified_by = [
        impl.symbol("fixture_specs::all_four_fixture_specs_compile_with_zero_errors")
        impl.symbol("compiler_pipeline::multilevel_extension_inheritance_and_root_import_isolation")
    ]
}

impl.Bind(ref.invariant("ontology_model_parity")) {
    verified_by = [
        impl.symbol("ontology_parity::all_13_entity_schemas_overlays_and_helpers_match_ael_model")
        impl.symbol("ontology_parity::all_ontology_string_unions_match_ael_model_enums")
        impl.symbol("ontology_parity::embedded_ontology_and_pack_files_match_disk")
    ]
}

impl.Bind(ref.invariant("readonly_spec")) {
    verified_by = [
        impl.file("crates/ael-engine/tests/it/assertions.rs")
        impl.symbol("mcp_server::default_server_hides_authoring_tools_and_enforces_readonly_spec")
        impl.symbol("session_and_security::spec_changes_against_a_base_with_ael_need_acceptance")
        impl.symbol("session_and_security::accepting_a_spec_change_downgrades_nothing_else")
    ]
}
