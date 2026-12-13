import ael
import ael.impl
import ael.ref
import ext

# ---------------------------------------------------------------------------
# workbench_ui (R3) & workbench_tooling (R2): Workbench SPA + schema/demo tooling
# ---------------------------------------------------------------------------

ext.AelState(ref.component("workbench_ui"), "wasm_bundle_cache") {
    title = "In-memory GitHub WASI bundle cache"
    statement = "Lazy Web Worker handle (`workerInstance`), inflight request map, and compiled `WasmBundle` cache populated only when a GitHub workspace is opened."
    form = "cache"
    persistence = "memory"
    access = "owner_only"
    concurrency = "single_owner"
    invalidation = "Keyed per GitHub owner/repo@ref workspace identifier for the lifetime of the browser session."
    preserves = [ref.invariant("lazy_wasm_worker_loading")]
}

ext.AelConfig(ref.component("workbench_ui"), "static_demo_mode") {
    title = "Static demo bundle flag"
    statement = "Build-time Vite flag switching `api.ts` from live `/api/w/*` HTTP endpoints to pre-exported static JSON snapshots for GitHub Pages."
    env_or_flag = "VITE_STATIC_DEMO"
    set_at = "compile"
    values = ["0", "1", "true", "false"]
    default = "0"
}

ext.AelConfig(ref.component("workbench_ui"), "wasm_binary_url") {
    title = "External ael-wasm.wasm binary URL"
    statement = "Build-time URL telling the Workbench Web Worker where to fetch `ael-wasm.wasm` (for example CDN or GitHub release asset) when opening GitHub workspaces."
    env_or_flag = "VITE_AEL_WASM_URL"
    set_at = "compile"
}

ael.Invariant("strict_zod_schema_parity") {
    title = "UI Zod schemas stay in strict lockstep with Rust reports and Rules"
    statement = "`ui/src/ael/schema.generated.ts` and `ui/src/ael/schemas.generated.json` match fresh `ael dev json-schema --all` and `ael doc rules --json` output, and live API/WASM responses pass strict Zod parsing."
    rationale = "Catches any silent Rust-to-TypeScript wire contract drift in `bun run --cwd ui test` before shipping."
    category = "consistency"
    scope = [ref.component("workbench_ui"), ref.component("workbench_tooling")]
}

ael.Invariant("lazy_wasm_worker_loading") {
    title = "Browser WASM compiler loads lazily only for GitHub workspaces"
    statement = "Local `ael serve` and static showcase workspaces never spawn the WASI Web Worker or download `ael-wasm.wasm`; the worker initializes only when navigating to a GitHub workspace."
    rationale = "Keeps initial System Map load fast and avoids downloading multi-megabyte WebAssembly binaries when browsing local or pre-rendered workspaces."
    category = "consistency"
    scope = [ref.component("workbench_ui")]
}

ael.Invariant("static_demo_host_path_redaction") {
    title = "Static Workbench demo exports redact all local host filesystem paths"
    statement = "`export-static-demo.mjs` strips repo roots, home/data/temp directory prefixes, and temporary revision checkout paths before writing public Pages JSON snapshots."
    rationale = "Prevents developer usernames and CI runner filesystem layouts from leaking into published GitHub Pages artifacts."
    category = "security"
    scope = [ref.component("workbench_tooling")]
}

ext.AelOp(ref.component("workbench_ui"), "fetch_workbench_query") {
    title = "Fetch Workbench query"
    statement = "Dispatches TanStack Query requests across live `/api/w/*` HTTP, pre-exported static demo JSON, or compiled in-memory GitHub `WasmBundle` snapshots and validates every payload with strict Zod schemas."
    runtime_context = "wasi_browser"
    determinism = "io_bounded"
    wasi_compatible = True
    reads = [ref.component("workbench_ui").state("wasm_bundle_cache")]
    effects = { has = ["io"] }
    preserves = [ref.invariant("strict_zod_schema_parity")]
}

ext.AelOp(ref.component("workbench_ui"), "load_github_wasm_bundle") {
    title = "Load GitHub WASI bundle"
    statement = "Downloads `.ael/` files for a GitHub `owner/repo@ref`, lazily spawns `wasm.worker.ts`, executes `ael-wasm.wasm` through `browser_wasi_shim`, and validates the resulting `WasmBundle`."
    runtime_context = "wasi_browser"
    determinism = "io_bounded"
    wasi_compatible = True
    writes = [ref.component("workbench_ui").state("wasm_bundle_cache")]
    effects = { has = ["io"] }
    preserves = [
        ref.invariant("lazy_wasm_worker_loading")
        ref.invariant("strict_zod_schema_parity")
    ]
}

ext.AelOp(ref.component("workbench_ui"), "layout_system_map") {
    title = "Compute compound System Map layout via ELK"
    statement = "Projects the compiled semantic graph into component/scope hierarchy and computes non-overlapping layered coordinates and orthogonal routed edges using `elkjs`."
    runtime_context = "wasi_browser"
    determinism = "deterministic"
    wasi_compatible = True
    effects = { forbids = ["io"] }
}

ext.AelOp(ref.component("workbench_tooling"), "generate_zod_schemas") {
    title = "Generate strict TypeScript Zod schemas from `ael dev json-schema`"
    statement = "Invokes the freshly built `ael` binary (`ael dev json-schema --all`), verifies the binary is newer than Rust sources, and writes `ui/src/ael/schema.generated.ts` and `schemas.generated.json`."
    runtime_context = "cli_wrapper"
    determinism = "deterministic"
    effects = { has = ["io", "blocking"] }
    preserves = [ref.invariant("strict_zod_schema_parity")]
}

ext.AelOp(ref.component("workbench_tooling"), "export_static_demo") {
    title = "Export sanitized static Workbench demo snapshots"
    statement = "Boots `ael serve --api-only`, captures graph/map/check/context/contract/source endpoints for showcase workspaces, redacts all local host paths via `sanitize`, and stages static Pages JSON."
    runtime_context = "cli_wrapper"
    determinism = "io_bounded"
    trust_boundary = "path_redaction"
    fail_closed_behavior = "Rewrites every absolute host/tempdir path matching `hostPath` to `[local path]` or repo-relative paths across all keys and values before writing public artifacts."
    effects = { has = ["io", "blocking"] }
    preserves = [ref.invariant("static_demo_host_path_redaction")]
}

ael.Decision("deferred_zod_for_initial_map") {
    title = "Three-transport Workbench adapter with strict generated schemas"
    statement = "Route all Workbench UI views through a single query client (`ui/src/ael/api.ts`) supporting live HTTP, static Pages snapshots, and lazy in-browser WASI while validating against schemas generated directly from Rust."
    rationale = "Allows the exact same React UI components to run locally in `ael serve`, statically on GitHub Pages, and live against any GitHub repo at `ael.sh/w/gh/...` without maintaining three UIs."
    governs = [ref.component("workbench_ui"), ref.component("workbench_tooling")]
    rejected_alternatives = {
        hand_written_typescript_types = "Silently drifts from Rust serde output whenever report fields or Rule slugs change."
    }
}

# Code & Verifier Bindings

impl.Bind(ref.component("workbench_ui").state("wasm_bundle_cache")) {
    code = [impl.symbol("bundleCache", file = "ui/src/ael/wasm.ts")]
}

impl.Bind(ref.component("workbench_ui").operation("fetch_workbench_query")) {
    code = [impl.symbol("getJson", file = "ui/src/ael/api.ts")]
    verified_by = [
        impl.file("ui/src/ael/schema.test.ts")
        impl.file("ui/e2e/smoke.spec.ts")
        impl.file("ui/e2e/app.spec.ts")
    ]
}

impl.Bind(ref.component("workbench_ui").operation("load_github_wasm_bundle")) {
    code = [
        impl.symbol("loadGithubWasmBundle", file = "ui/src/ael/wasm.ts")
        impl.symbol("runWasmCompiler", file = "ui/src/ael/wasiRunner.ts")
    ]
    verified_by = [impl.file("ui/src/ael/wasm.test.ts")]
}

impl.Bind(ref.component("workbench_ui").operation("layout_system_map")) {
    code = [impl.symbol("layoutAtlas", file = "ui/src/atlas/elk.ts")]
    verified_by = [
        impl.file("ui/src/atlas/elk.test.ts")
        impl.file("ui/src/atlas/projection.test.ts")
    ]
}

impl.Bind(ref.component("workbench_tooling").operation("generate_zod_schemas")) {
    code = [impl.symbol("generateSchemas", file = "ui/scripts/gen-schema.ts")]
    verified_by = [impl.file("ui/src/ael/schema.test.ts")]
}

impl.Bind(ref.component("workbench_tooling").operation("export_static_demo")) {
    code = [
        impl.symbol("sanitize", file = "ui/scripts/export-static-demo.mjs")
        impl.symbol("exportWorkspace", file = "ui/scripts/export-static-demo.mjs")
    ]
    verified_by = [impl.file("ui/e2e/pages.spec.ts")]
}

impl.Bind(ref.invariant("strict_zod_schema_parity")) {
    verified_by = [impl.file("ui/src/ael/schema.test.ts")]
}

impl.Bind(ref.invariant("lazy_wasm_worker_loading")) {
    verified_by = [impl.file("ui/src/ael/wasm.test.ts")]
}

impl.Bind(ref.invariant("static_demo_host_path_redaction")) {
    verified_by = [impl.file("ui/e2e/pages.spec.ts")]
}
