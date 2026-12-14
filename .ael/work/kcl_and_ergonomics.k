import ael.ref
import ext
import packs.work as work

# P1 — KCL authoring and diagnostic ergonomics

ext.WorkItem("kcl_typo_isolation_and_suggestions") {
    title = "Add near/fix suggestions and isolate single-field typos"
    statement = "Suggest close schema field names and ref.* IDs on KCL errors and prevent a single-field typo from dropping an entire .k file."
    kind = "feature"
    priority = "p1"
    status = "ready"
    area = "kcl"
    milestone = work.milestone("p1_kcl_ergonomics")
    targets = [
        ref.component("ael_kcl")
        ref.component("ael_model")
    ]
    observed = "A single field typo (statment =) drops the entire .k file with no did-you-mean hint, and misspelled ref.component(\"ael_astt\") gets no suggestion unlike symbol anchors."
}

ext.WorkItem("fix_spec_error_fix_in_code_label") {
    title = "Fix fix_in_code label on .ael/ spec errors"
    statement = "Stop printing .ael/ spec compilation and model errors under fix_in_code: so coding agents edit the spec rather than source files."
    kind = "bug"
    priority = "p1"
    status = "ready"
    area = "engine"
    milestone = work.milestone("p1_kcl_ergonomics")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    observed = "Spec compilation and model errors are printed under fix_in_code:, sending weaker models into source files instead of .ael/."
}

ext.WorkItem("align_lock_and_check_entity_counts") {
    title = "Align entity counts between ael lock and ael check"
    statement = "Report consistent entity counts across ael lock and ael check on the same spec."
    kind = "bug"
    priority = "p1"
    status = "ready"
    area = "cli"
    milestone = work.milestone("p1_kcl_ergonomics")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    observed = "On the same spec, ael lock reported 0 entities (counting only locked entities) while ael check reported 1 entities."
}

# P2 — Steady-state CLI, contract, hook, and lock ergonomics

ext.WorkItem("contract_readability_and_runnable_verifiers") {
    title = "Improve ael contract readability and runnable verifiers"
    statement = "Show component-scoped invariant statements even on anchored files, label fallback verifiers clearly, and map verified_by targets to runnable test commands."
    kind = "feature"
    priority = "p2"
    status = "proposed"
    area = "engine"
    milestone = work.milestone("p2_steady_state")
    targets = [ref.component("ael_engine")]
    motivated_by = [
        ref.requirement("per_file_edit_contracts")
        ref.invariant("context_projection_preserves_roots_and_invariants")
    ]
    observed = "Component-scoped invariant statement text is hidden whenever a file has an anchored operation (templates/contract.md:67), forcing an extra ael inspect turn."
    plan = "Infer runnable test commands for cargo test, vitest, go test, and pytest where possible, and mark component-level verifier fallbacks explicitly."
}

ext.WorkItem("dedup_decision_rationale_in_check") {
    title = "Deduplicate repeated Decision rationale blocks in ael check"
    statement = "Deduplicate repeated Decision rationale blocks in CLI ael check and pre-commit output to match Claude hook compactness."
    kind = "chore"
    priority = "p2"
    status = "proposed"
    area = "cli"
    milestone = work.milestone("p2_steady_state")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    observed = "CLI check repeats roughly 8 lines of full decision rationale per diagnostic while Claude hooks already use a compact format."
}

ext.WorkItem("lock_dry_run_and_merge_ergonomics") {
    title = "Add ael lock --dry-run and reduce lockfile merge noise"
    statement = "Provide ael lock --dry-run to preview lock deltas and reduce parallel-PR lockfile conflicts and helper-refactor verifier noise."
    kind = "feature"
    priority = "p2"
    status = "proposed"
    area = "engine"
    milestone = work.milestone("p2_steady_state")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    motivated_by = [ref.invariant("structural_hash_ignores_formatting_catches_tokens")]
}

ext.WorkItem("handle_external_core_hooks_path") {
    title = "Handle external core.hooksPath in hook install and doctor"
    statement = "Support repositories whose git core.hooksPath points outside the repo in ael hook install git-pre-commit and ael doctor."
    kind = "bug"
    priority = "p2"
    status = "proposed"
    area = "cli"
    milestone = work.milestone("p2_steady_state")
    targets = [ref.component("ael_cli")]
    motivated_by = [
        ref.invariant("hook_state_and_config_safety")
        ref.invariant("staged_index_hook_enforcement")
    ]
    observed = "Pre-commit installation fails when core.hooksPath points to a global hooks dir or Husky, and ael doctor loops recommending the exact failing command."
}

ext.WorkItem("prevent_stale_installed_skills") {
    title = "Prevent installed SKILL.md copies from drifting stale"
    statement = "Keep installed .agents/skills/ael/SKILL.md and .claude/skills/ael/SKILL.md in sync when the ael binary is upgraded."
    kind = "chore"
    priority = "p2"
    status = "proposed"
    area = "cli"
    milestone = work.milestone("p2_steady_state")
    targets = [ref.component("ael_cli")]
    motivated_by = [ref.requirement("agent_hook_and_cli_distribution")]
    observed = "Static SKILL.md copies refuse overwrite once edited, leaving installed skills out of sync after upgrading ael."
}

ext.WorkItem("gc_stale_hook_sessions") {
    title = "Garbage-collect stale hook session files"
    statement = "Add a TTL cleanup pass for stale hook session files under ~/.local/state/ael/sessions/."
    kind = "chore"
    priority = "p2"
    status = "proposed"
    area = "cli"
    milestone = work.milestone("p2_steady_state")
    targets = [ref.component("ael_cli")]
    motivated_by = [ref.invariant("hook_state_and_config_safety")]
    observed = "Session state files accumulate indefinitely with no TTL or cleanup pass."
}

ext.WorkItem("small_steady_state_ux_polish") {
    title = "Small steady-state UX polish"
    statement = "Clarify unverified lock headers in ael map, improve schema-change exit-70 CI upgrades, explore stale prose lint, and improve non-TTY ael setup."
    kind = "chore"
    priority = "p2"
    status = "proposed"
    area = "cli"
    milestone = work.milestone("p2_steady_state")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
}
