//! Per-worktree AEL server lifecycle: binds a local control endpoint and writes its metadata in
//! `daemons/<hash>/` below the state directory, with an optional HTTP listener for the UI and an
//! optional foreground `tailscale serve` HTTPS proxy (`--tailscale`).

#[cfg(windows)]
mod pipe;

pub(crate) mod client;
pub(crate) mod protocol;
pub(crate) mod router;

use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
#[cfg(windows)]
use pipe::ControlListener;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
#[cfg(unix)]
use tokio::net::UnixListener as ControlListener;
use tokio::process::{Child, Command as TokioCommand};
use tokio::sync::Mutex;

use self::client::{
    DaemonClient, DaemonPaths, current_binary_id, delete_unused_daemon_dirs, stop_existing_daemon,
};
pub(crate) use self::router::NamedWorkspace;
use self::router::{DaemonState, build_http_router, build_uds_router, resolve_named_workspaces};

/// Default idle shutdown timeout for background `--uds-only` servers (15 minutes).
pub(crate) const DEFAULT_IDLE_SECS: u64 = 900;

const DEFAULT_WATCHDOG_MS: u64 = 30_000;
const TAILSCALE_STARTUP_BUF_MAX: usize = 8 * 1024;

/// How the HTTP listener serves Workbench UI assets.
#[derive(Debug, Clone)]
pub(crate) enum UiMode {
    /// Serve `/api/*` only; disable static Workbench UI assets.
    ApiOnly,
    /// Serve the embedded Workbench UI bundle.
    Embedded,
    /// Serve Workbench UI assets from a directory on disk (e.g. `ui/dist`).
    Dir(PathBuf),
}

/// Network exposure mode for the HTTP listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExposeMode {
    Local,
    Tailscale,
}

/// Listener mode for `ael serve` — makes invalid flag combinations (`uds_only + tailscale`,
/// `api_only + ui_dir`) unrepresentable.
#[derive(Debug, Clone)]
pub(crate) enum ServerMode {
    UdsOnly,
    Http {
        addr: SocketAddr,
        ui: UiMode,
        expose: ExposeMode,
    },
}

/// Configuration for running a per-worktree server (`ael serve`).
#[derive(Debug, Clone)]
pub(crate) struct DaemonRunConfig {
    pub(crate) root: PathBuf,
    /// Workspaces served beside `self` (`ael serve --workspace NAME=DIR`).
    pub(crate) workspaces: Vec<NamedWorkspace>,
    /// UDS-only background mode vs HTTP Workbench/API mode.
    pub(crate) mode: ServerMode,
    /// Auto-exit after this many idle seconds (`0` disables idle shutdown).
    pub(crate) idle_secs: u64,
    /// Foreground interactive mode: stop any existing server for this worktree before binding,
    /// and handle `SIGHUP` gracefully in addition to `SIGINT`/`SIGTERM`.
    pub(crate) foreground: bool,
}

/// Run the per-worktree server until signaled, shut down via `/_daemon/shutdown`, worktree/PID
/// ownership is lost, or idle timeout expires.
///
/// # Errors
/// Returns an error if the workspace root cannot be resolved, state directory cannot be
/// prepared, Tailscale setup fails, or binding the Unix/TCP listeners fails.
pub(crate) fn run_daemon_blocking(cfg: DaemonRunConfig) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("building Tokio runtime for ael serve")?;
    rt.block_on(run_daemon(cfg))
}

/// Run a short async client operation on a current-thread Tokio runtime.
pub(crate) fn block_on<F, T>(fut: F) -> T
where
    F: std::future::Future<Output = T>,
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("building Tokio client runtime");
    rt.block_on(fut)
}

async fn run_daemon(cfg: DaemonRunConfig) -> Result<()> {
    struct BoundHttp {
        listener: TcpListener,
        local_url: String,
        advertised_url: String,
        tailscale: Option<Child>,
    }

    let canonical_root = cfg
        .root
        .canonicalize()
        .with_context(|| format!("resolving root {}", cfg.root.display()))?;
    let named_workspaces = resolve_named_workspaces(&cfg.workspaces)?;
    let mode = match cfg.mode {
        ServerMode::UdsOnly => ServerMode::UdsOnly,
        ServerMode::Http { addr, ui, expose } => {
            let ui = match ui {
                UiMode::Dir(dir) => {
                    let valid = crate::validate_existing_dir("--ui-dir", &dir)?;
                    let canonical = valid
                        .canonicalize()
                        .with_context(|| format!("resolving UI directory {}", dir.display()))?;
                    UiMode::Dir(canonical)
                }
                UiMode::ApiOnly => UiMode::ApiOnly,
                UiMode::Embedded => UiMode::Embedded,
            };
            ServerMode::Http { addr, ui, expose }
        }
    };

    let paths = DaemonPaths::new(&canonical_root)?;
    if cfg.foreground {
        let _ = stop_existing_daemon(&paths).await;
    } else {
        if let Some(existing) = paths.read_info()
            && DaemonClient::new(existing.socket).health().await.is_ok()
        {
            bail!(
                "an ael server (pid {}) is already running for {}",
                existing.pid,
                canonical_root.display()
            );
        }
        let existing_sock = paths.socket();
        if let Ok(health) = DaemonClient::new(existing_sock).health().await {
            bail!(
                "an ael server (pid {}) is already running for {}",
                health.pid,
                canonical_root.display()
            );
        }
    }

    paths.create_dir()?;

    let socket_path = paths.socket();
    if let Err(err) = fs::remove_file(&socket_path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        return Err(err)
            .with_context(|| format!("removing stale control socket {}", socket_path.display()));
    }
    let uds_listener = ControlListener::bind(&socket_path)
        .with_context(|| format!("binding control endpoint {}", socket_path.display()))?;

    let (http, ui) = match mode {
        ServerMode::UdsOnly => (None, UiMode::ApiOnly),
        ServerMode::Http { addr, ui, expose } => {
            let listener = TcpListener::bind(addr)
                .await
                .with_context(|| format!("binding HTTP listener on {addr}"))?;
            let bound = listener.local_addr()?;
            let local_url = format!("http://{bound}");
            let (tailscale, advertised_url) = match expose {
                ExposeMode::Tailscale => {
                    let (child, ts_url) = start_tailscale_serve(bound).await?;
                    (Some(child), ts_url)
                }
                ExposeMode::Local => (None, local_url.clone()),
            };
            (
                Some(BoundHttp {
                    listener,
                    local_url,
                    advertised_url,
                    tailscale,
                }),
                ui,
            )
        }
    };

    crate::configure_rayon(crate::RayonMode::Daemon);
    tokio::spawn(delete_unused_daemon_dirs(paths.clone()));

    let binary_id = current_binary_id();
    let state = Arc::new(
        DaemonState::new(
            canonical_root.clone(),
            binary_id,
            socket_path.clone(),
            http.as_ref().map(|http| http.advertised_url.clone()),
            ui,
        )
        .with_named_workspaces(named_workspaces),
    );

    let info = state.daemon_info();
    let info_path = paths.info();
    let mut pending = tempfile::NamedTempFile::new_in(paths.dir())?;
    serde_json::to_writer_pretty(&mut pending, &info)?;
    pending.persist(&info_path)?;

    if let Some(http) = &http {
        eprintln!("ael serve listening on {}", http.local_url);
        if http.tailscale.is_some() {
            eprintln!("  tailscale: {}", http.advertised_url);
        }
        eprintln!("  socket:    {}", socket_path.display());
        match state.ui_mode() {
            UiMode::Dir(dir) => eprintln!("  assets:    {}", dir.display()),
            UiMode::Embedded if router::has_embedded_ui() => {
                eprintln!("  assets:    embedded Workbench");
            }
            UiMode::ApiOnly | UiMode::Embedded => {
                eprintln!(
                    "  mode:      api-only (point Vite dev proxy at {})",
                    http.local_url
                );
            }
        }
    }

    let (tcp_listener, tailscale_child) =
        http.map_or((None, None), |h| (Some(h.listener), h.tailscale));

    // Monitor `tailscale serve` so unexpected exit triggers a clean shutdown, and normal shutdown
    // terminates it cleanly.
    let tailscale_task = tailscale_child.map(|mut child| {
        let ts_state = Arc::clone(&state);
        let shutdown = state.shutdown_signal();
        tokio::spawn(async move {
            tokio::select! {
                status = child.wait() => {
                    match status {
                        Ok(code) => eprintln!(
                            "warning: `tailscale serve` exited unexpectedly ({code}); shutting down"
                        ),
                        Err(err) => eprintln!(
                            "warning: failed waiting on `tailscale serve` ({err}); shutting down"
                        ),
                    }
                    ts_state.request_shutdown();
                }
                () = shutdown => {
                    let _ = child.start_kill();
                    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                }
            }
        })
    });

    // Unconditional watchdog: self-exit if the worktree/`.ael/` is deleted, another server
    // takes over `daemon.json`, or the idle timeout expires (when enabled).
    let watchdog_task = {
        let watchdog_state = Arc::clone(&state);
        let paths = paths.clone();
        let my_pid = std::process::id();
        let limit = cfg.idle_secs;
        let check_idle = limit > 0 && tcp_listener.is_none();
        let tick_ms = watchdog_interval_ms();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(tick_ms));
            interval.tick().await;
            loop {
                interval.tick().await;
                let worktree_alive = canonical_root.join(".ael").is_dir();
                let owns_info = paths.read_info().is_some_and(|cur| cur.pid == my_pid);
                let idle_expired = check_idle && watchdog_state.idle_secs() >= limit;
                if !worktree_alive || !owns_info || idle_expired {
                    watchdog_state.request_shutdown();
                    break;
                }
            }
        })
    };

    // Signal watcher (Ctrl-C / SIGTERM, plus SIGHUP in foreground mode).
    let signal_task = {
        let sig_state = Arc::clone(&state);
        let foreground = cfg.foreground;
        tokio::spawn(async move {
            if let Err(err) = wait_for_signal(foreground).await {
                eprintln!("warning: signal listener failed ({err}); shutting down");
            }
            sig_state.request_shutdown();
        })
    };

    let uds_app = build_uds_router(Arc::clone(&state));
    let uds_state = Arc::clone(&state);
    let uds_task = tokio::spawn(async move {
        let res = axum::serve(uds_listener, uds_app)
            .with_graceful_shutdown(uds_state.shutdown_signal())
            .await
            .context("serving control endpoint");
        if res.is_err() {
            uds_state.request_shutdown();
        }
        res
    });

    let http_result = if let Some(tcp) = tcp_listener {
        let http_app = build_http_router(Arc::clone(&state));
        let res = axum::serve(tcp, http_app)
            .with_graceful_shutdown(state.shutdown_signal())
            .await
            .context("serving HTTP UI");
        if res.is_err() {
            state.request_shutdown();
        }
        res
    } else {
        Ok(())
    };

    let uds_result = match uds_task.await {
        Ok(res) => res,
        Err(err) => Err(anyhow::Error::new(err).context("control endpoint task failed")),
    };

    state.request_shutdown();
    for (name, task) in [("watchdog", watchdog_task), ("signal", signal_task)] {
        task.abort();
        if let Err(err) = task.await
            && !err.is_cancelled()
        {
            eprintln!("warning: {name} task failed: {err}");
        }
    }
    if let Some(task) = tailscale_task
        && let Err(err) = task.await
    {
        eprintln!("warning: tailscale monitor task failed: {err}");
    }

    // Metadata removal marks the end of socket cleanup. Leave the startup lock at its
    // original inode so processes waiting for it still share the same lock.
    if paths
        .read_info()
        .is_some_and(|cur| cur.pid == std::process::id())
    {
        let _ = fs::remove_file(&socket_path);
        let _ = fs::remove_file(&info_path);
    }

    http_result.and(uds_result)
}

async fn start_tailscale_serve(bound: SocketAddr) -> Result<(Child, String)> {
    let status_out = TokioCommand::new("tailscale")
        .args(["status", "--json"])
        .output()
        .await
        .context("running `tailscale status --json` (is Tailscale installed?)")?;
    if !status_out.status.success() {
        bail!(
            "`tailscale status --json` failed: {}",
            String::from_utf8_lossy(&status_out.stderr).trim()
        );
    }
    let status: serde_json::Value =
        serde_json::from_slice(&status_out.stdout).context("parsing `tailscale status --json`")?;
    let backend = status["BackendState"].as_str().unwrap_or("");
    if backend != "Running" {
        bail!("Tailscale backend is not running (state: `{backend}`)");
    }
    let dns = status["Self"]["DNSName"]
        .as_str()
        .map(|s| s.trim_end_matches('.'))
        .filter(|s| !s.is_empty())
        .context("`tailscale status --json` did not report Self.DNSName")?;

    let port = bound.port();
    let target = format!("http://{bound}");
    let mut child = TokioCommand::new("tailscale")
        .args(["serve", &format!("--https={port}"), &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("spawning foreground `tailscale serve`")?;

    let started = Arc::new(AtomicBool::new(false));
    let startup_buf = Arc::new(Mutex::new(String::new()));
    let stderr_task = child.stderr.take().map(|stderr| {
        let started_flag = Arc::clone(&started);
        let buf = Arc::clone(&startup_buf);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if started_flag.load(Ordering::Acquire) {
                    eprintln!("tailscale serve: {line}");
                } else {
                    let mut guard = buf.lock().await;
                    if guard.len() < TAILSCALE_STARTUP_BUF_MAX {
                        if !guard.is_empty() {
                            guard.push('\n');
                        }
                        let remaining = TAILSCALE_STARTUP_BUF_MAX - guard.len();
                        let clipped = line.chars().take(remaining).collect::<String>();
                        guard.push_str(&clipped);
                    }
                }
            }
        })
    });

    // Give `tailscale serve` a short window to fail fast if operator permissions are missing.
    tokio::time::sleep(Duration::from_millis(250)).await;
    if let Some(exit) = child.try_wait()? {
        let _ = child.wait().await;
        if let Some(task) = stderr_task {
            let _ = tokio::time::timeout(Duration::from_millis(500), task).await;
        }
        let msg = startup_buf.lock().await.trim().to_string();
        bail!("`tailscale serve --https={port} {target}` exited immediately ({exit}): {msg}");
    }

    started.store(true, Ordering::Release);
    {
        let mut guard = startup_buf.lock().await;
        if !guard.is_empty() {
            for line in guard.lines() {
                eprintln!("tailscale serve: {line}");
            }
            guard.clear();
        }
    }

    let url = format!("https://{dns}:{port}");
    Ok((child, url))
}

fn watchdog_interval_ms() -> u64 {
    std::env::var("AEL_DAEMON_WATCHDOG_MS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&ms| ms >= 50)
        .unwrap_or(DEFAULT_WATCHDOG_MS)
}

#[cfg(windows)]
pub(crate) async fn wait_for_signal(_: bool) -> std::io::Result<()> {
    tokio::signal::ctrl_c().await
}

#[cfg(unix)]
pub(crate) async fn wait_for_signal(foreground: bool) -> std::io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut sigterm = signal(SignalKind::terminate())?;
    if foreground {
        let mut sighup = signal(SignalKind::hangup())?;
        tokio::select! {
            res = tokio::signal::ctrl_c() => res,
            _ = sigterm.recv() => Ok(()),
            _ = sighup.recv() => Ok(()),
        }
    } else {
        tokio::select! {
            res = tokio::signal::ctrl_c() => res,
            _ = sigterm.recv() => Ok(()),
        }
    }
}
