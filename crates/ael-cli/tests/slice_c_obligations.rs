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
fn obligations_ledger_classifies_all_six_statuses_precedence_and_daemon_parity() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"led\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub struct Config;

impl Config {
    pub fn reload(&self) -> bool { true }
    pub fn load_defaults(&self) -> bool { true }
    pub fn export(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    fn helper_only() -> bool { true }

    #[test]
    fn test_reload_ok() {
        assert!(super::Config.reload());
    }

    #[test]
    fn test_export_ok() {
        assert!(super::Config.export() && helper_only());
    }
}
"#,
    );
    repo.write("tests/integration.rs", "#[test] fn whole_file_case() {}\n");
    repo.with_kcl_mod("led", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("config") {
    title = "Config"
    statement = "Manages application configuration."
}

# 1. Requirement realized by `reload` + runnable test -> linked
ael.Requirement("req_linked") {
    title = "Reload config"
    statement = "Operators can reload configuration cleanly."
}

# 2. Invariant realized by `reload` + explicit gap only -> gap_declared
ael.Invariant("inv_gap_only") {
    title = "Keep active config"
    statement = "Rejected reload leaves prior configuration active."
    scope = [ref.component("config")]
}

# 3. Invariant with whole-file verifier AND explicit gap -> partial (not broad_only!)
ael.Invariant("inv_partial_overlap") {
    title = "No stale state"
    statement = "Reload never exposes half-written fields."
    scope = [ref.component("config")]
}

# 4. Constraint with no verifier and no gap -> missing
ael.Constraint("con_missing") {
    title = "Size ceiling"
    category = "resource"
    statement = "Configuration files stay under 1 MiB."
    scope = [ref.component("config")]
}

# 5. Operation with callable code + runnable test -> linked
ael.Operation(ref.component("config"), "reload") {
    title = "Reload"
    statement = "Validates and applies configuration."
    satisfies = [ref.requirement("req_linked")]
    preserves = [ref.invariant("inv_gap_only"), ref.invariant("inv_partial_overlap")]
}

# 6. Operation anchored to non-callable struct type + helper-only verifier -> broad_only
ael.Operation(ref.component("config"), "load_defaults") {
    title = "Load defaults"
    statement = "Falls back to default configuration."
}

# 7. Operation with unresolved verifier -> broken
ael.Operation(ref.component("config"), "export") {
    title = "Export"
    statement = "Exports current configuration."
}

impl.Bind(ref.component("config")) { code = [impl.glob("src/**")] }

impl.Bind(ref.requirement("req_linked")) {
    verifiers = [impl.symbol("test_reload_ok")]
}
impl.Bind(ref.invariant("inv_gap_only")) {
    gaps = [impl.Gap { reason = "No read-back assertion after rejection." }]
}
impl.Bind(ref.invariant("inv_partial_overlap")) {
    verifiers = [impl.file("tests/integration.rs", purpose = "Checks happy-path reload.")]
    gaps = [impl.Gap { reason = "Concurrent readers are untested." }]
}
impl.Bind(ref.component("config").operation("reload")) {
    code = [impl.symbol("Config::reload", "src/lib.rs")]
    verifiers = [impl.symbol("test_reload_ok")]
}
impl.Bind(ref.component("config").operation("load_defaults")) {
    code = [impl.symbol("Config", "src/lib.rs")]
    verifiers = [impl.symbol("helper_only")]
}
impl.Bind(ref.component("config").operation("export")) {
    code = [impl.symbol("Config::export", "src/lib.rs")]
    verifiers = [impl.symbol("nonexistent_test")]
}
"#,
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let status_of = |id: &str| -> String {
        items
            .iter()
            .find(|r| r["entity"]["id"] == id)
            .unwrap_or_else(|| panic!("missing entity `{id}` in {items:#?}"))["status"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    assert_eq!(status_of("req_linked"), "linked");
    assert_eq!(status_of("config::reload"), "linked");
    assert_eq!(status_of("inv_gap_only"), "gap_declared");
    assert_eq!(status_of("inv_partial_overlap"), "partial");
    assert_eq!(status_of("con_missing"), "missing");
    assert_eq!(status_of("config::load_defaults"), "broad_only");
    assert_eq!(status_of("config::export"), "broken");

    // Verify orthogonal fields on `config::load_defaults`: non_callable_type == true and verifier_kind == helper.
    let broad = items
        .iter()
        .find(|r| r["entity"]["id"] == "config::load_defaults")
        .unwrap();
    assert_eq!(broad["code_anchors"][0]["non_callable_type"], true);
    assert_eq!(broad["verifiers"][0]["verifier_kind"], "helper");

    // Verify `--status` filter works cleanly.
    let only_broken = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--status",
            "broken",
            "--json",
        ],
        false,
    );
    let broken_items = only_broken["obligations"]["items"].as_array().unwrap();
    assert_eq!(broken_items.len(), 1);
    assert_eq!(broken_items[0]["entity"]["id"], "config::export");

    // Genuine UDS daemon parity on `vet --section obligations --json`.
    let daemon = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        true,
    );
    let _ = run(repo.root(), &["serve", "--stop"], true);
    assert_eq!(report, daemon);
}
