"""ael-ast — Polyglot Tree-sitter symbol, label, import, and source-file indexer."""
import ael
import ael.impl
import ael.ref

ael.Component("ael_ast") {
    aliases   = ["symbols"]
    title = "AEL AST"
    statement = "Graph-agnostic polyglot Tree-sitter AST & symbol indexer (Rust, C, TypeScript/TSX, Go, Python), `@ael-label` comment extractor, import resolver, and `gix`-backed source file enumeration."
    uses      = [ref.component("tree_sitter"), ref.component("gix")]
    forbids   = [
        ref.component("ael_model")
        ref.component("ael_kcl")
        ref.component("ael_engine")
        ref.component("ael_mcp")
        ref.component("ael_cli")
        ref.component("kcl_runtime")
        ref.component("rmcp")
    ]
    satisfies = [ref.requirement("code_drift_grounding")]
}

ael.State(ref.component("ael_ast"), "symbol_index") {
    access      = "shared_read"
    form        = "store"
    persistence = "memory"
    title = "Symbol index"
    statement   = "Decoupled production `SymbolIndex` (symbols, imports, `@ael-label` spans) and repo-wide `VerificationIndex`."
}

ael.Operation(ref.component("ael_ast"), "extract_and_index") {
    title = "Extract and index"
    statement = "Parse source files with embedded Tree-sitter grammars to extract symbols, signatures, BLAKE3 AST `body_hash` digests on concrete declarations, imports, and `@ael-label` spans."
    writes    = [ref.component("ael_ast").state("symbol_index")]
    effects   = ["io"]
    satisfies = [ref.requirement("code_drift_grounding")]
}

impl.Bind(ref.component("ael_ast")) {
    owns = [impl.glob("crates/ael-ast/src/**")]
}

impl.Bind(ref.component("ael_ast").state("symbol_index")) {
    code = [
        impl.symbol("index::SymbolIndex")
        impl.symbol("index::VerificationIndex")
    ]
}

impl.Bind(ref.component("ael_ast").operation("extract_and_index")) {
    code = [
        impl.symbol("langs::extract_file")
        impl.symbol("git::repo_source_files")
    ]
}
