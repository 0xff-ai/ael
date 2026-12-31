import ael
import ael.ref

ael.Decision("layered_workspace") {
    title = "Layered runtime crates"
    statement = "The model defines shared semantics, the engine joins compiler and index results, and the CLI and WASI expose distinct runtimes."
    description = "Shared model, AST core, compiler and engine crates separate semantic rules, language indexing and runtime transports; a dedicated testkit crate supplies fixtures."
    rationale = "Native and browser reports need the same entity keys, graph rules and wire types even where only the specification is present."
    affects = [
        ref.Component("ael_model"), ref.Component("ael_langs"), ref.Component("ael_engine"), ref.Component("ael_cli")
        ref.Component("ael_ast"), ref.Component("ael_kcl"), ref.Component("ael_wasm")
    ]
    motivated_by = [ref.Requirement("deterministic_verification"), ref.Requirement("portable_compilation")]
}

ael.Decision("isolated_language_packs") {
    title = "Isolated language packs"
    statement = "The AST core defines grammar-free Language and ProjectModel traits, RegistryBuilder, and non-generic SymbolIndex, while each language pack lives in its own internal crate under ael-langs and registers itself via a single register(b) call without importing sibling language packs."
    rationale = "Crate-level isolation lets contributors edit one language grammar or ecosystem manifest parser with compiler-enforced boundaries and standalone tests."
    affects = [
        ref.Component("ael_ast"), ref.Component("ael_langs"), ref.Component("ael_project_npm")
        ref.Component("ael_lang_blood")
        ref.Component("ael_lang_c"), ref.Component("ael_lang_cuda"), ref.Component("ael_lang_csharp"), ref.Component("ael_lang_gdscript"), ref.Component("ael_lang_go"), ref.Component("ael_lang_java"), ref.Component("ael_lang_luau")
        ref.Component("ael_lang_python"), ref.Component("ael_lang_rust")
        ref.Component("ael_lang_solidity"), ref.Component("ael_lang_typescript")
    ]
    motivated_by = [ref.Requirement("author_workspace"), ref.Requirement("deterministic_verification")]
}

ael.Decision("neutral_index") {
    title = "Language facts before policy"
    statement = "ael-ast exposes normalized symbols, opaque language and import handles, and language-neutral capability and resolution queries. ael-engine enforces boundaries without matching language variants."
    rationale = "Repository discovery must work independently of KCL and graph rules, before the first declaration exists."
    affects = [ref.Component("ael_ast"), ref.Component("ael_langs"), ref.Component("ael_engine")]
    motivated_by = [ref.Requirement("author_workspace")]
}

ael.Decision("portable_projection") {
    title = "Project spec-only reports"
    statement = "The WASI compiler builds Workbench reports directly from the compiled model and marks unavailable analysis explicitly."
    rationale = "A browser can receive just the specification at a revision. It has no evidence about the repository's live imports or pinned signatures."
    rejected_alternatives = {link_native_engine = "The native engine brings Git and Tree-sitter dependencies into the WASI build."}
    affects = [ref.Component("ael_wasm"), ref.Component("ael_kcl"), ref.Component("workspace_data"), ref.Interface("workbench_reports")]
    motivated_by = [ref.Requirement("portable_compilation"), ref.Requirement("explore_workspace")]
}

ael.Tradeoff("in_memory_rebuild_vs_incremental_cache") {
    title = "Session reuse versus rebuild cost"
    statement = "Reusing independent session caches saves repeated work but makes fresh and incremental results harder to keep equivalent."
    rationale = "A changed ignore pattern affects both compilation and file selection. A moving Git ref can invalidate a previously correct comparison."
    via = [ref.State("engine_session")]
    sides = [
        ael.TradeoffSide {
            item = ref.Requirement("interactive_queries")
            direction = "improves"
            explanation = "An unchanged workspace can serve repeated queries from memory."
        }
        ael.TradeoffSide {
            item = ref.Requirement("deterministic_verification")
            direction = "degrades"
            explanation = "Every additional reuse path needs evidence that its inputs still match a cold evaluation."
        }
    ]
}

ael.Decision("split_session_caches") {
    title = "Separate session caches"
    statement = "The engine refreshes the specification, source index and immutable revision snapshots independently for each repository."
    rationale = "Source edits are common during an agent session and rarely require running the KCL compiler again."
    affects = [ref.Component("ael_engine"), ref.State("engine_session")]
    motivated_by = [ref.Tradeoff("in_memory_rebuild_vs_incremental_cache")]
}

ael.Decision("immutable_base") {
    title = "Resolve the base once"
    statement = "Each verification resolves its comparison base to one commit before enforcing protection, computing drift and comparing diagnostics."
    rationale = "A branch can move between stages. Comparing against different trees could suppress a new finding as pre-existing."
    affects = [ref.Component("ael_engine")]
    motivated_by = [ref.Requirement("deterministic_verification"), ref.Requirement("review_authority")]
    assumes = [ref.Assumption("trusted_base")]
}

ael.Decision("selective_pins") {
    title = "Pin reviewable evidence"
    statement = "Production symbols contribute signatures while verifier bodies contribute hashes of the covered content."
    rationale = "Routine implementation changes should preserve the contract. Weakening an assertion needs review."
    affects = [ref.State("pins"), ref.Operation("record_pins")]
    motivated_by = [ref.Requirement("review_changes"), ref.Invariant("static_evidence")]
}

ael.Decision("separate_transports") {
    title = "Separate control from browsing"
    statement = "The daemon reserves mutation and shutdown requests for local control and serves read-only reports over HTTP."
    rationale = "Opening a Workbench to readers must not give them the power to replace pins or terminate the session."
    affects = [ref.Component("ael_cli"), ref.Interface("local_control"), ref.Interface("workbench_reports")]
    motivated_by = [ref.Requirement("explore_workspace")]
}

ael.Decision("bounded_parallelism") {
    title = "Bound default worker threads"
    statement = "Initialize Rayon lazily only for indexing workloads, capping CLI runs at 8 threads and background daemons at half of available parallelism up to 4 unless RAYON_NUM_THREADS is set."
    rationale = "Short CLI runs and background refreshes share developer machines with editors, compilers and concurrent agents; capping default threads keeps peak RSS and futex contention low while preserving most of the parallel speedup."
    rejected_alternatives = {unbounded_rayon = "Letting Rayon saturate every hardware thread spikes peak RSS and lock contention for a small marginal speedup while disrupting sibling workloads."}
    affects = [ref.Component("ael_cli")]
    motivated_by = [ref.Requirement("interactive_queries"), ref.Requirement("agent_feedback")]
}

ael.Decision("one_state_directory") {
    title = "Keep user files in one directory"
    statement = "Compiled specs, hook sessions and daemon endpoints live below one per-user state directory, and each of the three deletes its own entries once they are unused for long enough."
    rationale = "A user can find, inspect and delete everything AEL keeps outside repositories in one place. Nothing in it is authored, so deleting it loses no work."
    rejected_alternatives = {
        directory_per_purpose = "Following the XDG cache, state and runtime directories separately spread the files over three roots, with different fallbacks on each platform."
        home_dot_ael = "A directory named .ael marks a workspace, so the home directory would look like one."
    }
    affects = [ref.Component("ael_cli"), ref.Component("ael_engine")]
    motivated_by = [ref.Requirement("interactive_queries"), ref.Requirement("agent_feedback")]
}
