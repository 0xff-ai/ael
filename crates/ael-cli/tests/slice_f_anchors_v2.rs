use std::collections::BTreeSet;
use std::process::Command;

use ael_testkit::TestRepo;
use serde_json::Value;

fn scan(repo: &TestRepo, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .args(["scan", "--anchors", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn fixture() -> TestRepo {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo
}

#[test]
fn one_cursor_reaches_every_verifier_after_declarations_run_out() {
    let repo = fixture();
    let mut source = String::new();
    for i in 0..5 {
        source.push_str(&format!("pub fn api_{i}() {{}}\n"));
    }
    repo.write("src/lib.rs", &source);
    let mut tests = String::from("use demo::api_0;\n");
    for i in 0..100 {
        tests.push_str(&format!("#[test] fn outcome_{i}() {{ api_0(); }}\n"));
    }
    repo.write("tests/check.rs", &tests);

    let mut seen = BTreeSet::new();
    let mut offset = 0;
    loop {
        let page = scan(
            &repo,
            &["--path", "src/lib.rs", "--offset", &offset.to_string()],
        );
        assert_eq!(page["declarations"]["total"], 5);
        assert_eq!(page["test_candidates"]["verifiers_total"], 100);
        let rows = page["test_candidates"]["verifiers"].as_array().unwrap();
        let count = page["declarations"]["items"].as_array().unwrap().len() + rows.len();
        assert!((1..=15).contains(&count));
        for row in rows {
            assert_eq!(row["link_kind"], "direct_import");
            assert!(seen.insert(row["recipe"].as_str().unwrap().to_owned()));
        }
        offset += count;
        if page["next_command"].is_null() {
            break;
        }
        assert!(
            page["next_command"]
                .as_str()
                .unwrap()
                .contains(&format!("--offset {offset} "))
        );
    }
    assert_eq!(seen.len(), 100);
    assert_eq!(offset, 105);
}

#[test]
fn exact_lookup_includes_restricted_names_and_browsing_prefers_exact_hits() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn recall() {}\npub struct Client;\nimpl Client { pub fn call(&self) {} }\npub fn call() {}\npub(crate) fn hidden() {}\nfn private() {}\n");
    let page = scan(&repo, &["--match", "call"]);
    let rows = page["declarations"]["items"].as_array().unwrap();
    assert_eq!(rows[0]["qualified"], "call");
    assert_eq!(rows[1]["qualified"], "Client::call");
    assert_eq!(rows[2]["qualified"], "recall");
    for (name, visibility) in [("hidden", "internal"), ("private", "private")] {
        let page = scan(&repo, &["--exact", name]);
        assert_eq!(page["declarations"]["total"], 1);
        assert_eq!(page["declarations"]["items"][0]["visibility"], visibility);
    }
    let page = scan(&repo, &["--exact", "Client::call"]);
    assert_eq!(page["declarations"]["total"], 1);
}

#[test]
fn scoped_miss_separates_file_qualified_alternatives_from_nearby_names() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn add_routes() {}\n");
    for i in 0..7 {
        repo.write(&format!("src/router{i}.rs"), "pub fn add_route() {}\n");
    }
    let page = scan(&repo, &["--path", "src/lib.rs", "--exact", "add_route"]);
    assert_eq!(page["declarations"]["total"], 0);
    let exact = page["recovery"]["elsewhere_exact"].as_array().unwrap();
    assert_eq!(exact.len(), 5);
    assert!(
        exact
            .iter()
            .all(|r| r["recipe"].as_str().unwrap().contains("file=\"src/router"))
    );
    assert_eq!(page["recovery"]["nearby_names"][0], "add_routes");
    repo.write("src/other.rs", "pub fn unique_name() {}\n");
    let miss = scan(&repo, &["--path", "src/lib.rs", "--match", "unique_name"]);
    assert_eq!(
        miss["recovery"]["elsewhere_exact"][0]["recipe"],
        "impl.symbol(\"unique_name\", file=\"src/other.rs\")"
    );
}

#[test]
fn matched_production_symbols_keep_bounded_unfiltered_evidence() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn connect() {}\n");
    let mut tests = String::from("use demo::connect;\n");
    for i in 0..8 {
        tests.push_str(&format!("#[test] fn outcome_{i}() {{ connect(); }}\n"));
    }
    repo.write("tests/check.rs", &tests);
    let page = scan(&repo, &["--path", "src/lib.rs", "--match", "connect"]);
    assert_eq!(page["test_candidates"]["verifiers_total"], 8);
    assert_eq!(
        page["test_candidates"]["verifiers"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert!(
        page["next_command"]
            .as_str()
            .unwrap()
            .contains("--offset 6 ")
    );
    let rest = scan(
        &repo,
        &[
            "--path",
            "src/lib.rs",
            "--match",
            "connect",
            "--offset",
            "6",
        ],
    );
    assert_eq!(
        rest["test_candidates"]["verifiers"][0]["qualified"],
        "outcome_5"
    );
    assert!(rest["next_command"].is_null());
}

#[test]
fn narrow_lookups_use_history_only_as_fallback_or_when_requested() {
    let mut repo = fixture();
    for i in 0..6 {
        repo.write(
            "src/lib.rs",
            &format!("pub fn connect() -> i32 {{ {i} }}\n"),
        );
        repo.write("tests/history.tcl", &format!("test connect_{i} {{}}\n"));
        repo.commit(&format!("revision {i}"));
    }
    let args = ["--path", "src/lib.rs", "--exact", "connect"];
    let fallback = scan(&repo, &args);
    assert_eq!(
        fallback["test_candidates"]["verifiers"][0]["link_kind"],
        "cochange"
    );
    repo.write(
        "tests/check.rs",
        "use demo::connect;\n#[test] fn works() { connect(); }\n",
    );
    let ast = scan(&repo, &args);
    assert_eq!(ast["test_candidates"]["verifiers_total"], 1);
    let explicit = scan(&repo, &[&args[..], &["--git-window", "300"]].concat());
    assert_eq!(explicit["test_candidates"]["verifiers_total"], 2);
    assert_eq!(
        explicit["test_candidates"]["verifiers"][0]["link_kind"],
        "direct_import"
    );
}

#[cfg(unix)]
#[test]
fn warm_daemon_replaces_links_when_an_import_moves() {
    let repo = fixture();
    repo.with_kcl_mod("demo", &[]);
    repo.write("src/lib.rs", "pub mod one;\npub mod two;\n");
    for module in ["one", "two"] {
        repo.write(&format!("src/{module}.rs"), "pub fn api() {}\n");
    }
    let daemon = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ael"))
            .current_dir(repo.root())
            .env_remove("AEL_NO_DAEMON")
            .env("AEL_REQUIRE_DAEMON", "1")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    for imported in ["one", "two"] {
        repo.write(
            "tests/check.rs",
            &format!("use demo::{imported}::api;\n#[test] fn works() {{ api(); }}\n"),
        );
        for module in ["one", "two"] {
            let path = format!("src/{module}.rs");
            let args = ["--path", &path, "--exact", "api"];
            let local = scan(&repo, &args);
            let output = daemon(&[&["scan", "--anchors", "--json"][..], &args].concat());
            let warm: Value = serde_json::from_slice(&output).unwrap();
            assert_eq!(warm, local);
            assert_eq!(
                local["test_candidates"]["verifiers_total"],
                u64::from(module == imported)
            );
        }
    }
    daemon(&["serve", "--stop"]);
}

fn piped(repo: &TestRepo, args: &[&str], input: &str) -> String {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .args(["scan", "--anchors"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn batch_keeps_input_order_and_scoped_errors_without_implicit_stdin() {
    let repo = fixture();
    repo.write(
        "src/lib.rs",
        "pub mod alt;\npub(crate) fn hidden() {}\npub fn run() {}\n",
    );
    repo.write(
        "src/alt.rs",
        "pub fn run() {}\npub struct Job;\nimpl Job { pub fn start(&self) {} }\n",
    );
    let args = ["--json", "--target", "src/lib.rs#hidden", "--target", "run"];
    let input =
        "\n Job::start \nsrc/alt.rs#hidden\n../bad.rs#run\nsrc/lib.rs\nsrc/lib.rs#\nmissing\n";
    let explicit: Value = serde_json::from_str(&piped(&repo, &args, input)).unwrap();
    assert_eq!(explicit["targets"].as_array().unwrap().len(), 2);
    let batch: Value =
        serde_json::from_str(&piped(&repo, &[&args[..], &["--stdin"]].concat(), input)).unwrap();
    let targets = batch["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 8);
    assert_eq!(targets[0]["status"], "resolved");
    assert_eq!(targets[0]["declarations"][0]["visibility"], "internal");
    assert_eq!(targets[1]["status"], "ambiguous");
    assert_eq!(targets[1]["declarations"].as_array().unwrap().len(), 2);
    assert_eq!(targets[2]["target"], "Job::start");
    assert_eq!(targets[2]["status"], "resolved");
    assert_eq!(targets[3]["status"], "not_found");
    assert!(targets[3]["declarations"].as_array().unwrap().is_empty());
    assert_eq!(
        targets[3]["recovery"]["elsewhere_exact"][0]["recipe"],
        "impl.symbol(\"hidden\", file=\"src/lib.rs\")"
    );
    assert_eq!(targets[4]["status"], "invalid_target");
    assert!(targets[4]["error"].is_string());
    assert_eq!(targets[5]["status"], "resolved");
    assert_eq!(targets[5]["declarations"].as_array().unwrap().len(), 2);
    assert_eq!(targets[6]["status"], "invalid_target");
    assert_eq!(targets[7]["status"], "not_found");
}

#[test]
fn batch_cursor_pages_through_linked_tests_and_replays_flags() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn connect() {}\n");
    let mut tests = String::from("use demo::connect;\n");
    for i in 0..8 {
        tests.push_str(&format!("#[test] fn outcome_{i}() {{ connect(); }}\n"));
    }
    repo.write("tests/check.rs", &tests);
    let args = ["--target", "src/lib.rs#connect", "--git-window", "0"];
    let page = scan(&repo, &args);
    let target = &page["targets"][0];
    assert_eq!(target["verifiers"].as_array().unwrap().len(), 5);
    assert_eq!(target["verifiers_remaining"], 3);
    let next = page["next_command"].as_str().unwrap();
    assert!(next.contains("--target 'src/lib.rs#connect'"));
    assert!(next.contains("--offset 6 "));
    let rest = scan(&repo, &[&args[..], &["--offset", "6"]].concat());
    assert_eq!(rest["targets"][0]["verifiers"][0]["qualified"], "outcome_5");
    assert_eq!(rest["targets"][0]["verifiers_remaining"], 0);
    assert!(rest["next_command"].is_null());
}

#[test]
fn popular_targets_do_not_starve_later_queries() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn api() {}\npub fn other() {}\n");
    let mut tests = String::from("use demo::api;\n");
    for i in 0..10 {
        tests.push_str(&format!("#[test] fn outcome_{i}() {{ api(); }}\n"));
    }
    repo.write("tests/check.rs", &tests);
    let args = [
        "--target", "api", "--target", "unknown", "--target", "other", "--limit", "7",
    ];
    let mut offset = 0;
    let mut seen = BTreeSet::new();
    loop {
        let page = scan(
            &repo,
            &[&args[..], &["--offset", &offset.to_string()]].concat(),
        );
        let targets = page["targets"].as_array().unwrap();
        if offset == 0 {
            assert_eq!(targets[1]["status"], "not_found");
            assert_eq!(targets[2]["declarations"][0]["name"], "other");
            assert_eq!(targets[0]["verifiers"].as_array().unwrap().len(), 2);
            offset += 3;
        }
        let mut count = 0;
        for result in targets {
            for verifier in result["verifiers"].as_array().unwrap() {
                assert!(seen.insert((
                    result["target"].to_string(),
                    verifier["qualified"].to_string()
                )));
                count += 1;
            }
        }
        assert!((1..=7).contains(&count));
        offset += count;
        if page["next_command"].is_null() {
            break;
        }
    }
    assert_eq!(seen.len(), 20);
}

#[test]
fn compact_markdown_spends_the_budget_on_recipes_and_keeps_the_cursor() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn first() {}\npub fn second() {}\n");
    let args = ["--path", "src/lib.rs", "--limit", "1", "--compact"];
    let output = piped(&repo, &args, "");
    assert_eq!(output.lines().next(), Some("impl.symbol(\"first\")"));
    assert!(output.contains("--offset 1") && output.contains("--compact"));
    assert!(!output.contains("second"));
    let batch = piped(&repo, &["--target", "src/lib.rs#second", "--compact"], "");
    assert!(batch.lines().any(|line| line == "impl.symbol(\"second\")"));
    assert!(!batch.contains("pub fn"));
}

#[test]
fn exact_lookup_finds_inline_test_declarations_without_duplicate_evidence() {
    let repo = fixture();
    repo.write(
        "src/lib.rs",
        "pub fn api() {}\n#[cfg(test)] mod tests { #[test] fn outcome() { super::api(); } }\n",
    );
    let exact = scan(&repo, &["--exact", "outcome"]);
    assert_eq!(exact["declarations"]["items"][0]["visibility"], "test");
    assert_eq!(exact["total"], 1);
    let matched = scan(&repo, &["--match", "outcome"]);
    assert_eq!(matched["total"], 1);
    let batch = scan(
        &repo,
        &["--target", "src/lib.rs#outcome", "--target", "outcome"],
    );
    for target in batch["targets"].as_array().unwrap() {
        assert_eq!(target["status"], "resolved");
        assert_eq!(
            target["declarations"][0]["recipe"],
            "impl.symbol(\"outcome\")"
        );
    }
}

#[test]
fn overlapping_import_and_history_keep_one_bound_verifier() {
    let mut repo = fixture();
    repo.with_kcl_mod("demo", &[]).spec(
        "system.k",
        &ael_testkit::kcl(
            r#"
ael.Component("core") { title = "Core", statement = "Runs core work." }
ael.Operation(ref.component("core"), "work") { title = "Work", statement = "Returns a number." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("work")) {
    code = [impl.symbol("work")]
    verifiers = [impl.symbol("outcome")]
}
"#,
        ),
    );
    for i in 0..6 {
        repo.write("src/lib.rs", &format!("pub fn work() -> i32 {{ {i} }}\n"));
        repo.write(
            "tests/check.rs",
            &format!("use demo::work;\n#[test] fn outcome() {{ assert_eq!(work(), {i}); }}\n"),
        );
        repo.commit(&format!("revision {i}"));
    }
    let report = scan(&repo, &["--target", "work", "--git-window", "300"]);
    let rows = report["targets"][0]["verifiers"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["link_kind"], "direct_import");
    assert_eq!(rows[0]["bound_by"][0]["id"], "core::work");
}

#[test]
fn batch_test_files_use_the_same_verification_scope_as_path_lookups() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn api() {}\n");
    repo.write(
        "tests/check.rs",
        "struct Fixture;\nfn helper() {}\n#[test] fn outcome() { helper(); }\n",
    );
    let file = "tests/check.rs";
    let path = scan(&repo, &["--path", file]);
    let batch = scan(
        &repo,
        &["--target", file, "--target", "tests/check.rs#Fixture"],
    );
    let rows = &batch["targets"][0]["declarations"];
    assert_eq!(rows, &path["declarations"]["items"]);
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(batch["targets"][1]["status"], "not_found");
}

#[test]
fn discovery_indexes_method_leaves_without_permitting_bare_method_bindings() {
    let repo = fixture();
    repo.write(
        "src/lib.rs",
        "pub struct Job;\nimpl Job { pub fn start(&self) {} }\n",
    );
    repo.write("src/other.rs", "pub fn unrelated() {}\n");
    let exact = scan(&repo, &["--exact", "start"]);
    assert_eq!(exact["declarations"]["items"][0]["qualified"], "Job::start");
    let batch = scan(
        &repo,
        &["--target", "start", "--target", "src/other.rs#start"],
    );
    assert_eq!(batch["targets"][0]["status"], "resolved");
    assert_eq!(
        batch["targets"][0]["declarations"][0]["recipe"],
        "impl.symbol(\"Job::start\", file=\"src/lib.rs\")"
    );
    assert_eq!(
        batch["targets"][1]["recovery"]["elsewhere_exact"][0]["qualified"],
        "Job::start"
    );
}

#[test]
fn exact_queries_accept_dot_and_package_aliases() {
    let repo = TestRepo::new();
    repo.write("src/jobs.ts", "export class Job { start() {} }\n");
    repo.write("jobs/store.go", "package storage\nfunc Open() {}\n");
    for (name, qualified) in [("Job.start", "Job::start"), ("storage::Open", "Open")] {
        let exact = scan(&repo, &["--exact", name]);
        assert_eq!(
            exact["declarations"]["items"][0]["qualified"], qualified,
            "{name}"
        );
        let batch = scan(&repo, &["--target", name]);
        assert_eq!(batch["targets"][0]["status"], "resolved");
    }
}

#[test]
fn scoped_exact_preserves_the_full_inventory_and_owners_even_on_misses() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn run() {}\n");
    repo.write("src/other.rs", "pub fn other() {}\n");
    repo.write("tests/check.rs", "#[test] fn check() {}\n");
    repo.with_kcl_mod("demo", &[]).spec(
        "system.k",
        &ael_testkit::kcl(
            r#"
ael.Component("core") { title = "Core", statement = "Runs core work." }
ael.Component("other") { title = "Other", statement = "Runs other work." }
impl.Bind(ref.component("core")) { code = [impl.file("src/lib.rs")] }
impl.Bind(ref.component("other")) { code = [impl.file("src/other.rs")] }
"#,
        ),
    );
    for name in ["run", "missing"] {
        let dir = scan(&repo, &["--path", "src", "--exact", name]);
        assert_eq!(dir["files_scanned"], 2);
        assert_eq!(
            dir["owners"],
            serde_json::json!(["component.core", "component.other"])
        );
        let all = scan(&repo, &["--exact", name]);
        assert_eq!(all["files_scanned"], 3);
        assert_eq!(all["owners"], dir["owners"]);
    }
}

#[test]
fn sibling_evidence_survives_direct_imports_and_suppresses_history_fallback() {
    let mut repo = TestRepo::new();
    for i in 0..6 {
        repo.write(
            "src/store.ts",
            &format!("export function open() {{ return {i} }}\n"),
        );
        repo.write("tests/history.tcl", &format!("test store_{i} {{}}\n"));
        repo.commit(&format!("revision {i}"));
    }
    repo.write("src/store.test.ts", "test('sibling', () => {});\n");
    let sibling = scan(&repo, &["--target", "open"]);
    let rows = sibling["targets"][0]["verifiers"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["link_kind"], "sibling");
    repo.write(
        "tests/integration.test.ts",
        "import {open} from '../src/store';\ntest('direct', () => open());\n",
    );
    let both = scan(&repo, &["--exact", "open"]);
    let rows = both["test_candidates"]["verifiers"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["link_kind"], "direct_import");
    assert_eq!(rows[1]["link_kind"], "sibling");
}

#[test]
fn private_targets_preserve_hashes_and_rebase_only_the_file() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[]);
    repo.write("src/hono.ts", "export class Hono { #dispatch() {} }\n");
    let absolute = format!(
        "{}#Hono::#dispatch",
        repo.root().join("src/hono.ts").display()
    );
    for (cwd, relative) in [
        (repo.root().to_path_buf(), "src/hono.ts#Hono::#dispatch"),
        (repo.root().join("src"), "hono.ts#Hono::#dispatch"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_ael"))
            .current_dir(cwd)
            .env("AEL_NO_DAEMON", "1")
            .args([
                "scan",
                "--anchors",
                "--json",
                "--target",
                "#dispatch",
                "--target",
                "Hono::#dispatch",
                "--target",
                relative,
                "--target",
                &absolute,
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        let rows = report["targets"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        for row in rows {
            assert_eq!(row["status"], "resolved", "{row}");
            assert_eq!(row["declarations"][0]["qualified"], "Hono::#dispatch");
        }
        assert_eq!(rows[0]["target"], "#dispatch");
        assert_eq!(rows[1]["target"], "Hono::#dispatch");
        assert_eq!(rows[3]["target"], "src/hono.ts#Hono::#dispatch");
    }
}

#[test]
fn file_only_targets_and_macro_suites_emit_distinct_recipes() {
    let repo = fixture();
    repo.write("notes.txt", "a document\n");
    repo.write("src/lib.rs", "pub fn api() {}\n");
    repo.write("tests/check.rs", "use demo::api;\nsuite!(api);\n");
    let page = scan(&repo, &["--target", "notes.txt", "--target", "api"]);
    let file = &page["targets"][0];
    assert_eq!(file["status"], "resolved");
    assert_eq!(file["file_recipe"], "impl.file(\"notes.txt\")");
    assert_eq!(
        page["targets"][1]["verifiers"][0]["recipe"],
        "impl.file(\"tests/check.rs\", purpose = \"<name the assertion>\")"
    );
    assert!(
        piped(&repo, &["--target", "notes.txt", "--compact"], "")
            .contains("impl.file(\"notes.txt\")")
    );
}

#[test]
fn unlimited_lookup_and_batch_return_every_verifier_and_fidelity() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn api() {}\n");
    let mut tests = String::from("use demo::api;\n");
    for i in 0..8 {
        tests.push_str(&format!("#[test] fn check_{i}() {{ api(); }}\n"));
    }
    repo.write("tests/check.rs", &tests);
    let lookup = scan(&repo, &["--exact", "api", "--limit", "0"]);
    let batch = scan(&repo, &["--target", "api", "--limit", "0"]);
    assert_eq!(
        lookup["test_candidates"]["verifiers"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert_eq!(
        batch["targets"][0]["verifiers"],
        lookup["test_candidates"]["verifiers"]
    );
    assert!(batch["next_command"].is_null() && lookup["next_command"].is_null());
    assert_eq!(batch["fidelity"], lookup["fidelity"]);
}

#[test]
fn hidden_matches_and_nearby_names_respect_browsing_visibility() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub(crate) fn hidden() {}\n");
    let args = ["--path", "src/lib.rs", "--match", "hidden"];
    let result = scan(&repo, &args);
    assert_eq!(result["hidden_internal_declarations"], 1);
    assert!(result.get("recovery").is_none());
    let text = piped(&repo, &args, "");
    assert!(text.contains("--internal") && !text.contains("no matching indexed declaration"));
    let typo = ["--path", "src/lib.rs", "--match", "hiden"];
    let near = scan(&repo, &typo);
    assert_eq!(near["recovery"]["nearby_names"], serde_json::json!([]));
    let internal = scan(&repo, &[&typo[..], &["--internal"]].concat());
    assert_eq!(internal["recovery"]["nearby_names"][0], "hidden");
}

#[test]
fn verifier_only_pages_and_empty_batches_render_their_own_context() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn api() {}\n");
    repo.write(
        "tests/check.rs",
        "use demo::api;\n#[test] fn works() { api(); }\n",
    );
    let page = ["--path", "src/lib.rs", "--offset", "1"];
    let md = piped(&repo, &page, "");
    assert!(
        md.contains("showing 0-0 of 1 declarations") && md.contains("works"),
        "{md}"
    );
    let out = scan(&repo, &page);
    assert!(
        out["test_candidates"]["verifiers"][0]
            .get("bound_by")
            .is_none()
    );
    let past = piped(&repo, &["--target", "api", "--offset", "100"], "");
    assert!(
        !past.is_empty()
            && !past.contains("owner:")
            && !past.contains("no matching indexed declaration"),
        "{past}"
    );
    let miss = piped(&repo, &["--target", "missing"], "");
    assert!(miss.contains("not_found"), "{miss}");
}

#[test]
fn compact_misses_keep_fidelity_and_commented_recovery() {
    let repo = fixture();
    repo.write("src/lib.rs", "pub fn other() {}\n");
    repo.write("src/alt.rs", "pub fn api() {}\n");
    let miss = piped(
        &repo,
        &["--path", "src/lib.rs", "--exact", "api", "--compact"],
        "",
    );
    assert!(
        miss.contains("no matching") && miss.contains("src/alt.rs"),
        "{miss}"
    );
    assert!(miss.lines().all(|l| l.starts_with('#')));
    repo.write("src/broken.rs", "pub fn broken( {\n");
    let batch = piped(&repo, &["--target", "src/lib.rs#api", "--compact"], "");
    assert!(
        batch.contains("Partial index")
            && batch.contains("not_found")
            && batch.contains("src/alt.rs"),
        "{batch}"
    );
    let invalid = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .args(["scan", "--anchors", "--compact", "--json"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
}

#[test]
fn leading_dash_values_replay_as_option_assignments() {
    let repo = fixture();
    repo.write(
        "-jobs.rs",
        "// @ael-label first-key\npub fn first() {}\n// @ael-label second-key\npub fn second() {}\n",
    );
    let page = scan(&repo, &["--path=-jobs.rs", "--limit", "1"]);
    assert!(
        page["next_command"]
            .as_str()
            .unwrap()
            .contains("--path=-jobs.rs")
    );
    let names = scan(&repo, &["--path=-jobs.rs", "--match=-key", "--limit", "1"]);
    assert!(
        names["next_command"]
            .as_str()
            .unwrap()
            .contains("--match=-key")
    );
}
