use ael_testkit::{DaemonGuard, TestRepo, ael};

fn fixture() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn tick() {}")
        .with_kcl_mod("fixture", &[])
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("fixture") { title = "Fixture", statement = "Runs ticks." }
            "#,
        );
    repo
}

#[test]
fn nested_commands_use_workspace_and_cwd_relative_files() {
    let repo = fixture();
    let src = repo.path("src");
    let daemon = DaemonGuard::new(env!("CARGO_BIN_EXE_ael"), repo.root());
    let map = ael!(&repo, "map").ok();
    let contract = ael!(&repo, "contract", "src/lib.rs", "--json").ok();
    for through_daemon in [false, true] {
        let nested = |args: &[&str]| {
            let command = if through_daemon {
                daemon.ael(&src)
            } else {
                ael!(&src)
            };
            command.args(args).ok()
        };
        assert_eq!(nested(&["map"]).stdout(), map.stdout());
        let report: serde_json::Value = nested(&["scan", "--path", "lib.rs", "--json"]).json();
        assert_eq!(report["path_prefix"], "src/lib.rs");
        assert_eq!(report["file_count"], 1);
        assert_eq!(
            nested(&["contract", "lib.rs", "--json"]).stdout(),
            contract.stdout()
        );
    }
    let status: serde_json::Value = daemon
        .ael(&repo)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    assert_eq!(status["running"], true);
}

#[test]
fn daemon_guard_stops_the_daemon_when_a_test_panics() {
    let repo = fixture();
    let status = |code| -> serde_json::Value {
        ael!(&repo, "serve", "--status", "--json")
            .exits(code)
            .json()
    };
    let panic = std::panic::catch_unwind(|| {
        let daemon = DaemonGuard::new(env!("CARGO_BIN_EXE_ael"), repo.root());
        daemon.ael(&repo).arg("map").ok();
        assert_eq!(status(0)["running"], true);
        std::panic::panic_any("test failure");
    })
    .unwrap_err();
    assert_eq!(panic.downcast_ref(), Some(&"test failure"));
    assert_eq!(status(1)["running"], false);
}

#[test]
fn deliberate_nested_init_selects_nearest_workspace() {
    let repo = fixture();
    let src = repo.path("src");
    let conflict = ael!(&src, "init").exits(2);
    assert!(
        conflict.stderr().contains(repo.root().to_str().unwrap()),
        "{conflict}"
    );
    assert!(!src.join(".ael").exists());
    ael!(&src, "--root", ".", "init").ok();
    repo.write(
        "src/.ael/system.k",
        r#"import ael
ael.Component("inner") {title = "Nested", statement = "Runs inner ticks."}"#,
    );
    std::fs::create_dir(src.join("inner")).unwrap();
    let nearest = ael!(&src.join("inner"), "map").ok();
    assert_eq!(
        nearest.stdout(),
        ael!(&src, "map", "--root", ".").ok().stdout()
    );
    assert_ne!(nearest.stdout(), ael!(&repo, "map").ok().stdout());
}

#[test]
fn non_directory_and_inner_git_root_stop_lookup() {
    let repo = fixture();
    let src = repo.path("src");
    std::fs::write(src.join(".ael"), "not a directory").unwrap();
    let refused = ael!(&src, "map").run();
    assert_ne!(refused.code(), 0, "{refused}");
    assert!(
        refused.stderr().contains("must be a directory"),
        "{refused}"
    );
    std::fs::remove_file(src.join(".ael")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(repo.path(".ael"), src.join(".ael")).unwrap();
        let refused = ael!(&src, "map").run();
        assert_ne!(refused.code(), 0, "{refused}");
        assert!(refused.stderr().contains("symlink"), "{refused}");
        std::fs::remove_file(src.join(".ael")).unwrap();
    }
    repo.git(&["init", "-q", "src"]);
    ael!(&src, "init").ok();
}
