use ael_testkit::{TestRepo, fixture_path};
use std::process::Command;

#[test]
fn cli_shows_exemptions_and_gates_inherited_boundary_weakening() {
    let scenario = fixture_path!(
        "type_only_boundaries/cli_shows_exemptions_and_gates_inherited_boundary_weakening"
    );
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .copy_dir(scenario.join("strict"));
    repo.commit("strict baseline");
    repo.copy_dir(scenario.join("relaxed"));
    repo.commit("allow explicit types at child boundary");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_ael"))
            .current_dir(repo.root())
            .env("AEL_NO_DAEMON", "1")
            .env_remove("AEL_BASE")
            .args(args)
            .output()
            .unwrap()
    };
    let current = run(&["check"]);
    assert!(current.status.success(), "{current:?}");
    for args in [
        vec!["map"],
        vec!["contract", "app/main.ts"],
        vec!["inspect", "child", "--full"],
    ] {
        let output = run(&args);
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("explicit type-only imports/exports"),
            "{output:?}"
        );
    }
    let diff = run(&[
        "diff",
        "--base",
        "HEAD~1",
        "HEAD",
        "--fail-on-breaking",
        "--json",
        "--pr-comment-out",
        "review.md",
    ]);
    assert_eq!(diff.status.code(), Some(1), "{diff:?}");
    let report: ael_engine::DiffReport = serde_json::from_slice(&diff.stdout).unwrap();
    assert!(
        report.diff.breaking_changes.iter().any(|change| matches!(
            change, ael_model::BreakingChange::TypeOnlyBoundaryWeakened { key, target }
                if key.id.as_str() == "child" && target.id.as_str() == "target"
        )),
        "{report:?}"
    );
    let comment = std::fs::read_to_string(repo.root().join("review.md")).unwrap();
    assert!(
        comment.contains("Explicit type-only imports/exports now allowed"),
        "{comment}"
    );
    assert!(comment.contains("Child"), "{comment}");
    assert!(comment.contains("component.target"), "{comment}");
}

#[test]
fn pr_comments_render_added_overrides_and_reparented_targets() {
    let scenarios = fixture_path!(
        "type_only_boundaries/pr_comments_render_added_overrides_and_reparented_targets"
    );
    for (case, owner, target) in [
        ("added_override", "child", "target"),
        ("reparented_target", "caller", "types"),
    ] {
        let scenario = scenarios.join(case);
        let mut repo = TestRepo::new();
        repo.with_kcl_mod("repo", &[])
            .copy_dir(scenario.join("strict"));
        repo.commit("strict baseline");
        repo.copy_dir(scenario.join("relaxed"));
        repo.commit("weaken effective type boundary");
        let run = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_ael"))
                .current_dir(repo.root())
                .env("AEL_NO_DAEMON", "1")
                .env_remove("AEL_BASE")
                .args(["diff", "--base", "HEAD~1", "HEAD", "--fail-on-breaking"])
                .args(args)
                .output()
                .unwrap()
        };
        let output = run(&["--json", "--pr-comment-out", "review.md"]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report: ael_engine::DiffReport = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report.diff.breaking_changes.len(), 1, "{report:?}");
        assert!(
            matches!(
                &report.diff.breaking_changes[0],
                ael_model::BreakingChange::TypeOnlyBoundaryWeakened {key, target: actual}
                    if key.id.as_str() == owner && actual.id.as_str() == target
            ),
            "{report:?}"
        );
        let comment = std::fs::read_to_string(repo.root().join("review.md")).unwrap();
        assert!(
            comment.contains("Explicit type-only imports/exports now allowed"),
            "{comment}"
        );
        assert!(
            comment.contains(&format!("component.{target}")),
            "{comment}"
        );
        let output = run(&["--pr-comment"]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim(),
            comment.trim()
        );
    }
}
