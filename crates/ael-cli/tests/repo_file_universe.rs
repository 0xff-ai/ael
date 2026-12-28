//! End-to-end regression for issue #28 through the `ael` binary: ownership globs and `contract`
//! agree about repository files in a mixed Go/Lean repository and in a Lean-only one, and
//! non-source assets stay out of the coverage rules.

use std::path::Path;

use ael_testkit::{TestRepo, ael, fixture};
use rstest::rstest;
use serde_json::Value;

const BROKEN_ANCHOR: &str = "bind/broken-anchor";
const UNBOUND_FILE: &str = "bind/unbound-file";

fn repository(scenario: &Path) -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(scenario);
    repo.commit("sample repository");
    repo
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
#[case::mixed_correct_glob("shared/mixed_go_lean", false)]
#[case::mixed_misspelled_glob(
    "check_rejects_only_globs_that_match_no_repository_file/mixed_misspelled_glob",
    true
)]
#[case::lean_only_correct_glob(
    "check_rejects_only_globs_that_match_no_repository_file/lean_only_correct_glob",
    false
)]
fn check_rejects_only_globs_that_match_no_repository_file(
    #[case] scenario: &str,
    #[case] broken: bool,
) {
    let repo = repository(&fixture!("repo_file_universe").join(scenario));

    // The exit status follows the broken-anchor verdict.
    let check: Value = ael!(&repo, "check", "--allow-spec-edit", "--strict", "--json")
        .exits(i32::from(broken))
        .json();

    assert_eq!(rules(&check).contains(&BROKEN_ANCHOR), broken, "{scenario}");
}

#[test]
fn contract_reports_the_lean_owner_that_check_now_accepts() {
    let repo = repository(&fixture!("repo_file_universe/shared/mixed_go_lean"));

    let contract: Value = ael!(&repo, "contract", "spec/Foo.lean", "--json")
        .ok()
        .json();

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
    let mut repo = repository(&fixture!("repo_file_universe/shared/mixed_go_lean"));
    repo.write("kernels/k.cu", "__global__ void k() {}\n")
        .write("ci/build.yml", "name: ci\n")
        .write("db/schema.sql", "create table t(x int);\n");
    repo.commit("assets");

    let check: Value = ael!(&repo, "check", "--allow-spec-edit", "--strict", "--json")
        .ok()
        .json();

    assert!(
        !rules(&check).contains(&UNBOUND_FILE),
        "assets without a language adapter are outside the bind/unbound-file rule: {check}"
    );
}

#[test]
fn python_conftest_at_repo_root_is_not_reported_as_unowned() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture!(
        "repo_file_universe/python_conftest_at_repo_root_is_not_reported_as_unowned"
    ));
    repo.commit("python repo with root conftest");

    let check: Value = ael!(&repo, "check", "--strict", "--json").ok().json();
    assert!(
        !rules(&check).contains(&UNBOUND_FILE),
        "conftest.py should not trigger bind/unbound-file: {check}"
    );
}
