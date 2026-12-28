import ael
import ael.impl
import ael.ref

ael.Interface("workbench_reports") {
    title = "Workbench report schemas"
    mechanism = "format"
    statement = "Live and static readers consume typed reports keyed by workspace, canonical entity key and repository-relative file path."
    compatibility = "Keep the Rust report registry, generated TypeScript validators and WASI projection aligned."
    description = "Static bundles can omit observed import evidence. Consumers distinguish an unavailable analysis phase from a successful phase with no findings."
}

ael.Invariant("honest_snapshot") {
    title = "Explicit evidence limits"
    category = "consistency"
    statement = "Spec-only reports mark native drift and code checks inapplicable and leave observed import evidence absent."
    scope = [ref.Component("ael_wasm")]
    binds = [
        impl.Bind {
            verifiers = [
                impl.Symbol("wasm_bundle_matches_every_registered_workbench_schema")
                impl.Symbol("file_contract_keeps_explicit_symbol_bindings_without_claiming_source_resolution")
            ]
            gaps = [impl.Gap {reason = "The schema fixture checks the drift phase explicitly but could miss an incorrect code-boundary phase value."}]
        }
    ]
}

ael.Operation("compile_bundle") {
    owner = ref.Component("ael_wasm")
    title = "Compile a Workbench bundle"
    statement = "Projects the typed workspace into reports, per-entity context and file snapshots using only the supplied spec and revision metadata."
    exposed_on = ref.Interface("workbench_reports")
    calls = [ref.Operation("load_workspace")]
    errors = {load_failed = "An absent or unreadable workspace prevents bundle creation. Inspect graph diagnostics for recoverable package errors."}
    preserves = [ref.Invariant("honest_snapshot")]
    satisfies = [ref.Requirement("explore_workspace")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("build_workbench_bundle"), impl.Symbol("build_bundle")]
            verifiers = [
                impl.Symbol("parity_unrelated_owners_contribute_both_dependencies")
                impl.Symbol("context_matches_native_inclusive_footprints_and_gates")
                impl.Symbol("wasm_bundle_compiles_repo_self_model_cleanly")
            ]
            gaps = [impl.Gap {reason = "Native comparisons exercise selected reports and do not exercise transfer through the browser worker."}]
        }
    ]
}

ael.State("bundle_cache") {
    owner = ref.Component("workspace_data")
    title = "Browser bundle cache"
    statement = "The browser shares one pending or resolved compilation promise per GitHub workspace identifier."
    description = "Failure removes the entry so another request can retry. A different commit receives a different workspace key."
    guarantees = {
        durability = "None. Lost when the page closes or reloads."
        isolation = "Concurrent requests for the same workspace share one result, and each sees a complete bundle or an error."
    }
}

ael.Operation("load_github_workspace") {
    owner = ref.Component("workspace_data")
    title = "Load a GitHub workspace"
    statement = "Fetches a revision's specification, delegates compilation to a worker and validates the returned bundle before exposing it."
    reads = [ref.State("bundle_cache")]
    writes = [ref.State("bundle_cache")]
    effects = ["io"]
    errors = {
        truncated_tree = "Refuse a truncated listing even if it includes the manifest. Compiling it could silently omit packages."
        worker_failure = "Reject pending requests, retire the failed worker and let a later request create a fresh worker."
    }
    satisfies = [ref.Requirement("explore_workspace")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("fetchGithubSpecFiles"), impl.Symbol("loadGithubWasmBundle")]
            verifiers = [impl.Symbol("github_spec_tree::refuses_a_truncated_tree_even_when_it_lists_ael_kcl_mod")]
            gaps = [impl.Gap {reason = "The fetch fixture cannot detect duplicate compilations, stale rejected promises or a failed worker reused on retry."}]
        }
    ]
}

ael.Operation("navigate") {
    owner = ref.Component("workbench")
    title = "Navigate the Workbench"
    preserves = [ref.Invariant("selection_survives_navigation")]
    statement = "Resolves the workspace and subject from the URL and carries entity selection between system views."
    satisfies = [ref.Requirement("explore_workspace")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("createWorkbenchRouter")]
            verifiers = [
                impl.Symbol("workspace_switcher::derives_the_active_workspace_from_the_route_not_the_served_pathname")
            ]
            gaps = [impl.Gap {reason = "Retaining the selection in the URL does not establish that the selected entity scrolls into view."}]
        }
    ]
}

ael.Flow("browser_compilation") {
    title = "Browse a GitHub revision"
    mode = "pipeline"
    trigger = "A reader opens a GitHub workspace in a static deployment."
    statement = "A commit-specific workspace becomes navigable after the browser obtains and validates a spec-only bundle."
    steps = [
        ael.Step {action = "Resolve the requested ref to a commit and construct the workspace ID."}
        ael.Step {run = ref.Operation("load_github_workspace"), action = "Reuse the workspace promise or fetch the specification for a cache miss."}
        ael.Step {run = ref.Operation("compile_bundle"), action = "On a miss, compile in the worker and return the bundle for schema validation."}
        ael.Step {run = ref.Operation("navigate"), action = "Display the requested subject from the validated workspace graph."}
    ]
    satisfies = [ref.Requirement("explore_workspace")]
}

ael.Invariant("selection_survives_navigation") {
    title = "Preserve the reading position"
    category = "consistency"
    statement = "Switching between graph, document and spec views preserves the selected entity key in the URL."
    scope = [ref.Component("workbench")]
    binds = [
        impl.Bind {
            verifiers = [impl.Symbol("at_selection_survives_switching_between_system_views")]
            gaps = [impl.Gap {reason = "The engine component journey does not cover nested operation keys or navigation through browser history."}]
        }
    ]
}

ael.Decision("browser_report_boundary") {
    title = "Use reports in browser views"
    statement = "Workbench views consume validated reports and delegate repository access and compilation to the server or browser worker."
    rationale = "The same views run from a static site where no native repository, Node filesystem or subprocess API is available."
    affects = [ref.Component("workbench"), ref.Component("workspace_data")]
    motivated_by = [ref.Requirement("explore_workspace"), ref.Requirement("portable_compilation")]
}
