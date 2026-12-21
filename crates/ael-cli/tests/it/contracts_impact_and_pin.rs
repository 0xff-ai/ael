use std::fs;

use ael_testkit::TestRepo;
use serde_json::Value;

use crate::{assert_daemon_parity, run, run_json, run_text, rust_repo, spec_kcl};

fn governed_repo() -> TestRepo {
    let mut repo = rust_repo("governed");
    repo.write(
        "src/lib.rs",
        "pub mod consumer;\npub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { 2 }\n#[cfg(test)] mod t { #[test] fn check_both() { assert_eq!(super::alpha(), 1); } }\n",
    )
    .write("src/consumer.rs", "use crate::alpha;\npub fn use_alpha() -> i32 { alpha() }\n")
    .with_kcl_mod("governed", &[])
    .spec(
        "system.k",
        &spec_kcl(
            r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Requirement("valid") { title = "Valid", statement = "Inputs stay valid." }
ael.Invariant("safe") { title = "Safe", statement = "State stays safe.", scope = [ref.component("core")] }
ael.Decision("guard") { title = "Guard", statement = "Guard every entry.", rationale = "Safety.", affects = [ref.component("core")] }
ael.Operation(ref.component("core"), "alpha") {
    title = "Alpha", statement = "First operation."
    satisfies = [ref.requirement("valid")]
    preserves = [ref.invariant("safe")]
}
ael.Operation(ref.component("core"), "beta") {
    title = "Beta", statement = "Second operation."
    satisfies = [ref.requirement("valid")]
    preserves = [ref.invariant("safe")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("valid")) {
    verifiers = [impl.symbol("check_both", purpose = "Checks valid input.")]
    gaps = [impl.Gap { reason = "Empty inputs untested." }]
}
impl.Bind(ref.component("core").operation("alpha")) {
    code = [impl.symbol("alpha", file = "src/lib.rs")]
    verifiers = [impl.symbol("check_both", purpose = "Exercises alpha.")]
}
impl.Bind(ref.component("core").operation("beta")) {
    code = [impl.symbol("beta", file = "src/lib.rs")]
}
"#,
        ),
    );
    repo.commit("baseline");
    repo
}

fn impact_repo() -> TestRepo {
    let mut repo = rust_repo("impact_demo");
    repo.write("src/lib.rs", "pub mod app;\npub mod other;\npub mod storage;\npub mod util;\n")
        .write("src/storage.rs", "pub fn read_secret() -> i32 { 1 }\n")
        .write("src/util.rs", "pub fn helper() -> i32 { 7 }\n")
        .write("src/app.rs", "pub fn handle() -> i32 { 2 }\n")
        .write("src/app/extra.rs", "pub fn extra() -> i32 { 5 }\n")
        .write("src/other.rs", "pub fn work() -> i32 { 9 }\n")
        .write(
            "tests/handle.rs",
            "use impact_demo::app::handle;\n#[test] fn test_handle() { assert_eq!(handle(), 2); }\n",
        )
        .with_kcl_mod("impact_demo", &[])
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("app") { title = "App", statement = "App.", uses = [ref.component("util")], forbids = [ref.component("storage")] }
ael.Component("storage") { title = "Storage", statement = "Storage." }
ael.Component("util") { title = "Util", statement = "Util." }
ael.Component("other") { title = "Other", statement = "Other." }
ael.Requirement("req_handle") { title = "Handle", statement = "Handles requests." }
ael.Requirement("req_other") { title = "Other", statement = "Other work." }
ael.Invariant("inv_app") { title = "App inv", statement = "Isolated.", scope = [ref.component("app")] }
ael.Operation(ref.component("app"), "handle") {
    title = "Handle", statement = "Handles one request."
    satisfies = [ref.requirement("req_handle")]
    preserves = [ref.invariant("inv_app")]
}
ael.Operation(ref.component("other"), "work") {
    title = "Work", statement = "Other work."
    satisfies = [ref.requirement("req_other")]
}
impl.Bind(ref.component("app")) { code = [impl.file("src/app.rs"), impl.glob("src/app/**")] }
impl.Bind(ref.component("storage")) { code = [impl.file("src/storage.rs")] }
impl.Bind(ref.component("util")) { code = [impl.file("src/util.rs")] }
impl.Bind(ref.component("other")) { code = [impl.file("src/other.rs")] }
impl.Bind(ref.requirement("req_handle")) { verifiers = [impl.symbol("test_handle")] }
impl.Bind(ref.component("app").operation("handle")) {
    code = [impl.symbol("handle", file = "src/app.rs")]
    verifiers = [impl.symbol("test_handle")]
}
impl.Bind(ref.component("other").operation("work")) { code = [impl.symbol("work", file = "src/other.rs")] }
"#,
            ),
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
fn contract_symbol_targets_shared_claims_compact_markdown_and_exit_codes() {
    let repo = governed_repo();
    let batch = run_json(
        repo.root(),
        &["contract", "src/lib.rs#alpha", "src/lib.rs#beta", "--json"],
        false,
    );
    let alpha = &batch["items"][0]["contract"];
    assert_eq!(
        alpha["target_symbol"]["direct_entities"],
        serde_json::json!(["operation.core::alpha"])
    );
    assert!(
        alpha["target_symbol"]["observed_importers"]["production_count"]
            .as_u64()
            .unwrap()
            >= 1
    );
    assert_eq!(alpha["decisions"][0]["entity"], "decision.guard");

    // Batched Markdown promotes shared claims once; single-target compact hides inherited verifier/gap essays until `--full`.
    let md = run_text(
        repo.root(),
        &["contract", "src/lib.rs#alpha", "src/lib.rs#beta"],
    );
    for fact in [
        "Inputs stay valid.",
        "State stays safe.",
        "Guard every entry.",
    ] {
        assert_eq!(md.matches(fact).count(), 1, "{fact}:\n{md}");
    }
    let single = run_text(repo.root(), &["contract", "src/lib.rs#alpha"]);
    assert!(single.contains("Exercises alpha.") && !single.contains("Empty inputs untested."));
    let full = run_text(repo.root(), &["contract", "--full", "src/lib.rs#alpha"]);
    assert!(full.contains("Empty inputs untested."));

    // `inspect` also promotes shared claims once across batched roots.
    let inspected = run_text(
        repo.root(),
        &["inspect", "operation.core::alpha", "operation.core::beta"],
    );
    assert_eq!(inspected.matches("Inputs stay valid.").count(), 1);

    // Test symbol target surfaces verified claims; unknown/ambiguous single target exits 2; mixed batch exits 4.
    let test_c = run_json(
        repo.root(),
        &["contract", "--symbol", "check_both", "--json"],
        false,
    );
    assert_eq!(
        test_c["items"][0]["contract"]["target_symbol"]["is_test_entry"],
        true
    );
    assert_eq!(
        run(repo.root(), &["contract", "--symbol", "missing"], false)
            .status
            .code(),
        Some(2)
    );
    let mixed = run(
        repo.root(),
        &["contract", "src/lib.rs", "--symbol", "missing", "--json"],
        false,
    );
    assert_eq!(mixed.status.code(), Some(4));
}

#[test]
fn diff_impact_distinguishes_annotations_from_function_bodies() {
    let mut repo = TestRepo::new();
    repo.write(
        "price.py",
        "def price(x: int,   count: int) -> int:\n    return count\n",
    );
    repo.commit("baseline");
    for (body, changed) in [("count", false), ("count + 1", true)] {
        repo.write(
            "price.py",
            &format!("def price(x: str,   count: int) -> int:\n    return {body}\n"),
        );
        let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
        let price = symbol_row(&report, "::price");
        assert_eq!(price["signature_changed"], true);
        assert_eq!(price["body_changed"], changed);
    }
}

#[test]
fn diff_impact_detects_changes_to_the_setter_of_a_merged_property() {
    let mut repo = TestRepo::new();
    let source = r#"class Foo:
    @property
    def val(self):
        return self._v

    @val.setter
    def val(self, v):
        self._v = v
"#;
    repo.write("foo.py", source);
    repo.commit("baseline");
    repo.write("foo.py", &source.replace(" = v", " = v + 1"));
    let report = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(symbol_row(&report, "::Foo::val")["body_changed"], true);
}

#[test]
fn diff_impact_pairs_exact_moves_but_not_shared_boilerplate() {
    let mut repo = rust_repo("moves");
    let source =
        "// Copyright Sample\n// SPDX-License-Identifier: MIT\n\npub fn charge_card() {}\n";
    repo.write("src/billing.rs", source)
        .write("src/stable.rs", "pub fn stable() {}\n");
    let base = repo.commit("baseline");
    repo.remove("src/billing.rs");
    repo.write("src/chart.rs", &source.replace("charge_card", "draw_chart"));
    fs::rename(
        repo.root().join("src/stable.rs"),
        repo.root().join("src/moved.rs"),
    )
    .unwrap();

    let worktree = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    let head = repo.commit("move stable and replace billing with chart");
    let committed = run_json(
        repo.root(),
        &["diff", "--impact", "--base", &base, &head, "--json"],
        false,
    );
    for report in [worktree, committed] {
        let files = report["files"].as_array().unwrap();
        let file = |path: &str| files.iter().find(|f| f["path"] == path).unwrap();
        assert_eq!(file("src/moved.rs")["status"], "renamed");
        assert_eq!(file("src/moved.rs")["old_path"], "src/stable.rs");
        assert_eq!(file("src/chart.rs")["status"], "added");
        assert_eq!(file("src/billing.rs")["status"], "deleted");
    }
}

#[test]
fn diff_impact_classifies_edits_edges_renames_vet_changed_and_daemon_parity() {
    let repo = impact_repo();

    // Body-only vs signature-only vs deleted vs verifier-only edits.
    repo.write("src/app.rs", "pub fn handle() -> i32 { 22 }\n");
    let body = assert_daemon_parity(repo.root(), &["diff", "--impact", "--json"]);
    assert_eq!(symbol_row(&body, "::handle")["change"], "body_changed");

    // `vet --changed` matches touched obligations and daemon parity.
    let vet_changed = assert_daemon_parity(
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
    let ids: Vec<&str> = vet_changed["obligations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["entity"]["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"req_handle") && ids.contains(&"app::handle") && !ids.contains(&"req_other")
    );

    repo.write("src/app.rs", "pub fn handle(_x: i32) -> i32 { 2 }\n");
    let sig = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(symbol_row(&sig, "::handle")["change"], "signature_changed");
    assert_eq!(symbol_row(&sig, "::handle")["body_changed"], false);

    repo.write("src/app.rs", "");
    let deleted = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(symbol_row(&deleted, "::handle")["change"], "deleted");
    assert_eq!(deleted["has_broken_anchors"], true);

    repo.git(&["checkout", "--", "src/app.rs"]);
    repo.write(
        "tests/handle.rs",
        "use impact_demo::app::handle;\n#[test] fn test_handle() { assert_eq!(handle(), 2); assert!(true); }\n",
    );
    let verifier = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert!(
        symbol_row(&verifier, "::test_handle")["direct_obligations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["target"] == "requirement.req_handle")
    );

    // Added forbidden vs allowed import edges, `--fail-on-breaking`, and `--path` filter.
    repo.git(&["checkout", "--", "tests/handle.rs"]);
    repo.write(
        "src/app.rs",
        "use crate::storage::read_secret;\nuse crate::util::helper;\npub fn handle() -> i32 { read_secret() + helper() }\n",
    );
    repo.write("src/other.rs", "pub fn work() -> i32 { 99 }\n");
    let edges = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(edges["has_forbidden_edge_additions"], true);
    assert_eq!(edges["has_breaking_changes"], true);
    assert_eq!(
        run(
            repo.root(),
            &["diff", "--impact", "--fail-on-breaking"],
            false
        )
        .status
        .code(),
        Some(1)
    );
    let scoped = run_json(
        repo.root(),
        &["diff", "--impact", "--path", "src/app.rs", "--json"],
        false,
    );
    assert_eq!(scoped["files"].as_array().unwrap().len(), 1);

    // Git rename detection & unmodeled changes remain advisory under `--fail-on-breaking`.
    repo.git(&["reset", "--hard", "HEAD"]);
    repo.git(&["mv", "src/app/extra.rs", "src/app/renamed.rs"]);
    repo.write("src/unowned.rs", "pub fn loose() -> i32 { 1 }\n");
    let renamed = run_json(repo.root(), &["diff", "--impact", "--json"], false);
    assert!(
        renamed["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["status"] == "renamed")
    );
    assert_eq!(
        run(
            repo.root(),
            &["diff", "--impact", "--fail-on-breaking"],
            false
        )
        .status
        .code(),
        Some(0)
    );

    // Markdown deduplicates component-scope obligations across multiple changed symbols.
    let md_repo = governed_repo();
    md_repo.write(
        "src/lib.rs",
        "pub mod consumer;\npub fn alpha() -> i32 { 10 }\npub fn beta() -> i32 { 20 }\n#[cfg(test)] mod t { #[test] fn check_both() { assert_eq!(super::alpha(), 10); } }\n",
    );
    let md = run_text(md_repo.root(), &["diff", "--impact"]);
    assert!(md.contains("## Component scope obligations ("), "{md}");
    assert_eq!(md.matches("- `invariant.safe`:").count(), 1, "{md}");
}

#[test]
fn diff_impact_handles_all_four_spec_states_and_waived_barrel_edges() {
    // 1. Cold start (none) -> 2. Added -> 3. Removed.
    let mut cold = rust_repo("states");
    cold.write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
    cold.commit("base");
    cold.write("src/lib.rs", "pub fn alpha() -> i32 { 2 }\n");
    assert_eq!(
        run_json(cold.root(), &["diff", "--impact", "--json"], false)["honesty"]["spec_state"]["state"],
        "none"
    );
    cold.with_kcl_mod("states", &[]).spec(
        "system.k",
        &spec_kcl("ael.Component(\"core\") { title = \"Core\", statement = \"Core.\" }\nimpl.Bind(ref.component(\"core\")) { code = [impl.glob(\"src/**\")] }\n"),
    );
    assert_eq!(
        run_json(cold.root(), &["diff", "--impact", "--json"], false)["honesty"]["spec_state"]["state"],
        "added"
    );
    cold.commit("with spec");
    fs::remove_dir_all(cold.root().join(".ael")).unwrap();
    assert_eq!(
        run_json(cold.root(), &["diff", "--impact", "--json"], false)["honesty"]["spec_state"]["state"],
        "removed"
    );

    // 4. Partial compile error degrades gracefully.
    let partial = impact_repo();
    partial
        .write("src/app.rs", "pub fn handle() -> i32 { 22 }\n")
        .spec(
            "bad.k",
            "import ael\nael.Component(\"x\") { bad_field = true }\n",
        );
    let p = run_json(partial.root(), &["diff", "--impact", "--json"], false);
    assert_eq!(p["honesty"]["spec_state"]["state"], "partial_compile");
    assert!(
        !p["honesty"]["spec_state"]["head_errors"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Waived forbidden edge via TS barrel redirection stays non-breaking.
    let mut ts = TestRepo::new();
    ts.with_kcl_mod("barrel", &[])
        .write("src/helper.ts", "export function value(): number { return 1; }\n")
        .write("src/storage/one.ts", "export function value(): number { return 2; }\n")
        .write("src/barrel.ts", "export { value } from './helper';\n")
        .write("src/app.ts", "import { value } from './barrel';\nexport const v = value();\n")
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("app") { title = "App", statement = "App.", uses = [ref.component("util")], forbids = [ref.component("storage")] }
ael.Component("util") { title = "Util", statement = "Util." }
ael.Component("storage") { title = "Storage", statement = "Storage." }
impl.Bind(ref.component("app")) { code = [impl.file("src/app.ts")] }
impl.Bind(ref.component("util")) { code = [impl.file("src/barrel.ts"), impl.file("src/helper.ts")] }
impl.Bind(ref.component("storage")) { code = [impl.file("src/storage/one.ts")] }
"#,
            ),
        );
    ts.commit("base");
    ts.write("src/barrel.ts", "export { value } from './storage/one';\n")
        .spec(
            "changes/waive.k",
            "import ael.change\nimport ael.ref\nchange.Change(\"waive\") { title = \"Waive\", statement = \"Temp.\", rationale = \"Test.\", base = \"HEAD\", waivers = [change.Waiver { rule = \"arch/forbidden-dep\", scope = [ref.component(\"app\")], reason = \"Test\" }] }\n",
        );
    let waived = run_json(ts.root(), &["diff", "--impact", "--json"], false);
    assert!(
        waived["added_import_edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["from"] == "component.app"
                && e["to"] == "component.storage"
                && e["declared_status"] == "waived")
    );
    assert_eq!(waived["has_breaking_changes"], false);
}

#[test]
fn pin_dry_run_delta_cap_and_check_strict_incremental() {
    // 1. `pin --dry-run` preview + daemon parity + 25-line plain-text cap (`--json` stays complete).
    let repo = rust_repo("pin_demo");
    assert!(run(repo.root(), &["init"], false).status.success());
    let mut src = String::new();
    let mut spec = String::from(
        "ael.Component(\"core\") { title = \"Core\", statement = \"Core.\" }\nimpl.Bind(ref.component(\"core\")) { code = [impl.glob(\"src/**\")] }\n",
    );
    for i in 0..30 {
        src.push_str(&format!("pub fn op_{i}(x: i32) -> i32 {{ x + {i} }}\n"));
        spec.push_str(&format!(
            "ael.Operation(ref.component(\"core\"), \"op_{i}\") {{ title = \"Op {i}\", statement = \"Op {i}.\" }}\nimpl.Bind(ref.component(\"core\").operation(\"op_{i}\")) {{ code = [impl.symbol(\"op_{i}\", \"src/lib.rs\")] }}\n"
        ));
    }
    repo.write("src/lib.rs", &src)
        .spec("system.k", &spec_kcl(&spec));

    let dry_text = run_text(repo.root(), &["pin", "--dry-run"]);
    assert!(dry_text.contains("would write .ael/ael.pins"));
    assert_eq!(
        dry_text.lines().filter(|l| l.starts_with("  - ")).count(),
        25
    );
    assert!(dry_text.contains("... and 5 more"));
    assert!(!repo.root().join(".ael/ael.pins").exists());

    let dry_json = assert_daemon_parity(repo.root(), &["pin", "--dry-run", "--json"]);
    assert_eq!(dry_json["delta"]["items"].as_array().unwrap().len(), 30);
    assert!(!repo.root().join(".ael/ael.pins").exists());

    let applied = run_json(repo.root(), &["pin", "--json"], false);
    assert_eq!(dry_json, applied);

    // 2. `check --strict --incremental` isolates new findings while reporting known baseline counts.
    let mut chk = governed_repo();
    chk.write("old.rs", "pub fn old() {}");
    chk.commit("preexisting");
    let clean_inc = run(
        chk.root(),
        &["check", "--strict", "--incremental", "--json"],
        false,
    );
    assert_eq!(clean_inc.status.code(), Some(0));
    let wire: Value = serde_json::from_slice(&clean_inc.stdout).unwrap();
    assert_eq!(wire["baseline_delta"]["new_errors"], 0);
    assert!(wire["baseline_delta"]["known_errors"].as_u64().unwrap() >= 1);

    chk.write("new.rs", "pub fn new() {}");
    let new_inc = run(chk.root(), &["check", "--incremental", "--json"], false);
    assert_eq!(new_inc.status.code(), Some(1));
    let wire: Value = serde_json::from_slice(&new_inc.stdout).unwrap();
    assert_eq!(wire["baseline_delta"]["new_errors"], 1);
    assert_eq!(wire["diagnostics"][0]["loc"]["file"], "new.rs");
}
