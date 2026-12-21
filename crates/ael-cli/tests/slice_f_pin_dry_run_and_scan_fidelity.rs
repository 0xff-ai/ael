use std::path::Path;
use std::process::Command;

use ael_testkit::TestRepo;
use serde_json::Value;

fn run(dir: &Path, args: &[&str], use_daemon: bool) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    if use_daemon {
        cmd.env_remove("AEL_NO_DAEMON");
    } else {
        cmd.env("AEL_NO_DAEMON", "1");
    }
    cmd.current_dir(dir).args(args).output().unwrap()
}

fn run_json(dir: &Path, args: &[&str], use_daemon: bool) -> Value {
    let out = run(dir, args, use_daemon);
    assert!(
        out.status.success(),
        "ael {:?} failed:\nstdout:\n{}\nstderr:\n{}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON stdout")
}

#[test]
fn pin_dry_run_previews_exact_deltas_without_writing_and_matches_uds_daemon() {
    let repo = TestRepo::new();
    let init = run(repo.root(), &["init"], false);
    assert!(
        init.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&init.stderr)
    );
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .write("src/lib.rs", "pub fn compute(x: i32) -> i32 { x + 1 }\n")
    .write(
        "tests/compute.rs",
        "#[test]\nfn computes_increment() { assert_eq!(demo::compute(1), 2); }\n",
    )
    .write(
        ".ael/system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core computation."
}

ael.Operation(ref.component("core"), "compute") {
    title = "Compute"
    statement = "Computes increment."
}

impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("core").operation("compute")) {
    code = [impl.symbol("compute", "src/lib.rs")]
    verifiers = [impl.symbol("computes_increment", "tests/compute.rs")]
}
"#,
    );

    // 1. Initial dry-run before `.ael/ael.pins` exists must not create it.
    let dry_text = run(repo.root(), &["pin", "--dry-run"], false);
    assert!(
        dry_text.status.success(),
        "dry-run failed: {}",
        String::from_utf8_lossy(&dry_text.stderr)
    );
    let stdout = String::from_utf8_lossy(&dry_text.stdout);
    assert!(stdout.contains("would write .ael/ael.pins"), "{stdout}");
    assert!(!repo.root().join(".ael/ael.pins").exists());

    // 2. Write initial pins, then change the signature and verify dry-run matches real pin
    //    both locally and over the warm UDS daemon without mutating `.ael/ael.pins`.
    let initial = run(repo.root(), &["pin"], false);
    assert!(initial.status.success());
    let before_bytes = std::fs::read(repo.root().join(".ael/ael.pins")).unwrap();

    repo.write(
        "src/lib.rs",
        "pub fn compute(x: i64, y: i64) -> i64 { x + y }\n",
    );

    let local_preview = run_json(repo.root(), &["pin", "--dry-run", "--json"], false);
    assert_eq!(
        std::fs::read(repo.root().join(".ael/ael.pins")).unwrap(),
        before_bytes,
        "local --dry-run must not modify .ael/ael.pins"
    );

    // Warm UDS daemon parity for `pin --dry-run`.
    let _warm = run_json(repo.root(), &["map", "--json"], true);
    let daemon_preview = {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
        cmd.env_remove("AEL_NO_DAEMON")
            .env("AEL_REQUIRE_DAEMON", "1")
            .current_dir(repo.root())
            .args(["pin", "--dry-run", "--json"]);
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "daemon pin --dry-run failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).expect("valid JSON stdout")
    };
    let _ = run(repo.root(), &["serve", "--stop"], true);
    assert_eq!(local_preview, daemon_preview);
    assert_eq!(
        std::fs::read(repo.root().join(".ael/ael.pins")).unwrap(),
        before_bytes,
        "daemon --dry-run must not modify .ael/ael.pins"
    );

    let actual = run_json(repo.root(), &["pin", "--json"], false);
    assert_eq!(local_preview, actual);

    // 3. Preview error wording should say "preview", not "update", on broken specs.
    repo.write("src/lib.rs", "pub fn renamed_away(x: i64) -> i64 { x }\n");
    let err = run(repo.root(), &["pin", "--dry-run"], false);
    assert!(!err.status.success());
    let stderr = String::from_utf8_lossy(&err.stderr);
    assert!(
        stderr.contains("refusing to preview `.ael/ael.pins`"),
        "{stderr}"
    );
}

#[test]
fn scan_shows_compact_human_readable_fidelity_line() {
    let repo = TestRepo::non_git();
    repo.write("src/lib.rs", "pub fn read() {}\n")
        .write("src/web.ts", "export function serve() {}\n");

    let clean = run(repo.root(), &["scan"], false);
    assert!(clean.status.success());
    let clean_md = String::from_utf8_lossy(&clean.stdout);
    let line = clean_md
        .lines()
        .find(|l| l.starts_with("**Fidelity:** "))
        .expect("missing **Fidelity:** line");
    assert!(
        line.starts_with("**Fidelity:** clean — ")
            && line.contains("rust (symbol + re-export)")
            && line.contains("typescript (symbol + re-export)"),
        "{line}"
    );
    assert!(!clean_md.contains("symbol_reexport"));
    assert!(!clean_md.contains("trait dispatch"));

    repo.write("src/lib.rs", "pub fn broken( { let x = ; }\n");
    let partial = run(repo.root(), &["scan"], false);
    assert!(partial.status.success());
    let partial_md = String::from_utf8_lossy(&partial.stdout);
    assert!(
        partial_md.contains("**Fidelity:** partial — rust (symbol + re-export)"),
        "{partial_md}"
    );
    // Keep default scan overview concise — adapter known_limits belong in `--section fidelity` / `features`.
    assert!(!partial_md.contains("- rust limits:"));
}

#[test]
fn pin_caps_plain_text_delta_while_keeping_json_complete() {
    let repo = TestRepo::new();
    assert!(run(repo.root(), &["init"], false).status.success());
    let mut src = String::new();
    let mut spec = String::from(
        "import ael\nimport ael.impl\nimport ael.ref\n\nael.Component(\"core\") {\n    title = \"Core\"\n    statement = \"Core.\"\n}\nimpl.Bind(ref.component(\"core\")) { code = [impl.glob(\"src/**\")] }\n",
    );
    for i in 0..30 {
        src.push_str(&format!("pub fn op_{i}(x: i32) -> i32 {{ x + {i} }}\n"));
        spec.push_str(&format!(
            "ael.Operation(ref.component(\"core\"), \"op_{i}\") {{ title = \"Op {i}\", statement = \"Op {i}.\" }}\nimpl.Bind(ref.component(\"core\").operation(\"op_{i}\")) {{ code = [impl.symbol(\"op_{i}\", \"src/lib.rs\")] }}\n"
        ));
    }
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .write("src/lib.rs", &src)
    .write(".ael/system.k", &spec);

    let dry_text = run(repo.root(), &["pin", "--dry-run"], false);
    assert!(dry_text.status.success());
    let dry_out = String::from_utf8_lossy(&dry_text.stdout);
    assert_eq!(
        dry_out.lines().filter(|l| l.starts_with("  - ")).count(),
        25
    );
    assert!(
        dry_out.contains("... and 5 more (use `ael pin --dry-run --json` for full delta)"),
        "{dry_out}"
    );

    let dry_json = run_json(repo.root(), &["pin", "--dry-run", "--json"], false);
    assert_eq!(dry_json["delta"]["items"].as_array().unwrap().len(), 30);

    let applied = run(repo.root(), &["pin"], false);
    assert!(applied.status.success());
    let applied_out = String::from_utf8_lossy(&applied.stdout);
    assert_eq!(
        applied_out
            .lines()
            .filter(|l| l.starts_with("  - "))
            .count(),
        25
    );
    assert!(
        applied_out.contains("... and 5 more (use `ael pin --json` for full delta)"),
        "{applied_out}"
    );
}
