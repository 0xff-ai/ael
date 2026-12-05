use ael_engine::{
    DiffReport, DiffTarget, Engine, EngineConfig, GitRev, LockedChange, LockedChangeKind,
    LockedChangeStatus,
};
use ael_model::{Diagnostic, EntityKey, EntityKind, Graph, Rule, SourceLoc};
use ael_testkit::TestRepo;

const MARKER: &str = "<!-- ael-pr-review -->";

fn assert_comment(report: &DiffReport, verdict: &str) -> String {
    let comment = report.render_pr_comment();
    assert_eq!(comment, report.render_pr_comment());
    assert_eq!(comment.matches(MARKER).count(), 1, "{comment}");
    assert_eq!(comment.lines().next(), Some(MARKER));
    assert!(
        comment
            .lines()
            .any(|line| line.starts_with("## ") && line.contains(verdict)),
        "{comment}"
    );
    assert_eq!(
        comment.matches("<details>").count(),
        comment.matches("</details>").count(),
        "{comment}"
    );
    comment
}

fn empty_diff() -> DiffReport {
    DiffReport::from_graphs(
        GitRev::head(),
        DiffTarget::Worktree,
        &Graph::default(),
        &Graph::default(),
        Vec::new(),
    )
}

#[test]
fn pr_comment_clean_stays_under_ten_lines() {
    let comment = assert_comment(&empty_diff(), "PASS (0 breaking changes)");
    assert!(comment.lines().count() < 10, "{comment}");
    assert!(comment.contains(
        "| Added | Removed | Modified | Breaking | Contract text | Locked changes | Code drift |"
    ));
    assert!(
        comment.contains("| 0 | 0 | 0 | 0 | 0 | 0 | 0 |"),
        "{comment}"
    );
    assert!(!comment.contains("<details>"), "{comment}");
}

#[test]
fn pr_comment_breaking_and_drift_details_escape_pr_content() {
    let diagnostic = Diagnostic::new(
        Rule::ArchForbiddenDep,
        "Forbidden dependency.\n</details> <!-- ael-pr-review --> [unexpected](https://example.com)",
    )
    .with_loc(Some(SourceLoc { file: "src/lib.rs".into(), line: 17 }));
    let report = DiffReport::from_graphs(
        GitRev::head(),
        DiffTarget::Worktree,
        &Graph::default(),
        &Graph::default(),
        vec![diagnostic],
    );
    let comment = assert_comment(&report, "BREAKING CHANGES (1)");
    assert!(
        comment.contains("| 0 | 0 | 0 | 1 | 0 | 0 | 1 |"),
        "{comment}"
    );
    assert!(
        comment.contains("<summary>Breaking changes (1)</summary>"),
        "{comment}"
    );
    assert!(
        comment.contains("<summary>Code drift findings (1)</summary>"),
        "{comment}"
    );
    assert!(comment.contains("Forbidden dependency"), "{comment}");
    assert!(comment.contains("src/lib.rs:17"), "{comment}");
    assert!(
        !comment.contains("[unexpected](https://example.com)"),
        "{comment}"
    );
}

#[test]
fn pr_comment_contract_text_requires_review() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).spec(
        "system.k",
        "import ael\nael.Requirement(\"availability\") { title = \"Fixture\", statement = \"Keep records online.\" }\n",
    );
    repo.commit("baseline requirement");
    repo.spec(
        "system.k",
        "import ael\nael.Requirement(\"availability\") { title = \"Fixture\", statement = \"Keep records online during maintenance.\" }\n",
    );
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .unwrap();
    let comment = assert_comment(&report, "REVIEW REQUIRED (1)");
    assert!(
        comment.contains("| 0 | 0 | 1 | 0 | 1 | 0 | 0 |"),
        "{comment}"
    );
    assert!(
        comment.contains("<summary>Contract text changes (1)</summary>"),
        "{comment}"
    );
    assert!(comment.contains("Keep records online."));
    assert!(comment.contains("Keep records online during maintenance."));
}

#[test]
fn pr_comment_locked_change_requires_review() {
    let mut report = empty_diff();
    report.locked_changes.push(LockedChange {
        kind: LockedChangeKind::VerifierSymbol,
        status: LockedChangeStatus::Relocked,
        entity: EntityKey::try_new(EntityKind::Invariant, "availability").unwrap(),
        target: "availability_check".to_owned(),
        file: Some("tests/check.rs".to_owned()),
        detail: "Verifier body changed and was re-locked.".to_owned(),
    });
    let comment = assert_comment(&report, "REVIEW REQUIRED (1)");
    assert!(
        comment.contains("| 0 | 0 | 0 | 0 | 0 | 1 | 0 |"),
        "{comment}"
    );
    assert!(
        comment.contains("<summary>Locked changes (1)</summary>"),
        "{comment}"
    );
    assert!(comment.contains("availability&#95;check"));
    assert!(comment.contains("Verifier body changed and was re-locked."));
}
