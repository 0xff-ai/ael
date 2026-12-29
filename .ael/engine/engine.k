import ael
import ael.impl
import ael.ref

ael.Interface("engine_api") {
    title = "Repository session API"
    mechanism = "api"
    statement = "Native callers use a synchronous engine rooted at one repository for queries, comparisons, checks and pin updates."
}

ael.State(ref.component("ael_engine"), "engine_session") {
    title = "Engine session"
    statement = "A session retains compiled declarations, source facts and revision snapshots for successive requests against one worktree."
    description = "Source changes refresh the index. Spec edits refresh the workspace and changed ignores also invalidate source selection. Resolve moving Git names before reusing snapshots by object ID."
    guarantees = {
        durability = "None. Lost when the process exits and rebuilt from the worktree and Git."
        isolation = "One request uses the session at a time, so none sees data that another is still refreshing."
    }
    phases = [ael.Phase("cold"), ael.Phase("loaded")]
    transitions = [
        ael.Transition {
            from = ref.phase("cold")
            to = ref.phase("loaded")
            via = [
                ref.component("ael_engine").operation("run_check")
                ref.component("ael_engine").operation("refresh_inputs")
                ref.component("ael_engine").operation("edit_contracts")
                ref.component("ael_engine").operation("project_context")
                ref.component("ael_engine").operation("record_pins")
                ref.component("ael_engine").operation("vet_boundaries")
            ]
            condition = "The first request requiring both workspace and index loads them successfully."
        }
    ]
}

impl.Bind(ref.component("ael_engine").state("engine_session")) {
    code = [impl.Symbol("Engine")]
}

ael.Operation(ref.component("ael_engine"), "refresh_inputs") {
    title = "Refresh stale inputs"
    statement = "Refreshes stale workspace and source data independently and reports which layers changed."
    exposed_on = ref.interface("engine_api")
    reads = [ref.component("ael_engine").state("engine_session")]
    writes = [ref.component("ael_engine").state("engine_session")]
    calls = [ref.component("ael_kcl").operation("load_workspace"), ref.component("ael_ast").operation("extract_and_index")]
    effects = ["io"]
    satisfies = [ref.requirement("interactive_queries")]
}

impl.Bind(ref.component("ael_engine").operation("refresh_inputs")) {
    code = [impl.Symbol("Engine::refresh_if_stale")]
    verifiers = [impl.Symbol("split_invalidation_reloads_only_stale_layers")]
}

ael.Invariant("protected_spec") {
    title = "Protected specification edits"
    category = "security"
    statement = "When the base contains a specification, unaccepted changes to protected files block a successful check."
    description = "Protection starts when the base contains an authored .k file and excludes .ael/.gen. Acceptance clears only the read-only objection."
    scope = [ref.component("ael_engine")]
}

impl.Bind(ref.invariant("protected_spec")) {
    verifiers = [
        impl.Symbol("spec_changes_against_a_base_with_ael_need_acceptance")
        impl.Symbol("accepting_a_spec_change_downgrades_nothing_else")
        impl.Symbol("spec_is_writable_when_the_base_has_no_ael")
        impl.Symbol("readonly_spec_cannot_be_bypassed_by_git_index_flags_or_untracked_config")
    ]
    gaps = [impl.Gap {reason = "A branch moving between the protection and drift stages is outside these single-revision cases."}]
}

ael.State(ref.component("ael_engine"), "pins") {
    title = "Accepted evidence hashes"
    statement = "The versioned .ael/ael.pins file stores signature, verifier and label hashes keyed by the bound entity."
    access = "owner_only"
    guarantees = {
        durability = "Pins outlive the process. A crash or power loss while they are written leaves the previous file or the new one, never part of one."
        isolation = "A reader sees the previous file or the new one, never part of one."
    }
    description = "The engine replaces this file on explicit request. Acceptance of that change belongs to the repository review process."
}

ael.Operation(ref.component("ael_engine"), "run_check") {
    title = "Run check"
    statement = "Combines graph diagnostics, source boundaries, migration rules and evidence drift into a verdict against one resolved base."
    exposed_on = ref.interface("engine_api")
    description = "Only implicit HEAD may be absent. Outstanding graph errors block code and drift phases. Strict mode counts warnings as failures. Incremental mode compares matching baseline diagnostics and reports known counts separately."
    calls = [
        ref.component("ael_kcl").operation("load_workspace")
        ref.component("ael_ast").operation("extract_and_index")
        ref.component("ael_engine").operation("evaluate_changes")
    ]
    reads = [ref.component("ael_engine").state("engine_session"), ref.component("ael_engine").state("pins")]
    writes = [ref.component("ael_engine").state("engine_session")]
    effects = ["io"]
    post = ["A returned report may contain failures. Only its verdict establishes success, and no pin is updated."]
    errors = {
        unknown_base = "An unresolved explicit revision fails the request. Correct the revision before retrying."
        protected_edit = "If the changed workspace cannot load, report the protection failure without claiming that verification ran."
    }
    satisfies = [ref.requirement("deterministic_verification")]
    preserves = [ref.invariant("protected_spec"), ref.invariant("static_evidence")]
}

impl.Bind(ref.component("ael_engine").operation("run_check")) {
    code = [
        impl.Symbol("Engine::check")
        impl.Symbol("Engine::evaluate_check_bound")
        impl.Symbol("GitRepo::check_readonly_spec_at")
        impl.Symbol("BoundWorkspace::verify_code_detailed")
        impl.Symbol("BoundWorkspace::verify_pins")
    ]
    verifiers = [
        impl.Symbol("readonly_spec_base_catches_committed_signature_drift_as_error")
        impl.Symbol("incremental_check_counts_known_findings_without_failing")
        impl.Symbol("warm_baseline_check_invalidates_when_a_change_base_ref_moves")
        impl.Symbol("cross_crate_rust_workspace_imports_trigger_arch_forbidden_dep_with_forbid_detail")
    ]
    gaps = [impl.Gap {reason = "These fixtures do not compare all diagnostics for a cold and a reused session after concurrent source and spec edits."}]
}

ael.Operation(ref.component("ael_engine"), "evaluate_changes") {
    title = "Evaluate active migrations"
    statement = "Evaluates deprecations against migration bases and records diagnostics covered by scoped rule waivers separately."
    errors = {bad_base = "An unavailable or incomplete migration base prevents a reliable freeze comparison and produces a finding."}
    satisfies = [ref.requirement("review_changes")]
}

impl.Bind(ref.component("ael_engine").operation("evaluate_changes")) {
    code = [impl.Symbol("evaluate_changes_with_base_loader")]
    verifiers = [impl.Symbol("engine_check_evaluates_active_change_freeze_and_waivers_end_to_end")]
    gaps = [impl.Gap {reason = "Waiving one rule while retaining another does not exercise overlapping waivers on several migrations."}]
}

ael.Flow("check_pipeline") {
    title = "Check pipeline"
    statement = "A native check combines compiled intent and indexed evidence before reporting which obligations fail."
    mode = "pipeline"
    trigger = "A developer, hook or CI job requests verification."
    description = "These are logical stages. The engine resolves protection first and may reuse cached stages or read source concurrently."
    steps = [
        ref.component("ael_kcl").operation("load_workspace")
        ref.component("ael_model").operation("build_and_check_graph")
        ref.component("ael_ast").operation("extract_and_index")
        ref.component("ael_engine").operation("run_check")
    ]
    satisfies = [ref.requirement("deterministic_verification")]
}

ael.Invariant("pin_preflight") {
    title = "Preserve pins on refusal"
    statement = "An incomplete workspace, broken anchor or missing verifier prevents replacement of the prior pin file."
    scope = [ref.component("ael_engine")]
}

impl.Bind(ref.invariant("pin_preflight")) {
    verifiers = [impl.Symbol("refused_pin_exits_1_and_leaves_the_pin_alone")]
    gaps = [impl.Gap {reason = "The fixture compares bytes after compiler and anchor failures but omits a missing verifier."}]
}

ael.Operation(ref.component("ael_engine"), "record_pins") {
    title = "Record accepted pins"
    statement = "Validates candidate bindings independently of old pins and atomically replaces the pin file with fresh hashes."
    exposed_on = ref.interface("engine_api")
    description = "A corrupt old file can be regenerated. Review the delta and rerun verification because preflight checks only compilation and binding resolution."
    reads = [ref.component("ael_engine").state("pins")]
    writes = [ref.component("ael_engine").state("pins"), ref.component("ael_engine").state("engine_session")]
    effects = ["io"]
    post = ["The write completed before the caller received the pin counts and delta."]
    errors = {
        refused = "Repair the specification or restore the missing declaration or verifier, then retry."
        io = "Inspect the file and permissions before retrying a failed replacement."
    }
    preserves = [ref.invariant("pin_preflight")]
    satisfies = [ref.requirement("review_changes")]
}

impl.Bind(ref.component("ael_engine").operation("record_pins")) {
    code = [
        impl.Symbol("Engine::pin")
        impl.Symbol("BoundWorkspace::verify_anchors")
        impl.Symbol("BoundWorkspace::compute_pins")
        impl.Symbol("SpecDir::write_pins")
    ]
    verifiers = [
        impl.Symbol("shared_symbol_body_edit_passes_signature_drift_dedups_and_pin_preflight")
        impl.Symbol("pin_records_signatures_verifiers_and_labels_but_no_code_bodies_or_files")
    ]
    gaps = [impl.Gap {reason = "An interrupted replacement or two simultaneous writers could escape these sequential tests."}]
}
