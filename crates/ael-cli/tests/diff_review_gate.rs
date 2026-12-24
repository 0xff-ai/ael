//! `ael diff --fail-on`, kept apart from `cli_e2e` so it also builds off Unix.

use std::path::Path;
use std::process::{Command, Output};

use ael_testkit::TestRepo;

const SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("ledger") { title = "Ledger", statement = "Keeps balances." }
ael.Invariant("safe") { title = "Safe", statement = "Stays positive.", scope = [ref.component("ledger")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.file("proof.txt")] }
"#;

fn run_ael(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(root)
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .args(args)
        .output()
        .expect("spawn ael")
}

fn exit_code(root: &Path, args: &[&str]) -> Option<i32> {
    run_ael(root, args).status.code()
}

/// A committed spec with one pinned verifier file.
fn pinned_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write("proof.txt", "ok")
        .spec("system.k", SYSTEM_K);
    assert_eq!(exit_code(repo.root(), &["pin"]), Some(0));
    repo.commit("pinned fixture");
    repo
}

#[test]
fn diff_fail_on_review_required_fails_a_repinned_verifier() {
    let repo = pinned_repo();
    let root = repo.root();
    assert_eq!(
        exit_code(root, &["diff", "--fail-on=review-required"]),
        Some(0)
    );

    repo.write("proof.txt", "changed");
    assert_eq!(exit_code(root, &["pin"]), Some(0));

    for (args, code) in [
        (&["--fail-on=breaking"][..], 0),
        (&["--fail-on-breaking"], 0),
        (&["--fail-on=review-required"], 1),
        (&["--fail-on-breaking", "--fail-on=review-required"], 1),
    ] {
        let args = [&["diff"], args].concat();
        assert_eq!(exit_code(root, &args), Some(code), "{args:?}");
    }
}

#[test]
fn every_diff_level_fails_a_breaking_change_and_names_itself() {
    let repo = pinned_repo();
    repo.write("proof.txt", "changed without a new pin");

    for (arg, named) in [
        ("--fail-on-breaking", "--fail-on=breaking"),
        ("--fail-on=breaking", "--fail-on=breaking"),
        ("--fail-on=review-required", "--fail-on=review-required"),
    ] {
        let output = run_ael(repo.root(), &["diff", arg]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let markdown = String::from_utf8_lossy(&output.stdout);
        assert!(
            markdown.contains(&format!("FAIL under `{named}`")),
            "{markdown}"
        );
    }
}

#[test]
fn diff_fail_on_review_required_lists_an_added_gap() {
    let repo = pinned_repo();
    let gap =
        r#"impl.Bind(ref.invariant("safe")) { gaps = [impl.Gap { reason = "Crash recovery" }] }"#;
    repo.spec("system.k", &format!("{SYSTEM_K}{gap}\n"));

    let output = run_ael(repo.root(), &["diff", "--fail-on=review-required"]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let markdown = String::from_utf8_lossy(&output.stdout);
    assert!(markdown.contains("Crash recovery"), "{markdown}");
}

#[test]
fn diff_fail_on_review_required_rejects_impact() {
    let repo = pinned_repo();

    let code = exit_code(
        repo.root(),
        &["diff", "--impact", "--fail-on=review-required"],
    );

    assert_eq!(code, Some(2));
}
