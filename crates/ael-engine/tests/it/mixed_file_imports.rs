//! Symbol-precise incoming import attribution and mixed-owner outgoing forbidden imports.

use ael_engine::{CheckOptions, Engine};
use ael_model::Rule;
use ael_testkit::TestRepo;
use rstest::rstest;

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

const CONSERVATIVE: &str = "mixed-file conservative attribution";

/// Each fixture has one forbidden import, attributed precisely to one importer and one target.
#[rstest]
// An incoming named import reaches the component that owns the symbol, not every file owner.
#[case::incoming_ts_auth("incoming_named_ts_auth", "caller", "auth")]
#[case::incoming_ts_gateway("incoming_named_ts_gateway", "caller", "gateway")]
#[case::incoming_rust_auth("incoming_named_rust_auth", "caller", "auth")]
#[case::incoming_rust_gateway("incoming_named_rust_gateway", "caller", "gateway")]
#[case::incoming_python_auth("incoming_named_python_auth", "caller", "auth")]
#[case::incoming_python_gateway("incoming_named_python_gateway", "caller", "gateway")]
// An outgoing named import belongs to the component whose symbol uses it.
#[case::outgoing_ts_auth("outgoing_named_ts_auth", "auth", "secret")]
#[case::outgoing_ts_gateway("outgoing_named_ts_gateway", "gateway", "secret")]
#[case::outgoing_rust_auth("outgoing_named_rust_auth", "auth", "secret")]
#[case::outgoing_rust_gateway("outgoing_named_rust_gateway", "gateway", "secret")]
#[case::outgoing_go_auth("outgoing_named_go_auth", "auth", "secret")]
#[case::outgoing_go_gateway("outgoing_named_go_gateway", "gateway", "secret")]
#[case::outgoing_python_auth("outgoing_named_python_auth", "auth", "secret")]
#[case::outgoing_python_gateway("outgoing_named_python_gateway", "gateway", "secret")]
// An import used only in a private helper belongs to the helper's caller, not the file's owner.
#[case::helper_closure_ts("outgoing_helper_ts", "auth", "secret")]
#[case::helper_closure_rust("outgoing_helper_rust", "auth", "secret")]
// An import inside a Rust `mod` or a Python function belongs to that symbol.
#[case::nested_scope_rust("outgoing_scoped_rust", "auth", "secret")]
#[case::nested_scope_python("outgoing_scoped_python", "auth", "secret")]
// Calls inside quote-bounded expressions and template literals count as uses.
#[case::quote_bounded_ts("outgoing_quote_bounded_ts", "auth", "secret")]
#[case::template_ts("outgoing_template_ts", "auth", "secret")]
fn precise_imports_have_one_owner(
    #[case] fixture: &str,
    #[case] importer: &str,
    #[case] target: &str,
) {
    let repo = fixture_non_git_repo(&format!("mixed_file_imports/{fixture}"));
    let hits = check_forbidden(&repo);
    let [(entity, _, message)] = hits.as_slice() else {
        panic!("{hits:?}");
    };
    assert_eq!(*entity, format!("component.{importer}"));
    assert!(
        message.contains(&format!("(component.{target})")),
        "{message}"
    );
    assert!(!message.contains(CONSERVATIVE), "{message}");
}

/// Each fixture reports its import once for each `(importer, target)` pair of owners.
#[rstest]
// A wildcard or package import reaches every owner of the destination file.
#[case::incoming_wildcard_rust("incoming_wildcard_rust", [("caller", "auth"), ("caller", "gateway")], false)]
#[case::incoming_package_go("incoming_go_package", [("caller", "auth"), ("caller", "gateway")], false)]
// An import with no named use falls back to every owner of the importing file.
#[case::side_effect_ts("outgoing_fallback_ts", [("auth", "secret"), ("gateway", "secret")], true)]
#[case::wildcard_rust("outgoing_fallback_rust", [("auth", "secret"), ("gateway", "secret")], true)]
// Tied globs without symbol claims are not a mixed file.
#[case::tied_globs("tied_globs", [("a", "secret"), ("b", "secret")], false)]
fn ambiguous_imports_reach_every_owner(
    #[case] fixture: &str,
    #[case] owners: [(&str, &str); 2],
    #[case] conservative: bool,
) {
    let repo = fixture_non_git_repo(&format!("mixed_file_imports/{fixture}"));
    let hits = check_forbidden(&repo);
    assert_eq!(hits.len(), owners.len(), "{hits:?}");
    for (importer, target) in owners {
        assert!(
            hits.iter().any(
                |(entity, _, message)| *entity == format!("component.{importer}")
                    && message.contains(&format!("(component.{target})"))
            ),
            "{importer} -> {target}: {hits:?}"
        );
    }
    for (_, _, message) in &hits {
        assert_eq!(message.contains(CONSERVATIVE), conservative, "{message}");
    }
}

#[test]
fn top_level_require_still_reaches_the_consumer_in_a_mixed_file() {
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_ts_auth");
    repo.write(
        "src/server/middleware.ts",
        "const secret = require('../secret');\nexport function verify_jwt() { return secret.leak(); }",
    );
    let hits = check_forbidden(&repo);
    assert!(hits.iter().any(|hit| hit.0 == "component.auth"), "{hits:?}");
}

#[test]
fn same_line_inline_uses_keep_distinct_rust_callers() {
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_rust_auth");
    repo.write(
        "src/server/middleware.rs",
        "pub fn route() { crate::secret::leak(); } pub fn verify_jwt() { crate::secret::leak(); }",
    );
    let hits = check_forbidden(&repo);
    assert_eq!(
        hits.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
        ["component.auth", "component.gateway"]
    );
}
