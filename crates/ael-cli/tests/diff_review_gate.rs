//! `ael diff --fail-on`, kept apart from `cli_e2e` so it also builds off Unix.

use std::path::Path;

use ael_testkit::{TestRepo, ael};

const SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("ledger") { title = "Ledger", statement = "Keeps balances." }
ael.Invariant("safe") { title = "Safe", statement = "Stays positive.", scope = [ref.Component("ledger")] }
impl.Bind(ref.Invariant("safe")) { verifiers = [impl.File("proof.txt")] }
"#;

fn exit_code(root: &Path, args: &[&str]) -> i32 {
    ael!(root).args(args).run().code()
}

/// A committed spec with one pinned verifier file.
fn pinned_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write("proof.txt", "ok")
        .spec("system.k", SYSTEM_K);
    ael!(&repo, "pin").ok();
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
        .map(|level| exit_code(root, &["diff", level]))
    };
    assert_eq!(codes(), [0, 0, 0]);

    repo.write("proof.txt", "changed");
    assert_eq!(codes(), [1, 1, 1], "a changed verifier without a new pin");

    ael!(root, "pin").ok();
    assert_eq!(codes(), [0, 0, 1], "a re-pinned verifier");
}

#[test]
fn review_required_lists_an_added_gap() {
    let repo = pinned_repo();
    let verifiers = r#"verifiers = [impl.File("proof.txt")]"#;
    let gaps = r#"gaps = [impl.Gap { reason = "Crash recovery" }]"#;
    repo.spec(
        "system.k",
        &SYSTEM_K.replace(verifiers, &format!("{verifiers}, {gaps}")),
    );

    let output = ael!(&repo, "diff", "--fail-on=review-required").exits(1);

    assert!(output.stdout().contains("Crash recovery"), "{output}");
}

#[test]
fn review_required_rejects_impact() {
    let repo = pinned_repo();

    ael!(&repo, "diff", "--impact", "--fail-on=review-required").exits(2);
}
