"""ael-kcl — Three-pass KCL workspace compiler, ontology/pack materializer, and `ael init`."""
import ael
import ael.impl
import ael.ref

ael.Component("ael_kcl") {
    aliases   = ["kcl"]
    title = "AEL KCL"
    statement = "Three-pass KCL workspace compiler: ontology & pack materialization, `model/import-isolation`, `.ael/ext/*.k` inheritance resolution, single-pass bundle evaluation, and `ael init`."
    uses      = [ref.component("ael_model"), ref.component("kcl_runtime"), ref.component("ontology")]
    forbids   = [
        ref.component("ael_ast")
        ref.component("ael_engine")
        ref.component("ael_mcp")
        ref.component("ael_cli")
        ref.component("tree_sitter")
        ref.component("rmcp")
    ]
    satisfies = [ref.requirement("extensible_local_schemas")]
    preserves = [
        ref.invariant("deterministic_graph_compilation")
        ref.invariant("extensions_preserved")
        ref.invariant("ontology_model_parity")
    ]
}

ael.State(ref.component("ael_kcl"), "gen_packages") {
    aliases     = ["gen_refs"]
    form        = "ir"
    persistence = "disk"
    title = "Generate packages"
    statement   = "Git-ignored `.ael/.gen/` artifacts: materialized `ael`/`packs` packages and generated `_collect*.k` evaluation bundles."
}

ael.Operation(ref.component("ael_kcl"), "load_workspace") {
    title = "Load workspace"
    statement = "Run the 3-pass KCL loader: materialize ontology/packs, enforce `model/import-isolation`, evaluate live entity + overlay bundles, and evaluate `.ael/changes/*.k`."
    calls     = [ref.component("ael_model").operation("build_and_check_graph")]
    writes    = [ref.component("ael_kcl").state("gen_packages")]
    effects   = ["io"]
    pre       = ["`.ael/` contains a valid `kcl.mod` and KCL files"]
    post      = ["returns deterministic `Workspace` preserving entities, `impl.Bind`, `security.Bind`, enabled packs, ignores, and active `Change`s"]
    errors    = {
        ParseError           = "invalid KCL syntax in `.ael/`"
        ImportIsolationError = "`model/import-isolation` violation across sibling subsystems or `changes/*`"
        EvalError            = "KCL type error, failed `check:` block, or unknown `[ael] packs` entry"
    }
    satisfies = [ref.requirement("extensible_local_schemas")]
    preserves = [ref.invariant("deterministic_graph_compilation"), ref.invariant("extensions_preserved")]
}

ael.Operation(ref.component("ael_kcl"), "init_workspace") {
    title = "Init workspace"
    statement = "Scaffold a fresh `.ael/` workspace (`kcl.mod`, `.gitignore`, and `.gen/` packages) without overwriting existing files."
    writes    = [ref.component("ael_kcl").state("gen_packages")]
    effects   = ["io"]
    satisfies = [ref.requirement("extensible_local_schemas")]
}

impl.Bind(ref.component("ael_kcl")) {
    owns = [impl.glob("crates/ael-kcl/src/**")]
}

impl.Bind(ref.component("ael_kcl").operation("load_workspace")) {
    code = [
        impl.symbol("compiler::load_workspace")
        impl.symbol("compiler::load_workspace_from_ael_dir")
        impl.symbol("isolation::WorkspaceLayout::check_import_isolation")
    ]
}

impl.Bind(ref.component("ael_kcl").operation("init_workspace")) {
    code = [impl.symbol("compiler::init_workspace_with_ignores")]
}
