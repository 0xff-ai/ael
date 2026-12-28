import ael
import ael.impl
import ael.ref

ael.Interface("workspace_format") {
    title = "Authored workspace"
    mechanism = "format"
    statement = "A manifest and KCL packages under .ael describe a single graph joined by typed entity references."
    description = "Authors can extend schemas in ext and declare active changes in changes. The compiler supplies .gen and may regenerate its contents."
    binds = [
        impl.Bind {
            code = [
                impl.File("schema/ael/base.k")
                impl.File("schema/ael/intent.k")
                impl.File("schema/ael/arch.k")
                impl.File("schema/ael/behavior.k")
                impl.File("schema/ael/reasoning.k")
                impl.File("schema/ael/ref/ref.k")
                impl.File("schema/ael/impl/bind.k")
                impl.File("schema/ael/change/change.k")
                impl.File("schema/packs/security/bind.k")
            ]
            verifiers = [impl.Symbol("multi_bind_security_pack_effects_and_init_workspace_e2e") {purpose = "Exercises bindings from two packs, verifier references, operation effects and security pack labels."}]
        }
    ]
}

ael.Invariant("package_isolation") {
    title = "Independent subsystem packages"
    statement = "An authored subsystem cannot import another subsystem to obtain its declarations."
    category = "consistency"
    scope = [ref.Component("ael_kcl")]
    binds = [
        impl.Bind {
            verifiers = [impl.Symbol("multilevel_extension_inheritance_and_root_import_isolation")]
            gaps = [impl.Gap {reason = "The rejected root import leaves direct imports between two nested siblings untested by this fixture."}]
        }
    ]
}

ael.Operation("load_workspace") {
    owner = ref.Component("ael_kcl")
    title = "Compile workspace packages"
    statement = "Discovers authored packages, checks import isolation and lowers valid declarations into a typed workspace with located diagnostics."
    exposed_on = ref.Interface("workspace_format")
    calls = [ref.Operation("build_and_check_graph")]
    effects = ["io"]
    post = ["Callers inspect compile diagnostics before relying on completeness. Healthy packages remain available for queries."]
    errors = {
        empty = "An initialized directory without authored KCL needs its first declaration."
        invalid_package = "A package error can leave a partial graph. Correct the reported source and reload before recording pins."
    }
    satisfies = [ref.Requirement("author_workspace")]
    preserves = [ref.Invariant("package_isolation")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("load_workspace"), impl.Symbol("WorkspaceLayout::compile"), impl.Symbol("load_portable")]
            verifiers = [
                impl.Symbol("kcl_schema_error_isolates_directory_preserves_spans_and_suppresses_cascade")
                impl.Symbol("cache_invalidates_on_sources_manifests_and_local_dependencies")
            ]
            gaps = [impl.Gap {reason = "Sequential edits cannot detect a cache entry compiled from different bytes during a concurrent save."}]
        }
    ]
}

ael.Decision("compile_snapshot") {
    title = "Compile the hashed inputs"
    statement = "Eligible Unix cache misses compile a private snapshot of the workspace inputs used to derive the cache key."
    rationale = "Reading files again by path could associate a later edit with an earlier digest and return it to unrelated sessions."
    affects = [ref.Operation("load_workspace")]
    motivated_by = [ref.Requirement("deterministic_verification")]
}

ael.Operation("build_and_check_graph") {
    owner = ref.Component("ael_model")
    title = "Build and validate graph"
    statement = "Indexes declarations and reverse references, merges overlays and evaluates static rules over the resulting graph."
    description = "Duplicate keys retain the first declaration and produce diagnostics. The security pack enables additional taint checks."
    errors = {unresolved = "Missing targets become diagnostics that identify the referring entity. Other entities remain queryable."}
    satisfies = [ref.Requirement("deterministic_verification")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("Graph::build_with_overlays"), impl.Symbol("RuleRunner::run_all")]
            verifiers = [
                impl.Symbol("reverse_indices_and_exact_resolution")
                impl.Symbol("static_checks_and_agent_diagnostics_fire_accurately")
            ]
            gaps = [impl.Gap {reason = "These fixtures would miss a duplicate key replacing the first entity or taint checks running with the pack disabled."}]
        }
    ]
}

ael.Invariant("language_pack_isolation") {
    title = "Grammar-free AST core and isolated language packs"
    statement = "The AST core never names concrete languages or ecosystem manifest parsers, and no language pack crate depends on a sibling language pack."
    category = "consistency"
    scope = [ref.Component("ael_ast"), ref.Component("ael_langs")]
    binds = [
        impl.Bind {
            verifiers = [impl.Symbol("language_boundaries_and_pack_crate_isolation")]
            gaps = [impl.Gap {reason = "The source and Cargo manifest guard checks crate dependencies and production AST tokens, not runtime Any downcasts for per-file FileData, ProjectModel slots, or ImportRef::data."}]
        }
    ]
}

ael.Operation("extract_and_index") {
    owner = ref.Component("ael_ast")
    title = "Index source evidence"
    statement = "Extracts symbol spans, labels and imports and resolves language-specific targets against the selected repository files."
    description = "Ignored tests remain available to verifier lookup. Import resolution can follow re-exports through files outside production coverage."
    effects = ["io"]
    errors = {ambiguous = "Multiple plausible targets require disambiguation before an anchor can identify one declaration."}
    preserves = [ref.Invariant("language_pack_isolation")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("SymbolIndex::build_with_registry"), impl.Symbol("SymbolIndex::build_from_source"), impl.Symbol("SymbolIndex::resolve_import")]
            verifiers = [
                impl.Symbol("verification_index_and_scoped_labels_work_across_ignored_paths")
                impl.Symbol("language_import_resolution_precedence_and_disambiguation")
            ]
            gaps = [impl.Gap {reason = "The import fixture does not establish Go module precedence. Finding an ignored test alone cannot rule out counting it as production."}]
        }
    ]
}
