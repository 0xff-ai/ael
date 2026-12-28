import ael
import ael.impl
import ael.ref
import ext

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

ael.Operation(ref.Component("ael_cli"), "dispatch_cli") {
    title = "Dispatch CLI requests"
    statement = "Routes commands to local or daemon execution and translates reports into human or machine output and exit status."
    exposed_on = ref.Interface("command_line")
    calls = [
        ref.Component("ael_engine").operation("run_check")
        ref.Component("ael_engine").operation("record_pins")
        ref.Component("ael_engine").operation("edit_contracts")
        ref.Component("ael_engine").operation("project_context")
        ref.Component("ael_engine").operation("explain_history")
        ref.Component("ael_engine").operation("compare_revisions")
        ref.Component("ael_engine").operation("survey_repository")
        ref.Component("ael_engine").operation("vet_boundaries")
    ]
    effects = ["io"]
    errors = {partial_batch = "Mixed successes and failures in a batch return exit four. Inspect each item before retrying."}
    satisfies = [ref.Requirement("deterministic_verification"), ref.Requirement("edit_guidance")]
}

impl.Bind(ref.Component("ael_cli").operation("dispatch_cli")) {
    code = [
        impl.Symbol("main::main")
        impl.Symbol("dispatch")
        impl.Symbol("configure_rayon")
    ]
    verifiers = [
        impl.Symbol("cli_and_daemon_verdict_parity_with_and_without_acceptance")
        impl.Symbol("default_rayon_threads_caps_cli_and_daemon_parallelism")
    ]
    gaps = [impl.Gap {reason = "Equal verdicts and counts could mask different diagnostics or an incorrect partial batch status."}]
}

ael.Operation(ref.Component("ael_cli"), "setup_workspace") {
    title = "Initialize a workspace"
    statement = "Initializes a missing workspace scaffold under a lock, leaves an existing workspace untouched and installs agent skills for a repository."
    exposed_on = ref.Interface("command_line")
    effects = ["io"]
    description = "Setup writes no declarations or pins: the coding agent authors the first specification. Repositories that only want the skills use the skill installer instead."
    errors = {initialization = "Roll back files created by the failed initialization. Resolve the cause and retry. Previously existing files must survive."}
    satisfies = [ref.Requirement("author_workspace")]
}

impl.Bind(ref.Component("ael_cli").operation("setup_workspace")) {
    code = [impl.Symbol("with_setup_workspace"), impl.Symbol("initialize_setup")]
    verifiers = [
        impl.Symbol("setup_non_interactive_defaults_to_authoring_with_an_agent")
        impl.Symbol("setup_rolls_back_init_writes_in_a_preexisting_directory")
        impl.Symbol("setup_removes_a_workspace_it_created_when_initialization_fails")
    ]
    gaps = [impl.Gap {reason = "Initialization rollback does not establish atomicity for later skill and hook installation."}]
}

ael.Invariant("local_hooks") {
    title = "Local hook execution"
    category = "consistency"
    statement = "Agent hooks run without starting a background daemon."
    holds_in = [ext.Regime {daemon = ["disabled"]}]
    scope = [ref.Component("ael_cli")]
}

impl.Bind(ref.Invariant("local_hooks")) {
    verifiers = [impl.Symbol("claude_hook_no_daemon_and_missing_spec_never_spawn_daemon")]
    gaps = [impl.Gap {reason = "Claude session, edit and stop events do not prove that the other agent adapters honor the same override."}]
}

ael.Operation(ref.Component("ael_cli"), "enforce_agent_and_git_hooks") {
    title = "Enforce edit and commit hooks"
    statement = "Agent hooks report violations during a session and the Git hook checks the staged tree before commit."
    exposed_on = ref.Interface("command_line")
    calls = [ref.Component("ael_engine").operation("run_check")]
    effects = ["io"]
    errors = {staged_violation = "Reject the commit while preserving staged and unstaged work. Correct the staged content before retrying."}
    preserves = [ref.Invariant("local_hooks")]
    satisfies = [ref.Requirement("agent_feedback")]
}

impl.Bind(ref.Component("ael_cli").operation("enforce_agent_and_git_hooks")) {
    code = [impl.Symbol("run_agent_hook"), impl.Symbol("GIT_SCRIPT")]
    verifiers = [
        impl.Symbol("installed_claude_hook_commands_deliver_map_and_block_forbidden_import")
        impl.Symbol("commit_rejects_staged_violation_with_clean_worktree")
    ]
    gaps = [impl.Gap {reason = "A Claude invocation and a rejected commit do not establish repeated stop behavior or Pi feedback delivery."}]
}

ael.Operation(ref.Component("ael_cli"), "serve_uds_daemon") {
    title = "Serve local commands"
    statement = "Acquires a worktree-specific daemon, reuses engine state across local calls and removes the endpoint on orderly shutdown."
    exposed_on = ref.Interface("local_control")
    description = "Startup is serialized. The client compares executable identity before reusing a background daemon. Runtime metadata stays outside the compiler's generated directory."
    calls = [
        ref.Component("ael_engine").operation("run_check")
        ref.Component("ael_engine").operation("record_pins")
        ref.Component("ael_engine").operation("edit_contracts")
        ref.Component("ael_engine").operation("project_context")
        ref.Component("ael_engine").operation("explain_history")
        ref.Component("ael_engine").operation("compare_revisions")
    ]
    effects = ["io"]
    satisfies = [ref.Requirement("interactive_queries")]
}

impl.Bind(ref.Component("ael_cli").operation("serve_uds_daemon")) {
    code = [impl.Symbol("acquire_daemon"), impl.Symbol("run_daemon"), impl.Symbol("build_uds_router")]
    verifiers = [impl.Symbol("per_worktree_daemon_auto_starts_serves_cli_and_stops_cleanly")]
    gaps = [impl.Gap {reason = "One worktree cannot expose accidental sharing between two linked worktrees."}]
}

ael.Invariant("read_only_http") {
    title = "Read-only Workbench access"
    category = "security"
    statement = "Workbench HTTP requests cannot invoke local control operations or read source outside the selected workspace."
    scope = [ref.Component("ael_cli")]
}

impl.Bind(ref.Invariant("read_only_http")) {
    verifiers = [impl.Symbol("ael_ui_http_api_serves_reports_relativizes_paths_and_enforces_boundaries")]
    gaps = [impl.Gap {reason = "Self-workspace requests leave cross-workspace isolation and accidental exposure of new control routes incompletely checked."}]
}

ael.Operation(ref.Component("ael_cli"), "serve_workbench_http") {
    title = "Serve Workbench reports"
    statement = "Serves workspace-scoped GET requests for graph, source, check and review data with repository-relative paths."
    exposed_on = ref.Interface("workbench_reports")
    calls = [
        ref.Component("ael_engine").operation("run_check")
        ref.Component("ael_engine").operation("edit_contracts")
        ref.Component("ael_engine").operation("project_context")
        ref.Component("ael_engine").operation("explain_history")
        ref.Component("ael_engine").operation("compare_revisions")
        ref.Component("ael_engine").operation("survey_repository")
    ]
    effects = ["io"]
    errors = {untrusted_host = "Reject an untrusted Host with HTTP 403 before serving reports."}
    preserves = [ref.Invariant("read_only_http")]
    satisfies = [ref.Requirement("explore_workspace")]
}

impl.Bind(ref.Component("ael_cli").operation("serve_workbench_http")) {
    code = [impl.Symbol("build_http_router"), impl.Symbol("api_router")]
    verifiers = [impl.Symbol("http_serve_rejects_untrusted_hosts")]
    gaps = [impl.Gap {reason = "Host validation alone cannot detect incompatible report schemas or broken static asset delivery."}]
}
