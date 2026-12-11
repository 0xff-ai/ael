import ael
import ael.impl
import ael.ref
import ext
import packs.security as security

# ---------------------------------------------------------------------------
# ael_cli (R4): CLI exit codes, UDS/HTTP Workbench daemon, hooks, setup, doctor
# ---------------------------------------------------------------------------

ext.AelContract("cli_exit_code_contract") {
    title = "Deterministic CLI Exit-Code Contract"
    statement = "Stable CLI exit codes distinguishing clean success (0), check failure (1), usage/lookup/compile error (2), unaccepted read-only spec edit (3), partial batch error (4), and internal failure (70)."
    mechanism = "api"
    contract_surface = "cli_exit_codes"
    schema_synced = False
    backwards_compat = "CI scripts, Claude Code hooks, and Git pre-commit hooks branch on exit codes 0, 1, 2, and 3; never renumber exit codes."
    preserves = [ref.invariant("cli_exit_code_table_parity")]
}

ext.AelContract("daemon_uds_rpc") {
    title = "Per-Worktree Unix Domain Socket RPC"
    statement = "JSON-over-UDS protocol (`/_daemon/*` and `CliRpc` endpoints) sharing a warm `Engine` across CLI invocations with a 32 MiB body cap and automatic `binary_id` self-restart."
    mechanism = "wire"
    contract_surface = "uds_rpc"
    schema_synced = False
    backwards_compat = "Daemon rejects stale binaries by comparing `DaemonInfo.binary_id` (version + path + size + mtime) and transparently restarts on mismatch."
    preserves = [ref.invariant("daemon_runtime_dir_isolation")]
}

ext.AelContract("workbench_http_api") {
    title = "Read-Only Localhost Workbench HTTP API"
    statement = "GET-only `/api/workspaces` and `/api/w/{ws}/*` JSON endpoints plus embedded or `--ui-dir` static SPA serving, guarded by localhost Host-header filtering and workspace path confinement."
    mechanism = "wire"
    contract_surface = "http_api"
    schema_synced = True
    sync_gate = "ui/src/ael/schema.test.ts and ui/e2e/smoke.spec.ts"
    backwards_compat = "All `/api/w/*` payloads match `ael schema --all` closed Draft 2020-12 schemas and strip host tempdirs before returning."
    preserves = [ref.invariant("http_localhost_and_path_guard")]
}

ext.AelContract("agent_hook_protocol") {
    title = "Claude Code, pi and Git Pre-Commit Hook Protocol"
    statement = "Non-destructive integrations: Claude Code hooks and the pi extension handle the agent hooks (session start, post-tool-use, stop) and answer each with one hook response (block, context, or notice); Git `pre-commit` checks staged snapshots and enforces `.ael/` acceptance."
    mechanism = "plugin"
    contract_surface = "hook_protocol"
    schema_synced = False
    backwards_compat = "Managed hook blocks, the managed pi extension, and the managed skill copies carry content digests so install/uninstall preserves pre-existing user hooks, edited copies, and non-shell interpreters. `ael hook pi` prints nothing or one `{decision, message}` JSON line."
    preserves = [
        ref.invariant("hook_state_and_config_safety")
        ref.invariant("staged_index_hook_enforcement")
    ]
}

ext.AelState(ref.component("ael_cli"), "daemon_runtime_dir") {
    title = "Per-worktree daemon runtime state"
    statement = "UID-scoped `0o700` directory outside the repository (`$XDG_RUNTIME_DIR/ael/<hash>` or `$TMPDIR/ael-<uid>/<hash>`) holding `ael.sock`, `daemon.json`, and `daemon.lock`."
    form = "store"
    persistence = "disk"
    access = "owner_only"
    concurrency = "single_owner"
    fs_containment = "uid_0700_runtime"
    containment_note = "Created outside the worktree with mode `0o700` (avoiding `.ael/.gen/` pollution and POSIX 104/108-byte `sun_path` limits) and coordinated via `flock`."
    preserves = [ref.invariant("daemon_runtime_dir_isolation")]
}

ext.AelState(ref.component("ael_cli"), "hook_session_state") {
    title = "Agent hook session tracker"
    statement = "Per-session JSON file under `$XDG_STATE_HOME/ael/sessions/` tracking open `FindingId` error counts and `last_stop_blocked` across the post-tool-use and stop agent hooks of Claude Code and pi sessions."
    form = "store"
    persistence = "disk"
    access = "owner_only"
    concurrency = "mutex"
    fs_containment = "xdg_outside_worktree"
    containment_note = "Refuses any state directory resolving inside the repository worktree (including via symlinks) and opens state files with `O_NOFOLLOW` + `flock`."
    preserves = [ref.invariant("hook_state_and_config_safety")]
}

ext.AelConfig(ref.component("ael_cli"), "no_daemon_mode") {
    title = "In-process daemon bypass flag"
    statement = "Disables background per-worktree daemon spawning and evaluates CLI commands directly in process."
    env_or_flag = "AEL_NO_DAEMON / --no-daemon"
    set_at = "boot"
    default = "0"
    trust_sensitive = False
}

ext.AelConfig(ref.component("ael_cli"), "architect_session_gate") {
    title = "Human-launched architect authorization"
    statement = "Allows committed `.ael/` edits during interactive Claude Code or pi sessions or Git commits (`git -c ael.architect=true commit` / `AEL_ARCHITECT=1`)."
    env_or_flag = "AEL_ARCHITECT / git -c ael.architect=true"
    set_at = "boot"
    default = "unset"
    trust_sensitive = True
    security_note = "Accepting a `.ael/` change unlocks `model/readonly-spec` only and must still enforce `--strict` checks and every other error."
}

ael.Invariant("cli_exit_code_table_parity") {
    title = "CLI help text matches actual exit-code constants"
    statement = "`EXIT_CODES` table printed in CLI help matches the exact numeric exit codes returned by `dispatch` and validated by `clap` debug assertions."
    rationale = "Hook scripts and CI pipelines rely on exit code 3 specifically meaning unaccepted `.ael/` changes."
    category = "consistency"
    scope = [ref.component("ael_cli")]
}

ael.Invariant("daemon_runtime_dir_isolation") {
    title = "Daemon runtime files stay outside worktree with 0o700 permissions"
    statement = "Per-worktree UDS socket, lock, and metadata live in a UID-scoped `0o700` runtime directory outside `.ael/` and never accept cross-UID access."
    rationale = "Prevents local multi-user socket hijacking and keeps worktree Git status clean."
    category = "security"
    scope = [ref.component("ael_cli")]
    assumes = [ref.assumption("unix_host_enforces_nofollow_and_uid_mode")]
}

ael.Invariant("http_localhost_and_path_guard") {
    title = "Workbench HTTP server rejects non-localhost Host headers, writes, and path escapes"
    statement = "HTTP `/api/*` routes accept GET only, enforce localhost/`127.0.0.1`/`[::1]` Host headers (DNS-rebinding defense), reject contract/source paths escaping the workspace, and block symlink escapes under `--ui-dir`."
    rationale = "A malicious browser tab must not read arbitrary host files or trigger mutations against a developer's local `ael serve`."
    category = "security"
    scope = [ref.component("ael_cli")]
    assumes = [ref.assumption("unix_host_enforces_nofollow_and_uid_mode")]
}

ael.Invariant("hook_state_and_config_safety") {
    title = "Hook state and config installation defend against symlinks and in-repo tampering"
    statement = "Hook session state rejects paths inside the worktree (even through symlinks), and hook installation writes `.claude/`, `.pi/` and `.git/hooks/` using directory-fd `O_NOFOLLOW` + atomic `renameat`."
    rationale = "Prevents an agent editing the worktree from forging hook session state or redirecting hook installation outside `.git/hooks/`."
    category = "security"
    scope = [ref.component("ael_cli")]
    assumes = [ref.assumption("unix_host_enforces_nofollow_and_uid_mode")]
}

ael.Invariant("staged_index_hook_enforcement") {
    title = "Git pre-commit hook checks staged index snapshots, not dirty worktree"
    statement = "The Git pre-commit hook materializes and checks the exact staged Git index (blocking staged violations even with a clean worktree, passing clean index with unstaged violations, and defeating checkout-filter hides)."
    rationale = "Partial staging (`git add -p`) or checkout filters must never smuggle a forbidden import or broken spec past pre-commit."
    category = "safety"
    scope = [ref.component("ael_cli")]
}

ext.AelOp(ref.component("ael_cli"), "dispatch_cli") {
    title = "Dispatch CLI command and exit codes"
    statement = "Parses CLI arguments, routes read/check/lock commands through the per-worktree UDS daemon or local `Engine`, handles interactive spec-change acceptance, and maps outcomes to stable exit codes."
    interface = ref.interface("cli_exit_code_contract")
    runtime_context = "daemon_async"
    determinism = "io_bounded"
    exit_codes = [0, 1, 2, 3, 4, 70]
    calls = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("write_lockfile")
        ref.component("ael_engine").operation("project_edit_contracts")
        ref.component("ael_engine").operation("reconcile_workspace")
        ref.component("ael_engine").operation("compute_diff")
        ref.component("ael_engine").operation("build_context_envelope")
    ]
    effects = { has = ["io", "blocking"] }
    preserves = [ref.invariant("cli_exit_code_table_parity")]
}

ext.AelOp(ref.component("ael_cli"), "serve_workbench_http") {
    title = "Serve read-only Workbench HTTP API and embedded SPA"
    statement = "Runs the Axum HTTP server (`ael serve`) with localhost Host-header middleware, GET-only `/api/w/*` handlers backed by split `general`/`check` Engine slots, and embedded or `--ui-dir` SPA assets."
    interface = ref.interface("workbench_http_api")
    runtime_context = "daemon_async"
    determinism = "io_bounded"
    trust_boundary = "host_header_csrf"
    fail_closed_behavior = "Rejects non-localhost Host headers, non-GET HTTP methods, out-of-workspace file paths, and symlink escapes under `--ui-dir` with 4xx errors."
    reads = [ref.component("ael_cli").state("daemon_runtime_dir")]
    calls = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("project_edit_contracts")
        ref.component("ael_engine").operation("compute_diff")
        ref.component("ael_engine").operation("build_context_envelope")
    ]
    effects = { has = ["io"] }
    preserves = [
        ref.invariant("http_localhost_and_path_guard")
        ref.invariant("daemon_runtime_dir_isolation")
    ]
}

ext.AelOp(ref.component("ael_cli"), "serve_uds_daemon") {
    title = "Serve per-worktree UDS CLI RPC daemon"
    statement = "Binds `ael.sock` inside the `0o700` runtime directory under an exclusive `flock`, serves `CliRpc` requests up to 32 MiB, and shuts down after idle timeout (`DEFAULT_IDLE_SECS = 900`)."
    interface = ref.interface("daemon_uds_rpc")
    runtime_context = "daemon_async"
    determinism = "io_bounded"
    trust_boundary = "symlink_containment"
    fail_closed_behavior = "Enforces `0o700` runtime directory permissions, replaces stale binary_id daemons cleanly, and falls back to local Engine if UDS is unavailable."
    writes = [ref.component("ael_cli").state("daemon_runtime_dir")]
    calls = [ref.component("ael_engine").operation("run_check")]
    effects = { has = ["io"] }
    preserves = [ref.invariant("daemon_runtime_dir_isolation")]
}

ext.AelOp(ref.component("ael_cli"), "enforce_agent_and_git_hooks") {
    title = "Enforce Claude Code, pi and Git pre-commit hooks"
    statement = "Handles the Claude Code and pi agent hooks (session start, post-tool-use, stop) against XDG session state, installs the managed pi extension and, in a project, the pi copy of the `ael` skill, and installs/manages staged-snapshot Git `pre-commit` hooks using directory-fd atomic writes."
    interface = ref.interface("agent_hook_protocol")
    runtime_context = "hook_gate"
    determinism = "io_bounded"
    trust_boundary = "hook_escape"
    fail_closed_behavior = "Blocks a first agent stop while AEL errors remain open (not a stop after a blocked stop, which only notifies), rejects worktree-internal hook state paths, and fails Git commits on staged violations or unaccepted `.ael/` changes."
    reads = [ref.component("ael_cli").state("hook_session_state")]
    writes = [ref.component("ael_cli").state("hook_session_state")]
    calls = [ref.component("ael_engine").operation("run_check")]
    effects = { has = ["io", "blocking"] }
    preserves = [
        ref.invariant("hook_state_and_config_safety")
        ref.invariant("staged_index_hook_enforcement")
    ]
}

ext.AelOp(ref.component("ael_cli"), "run_interactive_setup") {
    title = "Interactive repository setup wizard"
    statement = "Inspects repository layout, initializes `.ael/kcl.mod` with auto-ignores, previews every file before writing, installs the universal, Claude, or pi agent skill (the pi copy in place of the universal one when it detects pi), and prints a ready-to-paste onboarding prompt."
    interface = ref.interface("agent_hook_protocol")
    runtime_context = "hook_gate"
    determinism = "external_state"
    effects = { has = ["io", "blocking"] }
    post = [
        "Nothing is written to disk until the user explicitly confirms."
        "Pre-existing `.ael/` workspaces and hooks are preserved."
    ]
}

ael.Decision("separate_uds_and_readonly_http") {
    title = "Separate privileged UDS CLI socket from read-only localhost HTTP"
    statement = "Expose mutating/control RPCs (`ael lock`, `/_daemon/shutdown`) exclusively over a `0o700` Unix domain socket while restricting the browser-reachable TCP HTTP listener strictly to GET requests with localhost Host-header validation."
    rationale = "Browsers cannot connect to Unix domain sockets; keeping HTTP strictly read-only and localhost-guarded eliminates CSRF and DNS-rebinding mutation attacks."
    governs = [ref.component("ael_cli")]
    rejected_alternatives = {
        single_http_listener_for_all = "Exposing shutdown or lock endpoints over localhost HTTP lets any browser tab trigger mutations via CSRF or DNS rebinding."
    }
}

ael.Decision("pi_extension_as_managed_file") {
    title = "`ael hook install pi` writes the extension source as a managed file"
    statement = "Install writes the complete pi extension, embedded in the `ael` binary, to `.pi/extensions/ael.ts` (or the pi agent directory with `--global`), with `--bin` and `--base` on one install line and a content digest that marks it as managed."
    rationale = "The file works offline and before a release is published, pins the binary with `--bin` like the Claude Code and Git hooks, and lets status, upgrade, and uninstall recognize an edited copy and leave it intact."
    governs = [ref.component("ael_cli")]
    rejected_alternatives = {
        settings_package_entry = "An `npm:@0xff-ai/ael@<version>` entry in `.pi/settings.json` makes pi download the package and its native binary per project, cannot honor `--bin`, and cannot be tested before the version is published. `pi install npm:@0xff-ai/ael` stays available as a personal install."
    }
}

ael.Decision("pi_skill_in_place_of_universal_skill") {
    title = "pi gets its own managed copy of the `ael` skill"
    statement = "A project `ael hook install pi` writes the embedded `ael` skill to `.pi/skills/ael/SKILL.md` under the same managed-file rules as the Claude Code skill, and `ael setup` writes that copy in place of `.agents/skills/ael/SKILL.md` when it detects pi. A `--global` install writes no skill, and `ael setup --skills all` writes every copy."
    rationale = "pi loads `.agents/skills/` and `.pi/skills/` and reports a name collision for two skills named `ael`, and pi's global skill folder belongs to the person."
    governs = [ref.component("ael_cli")]
    rejected_alternatives = {
        universal_skill_only = "Relying on `.agents/skills/ael/SKILL.md` leaves `ael hook install pi` without the skill in repositories that never ran `ael setup`, and gives status, doctor, and uninstall no pi copy to manage."
    }
}

ael.Decision("reject_pages_demo_in_embedded_ui") {
    title = "Build-time guard rejecting GitHub Pages demo-data in embedded UI"
    statement = "Fail `crates/ael-cli/src/build.rs` compilation loudly if `ui/dist/demo-data` exists when building with `embed-ui`."
    rationale = "A static GitHub Pages build bundles exported demo workspaces into `demo-data/`; embedding it by mistake would bloat the shipped native CLI binary with stale demo JSON."
    governs = [ref.component("ael_cli")]
    rejected_alternatives = {
        silently_skip_demo_data_dir = "Silently stripping `demo-data/` leaves a static-demo-flagged JS bundle inside the native binary that fails to talk to live `/api/w/*`."
    }
}

# Security & Code/Verifier Bindings

security.Bind(ref.component("ael_cli").operation("serve_workbench_http")) {
    sanitizes = [ref.invariant("http_localhost_and_path_guard")]
}

security.Bind(ref.component("ael_cli").operation("enforce_agent_and_git_hooks")) {
    sanitizes = [ref.invariant("hook_state_and_config_safety")]
}

impl.Bind(ref.component("ael_cli").state("daemon_runtime_dir")) {
    code = [
        impl.symbol("runtime_dir_for", file = "crates/ael-cli/src/daemon/client.rs")
        impl.symbol("ensure_runtime_dir", file = "crates/ael-cli/src/daemon/client.rs")
    ]
}

impl.Bind(ref.component("ael_cli").state("hook_session_state")) {
    code = [
        impl.symbol("HookSessionState", file = "crates/ael-cli/src/hook.rs")
        impl.symbol("session_state_path", file = "crates/ael-cli/src/hook.rs")
    ]
}

impl.Bind(ref.component("ael_cli").operation("dispatch_cli")) {
    code = [impl.symbol("dispatch", file = "crates/ael-cli/src/main.rs")]
    verified_by = [
        impl.symbol("exit_code_table_is_the_help_text", file = "crates/ael-cli/src/main.rs")
        impl.symbol("clap_definition_passes_debug_assert", file = "crates/ael-cli/src/main.rs")
        impl.symbol("changed_signature_of_an_anchored_symbol_fails_until_it_is_locked", file = "crates/ael-cli/tests/doc_examples.rs")
    ]
}

impl.Bind(ref.component("ael_cli").operation("serve_workbench_http")) {
    code = [impl.symbol("guard_http_host", file = "crates/ael-cli/src/daemon/router.rs")]
    verified_by = [
        impl.symbol("http_router_rejects_contract_paths_outside_the_workspace", file = "crates/ael-cli/src/daemon/router.rs")
        impl.symbol("in_process_http_router_blocks_symlink_escape_under_ui_dir", file = "crates/ael-cli/src/daemon/router.rs")
    ]
}

impl.Bind(ref.component("ael_cli").operation("serve_uds_daemon")) {
    code = [impl.symbol("serve_uds", file = "crates/ael-cli/src/daemon/router.rs")]
    verified_by = [impl.symbol("uds_accepts_json_bodies_above_the_default_axum_limit", file = "crates/ael-cli/tests/cli_e2e.rs")]
}

impl.Bind(ref.component("ael_cli").operation("enforce_agent_and_git_hooks")) {
    code = [
        impl.symbol("handle_post_tool_use", file = "crates/ael-cli/src/hook.rs")
        impl.symbol("createAelExtension", file = "npm/ael/pi/ael.ts")
    ]
    verified_by = [
        impl.symbol("ael_architect_commit_accepts_a_valid_policy_edit", file = "crates/ael-cli/tests/hook_safety.rs")
        impl.symbol("managing_a_shared_hook_preserves_the_other_repository", file = "crates/ael-cli/tests/hook_safety.rs")
        impl.symbol("pi_hooks_block_a_forbidden_import_until_it_is_resolved", file = "crates/ael-cli/tests/pi_hook.rs")
        impl.symbol("pi_install_and_uninstall_leave_an_edited_extension_intact", file = "crates/ael-cli/tests/pi_hook.rs")
        impl.symbol("pi_install_writes_the_ael_skill_and_uninstall_prunes_its_folders", file = "crates/ael-cli/tests/pi_hook.rs")
        impl.symbol("pi_install_and_uninstall_leave_an_edited_skill_intact", file = "crates/ael-cli/tests/pi_hook.rs")
        impl.file("npm/scripts/pi-extension.test.mjs")
    ]
}

impl.Bind(ref.component("ael_cli").operation("run_interactive_setup")) {
    code = [impl.file("crates/ael-cli/src/setup.rs")]
    verified_by = [
        impl.file("crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("setup_writes_the_pi_skill_in_place_of_the_universal_skill", file = "crates/ael-cli/tests/pi_hook.rs")
        impl.symbol("setup_skills_all_writes_every_skill_location", file = "crates/ael-cli/tests/pi_hook.rs")
    ]
}

impl.Bind(ref.invariant("cli_exit_code_table_parity")) {
    verified_by = [
        impl.symbol("exit_code_table_is_the_help_text", file = "crates/ael-cli/src/main.rs")
        impl.symbol("clap_definition_passes_debug_assert", file = "crates/ael-cli/src/main.rs")
    ]
}

impl.Bind(ref.invariant("daemon_runtime_dir_isolation")) {
    verified_by = [impl.symbol("uds_accepts_json_bodies_above_the_default_axum_limit", file = "crates/ael-cli/tests/cli_e2e.rs")]
}

impl.Bind(ref.invariant("http_localhost_and_path_guard")) {
    verified_by = [
        impl.symbol("http_router_rejects_contract_paths_outside_the_workspace", file = "crates/ael-cli/src/daemon/router.rs")
        impl.symbol("in_process_http_router_blocks_symlink_escape_under_ui_dir", file = "crates/ael-cli/src/daemon/router.rs")
    ]
}

impl.Bind(ref.invariant("hook_state_and_config_safety")) {
    verified_by = [
        impl.symbol("hook_state_rejects_worktree_through_symlink", file = "crates/ael-cli/src/hook.rs")
        impl.symbol("hooks_path_outside_the_repository_is_left_intact", file = "crates/ael-cli/tests/hook_safety.rs")
    ]
}

impl.Bind(ref.invariant("staged_index_hook_enforcement")) {
    verified_by = [
        impl.symbol("commit_rejects_staged_violation_with_clean_worktree", file = "crates/ael-cli/tests/hook_safety.rs")
        impl.symbol("commit_accepts_clean_index_with_unstaged_violation", file = "crates/ael-cli/tests/hook_safety.rs")
        impl.symbol("checkout_filters_cannot_hide_a_staged_violation", file = "crates/ael-cli/tests/hook_safety.rs")
        impl.symbol("accepting_a_spec_commit_still_blocks_other_errors", file = "crates/ael-cli/tests/hook_safety.rs")
    ]
}
