//! End-to-end compilation tests for the four spec-only fixtures under
//! `crates/ael-testkit/fixtures/specs/`, verifying that `.ael/ext/*.k` extensions compile cleanly
//! with zero `Severity::Error` diagnostics.

use std::fs;
use std::path::{Path, PathBuf};

use ael_kcl::load_workspace_from_ael_dir;
use ael_model::Severity;
use ael_testkit::fixture_spec_dir;
use tempfile::TempDir;
use walkdir::WalkDir;

/// Copy the fixture's `.ael` (excluding `.gen/`) into an isolated [`TempDir`] so parallel
/// test processes never race on `.ael/.gen/` or dirty the repository working tree.
fn copy_fixture_ael_dir(name: &str) -> (TempDir, PathBuf) {
    let src = fixture_spec_dir(name);
    let tmp = TempDir::new().expect("create temp dir for fixture");
    let dst = tmp.path().join(".ael");
    copy_dir_excluding_gen(&src, &dst);
    (tmp, dst)
}

fn copy_dir_excluding_gen(src: &Path, dst: &Path) {
    for entry in WalkDir::new(src)
        .into_iter()
        .filter_entry(|e| e.file_name().to_str() != Some(".gen"))
    {
        let entry = entry.expect("walk fixture .ael");
        let rel = entry
            .path()
            .strip_prefix(src)
            .expect("strip fixture .ael prefix");
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target).expect("create fixture dir");
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).expect("create parent dir");
            }
            fs::copy(entry.path(), &target).expect("copy fixture file");
        }
    }
}

#[test]
fn all_four_fixture_specs_compile_with_zero_errors() {
    let cases = [
        ("kubernetes", "controller"),
        ("redis", "redis_command"),
        ("sqlite", "file_format"),
        ("stripe", "payment_endpoint"),
    ];

    for (name, expected_subtype) in cases {
        let (_tmp, ael_dir) = copy_fixture_ael_dir(name);
        assert!(
            ael_dir.join("ext").is_dir(),
            "fixture `{name}` must declare `.ael/ext/`"
        );

        let ws = load_workspace_from_ael_dir(&ael_dir)
            .unwrap_or_else(|e| panic!("failed to compile fixture `{name}`: {e:#}"));
        let ws_again = load_workspace_from_ael_dir(&ael_dir)
            .unwrap_or_else(|e| panic!("failed to recompile fixture `{name}`: {e:#}"));
        assert_eq!(
            serde_json::to_string(&ws.graph).unwrap(),
            serde_json::to_string(&ws_again.graph).unwrap(),
            "fixture `{name}` graph compilation must be deterministic across repeated runs"
        );

        let errors: Vec<_> = ws
            .graph
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert!(
            errors.is_empty(),
            "fixture `{name}` produced Error diagnostics: {errors:#?}"
        );
        assert!(
            !ws.graph.entities.is_empty(),
            "fixture `{name}` produced zero entities"
        );
        assert!(
            ws.graph
                .entities
                .values()
                .any(|e| e.subtype.as_deref() == Some(expected_subtype)),
            "fixture `{name}` missing expected extension subtype `{expected_subtype}`"
        );
        assert!(
            ws.graph
                .entities
                .values()
                .any(|e| !e.extra.is_empty() && e.loc.is_some()),
            "fixture `{name}` missing extension extras with source locations"
        );
    }
}
