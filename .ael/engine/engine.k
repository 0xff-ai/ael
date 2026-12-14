import ael
import ael.impl
import ael.ref
import ext
import packs.security as security

# ---------------------------------------------------------------------------
# ael_engine (R4): Stateful Engine session, SpecDir containment, drift/lock, contracts, vet, schemas
# ---------------------------------------------------------------------------

ext.AelContract("engine_session_api") {
    title = "Stateful Engine Session API"
    statement = "Synchronous Rust facade exposing check, lock, edit_contracts, map, show, context, query, diff, history, scan_report, scan_anchors, and vet over split cached layers."
    mechanism = "api"
    contract_surface = "rust_api"
    schema_synced = True
    sync_gate = "crates/ael-engine/src/schema.rs (schemas_match_live_workbench_reports)"
    backwards_compat = "Serialized report structs are registered in schema::ENTRIES and must remain closed Draft 2020-12 objects."
    preserves = [
        ref.invariant("readonly_spec_fail_closed")
        ref.invariant("split_cache_staleness_isolation")
        ref.invariant("spec_fs_symlink_containment")
    ]
}

ext.AelContract("workbench_json_schema_registry") {
    title = "Closed Draft 2020-12 Report Schema Registry"
    statement = "Registry of derived JSON Schemas for every Workbench API and CLI JSON report (`ael dev json-schema --all`), enforcing `additionalProperties: false` with zero hand-written JsonSchema impls."
    mechanism = "format"
    contract_surface = "http_api"
    schema_synced = True
    sync_gate = "crates/ael-engine/src/schema.rs (registry_exposes_all_registered_schemas_as_closed_objects, workspace_sources_contain_no_hand_written_schema_impls)"
    backwards_compat = "Any report struct change requires `cargo build --bin ael && bun run --cwd ui gen:schema && bun run --cwd ui test`."
    preserves = [ref.invariant("closed_derived_wire_schemas")]
}

ext.AelState(ref.component("ael_engine"), "engine_session") {
    title = "Engine split session cache"
    statement = "In-memory session holding independently fingerprinted Workspace (spec BLAKE3), SymbolIndex (source paths/mtime/size), Git behavior cache, and bounded OID-keyed Git snapshot cache (<= 32)."
    form = "cache"
    persistence = "memory"
    access = "owner_only"
    concurrency = "single_owner"
    invalidation = "Spec layer invalidates on .ael/ BLAKE3 fingerprint (excluding .gen/ and ael.lock); source layer invalidates on path/mtime/size or ignore-filter change; Git layer keys on immutable commit OIDs."
    phases = ["cold", "spec_warm", "fully_warm"]
    transitions = [
        ael.Transition {
            from = "cold"
            to = "spec_warm"
            via = [ref.component("ael_engine").operation("run_check"), ref.component("ael_engine").operation("project_edit_contracts")]
            condition = "spec-only query compiles .ael/ without needing full AST index"
        }
        ael.Transition {
            from = "spec_warm"
            to = "fully_warm"
            via = [ref.component("ael_engine").operation("run_check"), ref.component("ael_engine").operation("vet_workspace")]
            condition = "code binding, drift, or scan builds SymbolIndex"
        }
        ael.Transition {
            from = "fully_warm"
            to = "spec_warm"
            via = [ref.component("ael_engine").operation("run_check")]
            condition = "source file edits invalidate SymbolIndex while .ael/ fingerprint is unchanged"
        }
    ]
    preserves = [ref.invariant("split_cache_staleness_isolation")]
}

ext.AelState(ref.component("ael_engine"), "spec_lockfile_store") {
    title = "Repository lockfile (.ael/ael.lock)"
    statement = "Committed BLAKE3 lockfile recording every anchored code signature, @ael-label AST scope hash, and verifier symbol/file hash."
    form = "store"
    persistence = "disk"
    access = "owner_only"
    concurrency = "atomic"
    fs_containment = "dir_fd_nofollow"
    containment_note = "SpecDir traverses every path segment under `.ael/` via Unix `openat`/`O_NOFOLLOW` and persists via exclusive temp file + `renameat`."
    preserves = [ref.invariant("spec_fs_symlink_containment")]
}

ext.AelConfig(ref.component("ael_engine"), "ignore_globs") {
    title = "Workspace production ignore globs"
    statement = "Repo-relative globs in `.ael/kcl.mod` `[ael] ignore` excluded from production ownership and drift indexing while keeping default test paths indexed for `verified_by`."
    env_or_flag = "[ael] ignore"
    set_at = "boot"
    trust_sensitive = True
    security_note = "Over-broad ignores silence bind/unowned-file and forbidden-import checks; ignored production files must never be misclassified as co-changed tests."
}

ael.Invariant("readonly_spec_fail_closed") {
    title = "Unaccepted `.ael/` edits fail closed before normal check pass"
    statement = "Whenever the Git base contains `.ael/**/*.k`, any tracked diff or untracked file under `.ael/` (outside `.ael/.gen/` and AST-verified pure `packs.work` files under `.ael/work/*.k` when `packs.work` is enabled in base `kcl.mod`) returns `CheckOutcome::ReadonlySpecBlocked` unless explicitly accepted—and accepting a spec edit never downgrades any other error."
    rationale = "Stops agents from bypassing failing checks by mutating `.ael/` or planting untracked spec files or Git index flags."
    category = "security"
    scope = [ref.component("ael_engine")]
    assumes = [ref.assumption("local_acceptance_requires_ci_codeowners")]
}

ael.Invariant("spec_fs_symlink_containment") {
    title = "Directory-fd O_NOFOLLOW containment on `.ael/` I/O"
    statement = "`SpecDir` and `read_lock`/`write_lock` reject symlinks, FIFOs, and `..` traversal across every path segment under `.ael/` and write through exclusive temp files + atomic `renameat`."
    rationale = "Prevents symlink escapes or TOCTOU races from redirecting `.ael/ael.lock` or spec mutations outside the repository."
    category = "security"
    scope = [ref.component("ael_engine")]
    assumes = [ref.assumption("unix_host_enforces_nofollow_and_uid_mode")]
}

ael.Invariant("split_cache_staleness_isolation") {
    title = "Split cache invalidation never serves stale specs, symlinks, or moved refs"
    statement = "Warm `Engine` sessions invalidate spec caches when `.ael/` bytes or symlinks change, invalidate source caches when manifests or source files change, and re-resolve moved Git branches/tags by OID."
    rationale = "Long-lived `ael serve` daemons must give identical results to fresh cold runs."
    category = "consistency"
    scope = [ref.component("ael_engine")]
}

ael.Invariant("closed_derived_wire_schemas") {
    title = "All registered Workbench schemas are closed and macro-derived"
    statement = "Every schema in `schema::ENTRIES` is derived via `schemars::JsonSchema` (zero hand-written impls in workspace sources) and constrained to closed objects matching live reports."
    rationale = "Guarantees that changing any Rust report field immediately surfaces as a schema diff in `ui/src/ael/schema.test.ts`."
    category = "consistency"
    scope = [ref.component("ael_engine")]
}

ael.Invariant("context_projection_preserves_roots_and_invariants") {
    title = "Context projections preserve roots and governing invariants"
    statement = "Full and essential context include every requested root and its direct governing invariants and constraints."
    rationale = "Agents need the obligations governing a change even when requesting only essential context."
    category = "safety"
    scope = [ref.component("ael_engine")]
}

ext.AelOp(ref.component("ael_engine"), "run_check") {
    title = "Run check"
    statement = "Executes the full verification pipeline: spec/readonly gate, KCL compile, static spec rules, code/verifier anchor resolution, forbidden source imports, lockfile verification, live signature/label/verifier drift, and Change waiver application."
    interface = ref.interface("engine_session_api")
    runtime_context = "git_io"
    determinism = "deterministic"
    trust_boundary = "spec_readonly"
    fail_closed_behavior = "Returns CheckOutcome::ReadonlySpecBlocked before evaluating worktree edits whenever committed `.ael/` changed without acceptance; even a broken `.ael/` edit stays blocked until accepted."
    reads = [
        ref.component("ael_engine").state("engine_session")
        ref.component("ael_engine").state("spec_lockfile_store")
    ]
    writes = [ref.component("ael_engine").state("engine_session")]
    calls = [
        ref.component("ael_kcl").operation("load_workspace")
        ref.component("ael_ast").operation("extract_and_index")
        ref.component("ael_model").operation("apply_change_waivers")
    ]
    effects = { has = ["io"] }
    post = [
        "With --incremental, only findings absent from the pinned base affect diagnostics and pass status."
        "Every diagnostic carries rule slug, severity, source location, governing decision, and fix/escalate guidance."
        "Base-protected lock checks catch modified verifiers, modified @ael-label scopes, and fake relocks."
    ]
    preserves = [
        ref.invariant("readonly_spec_fail_closed")
        ref.invariant("split_cache_staleness_isolation")
        ref.invariant("non_waivable_trust_rules")
    ]
}

ext.AelOp(ref.component("ael_engine"), "write_lockfile") {
    title = "Write lockfile"
    statement = "Hashes all resolved code signatures, @ael-label AST scopes, and bound verifiers with BLAKE3 and atomically persists `.ael/ael.lock` through SpecDir."
    interface = ref.interface("engine_session_api")
    runtime_context = "git_io"
    determinism = "deterministic"
    trust_boundary = "symlink_containment"
    fail_closed_behavior = "Refuses symlinked `.ael/` directories, symlinked lockfiles, or FIFO targets via O_NOFOLLOW before writing."
    reads = [ref.component("ael_engine").state("engine_session")]
    writes = [ref.component("ael_engine").state("spec_lockfile_store")]
    effects = { has = ["io"] }
    preserves = [ref.invariant("spec_fs_symlink_containment")]
}

ext.AelOp(ref.component("ael_engine"), "project_edit_contracts") {
    title = "Project file-local edit contracts"
    statement = "Resolves owning component (including prospective uncreated paths), forbidden imports, scoped invariants with config gates, governing decisions, and verifiers for requested files."
    interface = ref.interface("engine_session_api")
    runtime_context = "git_io"
    determinism = "deterministic"
    reads = [
        ref.component("ael_engine").state("engine_session")
        ref.component("ael_engine").state("spec_lockfile_store")
    ]
    effects = { has = ["io"] }
    post = [
        "Reports declared gaps on applicable rules and satisfied requirements even when the file has direct tests."
        "Confines requested file paths to the repository root."
        "Prospective files receive their future component ownership and forbidden-import rules."
    ]
    preserves = [ref.invariant("split_cache_staleness_isolation")]
}

ext.AelOp(ref.component("ael_engine"), "vet_workspace") {
    title = "Vet draft spec against AST and Git"
    statement = "Compares declared component ownership, uses, and forbids against live AST imports and Git co-change, reporting coverage, agreements, divergences, absences, failing forbids, and co-changed tests."
    interface = ref.interface("engine_session_api")
    runtime_context = "git_io"
    determinism = "deterministic"
    reads = [ref.component("ael_engine").state("engine_session")]
    calls = [
        ref.component("ael_ast").operation("extract_and_index")
        ref.component("ael_ast").operation("resolve_language_imports")
    ]
    effects = { has = ["io"] }
    post = [
        "Filters obligations by component before grouping whole-file claims. A purpose documents a claim but does not establish coverage."
        "Reports declared gaps and engineering questions even for drafts without components."
        "Missing or empty specs produce coverage reports. Modeling advisories never fail vet."
        "Never promotes neutral one-way edges into forbids automatically."
        "Excludes user-ignored production files from co-changed test recommendations while recognizing non-indexed test suites."
    ]
    preserves = [ref.invariant("split_cache_staleness_isolation")]
}

ext.AelOp(ref.component("ael_engine"), "compute_diff") {
    title = "Compute revision diff"
    post = ["Removing the last verifier from a surviving obligation breaks the gate even after a re-lock. Gap edits alone remain visible and non-breaking."]
    statement = "Compiles base and target revisions from immutable Git trees, computes rename-aware GraphDiff, identifies breaking changes, and carries authored promises, evidence changes, verification gaps and waiver decisions into review."
    interface = ref.interface("engine_session_api")
    runtime_context = "git_io"
    determinism = "deterministic"
    reads = [ref.component("ael_engine").state("engine_session")]
    calls = [ref.component("ael_model").operation("diff_graphs")]
    effects = { has = ["io"] }
    preserves = [ref.invariant("non_waivable_trust_rules")]
}

ext.AelOp(ref.component("ael_engine"), "build_context_envelope") {
    title = "Build an entity context envelope"
    statement = "Return requested roots first. Essential context includes their direct invariants, constraints and root decisions. Full context adds the semantic neighborhood and transitive dependencies. Both support bounded source snippets."
    interface = ref.interface("engine_session_api")
    runtime_context = "git_io"
    determinism = "deterministic"
    reads = [
        ref.component("ael_engine").state("engine_session")
        ref.component("ael_engine").state("spec_lockfile_store")
    ]
    effects = { has = ["io"] }
    preserves = [ref.invariant("context_projection_preserves_roots_and_invariants")]
}

ael.Decision("dir_fd_spec_containment") {
    title = "Directory-fd O_NOFOLLOW containment for `.ael/` mutations"
    statement = "Route all `.ael/` file reads, writes, deletes, and lockfile persistence through `SpecDir` using Unix `openat`/`O_NOFOLLOW`, `statat`/`SYMLINK_NOFOLLOW`, and atomic `renameat`."
    rationale = "Path-string canonicalization checks suffer from TOCTOU symlink swaps between check and write; holding directory fds with `O_NOFOLLOW` closes the race at the kernel boundary."
    governs = [ref.component("ael_engine")]
    assumes = [ref.assumption("unix_host_enforces_nofollow_and_uid_mode")]
    rejected_alternatives = {
        std_fs_canonicalize_checks = "Vulnerable to TOCTOU symlink replacement between `canonicalize()` and `fs::write()`."
    }
}

# Security & Code/Verifier Bindings

security.Label(ref.component("ael_engine").operation("write_lockfile")) {
    sanitizes = [ref.invariant("spec_fs_symlink_containment")]
}

security.Label(ref.component("ael_engine").operation("run_check")) {
    sanitizes = [ref.invariant("readonly_spec_fail_closed")]
}

impl.Bind(ref.interface("workbench_json_schema_registry")) {
    code = [impl.symbol("schema_registry", file = "crates/ael-engine/src/schema.rs")]
    verified_by = [
        impl.symbol("registry_exposes_all_registered_schemas_as_closed_objects", file = "crates/ael-engine/src/schema.rs")
        impl.symbol("workspace_sources_contain_no_hand_written_schema_impls", file = "crates/ael-engine/src/schema.rs")
        impl.symbol("schemas_match_live_workbench_reports", file = "crates/ael-engine/src/schema.rs")
    ]
}

impl.Bind(ref.component("ael_engine").state("engine_session")) {
    code = [impl.symbol("Engine", file = "crates/ael-engine/src/session/mod.rs")]
}

impl.Bind(ref.component("ael_engine").state("spec_lockfile_store")) {
    code = [impl.symbol("SpecDir", file = "crates/ael-engine/src/spec_fs.rs")]
}

impl.Bind(ref.component("ael_engine").operation("run_check")) {
    code = [impl.symbol("Engine::check", file = "crates/ael-engine/src/session/mod.rs")]
    verified_by = [
        impl.symbol("gap_policy_preserves_verifier_protections", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("check_incremental_filters_output_and_exit_status", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("spec_changes_against_a_base_with_ael_need_acceptance", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("readonly_spec_cannot_be_bypassed_by_git_index_flags_or_untracked_config", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("guard_critical_section_drift_blocks_bypass_and_ignores_unrelated_edits", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("base_protected_lock_handles_test_only_edits_fake_relock_stale_restore_and_removed_verifiers", file = "crates/ael-engine/tests/it/drift_change_diff.rs")
    ]
}

impl.Bind(ref.component("ael_engine").operation("write_lockfile")) {
    code = [impl.symbol("BoundWorkspace::compute_lock", file = "crates/ael-engine/src/drift/lock.rs")]
    verified_by = [
        impl.symbol("grounding_lock_end_to_end_drift_and_readonly_lockfile", file = "crates/ael-engine/tests/it/drift_change_diff.rs")
        impl.symbol("lock_is_current_tracks_missing_current_and_stale_lockfile_without_writing", file = "crates/ael-engine/tests/it/session_and_security.rs")
    ]
}

impl.Bind(ref.component("ael_engine").operation("project_edit_contracts")) {
    code = [impl.symbol("ContractWorkspace::project", file = "crates/ael-engine/src/contract.rs")]
    verified_by = [
        impl.symbol("contract_keeps_inherited_and_satisfied_gaps_alongside_direct_tests", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("glob_ownership_resolves_prospective_ignored_and_directory_paths", file = "crates/ael-engine/tests/it/drift_change_diff.rs")
        impl.symbol("typescript_forbids_follow_external_barrel_exports", file = "crates/ael-engine/tests/it/external_forbids.rs")
    ]
}

impl.Bind(ref.component("ael_engine").operation("vet_workspace")) {
    code = [impl.symbol("VetReport::build", file = "crates/ael-engine/src/vet.rs")]
    verified_by = [
        impl.symbol("vet_scopes_claims_before_grouping_and_handles_componentless_entities", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("vet_reports_coverage_without_creating_a_spec", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("vet_distinguishes_state_links_and_flow_conditions_from_decision_refs", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("vet_reports_non_blocking_phase_advisories", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("vet_flags_catchall_root_component_and_allows_extensible_subsystems", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("build_ignore_summary_truncates_long_configured_ignore_lists", file = "crates/ael-engine/src/scan.rs")
        impl.symbol("scan_escapes_globs_and_emits_file_anchors", file = "crates/ael-engine/tests/it/context_history_scan.rs")
    ]
}

impl.Bind(ref.component("ael_engine").operation("compute_diff")) {
    code = [impl.symbol("Engine::diff", file = "crates/ael-engine/src/session/mod.rs")]
    verified_by = [
        impl.symbol("gap_policy_preserves_verifier_protections", file = "crates/ael-cli/tests/cli_e2e.rs")
        impl.symbol("diff_handles_renames_layer3_extra_fields_granularity_and_git_revisions", file = "crates/ael-engine/tests/it/drift_change_diff.rs")
        impl.symbol("diff_emits_verify_rerun_required_with_source_loc_relocked_label_and_gate_banner", file = "crates/ael-cli/src/render/tests/diff.rs")
        impl.symbol("promise_and_proof_changes", file = "crates/ael-cli/src/render/tests/pr_comment.rs")
        impl.symbol("verification_file_modified", file = "crates/ael-cli/src/render/tests/pr_comment.rs")
        impl.symbol("new_gap_and_waiver", file = "crates/ael-cli/src/render/tests/pr_comment.rs")
        impl.symbol("pr_comment_breaking_and_drift_details_escape_pr_content", file = "crates/ael-cli/src/render/tests/pr_comment.rs")
    ]
}

impl.Bind(ref.component("ael_engine").operation("build_context_envelope")) {
    code = [impl.symbol("ContextBuilder::build", file = "crates/ael-engine/src/context/mod.rs")]
    verified_by = [
        impl.symbol("context_builds_transitive_footprints_snippets", file = "crates/ael-engine/tests/it/context_history_scan.rs")
    ]
}

impl.Bind(ref.invariant("readonly_spec_fail_closed")) {
    verified_by = [
        impl.symbol("spec_changes_against_a_base_with_ael_need_acceptance", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("accepting_a_spec_change_downgrades_nothing_else", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("a_spec_change_that_cannot_load_blocks_the_check_until_accepted", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("readonly_spec_cannot_be_bypassed_by_git_index_flags_or_untracked_config", file = "crates/ael-engine/tests/it/session_and_security.rs")
    ]
}

impl.Bind(ref.invariant("spec_fs_symlink_containment")) {
    verified_by = [
        impl.symbol("spec_fs_containment_and_spec_mutations", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("spec_dir_rejects_symlinked_ael_dir_and_fifo_target", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("read_lock_rejects_symlinked_ael_dir_and_lockfile", file = "crates/ael-engine/tests/it/drift_change_diff.rs")
    ]
}

impl.Bind(ref.invariant("split_cache_staleness_isolation")) {
    verified_by = [
        impl.symbol("split_invalidation_reloads_only_stale_layers", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("git_rev_cache_retargets_moved_non_head_branch_and_tags", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("warm_engine_spec_cache_invalidates_when_symlink_planted_in_ael", file = "crates/ael-engine/tests/it/session_and_security.rs")
        impl.symbol("manifest_only_esm_change_invalidates_warm_engine_and_fails_revision_diff", file = "crates/ael-engine/tests/it/drift_change_diff.rs")
    ]
}

impl.Bind(ref.invariant("closed_derived_wire_schemas")) {
    verified_by = [
        impl.symbol("registry_exposes_all_registered_schemas_as_closed_objects", file = "crates/ael-engine/src/schema.rs")
        impl.symbol("workspace_sources_contain_no_hand_written_schema_impls", file = "crates/ael-engine/src/schema.rs")
    ]
}

impl.Bind(ref.invariant("context_projection_preserves_roots_and_invariants")) {
    verified_by = [
        impl.symbol("context_projection_preserves_roots_and_invariants", file = "crates/ael-engine/tests/it/context_history_scan.rs")
        impl.symbol("hub_context_skips_uses_peer_internals_and_protects_root_owned_states", file = "crates/ael-engine/tests/it/context_history_scan.rs")
    ]
}
