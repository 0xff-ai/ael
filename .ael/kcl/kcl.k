import ael
import ael.impl
import ael.ref
import ext
import packs.security as security

# ---------------------------------------------------------------------------
# ael_kcl (R4): Embedded ontology, 3-pass KCL compiler, isolation, timeout, cache, schema_doc
# ---------------------------------------------------------------------------

ext.AelContract("kcl_ontology_schema") {
    title = "Embedded Four-Facet KCL Ontology"
    statement = "Embedded KCL definitions for ael.base, ael.intent, ael.arch, ael.behavior, ael.reasoning, ael.ref, ael.impl, ael.change, packs.data, packs.security, and packs.work materialized to .ael/.gen/."
    mechanism = "format"
    contract_surface = "kcl_ontology"
    schema_synced = True
    sync_gate = "crates/ael-kcl/tests/it/ontology_parity.rs and crates/ael-kcl/tests/it/schema_doc.rs"
    backwards_compat = "Pinned to KCL edition v0.13.3; ontology schemas must remain in 1:1 parity with ael-model types and carry NumPy/reST docstrings."
    preserves = [ref.invariant("ontology_rust_parity")]
}

ext.AelContract("kcl_compiler_api") {
    title = "3-Pass KCL Workspace Compiler API"
    statement = "Compiles a repository's `.ael/` directory into an `ael_model::Workspace`, enforces import isolation and timeout bounds, and extracts live schema documentation."
    mechanism = "api"
    contract_surface = "rust_api"
    schema_synced = False
    backwards_compat = "Compile failures classify timeouts as KclError::CompileTimeout and init overwrites as KclError::InitConflict."
    preserves = [
        ref.invariant("kcl_import_isolation")
        ref.invariant("kcl_gen_and_cache_symlink_safety")
        ref.invariant("kcl_bounded_eval_timeout")
    ]
}

ext.AelState(ref.component("ael_kcl"), "portable_compile_cache") {
    title = "Portable on-disk KCL compile cache"
    statement = "Content-addressed cache (`ael-kcl-workspace-v4`) storing serialized Workspace snapshots keyed by BLAKE3 hash of staged input bytes."
    form = "cache"
    persistence = "disk"
    access = "owner_only"
    concurrency = "atomic"
    invalidation = "Content-addressed by BLAKE3 digest of FORMAT version, embedded ontology/pack bytes, kcl.mod, and all staged .ael/**/*.k bytes."
    fs_containment = "temp_atomic_rename"
    containment_note = "Reads with O_NOFOLLOW|O_NONBLOCK, evaluates a private staged copy so mid-compile edits cannot poison the cache, and writes via PID-scoped temp file + atomic persist."
    preserves = [ref.invariant("kcl_gen_and_cache_symlink_safety")]
}

ext.AelState(ref.component("ael_kcl"), "compiler_slot_pool") {
    title = "Bounded native KCL compiler thread pool"
    statement = "Process-wide semaphore (MAX_COMPILERS = 8) bounding native KCL evaluation worker threads that cannot be interrupted mid-evaluation."
    form = "pool"
    persistence = "memory"
    access = "owner_only"
    concurrency = "mutex"
    phases = ["available", "saturated"]
    transitions = [
        ael.Transition {
            from = "available"
            to = "saturated"
            via = [ref.component("ael_kcl").operation("load_workspace")]
            condition = "active_compilers reaches MAX_COMPILERS (8)"
        }
        ael.Transition {
            from = "saturated"
            to = "available"
            via = [ref.component("ael_kcl").operation("load_workspace")]
            condition = "an active evaluation finishes and drops its CompilerSlot"
        }
    ]
    preserves = [ref.invariant("kcl_bounded_eval_timeout")]
}

ext.AelConfig(ref.component("ael_kcl"), "kcl_timeout_ms") {
    title = "KCL compile timeout budget"
    statement = "Wall-clock timeout in milliseconds charged across both compiler-slot admission and KCL evaluation."
    env_or_flag = "AEL_KCL_TIMEOUT_MS"
    set_at = "boot"
    default = "30000"
    trust_sensitive = True
    security_note = "Setting an unbounded timeout lets a pathological or cyclic KCL expression stall CLI/daemon workers indefinitely."
}

ael.Invariant("kcl_import_isolation") {
    title = "Strict subsystem and workspace import isolation"
    statement = "No `.ael/` file may import a sibling subsystem, root files may not import subsystems, live files may not import `changes/`, and relative imports may never escape `.ael/`; only `ext`, `kcl.mod` deps, and pure deterministic KCL stdlib (`base64`, `math`, `net`, `regex`, `units`) are permitted."
    rationale = "Enables parallel multi-author subsystem editing without cross-directory merge conflicts and blocks filesystem/package escapes."
    category = "security"
    scope = [ref.component("ael_kcl")]
}

ael.Invariant("kcl_gen_and_cache_symlink_safety") {
    title = "Symlink-safe `.ael/.gen/` materialization and compile cache"
    statement = "Compiler rejects symlinked `.ael/` files, symlinked `.gen/` directories, and planted files in `.gen/` (pruning extras without writing outside `.gen/`), and stages private input snapshots before caching."
    rationale = "Prevents a malicious repo or concurrent writer from redirecting `.ael/.gen/` materialization or poisoning the shared compile cache."
    category = "security"
    scope = [ref.component("ael_kcl")]
    assumes = [ref.assumption("unix_host_enforces_nofollow_and_uid_mode")]
}

ael.Invariant("kcl_bounded_eval_timeout") {
    title = "Bounded native KCL evaluation concurrency and timeout"
    statement = "Native KCL compilations acquire a bounded CompilerSlot (<= MAX_COMPILERS) and fail closed with KclError::CompileTimeout if admission plus evaluation exceeds the caller deadline."
    rationale = "KCL evaluation cannot be forcibly preempted; capping live compiler threads prevents thread exhaustion under repeated timeouts."
    category = "liveness"
    scope = [ref.component("ael_kcl")]
    bounds = [
        ael.Bound {
            measure = ref.measure("kcl_compiler_concurrency_cap")
            op = "<="
            limit = 8.0
        }
    ]
}

ext.AelOp(ref.component("ael_kcl"), "load_workspace") {
    title = "Load KCL workspace"
    statement = "Discovers `.ael/` layout, enforces import isolation, materializes `.gen/` ontology/packs, runs Pass 2 live bundle and Pass 3 changes bundle under bounded timeout/cache, and decodes into Workspace."
    interface = ref.interface("kcl_compiler_api")
    runtime_context = "kcl_eval"
    determinism = "deterministic"
    wasi_compatible = True
    trust_boundary = "kcl_timeout"
    fail_closed_behavior = "Rejects symlinks and escaping imports before execution; returns KclError::CompileTimeout when deadline expires; isolates failing directories so healthy sibling directories stay queryable."
    reads = [
        ref.component("ael_kcl").state("portable_compile_cache")
        ref.component("ael_kcl").state("compiler_slot_pool")
    ]
    writes = [
        ref.component("ael_kcl").state("portable_compile_cache")
        ref.component("ael_kcl").state("compiler_slot_pool")
    ]
    calls = [ref.component("ael_model").operation("build_and_check_graph")]
    effects = { has = ["io", "blocking"] }
    errors = {
        CompileTimeout = "Returned when slot admission plus KCL evaluation exceeds timeout; worker slot stays accounted until thread exits."
        ModelSchemaError = "Returned as a non-waivable spec/schema diagnostic preserving KCL source spans."
    }
    preserves = [
        ref.invariant("kcl_import_isolation")
        ref.invariant("kcl_gen_and_cache_symlink_safety")
        ref.invariant("kcl_bounded_eval_timeout")
    ]
}

ext.AelOp(ref.component("ael_kcl"), "check_import_isolation") {
    title = "Enforce KCL import isolation"
    statement = "Parses all `.ael/` import statements in Pass 1 and emits non-waivable `spec/import-isolation` diagnostics for escaping, cross-subsystem, or disallowed external imports."
    interface = ref.interface("kcl_compiler_api")
    runtime_context = "pure_sync"
    determinism = "deterministic"
    wasi_compatible = True
    trust_boundary = "import_isolation"
    fail_closed_behavior = "Any non-allowlisted external package or escaping relative import fails Pass 1 with spec/import-isolation before KCL evaluation runs."
    effects = { forbids = ["io", "blocking", "unsafe"] }
    preserves = [ref.invariant("kcl_import_isolation")]
}

ext.AelOp(ref.component("ael_kcl"), "materialize_embedded_ontology") {
    title = "Materialize embedded ontology and packs"
    statement = "Writes embedded `ONTOLOGY_FILES` and enabled `PACK_FILES` into `.ael/.gen/`, pruning planted foreign files and rejecting symlinks."
    interface = ref.interface("kcl_ontology_schema")
    runtime_context = "kcl_eval"
    determinism = "deterministic"
    wasi_compatible = True
    trust_boundary = "symlink_containment"
    fail_closed_behavior = "Refuses to traverse or write through any symlink inside `.ael/.gen/` and prunes unexpected files before compiling."
    effects = { has = ["io"] }
    preserves = [
        ref.invariant("kcl_gen_and_cache_symlink_safety")
        ref.invariant("ontology_rust_parity")
    ]
}

ext.AelOp(ref.component("ael_kcl"), "extract_ontology_reference") {
    title = "Extract live ontology docstrings"
    statement = "Parses embedded `ONTOLOGY_FILES` and `PACK_FILES` with `kcl-parser` to build the deterministic `OntologyReference` served by `ael doc`."
    interface = ref.interface("kcl_ontology_schema")
    runtime_context = "pure_sync"
    determinism = "deterministic"
    wasi_compatible = True
    effects = { forbids = ["io", "blocking", "unsafe"] }
    preserves = [ref.invariant("ontology_rust_parity")]
}

ael.Decision("three_pass_isolated_kcl_frontend") {
    title = "Three-pass KCL frontend with directory isolation and embedded ontology"
    statement = "Run Pass 1 (AST discovery + import isolation + `.gen/` materialization), Pass 2 (live entity evaluation), and Pass 3 (`.ael/changes/*.k` evaluation) as distinct stages over embedded ontology sources."
    rationale = "Separating discovery from evaluation enforces import isolation before KCL runs, isolates broken subsystem directories so healthy ones remain inspectable, and guarantees zero network dependency for ontology imports."
    governs = [ref.component("ael_kcl")]
    rejected_alternatives = {
        remote_kcl_oci_registry = "Fetching ontology packages over the network violates deterministic, network-independent verification and breaks air-gapped CI."
        single_flat_kcl_eval = "Evaluating `.ael/changes/` together with live entities allows active changes to leak into live subsystem imports and hides per-directory compile spans."
    }
}

ael.Decision("open_str_pack_vocabularies") {
    title = "Open string pack vocabularies with subclass narrowing"
    statement = "Declare user-customizable pack fields (`kind`, `priority`, `status`) as open `str` on base schemas alongside exported default literal unions so `.ael/ext/*.k` subclasses can narrow or replace them."
    rationale = "KCL v0.13.3 has no generic type parameters and forbids widening a closed literal union in a subclass, while covariant `str` narrowing gives full static type checking and automatic collection via `Base.instances(True)`."
    governs = [
        ref.interface("kcl_ontology_schema")
        ref.component("ael_model")
    ]
    rejected_alternatives = {
        closed_pack_unions = "Typing base `work.Item` fields with closed literal unions prevents repos from extending or replacing team-specific priorities, kinds, or statuses."
        kcl_mod_vocab_config = "Moving allowed values into `.ael/kcl.mod` validated only in Rust loses KCL compile-time type checking and editor autocomplete."
    }
}

# Security & Code/Verifier Bindings

security.Label(ref.component("ael_kcl").operation("check_import_isolation")) {
    sanitizes = [ref.invariant("kcl_import_isolation")]
}

security.Label(ref.component("ael_kcl").operation("materialize_embedded_ontology")) {
    sanitizes = [ref.invariant("kcl_gen_and_cache_symlink_safety")]
}

impl.Bind(ref.interface("kcl_ontology_schema")) {
    code = [
        impl.symbol("ONTOLOGY_FILES", file = "crates/ael-kcl/src/codegen.rs")
        impl.symbol("PACK_FILES", file = "crates/ael-kcl/src/codegen.rs")
        impl.file("schema/ael/base.k")
        impl.file("schema/ael/arch.k")
        impl.file("schema/ael/impl/bind.k")
        impl.file("schema/packs/data/data.k")
        impl.file("schema/packs/security/label.k")
        impl.file("schema/packs/work/work.k")
    ]
    verified_by = [
        impl.symbol("embedded_ontology_and_pack_files_match_disk", file = "crates/ael-kcl/tests/it/ontology_parity.rs")
        impl.symbol("ontology_kcl_checks_reject_invalid_declarations", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("work_pack_extensible_subclasses_and_rules_e2e", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
    ]
}

impl.Bind(ref.component("ael_kcl").state("portable_compile_cache")) {
    code = [impl.symbol("CachedWorkspace", file = "crates/ael-kcl/src/cache.rs")]
    verified_by = [impl.symbol("cache_preserves_clean_workspace_and_changes_with_waivers", file = "crates/ael-kcl/tests/it/compile_cache.rs")]
}

impl.Bind(ref.component("ael_kcl").state("compiler_slot_pool")) {
    code = [impl.symbol("CompilerSlot", file = "crates/ael-kcl/src/timeout.rs")]
}

impl.Bind(ref.component("ael_kcl").operation("load_workspace")) {
    code = [impl.symbol("load_workspace_with_timeout", file = "crates/ael-kcl/src/compiler.rs")]
    verified_by = [
        impl.symbol("three_pass_compiler_isolates_changes_ext_dir_and_manifest_ignores", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("kcl_schema_error_isolates_directory_preserves_spans_and_suppresses_cascade", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("slow_kcl_evaluation_returns_a_compile_timeout", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("concurrent_compiles_of_same_ael_dir_do_not_collide_in_gen", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
    ]
}

impl.Bind(ref.component("ael_kcl").operation("check_import_isolation")) {
    code = [impl.symbol("WorkspaceLayout::check_import_isolation", file = "crates/ael-kcl/src/isolation.rs")]
    verified_by = [
        impl.symbol("multilevel_extension_inheritance_and_root_import_isolation", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("resolve_internal_rejects_out_of_bounds_relative_imports", file = "crates/ael-kcl/src/isolation.rs")
        impl.symbol("stdlib_allowlist_only_permits_pure_deterministic_packages", file = "crates/ael-kcl/src/isolation.rs")
    ]
}

impl.Bind(ref.component("ael_kcl").operation("materialize_embedded_ontology")) {
    code = [impl.symbol("materialize_ontology", file = "crates/ael-kcl/src/codegen.rs")]
    verified_by = [
        impl.symbol("symlinked_gen_dir_and_gen_subdirs_are_rejected_without_writing_outside", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("planted_files_in_gen_dir_are_pruned_and_never_compiled", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("pack_materialization_never_writes_outside_gen_packs", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
    ]
}

impl.Bind(ref.component("ael_kcl").operation("extract_ontology_reference")) {
    code = [impl.symbol("load_ontology_reference", file = "crates/ael-kcl/src/schema_doc.rs")]
    verified_by = [
        impl.symbol("extracts_all_modules_schemas_fields_checks_and_type_aliases_with_non_empty_docs", file = "crates/ael-kcl/tests/it/schema_doc.rs")
        impl.symbol("render_markdown_is_deterministic_and_free_of_broken_placeholders", file = "crates/ael-kcl/tests/it/schema_doc.rs")
    ]
}

impl.Bind(ref.invariant("kcl_import_isolation")) {
    verified_by = [
        impl.symbol("multilevel_extension_inheritance_and_root_import_isolation", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("resolve_internal_rejects_out_of_bounds_relative_imports", file = "crates/ael-kcl/src/isolation.rs")
    ]
}

impl.Bind(ref.invariant("kcl_gen_and_cache_symlink_safety")) {
    verified_by = [
        impl.symbol("symlinked_kcl_file_inside_ael_dir_is_rejected", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("symlinked_gen_dir_and_gen_subdirs_are_rejected_without_writing_outside", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
        impl.symbol("planted_files_in_gen_dir_are_pruned_and_never_compiled", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")
    ]
}

impl.Bind(ref.invariant("kcl_bounded_eval_timeout")) {
    verified_by = [impl.symbol("slow_kcl_evaluation_returns_a_compile_timeout", file = "crates/ael-kcl/tests/it/compiler_pipeline.rs")]
}
