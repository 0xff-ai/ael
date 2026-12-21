use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use ael_testkit::TestRepo;
use serde_json::Value;

fn run(cwd: &Path, args: &[&str], daemon: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    if daemon {
        cmd.env_remove("AEL_NO_DAEMON");
    } else {
        cmd.env("AEL_NO_DAEMON", "1");
    }
    cmd.current_dir(cwd)
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .output()
        .unwrap()
}

fn run_json(cwd: &Path, args: &[&str], daemon: bool) -> Value {
    let out = run(cwd, args, daemon);
    assert!(
        out.status.success(),
        "command {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON stdout")
}

fn kcl(body: &str) -> String {
    format!("import ael\nimport ael.impl\nimport ael.ref\n\n{body}")
}

fn contract_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"contract_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write(
        "src/lib.rs",
        "pub mod consumer;\n\npub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { 2 }\npub fn unanchored() -> i32 { 3 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn test_alpha() { assert_eq!(super::alpha(), 1); }\n}\n",
    )
    .write(
        "src/consumer.rs",
        "use crate::alpha;\n\npub fn use_alpha() -> i32 { alpha() }\n",
    )
    .with_kcl_mod("contract_demo", &[])
    .spec(
        "system.k",
        &kcl(r#"
ael.Component("core") {
    title = "Core"
    statement = "Core module."
}

ael.Requirement("req_alpha") {
    title = "Alpha works"
    statement = "Alpha returns one."
}

ael.Invariant("inv_core") {
    title = "Core invariant"
    statement = "Core stays safe."
    scope = [ref.component("core")]
}

ael.Decision("dec_alpha") {
    title = "Use one"
    statement = "Alpha must return one."
    rationale = "Fixture decision."
    affects = [ref.component("core")]
}

ael.Operation(ref.component("core"), "alpha") {
    title = "Alpha"
    statement = "Returns one."
    satisfies = [ref.requirement("req_alpha")]
    preserves = [ref.invariant("inv_core")]
}

impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("req_alpha")) {
    verifiers = [impl.symbol("test_alpha")]
}
impl.Bind(ref.invariant("inv_core")) {
    verifiers = [impl.symbol("test_alpha")]
}
impl.Bind(ref.component("core").operation("alpha")) {
    code = [impl.symbol("alpha", file = "src/lib.rs")]
    verifiers = [impl.symbol("test_alpha")]
}
"#),
    );
    repo.commit("baseline");
    repo
}

#[test]
fn contract_symbol_targets_preserve_identity_obligations_decisions_and_importers() {
    let repo = contract_repo();
    let batch = run_json(
        repo.root(),
        &["contract", "src/lib.rs#alpha", "src/lib.rs#beta", "--json"],
        false,
    );
    let items = batch["items"].as_array().unwrap();
    assert_eq!(
        items.len(),
        2,
        "both (path, symbol) targets returned: {batch}"
    );
    // Canonical symbol identity is preserved independently per item.
    let file0 = items[0]["file"].as_str().unwrap();
    let file1 = items[1]["file"].as_str().unwrap();
    assert!(file0.starts_with("src/lib.rs#") && file0.ends_with("::alpha"));
    assert!(file1.starts_with("src/lib.rs#") && file1.ends_with("::beta"));
    assert_ne!(file0, file1);

    let alpha = &items[0]["contract"];
    let alpha_focus = &alpha["target_symbol"];
    assert_eq!(alpha_focus["file"], "src/lib.rs");
    assert_eq!(alpha_focus["symbol"], "crate::alpha");
    assert_eq!(alpha_focus["owners"], serde_json::json!(["component.core"]));
    assert_eq!(
        alpha_focus["direct_entities"],
        serde_json::json!(["operation.core::alpha"])
    );
    let verifiers = alpha_focus["direct_verifiers"].as_array().unwrap();
    assert!(
        verifiers
            .iter()
            .any(|v| v["entity"] == "operation.core::alpha" && v["target"] == "test_alpha")
    );
    let importers = &alpha_focus["observed_importers"];
    assert!(
        importers["production_count"].as_u64().unwrap() >= 1,
        "expected production importer: {importers}"
    );
    assert!(
        importers["samples"]
            .as_array()
            .unwrap()
            .iter()
            .any(|sample| sample.as_str().unwrap().starts_with("src/consumer.rs:")),
        "expected consumer sample: {importers}"
    );
    assert!(
        importers["note"]
            .as_str()
            .unwrap()
            .contains("Import-level only")
    );

    // Governing decisions are inline with title + statement.
    let decisions = alpha["decisions"].as_array().unwrap();
    let decision = decisions
        .iter()
        .find(|d| d["entity"] == "decision.dec_alpha")
        .expect("governing decision present");
    assert_eq!(decision["title"], "Use one");
    assert_eq!(decision["statement"], "Alpha must return one.");

    // Unanchored symbol still preserves file/component obligations and decision scope.
    let beta = &items[1]["contract"];
    let beta_focus = &beta["target_symbol"];
    assert_eq!(beta_focus["symbol"], "crate::beta");
    assert_eq!(beta_focus["owners"], serde_json::json!(["component.core"]));
    assert!(
        beta_focus.get("direct_entities").is_none(),
        "unanchored beta has no direct entity: {beta_focus}"
    );
    assert!(
        beta["invariants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["entity"] == "invariant.inv_core")
    );
    assert!(
        beta["decisions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["entity"] == "decision.dec_alpha"
                && d["title"] == "Use one"
                && d["statement"] == "Alpha must return one.")
    );
}

#[test]
fn contract_symbol_test_target_surfaces_verified_claims_and_exit_precedence() {
    let repo = contract_repo();
    let batch = run_json(
        repo.root(),
        &["contract", "--symbol", "test_alpha", "--json"],
        false,
    );
    let items = batch["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let focus = &items[0]["contract"]["target_symbol"];
    assert_eq!(focus["is_test_entry"], true);
    let entities = focus["direct_entities"].as_array().unwrap();
    assert!(entities.iter().any(|e| e == "requirement.req_alpha"));
    assert!(entities.iter().any(|e| e == "operation.core::alpha"));
    assert!(entities.iter().any(|e| e == "invariant.inv_core"));
    let verifiers = focus["direct_verifiers"].as_array().unwrap();
    assert!(
        verifiers
            .iter()
            .any(|v| v["entity"] == "requirement.req_alpha" && v["target"] == "test_alpha")
    );

    // Single-target unknown and ambiguous lookups exit 2 with qualified alternatives.
    let unknown = run(
        repo.root(),
        &["contract", "--symbol", "no_such_symbol"],
        false,
    );
    assert_eq!(unknown.status.code(), Some(2), "{unknown:?}");
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("no symbol matches"));

    let amb_repo = TestRepo::new();
    amb_repo
        .write(
            "Cargo.toml",
            "[package]\nname = \"amb\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("src/lib.rs", "pub mod dup_a;\npub mod dup_b;\n")
        .write("src/dup_a.rs", "pub fn collide() -> i32 { 1 }\n")
        .write("src/dup_b.rs", "pub fn collide() -> i32 { 2 }\n")
        .with_kcl_mod("amb", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("amb") { title = "Amb", statement = "Ambiguous fixture." }
impl.Bind(ref.component("amb")) { code = [impl.glob("src/**")] }
"#),
        );
    let ambiguous = run(amb_repo.root(), &["contract", "--symbol", "collide"], false);
    assert_eq!(ambiguous.status.code(), Some(2), "{ambiguous:?}");
    let stderr = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(
        stderr.contains("src/dup_a.rs#collide") && stderr.contains("src/dup_b.rs#collide"),
        "expected qualified alternatives: {stderr}"
    );

    // Multi-target batch records per-item errors and exits 4 while returning valid items.
    let batch = run(
        amb_repo.root(),
        &["contract", "src/lib.rs", "--symbol", "collide", "--json"],
        false,
    );
    assert_eq!(batch.status.code(), Some(4), "{batch:?}");
    let wire: Value = serde_json::from_slice(&batch.stdout).unwrap();
    assert_eq!(wire["items"][0]["status"], "ok");
    assert_eq!(wire["items"][1]["status"], "error");
    assert_eq!(wire["items"][1]["error"]["code"], "ambiguous_target");
    assert!(
        wire["items"][1]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("src/dup_a.rs#collide")
    );

    let bad_batch = run(
        amb_repo.root(),
        &["contract", "src/lib.rs", "--symbol", "missing", "--json"],
        false,
    );
    assert_eq!(bad_batch.status.code(), Some(4), "{bad_batch:?}");
    let wire: Value = serde_json::from_slice(&bad_batch.stdout).unwrap();
    assert_eq!(wire["items"][0]["status"], "ok");
    assert_eq!(wire["items"][1]["error"]["code"], "unknown_target");
}

fn impact_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"impact_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write(
        "src/lib.rs",
        "pub mod app;\npub mod other;\npub mod storage;\npub mod util;\n",
    )
    .write("src/storage.rs", "pub fn read_secret() -> i32 { 1 }\n")
    .write("src/util.rs", "pub fn helper() -> i32 { 7 }\n")
    .write("src/app.rs", "pub fn handle() -> i32 { 2 }\n")
    .write("src/app/extra.rs", "pub fn extra() -> i32 { 5 }\n")
    .write("src/other.rs", "pub fn work() -> i32 { 9 }\n")
    .write(
        "tests/handle.rs",
        "use impact_demo::app::handle;\n\n#[test]\nfn test_handle() { assert_eq!(handle(), 2); }\n",
    )
    .with_kcl_mod("impact_demo", &[])
    .spec(
        "system.k",
        &kcl(r#"
ael.Component("app") {
    title = "App"
    statement = "Handles requests."
    uses = [ref.component("util")]
    forbids = [ref.component("storage")]
}
ael.Component("storage") { title = "Storage", statement = "Stores records." }
ael.Component("util") { title = "Util", statement = "Shared helpers." }
ael.Component("other") { title = "Other", statement = "Unrelated component." }

ael.Requirement("req_handle") {
    title = "Handle requests"
    statement = "Requests are handled."
}
ael.Requirement("req_other") {
    title = "Other work"
    statement = "Other component works."
}
ael.Invariant("inv_app") {
    title = "App invariant"
    statement = "App stays isolated."
    scope = [ref.component("app")]
}

ael.Operation(ref.component("app"), "handle") {
    title = "Handle"
    statement = "Handles one request."
    satisfies = [ref.requirement("req_handle")]
    preserves = [ref.invariant("inv_app")]
}
ael.Operation(ref.component("other"), "work") {
    title = "Work"
    statement = "Does other work."
    satisfies = [ref.requirement("req_other")]
}

impl.Bind(ref.component("app")) {
    code = [impl.file("src/app.rs"), impl.glob("src/app/**")]
}
impl.Bind(ref.component("storage")) { code = [impl.file("src/storage.rs")] }
impl.Bind(ref.component("util")) { code = [impl.file("src/util.rs")] }
impl.Bind(ref.component("other")) { code = [impl.file("src/other.rs")] }

impl.Bind(ref.requirement("req_handle")) {
    verifiers = [impl.symbol("test_handle")]
}
impl.Bind(ref.requirement("req_other")) {
    verifiers = [impl.symbol("test_other")]
}
impl.Bind(ref.component("app").operation("handle")) {
    code = [impl.symbol("handle", file = "src/app.rs")]
    verifiers = [impl.symbol("test_handle")]
}
impl.Bind(ref.component("other").operation("work")) {
    code = [impl.symbol("work", file = "src/other.rs")]
    verifiers = [impl.symbol("test_other")]
}
"#),
    );
    repo.commit("baseline");
    repo
}

fn symbol_row<'a>(report: &'a Value, suffix: &str) -> &'a Value {
    report["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["symbol"].as_str().unwrap().ends_with(suffix))
        .unwrap_or_else(|| panic!("missing symbol `{suffix}` in {report:#}"))
}

#[test]
fn diff_impact_distinguishes_body_signature_deleted_and_verifier_only_edits() {
    let repo = impact_repo();
    // Body-only edit.
    repo.write("src/app.rs", "pub fn handle() -> i32 { 22 }\n");
    let body = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let row = symbol_row(&body, "::handle");
    assert_eq!(row["change"], "body_changed");
    assert_eq!(row["signature_changed"], false);
    assert_eq!(row["body_changed"], true);
    assert!(
        row["direct_obligations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|chain| chain["target"] == "operation.app::handle")
    );
    assert!(
        row["direct_obligations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|chain| chain["edges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|edge| edge["origin"] == "declared_satisfies"
                    && edge["target"] == "requirement.req_handle"))
    );

    // AST-normalized signature change.
    repo.write("src/app.rs", "pub fn handle(x: i32) -> i32 { x + 22 }\n");
    let sig = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let row = symbol_row(&sig, "::handle");
    assert_eq!(row["change"], "signature_changed");
    assert_eq!(row["signature_changed"], true);

    // Deleted anchored declaration still surfaces obligations from the before snapshot.
    repo.write("src/app.rs", "");
    let deleted = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let row = symbol_row(&deleted, "::handle");
    assert_eq!(row["change"], "deleted");
    assert!(
        row["direct_obligations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|chain| chain["target"] == "operation.app::handle")
    );
    assert_eq!(deleted["has_broken_anchors"], true);

    // Verifier-only test edit surfaces the claims it verifies.
    repo.git(&["checkout", "--", "src/app.rs"]);
    repo.write(
        "tests/handle.rs",
        "use impact_demo::app::handle;\n\n#[test]\nfn test_handle() { assert_eq!(handle(), 2); assert!(true); }\n",
    );
    let verifier = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let row = symbol_row(&verifier, "::test_handle");
    let direct = row["direct_obligations"].as_array().unwrap();
    assert!(
        direct
            .iter()
            .any(|chain| chain["target"] == "requirement.req_handle"),
        "expected verified requirement: {direct:#?}"
    );
    assert!(
        direct
            .iter()
            .any(|chain| chain["target"] == "operation.app::handle"),
        "expected verified operation: {direct:#?}"
    );
    assert!(direct.iter().any(|chain| {
        chain["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| edge["origin"] == "declared_verifier")
    }));
}

#[test]
fn diff_impact_renames_path_filters_import_edges_and_fail_on_breaking_isolation() {
    let repo = impact_repo();
    // Git rename detection in the working tree.
    repo.git(&["mv", "src/app/extra.rs", "src/app/renamed.rs"]);
    let renamed = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let file = renamed["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "src/app/renamed.rs")
        .unwrap_or_else(|| panic!("missing rename row: {renamed:#}"));
    assert_eq!(file["status"], "renamed");
    assert_eq!(file["old_path"], "src/app/extra.rs");
    assert_eq!(file["class"], "owned");

    // Repeatable --path filtering (and single path filtering).
    repo.git(&["reset", "--hard", "HEAD"]);
    repo.write("src/app.rs", "pub fn handle() -> i32 { 22 }\n");
    repo.write("src/other.rs", "pub fn work() -> i32 { 99 }\n");
    let one = run_json(
        repo.root(),
        &["diff", "--impact", "--path", "src/app.rs", "--json"],
        false,
    );
    let files = one["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["path"], "src/app.rs");
    let both = run_json(
        repo.root(),
        &[
            "diff",
            "--impact",
            "--path",
            "src/app.rs",
            "--path",
            "src/other.rs",
            "--json",
        ],
        false,
    );
    assert_eq!(both["files"].as_array().unwrap().len(), 2);

    // Added forbidden import edge vs allowed edge.
    repo.git(&["checkout", "--", "src/app.rs", "src/other.rs"]);
    repo.write(
        "src/app.rs",
        "use crate::storage::read_secret;\nuse crate::util::helper;\n\npub fn handle() -> i32 { read_secret() + helper() }\n",
    );
    let edges = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let added = edges["added_import_edges"].as_array().unwrap();
    assert!(
        added.iter().any(|edge| edge["from"] == "component.app"
            && edge["to"] == "component.storage"
            && edge["declared_status"] == "forbidden"),
        "expected forbidden app -> storage edge: {added:#?}"
    );
    assert!(
        added.iter().any(|edge| edge["from"] == "component.app"
            && edge["to"] == "component.util"
            && edge["declared_status"] == "allowed_uses"),
        "expected allowed app -> util edge: {added:#?}"
    );
    assert_eq!(edges["has_forbidden_edge_additions"], true);
    assert_eq!(edges["has_breaking_changes"], true);
    let failing = run(
        repo.root(),
        &["diff", "--impact", "--fail-on-breaking"],
        false,
    );
    assert_eq!(failing.status.code(), Some(1), "{failing:?}");

    // Unmodeled changes alone never trip --fail-on-breaking.
    repo.git(&["checkout", "--", "src/app.rs"]);
    repo.write("src/unowned.rs", "pub fn loose() -> i32 { 1 }\n");
    let unowned = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert!(
        unowned["unmodeled_changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["file"] == "src/unowned.rs" && row["kind"] == "unowned_file")
    );
    let advisory = run(
        repo.root(),
        &["diff", "--impact", "--fail-on-breaking"],
        false,
    );
    assert_eq!(advisory.status.code(), Some(0), "{advisory:?}");
}

#[test]
fn diff_impact_handles_all_four_spec_states_gracefully() {
    // 1. No .ael at either side (cold start).
    let mut cold = TestRepo::new();
    cold.write(
        "Cargo.toml",
        "[package]\nname = \"cold\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
    cold.commit("baseline");
    cold.write("src/lib.rs", "pub fn alpha() -> i32 { 2 }\n");
    let report = run_json(cold.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(report["honesty"]["spec_state"]["state"], "none");
    assert!(
        report["unmodeled_changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["kind"] == "no_spec")
    );
    assert_eq!(report["has_breaking_changes"], false);
    let advisory = run(
        cold.root(),
        &["diff", "--impact", "--fail-on-breaking"],
        false,
    );
    assert_eq!(advisory.status.code(), Some(0), "{advisory:?}");

    // 2. .ael added on head.
    let mut added = TestRepo::new();
    added
        .write(
            "Cargo.toml",
            "[package]\nname = \"added\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
    added.commit("baseline");
    added.with_kcl_mod("added", &[]).spec(
        "system.k",
        &kcl(r#"
ael.Component("core") { title = "Core", statement = "Core module." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
"#),
    );
    added.write("src/lib.rs", "pub fn alpha() -> i32 { 2 }\n");
    let report = run_json(added.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(report["honesty"]["spec_state"]["state"], "added");

    // 3. .ael removed on head.
    let mut removed = TestRepo::new();
    removed
        .write(
            "Cargo.toml",
            "[package]\nname = \"removed\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
    removed.with_kcl_mod("removed", &[]).spec(
        "system.k",
        &kcl(r#"
ael.Component("core") { title = "Core", statement = "Core module." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
"#),
    );
    removed.commit("baseline");
    fs::remove_dir_all(removed.root().join(".ael")).unwrap();
    removed.write("src/lib.rs", "pub fn alpha() -> i32 { 2 }\n");
    let report = run_json(removed.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(report["honesty"]["spec_state"]["state"], "removed");

    // 4. Partial compile error degrades gracefully and reports errors explicitly.
    let partial = impact_repo();
    partial.write("src/app.rs", "pub fn handle() -> i32 { 22 }\n");
    partial.spec(
        "broken/bad.k",
        "import ael\nael.Component(\"broken\") { unknown_field = true }\n",
    );
    let report = run_json(partial.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(report["honesty"]["spec_state"]["state"], "partial_compile");
    assert!(
        !report["honesty"]["spec_state"]["head_errors"]
            .as_array()
            .unwrap()
            .is_empty(),
        "expected explicit compile errors: {report:#}"
    );
    assert!(!report["symbols"].as_array().unwrap().is_empty());
}

#[test]
fn vet_changed_filters_touched_obligations_for_prod_and_verifier_edits() {
    let repo = impact_repo();
    // Production anchor edit touches only handle-related obligations.
    repo.write("src/app.rs", "pub fn handle() -> i32 { 22 }\n");
    let report = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let ids: Vec<&str> = items
        .iter()
        .map(|row| row["entity"]["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"req_handle"), "{ids:?}");
    assert!(ids.contains(&"app::handle"), "{ids:?}");
    assert!(
        !ids.contains(&"req_other"),
        "unrelated obligation must be filtered: {ids:?}"
    );
    assert!(
        !ids.contains(&"other::work"),
        "unrelated operation must be filtered: {ids:?}"
    );

    // Verifier-only test edit touches the verified claims only.
    repo.git(&["checkout", "--", "src/app.rs"]);
    repo.write(
        "tests/handle.rs",
        "use impact_demo::app::handle;\n\n#[test]\nfn test_handle() { assert_eq!(handle(), 2); assert!(true); }\n",
    );
    let report = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ],
        false,
    );
    let items = report["obligations"]["items"].as_array().unwrap();
    let ids: Vec<&str> = items
        .iter()
        .map(|row| row["entity"]["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"req_handle"), "{ids:?}");
    assert!(ids.contains(&"app::handle"), "{ids:?}");
    assert!(!ids.contains(&"req_other"), "{ids:?}");
}

struct DaemonGuard<'a>(&'a Path);

impl Drop for DaemonGuard<'_> {
    fn drop(&mut self) {
        let _ = run(self.0, &["serve", "--stop"], true);
    }
}

#[test]
fn slice_d_uds_daemon_parity_matches_local_mode() {
    let repo = contract_repo();
    // Working-tree edit so diff --impact and vet --changed both have content.
    repo.write(
        "src/lib.rs",
        "pub mod consumer;\n\npub fn alpha() -> i32 { 42 }\npub fn beta() -> i32 { 2 }\npub fn unanchored() -> i32 { 3 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn test_alpha() { assert_eq!(super::alpha(), 42); }\n}\n",
    );
    let _guard = DaemonGuard(repo.root());
    // Prime the daemon and prove the UDS socket is actually serving (not silent local fallback).
    let primed = run_json(
        repo.root(),
        &["contract", "src/lib.rs#alpha", "--json"],
        true,
    );
    let status = run_json(repo.root(), &["serve", "--status", "--json"], true);
    assert_eq!(status["running"], true, "daemon must be running: {status}");
    assert!(
        status["pid"].as_u64().is_some(),
        "daemon must expose a live pid: {status}"
    );
    let socket = status["socket"].as_str().expect("daemon socket path");
    assert!(
        Path::new(socket).exists(),
        "daemon UDS socket must exist: {socket}"
    );
    let local_primed = run_json(
        repo.root(),
        &["contract", "src/lib.rs#alpha", "--json"],
        false,
    );
    assert_eq!(local_primed, primed);
    for args in [
        &["contract", "src/lib.rs#alpha", "--json"][..],
        &["diff", "--impact", "--json"][..],
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ][..],
    ] {
        let local = run_json(repo.root(), args, false);
        let daemon = run_json(repo.root(), args, true);
        assert_eq!(local, daemon, "daemon parity mismatch for {args:?}");
    }
}

fn run_with_env(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    cmd.env("AEL_NO_DAEMON", "1")
        .current_dir(cwd)
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        );
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.args(args).output().unwrap()
}

fn run_json_with_env(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Value {
    let out = run_with_env(cwd, args, envs);
    assert!(
        out.status.success(),
        "command {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON stdout")
}

fn run_required_daemon(cwd: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    cmd.env_remove("AEL_NO_DAEMON")
        .env("AEL_REQUIRE_DAEMON", "1")
        .current_dir(cwd)
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .output()
        .unwrap()
}

fn run_json_required_daemon(cwd: &Path, args: &[&str]) -> Value {
    let out = run_required_daemon(cwd, args);
    assert!(
        out.status.success(),
        "daemon command {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON stdout")
}

#[test]
fn slice_d_falsifier_moved_declaration_with_updated_binding_is_not_breaking() {
    let repo = impact_repo();
    repo.write("src/app.rs", "");
    repo.write("src/app/moved.rs", "pub fn handle() -> i32 { 2 }\n");
    let spec = fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    let updated = spec.replace(
        "code = [impl.symbol(\"handle\", file = \"src/app.rs\")]",
        "code = [impl.symbol(\"handle\", file = \"src/app/moved.rs\")]",
    );
    assert_ne!(spec, updated);
    repo.write(".ael/system.k", &updated);
    let out = run(
        repo.root(),
        &["diff", "--impact", "--fail-on-breaking"],
        false,
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "moved declaration with updated binding must pass: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(report["has_broken_anchors"], false, "{report:#}");
    assert_eq!(report["has_breaking_changes"], false, "{report:#}");
}

#[test]
fn slice_d_falsifier_deleted_verifier_file_is_breaking() {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"proof_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n")
    .write("proofs/check.txt", "proof\n")
    .with_kcl_mod("proof_demo", &[])
    .spec(
        "system.k",
        &kcl(r#"
ael.Component("core") {
    title = "Core"
    statement = "Core module."
}
ael.Requirement("req_alpha") {
    title = "Alpha"
    statement = "Alpha holds."
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("req_alpha")) {
    verifiers = [impl.file("proofs/check.txt")]
}
"#),
    );
    repo.commit("baseline");
    repo.remove("proofs/check.txt");
    let out = run(
        repo.root(),
        &["diff", "--impact", "--fail-on-breaking"],
        false,
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(report["has_broken_anchors"], true, "{report:#}");
    assert_eq!(report["has_breaking_changes"], true, "{report:#}");
}

#[test]
fn slice_d_falsifier_rename_outside_component_glob_is_unmodeled() {
    let repo = impact_repo();
    let content = fs::read_to_string(repo.path("src/app/extra.rs")).unwrap();
    fs::create_dir_all(repo.path("src/elsewhere")).unwrap();
    repo.write("src/elsewhere/extra.rs", &content);
    repo.remove("src/app/extra.rs");
    let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let row = report["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "src/elsewhere/extra.rs")
        .unwrap_or_else(|| panic!("missing renamed row: {report:#}"));
    assert_eq!(row["status"], "renamed", "{row:#}");
    assert_eq!(row["class"], "unmodeled", "{row:#}");
    assert!(
        row.get("owners")
            .is_none_or(|owners| owners.as_array().is_none_or(Vec::is_empty)),
        "renamed file outside glob must have no head owners: {row:#}"
    );
    assert!(
        report["unmodeled_changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["file"] == "src/elsewhere/extra.rs" && r["kind"] == "unowned_file"),
        "{report:#}"
    );
}

#[test]
fn slice_d_falsifier_inline_test_edit_surfaces_in_vet_changed_and_impact() {
    let repo = contract_repo();
    repo.write(
        "src/lib.rs",
        "pub mod consumer;\n\npub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { 2 }\npub fn unanchored() -> i32 { 3 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn test_alpha() { assert_eq!(super::alpha(), 1); assert!(true); }\n}\n",
    );
    let impact = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let row = symbol_row(&impact, "::test_alpha");
    let targets: Vec<&str> = row["direct_obligations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|chain| chain["target"].as_str())
        .collect();
    assert!(targets.contains(&"requirement.req_alpha"), "{row:#}");
    assert!(targets.contains(&"operation.core::alpha"), "{row:#}");

    let vet = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ],
        false,
    );
    let ids: Vec<&str> = vet["obligations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["entity"]["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"req_alpha"), "{ids:?}");
    assert!(ids.contains(&"core::alpha"), "{ids:?}");
}

#[test]
fn slice_d_falsifier_signature_only_edit_is_not_body_changed() {
    let repo = impact_repo();
    repo.write("src/app.rs", "pub fn handle(_x: i32) -> i32 { 2 }\n");
    let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let row = symbol_row(&report, "::handle");
    assert_eq!(row["change"], "signature_changed", "{row:#}");
    assert_eq!(row["signature_changed"], true, "{row:#}");
    assert_eq!(row["body_changed"], false, "{row:#}");
}

#[test]
fn slice_d_falsifier_java_overload_edit_preserves_multiplicity() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("overload_demo", &[]);
    repo.write(
        ".ael/kcl.mod",
        "[package]\nname = \"overload_demo\"\nversion = \"0.1.0\"\n\n[ael]\nexperimental = [\"lang:java\"]\n",
    );
    repo.write(
        "src/Overloads.java",
        "package app;\npublic class Overloads {\n    public static int pick(int x) { return x; }\n    public static String pick(String s) { return s; }\n}\n",
    );
    repo.spec(
        "system.k",
        &kcl(r#"
ael.Component("app") {
    title = "App"
    statement = "Java app."
}
impl.Bind(ref.component("app")) { code = [impl.glob("src/**")] }
"#),
    );
    repo.commit("baseline");
    repo.write(
        "src/Overloads.java",
        "package app;\npublic class Overloads {\n    public static int pick(int x) { return x + 1; }\n    public static String pick(String s) { return s; }\n}\n",
    );
    let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let picks: Vec<&Value> = report["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["symbol"].as_str().unwrap().contains("pick"))
        .collect();
    assert_eq!(
        picks.len(),
        1,
        "overload edit must produce one row: {report:#}"
    );
    assert_eq!(picks[0]["change"], "body_changed", "{report:#}");
    assert_eq!(picks[0]["lines"], serde_json::json!([3, 3]), "{report:#}");
}

#[test]
fn slice_d_falsifier_waived_forbidden_edge_and_redirected_consumer_surface() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("barrel_demo", &[]);
    repo.write(
        "src/helper.ts",
        "export function value(): number { return 1; }\n",
    );
    repo.write(
        "src/storage/one.ts",
        "export function value(): number { return 2; }\n",
    );
    repo.write("src/barrel.ts", "export { value } from './helper';\n");
    repo.write(
        "src/app.ts",
        "import { value } from './barrel';\nexport function run(): number { return value(); }\n",
    );
    repo.spec(
        "system.k",
        &kcl(r#"
ael.Component("app") {
    title = "App"
    statement = "App."
    uses = [ref.component("util")]
    forbids = [ref.component("storage")]
}
ael.Component("util") { title = "Util", statement = "Util." }
ael.Component("storage") { title = "Storage", statement = "Storage." }
impl.Bind(ref.component("app")) { code = [impl.file("src/app.ts")] }
impl.Bind(ref.component("util")) {
    code = [impl.file("src/barrel.ts"), impl.file("src/helper.ts")]
}
impl.Bind(ref.component("storage")) { code = [impl.file("src/storage/one.ts")] }
"#),
    );
    repo.commit("baseline");
    repo.write("src/barrel.ts", "export { value } from './storage/one';\n");
    repo.spec(
        "changes/waive_arch.k",
        "import ael.change\nimport ael.ref\n\nchange.Change(\"waive_arch\") {\n    title = \"Waive arch\"\n    statement = \"Temporary waiver.\"\n    rationale = \"Test waiver.\"\n    base = \"HEAD\"\n    waivers = [\n        change.Waiver {\n            rule = \"arch/forbidden-dep\"\n            scope = [ref.component(\"app\")]\n            reason = \"Test waiver\"\n        }\n    ]\n}\n",
    );
    let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let added = report["added_import_edges"].as_array().unwrap();
    let waived = added
        .iter()
        .find(|edge| {
            edge["from"] == "component.app"
                && edge["to"] == "component.storage"
                && edge["declared_status"] == "waived"
        })
        .unwrap_or_else(|| panic!("expected waived app -> storage edge: {report:#}"));
    assert!(
        waived["samples"]
            .as_array()
            .unwrap()
            .iter()
            .any(|sample| sample.as_str().unwrap().starts_with("src/app.ts:")),
        "unchanged redirected consumer must surface: {waived:#}"
    );
    assert_eq!(report["has_forbidden_edge_additions"], false, "{report:#}");
    assert_eq!(report["has_breaking_changes"], false, "{report:#}");
    assert!(
        !report["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["path"] == "src/app.ts"),
        "consumer file itself is unchanged: {report:#}"
    );
    let gate = run(
        repo.root(),
        &["diff", "--impact", "--fail-on-breaking"],
        false,
    );
    assert_eq!(gate.status.code(), Some(0), "{gate:?}");
}

#[test]
fn slice_d_falsifier_binding_only_edit_touches_only_its_entity() {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"binding_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write("src/lib.rs", "pub mod alpha;\npub mod other;\n")
    .write("src/alpha.rs", "pub fn alpha() -> i32 { 1 }\n")
    .write("src/other.rs", "pub fn beta() -> i32 { 2 }\n")
    .write(
        "tests/alpha.rs",
        "use binding_demo::alpha::alpha;\n#[test]\nfn test_alpha() { assert_eq!(alpha(), 1); }\n",
    )
    .write(
        "tests/beta.rs",
        "use binding_demo::other::beta;\n#[test]\nfn test_beta() { assert_eq!(beta(), 2); }\n",
    )
    .with_kcl_mod("binding_demo", &[])
    .spec(
        "system.k",
        &kcl(r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Component("other") { title = "Other", statement = "Other." }
ael.Requirement("req_alpha") { title = "Alpha", statement = "Alpha works." }
ael.Requirement("req_beta") { title = "Beta", statement = "Beta works." }
ael.Operation(ref.component("core"), "alpha") {
    title = "Alpha"
    statement = "Alpha op."
    satisfies = [ref.requirement("req_alpha")]
}
ael.Operation(ref.component("other"), "beta") {
    title = "Beta"
    statement = "Beta op."
    satisfies = [ref.requirement("req_beta")]
}
"#),
    )
    .spec(
        "bindings.k",
        &kcl(r#"
impl.Bind(ref.component("core")) { code = [impl.file("src/alpha.rs")] }
impl.Bind(ref.component("other")) { code = [impl.file("src/other.rs")] }
impl.Bind(ref.requirement("req_alpha")) {
    verifiers = [impl.symbol("test_alpha")]
}
impl.Bind(ref.requirement("req_beta")) {
    verifiers = [impl.symbol("test_beta")]
}
"#),
    );
    repo.commit("baseline");
    let bindings = fs::read_to_string(repo.path(".ael/bindings.k")).unwrap();
    let updated = bindings.replace(
        "verifiers = [impl.symbol(\"test_alpha\")]",
        "verifiers = [impl.symbol(\"test_alpha\"), impl.file(\"tests/alpha.rs\")]",
    );
    assert_ne!(bindings, updated);
    repo.write(".ael/bindings.k", &updated);
    let report = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ],
        false,
    );
    let ids: Vec<&str> = report["obligations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["entity"]["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"req_alpha"), "{ids:?}");
    assert!(
        !ids.contains(&"req_beta"),
        "untouched sibling binding leaked: {ids:?}"
    );
    assert!(
        !ids.contains(&"other::beta"),
        "untouched sibling operation leaked: {ids:?}"
    );
}

#[test]
fn slice_d_falsifier_ael_base_env_does_not_break_plain_vet() {
    let repo = contract_repo();
    let report = run_json_with_env(repo.root(), &["vet", "--json"], &[("AEL_BASE", "HEAD")]);
    assert!(
        report.is_object(),
        "vet JSON must succeed with AEL_BASE set: {report:#}"
    );
}

#[test]
fn slice_d_falsifier_committed_revision_matches_worktree_and_daemon_parity() {
    let mut repo = impact_repo();
    let rev1 = repo.commit("baseline copy");
    repo.write("src/app.rs", "pub fn handle() -> i32 { 22 }\n");
    let rev2 = repo.commit("edit handle");
    let committed = run_json(
        repo.root(),
        &["diff", "--base", &rev1, &rev2, "--impact", "--json"],
        false,
    );
    repo.git(&["reset", "--soft", &rev1]);
    let worktree = run_json(
        repo.root(),
        &["diff", "--base", &rev1, "--impact", "--json"],
        false,
    );
    let mut committed_cmp = committed.clone();
    let mut worktree_cmp = worktree.clone();
    committed_cmp.as_object_mut().unwrap().remove("head");
    worktree_cmp.as_object_mut().unwrap().remove("head");
    assert_eq!(
        committed_cmp, worktree_cmp,
        "committed revision impact must match equivalent worktree edit"
    );

    let guard = DaemonGuard(repo.root());
    let local = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let daemon = run_json_required_daemon(repo.root(), &["diff", "--impact", "--json"]);
    assert_eq!(local, daemon, "AEL_REQUIRE_DAEMON=1 parity mismatch");
    let status = run_json(repo.root(), &["serve", "--status", "--json"], true);
    assert_eq!(
        status["running"], true,
        "required daemon must be live: {status}"
    );
    let local_vet = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ],
        false,
    );
    let daemon_vet = run_json_required_daemon(
        repo.root(),
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ],
    );
    assert_eq!(local_vet, daemon_vet, "required daemon vet parity mismatch");
    drop(guard);
    let stopped = run(repo.root(), &["serve", "--status", "--json"], true);
    let stopped_json: Value = serde_json::from_slice(&stopped.stdout).unwrap();
    assert_eq!(
        stopped_json["running"], false,
        "daemon must be stopped: {stopped_json}"
    );
}

#[test]
fn slice_d_falsifier_empty_ael_manifest_only_is_not_both_compiled_and_keeps_settings() {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"empty_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n")
    .write("src/generated/gen.rs", "pub fn gen() -> i32 { 1 }\n")
    .with_kcl_mod("empty_demo", &[])
    .spec(
        "kcl.mod",
        "[package]\nname = \"empty_demo\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\npacks = { path = \".gen/packs\" }\n\n[ael]\nignore = [\"src/generated/**\"]\n",
    );
    let rev1 = repo.commit("baseline");
    repo.write("src/lib.rs", "pub fn alpha() -> i32 { 2 }\n");
    repo.write("src/generated/gen.rs", "pub fn gen() -> i32 { 2 }\n");
    let worktree = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(
        worktree["honesty"]["spec_state"]["state"], "none",
        "empty .ael must not be both_compiled: {worktree:#}"
    );
    let gen_row = worktree["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "src/generated/gen.rs")
        .unwrap_or_else(|| panic!("missing generated row: {worktree:#}"));
    assert_eq!(gen_row["class"], "ignored", "{worktree:#}");

    let rev2 = repo.commit("edit");
    let committed = run_json(
        repo.root(),
        &["diff", "--base", &rev1, &rev2, "--impact", "--json"],
        false,
    );
    assert_eq!(
        committed["honesty"]["spec_state"]["state"], "none",
        "committed empty .ael must not be both_compiled: {committed:#}"
    );
    let gen_row = committed["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "src/generated/gen.rs")
        .unwrap_or_else(|| panic!("missing committed generated row: {committed:#}"));
    assert_eq!(gen_row["class"], "ignored", "{committed:#}");
}

#[test]
fn slice_d_falsifier_worktree_spec_add_and_modify_survive_impact_and_vet_changed() {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"spec_wt\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write("src/lib.rs", "pub fn run() -> i32 { 1 }\n")
    .with_kcl_mod("spec_wt", &[])
    .spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core component."
}

ael.Operation(ref.component("core"), "run") {
    title = "Run"
    statement = "Runs once."
}

impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("run", "src/lib.rs")]
    gaps = [impl.Gap { reason = "initial" }]
}
"#,
    );
    repo.commit("base");

    // Modify existing `.ael/system.k` AND add a brand-new untracked `.ael/extra.k` in worktree.
    repo.spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core component updated."
}

ael.Operation(ref.component("core"), "run") {
    title = "Run"
    statement = "Runs twice."
}

impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("run", "src/lib.rs")]
    gaps = [impl.Gap { reason = "initial" }]
}
"#,
    );
    repo.spec(
        "extra.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Requirement("new_req") {
    title = "New requirement"
    statement = "Added in a brand-new untracked spec file."
}

impl.Bind(ref.requirement("new_req")) {
    gaps = [impl.Gap { reason = "pending" }]
}
"#,
    );

    let impact = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let files = impact["files"].as_array().unwrap();
    let sys = files
        .iter()
        .find(|row| row["path"] == ".ael/system.k")
        .unwrap_or_else(|| panic!("missing .ael/system.k in {impact:#}"));
    assert_eq!(sys["status"], "modified", "{impact:#}");
    let extra = files
        .iter()
        .find(|row| row["path"] == ".ael/extra.k")
        .unwrap_or_else(|| panic!("missing untracked .ael/extra.k in {impact:#}"));
    assert_eq!(extra["status"], "added", "{impact:#}");

    let vet = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--changed", "--json"],
        false,
    );
    let ids: Vec<&str> = vet["obligations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["entity"]["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"new_req") && ids.contains(&"core::run"),
        "worktree spec addition and modification must both surface in vet --changed: {ids:?}"
    );
}

#[test]
fn slice_d_falsifier_semantic_string_whitespace_body_edit_is_detected() {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"ws_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write("src/lib.rs", "pub fn label() -> &'static str { \"a b\" }\n");
    repo.commit("base");

    repo.write(
        "src/lib.rs",
        "pub fn label() -> &'static str { \"a  b\" }\n",
    );
    let impact = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let sym = impact["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["symbol"].as_str().is_some_and(|s| s.ends_with("label")))
        .unwrap_or_else(|| panic!("whitespace literal edit must not vanish: {impact:#}"));
    assert_eq!(sym["change"], "body_changed", "{sym:#}");
    assert_eq!(sym["body_changed"], true, "{sym:#}");
}

#[test]
fn slice_d_falsifier_mixed_file_import_move_catches_new_forbidden_edge() {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"mixed_imp\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .write("src/secret.rs", "pub fn secret_token() -> i32 { 7 }\n")
    .write(
        "src/lib.rs",
        r#"mod secret;
use secret::secret_token;

pub fn allowed_fn() -> i32 {
    secret_token()
}

pub fn restricted_fn() -> i32 {
    1
}
"#,
    )
    .with_kcl_mod("mixed_imp", &[])
    .spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("secret") {
    title = "Secret"
    statement = "Secret module."
}

ael.Component("allowed") {
    title = "Allowed"
    statement = "May use secret."
    uses = [ref.component("secret")]
}

ael.Component("restricted") {
    title = "Restricted"
    statement = "Must not use secret."
    forbids = [ref.component("secret")]
}

impl.Bind(ref.component("secret")) {
    code = [impl.file("src/secret.rs")]
}

impl.Bind(ref.component("allowed")) {
    code = [impl.symbol("allowed_fn", "src/lib.rs")]
}

impl.Bind(ref.component("restricted")) {
    code = [impl.symbol("restricted_fn", "src/lib.rs")]
}
"#,
    );
    repo.commit("base");

    // Move the `secret_token()` call from `allowed_fn` into `restricted_fn` without changing the top-level `use`.
    repo.write(
        "src/lib.rs",
        r#"mod secret;
use secret::secret_token;

pub fn allowed_fn() -> i32 {
    1
}

pub fn restricted_fn() -> i32 {
    secret_token()
}
"#,
    );

    let impact = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert!(
        impact["added_import_edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| {
                edge["from"] == "component.restricted"
                    && edge["to"] == "component.secret"
                    && edge["declared_status"] == "forbidden"
            }),
        "moving call into restricted symbol must add forbidden edge: {impact:#}"
    );
    assert_eq!(impact["has_breaking_changes"], true, "{impact:#}");
}
