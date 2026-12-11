import ael
import ael.impl
import ael.ref
import ext

# ---------------------------------------------------------------------------
# ael_wasm (R4): Pure-Rust wasm32-wasip1 spec compiler for browser Workbench
# ---------------------------------------------------------------------------

ext.AelContract("workbench_wasm_bundle") {
    title = "WASI WorkbenchBundle JSON Format"
    statement = "Single self-contained JSON bundle written to stdout by `ael-wasm.wasm` carrying GraphReport, MapReport, CheckReport, RepoScan, entity contexts/histories, file contracts, and `.ael/` sources."
    mechanism = "format"
    contract_surface = "wasm_bundle"
    schema_synced = True
    sync_gate = "crates/ael-wasm/src/snapshot.rs (wasm_bundle_matches_every_registered_workbench_schema) and ui/src/ael/wasm.test.ts"
    backwards_compat = "Every sub-report inside WorkbenchBundle must strictly satisfy the closed Draft 2020-12 JSON schemas registered in ael-engine::schema."
    preserves = [
        ref.invariant("wasm_bundle_schema_parity")
        ref.invariant("kcl_plugins_disabled_in_wasm")
    ]
}

ael.Invariant("wasm_bundle_schema_parity") {
    title = "WorkbenchBundle sub-reports match registered engine JSON schemas"
    statement = "Every report emitted by `ael-wasm` (`graph`, `map`, `check`, `scan`, `revisions`, `git`, `context`, `history`, `contract`) validates against the exact closed schemas registered in `ael-engine::schema`."
    rationale = "Browser WASI workspaces feed the exact same strict Zod client parsers as `ael serve` without divergent DTO handling."
    category = "consistency"
    scope = [ref.component("ael_wasm")]
}

ael.Invariant("kcl_plugins_disabled_in_wasm") {
    title = "KCL external plugins stay disabled in wasm32-wasip1"
    statement = "The exported `kcl_plugin_invoke_json_wasm` host stub always returns a structured error payload and never executes arbitrary host plugins."
    rationale = "Running untrusted GitHub `.ael/` specs inside the browser must remain strictly sandboxed with zero plugin escape."
    category = "security"
    scope = [ref.component("ael_wasm")]
}

ext.AelOp(ref.component("ael_wasm"), "build_workbench_bundle") {
    title = "Build Workbench bundle"
    statement = "Loads `.ael/` via `ael_kcl::load_workspace`, projects spec-level graph, map, check, entity contexts, histories, and file contracts into `WorkbenchBundle`, and serializes JSON to stdout."
    interface = ref.interface("workbench_wasm_bundle")
    runtime_context = "wasi_browser"
    determinism = "deterministic"
    wasi_compatible = True
    calls = [ref.component("ael_kcl").operation("load_workspace")]
    effects = { has = ["io"] }
    post = [
        "Every sub-report validates against the registered Workbench JSON schemas."
        "Requires zero native Tree-sitter or Git dependencies."
    ]
    preserves = [ref.invariant("wasm_bundle_schema_parity")]
}

ext.AelOp(ref.component("ael_wasm"), "reject_kcl_wasm_plugin") {
    title = "Reject KCL plugin host calls in WASI"
    statement = "Satisfies KCL's `wasm32-wasip1` `kcl_plugin_invoke_json_wasm` FFI import by immediately returning a static panic-info JSON payload disabling plugins."
    interface = ref.interface("workbench_wasm_bundle")
    runtime_context = "wasi_browser"
    determinism = "deterministic"
    wasi_compatible = True
    effects = { has = ["unsafe"], forbids = ["io", "blocking"] }
    preserves = [ref.invariant("kcl_plugins_disabled_in_wasm")]
}

# Code & Verifier Bindings

impl.Bind(ref.interface("workbench_wasm_bundle")) {
    code = [impl.symbol("WorkbenchBundle", file = "crates/ael-wasm/src/snapshot.rs")]
    verified_by = [
        impl.symbol("wasm_bundle_matches_every_registered_workbench_schema", file = "crates/ael-wasm/src/snapshot.rs")
        impl.symbol("wasm_bundle_compiles_repo_self_model_cleanly", file = "crates/ael-wasm/src/snapshot.rs")
    ]
}

impl.Bind(ref.component("ael_wasm").operation("build_workbench_bundle")) {
    code = [impl.symbol("build_workbench_bundle", file = "crates/ael-wasm/src/lib.rs")]
    verified_by = [
        impl.symbol("wasm_bundle_matches_every_registered_workbench_schema", file = "crates/ael-wasm/src/snapshot.rs")
        impl.symbol("wasm_bundle_compiles_repo_self_model_cleanly", file = "crates/ael-wasm/src/snapshot.rs")
    ]
}

impl.Bind(ref.component("ael_wasm").operation("reject_kcl_wasm_plugin")) {
    code = [impl.file("crates/ael-wasm/src/main.rs")]
    verified_by = [impl.symbol("wasm_bundle_compiles_repo_self_model_cleanly", file = "crates/ael-wasm/src/snapshot.rs")]
}

impl.Bind(ref.invariant("wasm_bundle_schema_parity")) {
    verified_by = [impl.symbol("wasm_bundle_matches_every_registered_workbench_schema", file = "crates/ael-wasm/src/snapshot.rs")]
}

impl.Bind(ref.invariant("kcl_plugins_disabled_in_wasm")) {
    verified_by = [impl.file("ui/src/ael/wasm.test.ts")]
}
