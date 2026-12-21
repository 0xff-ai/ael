use ael_testkit::TestRepo;
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

fn run(cwd: &Path, args: &[&str], daemon: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    if daemon {
        cmd.env_remove("AEL_NO_DAEMON");
    } else {
        cmd.env("AEL_NO_DAEMON", "1");
    }
    cmd.current_dir(cwd).args(args).output().unwrap()
}

fn run_json(cwd: &Path, args: &[&str], daemon: bool) -> Value {
    let out = run(cwd, args, daemon);
    assert!(
        out.status.success(),
        "command {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON stdout")
}

#[test]
fn anchors_scans_past_20_files_paginates_and_separates_helpers_and_macro_suites() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"big\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    let mut mod_lines = String::new();
    for i in 1..=25 {
        let name = format!("m{i:02}");
        mod_lines.push_str(&format!("pub mod {name};\n"));
        let body = if i == 25 {
            r#"
pub fn z25_needle() -> i32 { 25 }

#[cfg(test)]
mod tests {
    fn make_helper() -> i32 { 0 }

    #[test]
    fn z25_needle_works() {
        assert_eq!(super::z25_needle(), 25 + make_helper());
    }
}
"#
            .to_owned()
        } else {
            format!("pub fn fn_{i:02}() -> i32 {{ {i} }}\n")
        };
        repo.write(&format!("src/mods/{name}.rs"), &body);
    }
    repo.write("src/mods/mod.rs", &mod_lines);
    repo.write("src/lib.rs", "pub mod mods;\n");
    repo.write(
        "tests/macro_only.rs",
        r#"
use big::mods::m25::z25_needle;

macro_rules! rgtest {
    ($name:ident, $body:block) => {
        #[test]
        fn $name() $body
    };
}

rgtest!(checks_needle, { assert_eq!(z25_needle(), 25); });
"#,
    );

    // Cold-start (no .ael/): file #25 must be found (previously silently dropped at 20 files).
    let needle = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/mods",
            "--match",
            "z25_needle",
            "--json",
        ],
        false,
    );
    assert_eq!(needle["files_scanned"], 26);
    let decls = needle["declarations"]["items"].as_array().unwrap();
    assert_eq!(decls.len(), 1);
    assert_eq!(decls[0]["qualified"], "z25_needle");
    assert_eq!(decls[0]["file"], "src/mods/m25.rs");
    assert_eq!(decls[0]["resolution_status"], "unique");
    assert!(decls[0]["byte_end"].as_u64().unwrap() > decls[0]["byte_start"].as_u64().unwrap());

    // Inline test candidates distinguish runnable entry vs helper.
    let inline_tests = needle["test_candidates"]["inline_tests"]
        .as_array()
        .unwrap();
    assert!(
        inline_tests.iter().any(|t| t["qualified"]
            .as_str()
            .unwrap()
            .contains("z25_needle_works")
            && t["is_test_entry"] == true),
        "expected runnable inline test entry in {inline_tests:?}"
    );
    assert!(
        !inline_tests
            .iter()
            .any(|t| t["qualified"].as_str().unwrap().contains("make_helper")
                && t["is_test_entry"] == true),
        "helper must not be marked as runnable test entry"
    );

    // Macro-only test suite importing m25.rs is surfaced with impl.file recommendation.
    let macros = needle["test_candidates"]["macro_suites"]
        .as_array()
        .unwrap();
    assert!(
        macros.iter().any(|m| m["file"] == "tests/macro_only.rs"
            && m["recipe"].as_str().unwrap().contains("impl.file")),
        "expected macro test suite in {macros:?}"
    );

    // Replayable pagination on `--anchors --limit 5`.
    let page1 = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/mods",
            "--limit",
            "5",
            "--json",
        ],
        false,
    );
    assert_eq!(page1["declarations"]["items"].as_array().unwrap().len(), 5);
    assert_eq!(page1["declarations"]["total"], 25);
    let next = page1["declarations"]["next_command"].as_str().unwrap();
    assert!(
        next.contains("--anchors") && next.contains("--offset 5") && !next.contains("--section")
    );

    let page2 = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/mods",
            "--offset",
            "5",
            "--limit",
            "5",
            "--json",
        ],
        false,
    );
    assert_eq!(page2["declarations"]["offset"], 5);
    assert_eq!(page2["declarations"]["items"].as_array().unwrap().len(), 5);
    assert_ne!(
        page1["declarations"]["items"][0]["qualified"],
        page2["declarations"]["items"][0]["qualified"]
    );

    // `scan --tests` also surfaces the zero-entry macro suite instead of hiding it.
    let tests_report = run_json(repo.root(), &["scan", "--tests", "--json"], false);
    let test_rows = tests_report["tests"]["items"].as_array().unwrap();
    assert!(
        test_rows.iter().any(|r| {
            r["test_file"] == "tests/macro_only.rs"
                && r["is_macro_or_unindexed"] == true
                && r["test_entries"] == 0
                && r["recommended_recipe"]
                    .as_str()
                    .is_some_and(|s| s.contains("impl.file"))
        }),
        "macro test file missing from `scan --tests`: {test_rows:?}"
    );
}

#[test]
fn fidelity_avoids_false_partial_on_external_deps_and_docs_but_flags_disabled_languages() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"clean\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nserde = \"1\"\n",
    );
    repo.write("README.md", "# Clean repo\n");
    repo.write("config.json", "{\"ok\": true}\n");
    repo.write(
        "src/lib.rs",
        "use serde::Serialize;\npub struct Item;\nimpl Item { pub fn id(&self) -> u32 { 1 } }\n",
    );

    let clean = run_json(
        repo.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(
        clean["fidelity"]["partial"], false,
        "clean repo must not trigger partial: {clean:#}"
    );
    assert_eq!(
        clean["fidelity"]["import_resolution"]["unresolved_internal"],
        0
    );
    assert!(
        clean["fidelity"]
            .get("disabled_languages")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
    );

    let clean_md = run(repo.root(), &["scan"], false);
    assert!(!String::from_utf8_lossy(&clean_md.stdout).contains("! Partial index:"));

    // Add a compiled-but-disabled experimental language file (.sol).
    repo.write("contracts/Vault.sol", "contract Vault { uint256 x; }\n");
    let partial = run_json(
        repo.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(partial["fidelity"]["partial"], true);
    let disabled = partial["fidelity"]["disabled_languages"]
        .as_array()
        .unwrap();
    assert_eq!(disabled.len(), 1);
    assert_eq!(disabled[0]["feature_gate"], "lang:solidity");
    assert_eq!(disabled[0]["file_count"], 1);

    let partial_md = run(repo.root(), &["scan"], false);
    assert!(
        String::from_utf8_lossy(&partial_md.stdout).contains("! Partial index:"),
        "expected partial index banner in scan Markdown"
    );
}

#[test]
fn boundary_edges_features_capabilities_and_uds_daemon_parity() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("src/lib.rs", "pub mod core;\npub mod api;\n");
    repo.write("src/core/mod.rs", "pub fn work() -> i32 { 7 }\n");
    repo.write(
        "src/api/mod.rs",
        "use crate::core::work;\npub fn serve() -> i32 { work() }\n",
    );
    repo.with_kcl_mod("app", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Core", statement = "Runs core work." }
ael.Component("api") { title = "API", statement = "Serves requests.", uses = [ref.component("core")] }
ael.Operation(ref.component("core"), "work") { title = "Work", statement = "Computes seven." }

impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**"), impl.file("src/lib.rs")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
impl.Bind(ref.component("core").operation("work")) { code = [impl.symbol("work", "src/core/mod.rs")] }
"#,
    );

    // Without `--include-boundary-edges`, scoped `src/core` has 0 intra-scope edges; with it, api -> core appears.
    let without = run_json(
        repo.root(),
        &["scan", "--path", "src/core", "--json"],
        false,
    );
    assert_eq!(without["edge_scope"], "within --path");
    assert_eq!(without["one_way_edges"]["total"], 0);

    let with_edges = run_json(
        repo.root(),
        &[
            "scan",
            "--path",
            "src/core",
            "--include-boundary-edges",
            "--json",
        ],
        false,
    );
    assert_eq!(
        with_edges["edge_scope"],
        "within --path + boundary-crossing"
    );
    assert!(with_edges["one_way_edges"]["total"].as_u64().unwrap() >= 1);

    // `features --lang rust --json` and `doc lang:rust` return structured capabilities.
    let feat = run_json(
        repo.root(),
        &["features", "--lang", "rust", "--json"],
        false,
    );
    let rows = feat.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "lang:rust");
    assert_eq!(
        rows[0]["capabilities"]["import_precision"],
        "symbol_reexport"
    );
    assert_eq!(rows[0]["capabilities"]["reexport_forwarding"], true);
    assert!(
        !rows[0]["capabilities"]["known_limits"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let bad_lang = run(repo.root(), &["features", "--lang", "notalang"], false);
    assert_eq!(bad_lang.status.code(), Some(2));

    let doc_lang = run(repo.root(), &["doc", "lang:rust"], false);
    assert!(doc_lang.status.success());
    let doc_text = String::from_utf8_lossy(&doc_lang.stdout);
    assert!(doc_text.contains("symbol_reexport") && doc_text.contains("Known limits:"));

    // Genuine UDS daemon parity for `scan --anchors --json` (including `bound_by`), `fidelity`, and `--include-boundary-edges`.
    let local_anchors = run_json(
        repo.root(),
        &["scan", "--anchors", "--path", "src/core/mod.rs", "--json"],
        false,
    );
    let daemon_anchors = run_json(
        repo.root(),
        &["scan", "--anchors", "--path", "src/core/mod.rs", "--json"],
        true,
    );
    assert_eq!(local_anchors, daemon_anchors);
    let bound_by = daemon_anchors["declarations"]["items"][0]["bound_by"]
        .as_array()
        .unwrap();
    assert!(
        bound_by.iter().any(|b| {
            b["entity"]["kind"] == "operation"
                && b["entity"]["id"] == "core::work"
                && b["kind"] == "code"
        }),
        "expected code binding in bound_by: {bound_by:?}"
    );

    let daemon_edges = run_json(
        repo.root(),
        &[
            "scan",
            "--path",
            "src/core",
            "--include-boundary-edges",
            "--json",
        ],
        true,
    );
    assert_eq!(with_edges, daemon_edges);

    let _ = run(repo.root(), &["serve", "--stop"], true);
}
