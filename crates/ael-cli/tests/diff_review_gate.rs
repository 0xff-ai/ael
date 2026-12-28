//! `ael diff --fail-on`, kept apart from `cli_e2e` so it also builds off Unix.

use std::path::Path;
use std::process::{Command, Output};

use ael_testkit::{TestRepo, fixture_path};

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
        .copy_dir(fixture_path!("diff_review_gate/shared/pinned_repo"));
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
    repo.copy_dir(fixture_path!(
        "diff_review_gate/review_required_lists_an_added_gap/gapped"
    ));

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
