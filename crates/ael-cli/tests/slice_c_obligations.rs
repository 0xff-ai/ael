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
    serde_json::from_slice(&out.stdout).unwrap_or_else(|err| {
        panic!(
            "invalid JSON stdout for {args:?}: {err}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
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

    let broken = items
        .iter()
        .find(|r| r["entity"]["id"] == "config::export")
        .unwrap();
    assert_eq!(
        broken["verifiers"][0]["verifier_kind"], "unknown",
        "unresolved symbol verifiers must not claim TestEntry: {broken:#?}"
    );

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
    let _warm = run_json(repo.root(), &["map", "--json"], true);
    let socket = daemon_socket(repo.root());
    #[cfg(unix)]
    let before = uds_health(&socket)["rpc_count"]
        .as_u64()
        .expect("rpc_count");
    let daemon = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        true,
    );
    #[cfg(unix)]
    {
        let after = uds_health(&socket)["rpc_count"]
            .as_u64()
            .expect("rpc_count");
        assert!(
            after > before,
            "obligations CLI call must dispatch over UDS RPC (before={before}, after={after})"
        );
    }
    let _ = run(repo.root(), &["serve", "--stop"], true);
    assert_eq!(report, daemon);
}

#[test]
fn obligations_short_name_pins_drift_and_relocated_verifier_breaks() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"pinned\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn reload() -> bool { true }
pub fn export() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_reload_ok() {
        assert!(super::reload());
    }
}
"#,
    );
    repo.write(
        "tests/relocated_a.rs",
        "#[test]\nfn test_relocated_ok() {\n    assert_eq!(2 + 2, 4);\n}\n",
    );
    repo.with_kcl_mod("pinned", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("config") {
    title = "Config"
    statement = "Manages configuration."
}
ael.Operation(ref.component("config"), "reload") {
    title = "Reload"
    statement = "Reloads configuration."
}
ael.Operation(ref.component("config"), "export") {
    title = "Export"
    statement = "Exports configuration."
}
impl.Bind(ref.component("config")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("config").operation("reload")) {
    code = [impl.symbol("reload")]
    verifiers = [impl.symbol("test_reload_ok")]
}
impl.Bind(ref.component("config").operation("export")) {
    code = [impl.symbol("export")]
    verifiers = [impl.symbol("test_relocated_ok")]
}
"#,
    );

    let pin = run(repo.root(), &["pin"], false);
    assert!(
        pin.status.success(),
        "ael pin failed: {}\n{}",
        String::from_utf8_lossy(&pin.stdout),
        String::from_utf8_lossy(&pin.stderr)
    );
    let linked = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let linked_items = linked["obligations"]["items"].as_array().unwrap();
    let reload = linked_items
        .iter()
        .find(|row| row["entity"]["id"] == "config::reload")
        .unwrap();
    assert_eq!(reload["status"], "linked", "{reload:#}");
    assert_eq!(reload["verifiers"][0]["pin_state"], "match", "{reload:#}");
    assert_eq!(
        reload["code_anchors"][0]["pin_state"], "match",
        "{reload:#}"
    );

    // Mutate both the short-name code signature and verifier body.
    repo.write(
        "src/lib.rs",
        r#"
pub fn reload(strict: bool) -> bool { true }
pub fn export() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_reload_ok() {
        assert!(!super::reload());
    }
}
"#,
    );
    // Relocate the verifier symbol to another file.
    repo.remove("tests/relocated_a.rs");
    repo.write(
        "tests/relocated_b.rs",
        "#[test]\nfn test_relocated_ok() {\n    assert_eq!(2 + 2, 4);\n}\n",
    );

    let drifted = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = drifted["obligations"]["items"].as_array().unwrap();
    let reload = items
        .iter()
        .find(|row| row["entity"]["id"] == "config::reload")
        .unwrap();
    assert_eq!(reload["status"], "broken", "{reload:#}");
    assert_eq!(
        reload["code_anchors"][0]["pin_state"], "drifted",
        "{reload:#}"
    );
    assert_eq!(reload["verifiers"][0]["pin_state"], "drifted", "{reload:#}");
    let export = items
        .iter()
        .find(|row| row["entity"]["id"] == "config::export")
        .unwrap();
    assert_eq!(export["status"], "broken", "{export:#}");
    assert_eq!(
        export["verifiers"][0]["pin_state"], "drifted",
        "relocated verifier must compare via canonical relocation, not Unpinned: {export:#}"
    );
}

#[test]
fn obligations_multiple_labels_resolve_linked_and_drift() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"labels\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/a.rs",
        "// @ael-label critical\npub fn work() -> i32 { 1 }\n",
    );
    repo.write(
        "src/b.rs",
        "// @ael-label critical\npub fn mirror() -> i32 { 2 }\n",
    );
    repo.write("src/lib.rs", "pub mod a;\npub mod b;\n");
    repo.with_kcl_mod("labels", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core behavior."
}
ael.Operation(ref.component("core"), "work") {
    title = "Work"
    statement = "Performs core work."
    preserves = [ref.invariant("safe")]
}
ael.Invariant("safe") {
    title = "Safe"
    statement = "Critical work remains safe."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("work")) {
    code = [impl.symbol("work", "src/a.rs")]
}
impl.Bind(ref.invariant("safe")) {
    verifiers = [impl.label("critical")]
}
"#,
    );
    let pin = run(repo.root(), &["pin"], false);
    assert!(
        pin.status.success(),
        "ael pin failed: {}\n{}",
        String::from_utf8_lossy(&pin.stdout),
        String::from_utf8_lossy(&pin.stderr)
    );
    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let safe = items
        .iter()
        .find(|row| row["entity"]["id"] == "safe")
        .unwrap();
    assert_eq!(safe["status"], "linked", "{safe:#}");
    assert_eq!(safe["verifiers"][0]["verifier_kind"], "label", "{safe:#}");
    assert_eq!(safe["verifiers"][0]["resolved"], true, "{safe:#}");
    assert_eq!(safe["verifiers"][0]["pin_state"], "match", "{safe:#}");

    repo.write(
        "src/b.rs",
        "// @ael-label critical\npub fn mirror() -> i32 { 3 }\n",
    );
    let drifted = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = drifted["obligations"]["items"].as_array().unwrap();
    let safe = items
        .iter()
        .find(|row| row["entity"]["id"] == "safe")
        .unwrap();
    assert_eq!(safe["status"], "broken", "{safe:#}");
    assert_eq!(safe["verifiers"][0]["pin_state"], "drifted", "{safe:#}");
}

#[test]
fn obligations_exclude_measure_and_replay_status_continuations() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"filters\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub struct Config;

impl Config {
    pub fn first(&self) -> bool { true }
    pub fn second(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    fn helper() -> bool { true }
}
"#,
    );
    repo.with_kcl_mod("filters", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("config") {
    title = "Config"
    statement = "Manages configuration."
}
ael.Operation(ref.component("config"), "first") {
    title = "First"
    statement = "First behavior."
    preserves = [ref.invariant("gap_one")]
}
ael.Operation(ref.component("config"), "second") {
    title = "Second"
    statement = "Second behavior."
    preserves = [ref.invariant("gap_two")]
}
ael.Invariant("gap_one") {
    title = "Gap one"
    statement = "First guarantee."
    scope = [ref.component("config")]
}
ael.Invariant("gap_two") {
    title = "Gap two"
    statement = "Second guarantee."
    scope = [ref.component("config")]
}
ael.Measure("latency") {
    title = "Latency"
    statement = "Operation latency."
    scope = [ref.component("config")]
    unit = "ms"
}
impl.Bind(ref.component("config")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("config").operation("first")) {
    code = [impl.symbol("Config", "src/lib.rs")]
    verifiers = [impl.symbol("helper")]
}
impl.Bind(ref.component("config").operation("second")) {
    code = [impl.symbol("Config", "src/lib.rs")]
    verifiers = [impl.symbol("helper")]
}
impl.Bind(ref.invariant("gap_one")) {
    gaps = [impl.Gap { reason = "Gap one." }]
}
impl.Bind(ref.invariant("gap_two")) {
    gaps = [impl.Gap { reason = "Gap two." }]
}
"#,
    );
    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .all(|row| row["kind"] != "measure" && row["entity"]["id"] != "latency"),
        "Measure must be excluded from the obligations ledger: {items:#?}"
    );
    let status_of = |id: &str| -> String {
        items.iter().find(|row| row["entity"]["id"] == id).unwrap()["status"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(status_of("config::first"), "broad_only");
    assert_eq!(status_of("config::second"), "broad_only");
    assert_eq!(status_of("gap_one"), "gap_declared");
    assert_eq!(status_of("gap_two"), "gap_declared");

    let replay = |next: &str| -> Value {
        let mut parts = next.split_whitespace();
        assert_eq!(parts.next(), Some("ael"));
        let args: Vec<&str> = parts.collect();
        let out = run(repo.root(), &args, false);
        assert!(
            out.status.success(),
            "emitted continuation failed: {next}\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let mut json_args = args;
        json_args.push("--json");
        run_json(repo.root(), &json_args, false)
    };

    for status in ["broad-only", "gap-declared"] {
        let first_page = run_json(
            repo.root(),
            &[
                "vet",
                "--section",
                "obligations",
                "--status",
                status,
                "--limit",
                "1",
                "--json",
            ],
            false,
        );
        let next = first_page["obligations"]["next_command"]
            .as_str()
            .unwrap_or_else(|| panic!("expected continuation for {status}: {first_page:#}"));
        assert!(
            next.contains(&format!("--status {status}")),
            "continuation must use canonical kebab-case: {next}"
        );
        let replayed = replay(next);
        assert_eq!(
            replayed["obligations"]["items"].as_array().unwrap().len(),
            1
        );
        let snake = status.replace('-', "_");
        let snake_out = run_json(
            repo.root(),
            &[
                "vet",
                "--section",
                "obligations",
                "--status",
                &snake,
                "--limit",
                "1",
                "--json",
            ],
            false,
        );
        assert_eq!(
            snake_out["obligations"]["items"].as_array().unwrap().len(),
            1
        );
    }
}

#[test]
fn obligations_repeated_code_labels_resolve_linked_and_detect_pin_drift() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("code_labels", &[]);
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"code_labels\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"pub fn check_a(x: i32) -> bool {
    // @ael-label guard
    x > 0
}

pub fn check_b(y: i32) -> bool {
    // @ael-label guard
    y > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guard_works() {
        assert!(check_a(1) && check_b(1));
    }
}
"#,
    );
    repo.spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core guard logic."
}

ael.Operation(ref.component("core"), "guard") {
    title = "Guard"
    statement = "Validates positive inputs across entry points."
}

impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("core").operation("guard")) {
    code = [impl.label("guard")]
    verifiers = [impl.symbol("guard_works")]
}
"#,
    );
    repo.commit("init");

    let pin = run(repo.root(), &["pin"], false);
    assert!(
        pin.status.success(),
        "pin failed: {}",
        String::from_utf8_lossy(&pin.stderr)
    );

    let linked = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let row = linked["obligations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["entity"]["id"] == "core::guard")
        .expect("core::guard row");
    assert_eq!(
        row["status"], "linked",
        "repeated code labels must resolve as linked: {row:#}"
    );
    assert_eq!(row["code_anchors"][0]["resolved"], true);
    assert_eq!(row["code_anchors"][0]["pin_state"], "match");

    // Mutate one of the two labeled scopes -> pin drifts -> status flips to broken.
    repo.write(
        "src/lib.rs",
        r#"pub fn check_a(x: i32) -> bool {
    // @ael-label guard
    x > 0
}

pub fn check_b(y: i32) -> bool {
    // @ael-label guard
    y >= 10
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guard_works() {
        assert!(check_a(1) && check_b(10));
    }
}
"#,
    );
    let drifted = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let row = drifted["obligations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["entity"]["id"] == "core::guard")
        .expect("core::guard row");
    assert_eq!(
        row["status"], "broken",
        "mutating one repeated code label must drift pin to broken: {row:#}"
    );
    assert_eq!(row["code_anchors"][0]["pin_state"], "drifted");
}
