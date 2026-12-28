//! Lightweight local HTTP/1.1 client for the per-worktree server, with
//! `file lock`-guarded auto-start and automatic binary-mismatch replacement.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
#[cfg(unix)]
use rustix::io::Errno;
#[cfg(unix)]
use rustix::process::{Pid, test_kill_process};
use serde::Serialize;
use serde::de::DeserializeOwned;
#[cfg(unix)]
use tokio::net::UnixStream;
use tokio::time::{sleep, timeout};

use super::protocol::{ApiErrorEnvelope, DaemonInfo};

const STARTUP_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
const RPC_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(15);

/// Stable fingerprint of the running `ael` binary so rebuilt binaries replace stale servers.
pub(crate) fn current_binary_id() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let Ok(exe) = std::env::current_exe() else {
        return version.to_string();
    };
    let Ok(meta) = fs::metadata(&exe) else {
        return format!("{version}:{}", exe.display());
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0u128, |d| d.as_nanos());
    format!("{version}:{}:{}:{mtime}", exe.display(), meta.len())
}

/// Deterministic, short per-worktree runtime directory holding `ael.sock`, `daemon.json`, and
/// `daemon.lock` together outside the repository (keeping `.ael/.gen/` strictly compiler-owned and
/// well below POSIX's 104/108-byte `sun_path` limit).
pub(crate) fn runtime_dir_for(canonical_root: &Path) -> PathBuf {
    let hash = blake3::hash(canonical_root.as_os_str().as_encoded_bytes());
    let short = &hash.to_hex()[..16];
    #[cfg(unix)]
    if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
    {
        return xdg.join("ael").join(short);
    }
    #[cfg(windows)]
    return std::env::temp_dir().join("ael").join(short);
    #[cfg(unix)]
    let uid = rustix::process::getuid().as_raw();
    #[cfg(unix)]
    std::env::temp_dir().join(format!("ael-{uid}")).join(short)
}

/// Create the per-worktree runtime directory (and its parent if needed) with `0o700` permissions.
pub(crate) fn ensure_runtime_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("creating runtime dir {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o700);
        if let Some(parent) = dir.parent() {
            fs::set_permissions(parent, perms.clone()).with_context(|| {
                format!("setting permissions on runtime dir {}", parent.display())
            })?;
        }
        fs::set_permissions(dir, perms)
            .with_context(|| format!("setting permissions on runtime dir {}", dir.display()))?;
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct DaemonPaths {
    dir: PathBuf,
}

impl DaemonPaths {
    pub(crate) fn new(canonical_root: &Path) -> Self {
        Self {
            dir: runtime_dir_for(canonical_root),
        }
    }

    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn socket(&self) -> PathBuf {
        self.dir.join("ael.sock")
    }

    pub(crate) fn info(&self) -> PathBuf {
        self.dir.join("daemon.json")
    }

    fn lock(&self) -> PathBuf {
        self.dir.join("daemon.lock")
    }

    pub(crate) fn read_info(&self) -> Option<DaemonInfo> {
        let bytes = fs::read(self.info()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
}

/// Distinguishes UDS transport/connect failures (safe to fall back to local execution) from
/// structured server errors returned by the daemon (must propagate directly).
#[derive(Debug)]
pub(crate) enum ClientError {
    Transport(anyhow::Error),
    Server(anyhow::Error),
}

impl ClientError {
    pub(crate) fn into_anyhow(self) -> anyhow::Error {
        match self {
            Self::Transport(err) | Self::Server(err) => err,
        }
    }
}

/// Thin HTTP-over-UDS client connected to one worktree server socket.
#[derive(Debug, Clone)]
pub(crate) struct DaemonClient {
    socket: PathBuf,
}

impl DaemonClient {
    pub(crate) fn new(socket: PathBuf) -> Self {
        Self { socket }
    }

    pub(crate) async fn health(&self) -> Result<DaemonInfo> {
        timeout(PROBE_TIMEOUT, self.get_json("/_daemon/health"))
            .await
            .context("timed out probing ael server")?
    }

    pub(crate) async fn shutdown(&self) -> Result<()> {
        let _: serde_json::Value = self
            .post_json_with_timeout("/_daemon/shutdown", &serde_json::json!({}), PROBE_TIMEOUT)
            .await
            .map_err(ClientError::into_anyhow)?;
        Ok(())
    }

    async fn wait_until_gone(&self, paths: &DaemonPaths) -> Result<()> {
        timeout(SHUTDOWN_WAIT_TIMEOUT, async {
            while paths.read_info().is_some() || self.health().await.is_ok() {
                sleep(POLL_INTERVAL).await;
            }
        })
        .await
        .context("timed out waiting for ael server to shut down")
    }

    pub(crate) async fn get_json<R: DeserializeOwned>(&self, path: &str) -> Result<R> {
        let (status, bytes) = self.request(Method::GET, path, None).await?;
        decode_response(status, &bytes).map_err(ClientError::into_anyhow)
    }

    pub(crate) async fn post_json_rpc<B: Serialize, R: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> std::result::Result<R, ClientError> {
        self.post_json_with_timeout(path, body, RPC_TIMEOUT).await
    }

    async fn post_json_with_timeout<B: Serialize, R: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
        request_timeout: Duration,
    ) -> std::result::Result<R, ClientError> {
        let payload = serde_json::to_vec(body)
            .map_err(|err| ClientError::Transport(anyhow::Error::from(err)))?;
        let (status, bytes) = timeout(
            request_timeout,
            self.request(Method::POST, path, Some(payload)),
        )
        .await
        .with_context(|| format!("timed out calling ael server at {path}"))
        .map_err(ClientError::Transport)?
        .map_err(ClientError::Transport)?;
        decode_response(status, &bytes)
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<(StatusCode, Bytes)> {
        #[cfg(unix)]
        let connection = UnixStream::connect(&self.socket).await;
        #[cfg(windows)]
        let connection = super::pipe::connect(&self.socket).await;
        let stream = connection
            .with_context(|| format!("connecting to server socket {}", self.socket.display()))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .context("HTTP handshake over server socket")?;
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "localhost");
        let full_body = if let Some(bytes) = body {
            builder = builder.header("content-type", "application/json");
            Full::new(Bytes::from(bytes))
        } else {
            Full::new(Bytes::new())
        };
        let req = builder.body(full_body)?;
        let response = async move {
            let resp = sender.send_request(req).await?;
            let status = resp.status();
            let collected = resp.into_body().collect().await?.to_bytes();
            Ok((status, collected))
        };
        tokio::pin!(response);
        // Drive the connection in this future so a deadline also closes the socket.
        tokio::select! {
            result = &mut response => result,
            _ = conn => response.await,
        }
    }
}

fn decode_response<R: DeserializeOwned>(
    status: StatusCode,
    bytes: &[u8],
) -> std::result::Result<R, ClientError> {
    if status.is_success() {
        return serde_json::from_slice(bytes)
            .context("decoding server JSON response")
            .map_err(ClientError::Transport);
    }
    if let Ok(env) = serde_json::from_slice::<ApiErrorEnvelope>(bytes) {
        return Err(ClientError::Server(anyhow::Error::new(env.error)));
    }
    let text = String::from_utf8_lossy(bytes);
    Err(ClientError::Server(anyhow::anyhow!(
        "server returned HTTP {}: {}",
        status.as_u16(),
        text.trim()
    )))
}

/// Acquire a responsive server matching the current `ael` binary within the startup deadline.
///
/// The startup lock serializes automatic spawns and replacement of UDS-only servers.
pub(crate) async fn ensure_daemon(canonical_root: &Path) -> Result<DaemonClient> {
    timeout(STARTUP_WAIT_TIMEOUT, acquire_daemon(canonical_root))
        .await
        .with_context(|| {
            format!(
                "timed out waiting for ael server for {}",
                canonical_root.display()
            )
        })?
}

async fn acquire_daemon(canonical_root: &Path) -> Result<DaemonClient> {
    let paths = DaemonPaths::new(canonical_root);
    let want_id = current_binary_id();
    if let Some(client) = probe_matching_daemon(&paths, &want_id).await {
        return Ok(client);
    }

    ensure_runtime_dir(paths.dir())?;
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(paths.lock())
        .context("opening server lock file")?;
    timeout(LOCK_WAIT_TIMEOUT, lock_startup(&lock_file))
        .await
        .context("timed out acquiring server startup lock")??;

    if let Some(stale) = paths.read_info() {
        let stale_client = DaemonClient::new(stale.socket.clone());
        let health = stale_client.health().await;
        if health.as_ref().is_ok_and(|info| info.binary_id == want_id) {
            return Ok(stale_client);
        }
        if health.is_ok() || is_pid_alive(stale.pid) {
            if stale.http_url.is_some() || health.as_ref().is_ok_and(|info| info.http_url.is_some())
            {
                bail!(
                    "active HTTP Workbench server uses a different binary; falling back to local execution"
                );
            }
            if health.is_err() {
                bail!("existing ael server (pid {}) is unresponsive", stale.pid);
            }
            stale_client.shutdown().await?;
            stale_client.wait_until_gone(&paths).await?;
        } else {
            let _ = fs::remove_file(&stale.socket);
            let _ = fs::remove_file(paths.info());
        }
    }

    let socket = paths.socket();
    let _ = fs::remove_file(&socket);

    let exe = std::env::current_exe().context("locating current ael executable")?;
    let mut cmd = Command::new(exe);
    cmd.arg("--root")
        .arg(canonical_root)
        .arg("serve")
        .arg("--uds-only")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Put auto-started background servers in their own process group so terminal signals
    // (Ctrl-C / SIGHUP) in the invoking shell do not abruptly kill the warm server.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut cmd,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    clear_std_handle_inheritance();
    cmd.spawn().context("spawning background ael server")?;

    let client = DaemonClient::new(socket);
    loop {
        if let Ok(health) = client.health().await
            && health.binary_id == want_id
        {
            return Ok(client);
        }
        sleep(POLL_INTERVAL).await;
    }
}

/// Keep child processes from inheriting this process's standard handles.
///
/// `CreateProcessW` passes every inheritable handle to the child, even one whose own stdio is null.
/// A background server would hold the caller's stdout pipe open, and a caller that reads to end of
/// file would block until the server exits. Failures are ignored: a missing or console handle has
/// nothing to leak.
#[cfg(windows)]
fn clear_std_handle_inheritance() {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        // SAFETY: the call only changes a flag on a handle this process owns, and it reports an
        // invalid handle as an error.
        unsafe {
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
        }
    }
}

async fn lock_startup(file: &File) -> Result<()> {
    loop {
        match file.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => sleep(POLL_INTERVAL).await,
            result => return result.context("acquiring server startup lock"),
        }
    }
}

#[cfg(windows)]
fn is_pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: the process handle is used only while owned and closed exactly once.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return GetLastError() != ERROR_INVALID_PARAMETER;
        }
        let alive = WaitForSingleObject(handle, 0) != 0;
        CloseHandle(handle);
        alive
    }
}

#[cfg(unix)]
fn is_pid_alive(pid: u32) -> bool {
    let pid = i32::try_from(pid).ok().and_then(Pid::from_raw);
    // Unknown or inaccessible PIDs cannot establish that the server is gone.
    pid.is_none_or(|pid| test_kill_process(pid) != Err(Errno::SRCH))
}

/// Best-effort shutdown. Without metadata, only remove a socket that answered.
pub(crate) async fn stop_existing_daemon(paths: &DaemonPaths) -> bool {
    let info = paths.read_info();
    let socket = info
        .as_ref()
        .map_or_else(|| paths.socket(), |info| info.socket.clone());
    let client = DaemonClient::new(socket);
    let stopped = client.shutdown().await.is_ok();
    if stopped {
        let _ = client.wait_until_gone(paths).await;
    }
    if stopped || info.is_some() {
        let _ = fs::remove_file(&client.socket);
    }
    if info.is_some() {
        let _ = fs::remove_file(paths.info());
    }
    stopped
}

async fn probe_matching_daemon(paths: &DaemonPaths, want_id: &str) -> Option<DaemonClient> {
    let info = paths.read_info()?;
    if info.binary_id != want_id {
        return None;
    }
    let client = DaemonClient::new(info.socket);
    let health = client.health().await.ok()?;
    (health.binary_id == want_id).then_some(client)
}
