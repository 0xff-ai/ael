import ael.ref
import ext
import packs.work as work

# Language enforcement backlog

ext.WorkItem("harden_builtin_offline_resolvers") {
    title = "Harden existing 5 built-in offline resolvers"
    statement = "Close import and symbol resolution gaps across TypeScript/JS, Go, Python, Rust, and C in crates/ael-ast."
    kind = "feature"
    priority = "p1"
    status = "proposed"
    area = "ast"
    milestone = work.milestone("language_enforcement")
    targets = [ref.component("ael_ast")]
    motivated_by = [
        ref.requirement("deterministic_verification")
        ref.invariant("import_resolution_confined_to_repo")
    ]
    plan = "TS/JS: CommonJS require/module.exports, #imports, pnpm-workspace.yaml; Go: go.work and subtest anchors; Python: namespace packages and decorated methods; Rust: tighten external-import filtering; C: symbol-level forbids for god-headers."
}

ext.WorkItem("expand_builtin_offline_ast_extractors") {
    title = "Add built-in offline AST extractors for Java, C++, C#, Kotlin"
    statement = "Add tree-sitter offline module, import, signature, and test extractors for Java, C++, C#, and Kotlin while keeping local hooks millisecond-fast."
    kind = "feature"
    priority = "p2"
    status = "proposed"
    area = "ast"
    milestone = work.milestone("language_enforcement")
    targets = [ref.component("ael_ast")]
    motivated_by = [ref.requirement("deterministic_verification")]
}

ext.WorkItem("optional_batch_scip_ingestion") {
    title = "Add optional batch --scip index ingestion"
    statement = "Accept standard index.scip protobufs in CI and discovery for compiler-grade resolution and lsp-to-scip long-tail language coverage without live LSP daemons."
    kind = "feature"
    priority = "p2"
    status = "proposed"
    area = "ast"
    milestone = work.milestone("language_enforcement")
    targets = [
        ref.component("ael_ast")
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    plan = "Keep live LSP servers out of the hot edit path; ingest index.scip from native SCIP indexers (rust-analyzer, scip-typescript, scip-go, scip-python, scip-clang, etc.) and generic lsp-to-scip bridges."
}

# v2 / research — Revisit after pilot results

ext.WorkItem("ast_polymorphism_and_c_callbacks") {
    title = "AST polymorphism and C callback discovery"
    statement = "Capture trait impls, TS extends/implements, Python base classes, and C address-taken callback registration in ael-ast."
    kind = "research"
    priority = "p3"
    status = "deferred"
    area = "ast"
    milestone = work.milestone("v2_research")
    targets = [ref.component("ael_ast")]
    revisit_when = "Pilot miss analysis points to missing extension-point or C callback signals."
}

ext.WorkItem("sqlite_discovery_snapshot") {
    title = "SQLite discovery snapshot (ael index / ael query)"
    statement = "Evaluate exporting a SQLite discovery snapshot with a schema card for smaller coding models."
    kind = "research"
    priority = "p3"
    status = "deferred"
    area = "engine"
    milestone = work.milestone("v2_research")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    revisit_when = "An N>=5 eval shows smaller models reach equal sensitivity in fewer turns with SQLite + schema card than bounded CLI commands + --jsonl."
}

ext.WorkItem("progressive_brownfield_scope") {
    title = "Progressive brownfield adoption ([ael] scope)"
    statement = "Support an optional [ael] scope allowlist alongside [ael] ignore so large legacy repos can onboard high-risk subsystems first."
    kind = "feature"
    priority = "p2"
    status = "deferred"
    area = "kcl"
    milestone = work.milestone("v2_research")
    targets = [
        ref.component("ael_kcl")
        ref.component("ael_engine")
    ]
    motivated_by = [ref.requirement("meet_in_the_middle_onboarding")]
    revisit_when = "Pilot onboarding results on large brownfield repositories show full-repo ownership is a blocker."
}
