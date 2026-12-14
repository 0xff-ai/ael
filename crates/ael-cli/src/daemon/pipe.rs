//! Local-only Windows transport for the daemon control router.
use std::io;
use std::path::Path;
use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use tokio::time::sleep;

fn name(path: &Path) -> String {
    let key = blake3::hash(path.as_os_str().as_encoded_bytes());
    format!(r"\\.\pipe\ael-{key}")
}

pub(super) async fn connect(path: &Path) -> io::Result<NamedPipeClient> {
    let name = name(path);
    loop {
        match ClientOptions::new().open(&name) {
            Err(e) if e.raw_os_error() == Some(231) => sleep(Duration::from_millis(10)).await,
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
        let name = name(path);
        let next = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)?;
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
