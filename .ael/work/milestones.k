import packs.work as work

work.Milestone("p0_trust") {
    title = "Trust, enforcement, and CI correctness"
    statement = "Close silent contract bypasses across diff, check, contract, and agent-facing diagnostics."
    target_window = "horizon_1"
}

work.Milestone("p1_evals") {
    title = "Eval harness, methodology, and observability"
    statement = "Rebuild ael-evals v0.1 on Harbor with strict provenance hygiene and harness-agnostic map cards."
    target_window = "horizon_1"
}

work.Milestone("p1_kcl_ergonomics") {
    title = "KCL authoring and diagnostic ergonomics"
    statement = "Improve typo isolation, near/fix suggestions, diagnostic labels, and entity-count parity."
    target_window = "horizon_1"
}

work.Milestone("p2_steady_state") {
    title = "Steady-state CLI, contract, hook, and lock ergonomics"
    statement = "Polish daily developer and agent workflows across contract, check, lock, hooks, and skills."
    target_window = "horizon_1"
}

work.Milestone("language_enforcement") {
    title = "Language enforcement expansion"
    statement = "Harden the five built-in offline resolvers, add JVM/C++/C# extractors, and support batch SCIP ingestion."
    target_window = "horizon_2"
}

work.Milestone("v2_research") {
    title = "v2 and research bets"
    statement = "Deferred discovery, polymorphism, and progressive brownfield mechanisms gated on pilot eval results."
    target_window = "post_eval_a"
}

work.Milestone("ael_sh_workbench") {
    title = "Hosted Workbench links on ael.sh"
    statement = "Re-enable moving-ref repository links on ael.sh without exposing GitHub API quota to bot traffic."
    target_window = "horizon_1"
}

work.Milestone("packs_and_queries") {
    title = "Generic packs, queries, and Workbench views"
    statement = "Generalize pack records, Ref reverse-indexing, pack-agnostic ael query, and capability-driven Workbench views without per-pack CLI hardcoding."
    target_window = "horizon_2"
}
