import ael
import ael.impl
import ael.ref
import ext

# ---------------------------------------------------------------------------
# ael_model (R4): Pure domain IR, semantic graph, 33 rules, rename-aware diff, lockfile
# ---------------------------------------------------------------------------

ext.AelContract("domain_model_ir") {
    title = "AEL Domain Model IR"
    statement = "KCL-agnostic Rust types for all 13 entities, typed Refs, Graph, opt-in pack records, 33 Rule slugs, Diagnostics, Change waivers, and GraphDiff."
    mechanism = "api"
    contract_surface = "rust_api"
    schema_synced = True
    sync_gate = "ui/src/ael/schema.test.ts and crates/ael-kcl/tests/it/ontology_parity.rs"
    backwards_compat = "Adding or renaming any EntityKind, enum variant, or Rule requires updating schema/**/*.k and regenerating ui/src/ael/schema.generated.ts."
    preserves = [
        ref.invariant("ontology_rust_parity")
        ref.invariant("non_waivable_trust_rules")
    ]
}

ext.AelContract("lockfile_format") {
    title = "Structural Lockfile Format (.ael/ael.lock)"
    statement = "Deterministic JSON schema recording BLAKE3 hashes for locked code signatures, @ael-label critical sections, and verifier symbols/files."
    mechanism = "format"
    contract_surface = "lockfile_json"
    schema_synced = False
    backwards_compat = "Versioned JSON (Lockfile); additive fields must default cleanly and structural changes must bump format compatibility."
    preserves = [ref.invariant("deterministic_model_evaluation")]
}

ext.AelState(ref.component("ael_model"), "semantic_graph") {
    title = "Compiled semantic graph"
    statement = "Immutable in-memory BTreeMap entity store with reverse indices, merged impl/security bindings, uniform PackRecord table with automatic ael.Ref reverse_pack_refs, and computed static diagnostics."
    form = "model"
    persistence = "memory"
    access = "shared_read"
    concurrency = "immutable"
    preserves = [ref.invariant("deterministic_model_evaluation")]
}

ael.Invariant("deterministic_model_evaluation") {
    title = "Insertion-order-independent graph, taint, and diff evaluation"
    statement = "Graph construction, security/taint memoization (even on cyclic diamonds), and rename-aware GraphDiff produce identical results regardless of entity insertion order."
    rationale = "Ensures deterministic CI checks, SARIF fingerprints, lockfiles, and PR comments across platforms and KCL directory traversal orders."
    category = "consistency"
    scope = [ref.component("ael_model")]
}

ael.Invariant("semantic_diff_separates_breaking_from_prose") {
    title = "Semantic diff separates structural weakenings from prose edits"
    statement = "GraphDiff classifies removed/weakened invariants, forbids, bounds, and security axes as breaking while routing statement/rationale edits to contract-text review without false breaking failures."
    rationale = "Lets CI fail closed on `--fail-on-breaking` without blocking wording clarifications, while still surfacing prose changes for human review."
    category = "safety"
    scope = [ref.component("ael_model")]
}

ext.AelOp(ref.component("ael_model"), "build_and_check_graph") {
    title = "Build and check semantic graph"
    statement = "Constructs Graph from entities, impl/security bindings, work milestones/items, and enabled packs, then evaluates all static spec, arch, security/taint, work, and lint rules."
    interface = ref.interface("domain_model_ir")
    runtime_context = "pure_sync"
    determinism = "deterministic"
    wasi_compatible = True
    writes = [ref.component("ael_model").state("semantic_graph")]
    effects = { forbids = ["io", "blocking", "unsafe"] }
    post = [
        "All entity references, component dependencies, visibility, forbids, state access, effects, taint, and invariant scopes are validated."
        "Diagnostics are enriched with governing Decisions and rejected_alternatives."
    ]
    preserves = [
        ref.invariant("deterministic_model_evaluation")
        ref.invariant("non_waivable_trust_rules")
    ]
}

ext.AelOp(ref.component("ael_model"), "diff_graphs") {
    title = "Compute rename-aware semantic diff"
    statement = "Compares base and head Graphs across entity renames, classifying breaking contract weakenings, contract-text edits, and deprecated-caller additions."
    interface = ref.interface("domain_model_ir")
    runtime_context = "pure_sync"
    determinism = "deterministic"
    wasi_compatible = True
    reads = [ref.component("ael_model").state("semantic_graph")]
    effects = { forbids = ["io", "blocking", "unsafe"] }
    post = [
        "Entities with unique matching statements or bindings are reported as renames rather than spurious delete+add pairs."
        "Weakened bounds, removed forbids, and downgraded security axes are emitted as BreakingChange entries."
    ]
    preserves = [
        ref.invariant("deterministic_model_evaluation")
        ref.invariant("semantic_diff_separates_breaking_from_prose")
    ]
}

ext.AelOp(ref.component("ael_model"), "apply_change_waivers") {
    title = "Validate and apply scoped Change waivers"
    statement = "Validates each Change waiver against explicit waivable Rule slugs and non-empty scopes, waiving only matching diagnostics and rejecting non-waivable trust rules."
    interface = ref.interface("domain_model_ir")
    runtime_context = "pure_sync"
    determinism = "deterministic"
    wasi_compatible = True
    reads = [ref.component("ael_model").state("semantic_graph")]
    effects = { forbids = ["io", "blocking", "unsafe"] }
    post = [
        "Wildcard or non-waivable rule slugs fail with spec/invalid-waiver."
        "Unused waivers are reported so stale exemptions expire cleanly."
    ]
    preserves = [ref.invariant("non_waivable_trust_rules")]
}

ael.Decision("explicit_waiver_slugs_only") {
    title = "Explicit waivable rule slugs with mandatory entity scope"
    statement = "Require every Change Waiver to name one exact waivable Rule slug and a non-empty scope of entity refs, forbidding wildcards or category-wide suppression."
    rationale = "Broad suppression hides newly introduced regressions during multi-PR migrations and weakens auditability of active Changes."
    governs = [ref.component("ael_model")]
    rejected_alternatives = {
        wildcard_or_category_waivers = "Allowing `arch/*` or unscoped waivers silently suppresses unrelated violations introduced during a migration."
    }
}

# Code & Verifier Bindings

impl.Bind(ref.interface("lockfile_format")) {
    code = [impl.symbol("Lockfile", file = "crates/ael-model/src/lock.rs")]
    verified_by = [impl.symbol("ael_lock_json_round_trip", file = "crates/ael-model/src/tests.rs")]
}

impl.Bind(ref.component("ael_model").state("semantic_graph")) {
    code = [
        impl.symbol("Graph", file = "crates/ael-model/src/graph.rs")
        impl.symbol("PackRecord", file = "crates/ael-model/src/pack.rs")
    ]
}

impl.Bind(ref.component("ael_model").operation("build_and_check_graph")) {
    code = [
        impl.symbol("Graph::build_with_overlays", file = "crates/ael-model/src/graph.rs")
        impl.symbol("Graph::build_with_packs", file = "crates/ael-model/src/graph.rs")
        impl.symbol("Graph::build_with_pack_records", file = "crates/ael-model/src/graph.rs")
    ]
    verified_by = [
        impl.symbol("arch_forbids_effects_and_invariant_coverage_cases", file = "crates/ael-model/src/tests.rs")
        impl.symbol("security_taint_cases", file = "crates/ael-model/src/tests.rs")
        impl.symbol("visibility_propagation_cases", file = "crates/ael-model/src/tests.rs")
        impl.symbol("rule_registry_parsing_waivability_severity_and_guidance", file = "crates/ael-model/src/tests.rs")
    ]
}

impl.Bind(ref.component("ael_model").operation("diff_graphs")) {
    code = [impl.symbol("GraphDiffer::diff", file = "crates/ael-model/src/diff.rs")]
    verified_by = [
        impl.symbol("diff_renames_deprecations_and_security_axis_breaking_cases", file = "crates/ael-model/src/tests.rs")
        impl.symbol("diff_bounds_loosening_and_tightening", file = "crates/ael-model/src/tests.rs")
        impl.symbol("statement_edits_route_to_contract_text_changes_while_structural_weakening_breaks", file = "crates/ael-model/src/tests.rs")
    ]
}

impl.Bind(ref.component("ael_model").operation("apply_change_waivers")) {
    code = [impl.symbol("Workspace::apply_waivers", file = "crates/ael-model/src/change.rs")]
    verified_by = [
        impl.symbol("waiver_rule_is_strict_explicit_slug_only", file = "crates/ael-model/src/tests.rs")
        impl.symbol("challenged_assumptions_and_apply_waivers", file = "crates/ael-model/src/tests.rs")
    ]
}

impl.Bind(ref.invariant("deterministic_model_evaluation")) {
    verified_by = [
        impl.symbol("diff_self_is_empty_and_taint_is_insertion_order_independent", file = "crates/ael-model/src/tests.rs")
        impl.symbol("flow_taint_memoization_bounds_for_acyclic_and_cyclic_diamonds", file = "crates/ael-model/src/tests.rs")
        impl.symbol("transitive_closure_handles_diamonds_and_cycles", file = "crates/ael-model/src/tests.rs")
    ]
}

impl.Bind(ref.invariant("semantic_diff_separates_breaking_from_prose")) {
    verified_by = [
        impl.symbol("statement_edits_route_to_contract_text_changes_while_structural_weakening_breaks", file = "crates/ael-model/src/tests.rs")
        impl.symbol("diff_renames_deprecations_and_security_axis_breaking_cases", file = "crates/ael-model/src/tests.rs")
    ]
}
