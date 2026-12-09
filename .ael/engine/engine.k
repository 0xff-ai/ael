"""ael-engine — Stateful checking, code grounding & drift, GitOps diff, context, history, scan, scaffold, and spec_fs."""
import ael
import ael.impl
import ael.ref

ael.Component("ael_engine") {
    aliases   = ["drift", "evolution"]
    title = "AEL Engine"
    statement = "End-to-end check and query engine: warm session cache, code grounding, `.ael/ael.lock` BLAKE3 locking and lock comparison, semantic GitOps diff, `Change` deprecations/waivers, `model/readonly-spec`, `context`, `history`, `doc`, `scan`, `scaffold` (`ael init --from-scan`), and path-confined `spec_fs`."
    uses      = [
        ael.Use(ref.component("ael_model")) {
            purpose = "Builds and checks semantic graphs, computes pure diffs, and models `.ael/ael.lock`."
            parts   = [
                ref.component("ael_model").state("semantic_graph")
                ref.component("ael_model").operation("diff_graphs")
            ]
        }
        ael.Use(ref.component("ael_ast")) {
            purpose = "Indexes polyglot source symbols, imports, and `@ael-label` scopes for drift and context."
            parts   = [
                ref.component("ael_ast").state("symbol_index")
                ref.component("ael_ast").operation("extract_and_index")
            ]
        }
        ael.Use(ref.component("ael_kcl")) {
            purpose = "Loads `.ael/` workspaces and extracts embedded ontology schema documentation."
            parts   = [ref.component("ael_kcl").operation("load_workspace")]
        }
        ael.Use(ref.component("gix")) {
            purpose = "Reads Git snapshots, diffs, tracked/untracked files, and commit provenance in-process."
        }
    ]
    forbids   = [
        ref.component("ael_mcp")
        ref.component("ael_cli")
        ref.component("rmcp")
    ]
    satisfies = [
        ref.requirement("code_free_comprehension")
        ref.requirement("code_drift_grounding")
        ref.requirement("accepted_spec_changes")
    ]
    preserves = [ref.invariant("readonly_spec")]
}

ael.State(ref.component("ael_engine"), "engine_session") {
    form         = "cache"
    persistence  = "memory"
    invalidation = "Split BLAKE3 fingerprint invalidation in `session::cache` reloads workspace and AST index independently whenever `.ael/` or source files change."
    title = "Engine session"
    statement    = "Warm `Engine` session caching compiled `Workspace`, `SymbolIndex`, and OID-keyed Git snapshots across consecutive tool invocations."
}

ael.Operation(ref.component("ael_engine"), "run_check") {
    aliases   = ["check_drift"]
    title = "Run check"
    statement = "Execute compilation, static rules, polyglot code grounding/drift, the `.ael/ael.lock` comparison, active `Change` deprecations & waivers, and a read-only `.ael/` against the base until a change is accepted."
    calls     = [ref.component("ael_kcl").operation("load_workspace"), ref.component("ael_ast").operation("extract_and_index")]
    reads     = [ref.component("ael_model").state("semantic_graph"), ref.component("ael_ast").state("symbol_index")]
    writes    = [ref.component("ael_engine").state("engine_session")]
    effects   = ["io"]
    satisfies = [ref.requirement("code_drift_grounding"), ref.requirement("accepted_spec_changes")]
    preserves = [ref.invariant("readonly_spec")]
}

ael.Operation(ref.component("ael_engine"), "diff_revisions") {
    title = "Diff revisions"
    statement = "Compile two Git revisions (or the working tree against the base), compute alias-aware entity & overlay diffs and breaking changes, and merge code-drift findings."
    calls     = [ref.component("ael_kcl").operation("load_workspace"), ref.component("ael_model").operation("diff_graphs")]
    reads     = [ref.component("ael_model").state("semantic_graph"), ref.component("ael_ast").state("symbol_index")]
    effects   = ["io"]
    satisfies = [ref.requirement("code_free_comprehension"), ref.requirement("code_drift_grounding")]
}

ael.Operation(ref.component("ael_engine"), "build_context") {
    title = "Build context"
    statement = "Construct a token-budgeted 2-hop semantic context slice around entity ids with transitive effects/writes, mandatory invariants, governing decisions, `[LOCKED]` badges, and live `file:start-end` code coordinates."
    reads     = [ref.component("ael_model").state("semantic_graph"), ref.component("ael_ast").state("symbol_index")]
    satisfies = [ref.requirement("code_free_comprehension")]
}

ael.Operation(ref.component("ael_engine"), "build_history") {
    aliases   = ["ael_engine::build_why"]
    title = "Explain entity history"
    statement = "Walk live governing `Decision`s, `Tradeoff`s, `Assumption`s, active `Change`s, and alias-aware Git provenance."
    reads     = [ref.component("ael_model").state("semantic_graph")]
    effects   = ["io"]
    satisfies = [ref.requirement("code_free_comprehension")]
}

ael.Operation(ref.component("ael_engine"), "mutate_spec") {
    title = "Mutate spec"
    statement = "Symlink-safe, path-confined `.ael/**/*.k` spec write/delete operations, exposed over MCP only by `ael mcp --architect`."
    writes    = [ref.component("ael_engine").state("engine_session")]
    effects   = ["io"]
    satisfies = [ref.requirement("accepted_spec_changes")]
    preserves = [ref.invariant("readonly_spec")]
}

ael.Operation(ref.component("ael_engine"), "lock_grounding") {
    title = "Lock signatures, verifiers and labels"
    statement = "Computation and atomic persistence of `.ael/ael.lock` (over MCP only under `ael mcp --architect`): BLAKE3 signature hashes of anchored code symbols, verifier signature, `body_hash` and file hashes, and label scope hashes. Code bodies and code files are not locked."
    reads     = [ref.component("ael_model").state("semantic_graph"), ref.component("ael_ast").state("symbol_index")]
    effects   = ["io"]
    satisfies = [ref.requirement("code_drift_grounding"), ref.requirement("accepted_spec_changes")]
    preserves = [ref.invariant("readonly_spec")]
}

impl.Bind(ref.component("ael_engine")) {
    owns = [impl.glob("crates/ael-engine/src/**")]
}

impl.Bind(ref.component("ael_engine").state("engine_session")) {
    code = [impl.symbol("session::Engine")]
}

impl.Bind(ref.component("ael_engine").operation("run_check")) {
    code = [
        impl.symbol("session::Engine::check")
        impl.symbol("git_drift::CodeDriftComparer::check_drift")
        impl.symbol("anchors::BoundWorkspace::verify_anchors")
        impl.symbol("frozen::GitRepo::check_readonly_spec")
    ]
}

impl.Bind(ref.component("ael_engine").operation("diff_revisions")) {
    code = [impl.symbol("session::Engine::diff")]
}

impl.Bind(ref.component("ael_engine").operation("build_context")) {
    code = [impl.symbol("session::Engine::context")]
}

impl.Bind(ref.component("ael_engine").operation("build_history")) {
    code = [impl.symbol("session::Engine::history")]
}

impl.Bind(ref.component("ael_engine").operation("mutate_spec")) {
    code = [
        impl.symbol("session::Engine::write_spec")
        impl.symbol("session::Engine::delete_spec")
    ]
}

impl.Bind(ref.component("ael_engine").operation("lock_grounding")) {
    code = [impl.symbol("session::Engine::lock")]
}
