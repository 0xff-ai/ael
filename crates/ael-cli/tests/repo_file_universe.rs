//! End-to-end regression for issue #28 through the `ael` binary: ownership globs and `contract`
//! agree about repository files in a mixed Go/Lean repository and in a Lean-only one, and
//! non-source assets stay out of the coverage rules.

use std::path::Path;
use std::process::Command;

use ael_testkit::TestRepo;
use rstest::rstest;
use serde_json::Value;

const BROKEN_ANCHOR: &str = "bind/broken-anchor";
const UNBOUND_FILE: &str = "bind/unbound-file";

#[derive(Debug, Clone, Copy)]
enum Layout {
    /// A Go component and a Lean-only `spec/**` component, as in the issue reproduction.
    MixedGoLean,
    /// Only Lean files; no file has a language adapter.
    LeanOnly,
}

fn spec_with_glob(layout: Layout, spec_glob: &str) -> String {
    let spec_component = format!(
        r#"ael.Component("spec_core") {{
    title = "Formal specification core"
    statement = "The specification core defines the contracts that guide changes to the runtime."
}}
impl.Bind(ref.component("spec_core")) {{ code = [impl.glob("{spec_glob}")] }}
"#
    );
    let app_component = match layout {
        Layout::MixedGoLean => {
            r#"
ael.Component("app") {
    title = "Application code"
    statement = "The application component contains the Go entry point for the runtime."
}
impl.Bind(ref.component("app")) { code = [impl.glob("cmd/**")] }
"#
        }
        Layout::LeanOnly => "",
    };
    format!("import ael\nimport ael.impl\nimport ael.ref\n\n{spec_component}{app_component}")
}

fn repository(layout: Layout, spec_glob: &str) -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", &spec_with_glob(layout, spec_glob))
        .write("spec/Foo.lean", "def foo := 1\n");
    if matches!(layout, Layout::MixedGoLean) {
        repo.write("cmd/main.go", "package main\n\nfunc main() {}\n");
    }
    repo.commit("sample repository");
    repo
}

/// Run `ael` in `root` without a daemon and parse its JSON stdout.
fn run_json(root: &Path, args: &[&str]) -> (bool, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(root)
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .args(args)
        .output()
        .expect("run ael");
    let json = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "ael {args:?} stdout is not JSON ({err}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    (output.status.success(), json)
}

fn rules(check: &Value) -> Vec<&str> {
    check["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter_map(|diag| diag["rule"].as_str())
        .collect()
}

#[rstest]
#[case::mixed_correct_glob(Layout::MixedGoLean, "spec/**", false)]
#[case::mixed_misspelled_glob(Layout::MixedGoLean, "specs/**", true)]
#[case::lean_only_correct_glob(Layout::LeanOnly, "spec/**", false)]
fn check_rejects_only_globs_that_match_no_repository_file(
    #[case] layout: Layout,
    #[case] spec_glob: &str,
    #[case] broken: bool,
) {
    let repo = repository(layout, spec_glob);

    let (success, check) = run_json(
        repo.root(),
        &["check", "--allow-spec-edit", "--strict", "--json"],
    );

    assert_eq!(
        rules(&check).contains(&BROKEN_ANCHOR),
        broken,
        "`{spec_glob}` in {layout:?}"
    );
    assert_eq!(
        success, !broken,
        "exit status follows the broken-anchor verdict"
    );
}

#[test]
fn contract_reports_the_lean_owner_that_check_now_accepts() {
    let repo = repository(Layout::MixedGoLean, "spec/**");

    let (_, contract) = run_json(repo.root(), &["contract", "spec/Foo.lean", "--json"]);

    let owners: Vec<(&str, &str)> = contract["items"][0]["contract"]["owners"]
        .as_array()
        .expect("owners array")
        .iter()
        .map(|owner| {
            (
                owner["entity"].as_str().unwrap_or_default(),
                owner["glob"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(owners, [("component.spec_core", "spec/**")]);
}

#[test]
fn non_source_assets_are_not_reported_as_unowned_files() {
    let mut repo = repository(Layout::MixedGoLean, "spec/**");
    repo.write("kernels/k.cu", "__global__ void k() {}\n")
        .write("ci/build.yml", "name: ci\n")
        .write("db/schema.sql", "create table t(x int);\n");
    repo.commit("assets");

    let (_, check) = run_json(
        repo.root(),
        &["check", "--allow-spec-edit", "--strict", "--json"],
    );

    assert!(
        !rules(&check).contains(&UNBOUND_FILE),
        "assets without a language adapter are outside the bind/unbound-file rule: {check}"
    );
}

#[test]
fn python_conftest_at_repo_root_is_not_reported_as_unowned() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            "import ael\nimport ael.impl\nimport ael.ref\n\n\
             ael.Component(\"app\") {\n    title = \"App\"\n    statement = \"Python app.\"\n}\n\
             impl.Bind(ref.component(\"app\")) { code = [impl.glob(\"src/app/**\")] }\n",
        )
        .write("src/app/__init__.py", "def run():\n    return 1\n")
        .write(
            "conftest.py",
            "import pytest\n\n@pytest.fixture\ndef client():\n    return 1\n",
        );
    repo.commit("python repo with root conftest");

    let (success, check) = run_json(repo.root(), &["check", "--strict", "--json"]);
    assert!(success, "ael check failed: {check}");
    assert!(
        !rules(&check).contains(&UNBOUND_FILE),
        "conftest.py should not trigger bind/unbound-file: {check}"
    );
}
