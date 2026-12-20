import ael
import ael.impl
import ael.ref

ael.Interface("command_line") {
    title = "AEL commands"
    mechanism = "api"
    statement = "Humans, agents and CI select a repository and consume command output and process exit codes."
    description = "For check, zero means success, one means verification failure and three signals a protected specification change. Usage or lookup errors use two."
}

ael.Interface("local_control") {
    title = "Worktree control channel"
    mechanism = "wire"
    statement = "Local CLI clients submit typed requests and control the daemon over a Unix socket or Windows named pipe."
}

ael.Config(ref.component("ael_cli"), "no_daemon") {
    title = "Local execution override"
    statement = "The no-daemon option or AEL_NO_DAEMON selects in-process evaluation for ordinary repository commands."
    values = ["true", "false"]
    default = "false"
    set_at = "boot"
}

ael.Config(ref.component("ael_cli"), "worker_threads") {
    title = "Worker thread override"
    statement = "RAYON_NUM_THREADS overrides the bounded Rayon worker pool when set to a non-empty value."
    description = "When unset, in-process CLI indexing caps at 8 threads and the background daemon caps at half of available parallelism up to 4. Non-indexing commands and daemon-client IPC forwarding do not initialize Rayon."
    set_at = "boot"
}

impl.Bind(ref.component("ael_cli").config("worker_threads")) {
    code = [impl.symbol("runtime::configure_rayon", file = "crates/ael-cli/src/runtime.rs")]
    verified_by = [impl.symbol("default_rayon_threads_caps_cli_and_daemon_parallelism")]
}

ael.Operation(ref.component("ael_cli"), "dispatch_cli") {
    title = "Dispatch CLI requests"
    statement = "Routes commands to local or daemon execution and translates reports into human or machine output and exit status."
    interface = ref.interface("command_line")
    calls = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("record_pins")
        ref.component("ael_engine").operation("edit_contracts")
        ref.component("ael_engine").operation("project_context")
        ref.component("ael_engine").operation("explain_history")
        ref.component("ael_engine").operation("compare_revisions")
        ref.component("ael_engine").operation("survey_repository")
        ref.component("ael_engine").operation("vet_boundaries")
    ]
    effects = ["io"]
    errors = {partial_batch = "Mixed successes and failures in a batch return exit four. Inspect each item before retrying."}
    satisfies = [ref.requirement("deterministic_verification"), ref.requirement("edit_guidance")]
}

impl.Bind(ref.component("ael_cli").operation("dispatch_cli")) {
    code = [
        impl.symbol("main", file = "crates/ael-cli/src/main.rs")
        impl.symbol("dispatch", file = "crates/ael-cli/src/main.rs")
    ]
    verified_by = [impl.symbol("cli_and_daemon_verdict_parity_with_and_without_acceptance")]
    unverified = [impl.Gap {reason = "Equal verdicts and counts could mask different diagnostics or an incorrect partial batch status."}]
}

ael.Operation(ref.component("ael_cli"), "setup_workspace") {
    title = "Initialize a workspace"
    statement = "Initializes a missing workspace scaffold under a lock, leaves an existing workspace untouched and installs agent skills for a repository."
    interface = ref.interface("command_line")
    effects = ["io"]
    description = "Setup writes no declarations or pins: the coding agent authors the first specification. Repositories that only want the skills use the skill installer instead."
    errors = {initialization = "Roll back files created by the failed initialization. Resolve the cause and retry. Previously existing files must survive."}
    satisfies = [ref.requirement("author_workspace")]
}

impl.Bind(ref.component("ael_cli").operation("setup_workspace")) {
    code = [impl.symbol("with_setup_workspace"), impl.symbol("initialize_setup")]
    verified_by = [
        impl.symbol("setup_non_interactive_defaults_to_authoring_with_an_agent")
        impl.symbol("setup_rolls_back_init_writes_in_a_preexisting_directory")
        impl.symbol("setup_removes_a_workspace_it_created_when_initialization_fails")
    ]
    unverified = [impl.Gap {reason = "Initialization rollback does not establish atomicity for later skill and hook installation."}]
}

ael.Invariant("local_hooks") {
    title = "Local hook execution"
    category = "consistency"
    statement = "Agent hooks run without starting a background daemon when the operator disables daemon use."
    when = [ael.ConfigGate {config = ref.component("ael_cli").config("no_daemon"), any_of = ["true"]}]
    scope = [ref.component("ael_cli")]
}

impl.Bind(ref.invariant("local_hooks")) {
    verified_by = [impl.symbol("claude_hook_no_daemon_and_missing_spec_never_spawn_daemon")]
    unverified = [impl.Gap {reason = "Claude session, edit and stop events do not prove that the other agent adapters honor the same override."}]
}

ael.Operation(ref.component("ael_cli"), "enforce_agent_and_git_hooks") {
    title = "Enforce edit and commit hooks"
    statement = "Agent hooks report violations during a session and the Git hook checks the staged tree before commit."
    interface = ref.interface("command_line")
    calls = [ref.component("ael_engine").operation("run_check")]
    effects = ["io"]
    errors = {staged_violation = "Reject the commit while preserving staged and unstaged work. Correct the staged content before retrying."}
    preserves = [ref.invariant("local_hooks")]
    satisfies = [ref.requirement("agent_feedback")]
}

impl.Bind(ref.component("ael_cli").operation("enforce_agent_and_git_hooks")) {
    code = [impl.symbol("run_agent_hook"), impl.symbol("GIT_SCRIPT")]
    verified_by = [
        impl.symbol("installed_claude_hook_commands_deliver_map_and_block_forbidden_import")
        impl.symbol("commit_rejects_staged_violation_with_clean_worktree")
    ]
    unverified = [impl.Gap {reason = "A Claude invocation and a rejected commit do not establish repeated stop behavior or Pi feedback delivery."}]
}

ael.Operation(ref.component("ael_cli"), "serve_uds_daemon") {
    title = "Serve local commands"
    statement = "Acquires a worktree-specific daemon, reuses engine state across local calls and removes the endpoint on orderly shutdown."
    interface = ref.interface("local_control")
    description = "Startup is serialized. The client compares executable identity before reusing a background daemon. Runtime metadata stays outside the compiler's generated directory."
    calls = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("record_pins")
        ref.component("ael_engine").operation("edit_contracts")
        ref.component("ael_engine").operation("project_context")
        ref.component("ael_engine").operation("explain_history")
        ref.component("ael_engine").operation("compare_revisions")
    ]
    effects = ["io"]
    satisfies = [ref.requirement("interactive_queries")]
}

impl.Bind(ref.component("ael_cli").operation("serve_uds_daemon")) {
    code = [impl.symbol("acquire_daemon"), impl.symbol("run_daemon"), impl.symbol("build_uds_router")]
    verified_by = [impl.symbol("per_worktree_daemon_auto_starts_serves_cli_and_stops_cleanly")]
    unverified = [impl.Gap {reason = "One worktree cannot expose accidental sharing between two linked worktrees."}]
}

ael.Invariant("read_only_http") {
    title = "Read-only Workbench access"
    category = "security"
    statement = "Workbench HTTP requests cannot invoke local control operations or read source outside the selected workspace."
    scope = [ref.component("ael_cli")]
}

impl.Bind(ref.invariant("read_only_http")) {
    verified_by = [impl.symbol("ael_ui_http_api_serves_reports_relativizes_paths_and_enforces_boundaries")]
    unverified = [impl.Gap {reason = "Self-workspace requests leave cross-workspace isolation and accidental exposure of new control routes incompletely checked."}]
}

ael.Operation(ref.component("ael_cli"), "serve_workbench_http") {
    title = "Serve Workbench reports"
    statement = "Serves workspace-scoped GET requests for graph, source, check and review data with repository-relative paths."
    interface = ref.interface("workbench_reports")
    calls = [
        ref.component("ael_engine").operation("run_check")
        ref.component("ael_engine").operation("edit_contracts")
        ref.component("ael_engine").operation("project_context")
        ref.component("ael_engine").operation("explain_history")
        ref.component("ael_engine").operation("compare_revisions")
        ref.component("ael_engine").operation("survey_repository")
    ]
    effects = ["io"]
    errors = {untrusted_host = "Reject an untrusted Host with HTTP 403 before serving reports."}
    preserves = [ref.invariant("read_only_http")]
    satisfies = [ref.requirement("explore_workspace")]
}

impl.Bind(ref.component("ael_cli").operation("serve_workbench_http")) {
    code = [impl.symbol("build_http_router"), impl.symbol("api_router")]
    verified_by = [impl.symbol("http_serve_rejects_untrusted_hosts")]
    unverified = [impl.Gap {reason = "Host validation alone cannot detect incompatible report schemas or broken static asset delivery."}]
}
