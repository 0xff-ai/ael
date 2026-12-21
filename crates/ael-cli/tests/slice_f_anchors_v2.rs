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
            assert_eq!(row["link_kind"], "import");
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
