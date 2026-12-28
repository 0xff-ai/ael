use ael_testkit::{TestRepo, ael};

#[test]
fn cli_shows_exemptions_and_gates_inherited_boundary_weakening() {
    let mut repo = TestRepo::new();
    let spec = r#"import ael
import ael.impl
import ael.ref
ael.Component("parent") {
    title = "Parent", statement = "Parent."
    forbids = [ael.Forbid(ref.component("target")) {reason = "Rank", allow_explicit_type_only_imports = False}]
}
ael.Component("child") {title = "Child", statement = "Child.", parent = ref.component("parent")}
ael.Component("target") {title = "Target", statement = "Target."}
impl.Bind(ref.component("child")) {code = [impl.glob("app/**")]}
impl.Bind(ref.component("target")) {code = [impl.glob("private/**")]}
"#;
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", spec)
        .write(
            "app/main.ts",
            "import type {Secret} from '../private/main'; export const value = 1;",
        )
        .write("private/main.ts", "export type Secret = string;");
    repo.commit("strict baseline");
    let relaxed = spec.replace("parent = ref.component(\"parent\")}","parent = ref.component(\"parent\"), forbids = [ael.Forbid(ref.component(\"target\")) {reason = \"Type boundary\", allow_explicit_type_only_imports = True}]}");
    assert_ne!(spec, relaxed);
    repo.spec("system.k", &relaxed);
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
    let cases = [
        (
            r#"import ael
import ael.ref
ael.Component("parent") {
    title = "Parent", statement = "Parent."
    forbids = [ael.Forbid(ref.component("target")) {reason = "Rank"}]
}
ael.Component("target") {title = "Target", statement = "Target."}
"#,
            r#"ael.Component("child") {
    title = "Child", statement = "Child.", parent = ref.component("parent")
    forbids = [ael.Forbid(ref.component("target")) {reason = "Types", allow_explicit_type_only_imports = True}]
}
"#,
            "child",
            "target",
        ),
        (
            r#"import ael
import ael.ref
ael.Component("caller") {
    title = "Caller", statement = "Caller."
    forbids = [
        ael.Forbid(ref.component("strict")) {reason = "Rank"},
        ael.Forbid(ref.component("types")) {reason = "Types", allow_explicit_type_only_imports = True},
    ]
}
ael.Component("strict") {title = "Strict", statement = "Strict."}
ael.Component("types") {title = "Types", statement = "Types."}
ael.Component("leaf") {title = "Leaf", statement = "Leaf.", parent = ref.component("strict")}
"#,
            "",
            "caller",
            "types",
        ),
    ];
    for (baseline, addition, owner, target) in cases {
        let mut repo = TestRepo::new();
        repo.with_kcl_mod("repo", &[]).spec("system.k", baseline);
        repo.commit("strict baseline");
        let relaxed = if addition.is_empty() {
            baseline.replace(
                "parent = ref.component(\"strict\")",
                "parent = ref.component(\"types\")",
            )
        } else {
            format!("{baseline}{addition}")
        };
        repo.spec("system.k", &relaxed);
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
