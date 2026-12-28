//! The `ael` behavior that depends on the host: the daemon transport and directory links.
//!
//! `cli-tests.yml` runs this suite on Windows and macOS.

use ael_testkit::TestRepo;
use std::path::Path;
use std::process::{Command, Output};

fn workspace() -> TestRepo {
    let repo = TestRepo::new();
    repo.with_kcl_mod("native", &[]).write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("native") { title = "CLI", statement = "Run on the host." }
        "#,
    );
    repo
}

fn ael(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ael"));
    command
        .arg("--root")
        .arg(root)
        .env_remove("AEL_NO_DAEMON")
        .env_remove("AEL_BASE");
    command
}

#[track_caller]
fn run(command: &mut Command, code: i32) -> Output {
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{command:?}: {output:?}");
    output
}

/// Stops the workspace daemon on drop, including when an assertion fails.
struct StopDaemon<'a>(&'a Path);

impl Drop for StopDaemon<'_> {
    fn drop(&mut self) {
        let _ = ael(self.0).args(["serve", "--stop"]).output();
    }
}

/// Link the directory `link` to `target`: a junction on Windows, which needs no privilege, and a
/// symlink elsewhere.
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        // `mklink` rejects the `\\?\` prefix that `canonicalize` adds.
        let plain = |path: &Path| path.to_str().unwrap().replace(r"\\?\", "");
        let output = Command::new("cmd")
            .args(["/C", "mklink", "/J", &plain(link), &plain(target)])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
fn pin_and_check_run_through_the_daemon() {
    let repo = workspace();
    let _stop = StopDaemon(repo.root());
    run(ael(repo.root()).arg("pin"), 0);
    run(ael(repo.root()).args(["check", "--strict"]), 0);
    let status = run(ael(repo.root()).args(["serve", "--status", "--json"]), 0);
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["running"], true);
}

#[test]
fn pin_does_not_write_through_a_linked_gen_directory() {
    let repo = workspace();
    let outside = TestRepo::non_git();
    link_dir(outside.root(), &repo.path(".ael/.gen"));
    run(ael(repo.root()).arg("pin").env("AEL_NO_DAEMON", "1"), 1);
    assert_eq!(std::fs::read_dir(outside.root()).unwrap().count(), 0);
}
