//! Consolidated integration test binary for `ael-kcl`.
//!
//! Grouping all integration test modules into one binary avoids linking KCL four separate times
//! while preserving the module-qualified test symbol names anchored in `.ael/system.k`.

mod binds;
mod compile_cache;
mod compiler_pipeline;
mod context;
mod edge_arguments;
mod error_locations;
mod extern_refs;
mod fixture_specs;
mod ontology_parity;
mod owner;
mod phases;
mod schema_doc;
mod slices;

use ael_kcl::load_workspace;
use ael_model::Severity;
use ael_testkit::{FixtureError, TestRepo};

/// Compile `fixture` and compare its errors with the `# error: <rule> <text>` comments.
///
/// See [`TestRepo::write_fixture`] for the format.
#[track_caller]
fn check(fixture: &str) {
    let repo = TestRepo::from_fixture(fixture);
    let workspace = load_workspace(repo.root()).expect("workspace loads with diagnostics");
    let errors = workspace
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error);
    repo.assert_errors(errors.map(|d| {
        let loc = d
            .loc
            .as_ref()
            .unwrap_or_else(|| panic!("an error without a location: {d:?}"));
        FixtureError {
            file: loc.file.clone(),
            line: loc.line,
            rule: d.rule.to_string(),
            message: d.message.clone(),
        }
    }));
}
