use crate::{FailOn, render};
use ael_engine::{
    BreakingChange, CheckOptions, CheckReport, DiffReport, DiffTarget, Engine, EngineConfig, GitRev,
};
use ael_model::{Rule, Severity};
use ael_testkit::{TestRepo, kcl};

pub(super) fn engine(repo: &TestRepo) -> Engine {
    Engine::new(EngineConfig::new(repo.root())).unwrap()
}

pub(super) fn worktree_diff(repo: &TestRepo) -> DiffReport {
    engine(repo)
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .unwrap()
}

fn diff_since(engine: &mut Engine, base: &str) -> DiffReport {
    engine
        .diff(&GitRev::parse(base).unwrap(), &DiffTarget::Worktree)
        .unwrap()
}

fn check(engine: &mut Engine) -> CheckReport {
    engine
        .check(&CheckOptions {
            allow_spec_edit: true,
            ..Default::default()
        })
        .unwrap()
}

fn drift_error(report: &DiffReport, rule: Rule, text: &str) -> bool {
    report
        .drift_findings
        .iter()
        .any(|d| d.rule == rule && d.severity == Severity::Error && d.message.contains(text))
}

fn has_diagnostic(report: &CheckReport, rule: Rule, text: &str) -> bool {
    report
        .diagnostics()
        .iter()
        .any(|d| d.rule == rule && d.severity == Severity::Error && d.message.contains(text))
}

const INVALID_WAIVER_SPEC: &str = r#"import ael.change
import ael.ref

change.Change("bad_waiver") {
    title = "Fixture", statement = "Try to waive verifier-modified."
    rationale = "Should be rejected."
    base = "HEAD"
    waivers = [
        change.Waiver { rule = "drift/verifier-modified", scope = [ref.Invariant("checked")], reason = "Not allowed." }
    ]
}"#;
const VALID_WAIVER_SPEC: &str = r#"import ael.change
import ael.ref

change.Change("mig_dep") {
    title = "Fixture", statement = "Temporary forbidden import waiver."
    rationale = "Migration in flight."
    base = "HEAD"
    waivers = [
        change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("a")], reason = "Temporary call during split." }
        change.Waiver { rule = "drift/signature-changed", scope = [ref.Component("b")], reason = "Unused placeholder." }
    ]
}"#;

fn ledger_source(transfer_increment: u64, zero_result: u64) -> String {
    format!(
        r#"pub struct Ledger;

impl Ledger {{
    pub fn transfer_count(&self, n: u64) -> u64 {{
        n + {transfer_increment}
    }}

    pub fn guard_wal(&self, n: u64) -> u64 {{
        if n == 0 {{
            return {zero_result};
        }}
        n
    }}
}}
"#
    )
}

fn kcl_mod(ignore: &str) -> String {
    format!(
        "[package]\nname = \"repo\"\n\n[dependencies]\nael = {{ path = \".gen/ael\" }}\n\n[ael]\nignore = [{ignore}]\n"
    )
}

fn requirement(text: &str) -> String {
    format!(
        "import ael\nael.Requirement(\"store\") {{ title = \"Store\", statement = \"{text}\" }}\n"
    )
}

fn ledger_spec() -> String {
    kcl(r#"
            ael.Component("ledger") { title = "Fixture", statement = "Ledger component.", binds = [impl.Bind {code = [impl.Glob("src/ledger/**")]}] }
            ael.Invariant("wal_before_balance") {
                title = "Fixture"
                statement = "WAL must flush before balance update."
                scope = [ref.Component("ledger")]
                binds = [
                    impl.Bind {
                        verifiers = [impl.Symbol("test_wal_before_balance")]
                    }
                ]
            }
            ael.Operation("transfer") {
                owner = ref.Component("ledger")
                title = "Fixture"
                statement = "Transfer funds."
                preserves = [ref.Invariant("wal_before_balance")]
                binds = [impl.Bind {code = [impl.Symbol("Ledger::transfer_count")]}]
            }
        "#)
}

fn waiver_fixture_spec() -> String {
    kcl(r#"
        ael.Component("a") {
            title = "Fixture"
            statement = "Component A."
            forbids = [ref.Component("b")]
            preserves = [ref.Invariant("checked")]
            binds = [impl.Bind {code = [impl.Glob("src/a.rs")]}]
        }
        ael.Component("b") { title = "Fixture", statement = "Component B.", binds = [impl.Bind {code = [impl.Glob("src/b.rs")]}] }
        ael.Invariant("checked") {
            title = "Fixture"
            statement = "Checked invariant."
            scope = [ref.Component("a")]
            binds = [impl.Bind {verifiers = [impl.Symbol("test_checked")]}]
        }
    "#)
}

#[test]
fn contract_text_requires_review_but_passes_the_breaking_gate() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]);
    repo.spec("system.k", &requirement("Stores records."));
    repo.commit("base");
    repo.spec("system.k", &requirement("Stores records on disk."));
    let md = render::diff(&worktree_diff(&repo), None);
    assert!(
        md.contains("Status: human review required") && md.contains("passes `--fail-on=breaking`")
    );
}

#[test]
fn structural_addition_prompts_granularity_review() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", "import ael\n");
    repo.commit("base");
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("extra_comp") { title = "Fixture", statement = "Pure structural addition." }
        "#,
    );
    assert!(render::diff(&worktree_diff(&repo), None).contains("Review note (granularity)"));
}

#[test]
fn diff_emits_verify_rerun_required_with_source_loc_repinned_signature_and_gate_banner() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("ledger_repo", &[])
        .spec("system.k", &ledger_spec())
        .write("src/ledger/mod.rs", &ledger_source(1, 0))
        .write(
            "tests/ledger_tests.rs",
            "#[test]\nfn test_wal_before_balance() {\n    assert_eq!(1, 1);\n}\n",
        );

    let mut engine = engine(&repo);
    engine.pin().expect("write baseline pin");
    let v1 = repo.commit("v1 baseline with pin");

    repo.write("src/ledger/mod.rs", &ledger_source(2, 0));
    let warning_diff = diff_since(&mut engine, &v1);
    assert!(
        !warning_diff
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::ArchInvariantCoverage)
    );
    let inv_diag = warning_diff
        .drift_findings
        .iter()
        .find(|d| d.rule == Rule::VerifyRerunRequired)
        .expect("verify/rerun-required finding");
    let loc = inv_diag.loc.as_ref().expect("source provenance loc");
    assert!(
        inv_diag.severity == Severity::Warning
            && inv_diag.message.contains("src/ledger/mod.rs")
            && inv_diag.message.contains("Ledger::transfer_count")
            && inv_diag.message.contains("verified by:")
            && loc.file.ends_with("src/ledger/mod.rs")
            && loc.line == 4
    );
    assert!(
        !warning_diff.has_breaking_changes()
            && !render::diff(&warning_diff, None).contains("**Gate:**")
    );
    let pass_md = render::diff(&warning_diff, Some(FailOn::Breaking));
    assert!(pass_md.contains("**Gate:** PASS (warnings do not fail the gate)"));

    repo.write(
        "src/ledger/mod.rs",
        &ledger_source(2, 0).replace(
            "transfer_count(&self, n: u64) -> u64",
            "transfer_count(&self, n: u32) -> u32",
        ),
    );
    let unpinned_diff = diff_since(&mut engine, &v1);
    assert!(drift_error(
        &unpinned_diff,
        Rule::DriftSignatureChanged,
        "transfer_count"
    ));
    let fail_md = render::diff(&unpinned_diff, Some(FailOn::Breaking));
    assert!(unpinned_diff.has_breaking_changes() && fail_md.contains("**Gate:** FAIL"));

    let pin_report = engine.pin().expect("refresh pins");
    let pin_txt = render::pin(&pin_report, false);
    assert!(
        pin_txt.contains("delta:     1 changed")
            && pin_txt
                .contains("signature `crate::ledger::Ledger::transfer_count` on `operation.transfer` (updated)"),
        "{pin_txt}"
    );

    let repinned_diff = diff_since(&mut engine, &v1);
    let review_md = render::diff(&repinned_diff, Some(FailOn::Breaking));
    assert!(!repinned_diff.has_breaking_changes());
    assert_eq!(repinned_diff.pinned_changes.len(), 1);
    assert_eq!(
        repinned_diff.pinned_changes[0].status,
        ael_engine::PinnedChangeStatus::Repinned
    );
    assert!(
        review_md.contains("Pinned changes — review required")
            && review_md.contains("**Gate:** PASS (review required")
    );
}

#[test]
fn non_waivable_pin_waiver_fails_check_and_diff_while_waivable_drift_waiver_applies_in_both() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", &waiver_fixture_spec())
        .write("src/a.rs", "pub fn alpha() {}\n")
        .write("src/b.rs", "pub fn beta() {}\n")
        .write("tests/check_test.rs", "#[test]\nfn test_checked() {}\n");

    let mut engine = engine(&repo);
    engine.pin().expect("pin baseline");
    let v1 = repo.commit("v1");

    repo.spec("changes/bad_waiver.k", INVALID_WAIVER_SPEC);
    let rule = Rule::SpecInvalidWaiver;
    let forbidden = "drift/verifier-modified";
    let checked = check(&mut engine);
    assert!(!checked.passed());
    assert!(has_diagnostic(&checked, rule, forbidden));
    let diff = diff_since(&mut engine, &v1);
    assert!(diff.has_breaking_changes());
    assert!(drift_error(&diff, rule, forbidden));

    repo.spec("changes/bad_waiver.k", VALID_WAIVER_SPEC);
    repo.write(
        "src/a.rs",
        "use crate::b::beta;\npub fn alpha() { beta(); }\n",
    );

    let waived_check = check(&mut engine);
    let check_text = render::check(&waived_check);
    assert!(
        waived_check.passed()
            && check_text.contains("waived:")
            && check_text.contains("arch/forbidden-dep")
            && check_text.contains("unused waivers:")
            && check_text.contains("drift/signature-changed")
    );

    let waived_diff = diff_since(&mut engine, &v1);
    assert!(!waived_diff.has_breaking_changes());
    assert_eq!(waived_diff.waived_drift.len(), 1);
    assert_eq!(waived_diff.unmatched_waivers.len(), 1);
    let diff_md = render::diff(&waived_diff, None);
    assert!(diff_md.contains("Waived in this diff") && diff_md.contains("unmatched in this diff"));
}

#[test]
fn diff_flags_added_kcl_mod_ignore_as_breaking_and_removed_ignore_as_non_breaking() {
    let mut repo = TestRepo::new();
    repo.write(".ael/kcl.mod", &kcl_mod("\"legacy/**\""))
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("engine") { title = "Engine", statement = "Engine.", binds = [impl.Bind {code = [impl.Glob("packages/engine/src/**")]}] }

                //- packages/engine/src/index.ts
                export const x = 1;
            "#,
        );
    let base = GitRev::parse(repo.commit("base")).unwrap();

    repo.write(
        ".ael/kcl.mod",
        &kcl_mod("\"legacy/**\", \"packages/unowned/**\""),
    );
    let mid = GitRev::parse(repo.commit("add ignore pattern")).unwrap();
    let mut engine = engine(&repo);
    let report = engine
        .diff(&base, &DiffTarget::Revision(mid.clone()))
        .unwrap();
    assert!(
        report.has_breaking_changes()
            && report.diff.breaking_changes.iter().any(|bc| matches!(
                bc,
                BreakingChange::ConfigChanged { field, detail }
                    if field == "kcl.mod [ael].ignore" && detail.contains("packages/unowned/**")
            ))
    );
    let md = render::diff(&report, None);
    assert!(
        md.contains("Status: FAIL")
            && md.contains("--fail-on")
            && md.contains("## Breaking changes")
            && md.contains("packages/unowned/**")
    );

    repo.write(".ael/kcl.mod", &kcl_mod("\"legacy/**\""));
    let head_removed =
        DiffTarget::Revision(GitRev::parse(repo.commit("remove ignore pattern")).unwrap());
    let report_removed = engine.diff(&mid, &head_removed).unwrap();
    assert!(!report_removed.has_breaking_changes());
}

#[test]
fn diff_reports_context_changes_and_extern_interface_statement_edits() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("ctx_diff", &[]).spec(
        "system.k",
        &ael_testkit::kcl(
            r#"
            ael.System {
                title = "Ledger"
                statement = "Double-entry ledger."
            }
            ael.Term {
                title = "Posting"
                statement = "Balanced debit/credit entry."
                avoid = ["Transaction"]
            }
            ael.Extern("bank") {
                title = "Bank"
                statement = "Clears payments daily."
            }
            ael.Interface("wire") {
                title = "Wire"
                statement = "Accepts JSON frames."
                mechanism = "wire"
            }
        "#,
        ),
    );
    let base = GitRev::parse(repo.commit("base")).unwrap();

    repo.spec(
        "system.k",
        &ael_testkit::kcl(
            r#"
            ael.System {
                title = "Ledger"
                statement = "Multi-currency double-entry ledger."
            }
            ael.Term {
                title = "Posting"
                statement = "Balanced debit/credit entry."
                avoid = ["Transaction", "Transfer"]
            }
            ael.Term {
                title = "Settlement"
                statement = "Final clearing step."
            }
            ael.Extern("bank") {
                title = "Bank"
                statement = "Clears payments hourly."
            }
            ael.Interface("wire") {
                title = "Wire"
                statement = "Accepts binary frames."
                mechanism = "wire"
            }
        "#,
        ),
    );
    let head = DiffTarget::Revision(GitRev::parse(repo.commit("head")).unwrap());

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.diff(&base, &head).unwrap();
    assert!(!report.has_breaking_changes());
    assert!(report.has_review_required());
    assert_eq!(report.context_changes.len(), 3);
    let reviewed_keys: Vec<_> = report
        .diff
        .contract_text_changes
        .iter()
        .map(|c| c.key.to_string())
        .collect();
    assert_eq!(reviewed_keys, vec!["extern.bank", "interface.wire"]);

    let md = render::diff(&report, Some(FailOn::Breaking));
    assert!(md.contains("**Gate:** PASS (review required)"), "{md}");
    assert!(md.contains("**AMENDED** `ael.System` (Ledger)"), "{md}");
    assert!(md.contains("**AMENDED** `ael.Term` `Posting`"), "{md}");
    assert!(md.contains("**ADDED** `ael.Term` `Settlement`"), "{md}");
    assert!(md.contains("`extern.bank` `statement`"), "{md}");
    assert!(md.contains("`interface.wire` `statement`"), "{md}");
}
