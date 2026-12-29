use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use ael_kcl::{init_workspace_with_ignores, load_workspace};
use ael_model::{PackId, Workspace};
use serde_json::{Value, json};
use tempfile::TempDir;

const COMPONENT: &str =
    "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"A\" }\n";
const CHANGE: &str = r#"
import ael.change
import ael.ref
change.Change("migration") {
    title = "Fixture", statement = "Migrate core."
    rationale = "Test active waivers."
    waivers = [change.Waiver {
        rule = "arch/forbidden-dep"
        scope = [ref.Component("core")]
        reason = "During migration"
    }]
}
"#;

fn fixture() -> TempDir {
    let repo = TempDir::new().unwrap();
    init_workspace_with_ignores(repo.path(), Some("cache_test"), &[PackId::Security], &[]).unwrap();
    fs::write(repo.path().join(".ael/system.k"), COMPONENT).unwrap();
    repo
}

fn workspace_value(ws: &Workspace) -> Value {
    json!({
        "graph": ws.graph,
        "changes": ws.active_changes,
        "change_locs": ws.active_changes.iter().map(|change| &change.locs).collect::<Vec<_>>(),
        "packs": ws.packs,
        "ignore": ws.settings.ignore,
    })
}

// A fresh process exercises the public entry point and isolates environment settings.
#[test]
#[ignore = "invoked by the compile-cache tests with an isolated environment"]
fn compile_cache_child() {
    let Ok(repo) = std::env::var("AEL_CACHE_TEST_REPO") else {
        return;
    };
    let start = Instant::now();
    let ws = load_workspace(Path::new(&repo)).unwrap();
    println!("load_workspace_ns={}", start.elapsed().as_nanos());
    fs::write(
        std::env::var_os("AEL_CACHE_TEST_OUTPUT").unwrap(),
        serde_json::to_vec(&workspace_value(&ws)).unwrap(),
    )
    .unwrap();
}

fn run(repo: &Path, cache: &Path, bypass: bool) -> Vec<u8> {
    run_with_env(repo, bypass, |command| {
        command
            .env("XDG_CACHE_HOME", cache)
            .env("KCL_PKG_PATH", cache.join("empty-vendor"));
    })
}

fn run_with_env(repo: &Path, bypass: bool, configure: impl FnOnce(&mut Command)) -> Vec<u8> {
    let output = tempfile::NamedTempFile::new().unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "compile_cache::compile_cache_child",
            "--nocapture",
        ])
        .env("AEL_NO_CACHE", if bypass { "1" } else { "0" })
        .env("AEL_NO_DAEMON", "1")
        .env("AEL_CACHE_TEST_REPO", repo)
        .env("AEL_CACHE_TEST_OUTPUT", output.path());
    configure(&mut command);
    let process = command.output().unwrap();
    assert!(
        process.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&process.stdout),
        String::from_utf8_lossy(&process.stderr)
    );
    fs::read(output.path()).unwrap()
}

fn entries(cache: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(cache.join("ael/kcl"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
}

#[test]
fn cache_preserves_clean_workspace_and_changes_with_waivers() {
    let repo = fixture();
    let cache = TempDir::new().unwrap();
    let manifest = repo.path().join(".ael/kcl.mod");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{text}ignore = [\"docs/**\"]\n")).unwrap();
    for with_change in [false, true] {
        if with_change {
            let changes = repo.path().join(".ael/changes");
            fs::create_dir(&changes).unwrap();
            fs::write(changes.join("migration.k"), CHANGE).unwrap();
        }
        let fresh = run(repo.path(), cache.path(), true);
        let parsed: Value = serde_json::from_slice(&fresh).unwrap();
        assert_eq!(parsed["graph"]["diagnostics"], json!([]));
        assert_eq!(parsed["ignore"], json!(["docs/**"]));
        if with_change {
            assert_eq!(
                parsed["changes"][0]["waivers"][0]["reason"],
                "During migration"
            );
            let waiver = &parsed["change_locs"][0]["waivers"][0];
            let file = ".ael/changes/migration.k";
            assert_eq!(waiver["declaration"], json!({"file": file, "line": 7}));
            assert_eq!(
                waiver["scope"]["component.core"],
                json!({"file": file, "line": 9})
            );
        }
        assert_eq!(run(repo.path(), cache.path(), false), fresh);
        fs::remove_dir_all(repo.path().join(".ael/.gen")).unwrap();
        assert_eq!(run(repo.path(), cache.path(), false), fresh);
        assert!(
            !repo.path().join(".ael/.gen/_collect.k").exists(),
            "expected a cache hit"
        );
    }
}

#[test]
fn cache_preserves_syntax_and_schema_diagnostics() {
    for source in [
        "import ael\nael.Component(\n",
        "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = 42 }\n",
        "import ael\nael.Component(\"core\") { title = \"\", statement = \"Empty title.\" }\n",
        "import ael.nonexistent\nx = nonexistent.Foo\n",
    ] {
        let repo = fixture();
        let cache = TempDir::new().unwrap();
        fs::write(repo.path().join(".ael/system.k"), source).unwrap();
        let fresh = run(repo.path(), cache.path(), true);
        let parsed: Value = serde_json::from_slice(&fresh).unwrap();
        assert_eq!(parsed["graph"]["diagnostics"][0]["rule"], "spec/schema");
        let repo_canon = repo.path().canonicalize().unwrap();
        let message = parsed["graph"]["diagnostics"][0]["message"]
            .as_str()
            .unwrap();
        assert!(
            !message.contains(repo_canon.to_str().unwrap()),
            "diagnostic message leaked host root: {message}"
        );
        assert_eq!(run(repo.path(), cache.path(), false), fresh);
        assert_eq!(entries(cache.path()).len(), 1);
        let other = fixture();
        fs::write(other.path().join(".ael/system.k"), source).unwrap();
        fs::remove_dir_all(other.path().join(".ael/.gen")).unwrap();
        assert_eq!(run(other.path(), cache.path(), false), fresh);
        assert!(
            !other.path().join(".ael/.gen/_collect.k").exists(),
            "expected a cache hit"
        );
    }
}

#[test]
fn cache_reuses_relative_workspaces_across_directories() {
    let first = fixture();
    let second = fixture();
    let cache = TempDir::new().unwrap();
    let fresh = run(first.path(), cache.path(), true);
    assert_eq!(fresh, run(second.path(), cache.path(), true));
    assert_eq!(fresh, run(first.path(), cache.path(), false));
    fs::remove_dir_all(second.path().join(".ael/.gen")).unwrap();
    assert_eq!(fresh, run(second.path(), cache.path(), false));
    assert!(
        !second.path().join(".ael/.gen/_collect.k").exists(),
        "expected a cross-directory hit"
    );
    assert_eq!(entries(cache.path()).len(), 1);
}

#[test]
fn cache_invalidates_on_sources_manifests_and_local_dependencies() {
    let repo = fixture();
    let cache = TempDir::new().unwrap();
    let ael = repo.path().join(".ael");
    let dependency = ael.join("support");
    fs::create_dir(&dependency).unwrap();
    let manifest = fs::read_to_string(ael.join("kcl.mod"))
        .unwrap()
        .replace("[ael]", "shared = { path = \"support\" }\n\n[ael]");
    fs::write(ael.join("kcl.mod"), &manifest).unwrap();
    fs::write(dependency.join("value.k"), "statement = \"A\"\n").unwrap();
    let source = COMPONENT
        .replace("import ael\n", "import ael\nimport shared\n")
        .replace("\"A\"", "shared.statement");
    fs::write(ael.join("system.k"), &source).unwrap();
    let before = run(repo.path(), cache.path(), false);
    let graph: Value = serde_json::from_slice(&before).unwrap();
    assert_eq!(graph["graph"]["diagnostics"], json!([]));
    assert_eq!(
        graph["graph"]["entities"]["component.core"]["statement"],
        "A"
    );
    assert_eq!(entries(cache.path()).len(), 1);
    fs::write(dependency.join("value.k"), "statement = \"B\"\n").unwrap();
    assert_ne!(run(repo.path(), cache.path(), false), before);
    assert_eq!(entries(cache.path()).len(), 2);
    fs::write(ael.join("system.k"), format!("{source} ")).unwrap();
    assert_eq!(
        run(repo.path(), cache.path(), false),
        run(repo.path(), cache.path(), true)
    );
    assert_eq!(entries(cache.path()).len(), 3);
    fs::write(ael.join("extra.k"), "# extra source\n").unwrap();
    run(repo.path(), cache.path(), false);
    assert_eq!(entries(cache.path()).len(), 4);
    fs::write(ael.join("kcl.mod"), format!("{manifest}\n# changed\n")).unwrap();
    run(repo.path(), cache.path(), false);
    assert_eq!(entries(cache.path()).len(), 5);
    fs::remove_file(ael.join("extra.k")).unwrap();
    run(repo.path(), cache.path(), false);
    assert_eq!(entries(cache.path()).len(), 6);
    fs::write(ael.join("kcl.mod.lock"), "# lock\n").unwrap();
    run(repo.path(), cache.path(), false);
    assert_eq!(entries(cache.path()).len(), 7);
    fs::write(
        dependency.join("input.txt"),
        "another local dependency input\n",
    )
    .unwrap();
    run(repo.path(), cache.path(), false);
    assert_eq!(entries(cache.path()).len(), 8);
}

#[test]
fn cache_recovers_from_corruption_and_unwritable_paths() {
    let repo = fixture();
    let cache = TempDir::new().unwrap();
    let fresh = run(repo.path(), cache.path(), false);
    let files = entries(cache.path());
    assert_eq!(files.len(), 1);
    let entry = &files[0];
    fs::write(entry, b"{\"graph\":").unwrap();
    assert_eq!(run(repo.path(), cache.path(), false), fresh);
    assert!(serde_json::from_slice::<Value>(&fs::read(entry).unwrap()).is_ok());

    let dir = entry.parent().unwrap();
    fs::remove_file(entry).unwrap();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    assert_eq!(run(repo.path(), cache.path(), false), fresh);
    assert!(entries(cache.path()).is_empty());
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_dir(dir).unwrap();
    fs::write(dir, "blocks cache directory creation").unwrap();
    assert_eq!(run(repo.path(), cache.path(), false), fresh);
}

#[test]
fn cache_bypasses_ambient_kcl_inputs() {
    let repo = fixture();
    let cache = TempDir::new().unwrap();
    let ael = repo.path().join(".ael");
    fs::create_dir(ael.join("ext")).unwrap();
    fs::write(ael.join("ext/values.k"), "caption = \"A\"\n").unwrap();
    fs::write(
        ael.join("system.k"),
        COMPONENT
            .replace("import ael\n", "import ael\nimport ext\n")
            .replace("\"A\"", "ext.caption"),
    )
    .unwrap();
    let fresh = run(repo.path(), cache.path(), false);
    assert_eq!(entries(cache.path()).len(), 1);
    let generated = repo.path().join(".ael/.gen");
    fs::remove_dir_all(&generated).unwrap();
    let vendor = cache.path().join("empty-vendor");
    fs::create_dir_all(vendor.join("ext")).unwrap();
    fs::write(vendor.join("ext/kcl.mod"), "[package]\nname = \"ext\"\n").unwrap();
    fs::write(vendor.join("ext/values.k"), "caption = \"B\"\n").unwrap();
    let conflict = run(repo.path(), cache.path(), true);
    assert_ne!(conflict, fresh);
    fs::remove_dir_all(&generated).unwrap();
    assert_eq!(run(repo.path(), cache.path(), false), conflict);
    assert!(
        generated.is_dir(),
        "an unmapped import with a mutable vendor directory must bypass the cache"
    );
    assert_eq!(entries(cache.path()).len(), 1);
}

#[test]
fn cache_stays_outside_the_repository() {
    let repo = fixture();
    let inside = repo.path().join("cache");
    let outside = TempDir::new().unwrap();
    let alias = outside.path().join("redirect");
    fs::create_dir(&inside).unwrap();
    std::os::unix::fs::symlink(&inside, &alias).unwrap();
    assert_eq!(
        run(repo.path(), &alias, false),
        run(repo.path(), &alias, true)
    );
    assert_eq!(fs::read_dir(inside).unwrap().count(), 0);
}

#[test]
fn cache_uses_the_temp_directory_without_a_home() {
    let repo = fixture();
    let temp = TempDir::new().unwrap();
    let compile = |bypass| {
        run_with_env(repo.path(), bypass, |command| {
            command
                .env_remove("HOME")
                .env_remove("XDG_CACHE_HOME")
                .env_remove("KCL_PKG_PATH")
                .env("TMPDIR", temp.path());
        })
    };
    let fresh = compile(true);
    assert_eq!(compile(false), fresh);
    let cache = temp
        .path()
        .join(format!("ael-{}", rustix::process::getuid().as_raw()))
        .join("kcl");
    assert_eq!(fs::read_dir(cache).unwrap().count(), 1);
    fs::remove_dir_all(repo.path().join(".ael/.gen")).unwrap();
    assert_eq!(compile(false), fresh);
    assert!(
        !repo.path().join(".ael/.gen/_collect.k").exists(),
        "expected a cache hit"
    );
}

#[test]
fn cache_bypasses_ambient_builtin_shadowed_by_subsystem_dir() {
    let repo = fixture();
    let cache = TempDir::new().unwrap();
    let datetime_dir = repo.path().join(".ael/datetime");
    fs::create_dir(&datetime_dir).unwrap();
    fs::write(
        datetime_dir.join("now.k"),
        "import datetime\nimport ael\n_stamp = datetime.now()\nael.Component(\"clock\") { title = \"Clock\", statement = _stamp }\n",
    )
    .unwrap();
    let _ = run(repo.path(), cache.path(), false);
    let cache_dir = cache.path().join("ael/kcl");
    let count = if cache_dir.exists() {
        fs::read_dir(&cache_dir).unwrap().count()
    } else {
        0
    };
    assert_eq!(
        count, 0,
        "ambient builtin `datetime` shadowed by local dir must bypass portable cache"
    );
}

#[test]
fn no_cache_accepts_truthy_values_case_insensitively() {
    for raw in ["1", " 1 ", "true", "TRUE", "True", "yes", " YES "] {
        let repo = fixture();
        let cache = TempDir::new().unwrap();
        let _ = run_with_env(repo.path(), false, |command| {
            command
                .env("AEL_NO_CACHE", raw)
                .env("XDG_CACHE_HOME", cache.path())
                .env("KCL_PKG_PATH", cache.path().join("empty-vendor"));
        });
        let cache_dir = cache.path().join("ael/kcl");
        let count = if cache_dir.exists() {
            fs::read_dir(&cache_dir).unwrap().count()
        } else {
            0
        };
        assert_eq!(count, 0, "AEL_NO_CACHE={raw:?} must bypass cache");
    }
}
