use ael_testkit::TestRepo;
use serde_json::Value;

use crate::{assert_daemon_parity, piped, run, run_json, rust_repo, spec_kcl};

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

    let file = anchors_json(&repo, &["--path", "src/mods/m25.rs"]);
    assert_eq!(file["total"], 1);
    assert_eq!(file["declarations"]["items"][0]["qualified"], "z25_needle");
    let inline = anchors_json(&repo, &["--exact", "z25_needle_works"]);
    let runnable = &inline["declarations"]["items"][0];
    assert_eq!(runnable["is_test_entry"], true);
    assert_eq!(runnable["recipe"], "impl.symbol(\"z25_needle_works\")");
    let suite = anchors_json(&repo, &["--path", "tests/macro_only.rs"]);
    assert_eq!(suite["macro_suites"][0]["file"], "tests/macro_only.rs");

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

    let report = anchors_json(&ts, &["--path", "src/client.ts"]);
    let names: Vec<&str> = report["declarations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(
        names[..2].contains(&"request") && names[..2].contains(&"fetch"),
        "{report:#}"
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
fn anchors_batch_targets_stdin_private_names_and_compact_output() {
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

    repo.with_kcl_mod("batch", &[]).spec(
        "system.k",
        &spec_kcl(
            r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "connect") { title = "Connect", statement = "Connect." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("connect")) { code = [impl.symbol("connect")] }
"#,
        ),
    );
    let batch = assert_daemon_parity(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--json",
            "--target",
            "src/lib.rs#connect",
        ],
    );
    assert_eq!(batch["total"], 1);
    assert_eq!(
        batch["targets"][0]["declarations"][0]["bound_by"][0]["entity"]["id"],
        "core::connect"
    );
    let recipes = piped(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--compact",
            "--target",
            "src/lib.rs#connect",
            "--target",
            "tests/check.rs#outcome_7",
        ],
        "",
    );
    let bindings: Vec<_> = recipes.lines().filter(|l| l.starts_with("impl.")).collect();
    assert_eq!(
        bindings,
        [r#"impl.symbol("connect")"#, r#"impl.symbol("outcome_7")"#]
    );
    let compact = piped(
        repo.root(),
        &["scan", "--anchors", "--path", "src/lib.rs", "--compact"],
        "",
    );
    assert!(compact.lines().any(|l| l.starts_with("impl.symbol(")));
    let conflict = run(
        repo.root(),
        &["scan", "--anchors", "--compact", "--json"],
        false,
    );
    assert_eq!(conflict.status.code(), Some(2));
}
