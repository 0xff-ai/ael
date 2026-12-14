use ael_engine::{DiffReport, DiffTarget, Engine, EngineConfig, GitRev};
use ael_model::{Diagnostic, Graph, Rule, SourceLoc};
use ael_testkit::TestRepo;

#[test]
fn routine_diff_is_silent() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "owner.k",
            r#"import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Core", statement = "Core." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
"#,
        )
        .write("src/lib.rs", "fn run() {}");
    repo.commit("baseline");
    repo.write("src/lib.rs", "fn run() { println!(\"ok\"); }")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref
ael.Requirement("safe") { title = "Durability", statement = "Keep records." }
impl.Bind(ref.requirement("safe")) { verified_by = [impl.file("proof.txt")] }
"#,
        )
        .write("proof.txt", "ok");
    assert!(comment_for(&repo).is_empty());
}

#[test]
fn oversized_findings_are_omitted_whole() {
    let mut findings = vec![Diagnostic::new(
        Rule::ArchForbiddenDep,
        "oversized".repeat(8000),
    )];
    for i in 0..10 {
        findings.push(Diagnostic::new(
            Rule::ArchForbiddenDep,
            format!("Dependency {i}"),
        ));
    }
    let report = DiffReport::from_graphs(
        GitRev::head(),
        DiffTarget::Worktree,
        &Graph::default(),
        &Graph::default(),
        findings,
    );
    let comment = crate::render::pr_comment(&report);
    assert!(!comment.contains("oversized"));
    assert!(comment.contains("Dependency 9"));
    assert!(comment.contains("</details>"));
    assert!(comment.contains("1 more finding"));
}

#[test]
fn pr_comment_breaking_and_drift_details_escape_pr_content() {
    let diagnostic = Diagnostic::new(
        Rule::ArchForbiddenDep,
        "Forbidden dependency.\n</details> <!-- ael-diff-comment --> [unexpected](https://example.com)",
    )
    .with_loc(Some(SourceLoc { file: "src/lib.rs".into(), line: 17 }));
    let report = DiffReport::from_graphs(
        GitRev::head(),
        DiffTarget::Worktree,
        &Graph::default(),
        &Graph::default(),
        vec![diagnostic],
    );
    let comment = crate::render::pr_comment(&report);
    assert!(comment.starts_with("<!-- ael-diff-comment -->"));
    assert_eq!(comment.matches("<!-- ael-diff-comment -->").count(), 1);
    assert!(!comment.contains("</details>"));
    assert!(comment.contains("Forbidden dependency"), "{comment}");
    assert!(comment.contains("src/lib.rs:17"), "{comment}");
    assert!(
        !comment.contains("[unexpected](https://example.com)"),
        "{comment}"
    );
}

fn engine(repo: &TestRepo) -> Engine {
    Engine::new(EngineConfig::new(repo.root())).unwrap()
}

fn comment_for(repo: &TestRepo) -> String {
    let report = engine(repo)
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .unwrap();
    crate::render::pr_comment(&report)
}

#[test]
fn verification_file_modified() {
    let mut repo = TestRepo::new();
    let spec = r#"import ael
import ael.impl
import ael.ref
ael.Requirement("safe") { title = "Durability", statement = "Keep records." }
impl.Bind(ref.requirement("safe")) { verified_by = [impl.file("proof.txt")] }
"#;
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", spec)
        .write("proof.txt", "ok");
    engine(&repo).lock().unwrap();
    repo.commit("baseline evidence");
    repo.write("proof.txt", "changed");
    for comment in [comment_for(&repo), {
        engine(&repo).lock().unwrap();
        comment_for(&repo)
    }] {
        for needle in [
            "Verification file modified",
            "proof.txt",
            "Durability",
            "requirement",
            "preserves the assertions",
        ] {
            assert!(comment.contains(needle), "{comment}");
        }
        assert!(!comment.contains("locked"));
    }
    repo.spec(
        "system.k",
        &spec.replace(
            r#"verified_by = [impl.file("proof.txt")]"#,
            r#"unverified = [impl.Gap { reason = "Recovery pending" }]"#,
        ),
    );
    let comment = comment_for(&repo);
    assert!(
        comment.contains("Last verification evidence removed"),
        "{comment}"
    );
    assert_eq!(comment.matches("Recovery pending").count(), 1);
    assert!(!comment.contains("Verification binding removed"));
}

#[test]
fn promise_and_proof_changes() {
    let mut repo = TestRepo::new();
    let spec = r#"import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "save") { title = "Save records", statement = "Save.", post = ["Persisted"] }
ael.Requirement("safe") { title = "Durability", statement = "Keep records." }
impl.Bind(ref.requirement("safe")) { verified_by = [impl.symbol("check_records"), impl.symbol("check_backup")] }
"#;
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", spec)
        .spec(
            "old.k",
            r#"import ael
ael.Requirement("old") { title = "Offline mode", statement = "Work offline." }
"#,
        )
        .write(
            "tests/check.rs",
            "#[test]\nfn check_records() {assert!(true);}\n#[test]\nfn check_backup() {}\n",
        );
    engine(&repo).lock().unwrap();
    repo.commit("baseline contracts");
    repo.remove(".ael/old.k")
        .spec(
            "system.k",
            &spec
                .replace("Persisted", "Queued")
                .replace("Keep records.", "Retain records.")
                .replace(r#", impl.symbol("check_backup")"#, ""),
        )
        .write("tests/check.rs", "#[test]\nfn check_records() {}\n");
    engine(&repo).lock().unwrap();
    let comment = comment_for(&repo);
    for needle in [
        "Offline mode",
        "Removed",
        "Keep records.",
        "Retain records.",
        "Save records",
        "Postcondition changed",
        "Persisted",
        "Queued",
        "Verification test modified",
        "Verification binding removed or redirected",
    ] {
        assert!(comment.contains(needle), "{needle}: {comment}");
    }
}

#[test]
fn unavailable_comparison_has_no_review_report() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", "invalid = [");
    repo.commit("invalid base");
    repo.spec("system.k", "import ael\n");
    assert!(
        engine(&repo)
            .diff(&GitRev::head(), &DiffTarget::Worktree)
            .is_err()
    );
}

#[test]
fn new_gap_and_waiver() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).spec(
        "system.k",
        r#"import ael
ael.Component("core") { title = "Core", statement = "Core." }
"#,
    );
    repo.commit("baseline");
    repo.spec(
        "gap.k",
        r#"import ael
import ael.ref
import ael.impl
ael.Requirement("safe") { title = "Durability", statement = "Keep records." }
impl.Bind(ref.requirement("safe")) { unverified = [impl.Gap { reason = "Recovery pending" }] }
"#,
    );
    repo.spec("changes/migrate.k", r#"import ael.change
import ael.ref
change.Change("migrate") {
    title = "Migration", statement = "Move core.", base = "HEAD"
    rationale = "In stages."
    waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("core")], reason = "Temporary dependency" }]
}
"#);
    let comment = comment_for(&repo);
    for needle in [
        "Verification gap declared",
        "Durability",
        "Recovery pending",
        "Waiver",
        "Migration",
        "Temporary dependency",
    ] {
        assert!(comment.contains(needle), "{comment}");
    }
    repo.commit("declared exceptions");
    repo.remove(".ael/changes/migrate.k").spec(
        "gap.k",
        r#"import ael
ael.Requirement("safe") { title = "Durability", statement = "Keep records." }
"#,
    );
    assert!(comment_for(&repo).is_empty());
}
