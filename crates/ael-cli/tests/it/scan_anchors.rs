use std::collections::BTreeSet;
use std::process::Command;

use ael_testkit::TestRepo;
use serde_json::Value;

use crate::{
    assert_daemon_parity, piped, run, run_json, run_json_required_daemon, rust_repo, spec_kcl,
};

fn anchors_json(repo: &TestRepo, args: &[&str]) -> Value {
    let mut full = vec!["scan", "--anchors", "--json"];
    full.extend_from_slice(args);
    run_json(repo.root(), &full, false)
}

#[test]
fn anchors_scans_past_20_files_and_distinguishes_runnable_helpers_and_macro_suites() {
    let repo = rust_repo("big");
    let mut mod_lines = String::new();
    for i in 1..=25 {
        let name = format!("m{i:02}");
        mod_lines.push_str(&format!("pub mod {name};\n"));
        let body = if i == 25 {
            "pub fn z25_needle() -> i32 { 25 }\n#[cfg(test)]\nmod tests {\n  fn make_helper() -> i32 { 0 }\n  #[test]\n  fn z25_needle_works() { assert_eq!(super::z25_needle(), 25 + make_helper()); }\n}\n".to_owned()
        } else {
            format!("pub fn fn_{i:02}() -> i32 {{ {i} }}\n")
        };
        repo.write(&format!("src/mods/{name}.rs"), &body);
    }
    repo.write("src/mods/mod.rs", &mod_lines)
        .write("src/lib.rs", "pub mod mods;\n")
        .write(
            "tests/macro_only.rs",
            "use big::mods::m25::z25_needle;\nmacro_rules! rgtest { ($n:ident, $b:block) => { #[test] fn $n() $b }; }\nrgtest!(checks_needle, { assert_eq!(z25_needle(), 25); });\n",
        )
        .write("tests/helper_only.c", "int helper_value(void) { return 1; }\n");

    let needle = anchors_json(&repo, &["--path", "src/mods", "--match", "z25_needle"]);
    assert_eq!(needle["files_scanned"], 26);
    let decl = &needle["declarations"]["items"][0];
    assert_eq!(decl["qualified"], "z25_needle");
    assert_eq!(decl["file"], "src/mods/m25.rs");
    assert!(decl["byte_end"].as_u64().unwrap() > decl["byte_start"].as_u64().unwrap());

    let verifiers = needle["test_candidates"]["verifiers"].as_array().unwrap();
    let runnable = verifiers
        .iter()
        .find(|t| {
            t["link_kind"] == "inline"
                && t["qualified"]
                    .as_str()
                    .unwrap()
                    .contains("z25_needle_works")
                && t["is_test_entry"] == true
        })
        .expect("runnable inline test");
    assert_eq!(runnable["recipe"], "impl.symbol(\"z25_needle_works\")");
    assert!(
        !verifiers
            .iter()
            .any(|t| t["qualified"].as_str().unwrap().contains("make_helper")
                && t["is_test_entry"] == true)
    );
    assert!(
        needle["test_candidates"]["macro_suites"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["file"] == "tests/macro_only.rs"
                && m["recipe"].as_str().unwrap().contains("impl.file"))
    );

    // Helper-only C test file must never fabricate runnable entries.
    let c_report = anchors_json(&repo, &["--path", "tests/helper_only.c"]);
    assert_eq!(c_report["declarations"]["items"][0]["is_test_entry"], false);

    // `scan --tests` surfaces macro suites as unindexed rather than dropping them.
    let tests_report = run_json(repo.root(), &["scan", "--tests", "--json"], false);
    assert!(
        tests_report["tests"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["test_file"] == "tests/macro_only.rs"
                && r["is_macro_or_unindexed"] == true
                && r["test_entries"] == 0)
    );

    // Java `@Test` methods count as runnable entries; plain methods stay helpers.
    let java = TestRepo::non_git();
    java.with_kcl_mod("javaapp", &[]).write(
        ".ael/kcl.mod",
        "[package]\nname = \"javaapp\"\nversion = \"0.1.0\"\n\n[ael]\nexperimental = [\"lang:java\"]\n",
    );
    java.write(
        "src/test/java/app/ServiceTest.java",
        "package app;\nimport org.junit.jupiter.api.Test;\npublic class ServiceTest {\n  @Test\n  public void works() {}\n  public void helper() {}\n}\n",
    );
    let j = anchors_json(&java, &["--path", "src/test/java/app/ServiceTest.java"]);
    let decls = j["declarations"]["items"].as_array().unwrap();
    assert_eq!(
        decls.iter().find(|r| r["name"] == "works").unwrap()["is_test_entry"],
        true
    );
    assert_eq!(
        decls.iter().find(|r| r["name"] == "helper").unwrap()["is_test_entry"],
        false
    );
}

#[test]
fn anchors_rank_public_callables_first_and_keep_exact_lookups_scoped() {
    // Public methods at bottom of file appear ahead of 25 private fields.
    let ts = TestRepo::non_git();
    ts.write("package.json", "{ \"name\": \"order\" }\n");
    let mut src = String::from("export class Client {\n");
    for i in 1..=25 {
        src.push_str(&format!("  private field_{i:02}: number = {i};\n"));
    }
    src.push_str(
        "  public request(): number { return 1; }\n  public fetch(): number { return 2; }\n}\n",
    );
    ts.write("src/client.ts", &src);

    let page1 = anchors_json(&ts, &["--path", "src/client.ts", "--limit", "2"]);
    let names: Vec<&str> = page1["declarations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"request") && names.contains(&"fetch"),
        "{page1:#}"
    );

    // Browsing ranks exact > qualified > substring, keeps private visible, hides pub(crate) with hint;
    // `--exact` finds restricted names and dot/package aliases.
    let repo = rust_repo("rank");
    repo.write(
        "src/lib.rs",
        "pub fn recall() {}\npub struct Client;\nimpl Client { pub fn call(&self) {} }\npub fn call() {}\npub(crate) fn hidden() {}\nfn private() {}\npub fn add_routes() {}\n",
    )
    .write("src/other.rs", "pub fn add_route() {}\n")
    .write("src/jobs.ts", "export class Job { start() {} }\n")
    .write("jobs/store.go", "package storage\nfunc Open() {}\n");

    let browse = anchors_json(&repo, &["--match", "call"]);
    let rows = browse["declarations"]["items"].as_array().unwrap();
    assert_eq!(rows[0]["qualified"], "call");
    assert_eq!(rows[1]["qualified"], "Client::call");
    assert_eq!(rows[2]["qualified"], "recall");

    let hidden = anchors_json(&repo, &["--path", "src/lib.rs", "--match", "hidden"]);
    assert_eq!(hidden["declarations"]["total"], 0);
    assert_eq!(hidden["hidden_internal_declarations"], 1);
    let md = run(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--match",
            "hidden",
        ],
        false,
    );
    assert!(
        String::from_utf8_lossy(&md.stdout)
            .contains("1 internal declaration hidden; pass `--internal`")
    );

    for (name, vis) in [("hidden", "internal"), ("private", "private")] {
        let exact = anchors_json(&repo, &["--exact", name]);
        assert_eq!(exact["declarations"]["total"], 1);
        assert_eq!(exact["declarations"]["items"][0]["visibility"], vis);
    }
    for (alias, qualified) in [("Job.start", "Job::start"), ("storage::Open", "Open")] {
        let exact = anchors_json(&repo, &["--exact", alias]);
        assert_eq!(exact["declarations"]["items"][0]["qualified"], qualified);
    }

    let miss = anchors_json(&repo, &["--path", "src/lib.rs", "--exact", "add_route"]);
    assert_eq!(miss["declarations"]["total"], 0);
    assert!(miss.get("recovery").is_none());
    let batch = anchors_json(
        &repo,
        &["--target", "src/lib.rs#add_route", "--target", "add_route"],
    );
    let targets = &batch["targets"];
    assert_eq!(targets[0]["status"], "not_found");
    assert!(targets[0].get("recovery").is_none());
    assert_eq!(targets[1]["declarations"][0]["file"], "src/other.rs");
}

#[test]
fn anchors_batch_targets_stdin_private_names_and_compact_pagination() {
    let repo = rust_repo("batch");
    repo.write(
        "src/lib.rs",
        "pub mod alt;\npub(crate) fn hidden() {}\npub fn run() {}\npub fn connect() {}\n#[cfg(test)] mod t { #[test] fn inline_ok() { super::run(); } }\n",
    )
    .write(
        "src/alt.rs",
        "pub fn run() {}\npub struct Job;\nimpl Job { pub fn start(&self) {} }\n",
    )
    .write("src/hono.ts", "export class Hono { #dispatch() {} }\n")
    .write("notes.txt", "doc\n");
    let mut tests = String::from("use batch::connect;\n");
    for i in 0..8 {
        tests.push_str(&format!("#[test] fn outcome_{i}() {{ connect(); }}\n"));
    }
    repo.write("tests/check.rs", &tests);

    // Explicit `--target` ignores stdin unless `--stdin` is passed; preserves order and scoped statuses.
    let args = [
        "scan",
        "--anchors",
        "--json",
        "--target",
        "src/lib.rs#hidden",
        "--target",
        "run",
    ];
    let stdin = "\n Job::start \nsrc/alt.rs#hidden\n../bad.rs#run\nnotes.txt\nsrc/lib.rs#inline_ok\nmissing\n";
    let no_stdin: Value = serde_json::from_str(&piped(repo.root(), &args, stdin)).unwrap();
    assert_eq!(no_stdin["targets"].as_array().unwrap().len(), 2);

    let batch: Value = serde_json::from_str(&piped(
        repo.root(),
        &[&args[..], &["--stdin"]].concat(),
        stdin,
    ))
    .unwrap();
    let targets = batch["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 8);
    assert_eq!(targets[0]["status"], "resolved");
    assert_eq!(targets[0]["declarations"][0]["visibility"], "internal");
    assert_eq!(targets[1]["status"], "ambiguous");
    assert_eq!(targets[2]["status"], "resolved");
    assert_eq!(targets[3]["status"], "not_found");
    assert_eq!(targets[4]["status"], "invalid_target");
    assert_eq!(targets[5]["file_recipe"], "impl.file(\"notes.txt\")");
    assert_eq!(
        targets[6]["declarations"][0]["recipe"],
        "impl.symbol(\"inline_ok\")"
    );
    assert_eq!(targets[7]["status"], "not_found");

    // `#private` targets preserve hashes and rebase only the file path.
    let priv_batch = anchors_json(
        &repo,
        &[
            "--target",
            "#dispatch",
            "--target",
            "src/hono.ts#Hono::#dispatch",
            "--target",
            "Hono.#dispatch",
        ],
    );
    for row in priv_batch["targets"].as_array().unwrap() {
        assert_eq!(row["status"], "resolved");
        assert_eq!(row["declarations"][0]["qualified"], "Hono::#dispatch");
    }

    // Single-cursor pagination traverses declarations then verifiers; `--limit 0` returns all.
    let mut seen = BTreeSet::new();
    let mut offset = 0;
    loop {
        let page = anchors_json(
            &repo,
            &[
                "--target",
                "src/lib.rs#connect",
                "--limit",
                "4",
                "--offset",
                &offset.to_string(),
            ],
        );
        let t = &page["targets"][0];
        let count =
            t["declarations"].as_array().unwrap().len() + t["verifiers"].as_array().unwrap().len();
        assert!((1..=4).contains(&count));
        for v in t["verifiers"].as_array().unwrap() {
            assert!(seen.insert(v["qualified"].as_str().unwrap().to_owned()));
        }
        offset += count;
        if page["next_command"].is_null() {
            break;
        }
    }
    assert_eq!(seen.len(), 9);

    let unlimited = anchors_json(&repo, &["--target", "src/lib.rs#connect", "--limit", "0"]);
    assert_eq!(
        unlimited["targets"][0]["verifiers"]
            .as_array()
            .unwrap()
            .len(),
        9
    );
    assert!(unlimited["next_command"].is_null());

    // `--compact` emits paste-ready recipes with cursor continuation and rejects `--json`.
    let compact = piped(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--limit",
            "1",
            "--compact",
        ],
        "",
    );
    assert!(compact.lines().any(|l| l.starts_with("impl.symbol(")));
    assert!(compact.contains("--offset 1") && compact.contains("--compact"));
    let conflict = run(
        repo.root(),
        &["scan", "--anchors", "--compact", "--json"],
        false,
    );
    assert_eq!(conflict.status.code(), Some(2));
}

#[test]
fn anchors_history_fallback_sibling_evidence_and_warm_daemon_invalidation() {
    let mut repo = TestRepo::new();
    for i in 0..6 {
        repo.write(
            "src/store.ts",
            &format!("export function open() {{ return {i} }}\n"),
        )
        .write("tests/history.tcl", &format!("test store_{i} {{}}\n"));
        repo.commit(&format!("rev {i}"));
    }
    // Without AST or sibling tests, narrow lookup falls back to git co-change.
    let fallback = anchors_json(&repo, &["--path", "src/store.ts", "--exact", "open"]);
    assert_eq!(
        fallback["test_candidates"]["verifiers"][0]["link_kind"],
        "cochange"
    );

    // Sibling test suppresses history fallback; adding direct import keeps both (direct first).
    repo.write("src/store.test.ts", "test('sibling', () => {});\n");
    let sibling = anchors_json(&repo, &["--target", "open"]);
    assert_eq!(
        sibling["targets"][0]["verifiers"][0]["link_kind"],
        "sibling"
    );
    repo.write(
        "tests/integration.test.ts",
        "import {open} from '../src/store';\ntest('direct', () => open());\n",
    );
    let both = anchors_json(&repo, &["--exact", "open"]);
    let rows = both["test_candidates"]["verifiers"].as_array().unwrap();
    assert_eq!(rows[0]["link_kind"], "direct_import");
    assert_eq!(rows[1]["link_kind"], "sibling");

    // Warm UDS daemon parity and reverse-test cache invalidation when an import moves.
    let rust = rust_repo("warm");
    rust.with_kcl_mod("warm", &[])
        .write("src/lib.rs", "pub mod one;\npub mod two;\n")
        .write("src/one.rs", "pub fn api() {}\n")
        .write("src/two.rs", "pub fn api() {}\n")
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "api") { title = "API", statement = "API." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("api")) { code = [impl.symbol("api", "src/one.rs")] }
"#,
            ),
        );
    let parity = assert_daemon_parity(
        rust.root(),
        &["scan", "--anchors", "--path", "src/one.rs", "--json"],
    );
    assert_eq!(
        parity["declarations"]["items"][0]["bound_by"][0]["entity"]["id"],
        "core::api"
    );

    #[cfg(unix)]
    {
        let _guard = crate::DaemonGuard(rust.root());
        for imported in ["one", "two"] {
            rust.write(
                "tests/check.rs",
                &format!("use warm::{imported}::api;\n#[test] fn works() {{ api(); }}\n"),
            );
            for module in ["one", "two"] {
                let path = format!("src/{module}.rs");
                let args = [
                    "scan",
                    "--anchors",
                    "--path",
                    &path,
                    "--exact",
                    "api",
                    "--json",
                ];
                let local = run_json(rust.root(), &args, false);
                let warm = run_json_required_daemon(rust.root(), &args);
                assert_eq!(warm, local);
                assert_eq!(
                    local["test_candidates"]["verifiers_total"],
                    u64::from(module == imported)
                );
            }
        }
    }
    let _ = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(rust.root())
        .args(["serve", "--stop"])
        .output();
}
