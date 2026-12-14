use std::process::{Command, Output};

use ael_testkit::TestRepo;
use serde_json::Value;

const SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "SHA-256 fixture component."
}

ael.Operation(ref.component("fixture"), "tick") {
    title = "Fixture", statement = "Run fixture tick."
}

impl.Bind(ref.component("fixture")) {
    owns = [impl.glob("src/**")]
}

impl.Bind(ref.component("fixture").operation("tick")) {
    code = [
        impl.file("src/lib.rs")
        impl.symbol("tick", file = "src/lib.rs")
    ]
}
"#;

fn run_ael(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(dir)
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(args)
        .output()
        .expect("spawn ael")
}

#[test]
fn sha256_repository_supports_check_lock_incremental_and_history() {
    let repo = TestRepo::non_git();
    repo.git(&["init", "--object-format=sha256", "-q"]);
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"sha256_fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .write(".gitignore", "ignored/\n")
    .write("ignored/noise.rs", "pub fn ignored() {}\n")
    .write("src/lib.rs", "pub fn tick() {}\n")
    .with_kcl_mod("sha256_fixture", &[])
    .spec("system.k", SYSTEM_K);

    let root = repo.root();
    let locked = run_ael(root, &["lock"]);
    assert!(locked.status.success(), "{locked:?}");
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "feat: sha256 fixture"]);

    // `check --strict` must open the SHA-256 repo and respect `.gitignore`.
    let clean = run_ael(root, &["check", "--strict"]);
    assert!(clean.status.success(), "{clean:?}");

    // `history --json` must round-trip 64-character SHA-256 commit hashes.
    let history_out = run_ael(
        root,
        &["history", "component.fixture", "--commits", "5", "--json"],
    );
    assert!(history_out.status.success(), "{history_out:?}");
    let history: Value = serde_json::from_slice(&history_out.stdout).unwrap();
    let hash = history["items"][0]["history"]["git"]["value"][0]["hash"]
        .as_str()
        .expect("commit hash");
    assert_eq!(hash.len(), 64, "expected SHA-256 hash, got {hash}");

    // `check --incremental` exercises `snapshot_check_base` against the SHA-256 repository.
    repo.write("loose/new.rs", "pub fn extra() {}\n");
    let incremental = run_ael(root, &["check", "--incremental", "--json"]);
    assert_eq!(incremental.status.code(), Some(1), "{incremental:?}");
    let incremental_json: Value = serde_json::from_slice(&incremental.stdout).unwrap();
    assert_eq!(
        incremental_json["diagnostics"][0]["rule"],
        "bind/unowned-file"
    );
    assert_eq!(
        incremental_json["diagnostics"][0]["loc"]["file"],
        "loose/new.rs"
    );
}
