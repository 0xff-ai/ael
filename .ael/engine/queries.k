import ael
import ael.impl
import ael.ref

ael.Operation(ref.component("ael_engine"), "survey_repository") {
    title = "Survey repository boundaries"
    statement = "Reports build units, static imports, symbol anchors and available Git evidence even before a specification exists."
    interface = ref.interface("engine_api")
    calls = [ref.component("ael_ast").operation("extract_and_index")]
    effects = ["io"]
    writes = [ref.component("ael_engine").state("engine_session")]
    satisfies = [ref.requirement("author_workspace")]
}

impl.Bind(ref.component("ael_engine").operation("survey_repository")) {
    code = [impl.symbol("Engine::scan_report"), impl.symbol("Engine::scan_anchors_report")]
    verifiers = [impl.symbol("scan_escapes_globs_and_emits_file_anchors")]
    gaps = [impl.Gap {reason = "Escaped paths and suggested anchors do not establish completeness of commit history or build unit discovery."}]
}

ael.Operation(ref.component("ael_engine"), "challenge_spec") {
    title = "Review the specification against the implementation"
    statement = "Surfaces unbound public symbols related to modeled operations, ownership and dependency discrepancies, and missing, broken or imprecise evidence."
    interface = ref.interface("engine_api")
    description = "A missing specification counts as an empty draft. Authors can combine finding kinds and restrict the review to selected components or working-tree changes. Findings are advisory."
    effects = ["io"]
    writes = [ref.component("ael_engine").state("engine_session")]
    errors = {incomplete = "Resolve package errors before interpreting draft ownership."}
    satisfies = [ref.requirement("author_workspace")]
}

impl.Bind(ref.component("ael_engine").operation("challenge_spec")) {
    code = [impl.symbol("Engine::challenge")]
    verifiers = [impl.symbol("challenge_flags_sibling_catchall_overlap_and_uses_per_edge_precision")]
    gaps = [impl.Gap {reason = "The bound verifier covers ownership overlap and import precision. It leaves symbol and evidence findings unverified."}]
}

ael.Operation(ref.component("ael_engine"), "edit_contracts") {
    title = "Project edit contracts"
    statement = "Projects owners, inherited rules, decisions and relevant verifiers for existing and prospective repository paths."
    interface = ref.interface("engine_api")
    reads = [ref.component("ael_engine").state("pins")]
    writes = [ref.component("ael_engine").state("engine_session")]
    effects = ["io"]
    post = ["A partial corpus is marked as such. Valid paths remain usable even when another item fails."]
    errors = {outside_repo = "A path escaping the root produces a per-item error. Request a contained path instead."}
    satisfies = [ref.requirement("edit_guidance")]
}

impl.Bind(ref.component("ael_engine").operation("edit_contracts")) {
    code = [impl.symbol("Engine::edit_contracts"), impl.symbol("EditContractBatch::for_paths")]
    verifiers = [
        impl.symbol("contract_batch_keeps_prospective_files_and_isolates_escapes")
        impl.symbol("contract_keeps_only_file_local_operations_and_verifiers")
        impl.symbol("contract_partial_batch_warns_and_keeps_available_items")
    ]
    gaps = [impl.Gap {reason = "These projections could pass with a stale signature after a warm session sees a source edit."}]
}

ael.Invariant("context_projection_preserves_roots_and_invariants") {
    title = "Keep direct obligations"
    category = "consistency"
    statement = "Both essential and full context retain resolved roots and the invariants directly scoped to those roots."
    scope = [ref.component("ael_engine")]
}

impl.Bind(ref.invariant("context_projection_preserves_roots_and_invariants")) {
    verifiers = [impl.symbol("context_projection_preserves_roots_and_invariants")]
    gaps = [impl.Gap {reason = "A component and state fixture does not establish retention for every root kind."}]
}

ael.Operation(ref.component("ael_engine"), "project_context") {
    title = "Project agent context"
    statement = "Expands requested entities into scoped obligations, operation footprints and optional source snippets for coding agents."
    interface = ref.interface("engine_api")
    reads = [ref.component("ael_engine").state("pins")]
    writes = [ref.component("ael_engine").state("engine_session")]
    effects = ["io"]
    preserves = [ref.invariant("context_projection_preserves_roots_and_invariants")]
    satisfies = [ref.requirement("edit_guidance")]
}

impl.Bind(ref.component("ael_engine").operation("project_context")) {
    code = [impl.symbol("Engine::context"), impl.symbol("ContextBuilder::build")]
    verifiers = [impl.symbol("context_builds_transitive_footprints_snippets")]
    gaps = [impl.Gap {reason = "Transitive effects and snippet deduplication do not establish correct pin status for stale anchors."}]
}

ael.Operation(ref.component("ael_engine"), "explain_history") {
    title = "Explain an entity's history"
    statement = "Combines current decisions and assumptions with available Git evidence about introductions, edits and renames."
    interface = ref.interface("engine_api")
    description = "Uncommitted declarations can have live reasoning and no recorded commits. Ambiguous replacements do not establish a rename."
    effects = ["io"]
    reads = [ref.component("ael_engine").state("engine_session")]
    errors = {lookup = "An unknown or ambiguous query fails independently of other batch items. Retry with a canonical key."}
    satisfies = [ref.requirement("review_changes")]
}

impl.Bind(ref.component("ael_engine").operation("explain_history")) {
    code = [impl.symbol("Engine::history_batch"), impl.symbol("HistoryReport::build"), impl.symbol("EntityProvenanceTracer::collect")]
    verifiers = [
        impl.symbol("history_walks_renames_decisions_assumptions_and_spec_filenames")
        impl.symbol("history_leaves_ambiguous_replacements_unmatched")
        impl.symbol("history_batch_reports_partial_failure")
    ]
    gaps = [impl.Gap {reason = "A truncated clone can omit an introduction that these complete local histories always contain."}]
}

ael.Operation(ref.component("ael_engine"), "compare_revisions") {
    title = "Compare contracts and evidence"
    statement = "Compares a base with a revision or worktree and separates blocking drift from repinned changes requiring review."
    interface = ref.interface("engine_api")
    reads = [ref.component("ael_engine").state("pins")]
    writes = [ref.component("ael_engine").state("engine_session")]
    effects = ["io"]
    errors = {invalid_revision = "A missing revision or an uncompilable base prevents a reliable comparison. Repair the input and repeat the diff."}
    satisfies = [ref.requirement("review_changes")]
}

impl.Bind(ref.component("ael_engine").operation("compare_revisions")) {
    code = [impl.symbol("Engine::diff"), impl.symbol("CodeDriftComparer::diff_revisions_detailed")]
    verifiers = [
        impl.symbol("diff_lists_a_repinned_signature_as_review_required_and_an_unpinned_one_as_a_blocker")
        impl.symbol("base_protected_pin_handles_test_only_edits_fake_repin_stale_restore_and_removed_verifiers")
    ]
    gaps = [impl.Gap {reason = "Signature and verifier fixtures could miss incorrect handling of renames between two historical graphs."}]
}

ael.Flow("evidence_review") {
    title = "Review intentional drift"
    mode = "pipeline"
    statement = "A maintainer investigates drift, updates accepted hashes and reviews the resulting differences against the same trusted base."
    trigger = "A developer intentionally changes a bound signature, label or verifier."
    steps = [
        ael.Step(ref.component("ael_engine").operation("compare_revisions")) {action = "Identify affected contracts and inspect the implementation and tests."}
        "Run the relevant verifiers separately. Stop on failure or unintended drift."
        ael.Step(ref.component("ael_engine").operation("record_pins")) {action = "Record candidate evidence only after binding preflight succeeds."}
        ael.Step(ref.component("ael_engine").operation("compare_revisions")) {action = "Review every changed pin and any remaining blockers."}
        "Obtain review for protected changes and require a successful strict verification."
    ]
    satisfies = [ref.requirement("review_changes")]
}
