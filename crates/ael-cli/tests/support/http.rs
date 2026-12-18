use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

pub(super) struct ServeChildGuard {
    pub(super) child: std::process::Child,
    stop: Command,
}

impl Drop for ServeChildGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.stop.args(["serve", "--stop"]).output();
    }
}

pub(super) fn http_raw_request(addr: &str, method: &str, path: &str) -> (u16, String, String) {
    http_raw_request_with_host(addr, method, path, addr)
}

pub(super) fn http_raw_request_with_host(
    addr: &str,
    method: &str,
    path: &str,
    host: &str,
) -> (u16, String, String) {
    use std::io::Read as _;
    use std::net::TcpStream;
    use std::time::Duration;

    let mut stream = TcpStream::connect(addr).expect("connect to ael serve HTTP listener");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("set write timeout");
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .expect("write HTTP request");
    stream.flush().expect("flush HTTP request");

    let mut raw = String::new();
    stream.read_to_string(&mut raw).expect("read HTTP response");
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("malformed HTTP response for {method} {path}: {raw}"));
    let status_line = head.lines().next().expect("HTTP status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("invalid status line `{status_line}`"));
    (status, head.to_string(), body.to_string())
}

pub(super) fn spawn_http_server(
    root: &Path,
    extra_args: &[&std::ffi::OsStr],
) -> (ServeChildGuard, String) {
    spawn_http_server_with(
        || {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ael"));
            command.arg("--root").arg(root).env("AEL_NO_DAEMON", "1");
            command
        },
        extra_args,
    )
}

pub(super) fn spawn_http_server_with(
    command: impl Fn() -> Command,
    extra_args: &[&std::ffi::OsStr],
) -> (ServeChildGuard, String) {
    use std::time::{Duration, Instant};

    let mut cmd = command();
    cmd.args(["serve", "--host", "127.0.0.1", "--port", "0"])
        .args(extra_args)
        .env("AEL_NO_DAEMON", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut guard = ServeChildGuard {
        child: cmd.spawn().expect("spawn ael serve"),
        stop: command(),
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let addr = loop {
        if let Some(status) = guard.child.try_wait().expect("poll ael serve child") {
            panic!("ael serve exited prematurely with {status}");
        }
        let status_res = command()
            .args(["serve", "--status", "--json"])
            .output()
            .unwrap();
        if status_res.status.success()
            && let Ok(info) = serde_json::from_slice::<Value>(&status_res.stdout)
            && let Some(url) = info["http_url"].as_str()
        {
            break url
                .strip_prefix("http://")
                .unwrap_or_else(|| panic!("unexpected http_url: {url}"))
                .to_string();
        }
        assert!(Instant::now() < deadline, "timed out waiting for http_url");
        std::thread::sleep(Duration::from_millis(25));
    };
    (guard, addr)
}
