//! End-to-end regression for issue #28 through the `ael` binary: ownership globs and `contract`
//! agree about repository files in a mixed Go/Lean repository and in a Lean-only one, and
//! non-source assets stay out of the coverage rules.

use std::path::Path;
use std::process::Command;

use ael_testkit::{TestRepo, fixture_path};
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

fn repository(scenario: &Path) -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(scenario);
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
#[case::mixed_correct_glob(Layout::MixedGoLean, "shared/mixed_go_lean", "spec/**", false)]
#[case::mixed_misspelled_glob(
    Layout::MixedGoLean,
    "check_rejects_only_globs_that_match_no_repository_file/mixed_misspelled_glob",
    "specs/**",
    true
)]
#[case::lean_only_correct_glob(
    Layout::LeanOnly,
    "check_rejects_only_globs_that_match_no_repository_file/lean_only_correct_glob",
    "spec/**",
    false
)]
fn check_rejects_only_globs_that_match_no_repository_file(
    #[case] layout: Layout,
    #[case] scenario: &str,
    #[case] spec_glob: &str,
    #[case] broken: bool,
) {
    let repo = repository(&fixture_path!("repo_file_universe").join(scenario));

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
    let repo = repository(&fixture_path!("repo_file_universe/shared/mixed_go_lean"));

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
    let mut repo = repository(&fixture_path!("repo_file_universe/shared/mixed_go_lean"));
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
