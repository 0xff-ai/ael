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
fn each_level_fails_its_own_changes() {
    let repo = pinned_repo();
    let root = repo.root();
    let codes = || {
        [
            "--fail-on-breaking",
            "--fail-on=breaking",
            "--fail-on=review-required",
        ]
        .map(|level| exit_code(root, &["diff", level]).unwrap())
    };
    assert_eq!(codes(), [0, 0, 0]);

    repo.write("proof.txt", "changed");
    assert_eq!(codes(), [1, 1, 1], "a changed verifier without a new pin");

    assert_eq!(exit_code(root, &["pin"]), Some(0));
    assert_eq!(codes(), [0, 0, 1], "a re-pinned verifier");
}

#[test]
fn review_required_lists_an_added_gap() {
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
fn review_required_rejects_impact() {
    let repo = pinned_repo();

    let code = exit_code(
        repo.root(),
        &["diff", "--impact", "--fail-on=review-required"],
    );

    assert_eq!(code, Some(2));
}
