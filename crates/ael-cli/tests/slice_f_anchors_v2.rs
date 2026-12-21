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
