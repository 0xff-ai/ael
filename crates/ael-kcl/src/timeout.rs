use std::time::Duration;

/// Read `AEL_KCL_TIMEOUT_MS`, falling back to 30 seconds if absent or invalid.
pub(crate) fn default_timeout() -> Duration {
    let milliseconds = std::env::var("AEL_KCL_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(30_000);
    Duration::from_millis(milliseconds)
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn load(
    ael_dir: &std::path::Path,
    _timeout: Duration,
) -> anyhow::Result<ael_model::Workspace> {
    crate::compiler::compile_dir(ael_dir)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::load;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::path::Path;
    use std::sync::{Condvar, Mutex, PoisonError, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    use ael_model::Workspace;
    use anyhow::Context as _;

    use crate::{KclError, compiler::compile_dir};

    // KCL cannot be interrupted inside evaluation. Bound the number of threads that may
    // outlive their callers, and charge admission time to the same deadline.
    const MAX_COMPILERS: usize = 8;
    static ACTIVE: Mutex<usize> = Mutex::new(0);
    static AVAILABLE: Condvar = Condvar::new();

    struct CompilerSlot;

    impl CompilerSlot {
        fn acquire(timeout: Duration) -> Option<Self> {
            let (mut active, _) = AVAILABLE
                .wait_timeout_while(
                    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner),
                    timeout,
                    |active| *active == MAX_COMPILERS,
                )
                .unwrap_or_else(PoisonError::into_inner);
            if *active == MAX_COMPILERS {
                return None;
            }
            *active += 1;
            Some(Self)
        }
    }

    impl Drop for CompilerSlot {
        fn drop(&mut self) {
            *ACTIVE.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
            AVAILABLE.notify_one();
        }
    }

    pub(crate) fn load(ael_dir: &Path, timeout: Duration) -> anyhow::Result<Workspace> {
        if timeout.is_zero() {
            return compile_dir(ael_dir);
        }
        let started = Instant::now();
        let timeout_error = || KclError::CompileTimeout { timeout };
        let slot = CompilerSlot::acquire(timeout).ok_or_else(timeout_error)?;
        if started.elapsed() >= timeout {
            return Err(timeout_error().into());
        }

        let ael_dir = ael_dir.to_path_buf();
        let (send, receive) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("ael-kcl".into())
            .spawn(move || {
                let _slot = slot;
                let _ = send.send(compile_dir(&ael_dir));
            })
            .context("starting KCL compiler thread")?;
        match receive.recv_timeout(timeout.saturating_sub(started.elapsed())) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(timeout_error().into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => std::panic::resume_unwind(
                worker
                    .join()
                    .expect_err("compiler thread disconnected without sending"),
            ),
        }
    }
}
