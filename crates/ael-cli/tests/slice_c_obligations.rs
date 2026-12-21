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

fn run_daemon_required(cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    cmd.env_remove("AEL_NO_DAEMON");
    cmd.env("AEL_REQUIRE_DAEMON", "1");
    cmd.current_dir(cwd).args(args).output().unwrap()
}

fn parse_json_output(out: Output, args: &[&str]) -> Value {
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

#[test]
fn obligations_requirement_indirect_tracks_realizer_provenance() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"indirect\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn first() -> bool { true }
pub fn second() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_first_ok() {
        assert!(super::first());
    }
}
"#,
    );
    repo.with_kcl_mod("indirect", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core behavior."
}
ael.Requirement("req_indirect") {
    title = "Indirect requirement"
    statement = "Behavior is realized across multiple operations."
}
ael.Operation(ref.component("core"), "first") {
    title = "First"
    statement = "First operation."
    satisfies = [ref.requirement("req_indirect")]
}
ael.Operation(ref.component("core"), "second") {
    title = "Second"
    statement = "Second operation."
    satisfies = [ref.requirement("req_indirect")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("first")) {
    code = [impl.symbol("first", "src/lib.rs")]
    verifiers = [impl.symbol("test_first_ok")]
}
impl.Bind(ref.component("core").operation("second")) {
    code = [impl.symbol("second", "src/lib.rs")]
}
"#,
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let row = items
        .iter()
        .find(|r| r["entity"]["id"] == "req_indirect")
        .expect("req_indirect row");
    assert_eq!(row["status"], "indirect", "{row:#}");
    let note = row["status_note"].as_str().unwrap();
    assert!(
        note.contains("Evidence through 1/2 operational realizers"),
        "unexpected indirect note: {note}"
    );
    assert!(
        row.get("verifiers")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty),
        "requirement direct verifiers must stay empty: {row:#}"
    );
    assert_eq!(row["realizer_evidence"].as_array().unwrap().len(), 2);
    let first = row["realizer_evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["entity"]["id"] == "core::first")
        .expect("first realizer");
    assert_eq!(first["kind"], "operation");
    assert_eq!(first["status"], "linked");
    assert_eq!(first["verifier_count"], 1);
    assert_eq!(first["has_broken_verifier"], false);
    assert_eq!(first["is_component_only"], false);
    let second = row["realizer_evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["entity"]["id"] == "core::second")
        .expect("second realizer");
    assert_eq!(second["status"], "missing");
    assert_eq!(second["verifier_count"], 0);
    assert_eq!(row["realizer_summary"]["total_operational_realizers"], 2);
    assert_eq!(row["realizer_summary"]["covered_operational_realizers"], 1);
    assert_eq!(
        row["realizer_summary"]["unverified_operational_realizers"],
        1
    );
}

#[test]
fn obligations_component_only_requirement_stays_missing_unless_directly_verified() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"component_only\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn work() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_comp_ok() {
        assert!(super::work());
    }
}
"#,
    );
    repo.with_kcl_mod("component_only", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core component."
    satisfies = [ref.requirement("req_comp_missing"), ref.requirement("req_comp_verified")]
}
ael.Requirement("req_comp_missing") {
    title = "Component only"
    statement = "Realized only by a component glob."
}
ael.Requirement("req_comp_verified") {
    title = "Component verified"
    statement = "Component realized with a direct end-to-end verifier."
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("req_comp_verified")) {
    verifiers = [impl.symbol("test_comp_ok")]
}
"#,
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let missing = items
        .iter()
        .find(|r| r["entity"]["id"] == "req_comp_missing")
        .expect("req_comp_missing row");
    assert_eq!(missing["status"], "missing", "{missing:#}");
    assert_eq!(
        missing["status_note"],
        "realized only by component glob(s); no operation or verifier evidence"
    );
    assert_eq!(missing["realizer_summary"]["component_only_realizers"], 1);
    assert_eq!(
        missing["realizer_summary"]["total_operational_realizers"],
        0
    );
    assert_eq!(missing["realizer_evidence"][0]["is_component_only"], true);
    assert!(missing["realizer_evidence"][0]["status"].is_null());

    let verified = items
        .iter()
        .find(|r| r["entity"]["id"] == "req_comp_verified")
        .expect("req_comp_verified row");
    assert_eq!(verified["status"], "linked", "{verified:#}");
}

#[test]
fn obligations_flow_realizer_contributes_indirect_evidence() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"flow_indirect\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn step() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_flow_ok() {
        assert!(super::step());
    }
}
"#,
    );
    repo.with_kcl_mod("flow_indirect", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core behavior."
}
ael.Requirement("req_via_flow") {
    title = "Flow requirement"
    statement = "Realized through a flow."
}
ael.Operation(ref.component("core"), "step") {
    title = "Step"
    statement = "Performs a step."
}
ael.Flow("req_flow") {
    mode = "pipeline"
    title = "Flow"
    statement = "Runs the step pipeline."
    steps = [ref.component("core").operation("step")]
    satisfies = [ref.requirement("req_via_flow")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.flow("req_flow")) {
    code = [impl.symbol("step", "src/lib.rs")]
    verifiers = [impl.symbol("test_flow_ok")]
}
"#,
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let row = items
        .iter()
        .find(|r| r["entity"]["id"] == "req_via_flow")
        .expect("req_via_flow row");
    assert_eq!(row["status"], "indirect", "{row:#}");
    assert!(
        row["status_note"]
            .as_str()
            .unwrap()
            .contains("Evidence through 1/1 operational realizers"),
        "{row:#}"
    );
    let realizer = &row["realizer_evidence"][0];
    assert_eq!(realizer["kind"], "flow");
    assert_eq!(realizer["entity"]["id"], "req_flow");
    assert_eq!(realizer["status"], "linked");
    assert_eq!(realizer["verifier_count"], 1);
    assert_eq!(row["realizer_summary"]["covered_operational_realizers"], 1);
}

#[test]
fn obligations_partial_file_verifier_exposes_orthogonal_broad_only_precision() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"precision\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("src/lib.rs", "pub fn work() -> bool { true }\n");
    repo.write("tests/integration.rs", "#[test] fn whole_file_case() {}\n");
    repo.with_kcl_mod("precision", &[]).spec(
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
    statement = "Performs work."
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("work")) {
    code = [impl.symbol("work", "src/lib.rs")]
    verifiers = [impl.file("tests/integration.rs", purpose = "Covers the happy path.")]
    gaps = [impl.Gap { reason = "Concurrent readers are untested." }]
}
"#,
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let row = items
        .iter()
        .find(|r| r["entity"]["id"] == "core::work")
        .expect("core::work row");
    assert_eq!(row["status"], "partial", "{row:#}");
    assert_eq!(row["evidence_precision"], "broad_only", "{row:#}");

    let markdown = run(repo.root(), &["vet", "--section", "obligations"], false);
    assert!(
        markdown.status.success(),
        "markdown vet failed: {}",
        String::from_utf8_lossy(&markdown.stderr)
    );
    let markdown = String::from_utf8_lossy(&markdown.stdout);
    assert!(
        markdown.contains("[partial | broad_only]"),
        "partial broad_only markdown must surface both axes:\n{markdown}"
    );
}

#[test]
fn obligations_directly_verified_requirement_survives_broken_realizer_verifier() {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"broken_realizer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn work() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_req_ok() {
        assert!(super::work());
    }

    #[test]
    fn test_op_ok() {
        assert!(super::work());
    }
}
"#,
    );
    repo.with_kcl_mod("broken_realizer", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core behavior."
}
ael.Requirement("req_direct") {
    title = "Direct requirement"
    statement = "Directly verified requirement."
}
ael.Operation(ref.component("core"), "work") {
    title = "Work"
    statement = "Performs work."
    satisfies = [ref.requirement("req_direct")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("req_direct")) {
    verifiers = [impl.symbol("test_req_ok")]
}
impl.Bind(ref.component("core").operation("work")) {
    code = [impl.symbol("work", "src/lib.rs")]
    verifiers = [impl.symbol("test_op_ok")]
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

    repo.write(
        "src/lib.rs",
        r#"
pub fn work() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_req_ok() {
        assert!(super::work());
    }

    #[test]
    fn test_op_ok() {
        assert!(!super::work());
    }
}
"#,
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let row = items
        .iter()
        .find(|r| r["entity"]["id"] == "req_direct")
        .expect("req_direct row");
    assert_eq!(row["status"], "linked", "{row:#}");
    assert_eq!(
        row["realizer_summary"]["realizers_with_broken_verifiers"],
        1
    );
    let realizer = &row["realizer_evidence"][0];
    assert_eq!(realizer["entity"]["id"], "core::work");
    assert_eq!(realizer["has_broken_verifier"], true, "{realizer:#}");
    assert_eq!(realizer["status"], "broken", "{realizer:#}");

    let markdown = run(repo.root(), &["vet", "--section", "obligations"], false);
    assert!(markdown.status.success());
    let markdown = String::from_utf8_lossy(&markdown.stdout);
    assert!(
        markdown.contains("1 with broken verifiers"),
        "markdown must surface broken realizer verifier warning:\n{markdown}"
    );
}

#[test]
fn obligations_cli_status_indirect_continuation_and_daemon_parity() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"indirect_cli\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn alpha() -> bool { true }
pub fn beta() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_alpha_ok() {
        assert!(super::alpha());
    }

    #[test]
    fn test_beta_ok() {
        assert!(super::beta());
    }
}
"#,
    );
    repo.with_kcl_mod("indirect_cli", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core behavior."
}
ael.Requirement("req_alpha") {
    title = "Alpha requirement"
    statement = "Alpha is verified through its operation."
}
ael.Requirement("req_beta") {
    title = "Beta requirement"
    statement = "Beta is verified through its operation."
}
ael.Operation(ref.component("core"), "alpha") {
    title = "Alpha"
    statement = "Alpha operation."
    satisfies = [ref.requirement("req_alpha")]
}
ael.Operation(ref.component("core"), "beta") {
    title = "Beta"
    statement = "Beta operation."
    satisfies = [ref.requirement("req_beta")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("alpha")) {
    code = [impl.symbol("alpha", "src/lib.rs")]
    verifiers = [impl.symbol("test_alpha_ok")]
}
impl.Bind(ref.component("core").operation("beta")) {
    code = [impl.symbol("beta", "src/lib.rs")]
    verifiers = [impl.symbol("test_beta_ok")]
}
"#,
    );

    let first_page = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--status",
            "indirect",
            "--limit",
            "1",
            "--json",
        ],
        false,
    );
    let items = first_page["obligations"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["status"], "indirect", "{items:#?}");
    assert_eq!(first_page["obligations"]["total"], 2);
    let next = first_page["obligations"]["next_command"]
        .as_str()
        .expect("expected continuation command");
    assert!(
        next.contains("--status indirect"),
        "continuation must replay --status indirect: {next}"
    );
    let mut parts = next.split_whitespace();
    assert_eq!(parts.next(), Some("ael"));
    let mut args: Vec<&str> = parts.collect();
    let out = run(repo.root(), &args, false);
    assert!(
        out.status.success(),
        "replayed continuation failed: {next}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    args.push("--json");
    let replayed = run_json(repo.root(), &args, false);
    assert_eq!(
        replayed["obligations"]["items"].as_array().unwrap().len(),
        1
    );

    let local = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--status",
            "indirect",
            "--json",
        ],
        false,
    );
    let _warm = run_json(repo.root(), &["map", "--json"], true);
    let socket = daemon_socket(repo.root());
    #[cfg(unix)]
    let before = uds_health(&socket)["rpc_count"]
        .as_u64()
        .expect("rpc_count");
    let args = [
        "vet",
        "--section",
        "obligations",
        "--status",
        "indirect",
        "--json",
    ];
    let daemon = parse_json_output(run_daemon_required(repo.root(), &args), &args);
    #[cfg(unix)]
    {
        let after = uds_health(&socket)["rpc_count"]
            .as_u64()
            .expect("rpc_count");
        assert!(
            after > before,
            "indirect status query must dispatch over UDS RPC (before={before}, after={after})"
        );
    }
    let _ = run(repo.root(), &["serve", "--stop"], true);
    assert_eq!(local, daemon, "AEL_REQUIRE_DAEMON=1 parity mismatch");
}

#[test]
fn obligations_broken_realizer_excluded_from_coverage_counts() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"brk_cov\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn op_broken() -> bool { true }
pub fn op_missing() -> bool { true }
pub fn op_linked() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn test_linked_ok() {
        assert!(super::op_linked());
    }
}
"#,
    );
    repo.with_kcl_mod("brk_cov", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core."
}
ael.Requirement("req_broken_plus_missing") {
    title = "Broken plus missing"
    statement = "Has one broken realizer and one missing realizer."
}
ael.Requirement("req_broken_plus_linked") {
    title = "Broken plus linked"
    statement = "Has one broken realizer and one linked realizer."
}
ael.Operation(ref.component("core"), "op_broken") {
    title = "Op broken"
    statement = "Has unresolved verifier."
    satisfies = [ref.requirement("req_broken_plus_missing"), ref.requirement("req_broken_plus_linked")]
}
ael.Operation(ref.component("core"), "op_missing") {
    title = "Op missing"
    statement = "Has no verifier or gap."
    satisfies = [ref.requirement("req_broken_plus_missing")]
}
ael.Operation(ref.component("core"), "op_linked") {
    title = "Op linked"
    statement = "Has valid verifier."
    satisfies = [ref.requirement("req_broken_plus_linked")]
}

impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("op_broken")) {
    code = [impl.symbol("op_broken", "src/lib.rs")]
    verifiers = [impl.symbol("nonexistent_test")]
}
impl.Bind(ref.component("core").operation("op_missing")) {
    code = [impl.symbol("op_missing", "src/lib.rs")]
}
impl.Bind(ref.component("core").operation("op_linked")) {
    code = [impl.symbol("op_linked", "src/lib.rs")]
    verifiers = [impl.symbol("test_linked_ok")]
}
"#,
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();

    // Broken + Missing => zero usable coverage => Broken (NOT Indirect!).
    let bm = items
        .iter()
        .find(|r| r["entity"]["id"] == "req_broken_plus_missing")
        .expect("req_broken_plus_missing row");
    assert_eq!(bm["status"], "broken", "{bm:#}");
    assert_eq!(bm["realizer_summary"]["total_operational_realizers"], 2);
    assert_eq!(bm["realizer_summary"]["covered_operational_realizers"], 0);
    assert_eq!(
        bm["realizer_summary"]["unverified_operational_realizers"],
        2
    );
    assert_eq!(bm["realizer_summary"]["realizers_with_broken_verifiers"], 1);

    // Broken + Linked => 1/2 validly covered => Indirect, with broken realizer surfaced.
    let bl = items
        .iter()
        .find(|r| r["entity"]["id"] == "req_broken_plus_linked")
        .expect("req_broken_plus_linked row");
    assert_eq!(bl["status"], "indirect", "{bl:#}");
    assert_eq!(bl["realizer_summary"]["total_operational_realizers"], 2);
    assert_eq!(bl["realizer_summary"]["covered_operational_realizers"], 1);
    assert_eq!(
        bl["realizer_summary"]["unverified_operational_realizers"],
        1
    );
    assert_eq!(bl["realizer_summary"]["realizers_with_broken_verifiers"], 1);
}
