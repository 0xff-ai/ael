//! `ael` subprocess harness: hermetic environment, exit-code assertions and typed output.

use std::ffi::OsStr;
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde::de::DeserializeOwned;

/// Build an [`AelCommand`] for the calling crate's `ael` binary in the directory `$cwd`.
///
/// This is a macro because Cargo defines `CARGO_BIN_EXE_ael` only while compiling the
/// integration tests of the package that owns the binary.
#[macro_export]
macro_rules! ael {
    ($cwd:expr $(, $arg:expr)* $(,)?) => {
        $crate::AelCommand::new(env!("CARGO_BIN_EXE_ael"), $cwd)$(.arg($arg))*
    };
}

/// An `ael` invocation isolated from the developer's machine and from CI.
///
/// The daemon is disabled, inherited `AEL_BASE` and `AEL_ALLOW_SPEC_EDIT` are removed, system and
/// global Git configuration is ignored, and stdin is empty. [`AelCommand::env`] and
/// [`AelCommand::env_remove`] override any of these.
#[must_use = "the command does not run until `run`, `ok` or `exits`"]
pub struct AelCommand {
    command: Command,
    stdin: Vec<u8>,
}

impl AelCommand {
    /// `cwd` is borrowed so that a temporary repository cannot be dropped before the command runs.
    pub fn new(bin: impl AsRef<OsStr>, cwd: &(impl AsRef<Path> + ?Sized)) -> Self {
        let mut command = Command::new(bin);
        command
            .current_dir(cwd)
            .env("AEL_NO_DAEMON", "1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env_remove("AEL_BASE")
            .env_remove("AEL_ALLOW_SPEC_EDIT");
        Self {
            command,
            stdin: Vec::new(),
        }
    }

    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.command.arg(arg);
        self
    }

    pub fn args<S: AsRef<OsStr>>(mut self, args: impl IntoIterator<Item = S>) -> Self {
        self.command.args(args);
        self
    }

    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.command.env(key, value);
        self
    }

    /// Neither inherit nor set `key` in the child.
    pub fn env_remove(mut self, key: impl AsRef<OsStr>) -> Self {
        self.command.env_remove(key);
        self
    }

    /// Bytes the child reads from stdin before end of file.
    pub fn stdin(mut self, input: impl Into<Vec<u8>>) -> Self {
        self.stdin = input.into();
        self
    }

    /// Run to completion without checking the exit code.
    ///
    /// # Panics
    /// Panics if the process cannot be spawned or awaited.
    #[track_caller]
    pub fn run(mut self) -> CliOutput {
        let mut child = self
            .command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|err| panic!("spawn {:?}: {err}", self.command));
        let mut pipe = child.stdin.take().expect("piped stdin");
        let input = self.stdin;
        // A separate writer avoids a deadlock when the child fills its stdout pipe before it
        // drains stdin. The write fails if the child exits without reading, which is allowed.
        let writer = std::thread::spawn(move || drop(pipe.write_all(&input)));
        let output = child.wait_with_output().expect("wait for ael");
        writer.join().expect("join stdin writer");
        CliOutput {
            invocation: format!("{:?}", self.command),
            output,
        }
    }

    /// Run to completion and assert the exit code.
    ///
    /// # Panics
    /// Panics with the invocation, stdout and stderr on any other exit code or on a signal.
    #[track_caller]
    pub fn exits(self, code: i32) -> CliOutput {
        let out = self.run();
        assert_eq!(out.output.status.code(), Some(code), "{out}");
        out
    }

    /// [`AelCommand::exits`] with code 0.
    #[track_caller]
    pub fn ok(self) -> CliOutput {
        self.exits(0)
    }
}

/// Captured result of an [`AelCommand`]. Its `Display` shows the invocation and both streams.
pub struct CliOutput {
    invocation: String,
    output: Output,
}

impl fmt::Display for CliOutput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {}\nstdout: {}\nstderr: {}",
            self.invocation,
            self.output.status,
            String::from_utf8_lossy(&self.output.stdout),
            String::from_utf8_lossy(&self.output.stderr),
        )
    }
}

impl CliOutput {
    /// # Panics
    /// Panics if a signal ended the process.
    #[must_use]
    #[track_caller]
    pub fn code(&self) -> i32 {
        self.output
            .status
            .code()
            .unwrap_or_else(|| panic!("ended by a signal: {self}"))
    }

    /// # Panics
    /// Panics if stdout is not UTF-8.
    #[must_use]
    #[track_caller]
    pub fn stdout(&self) -> &str {
        std::str::from_utf8(&self.output.stdout).unwrap_or_else(|err| panic!("{err}: {self}"))
    }

    /// [`CliOutput::stdout`] as an owned string.
    ///
    /// # Panics
    /// Panics if stdout is not UTF-8.
    #[must_use]
    #[track_caller]
    pub fn into_stdout(self) -> String {
        self.stdout().to_owned()
    }

    /// # Panics
    /// Panics if stderr is not UTF-8.
    #[must_use]
    #[track_caller]
    pub fn stderr(&self) -> &str {
        std::str::from_utf8(&self.output.stderr).unwrap_or_else(|err| panic!("{err}: {self}"))
    }

    /// Decode all of stdout as one JSON document.
    ///
    /// # Panics
    /// Panics if stdout is not valid JSON for `T`.
    #[must_use]
    #[track_caller]
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.output.stdout).unwrap_or_else(|err| panic!("{err}: {self}"))
    }
}

/// Runs `ael` with the worktree daemon enabled and stops that daemon on drop, including while a
/// failed assertion unwinds.
///
/// Declare it after the repository it serves, so the daemon stops before the directory is removed.
#[must_use = "dropping the guard stops the daemon"]
pub struct DaemonGuard {
    bin: PathBuf,
    root: PathBuf,
}

impl DaemonGuard {
    pub fn new(bin: impl Into<PathBuf>, root: impl Into<PathBuf>) -> Self {
        Self {
            bin: bin.into(),
            root: root.into(),
        }
    }

    /// `ael` in `cwd`, allowed to start or reuse the daemon.
    pub fn ael(&self, cwd: &(impl AsRef<Path> + ?Sized)) -> AelCommand {
        AelCommand::new(&self.bin, cwd).env_remove("AEL_NO_DAEMON")
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        // Errors are ignored: a panic here during unwinding would abort the test process.
        let mut stop = self.ael(&self.root).args(["serve", "--stop"]);
        let _ = stop.command.output();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::AelCommand;

    fn sh(script: &str) -> AelCommand {
        AelCommand::new("sh", "/").args(["-c", script])
    }

    #[test]
    fn large_stdin_and_stdout_do_not_deadlock_and_unread_stdin_is_allowed() {
        let input = "x".repeat(1 << 20);
        assert_eq!(sh("cat").stdin(input.as_str()).ok().stdout(), input);
        sh("exit 0").stdin(input).ok();
    }

    #[test]
    fn unexpected_exit_code_panics_with_both_streams() {
        let panic = std::panic::catch_unwind(|| sh("echo out; echo err >&2; exit 3").ok())
            .err()
            .expect("exit code 3 is not success");
        let message = panic.downcast_ref::<String>().expect("formatted panic");
        assert!(
            message.contains("stdout: out") && message.contains("stderr: err"),
            "{message}"
        );
    }

    #[test]
    fn environment_disables_the_daemon_until_overridden() {
        let daemon = r#"printf %s "$AEL_NO_DAEMON""#;
        assert_eq!(sh(daemon).ok().stdout(), "1");
        assert_eq!(sh(daemon).env("AEL_NO_DAEMON", "0").ok().stdout(), "0");
    }
}
