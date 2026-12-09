"""ael-mcp & ael-cli — Stdio MCP server, read-only for `.ael/` unless `--architect`, (`rmcp`) and consolidated CLI binary (`ael`)."""
import ael
import ael.impl
import ael.ref

ael.Interface("mcp_stdio") {
    mechanism = "wire"
    title = "MCP stdio"
    statement = "JSON-RPC 2.0 MCP protocol over stdio (read-only `.ael/` by default; `--architect` enables spec authoring)."
    preserves = [ref.invariant("readonly_spec")]
}

ael.Interface("cli") {
    mechanism = "api"
    title = "CLI"
    statement = "Command-line interface (`ael`) exposing `map`, `contract`, `inspect`, `history`, `scan`, `check`, `diff`, `init`, `lock`, `doc`, `mcp`, and `serve` with exit code `3` when `.ael/` differs from the base and the change was not accepted."
}

ael.Interface("daemon_http") {
    mechanism = "wire"
    title = "Daemon HTTP"
    statement = "Per-worktree warm server (`ael serve`) exposing CLI RPC over Unix domain sockets and read-only `/api/*` JSON + SPA static assets over HTTP (with optional `--tailscale` HTTPS)."
}

ael.Component("ael_mcp") {
    title = "AEL MCP"
    statement  = "Stdio MCP server built on `rmcp`, enforcing `model/readonly-spec` unless started with `--architect` (which adds the authoring and lock tools) and exposing `ael://doc` and `ael://doc/{+topic}` resources."
    uses       = [ref.component("ael_model"), ref.component("ael_engine"), ref.component("rmcp")]
    forbids    = [ref.component("ael_cli"), ref.component("ael_kcl"), ref.component("ael_ast"), ref.component("kcl_runtime")]
    implements = [ref.interface("mcp_stdio")]
    satisfies  = [ref.requirement("accepted_spec_changes"), ref.requirement("code_free_comprehension")]
    preserves  = [ref.invariant("readonly_spec")]
}

ael.Component("ael_cli") {
    aliases    = ["surface"]
    title = "AEL CLI"
    statement  = "Thin CLI binary (`ael`) and per-worktree warm daemon (`ael serve`) wiring subcommands and HTTP/UDS endpoints to `ael-engine` and `ael-mcp` without depending on `ael-kcl` or `ael-ast` directly."
    uses       = [ref.component("ael_model"), ref.component("ael_engine"), ref.component("ael_mcp")]
    forbids    = [ref.component("ael_kcl"), ref.component("ael_ast"), ref.component("kcl_runtime"), ref.component("tree_sitter")]
    implements = [ref.interface("cli"), ref.interface("daemon_http")]
    satisfies  = [ref.requirement("code_free_comprehension"), ref.requirement("code_drift_grounding")]
}

ael.Operation(ref.component("ael_mcp"), "serve_mcp") {
    interface = ref.interface("mcp_stdio")
    title = "Serve MCP"
    statement = "Start the stdio MCP server over `rmcp` with `--architect`-gated tool visibility (only `--architect` lists `ael_write_spec`, `ael_delete_spec`, `ael_lock`) and warm `Engine` session state."
    calls     = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("build_context")
        ref.component("ael_engine").operation("diff_revisions")
        ref.component("ael_engine").operation("build_history")
        ref.component("ael_engine").operation("mutate_spec")
        ref.component("ael_engine").operation("lock_grounding")
    ]
    effects   = ["blocking", "io"]
    satisfies = [ref.requirement("accepted_spec_changes")]
    preserves = [ref.invariant("readonly_spec")]
}

ael.Operation(ref.component("ael_cli"), "dispatch_cli") {
    interface = ref.interface("cli")
    title = "Dispatch CLI"
    statement = "Parse global flags (`--root`, `--no-daemon`) and dispatch `map`, `contract`, `inspect`, `history`, `scan`, `check`, `diff`, `init`, `lock`, `doc`, `mcp`, or `serve`."
    calls     = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("lock_grounding")
        ref.component("ael_engine").operation("diff_revisions")
        ref.component("ael_engine").operation("build_context")
        ref.component("ael_engine").operation("build_history")
        ref.component("ael_mcp").operation("serve_mcp")
    ]
    effects   = ["io"]
    satisfies = [ref.requirement("code_free_comprehension")]
}

ael.Operation(ref.component("ael_cli"), "serve_daemon") {
    interface = ref.interface("daemon_http")
    title = "Serve daemon"
    statement = "Run the per-worktree warm AEL server binding a Unix socket (`/_cli/*`, `/_daemon/*`) and optional read-only HTTP listener (`/api/*` + static UI assets) with `flock` auto-start and `binary_id` replacement."
    calls     = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("lock_grounding")
        ref.component("ael_engine").operation("diff_revisions")
        ref.component("ael_engine").operation("build_context")
        ref.component("ael_engine").operation("build_history")
    ]
    effects   = ["io"]
    satisfies = [ref.requirement("code_free_comprehension")]
}

ael.Interface("wasm_wasi") {
    mechanism = "wire"
    title = "WASM WASI"
    statement = "Pure-Rust `wasm32-wasip1` command (`ael-wasm`) compiling `.ael/` inside an in-memory WASI filesystem and emitting a schema-compliant Workbench bundle JSON to stdout without native AST or Git dependencies."
}

ael.Component("ael_wasm") {
    title = "AEL WASM"
    statement  = "Browser-target WASI spec compiler depending only on `ael-model` and `ael-kcl`, projecting compiled `.ael/` specs into full Workbench bundles without pulling in `ael-ast`, `ael-engine`, Tree-sitter, or `gix`."
    uses       = [ref.component("ael_model"), ref.component("ael_kcl")]
    forbids    = [ref.component("ael_ast"), ref.component("ael_engine"), ref.component("ael_cli"), ref.component("ael_mcp"), ref.component("tree_sitter")]
    implements = [ref.interface("wasm_wasi")]
    satisfies  = [ref.requirement("code_free_comprehension")]
}

ael.Operation(ref.component("ael_wasm"), "build_workbench_bundle") {
    interface = ref.interface("wasm_wasi")
    title = "Build Workbench bundle"
    statement = "Compile `.ael/` through `ael-kcl` and emit schema-validated graph, map, check, entity context/history, glob-matched edit contracts, and `.ael/*.k` source slices."
    effects   = ["io"]
    satisfies = [ref.requirement("code_free_comprehension")]
}

impl.Bind(ref.component("ael_mcp")) {
    owns = [impl.glob("crates/ael-mcp/src/**")]
    code = [impl.symbol("server::McpServer")]
}

impl.Bind(ref.component("ael_cli")) {
    owns = [impl.glob("crates/ael-cli/src/**")]
}

impl.Bind(ref.component("ael_mcp").operation("serve_mcp")) {
    code = [impl.symbol("server::serve_stdio_blocking")]
}

impl.Bind(ref.component("ael_cli").operation("dispatch_cli")) {
    code = [impl.symbol("main::dispatch")]
}

impl.Bind(ref.component("ael_cli").operation("serve_daemon")) {
    code = [
        impl.symbol("daemon::run_daemon_blocking")
        impl.symbol("daemon::router::build_http_router")
    ]
}

impl.Bind(ref.component("ael_wasm")) {
    owns = [impl.glob("crates/ael-wasm/src/**")]
}

impl.Bind(ref.component("ael_wasm").operation("build_workbench_bundle")) {
    code = [impl.symbol("build_workbench_bundle")]
}
