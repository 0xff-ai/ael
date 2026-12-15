use ael_testkit::TestRepo;
use std::process::Command;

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
impl.Bind(ref.component("child")) {owns = [impl.glob("app/**")]}
impl.Bind(ref.component("target")) {owns = [impl.glob("private/**")]}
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
    ]);
    assert_eq!(diff.status.code(), Some(1), "{diff:?}");
    let report: ael_engine::DiffReport = serde_json::from_slice(&diff.stdout).unwrap();
    assert!(report.diff.breaking_changes.iter().any(|change| matches!(
        change, ael_model::BreakingChange::FieldChanged { key, field }
            if key.id.as_str() == "child" && field == "forbids[component.target].allow_explicit_type_only_imports"
    )), "{report:?}");
}
