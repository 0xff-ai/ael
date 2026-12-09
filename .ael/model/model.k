"""ael-model — KCL-agnostic domain model, overlays, semantic graph, static rules, and pure diff."""
import ael
import ael.impl
import ael.ref

ael.Component("ael_model") {
    aliases   = ["graph"]
    title = "AEL Model"
    statement = "KCL-agnostic domain model: 13-kind typed `Entity`, `impl.Bind`/`security.Bind` overlays, `EffectSpec`, `ComponentUse`/`ComponentForbid`, 30-rule registry (`model/invalid-dependency`, `drift/verifier-modified`, `drift/needs-lock`, `drift/invariant-changed`, `lint/unverified-measure`), pure `Lockfile` model, `Graph`, static checks, and pure graph `change`/`diff`."
    forbids   = [
        ael.Forbid(ref.component("ael_ast")) { per = [ref.constraint("six_crate_layering")] }
        ael.Forbid(ref.component("ael_kcl")) { per = [ref.constraint("six_crate_layering"), ref.invariant("model_zero_kcl_deps")] }
        ael.Forbid(ref.component("ael_engine")) { per = [ref.constraint("six_crate_layering")] }
        ael.Forbid(ref.component("ael_mcp")) { per = [ref.constraint("six_crate_layering")] }
        ael.Forbid(ref.component("ael_cli")) { per = [ref.constraint("six_crate_layering")] }
        ael.Forbid(ref.component("kcl_runtime")) { per = [ref.invariant("model_zero_kcl_deps")] }
        ael.Forbid(ref.component("tree_sitter")) { per = [ref.invariant("model_zero_kcl_deps")] }
        ael.Forbid(ref.component("gix")) { per = [ref.invariant("model_zero_kcl_deps")] }
        ael.Forbid(ref.component("rmcp")) { per = [ref.constraint("six_crate_layering")] }
    ]
    satisfies = [ref.requirement("code_free_comprehension")]
    preserves = [
        ref.invariant("deterministic_graph_compilation")
        ref.invariant("model_zero_kcl_deps")
        ref.invariant("extensions_preserved")
        ref.invariant("ontology_model_parity")
    ]
}

ael.State(ref.component("ael_model"), "semantic_graph") {
    access      = "shared_read"
    form        = "model"
    persistence = "memory"
    title = "Semantic graph"
    statement   = "Deterministic `BTreeMap` graph of live entities, merged `impl`/`security` bindings, forward/reverse edges, and alias indices."
    preserves   = [ref.invariant("deterministic_graph_compilation")]
}

ael.Operation(ref.component("ael_model"), "build_and_check_graph") {
    title = "Build and check graph"
    statement = "Merge multi-`Bind` overlays into `Graph`, validate references/conflicts, and run all static `model/*`, `arch/*`, opt-in `security/*`, and `lint/*` rules."
    writes    = [ref.component("ael_model").state("semantic_graph")]
    satisfies = [ref.requirement("code_free_comprehension")]
    preserves = [ref.invariant("deterministic_graph_compilation"), ref.invariant("model_zero_kcl_deps")]
}

ael.Operation(ref.component("ael_model"), "diff_graphs") {
    title = "Diff graphs"
    statement = "Compute alias-aware entity and overlay diffs, impacted invariants/decisions, and breaking changes between two graphs."
    reads     = [ref.component("ael_model").state("semantic_graph")]
    satisfies = [ref.requirement("code_free_comprehension")]
    preserves = [ref.invariant("extensions_preserved")]
}

impl.Bind(ref.component("ael_model")) {
    owns = [impl.glob("crates/ael-model/src/**")]
}

impl.Bind(ref.component("ael_model").state("semantic_graph")) {
    code = [impl.symbol("graph::Graph")]
}

impl.Bind(ref.component("ael_model").operation("build_and_check_graph")) {
    code = [
        impl.symbol("graph::Graph::build_with_overlays")
        impl.symbol("rules::RuleRunner::run_all")
    ]
}

impl.Bind(ref.component("ael_model").operation("diff_graphs")) {
    code = [impl.symbol("diff::Graph::diff")]
}
