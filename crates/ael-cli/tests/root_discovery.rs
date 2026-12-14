use ael_testkit::TestRepo;
use std::path::Path;
use std::process::{Command, Output};

fn run(cwd: &Path, args: &[&str], daemon: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    if daemon {
        cmd.env_remove("AEL_NO_DAEMON");
    } else {
        cmd.env("AEL_NO_DAEMON", "1");
    }
    cmd.current_dir(cwd).args(args).output().unwrap()
}

fn fixture() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn tick() {}")
        .with_kcl_mod("fixture", &[])
        .spec(
            "system.k",
            r#"import ael
ael.Component("fixture") { title = "Fixture", statement = "Runs ticks." }
"#,
        );
    repo
}

#[test]
fn nested_commands_use_workspace_and_cwd_relative_files() {
    let repo = fixture();
    let src = repo.path("src");
    for daemon in [false, true] {
        let map = run(&src, &["map"], daemon);
        assert!(map.status.success(), "{map:?}");
        assert_eq!(map.stdout, run(repo.root(), &["map"], false).stdout);
        let scan = run(&src, &["scan", "--path", "lib.rs", "--json"], daemon);
        assert!(scan.status.success(), "{scan:?}");
        let report: serde_json::Value = serde_json::from_slice(&scan.stdout).unwrap();
        assert_eq!(report["path_prefix"], "src/lib.rs");
        assert_eq!(report["file_count"], 1);
        let contract = run(&src, &["contract", "lib.rs", "--json"], daemon);
        assert!(contract.status.success(), "{contract:?}");
        assert_eq!(
            contract.stdout,
            run(repo.root(), &["contract", "src/lib.rs", "--json"], false).stdout
        );
    }
    let status = run(repo.root(), &["serve", "--status", "--json"], true);
    run(repo.root(), &["serve", "--stop"], true);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&status.stdout).unwrap()["running"],
        true
    );
}

#[test]
fn deliberate_nested_init_selects_nearest_workspace() {
    let repo = fixture();
    let src = repo.path("src");
    let conflict = run(&src, &["init"], false);
    assert_eq!(conflict.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&conflict.stderr).contains(repo.root().to_str().unwrap()));
    assert!(!src.join(".ael").exists());
    assert!(run(&src, &["--root", ".", "init"], false).status.success());
    repo.write(
        "src/.ael/system.k",
        r#"import ael
ael.Component("inner") {title = "Nested", statement = "Runs inner ticks."}"#,
    );
    std::fs::create_dir(src.join("inner")).unwrap();
    let nearest = run(&src.join("inner"), &["map"], false);
    assert!(nearest.status.success(), "{nearest:?}");
    assert_eq!(
        nearest.stdout,
        run(&src, &["map", "--root", "."], false).stdout
    );
    assert_ne!(nearest.stdout, run(repo.root(), &["map"], false).stdout);
}

#[test]
fn non_directory_and_inner_git_root_stop_lookup() {
    let repo = fixture();
    let src = repo.path("src");
    std::fs::write(src.join(".ael"), "not a directory").unwrap();
    let refused = run(&src, &["map"], false);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("must be a directory"));
    std::fs::remove_file(src.join(".ael")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(repo.path(".ael"), src.join(".ael")).unwrap();
        let refused = run(&src, &["map"], false);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("symlink"));
        std::fs::remove_file(src.join(".ael")).unwrap();
    }
    repo.git(&["init", "-q", "src"]);
    assert!(run(&src, &["init"], false).status.success());
}
