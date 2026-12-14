use crate::render;
use ael_engine::{BreakingChange, CheckOptions, DiffTarget, Engine, EngineConfig, GitRev};
use ael_model::{Rule, Severity};
use ael_testkit::TestRepo;

#[test]
fn contract_text_requires_review_but_passes_the_breaking_gate() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]);
    let spec = |text| {
        format!(
            r#"import ael
ael.Requirement("store") {{ title = "Store", statement = "{text}" }}
"#
        )
    };
    repo.spec("system.k", &spec("Stores records."));
    repo.commit("base");
    repo.spec("system.k", &spec("Stores records on disk."));
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .unwrap();
    let md = render::diff(&report, false);
    assert!(
        md.contains("Status: human review required") && md.contains("passes `--fail-on-breaking`"),
        "{md}"
    );
}

#[test]
fn structural_addition_prompts_granularity_review() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", "import ael\n");
    repo.commit("base");
    repo.spec(
        "system.k",
        r#"import ael
ael.Component("extra_comp") { title = "Fixture", statement = "Pure structural addition." }
"#,
    );
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .unwrap();
    assert!(render::diff(&report, false).contains("Review note (granularity)"));
}

#[test]
fn diff_emits_verify_rerun_required_with_source_loc_relocked_label_and_gate_banner() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("ledger_repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("ledger") {
    title = "Fixture", statement = "Ledger component."
}

ael.Invariant("wal_before_balance") {
    category  = "safety"
    title = "Fixture", statement = "WAL must flush before balance update."
    scope     = [ref.component("ledger")]
}

ael.Operation(ref.component("ledger"), "transfer") {
    title = "Fixture", statement = "Transfer funds."
    preserves = [ref.invariant("wal_before_balance")]
}

impl.Bind(ref.component("ledger")) {
    owns = [impl.glob("src/ledger/**")]
}

impl.Bind(ref.component("ledger").operation("transfer")) {
    code = [impl.symbol("Ledger::transfer_count")]
}

impl.Bind(ref.invariant("wal_before_balance")) {
    verified_by = [
        impl.symbol("test_wal_before_balance"),
        impl.label("wal_barrier"),
    ]
}
"#,
        )
        .write(
            "src/ledger/mod.rs",
            r#"pub struct Ledger;

impl Ledger {
    pub fn transfer_count(&self, n: u64) -> u64 {
        n + 1
    }

    pub fn guard_wal(&self, n: u64) -> u64 {
        // @ael-label wal_barrier
        if n == 0 {
            return 0;
        }
        n
    }
}
"#,
        )
        .write(
            "tests/ledger_tests.rs",
            "#[test]\nfn test_wal_before_balance() {\n    assert_eq!(1, 1);\n}\n",
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().expect("write baseline lock");
    let v1 = repo.commit("v1 baseline with lock");

    // 1. Edit only `transfer_count` (without touching `@ael-label wal_barrier`):
    //    emits `verify/rerun-required` (warning-only, non-breaking).
    repo.write(
        "src/ledger/mod.rs",
        r#"pub struct Ledger;

impl Ledger {
    pub fn transfer_count(&self, n: u64) -> u64 {
        n + 2
    }

    pub fn guard_wal(&self, n: u64) -> u64 {
        // @ael-label wal_barrier
        if n == 0 {
            return 0;
        }
        n
    }
}
"#,
    );

    let warning_diff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();

    // Verification reminder uses `Rule::VerifyRerunRequired`, cites triggering file + symbol,
    // and attaches source `loc` in `src/ledger/mod.rs` (not `.ael/system.k`).
    assert!(
        !warning_diff
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::ArchInvariantCoverage),
        "ael diff must not misuse arch/invariant-coverage"
    );
    let inv_diag = warning_diff
        .drift_findings
        .iter()
        .find(|d| d.rule == Rule::VerifyRerunRequired)
        .unwrap_or_else(|| {
            panic!(
                "expected verify/rerun-required, got: {:?}",
                warning_diff.drift_findings
            )
        });
    assert_eq!(inv_diag.severity, Severity::Warning);
    assert!(
        inv_diag.message.contains("src/ledger/mod.rs")
            && inv_diag.message.contains("Ledger::transfer_count")
            && inv_diag.message.contains("verified by:"),
        "unexpected verification reminder message: {}",
        inv_diag.message
    );
    let loc = inv_diag.loc.as_ref().expect("source provenance loc");
    assert!(
        loc.file.ends_with("src/ledger/mod.rs"),
        "loc must point to changed source file, not .ael/system.k: {loc:?}"
    );
    assert_eq!(loc.line, 4);

    assert!(!warning_diff.has_breaking_changes());
    assert!(!render::diff(&warning_diff, false).contains("**Gate:**"));
    let pass_md = render::diff(&warning_diff, true);
    assert!(
        pass_md.contains("**Gate:** PASS (warnings do not fail --fail-on-breaking)"),
        "expected PASS gate line in gated markdown:\n{pass_md}"
    );

    // 2. Now edit the `@ael-label wal_barrier` critical section WITHOUT re-locking:
    //    `ael diff --fail-on-breaking` MUST block with `drift/label-modified` (Error).
    repo.write(
        "src/ledger/mod.rs",
        r#"pub struct Ledger;

impl Ledger {
    pub fn transfer_count(&self, n: u64) -> u64 {
        n + 2
    }

    pub fn guard_wal(&self, n: u64) -> u64 {
        // @ael-label wal_barrier
        if n == 0 {
            return 42;
        }
        n
    }
}
"#,
    );

    let unlocked_diff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        unlocked_diff
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftLabelModified
                && d.severity == Severity::Error
                && d.message.contains("wal_barrier")),
        "label drift without a re-lock"
    );
    assert!(unlocked_diff.has_breaking_changes());
    let fail_md = render::diff(&unlocked_diff, true);
    assert!(
        fail_md.contains("**Gate:** FAIL"),
        "expected FAIL gate line in gated markdown:\n{fail_md}"
    );

    // 3. Re-lock `.ael/ael.lock` via `engine.lock()`: a matching re-lock passes automation
    //    and renders in `Locked changes — review required`.
    let lock_report = engine.lock().expect("re-lock lockfile");
    let lock_txt = render::lock(&lock_report);
    assert!(
        lock_txt.contains("delta:     1 changed")
            && lock_txt.contains("label `wal_barrier` on `invariant.wal_before_balance` (updated)"),
        "expected the lock delta to list only the label (bodies are not locked):\n{lock_txt}"
    );

    let relocked_diff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        !relocked_diff.has_breaking_changes(),
        "a matching re-lock must pass automation: {:?}",
        relocked_diff.diff.breaking_changes
    );
    assert_eq!(relocked_diff.locked_changes.len(), 1);
    assert_eq!(
        relocked_diff.locked_changes[0].status,
        ael_engine::LockedChangeStatus::Relocked
    );
    let review_md = render::diff(&relocked_diff, true);
    assert!(
        review_md.contains("Locked changes — review required")
            && review_md.contains("**Gate:** PASS (review required"),
        "expected review-required section in gated markdown:\n{review_md}"
    );
}

#[test]
fn non_waivable_lock_waiver_fails_check_and_diff_while_waivable_drift_waiver_applies_in_both() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "Fixture", statement = "Component A."
    forbids = [ref.component("b")]
    preserves = [ref.invariant("checked")]
}
ael.Component("b") { title = "Fixture", statement = "Component B." }
ael.Invariant("checked") {
    category = "safety"
    title = "Fixture", statement = "Checked invariant."
    scope = [ref.component("a")]
}
impl.Bind(ref.component("a")) { owns = [impl.glob("src/a.rs")] }
impl.Bind(ref.component("b")) { owns = [impl.glob("src/b.rs")] }
impl.Bind(ref.invariant("checked")) { verified_by = [impl.symbol("test_checked")] }
"#,
        )
        .write("src/a.rs", "pub fn alpha() {}\n")
        .write("src/b.rs", "pub fn beta() {}\n")
        .write("tests/check_test.rs", "#[test]\nfn test_checked() {}\n");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().expect("lock baseline");
    let v1 = repo.commit("v1");

    // 1. Waiver targeting `drift/verifier-modified` MUST be rejected in BOTH `check` and `diff`.
    repo.spec(
        "changes/bad_waiver.k",
        r#"import ael.change
import ael.ref

change.Change("bad_waiver") {
    title = "Fixture", statement = "Try to waive verifier-modified."
    rationale = "Should be rejected."
    base = "HEAD"
    waivers = [
        change.Waiver {
            rule = "drift/verifier-modified"
            scope = [ref.invariant("checked")]
            reason = "Not allowed."
        }
    ]
}
"#,
    );
    let chk = engine
        .check(&CheckOptions {
            allow_spec_edit: true,
            ..Default::default()
        })
        .unwrap();
    assert!(!chk.passed());
    assert!(
        chk.diagnostics()
            .iter()
            .any(|d| d.rule == Rule::SpecInvalidWaiver
                && d.severity == Severity::Error
                && d.message.contains("drift/verifier-modified")),
        "check rejects lock rule waiver"
    );
    let dff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(dff.has_breaking_changes());
    assert!(
        dff.drift_findings
            .iter()
            .any(|d| d.rule == Rule::SpecInvalidWaiver
                && d.severity == Severity::Error
                && d.message.contains("drift/verifier-modified")),
        "diff rejects lock rule waiver"
    );

    // 2. Replace with a valid scoped waiver on `arch/forbidden-dep` plus an unused waiver on
    //    `drift/signature-changed`: both `check` and `diff` apply the waiver, suppress breaking,
    //    and report applied + unused waivers cleanly.
    repo.spec(
        "changes/bad_waiver.k",
        r#"import ael.change
import ael.ref

change.Change("mig_dep") {
    title = "Fixture", statement = "Temporary forbidden import waiver."
    rationale = "Migration in flight."
    base = "HEAD"
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("a")]
            reason = "Temporary call during split."
        }
        change.Waiver {
            rule = "drift/signature-changed"
            scope = [ref.component("b")]
            reason = "Unused placeholder."
        }
    ]
}
"#,
    );
    repo.write(
        "src/a.rs",
        "use crate::b::beta;\npub fn alpha() { beta(); }\n",
    );

    let chk_waived = engine
        .check(&CheckOptions {
            allow_spec_edit: true,
            ..Default::default()
        })
        .unwrap();
    assert!(
        chk_waived.passed(),
        "waived forbidden-dep should pass check"
    );
    let chk_txt = render::check(&chk_waived);
    assert!(
        chk_txt.contains("waived:")
            && chk_txt.contains("arch/forbidden-dep")
            && chk_txt.contains("unused waivers:")
            && chk_txt.contains("drift/signature-changed"),
        "expected both applied and unused waivers in check text:\n{chk_txt}"
    );

    let dff_waived = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        !dff_waived.has_breaking_changes(),
        "waived forbidden-dep must not fail diff --fail-on-breaking: {:?}",
        dff_waived.diff.breaking_changes
    );
    assert_eq!(dff_waived.waived_drift.len(), 1);
    assert_eq!(dff_waived.unmatched_waivers.len(), 1);
    let dff_md = render::diff(&dff_waived, false);
    assert!(
        dff_md.contains("Waived in this diff") && dff_md.contains("unmatched in this diff"),
        "expected waived + unmatched waiver sections in diff markdown:\n{dff_md}"
    );
}

#[test]
fn diff_flags_added_kcl_mod_ignore_as_breaking_and_removed_ignore_as_non_breaking() {
    let mut repo = TestRepo::new();
    repo.write(
        ".ael/kcl.mod",
        "[package]\nname = \"repo\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n\n[ael]\nignore = [\"legacy/**\"]\n",
    )
    .spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("engine") { title = "Engine", statement = "Engine." }
impl.Bind(ref.component("engine")) { owns = [impl.glob("packages/engine/src/**")] }
"#,
    )
    .write("packages/engine/src/index.ts", "export const x = 1;\n");
    let base = GitRev::parse(repo.commit("base")).unwrap();

    // Adding an ignore pattern (even for an unowned path) must be flagged under Breaking changes.
    repo.write(
        ".ael/kcl.mod",
        "[package]\nname = \"repo\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n\n[ael]\nignore = [\"legacy/**\", \"packages/unowned/**\"]\n",
    );
    let head_added =
        DiffTarget::Revision(GitRev::parse(repo.commit("add ignore pattern")).unwrap());
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.diff(&base, &head_added).unwrap();
    assert!(report.has_breaking_changes(), "{report:?}");
    assert!(
        report.diff.breaking_changes.iter().any(|bc| matches!(
            bc,
            BreakingChange::ConfigChanged { field, detail }
                if field == "kcl.mod [ael].ignore" && detail.contains("packages/unowned/**")
        )),
        "{:?}",
        report.diff.breaking_changes
    );
    let md = render::diff(&report, false);
    assert!(
        md.contains("Status: FAIL") && md.contains("--fail-on-breaking"),
        "{md}"
    );
    assert!(md.contains("## Breaking changes"), "{md}");
    assert!(md.contains("packages/unowned/**"), "{md}");

    // Removing an ignore pattern tightens coverage and must not be breaking.
    let mid = GitRev::parse(match &head_added {
        DiffTarget::Revision(r) => r.as_str().to_owned(),
        DiffTarget::Worktree => unreachable!(),
    })
    .unwrap();
    repo.write(
        ".ael/kcl.mod",
        "[package]\nname = \"repo\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n\n[ael]\nignore = [\"legacy/**\"]\n",
    );
    let head_removed =
        DiffTarget::Revision(GitRev::parse(repo.commit("remove ignore pattern")).unwrap());
    let report_removed = engine.diff(&mid, &head_removed).unwrap();
    assert!(
        !report_removed.has_breaking_changes(),
        "{:?}",
        report_removed.diff.breaking_changes
    );
}
