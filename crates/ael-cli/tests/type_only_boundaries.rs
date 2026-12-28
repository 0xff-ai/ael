use ael_testkit::{TestRepo, ael, fixture};

#[test]
fn cli_shows_exemptions_and_gates_inherited_boundary_weakening() {
    let scenario = fixture!(
        "type_only_boundaries/cli_shows_exemptions_and_gates_inherited_boundary_weakening"
    );
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .copy_dir(scenario.join("strict"));
    repo.commit("strict baseline");
    repo.copy_dir(scenario.join("relaxed"));
    repo.commit("allow explicit types at child boundary");
    ael!(&repo, "check").ok();
    for args in [
        vec!["map"],
        vec!["contract", "app/main.ts"],
        vec!["inspect", "child", "--full"],
    ] {
        let output = ael!(&repo).args(args).ok();
        assert!(
            output
                .stdout()
                .contains("explicit type-only imports/exports"),
            "{output}"
        );
    }
    let report: ael_engine::DiffReport = ael!(&repo, "diff", "--base", "HEAD~1", "HEAD")
        .args(["--fail-on-breaking", "--json"])
        .args(["--pr-comment-out", "review.md"])
        .exits(1)
        .json();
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
    let scenarios =
        fixture!("type_only_boundaries/pr_comments_render_added_overrides_and_reparented_targets");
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
        let diff = || {
            ael!(
                &repo,
                "diff",
                "--base",
                "HEAD~1",
                "HEAD",
                "--fail-on-breaking"
            )
        };
        let report: ael_engine::DiffReport = diff()
            .args(["--json", "--pr-comment-out", "review.md"])
            .exits(1)
            .json();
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
        let output = diff().arg("--pr-comment").exits(1);
        assert_eq!(output.stdout().trim(), comment.trim());
    }
}
