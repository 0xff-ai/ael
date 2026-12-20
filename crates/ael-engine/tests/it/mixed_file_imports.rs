//! Symbol-precise incoming import attribution and mixed-owner outgoing forbidden imports.

use ael_engine::{CheckOptions, Engine};
use ael_model::Rule;
use ael_testkit::TestRepo;

use crate::{fixture_non_git_repo, open_engine};

fn check_forbidden(repo: &TestRepo) -> Vec<(String, u64, String)> {
    let mut engine: Engine = open_engine(repo);
    let report = engine.check(&CheckOptions::default()).unwrap();
    let mut hits: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|diag| diag.rule == Rule::ArchForbiddenDep)
        .map(|diag| {
            (
                diag.entity
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                diag.loc.as_ref().map_or(0, |loc| loc.line),
                diag.message.clone(),
            )
        })
        .collect();
    hits.sort();
    hits
}

fn assert_only_source(hits: &[(String, u64, String)], expected: &str, target: &str) {
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].0, expected, "{hits:?}");
    assert!(
        hits[0].2.contains(&format!("(component.{target})")),
        "{hits:?}"
    );
}

#[test]
fn incoming_named_imports_prefer_symbol_owners_ts_rust_python() {
    // TypeScript
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_named_ts_auth");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.caller", "auth");
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_named_ts_gateway");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.caller", "gateway");

    // Rust
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_named_rust_auth");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.caller", "auth");
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_named_rust_gateway");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.caller", "gateway");

    // Python
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_named_python_auth");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.caller", "auth");
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_named_python_gateway");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.caller", "gateway");
}

#[test]
fn incoming_wildcard_and_module_imports_union_file_owners() {
    // Rust wildcard import.
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_wildcard_rust");
    let hits = check_forbidden(&repo);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().all(|hit| hit.0 == "component.caller"));
    assert!(hits.iter().any(|hit| hit.2.contains("(component.auth)")));
    assert!(hits.iter().any(|hit| hit.2.contains("(component.gateway)")));

    // Go package import resolves to the union of the destination file's owners.
    let repo = fixture_non_git_repo("mixed_file_imports/incoming_go_package");
    let hits = check_forbidden(&repo);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().any(|hit| hit.2.contains("(component.auth)")));
    assert!(hits.iter().any(|hit| hit.2.contains("(component.gateway)")));
}

#[test]
fn outgoing_named_imports_isolate_ts_rust_go_python() {
    // TypeScript
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_ts_auth");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_ts_gateway");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.gateway", "secret");

    // Rust
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_rust_auth");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_rust_gateway");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.gateway", "secret");

    // Go
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_go_auth");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_go_gateway");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.gateway", "secret");

    // Python
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_python_auth");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_python_gateway");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.gateway", "secret");
}

#[test]
fn outgoing_named_imports_follow_local_helper_closure_rust_and_ts() {
    // TypeScript helper closure: top-level import used only in private helper called by auth's
    // `verify_jwt` still attributes to auth rather than the helper's default file owner.
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_helper_ts");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");

    // Rust helper closure.
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_helper_rust");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
}

#[test]
fn outgoing_scoped_imports_attribute_to_enclosing_symbol_rust_and_python() {
    // Rust nested `mod` scope: the import is owned by the module symbol, not file defaults.
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_scoped_rust");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");

    // Python function-local `import` attributes to the enclosing function.
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_scoped_python");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
}

#[test]
fn outgoing_conservative_fallback_marks_mixed_file_attribution() {
    // TypeScript side-effect import falls back to every owner in the mixed file.
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_fallback_ts");
    let hits = check_forbidden(&repo);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().any(|hit| hit.0 == "component.auth"));
    assert!(hits.iter().any(|hit| hit.0 == "component.gateway"));
    assert!(
        hits.iter()
            .all(|hit| hit.2.contains("mixed-file conservative attribution")),
        "{hits:?}"
    );

    // Rust wildcard import uses the same conservative mixed-file fallback.
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_fallback_rust");
    let hits = check_forbidden(&repo);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(
        hits.iter()
            .all(|hit| hit.2.contains("mixed-file conservative attribution")),
        "{hits:?}"
    );
}

#[test]
fn outgoing_mixed_attribution_sees_calls_inside_quote_bounded_expressions_and_templates() {
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_quote_bounded_ts");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
    assert!(
        !hits[0].2.contains("mixed-file conservative attribution"),
        "{hits:?}"
    );

    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_template_ts");
    let hits = check_forbidden(&repo);
    assert_only_source(&hits, "component.auth", "secret");
    assert!(
        !hits[0].2.contains("mixed-file conservative attribution"),
        "{hits:?}"
    );
}

#[test]
fn tied_glob_owners_without_symbol_claims_skip_mixed_attribution_label() {
    let repo = fixture_non_git_repo("mixed_file_imports/tied_globs");
    let hits = check_forbidden(&repo);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(
        hits.iter()
            .all(|hit| !hit.2.contains("mixed-file conservative attribution")),
        "{hits:?}"
    );
}
