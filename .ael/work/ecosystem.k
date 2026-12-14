import ael.ref
import ext
import packs.work as work

# P1 — Eval harness, methodology, and observability

ext.WorkItem("rebuild_ael_evals_v01_harbor") {
    title = "Rebuild ael-evals cleanly at v0.1 on Harbor"
    statement = "Rewrite ael-evals around 6 CLI verbs on Harbor with SWE-bench Pro, SWE-bench Multilingual, Gold Patch Replay, read-only localization, and an independent CI-linter suite."
    kind = "eval"
    priority = "p1"
    status = "ready"
    area = "evals"
    milestone = work.milestone("p1_evals")
    plan = "Tag legacy-final and rewrite in place around calibrate, author, replay, execute, query, report across claude-code, codex, agy, and pi with byte-identical delivery across md, ael-md, ael, and ael-hooks."
    links = ["file:///home/ubuntu/.gemini/antigravity-cli/brain/43d2dce7-e5d4-4e09-b61b-73a362a23e13/ael-evals-v01-spec.md"]
}

ext.WorkItem("enforce_evals_v01_provenance_hygiene") {
    title = "Enforce v0.1 statistical and provenance hygiene in ael-evals"
    statement = "Enforce ancestors-only Git history, earliest-seed authoring, native cache_write cost accounting, clustered bootstrap CIs, and transcript leak audits."
    kind = "eval"
    priority = "p1"
    status = "ready"
    area = "evals"
    milestone = work.milestone("p1_evals")
    depends_on = [work.item("rebuild_ael_evals_v01_harbor")]
}

ext.WorkItem("harness_agnostic_map_card_injection") {
    title = "Support map-card injection across non-Claude harnesses"
    statement = "Provide a lightweight ael map --card startup injection recipe beyond Claude's session-start hook to eliminate cold-start discovery overhead."
    kind = "feature"
    priority = "p1"
    status = "ready"
    area = "cli"
    milestone = work.milestone("p1_evals")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    motivated_by = [ref.requirement("agent_hook_and_cli_distribution")]
    observed = "On fjall, DeepSeek Flash spent ~23% more tokens (+6 turns) discovering .ael/ via CLI vs none, while a preloaded map card eliminated the overhead."
}

# ael.sh — Hosted Workbench links

ext.WorkItem("reenable_ael_sh_moving_ref_links") {
    title = "Re-enable moving-ref repository links on ael.sh safely"
    statement = "Resolve moving branch and default-branch links via git smart-HTTP ls-refs with negative caching and per-IP rate limiting so bot traffic cannot exhaust GitHub API quota."
    kind = "feature"
    priority = "p1"
    status = "proposed"
    area = "site"
    milestone = work.milestone("ael_sh_workbench")
    targets = [ref.component("workbench_ui")]
    motivated_by = [ref.requirement("live_and_browser_workbench")]
    observed = "GITHUB_REF_LOOKUPS is off in production because scanners hitting arbitrary owner/repo paths trigger uncached GitHub REST calls and exhaust the token rate limit."
    plan = "1) Resolve refs over git smart-HTTP protocol v2 ls-refs (tokenless, public-only); 2) negative-cache 404 misses for 10-30 min; 3) add per-IP Workers Rate Limiting backstop; then enable GITHUB_REF_LOOKUPS=on."
}
