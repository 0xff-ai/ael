import ael
import ael.impl
import ael.ref
import ext

# ---------------------------------------------------------------------------
# npm_distribution (R2): Cross-platform @0xff-ai/ael launcher and release stager
# ---------------------------------------------------------------------------

ael.Invariant("npm_wrapper_signal_and_exit_fidelity") {
    title = "npm wrapper preserves native exit codes and termination signals"
    statement = "`npm/ael/bin/ael.js` forwards `SIGINT`, `SIGTERM`, and `SIGHUP` to the spawned native binary without orphaning it, re-raises terminating child signals on itself, and propagates exact numeric exit codes (including 0, 1, 2, 3)."
    rationale = "Git pre-commit hooks, Claude Code hooks, and CI pipelines installed via `npm install -g @0xff-ai/ael` depend on exact exit-code and Ctrl-C parity with the native Rust binary."
    category = "safety"
    scope = [ref.component("npm_distribution")]
}

ext.AelOp(ref.component("npm_distribution"), "launch_platform_binary") {
    title = "Resolve and exec platform native binary"
    statement = "Detects macOS or glibc Linux on `arm64`/`x64`, resolves `@0xff-ai/ael-<platform>-<arch>{,-gnu}/bin/ael` via `createRequire`, spawns it with inherited stdio, and forwards signals and exit status."
    runtime_context = "cli_wrapper"
    determinism = "io_bounded"
    exit_codes = [0, 1, 2, 3, 4, 70]
    effects = { has = ["io", "blocking"] }
    preserves = [ref.invariant("npm_wrapper_signal_and_exit_fidelity")]
}

ext.AelOp(ref.component("npm_distribution"), "stage_npm_release_packages") {
    title = "Stage platform npm packages and rewrite README assets"
    statement = "Validates release semver, verifies all four platform binaries (`darwin-arm64`, `darwin-x64`, `linux-x64-gnu`, `linux-arm64-gnu`), rewrites relative `assets/` and `LICENSE` links to tag-pinned GitHub URLs, and writes `dist/npm/` tarballs."
    runtime_context = "cli_wrapper"
    determinism = "deterministic"
    effects = { has = ["io"] }
}

ael.Decision("optional_dep_platform_binaries") {
    title = "Optional-dependency platform packages instead of postinstall downloads"
    statement = "Ship native `ael` binaries via four OS/arch optionalDependencies packages (`@0xff-ai/ael-*`) resolved at runtime by a zero-dependency Node ESM shim."
    rationale = "Works with `npm --ignore-scripts`, preserves npm `--provenance` attestation per platform package, and avoids fragile postinstall download scripts."
    governs = [ref.component("npm_distribution")]
    rejected_alternatives = {
        postinstall_binary_download = "Breaks under `--ignore-scripts`, requires network access during install beyond the npm registry, and bypasses npm package integrity checks."
    }
}

ael.Decision("node_tests_use_test_mjs_suffix") {
    title = "Node tests in npm/scripts use the *.test.mjs name"
    statement = "Name Node test files in `npm/scripts` `*.test.mjs` so they match the default `**/*.test.*` test-file filter and need no explicit `[ael] ignore` entry."
    rationale = "The naming convention keeps test files out of component ownership by default, so adding or moving a test needs no spec edit."
    governs = [ref.component("npm_distribution")]
    rejected_alternatives = {
        explicit_ignore_entries = "Adding a per-file `[ael] ignore` pattern is a spec change that `ael diff` classifies as breaking."
    }
}

# Code & Verifier Bindings

impl.Bind(ref.component("npm_distribution").operation("launch_platform_binary")) {
    code = [impl.file("npm/ael/bin/ael.js")]
    verified_by = [impl.file("npm/scripts/npm-wrapper.test.mjs")]
}

impl.Bind(ref.component("npm_distribution").operation("stage_npm_release_packages")) {
    code = [impl.symbol("stage", file = "npm/scripts/stage-packages.mjs")]
    verified_by = [impl.file("npm/scripts/npm-wrapper.test.mjs")]
}

impl.Bind(ref.invariant("npm_wrapper_signal_and_exit_fidelity")) {
    verified_by = [impl.file("npm/scripts/npm-wrapper.test.mjs")]
}
