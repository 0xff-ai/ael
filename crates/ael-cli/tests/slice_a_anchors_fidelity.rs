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

fn daemon_socket(cwd: &Path) -> std::path::PathBuf {
    let status = run_json(cwd, &["serve", "--status", "--json"], true);
    assert_eq!(status["running"], true, "{status}");
    let socket = std::path::PathBuf::from(status["socket"].as_str().expect("daemon socket"));
    assert!(
        socket.exists(),
        "daemon socket should exist at {}",
        socket.display()
    );
    let daemon_json = socket.parent().expect("socket parent").join("daemon.json");
    assert!(
        daemon_json.is_file(),
        "daemon.json should exist beside socket"
    );
    socket
}

#[cfg(unix)]
fn uds_health(socket: &Path) -> Value {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    let mut stream = UnixStream::connect(socket).expect("connect to daemon UDS socket");
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).unwrap();
    stream.set_write_timeout(timeout).unwrap();
    stream
        .write_all(b"GET /_daemon/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (_, body) = raw
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("malformed daemon health response: {raw}"));
    serde_json::from_str(body).expect("valid daemon health JSON")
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
    let runnable = inline_tests
        .iter()
        .find(|t| {
            t["qualified"]
                .as_str()
                .unwrap()
                .contains("z25_needle_works")
                && t["is_test_entry"] == true
        })
        .unwrap_or_else(|| panic!("expected runnable inline test entry in {inline_tests:?}"));
    assert_eq!(
        runnable["recipe"],
        serde_json::json!("impl.symbol(\"z25_needle_works\")"),
        "uniquely resolvable inline test must get an exact paste-ready recipe"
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
    let _warm = run_json(repo.root(), &["map", "--json"], true);
    let socket = daemon_socket(repo.root());
    #[cfg(unix)]
    let before_anchors = uds_health(&socket)["rpc_count"]
        .as_u64()
        .expect("rpc_count");
    let daemon_anchors = run_json(
        repo.root(),
        &["scan", "--anchors", "--path", "src/core/mod.rs", "--json"],
        true,
    );
    #[cfg(unix)]
    {
        let after = uds_health(&socket)["rpc_count"]
            .as_u64()
            .expect("rpc_count");
        assert!(
            after > before_anchors,
            "anchors CLI call must dispatch over UDS RPC (before={before_anchors}, after={after})"
        );
    }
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

    #[cfg(unix)]
    let before_edges = uds_health(&socket)["rpc_count"]
        .as_u64()
        .expect("rpc_count");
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
    #[cfg(unix)]
    {
        let after = uds_health(&socket)["rpc_count"]
            .as_u64()
            .expect("rpc_count");
        assert!(
            after > before_edges,
            "boundary-edges CLI call must dispatch over UDS RPC (before={before_edges}, after={after})"
        );
    }
    assert_eq!(with_edges, daemon_edges);

    let _ = run(repo.root(), &["serve", "--stop"], true);
}

#[test]
fn anchors_bound_test_candidates_and_honor_match_filtering() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"bounds\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("src/lib.rs", "pub fn target() -> i32 { 1 }\n");
    let mut test_src = String::from("use bounds::target;\n");
    for i in 0..8 {
        test_src.push_str(&format!(
            "#[test]\nfn alpha_{i:02}() {{ assert_eq!(target(), 1); }}\n"
        ));
    }
    test_src.push_str("#[test]\nfn beta_00() { assert_eq!(target(), 1); }\n");
    repo.write("tests/many.rs", &test_src);

    let paged = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--limit",
            "2",
            "--json",
        ],
        false,
    );
    let candidates = &paged["test_candidates"];
    assert!(
        candidates["importing_tests"].as_array().unwrap().len() <= 2,
        "linked tests must be bounded per page: {candidates:#}"
    );
    assert_eq!(candidates["importing_tests_total"], 9);
    assert_eq!(candidates["inline_tests_total"], 0);
    assert_eq!(paged["declarations"]["items"].as_array().unwrap().len(), 1);

    let filtered = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--match",
            "alpha_03",
            "--json",
        ],
        false,
    );
    let entries = filtered["test_candidates"]["importing_tests"]
        .as_array()
        .unwrap();
    assert_eq!(entries.len(), 1, "expected only alpha_03 in {entries:?}");
    assert!(
        entries[0]["qualified"]
            .as_str()
            .unwrap()
            .contains("alpha_03")
    );
}

#[test]
fn fidelity_flags_missing_ts_relative_imports_and_recovered_syntax_errors() {
    let ts = TestRepo::new();
    ts.write("package.json", "{\"name\":\"web\"}\n");
    ts.write(
        "src/clean.ts",
        "import { Hono } from 'hono';\nexport function handler() { return new Hono(); }\n",
    );
    let clean = run_json(
        ts.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(
        clean["fidelity"]["partial"], false,
        "external npm import must stay clean: {clean:#}"
    );
    assert_eq!(
        clean["fidelity"]["import_resolution"]["unresolved_internal"],
        0
    );

    ts.write(
        "src/missing.ts",
        "import { x } from './missing';\nexport function useX() { return x; }\n",
    );
    let missing = run_json(
        ts.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(missing["fidelity"]["partial"], true);
    assert!(
        missing["fidelity"]["import_resolution"]["unresolved_internal"]
            .as_u64()
            .unwrap()
            >= 1
    );

    let bad = TestRepo::new();
    bad.write(
        "Cargo.toml",
        "[package]\nname = \"broken\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    bad.write("src/lib.rs", "pub fn broken( { let x = ; }\n");
    let malformed = run_json(
        bad.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert!(
        malformed["fidelity"]["unparsed_files"].as_u64().unwrap() >= 1,
        "malformed source must be reported as unparsed: {malformed:#}"
    );
    assert_eq!(malformed["fidelity"]["partial"], true);
}

#[test]
fn anchors_helper_only_test_file_has_no_fake_runnable_entries() {
    let repo = TestRepo::new();
    repo.write(
        "tests/helper_only.c",
        "int helper_value(void) { return 1; }\n",
    );
    let report = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "tests/helper_only.c",
            "--json",
        ],
        false,
    );
    let declarations = report["declarations"]["items"].as_array().unwrap();
    let helper = declarations
        .iter()
        .find(|row| row["name"] == "helper_value")
        .expect("helper declaration");
    assert_eq!(helper["is_test_entry"], false);
    let candidates = &report["test_candidates"];
    for group in [
        "inline_tests",
        "importing_tests",
        "cochanged_tests",
        "sibling_tests",
        "bound_verifiers",
    ] {
        assert!(
            candidates[group]
                .as_array()
                .is_none_or(|rows| rows.iter().all(|row| row["is_test_entry"] == false)),
            "helper-only file must not fabricate runnable entries in {group}: {candidates:#}"
        );
    }

    let tests_report = run_json(repo.root(), &["scan", "--tests", "--json"], false);
    let rows = tests_report["tests"]["items"].as_array().unwrap();
    let row = rows
        .iter()
        .find(|row| row["test_file"] == "tests/helper_only.c")
        .expect("helper-only test file row");
    assert_eq!(row["test_entries"], 0);
}

#[test]
fn boundary_edges_preserve_reciprocal_cross_boundary_edges() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"cycle\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("src/lib.rs", "pub mod core;\npub mod api;\n");
    repo.write(
        "src/core/mod.rs",
        "use crate::api::serve;\npub fn work() -> i32 { serve() }\n",
    );
    repo.write(
        "src/api/mod.rs",
        "use crate::core::work;\npub fn serve() -> i32 { work() }\n",
    );
    let report = run_json(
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
    let edges = report["one_way_edges"]["items"].as_array().unwrap();
    assert!(
        edges
            .iter()
            .any(|edge| edge["from"] == "src/core" && edge["to"] == "src/api"),
        "expected inside -> outside boundary edge in {edges:?}"
    );
    assert!(
        edges
            .iter()
            .any(|edge| edge["from"] == "src/api" && edge["to"] == "src/core"),
        "expected outside -> inside reciprocal boundary edge in {edges:?}"
    );
}

#[test]
fn java_test_attribute_methods_are_runnable_entries() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("javaapp", &[]);
    repo.write(
        ".ael/kcl.mod",
        "[package]\nname = \"javaapp\"\nversion = \"0.1.0\"\n\n[ael]\nexperimental = [\"lang:java\"]\n",
    );
    repo.write(
        "src/test/java/app/ServiceTest.java",
        "package app;\nimport org.junit.jupiter.api.Test;\npublic class ServiceTest {\n  @Test\n  public void works() {}\n  public void helper() {}\n}\n",
    );
    let report = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/test/java/app/ServiceTest.java",
            "--json",
        ],
        false,
    );
    let declarations = report["declarations"]["items"].as_array().unwrap();
    let works = declarations
        .iter()
        .find(|row| row["name"] == "works")
        .expect("annotated method");
    assert_eq!(works["is_test_entry"], true);
    let helper = declarations
        .iter()
        .find(|row| row["name"] == "helper")
        .expect("helper method");
    assert_eq!(helper["is_test_entry"], false);
}

#[test]
fn ts_fidelity_uses_positive_asset_allowlist_and_verifies_ignored_target_exists() {
    // 1. Unknown non-asset suffix (`./user.service`) MUST still be flagged as unresolved.
    let repo = TestRepo::new();
    repo.write("package.json", "{ \"name\": \"ts-strict\" }\n");
    repo.write(
        "src/app.ts",
        "import './styles.css';\nimport { UserService } from './user.service';\nexport const x = UserService;\n",
    );
    let report = run_json(
        repo.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(report["fidelity"]["partial"], true, "{report:#}");
    assert_eq!(
        report["fidelity"]["import_resolution"]["unresolved_internal"], 1,
        "only `./user.service` should be flagged while `./styles.css` is allowed: {report:#}"
    );

    // 2. Ignoring `**/*.js` must NOT suppress a genuinely non-existent `./missing`,
    //    while an actually existing ignored `./gen` file IS cleanly suppressed.
    let repo2 = TestRepo::new();
    repo2.with_kcl_mod("ts_ignore", &[]);
    repo2.write(
        ".ael/kcl.mod",
        "[package]\nname = \"ts_ignore\"\nversion = \"0.1.0\"\n\n[ael]\nignore = [\"**/*.js\", \"src/gen.ts\"]\n",
    );
    repo2.write("package.json", "{ \"name\": \"ts-ignore\" }\n");
    repo2.write("src/gen.ts", "export const generated = 1;\n");
    repo2.write(
        "src/index.ts",
        "import { generated } from './gen';\nimport { nope } from './missing';\nexport const v = [generated, nope];\n",
    );
    let report2 = run_json(
        repo2.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(report2["fidelity"]["partial"], true, "{report2:#}");
    assert_eq!(
        report2["fidelity"]["import_resolution"]["unresolved_internal"], 1,
        "`./missing` must remain unresolved even when `**/*.js` is ignored, while existing ignored `./gen` stays clean: {report2:#}"
    );
}

#[test]
fn fidelity_three_way_split_and_ts_clean_parses_with_export_list_visibility() {
    // 3-way fidelity split: recovered syntax error vs independent lowering issue (invalid UTF-8).
    let repo = TestRepo::new();
    repo.write("package.json", "{\"name\":\"web\"}\n");
    repo.write(
        "src/recovered.ts",
        "export function kept(): number {\n  return 1;\n}\nexport function broken( {\n  const x = ;\n}\nexport function after(): void {}\n",
    );
    repo.write_bytes("src/lossy.ts", b"// caf\xe9\nexport const lossy = 1;\n");
    let report = run_json(
        repo.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(report["fidelity"]["parse_failed_files"], 0, "{report:#}");
    assert_eq!(
        report["fidelity"]["syntax_recovered_files"], 1,
        "{report:#}"
    );
    assert_eq!(report["fidelity"]["lowering_issue_files"], 1, "{report:#}");
    assert_eq!(report["fidelity"]["unparsed_files"], 2, "{report:#}");
    assert_eq!(report["fidelity"]["partial"], true);
    let samples = report["fidelity"]["syntax_recovered_samples"]
        .as_array()
        .unwrap();
    assert_eq!(samples.len(), 1, "{samples:?}");
    assert_eq!(samples[0]["file"], "src/recovered.ts");
    assert_eq!(samples[0]["first_error_line"], 4);
    assert_eq!(samples[0]["error_nodes"], 3);
    assert_eq!(samples[0]["missing_nodes"], 0);
    assert_eq!(samples[0]["retained_declarations"], 1);
    assert_eq!(samples[0]["intersects_declaration_header"], false);
    let lowering = report["fidelity"]["lowering_issue_samples"]
        .as_array()
        .unwrap();
    assert!(
        lowering
            .iter()
            .any(|sample| sample["file"] == "src/lossy.ts"),
        "{lowering:?}"
    );

    let md = run(repo.root(), &["scan", "--section", "fidelity"], false);
    assert!(md.status.success());
    let md = String::from_utf8_lossy(&md.stdout);
    assert!(md.contains("1 syntax-recovered file(s)"), "{md}");
    assert!(md.contains("1 lowering issue file(s)"), "{md}");
    assert!(md.contains("src/recovered.ts:4"), "{md}");
    assert!(
        md.contains("3 error node(s), 1 declarations retained"),
        "{md}"
    );
    assert!(md.contains("### Syntax-recovered files"), "{md}");
    assert!(md.contains("### Lowering issue samples"), "{md}");

    // Clean parse of the three TS grammar regression constructs plus local export visibility.
    let clean = TestRepo::new();
    clean.write("package.json", "{\"name\":\"clean-ts\"}\n");
    clean.write(
        "src/overloads.ts",
        "interface A {\n  <T>(x: T): T\n  <T>(): T\n}\nexport interface AfterOverloads {}\nexport function afterFn(): void {}\n",
    );
    clean.write("src/types.ts", "export interface Foo { x: number; }\n");
    clean.write("src/facade.ts", "export type * from './types';\n");
    clean.write(
        "src/Prefs.tsx",
        "export default function Prefs() { return <h3>Date & Time</h3> }",
    );
    clean.write(
        "src/hono.ts",
        "class Hono {\n  request() {}\n  #dispatch() {}\n  private _basePath = '';\n  protected helper() {}\n}\nexport { Hono as HonoBase };\n",
    );
    let clean_report = run_json(
        clean.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(
        clean_report["fidelity"]["parse_failed_files"], 0,
        "{clean_report:#}"
    );
    assert_eq!(
        clean_report["fidelity"]["syntax_recovered_files"], 0,
        "{clean_report:#}"
    );
    assert_eq!(
        clean_report["fidelity"]["lowering_issue_files"], 0,
        "{clean_report:#}"
    );
    assert_eq!(
        clean_report["fidelity"]["unparsed_files"], 0,
        "{clean_report:#}"
    );
    assert_eq!(
        clean_report["fidelity"]["partial"], false,
        "{clean_report:#}"
    );

    let anchors = run_json(
        clean.root(),
        &["scan", "--anchors", "--path", "src", "--json"],
        false,
    );
    let declarations = anchors["declarations"]["items"].as_array().unwrap();
    let find_decl = |file: &str, qualified: &str| {
        declarations
            .iter()
            .find(|row| row["file"] == file && row["qualified"] == qualified)
            .unwrap_or_else(|| panic!("missing {file} {qualified} in {declarations:?}"))
    };
    let after_interface = find_decl("src/overloads.ts", "AfterOverloads");
    assert_eq!(
        (
            after_interface["line_start"].as_u64(),
            after_interface["line_end"].as_u64()
        ),
        (Some(5), Some(5))
    );
    assert_eq!(after_interface["visibility"], "pub");
    let after_fn = find_decl("src/overloads.ts", "afterFn");
    assert_eq!(
        (
            after_fn["line_start"].as_u64(),
            after_fn["line_end"].as_u64()
        ),
        (Some(6), Some(6))
    );
    assert_eq!(after_fn["visibility"], "pub");

    let prefs_src = "export default function Prefs() { return <h3>Date & Time</h3> }";
    let prefs = find_decl("src/Prefs.tsx", "Prefs");
    let expected_start = prefs_src.find("function Prefs").unwrap();
    assert_eq!(prefs["byte_start"].as_u64(), Some(expected_start as u64));
    assert_eq!(prefs["byte_end"].as_u64(), Some(prefs_src.len() as u64));
    assert_eq!(
        (prefs["line_start"].as_u64(), prefs["line_end"].as_u64()),
        (Some(1), Some(1))
    );

    assert_eq!(find_decl("src/hono.ts", "Hono")["visibility"], "pub");
    assert_eq!(
        find_decl("src/hono.ts", "Hono::request")["visibility"],
        "pub"
    );
    for private_member in ["Hono::#dispatch", "Hono::_basePath", "Hono::helper"] {
        assert_ne!(
            find_decl("src/hono.ts", private_member)["visibility"],
            "pub",
            "{private_member} must remain non-public"
        );
    }
    assert!(
        declarations.iter().all(|row| row["name"] != "HonoBase"),
        "export alias must preserve declaration identity"
    );
}

#[test]
fn anchors_surface_hidden_internal_declarations_hint() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"vis\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        "pub fn public_entry() -> i32 { internal_helper() }\npub(crate) fn internal_helper() -> i32 { 42 }\n",
    );

    let default_json = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--match",
            "internal_helper",
            "--json",
        ],
        false,
    );
    assert_eq!(
        default_json["declarations"]["total"], 0,
        "restricted decl should stay hidden by default: {default_json:#}"
    );
    assert_eq!(
        default_json["hidden_internal_declarations"], 1,
        "hidden internal count must be surfaced: {default_json:#}"
    );

    let default_md = run(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--match",
            "internal_helper",
        ],
        false,
    );
    assert!(default_md.status.success());
    let md_stdout = String::from_utf8_lossy(&default_md.stdout);
    assert!(
        md_stdout.contains("1 internal declaration hidden; pass `--internal`"),
        "markdown output must hint `--internal`: {md_stdout}"
    );

    let internal_json = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--match",
            "internal_helper",
            "--internal",
            "--json",
        ],
        false,
    );
    assert_eq!(internal_json["declarations"]["total"], 1);
    assert_eq!(internal_json["hidden_internal_declarations"], 0);
}
