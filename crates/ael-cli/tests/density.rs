use ael_testkit::TestRepo;
use std::process::Command;

fn run(args: &[&str]) -> String {
    let repo = TestRepo::new();
    repo.with_kcl_mod("store", &[]).write("store.c","void checkResult(void) {}\n").spec(
        "system.k",
        r#"import ael
import ael.ref
import ael.impl
impl.Bind(ref.component("store")) { owns=[impl.glob("store.c")], verified_by=[impl.symbol("checkResult", "store.c")] }
ael.Component("store") { title = "Store", statement = "Keeps main_loop and O_NOFOLLOW." }
ael.Operation(ref.component("store"), "main_loop") {
 title = "Loop", statement = "Reads server.aof_buf and c->mstate with CLIENT_MULTI and other_token."
 post = ["Always returns.", "Runs.", "Stops."]
}
"#,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn depth_distinguishes_members_flags_and_heuristics() {
    let text = run(&["check", "--depth"]);
    for hit in [
        "density:",
        "server.aof_buf",
        "c->mstate",
        "CLIENT_MULTI",
        "depth/prose-density",
        "depth/unqualified-universal",
    ] {
        assert!(text.contains(hit), "{text}");
    }
    assert!(!text.contains("other_token") && !text.contains("O_NOFOLLOW"));
    let all = run(&["check", "--depth", "--only", "prose", "--all-prose"]);
    assert!(all.contains("other_token") && !all.contains("depth/prose-density"));
}

#[test]
fn map_tree_and_spill() {
    let tree = run(&["map", "--no-spill"]);
    assert!(tree.contains("store [`store.c`] —") && !tree.contains("| Parent |"));
    let digest = run(&["map", "--max-lines", "1"]);
    let path = digest
        .split_whitespace()
        .find(|p| p.ends_with(".jsonl"))
        .unwrap();
    let data = std::fs::read_to_string(path).unwrap();
    assert!(!data.is_empty());
    for line in data.lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(row["summary"].is_string());
    }
}
#[test]
fn audit_invalidates_only_changed_keeps() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("store", &[]);
    let runtime = tempfile::tempdir().unwrap();
    let audit = |args: &[&str], code: i32| {
        let result = Command::new(env!("CARGO_BIN_EXE_ael"))
            .current_dir(repo.root())
            .env("AEL_NO_DAEMON", "1")
            .env("XDG_RUNTIME_DIR", runtime.path())
            .arg("audit")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(code), "{result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    let initial = r#"import ael
ael.Component("store") {title="Store", statement="Reads server.aof_buf.", description="Uses CLIENT_MULTI."}
"#;
    repo.spec("system.k", initial);
    let id = "prose:component.store:statement";
    let digest = audit(&["--max-lines", "1"], 0);
    assert!(digest.contains("TOPICS (spilled"));
    assert!(digest.contains("top: component.store (2)"), "{digest}");
    audit(&["keep", id, "--reason", "too short"], 2);
    audit(&["keep", id, "--reason", "External interface name"], 0);
    assert!(audit(&["report"], 0).contains("External interface name"));
    repo.spec(
        "system.k",
        &initial
            .replace("Reads", "Writes")
            .replace("Uses CLIENT_MULTI.", "Uses flags.")
            .replace("title=\"Store\"", "title=\"Store CLIENT_FLAG\""),
    );
    let delta = audit(&[], 0);
    assert!(
        delta.contains("-1 resolved | +1 new") && delta.contains("STALE KEEPS REOPENED (1)"),
        "{delta}"
    );
    assert!(audit(&["report"], 0).contains("OPEN (2)"));
    audit(&["reset"], 0);
    assert!(audit(&[], 0).starts_with("AUDIT #1"));
}

#[test]
fn audit_projects_linked_claims_and_qualified_purposes() {
    let repo = TestRepo::new();
    let mut spec = String::from(
        r#"import ael
import ael.ref
import ael.impl
ael.Component("store") {title="Store", statement="Owns the journal."}
impl.Bind(ref.component("store")) {owns=[impl.glob("store.c", purpose="Entry point.")]}
ael.Operation(ref.component("store"), "save") {
 title="Save",statement="Durable writes retain committed records across process restarts."
 preserves=[ref.invariant("durable")]
 post=["Every successful write survives unless the disk fails."]
}
ael.Invariant("durable") {
 title="Durability",statement="Durable writes retain committed records across process restarts."
 category="safety",scope=[ref.component("store").operation("save")]
}
impl.Bind(ref.component("store").operation("save")) {
 code=[impl.symbol("saveBuffer","store.c",purpose="saveBuffer calls sdsrange() and flushAppendOnlyFile().")]
}
"#,
    );
    for i in 0..4 {
        spec.push_str(&format!("ael.Operation(ref.component(\"store\"), \"step{i}\") {{title=\"Step\",statement=\"Writes data.\"}}\n"));
    }
    repo.with_kcl_mod("store", &[])
        .write(
            "store.c",
            "void saveBuffer(void) {}\nvoid sdsrange(void) {}\nvoid flushAppendOnlyFile(void) {}\n",
        )
        .spec("system.k", &spec);
    let runtime = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .args(["audit", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let open = json["open"].as_object().unwrap();
    assert!(
        open.contains_key("density:granular:component.store"),
        "{json}"
    );
    assert!(open.contains_key("density:dup:operation.store::save:statement:invariant.durable"));
    assert!(
        open.keys()
            .any(|id| id.starts_with("density:purpose:component.store:"))
    );
    assert!(!open.keys().any(|id| id.starts_with("density:universal:")));
    let prose = open.values().find(|f| f["topic"] == "prose").unwrap();
    assert_eq!(
        prose["detail"]["symbols"],
        serde_json::json!(["sdsrange", "flushAppendOnlyFile"])
    );
}

#[test]
fn check_digest_retains_density_and_both_confidence_tiers() {
    let digest = run(&["check", "--depth", "--max-lines", "1"]);
    assert!(
        digest.lines().any(|line| line.starts_with("density:")),
        "{digest}"
    );
    let path = digest
        .split_whitespace()
        .find(|p| p.ends_with(".jsonl"))
        .unwrap();
    let data = std::fs::read_to_string(path).unwrap();
    let records: Vec<serde_json::Value> = data
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for tier in ["indexed", "heuristic"] {
        assert!(records.iter().any(|r| r["tier"] == tier));
    }
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(std::path::Path::new(path).parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
}

#[test]
fn check_spills_individual_diagnostics_and_samples_actionable_findings() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("store", &[]).spec("system.k", r#"import ael
import ael.impl
import ael.ref
ael.Component("store") {title="Store", statement="Reads server.aof_buf."}
impl.Bind(ref.component("store")) {owns=[impl.glob("store.c"),impl.glob("test.c")],verified_by=[impl.file("test.c")]}
"#).write("store.c", "").write("test.c", "");
    for i in 0..15 {
        repo.write(&format!("extra{i}.c"), "void run(void) {}");
    }
    let runtime = tempfile::tempdir().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .env("XDG_RUNTIME_DIR", runtime.path())
        .args(["check", "--depth", "--max-lines", "1"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let digest = String::from_utf8(result.stdout).unwrap();
    for expected in [
        "bind/unowned-file: 15",
        "drift/needs-lock: 1",
        "[WARNING] drift/needs-lock:",
        "server.aof_buf",
        "ael audit",
    ] {
        assert!(digest.contains(expected), "{digest}");
    }
    assert!(!digest.contains("[ERROR] bind/unowned-file"));
    let path = digest
        .split_whitespace()
        .find(|p| p.ends_with(".jsonl"))
        .unwrap();
    let data = std::fs::read_to_string(path).unwrap();
    let rows: Vec<serde_json::Value> = data
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(rows.iter().all(|r| r["kind"] != "report"));
    let errors: Vec<_> = rows
        .iter()
        .filter(|r| r["kind"] == "bind/unowned-file")
        .collect();
    assert_eq!(errors.len(), 15);
    assert!(errors.iter().all(|r| r["tier"] == "error"
        && r["detail"]["rule"] == r["kind"]
        && r["file"] == r["detail"]["loc"]["file"]));
}

#[test]
fn audit_reuses_the_latest_scan_for_slices_and_unchanged_drafts() {
    let repo = TestRepo::new();
    let runtime = tempfile::tempdir().unwrap();
    let draft = r#"import ael
ael.Component("store") { title = "Store", statement = "Uses server.aof_buf." }
"#;
    repo.with_kcl_mod("store", &[]).spec("system.k", draft);
    let audit = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_ael"))
            .current_dir(repo.root())
            .env("AEL_NO_DAEMON", "1")
            .env("XDG_RUNTIME_DIR", runtime.path())
            .arg("audit")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(audit(&[]).starts_with("AUDIT #1 |"));
    let log = std::fs::read_dir(runtime.path().join("ael"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .join("audit/events.jsonl");
    let first = std::fs::read_to_string(&log).unwrap();
    assert_eq!(first.lines().count(), 1);
    repo.spec("system.k", &draft.replace("aof_buf", "other_buf"));
    for args in [
        ["--only", "prose"],
        ["--kind", "component"],
        ["--component", "store"],
    ] {
        assert!(audit(&args).contains("server.aof_buf"));
    }
    assert!(!audit(&["--file", "test.c"]).contains("server.aof_buf"));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), first);
    repo.spec("system.k", draft);
    assert!(audit(&[]).starts_with("AUDIT #1 (unchanged) |"));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), first);
    repo.spec("system.k", &draft.replace("aof_buf", "other_buf"));
    assert!(audit(&[]).starts_with("AUDIT #2 |"));
    assert!(audit(&["--only", "prose"]).contains("server.other_buf"));
    assert!(audit(&[]).starts_with("AUDIT #2 (unchanged) |"));
    assert_eq!(std::fs::read_to_string(log).unwrap().lines().count(), 2);
}
