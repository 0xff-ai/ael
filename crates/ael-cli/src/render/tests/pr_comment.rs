use super::diff::{engine, worktree_diff};
use ael_engine::{DiffReport, DiffTarget, GitRev};
use ael_model::{Diagnostic, Graph, Rule, SourceLoc};
use ael_testkit::{TestRepo, fixture_path, kcl};

const CORE: &str = r#"ael.Component("core") { title = "Core", statement = "Core." }"#;
const REQUIREMENT: &str =
    r#"ael.Requirement("safe") { title = "Durability", statement = "Keep records." }"#;
const GAP: &str = r#"gaps = [impl.Gap { reason = "Recovery pending" }]"#;
const FILE: &str = r#"verifiers = [impl.file("proof.txt")]"#;

fn evidence(binding: &str) -> String {
    format!(
        r#"{REQUIREMENT}
impl.Bind(ref.requirement("safe")) {{ {binding} }}"#
    )
}

fn fixture(path: &str, spec: &str) -> TestRepo {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).spec(path, &kcl(spec));
    repo
}

#[test]
fn routine_diff_is_silent() {
    let owns = r#"impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }"#;
    let mut repo = fixture("owner.k", &format!("{CORE}\n{owns}"));
    repo.write("src/lib.rs", "fn run() {}");
    repo.commit("baseline");
    repo.write("src/lib.rs", r#"fn run() { println!("ok"); }"#)
        .spec("system.k", &kcl(&evidence(FILE)))
        .write("proof.txt", "ok");
    assert!(comment_for(&repo).is_empty());
}

fn render(findings: Vec<Diagnostic>) -> String {
    let empty = Graph::default();
    let target = DiffTarget::Worktree;
    let report = DiffReport::from_graphs(GitRev::head(), target, &empty, &empty, findings);
    crate::render::pr_comment(&report)
}

#[test]
fn oversized_findings_are_omitted_whole() {
    let finding = |text| Diagnostic::new(Rule::ArchForbiddenDep, text);
    let mut findings = vec![finding("oversized".repeat(8000))];
    findings.extend((0..10).map(|i| finding(format!("Dependency {i}"))));
    let comment = render(findings);
    assert!(!comment.contains("oversized"));
    includes(&comment, &["Dependency 9", "</details>", "1 more finding"]);
}

#[test]
fn pr_comment_breaking_and_drift_details_escape_pr_content() {
    let diagnostic = Diagnostic::new(
        Rule::ArchForbiddenDep,
        "Forbidden dependency.\n</details> <!-- ael-diff-comment --> [unexpected](https://example.com)",
    )
    .with_loc(Some(SourceLoc { file: "src/lib.rs".into(), line: 17 }));
    let comment = render(vec![diagnostic]);
    assert!(comment.starts_with("<!-- ael-diff-comment -->"));
    assert_eq!(comment.matches("<!-- ael-diff-comment -->").count(), 1);
    assert!(!comment.contains("</details>"));
    includes(&comment, &["Forbidden dependency", "src/lib.rs:17"]);
    assert!(!comment.contains("[unexpected](https://example.com)"));
}

fn comment_for(repo: &TestRepo) -> String {
    crate::render::pr_comment(&worktree_diff(repo))
}

fn includes(comment: &str, expected: &[&str]) {
    for needle in expected {
        assert!(comment.contains(needle), "{needle}: {comment}");
    }
}

#[test]
fn verification_file_modified() {
    let mut repo = fixture("system.k", &evidence(FILE));
    repo.write("proof.txt", "ok");
    engine(&repo).pin().unwrap();
    repo.commit("baseline evidence");
    repo.write("proof.txt", "changed");
    for comment in [comment_for(&repo), {
        engine(&repo).pin().unwrap();
        comment_for(&repo)
    }] {
        includes(&comment, &["Verification file modified", "proof.txt"]);
        includes(
            &comment,
            &["Durability", "requirement", "preserves the assertions"],
        );
        assert!(!comment.contains("pinned"));
    }
    repo.spec("system.k", &kcl(&evidence(GAP)));
    let comment = comment_for(&repo);
    includes(&comment, &["Last verification evidence removed"]);
    assert_eq!(comment.matches("Recovery pending").count(), 1);
    assert!(!comment.contains("Verification binding removed"));
}

#[test]
fn promise_and_proof_changes() {
    let scenario = fixture_path!("render_pr_comment/promise_and_proof_changes");
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .copy_dir(scenario.join("base"));

    engine(&repo).pin().unwrap();
    repo.commit("baseline contracts");
    repo.remove(".ael/old.k").copy_dir(scenario.join("changed"));
    engine(&repo).pin().unwrap();
    let comment = comment_for(&repo);
    includes(&comment, &["Offline mode", "Removed"]);
    includes(&comment, &["Keep records.", "Retain records."]);
    includes(
        &comment,
        &[
            "Save records",
            "Postcondition changed",
            "Persisted",
            "Queued",
        ],
    );
    includes(
        &comment,
        &[
            "Verification test modified",
            "Verification binding removed or redirected",
        ],
    );
}

#[test]
fn new_gap_and_waiver() {
    let mut repo = fixture("system.k", CORE);
    repo.commit("baseline");
    repo.copy_dir(fixture_path!("render_pr_comment/new_gap_and_waiver"));

    let comment = comment_for(&repo);
    includes(
        &comment,
        &[
            "Verification gap declared",
            "Durability",
            "Recovery pending",
        ],
    );
    includes(&comment, &["Waiver", "Migration", "Temporary dependency"]);
    repo.commit("declared exceptions");
    repo.remove(".ael/changes/migrate.k")
        .spec("gap.k", &kcl(REQUIREMENT));
    assert!(comment_for(&repo).is_empty());
}
