//! `ael diff --fail-on`, kept apart from `cli_e2e` so it also builds off Unix.

use std::path::Path;

use ael_testkit::{TestRepo, ael};

const SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("ledger") { title = "Ledger", statement = "Keeps balances." }
ael.Invariant("safe") { title = "Safe", statement = "Stays positive.", scope = [ref.component("ledger")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.file("proof.txt")] }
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
    let gap =
        r#"impl.Bind(ref.invariant("safe")) { gaps = [impl.Gap { reason = "Crash recovery" }] }"#;
    repo.spec("system.k", &format!("{SYSTEM_K}{gap}\n"));

    let output = ael!(&repo, "diff", "--fail-on=review-required").exits(1);

    assert!(output.stdout().contains("Crash recovery"), "{output}");
}

#[test]
fn review_required_rejects_impact() {
    let repo = pinned_repo();

    ael!(&repo, "diff", "--impact", "--fail-on=review-required").exits(2);
}

#[test]
fn a_repinned_python_verifier_reports_its_class_and_reasons() {
    let test = "def test_load():\n    assert load() == 1\n";
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write("tests/test_load.py", test)
        .spec(
            "system.k",
            &SYSTEM_K.replace(
                r#"impl.file("proof.txt")"#,
                r#"impl.symbol("test_load", file = "tests/test_load.py")"#,
            ),
        );
    ael!(&repo, "pin").ok();
    repo.commit("pinned fixture");

    repo.write("tests/test_load.py", &test.replace(" == 1", ""));
    let unpinned_comment = repo.root().join("unpinned-comment.md");
    ael!(&repo, "diff", "--pr-comment-out", &unpinned_comment).ok();
    let unpinned_comment = std::fs::read_to_string(unpinned_comment).expect("unpinned pr comment");
    assert!(
        unpinned_comment.contains("Classified weakening: assertion replaced"),
        "{unpinned_comment}"
    );

    ael!(&repo, "pin").ok();

    let comment = repo.root().join("comment.md");
    let output = ael!(&repo, "diff", "--pr-comment-out", &comment).ok();
    let comment = std::fs::read_to_string(comment).expect("pr comment");
    assert!(
        output.stdout().contains("[repinned: weakening]"),
        "{output}"
    );
    assert!(output.stdout().contains("assertion replaced"), "{output}");
    assert!(comment.contains("assertion replaced"), "{comment}");

    let report: serde_json::Value = ael!(&repo, "diff", "--json").ok().json();
    let change = &report["pinned_changes"][0]["verifier_change"];
    assert_eq!(change["class"], "weakening", "{report}");
    assert!(change["reasons"][0].is_string(), "{report}");
}
