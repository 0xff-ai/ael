mod contracts_impact_and_pin;
mod scan_anchors;
mod scan_refs_and_fidelity;
mod vet_obligations;
mod vet_surfaces_and_overview;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use ael_testkit::{TestRepo, kcl};
use serde_json::Value;

pub(crate) fn run(cwd: &Path, args: &[&str], daemon: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    if daemon {
        cmd.env_remove("AEL_NO_DAEMON");
    } else {
        cmd.env("AEL_NO_DAEMON", "1");
    }
    cmd.current_dir(cwd)
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .output()
        .unwrap()
}

pub(crate) fn run_json(cwd: &Path, args: &[&str], daemon: bool) -> Value {
    parse_json(run(cwd, args, daemon), args)
}

pub(crate) fn run_text(cwd: &Path, args: &[&str]) -> String {
    let out = run(cwd, args, false);
    assert!(
        out.status.success(),
        "command {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8 stdout")
}

pub(crate) fn run_json_required_daemon(cwd: &Path, args: &[&str]) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    cmd.env_remove("AEL_NO_DAEMON")
        .env("AEL_REQUIRE_DAEMON", "1")
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .current_dir(cwd)
        .args(args);
    parse_json(cmd.output().unwrap(), args)
}

pub(crate) fn parse_json(out: Output, args: &[&str]) -> Value {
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

pub(crate) fn piped(cwd: &Path, args: &[&str], input: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(cwd)
        .env("AEL_NO_DAEMON", "1")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "piped {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

pub(crate) fn replay_json(cwd: &Path, next_command: &str) -> Value {
    let mut parts = next_command.split_whitespace();
    assert_eq!(parts.next(), Some("ael"));
    let mut args: Vec<&str> = parts.collect();
    args.push("--json");
    run_json(cwd, &args, false)
}

pub(crate) struct DaemonGuard<'a>(pub(crate) &'a Path);

impl Drop for DaemonGuard<'_> {
    fn drop(&mut self) {
        let _ = run(self.0, &["serve", "--stop"], true);
    }
}

pub(crate) fn daemon_socket(cwd: &Path) -> PathBuf {
    let status = run_json(cwd, &["serve", "--status", "--json"], true);
    assert_eq!(status["running"], true, "{status}");
    let socket = PathBuf::from(status["socket"].as_str().expect("daemon socket"));
    assert!(
        socket.exists(),
        "daemon socket missing at {}",
        socket.display()
    );
    socket
}

#[cfg(unix)]
pub(crate) fn uds_health(socket: &Path) -> Value {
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

/// Assert that running `args` against a warm UDS daemon increments `rpc_count` and matches local JSON.
pub(crate) fn assert_daemon_parity(cwd: &Path, args: &[&str]) -> Value {
    let local = run_json(cwd, args, false);
    let _guard = DaemonGuard(cwd);
    let _warm = run_json(cwd, &["map", "--json"], true);
    let socket = daemon_socket(cwd);
    #[cfg(unix)]
    let before = uds_health(&socket)["rpc_count"]
        .as_u64()
        .expect("rpc_count");
    let daemon = run_json_required_daemon(cwd, args);
    #[cfg(unix)]
    {
        let after = uds_health(&socket)["rpc_count"]
            .as_u64()
            .expect("rpc_count");
        assert!(
            after > before,
            "{args:?} must dispatch over UDS RPC (before={before}, after={after})"
        );
    }
    assert_eq!(local, daemon, "daemon parity mismatch for {args:?}");
    daemon
}

pub(crate) fn rust_repo(name: &str) -> TestRepo {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
    );
    repo
}

pub(crate) fn spec_kcl(body: &str) -> String {
    kcl(body)
}
