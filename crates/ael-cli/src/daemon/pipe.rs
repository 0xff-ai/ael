//! Local-only Windows transport for the daemon control router.
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::time::sleep;
use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

fn name(token: &[u8]) -> String {
    let key = blake3::hash(token);
    format!(r"\\.\pipe\ael-{key}")
}

pub(super) async fn connect(path: &Path) -> io::Result<NamedPipeClient> {
    let name = name(&std::fs::read(path)?);
    loop {
        match ClientOptions::new().open(&name) {
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                sleep(Duration::from_millis(10)).await
            }
            result => return result,
        }
    }
}

pub(super) struct ControlListener {
    name: String,
    next: NamedPipeServer,
}

impl ControlListener {
    pub(super) fn bind(path: &Path) -> io::Result<Self> {
        // The pipe namespace is machine-wide. Publish a fresh name through the
        // per-user state directory only after binding the first instance.
        let mut token = [0; 32];
        getrandom::fill(&mut token).map_err(|e| io::Error::other(e.to_string()))?;
        let name = name(&token);
        let next = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("control pipe path has no parent: {}", path.display()),
                )
            })?;
        let mut pending = tempfile::NamedTempFile::new_in(parent)?;
        pending.write_all(&token)?;
        pending.persist_noclobber(path)?;
        Ok(Self { name, next })
    }
}

impl axum::serve::Listener for ControlListener {
    type Io = NamedPipeServer;
    type Addr = ();

    fn local_addr(&self) -> io::Result<()> {
        Ok(())
    }

    async fn accept(&mut self) -> (Self::Io, ()) {
        loop {
            let connected = self.next.connect().await;
            // Keep at least one instance bound throughout the server's lifetime.
            match ServerOptions::new()
                .reject_remote_clients(true)
                .create(&self.name)
            {
                Ok(next) => {
                    let stream = std::mem::replace(&mut self.next, next);
                    if connected.is_ok() {
                        return (stream, ());
                    }
                }
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    }
}
