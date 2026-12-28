use ael_testkit::{TestRepo, ael};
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
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("fixture").operation("tick")) {
    code = [
        impl.file("src/lib.rs")
        impl.symbol("tick", file = "src/lib.rs")
    ]
}
"#;

#[test]
fn sha256_repository_supports_check_pin_incremental_and_history() {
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
    ael!(root, "pin").ok();
    repo.git(&["add", "."]);
    repo.git(&["commit", "-qm", "feat: sha256 fixture"]);

    // `check --strict` must open the SHA-256 repo and respect `.gitignore`.
    ael!(root, "check", "--strict").ok();

    // `history --json` must round-trip 64-character SHA-256 commit hashes.
    let history: Value = ael!(root, "history", "component.fixture")
        .args(["--commits", "5", "--json"])
        .ok()
        .json();
    let hash = history["items"][0]["history"]["git"]["value"][0]["hash"]
        .as_str()
        .expect("commit hash");
    assert_eq!(hash.len(), 64, "expected SHA-256 hash, got {hash}");

    // `check --incremental` exercises `snapshot_check_base` against the SHA-256 repository.
    repo.write("loose/new.rs", "pub fn extra() {}\n");
    let incremental: Value = ael!(root, "check", "--incremental", "--json")
        .exits(1)
        .json();
    assert_eq!(incremental["diagnostics"][0]["rule"], "bind/unbound-file");
    assert_eq!(incremental["diagnostics"][0]["loc"]["file"], "loose/new.rs");
}
