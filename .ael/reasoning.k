import ael
import ael.ref

ael.Decision("layered_workspace") {
    title = "Layered runtime crates"
    statement = "The model defines shared semantics, the engine joins compiler and index results, and the CLI and WASI expose distinct runtimes."
    description = "Shared model, AST core, compiler and engine crates separate semantic rules, language indexing and runtime transports; a dedicated testkit crate supplies fixtures."
    rationale = "Native and browser reports need the same entity keys, graph rules and wire types even where only the specification is present."
    affects = [
        ref.component("ael_model"), ref.component("ael_langs"), ref.component("ael_engine"), ref.component("ael_cli")
        ref.component("ael_ast"), ref.component("ael_kcl"), ref.component("ael_wasm")
    ]
    motivated_by = [ref.requirement("deterministic_verification"), ref.constraint("portable_compilation")]
}

ael.Decision("isolated_language_packs") {
    title = "Isolated language packs"
    statement = "The AST core defines grammar-free Language and ProjectModel traits, RegistryBuilder, and non-generic SymbolIndex, while each language pack lives in its own internal crate under ael-langs and registers itself via a single register(b) call without importing sibling language packs."
    rationale = "Crate-level isolation lets contributors edit one language grammar or ecosystem manifest parser with compiler-enforced boundaries and standalone tests."
    affects = [
        ref.component("ael_ast"), ref.component("ael_langs"), ref.component("ael_project_npm")
        ref.component("ael_lang_c"), ref.component("ael_lang_cuda"), ref.component("ael_lang_csharp"), ref.component("ael_lang_gdscript"), ref.component("ael_lang_go"), ref.component("ael_lang_java"), ref.component("ael_lang_luau")
        ref.component("ael_lang_python"), ref.component("ael_lang_rust")
        ref.component("ael_lang_solidity"), ref.component("ael_lang_typescript")
    ]
    motivated_by = [ref.requirement("author_workspace"), ref.requirement("deterministic_verification")]
}

ael.Decision("neutral_index") {
    title = "Language facts before policy"
    statement = "ael-ast exposes normalized symbols and labels, opaque language and import handles, and language-neutral capability and resolution queries. ael-engine enforces boundaries without matching language variants."
    rationale = "Repository discovery must work independently of KCL and graph rules, before the first declaration exists."
    affects = [ref.component("ael_ast"), ref.component("ael_langs"), ref.component("ael_engine")]
    motivated_by = [ref.requirement("author_workspace")]
}

ael.Decision("complete_query_results") {
    title = "Return all matches in one call"
    statement = "Scan and challenge return every match within the requested scope in one call. Evidence lists and pin deltas follow the same rule."
    rationale = "An agent cannot predict how many matches a query will yield and may act on the first page without requesting another. A cutoff can hide the entry point or verifier that would change its decision."
    description = "Broad queries can produce large reports. Callers can narrow the question by path, component or finding kind. Git history windows define which commits to examine. Setup previews and PR comment size budgets apply only to those presentations."
    affects = [
        ref.component("ael_engine").operation("survey_repository")
        ref.component("ael_engine").operation("challenge_spec")
        ref.component("ael_cli")
    ]
    motivated_by = [ref.requirement("author_workspace"), ref.requirement("edit_guidance"), ref.requirement("review_changes")]
}

ael.Decision("portable_projection") {
    title = "Project spec-only reports"
    statement = "The WASI compiler builds Workbench reports directly from the compiled model and marks unavailable analysis explicitly."
    rationale = "A browser can receive just the specification at a revision. It has no evidence about the repository's live imports or pinned signatures."
    rejected_alternatives = {link_native_engine = "The native engine brings Git and Tree-sitter dependencies into the WASI build."}
    affects = [ref.component("ael_wasm"), ref.component("ael_kcl"), ref.component("workspace_data"), ref.interface("workbench_reports")]
    motivated_by = [ref.constraint("portable_compilation"), ref.requirement("explore_workspace")]
}

ael.Tradeoff("in_memory_rebuild_vs_incremental_cache") {
    title = "Session reuse versus rebuild cost"
    statement = "Reusing independent session caches saves repeated work but makes fresh and incremental results harder to keep equivalent."
    rationale = "A changed ignore pattern affects both compilation and file selection. A moving Git ref can invalidate a previously correct comparison."
    via = [ref.component("ael_engine").state("engine_session")]
    sides = [
        ael.TradeoffSide {
            item = ref.requirement("interactive_queries")
            direction = "improves"
            explanation = "An unchanged workspace can serve repeated queries from memory."
        }
        ael.TradeoffSide {
            item = ref.requirement("deterministic_verification")
            direction = "degrades"
            explanation = "Every additional reuse path needs evidence that its inputs still match a cold evaluation."
        }
    ]
}

ael.Decision("split_session_caches") {
    title = "Separate session caches"
    statement = "The engine refreshes the specification, source index and immutable revision snapshots independently for each repository."
    rationale = "Source edits are common during an agent session and rarely require running the KCL compiler again."
    affects = [ref.component("ael_engine"), ref.component("ael_engine").state("engine_session")]
    motivated_by = [ref.tradeoff("in_memory_rebuild_vs_incremental_cache")]
}

ael.Decision("immutable_base") {
    title = "Resolve the base once"
    statement = "Each verification resolves its comparison base to one commit before enforcing protection, computing drift and comparing diagnostics."
    rationale = "A branch can move between stages. Comparing against different trees could suppress a new finding as pre-existing."
    affects = [ref.component("ael_engine")]
    motivated_by = [ref.requirement("deterministic_verification"), ref.constraint("review_authority")]
    assumes = [ref.assumption("trusted_base")]
}

ael.Decision("selective_pins") {
    title = "Pin reviewable evidence"
    statement = "Production symbols contribute signatures while verifier bodies and labeled regions contribute hashes of the covered content."
    rationale = "Routine implementation changes should preserve the contract. Weakening an assertion or changing an explicitly guarded section needs review."
    affects = [ref.component("ael_engine").state("pins"), ref.component("ael_engine").operation("record_pins")]
    motivated_by = [ref.requirement("review_changes"), ref.constraint("static_evidence")]
}

ael.Decision("separate_transports") {
    title = "Separate control from browsing"
    statement = "The daemon reserves mutation and shutdown requests for local control and serves read-only reports over HTTP."
    rationale = "Opening a Workbench to readers must not give them the power to replace pins or terminate the session."
    affects = [ref.component("ael_cli"), ref.interface("local_control"), ref.interface("workbench_reports")]
    motivated_by = [ref.requirement("explore_workspace")]
}

ael.Decision("bounded_parallelism") {
    title = "Bound default worker threads"
    statement = "Initialize Rayon lazily only for indexing workloads, capping CLI runs at 8 threads and background daemons at half of available parallelism up to 4 unless RAYON_NUM_THREADS is set."
    rationale = "Short CLI runs and background refreshes share developer machines with editors, compilers and concurrent agents; capping default threads keeps peak RSS and futex contention low while preserving most of the parallel speedup."
    rejected_alternatives = {unbounded_rayon = "Letting Rayon saturate every hardware thread spikes peak RSS and lock contention for a small marginal speedup while disrupting sibling workloads."}
    affects = [ref.component("ael_cli"), ref.component("ael_cli").config("worker_threads")]
    motivated_by = [ref.requirement("interactive_queries"), ref.requirement("agent_feedback")]
}
