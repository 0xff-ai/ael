import ael.ref
import ext
import packs.work as work

ext.WorkItem("fix_diff_broken_anchors") {
    title = "Fix ael diff broken-anchor attribution"
    statement = "Make ael diff --fail-on-breaking catch renamed anchored symbols, populate impacted_invariants, and avoid misattributing unanchored invariants."
    kind = "bug"
    priority = "p0"
    status = "ready"
    area = "model"
    milestone = work.milestone("p0_trust")
    targets = [
        ref.component("ael_model")
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    motivated_by = [ref.invariant("semantic_diff_separates_breaking_from_prose")]
    observed = "Renaming an anchored symbol (Engine::check) makes ael check exit 1 with an exact fix, whereas ael diff --fail-on-breaking exits 0, leaves impacted_invariants empty, prints a mangled path, and blames unanchored invariant.readonly_spec."
    acceptance = [
        "ael diff --fail-on-breaking exits non-zero when an anchored symbol is renamed or removed."
        "impacted_invariants lists only invariants actually anchored or preserved by the broken symbol."
    ]
}

ext.WorkItem("surface_unverified_prose_invariants") {
    title = "Surface prose-only invariants and spec-only effect forbids"
    statement = "Print a compact review-required section on ael check and ael contract for touched invariants or forbidden effects lacking code-level falsifiers."
    kind = "feature"
    priority = "p0"
    status = "ready"
    area = "engine"
    milestone = work.milestone("p0_trust")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    motivated_by = [
        ref.requirement("per_file_edit_contracts")
        ref.requirement("deterministic_verification")
    ]
    observed = "In ael-evals (fjall T2U), DeepSeek implemented a skip_wal bypass once ael check went green because wal_before_memtable had no code-level falsifier; effects.forbids only checks declared spec calls."
    plan = "Print touched invariants and forbidden effects with no code falsifier as review-required on check/contract, and steer authors toward @ael-label on critical guard sites so bypass branches trigger drift/label-modified."
}

ext.WorkItem("hide_bypass_hints_and_scaffold_ci") {
    title = "Remove bypass hints from diagnostics and scaffold CI"
    statement = "Keep local bypass flags out of agent-facing diagnostics and add optional GitHub Actions workflow plus CODEOWNERS scaffolding to ael setup."
    kind = "feature"
    priority = "p0"
    status = "ready"
    area = "cli"
    milestone = work.milestone("p0_trust")
    targets = [
        ref.component("ael_engine")
        ref.component("ael_cli")
    ]
    motivated_by = [
        ref.requirement("read_only_spec_trust_model")
        ref.invariant("readonly_spec_fail_closed")
        ref.invariant("non_waivable_trust_rules")
    ]
    observed = "spec/readonly and pre-commit rejections print ael check --allow-spec-edit and git -c ael.allowSpecEdit=true commit directly in output, while CI merge-base enforcement and CODEOWNERS on /.ael/ and /.github/ must be copied by hand."
}
