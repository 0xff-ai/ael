//! Exercise the embedded Pi extension through the CLI.
use std::{fs, path::Path, process::Command};

use serde_json::Value;
use tempfile::tempdir;

fn hook(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    cmd.current_dir(root)
        .env("HOME", root)
        .env("PI_CODING_AGENT_DIR", "")
        .env("AEL_NO_DAEMON", "1")
        .arg("hook");
    cmd
}

fn json(cmd: &mut Command) -> Value {
    let output = cmd.arg("--json").output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn project_extension_upgrades_only_intact_managed_copies() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let path = root.join(".pi/extensions/ael.ts");
    let install = || json(hook(root).args(["install", "pi"]));
    let state = || json(hook(root).arg("status"))["pi"]["state"].clone();

    let preview = json(hook(root).args(["install", "pi", "--dry-run"]));
    assert_eq!(preview["dry_run"], true);
    assert!(!root.join(".pi").exists());
    assert_eq!(install()["changes"], preview["changes"]);
    assert_eq!(state(), "installed");
    let original = fs::read_to_string(&path).unwrap();
    assert!(
        original
            .trim_end()
            .ends_with("export default createAelExtension();")
    );
    assert_eq!(install()["changes"][0]["action"], "unchanged");

    let old = "export default createAelExtension();\n";
    let digest = blake3::hash(format!("pi-extension{old}").as_bytes()).to_hex();
    fs::write(
        &path,
        format!("// ael-managed-hook: {}\n{old}", &digest[..16]),
    )
    .unwrap();
    assert_eq!(state(), "stale");
    assert_eq!(install()["changes"][0]["action"], "updated");
    assert_eq!(fs::read_to_string(&path).unwrap(), original);

    let edited = format!("{original}// local edit");
    fs::write(&path, &edited).unwrap();
    assert_eq!(state(), "stale");
    for action in ["install", "uninstall"] {
        let output = hook(root).args([action, "pi"]).output().unwrap();
        assert!(!output.status.success());
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    }
}

#[test]
fn global_extension_respects_agent_directory_and_json_escapes_bin() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let bin = root.join("a 'quoted' \"binary\"");
    for agent in [None, Some(root.join("custom"))] {
        let global = |args: &[&str]| {
            let mut cmd = hook(root);
            if let Some(dir) = &agent {
                cmd.env("PI_CODING_AGENT_DIR", dir);
            }
            cmd.args(args).arg("--global");
            cmd
        };
        json(global(&["install", "pi"]).arg("--bin").arg(&bin));
        let path = agent
            .as_ref()
            .unwrap_or(&root.join(".pi/agent"))
            .join("extensions/ael.ts");
        let body = fs::read_to_string(&path).unwrap();
        let arg = body
            .lines()
            .last()
            .unwrap()
            .strip_prefix("export default createAelExtension({ bin: ")
            .unwrap()
            .strip_suffix(" });")
            .unwrap();
        assert_eq!(
            serde_json::from_str::<String>(arg).unwrap(),
            bin.to_str().unwrap()
        );
        assert_eq!(json(&mut global(&["status"]))["pi"]["state"], "installed");
        json(&mut global(&["uninstall", "pi"]));
        assert!(!path.exists());
    }
}

#[test]
fn pi_rejects_claude_base() {
    let dir = tempdir().unwrap();
    let output = hook(dir.path())
        .args(["install", "pi", "--base", "HEAD"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--base"));
    assert!(!dir.path().join(".pi").exists());
}
