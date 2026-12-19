import ael
import ael.impl
import ael.ref

ael.Interface("workspace_format") {
    title = "Authored workspace"
    mechanism = "format"
    statement = "A manifest and KCL packages under .ael describe a single graph joined by typed entity references."
    description = "Authors can extend schemas in ext and declare active changes in changes. The compiler supplies .gen and may regenerate its contents."
}

impl.Bind(ref.interface("workspace_format")) {
    code = [
        impl.file("schema/ael/base.k")
        impl.file("schema/ael/intent.k")
        impl.file("schema/ael/arch.k")
        impl.file("schema/ael/behavior.k")
        impl.file("schema/ael/reasoning.k")
        impl.file("schema/ael/ref/ref.k")
        impl.file("schema/ael/impl/bind.k")
        impl.file("schema/ael/change/change.k")
        impl.file("schema/packs/security/label.k")
    ]
    verified_by = [impl.symbol("multi_bind_security_pack_effects_and_init_workspace_e2e", purpose = "Exercises merging of bindings, verifier references, operation effects and security pack labels.")]
}

ael.Invariant("package_isolation") {
    title = "Independent subsystem packages"
    statement = "An authored subsystem cannot import another subsystem to obtain its declarations."
    category = "consistency"
    scope = [ref.component("ael_kcl")]
}

impl.Bind(ref.invariant("package_isolation")) {
    verified_by = [impl.symbol("multilevel_extension_inheritance_and_root_import_isolation")]
    unverified = [impl.Gap {reason = "The rejected root import leaves direct imports between two nested siblings untested by this fixture."}]
}

ael.Operation(ref.component("ael_kcl"), "load_workspace") {
    title = "Compile workspace packages"
    statement = "Discovers authored packages, checks import isolation and lowers valid declarations into a typed workspace with located diagnostics."
    interface = ref.interface("workspace_format")
    calls = [ref.component("ael_model").operation("build_and_check_graph")]
    effects = ["io"]
    post = ["Callers inspect compile diagnostics before relying on completeness. Healthy packages remain available for queries."]
    errors = {
        empty = "An initialized directory without authored KCL needs its first declaration."
        invalid_package = "A package error can leave a partial graph. Correct the reported source and reload before recording pins."
    }
    satisfies = [ref.requirement("author_workspace")]
    preserves = [ref.invariant("package_isolation")]
}

impl.Bind(ref.component("ael_kcl").operation("load_workspace")) {
    code = [impl.symbol("load_workspace"), impl.symbol("WorkspaceLayout::compile"), impl.symbol("load_portable")]
    verified_by = [
        impl.symbol("kcl_schema_error_isolates_directory_preserves_spans_and_suppresses_cascade")
        impl.symbol("cache_invalidates_on_sources_manifests_and_local_dependencies")
    ]
    unverified = [impl.Gap {reason = "Sequential edits cannot detect a cache entry compiled from different bytes during a concurrent save."}]
}

ael.Decision("compile_snapshot") {
    title = "Compile the hashed inputs"
    statement = "Eligible Unix cache misses compile a private snapshot of the workspace inputs used to derive the cache key."
    rationale = "Reading files again by path could associate a later edit with an earlier digest and return it to unrelated sessions."
    governs = [ref.component("ael_kcl").operation("load_workspace")]
    motivated_by = [ref.requirement("deterministic_verification")]
}

ael.Operation(ref.component("ael_model"), "build_and_check_graph") {
    title = "Build and validate graph"
    statement = "Indexes declarations and reverse references, merges overlays and evaluates static rules over the resulting graph."
    description = "Duplicate keys retain the first declaration and produce diagnostics. The security pack enables additional taint checks."
    errors = {unresolved = "Missing targets become diagnostics that identify the referring entity. Other entities remain queryable."}
    satisfies = [ref.requirement("deterministic_verification")]
}

impl.Bind(ref.component("ael_model").operation("build_and_check_graph")) {
    code = [impl.symbol("Graph::build_with_overlays"), impl.symbol("RuleRunner::run_all")]
    verified_by = [
        impl.symbol("reverse_indices_and_exact_resolution")
        impl.symbol("static_checks_and_agent_diagnostics_fire_accurately")
    ]
    unverified = [impl.Gap {reason = "These fixtures would miss a duplicate key replacing the first entity or taint checks running with the pack disabled."}]
}

ael.Invariant("language_pack_isolation") {
    title = "Grammar-free AST core and isolated language packs"
    statement = "The AST core never names concrete languages or ecosystem manifest parsers, and no language pack crate depends on a sibling language pack."
    category = "consistency"
    scope = [ref.component("ael_ast"), ref.component("ael_langs")]
}

impl.Bind(ref.invariant("language_pack_isolation")) {
    verified_by = [impl.symbol("language_boundaries_and_pack_crate_isolation")]
    unverified = [impl.Gap {reason = "The source and Cargo manifest guard checks crate dependencies and production AST tokens, not runtime Any downcasts for per-file FileData, ProjectModel slots, or ImportRef::data."}]
}

ael.Operation(ref.component("ael_ast"), "extract_and_index") {
    title = "Index source evidence"
    statement = "Extracts symbol spans, labels and imports and resolves language-specific targets against the selected repository files."
    description = "Ignored tests remain available to verifier lookup. Import resolution can follow re-exports through files outside production coverage."
    effects = ["io"]
    errors = {ambiguous = "Multiple plausible targets require disambiguation before an anchor can identify one declaration."}
    preserves = [ref.invariant("language_pack_isolation")]
}

impl.Bind(ref.component("ael_ast").operation("extract_and_index")) {
    code = [impl.symbol("SymbolIndex::build_with_registry"), impl.symbol("SymbolIndex::build_from_source"), impl.symbol("SymbolIndex::resolve_import")]
    verified_by = [
        impl.symbol("verification_index_and_scoped_labels_work_across_ignored_paths")
        impl.symbol("language_import_resolution_precedence_and_disambiguation")
    ]
    unverified = [impl.Gap {reason = "The import fixture does not establish Go module precedence. Finding an ignored test alone cannot rule out counting it as production."}]
}
