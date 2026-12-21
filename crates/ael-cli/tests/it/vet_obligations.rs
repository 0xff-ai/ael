use serde_json::Value;

use crate::{assert_daemon_parity, replay_json, run, run_json, run_text, rust_repo, spec_kcl};

fn obligation<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["obligations"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["entity"]["id"] == id)
        .unwrap_or_else(|| panic!("missing obligation `{id}` in {report:#}"))
}

#[test]
fn obligations_classifies_all_seven_statuses_precision_filters_and_daemon_parity() {
    let repo = rust_repo("ledger");
    repo.write(
        "src/lib.rs",
        r#"
pub struct Config;
impl Config {
    pub fn reload(&self) -> bool { true }
    pub fn load_defaults(&self) -> bool { true }
    pub fn export(&self) -> bool { true }
}
#[cfg(test)]
mod tests {
    fn helper_only() -> bool { true }
    #[test] fn test_reload_ok() { assert!(super::Config.reload()); }
    #[test] fn test_export_ok() { assert!(super::Config.export() && helper_only()); }
}
"#,
    )
    .write("tests/integration.rs", "#[test] fn whole_file_case() {}\n")
    .write("design.v", "module demo; endmodule\n")
    .with_kcl_mod("ledger", &[])
    .spec(
        "system.k",
        &spec_kcl(
            r#"
ael.Component("config") { title = "Config", statement = "Manages config." }
ael.Requirement("req_linked") { title = "Reload", statement = "Operators reload config." }
ael.Requirement("req_indirect") { title = "Indirect", statement = "Verified via operation." }
ael.Invariant("inv_gap_only") { title = "Gap only", statement = "No stale reads.", scope = [ref.component("config")] }
ael.Invariant("inv_partial_broad") { title = "Partial broad", statement = "No half-writes.", scope = [ref.component("config")] }
ael.Constraint("con_missing") { title = "Ceiling", category = "resource", statement = "Under 1 MiB.", scope = [ref.component("config")] }
ael.Measure("latency") { title = "Latency", statement = "Reload latency.", scope = [ref.component("config")], unit = "ms" }
ael.Operation(ref.component("config"), "reload") {
    title = "Reload", statement = "Applies config."
    satisfies = [ref.requirement("req_linked"), ref.requirement("req_indirect")]
    preserves = [ref.invariant("inv_gap_only"), ref.invariant("inv_partial_broad")]
}
ael.Operation(ref.component("config"), "load_defaults") { title = "Defaults", statement = "Loads defaults." }
ael.Operation(ref.component("config"), "export") { title = "Export", statement = "Exports config." }

impl.Bind(ref.component("config")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("req_linked")) { verifiers = [impl.symbol("test_reload_ok")] }
impl.Bind(ref.invariant("inv_gap_only")) { gaps = [impl.Gap { reason = "No read-back assertion." }] }
impl.Bind(ref.invariant("inv_partial_broad")) {
    verifiers = [impl.file("tests/integration.rs", purpose = "Checks happy path."), impl.file("design.v")]
    gaps = [impl.Gap { reason = "Concurrent readers untested." }]
}
impl.Bind(ref.component("config").operation("reload")) {
    code = [impl.symbol("Config::reload", "src/lib.rs")]
    verifiers = [impl.symbol("test_reload_ok")]
}
impl.Bind(ref.component("config").operation("load_defaults")) {
    code = [impl.symbol("Config", "src/lib.rs")]
    verifiers = [impl.symbol("helper_only")]
}
impl.Bind(ref.component("config").operation("export")) {
    code = [impl.symbol("Config::export", "src/lib.rs")]
    verifiers = [impl.symbol("nonexistent_test")]
}
"#,
        ),
    );

    let report = assert_daemon_parity(repo.root(), &["vet", "--section", "obligations", "--json"]);
    assert!(
        report["obligations"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["kind"] != "measure")
    );

    assert_eq!(obligation(&report, "req_linked")["status"], "linked");
    assert_eq!(obligation(&report, "req_indirect")["status"], "indirect");
    assert_eq!(obligation(&report, "config::reload")["status"], "linked");
    assert_eq!(
        obligation(&report, "inv_gap_only")["status"],
        "gap_declared"
    );
    assert_eq!(
        obligation(&report, "inv_partial_broad")["status"],
        "partial"
    );
    assert_eq!(
        obligation(&report, "inv_partial_broad")["evidence_precision"],
        "broad_only"
    );
    assert_eq!(obligation(&report, "con_missing")["status"], "missing");
    assert_eq!(
        obligation(&report, "config::load_defaults")["status"],
        "broad_only"
    );
    assert_eq!(
        obligation(&report, "config::load_defaults")["code_anchors"][0]["non_callable_type"],
        true
    );
    assert_eq!(
        obligation(&report, "config::load_defaults")["verifiers"][0]["verifier_kind"],
        "helper"
    );
    assert_eq!(obligation(&report, "config::export")["status"], "broken");
    assert_eq!(
        obligation(&report, "config::export")["verifiers"][0]["verifier_kind"],
        "unknown"
    );

    // Pre-paging counts stay constant across pages; `--status` filters accept kebab & snake case and replay cleanly.
    let page1 = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--limit", "2", "--json"],
        false,
    );
    assert_eq!(page1["status_counts"], report["status_counts"]);
    assert_eq!(page1["precision_counts"], report["precision_counts"]);
    let next = page1["obligations"]["next_command"].as_str().unwrap();
    let page2 = replay_json(repo.root(), next);
    assert_eq!(page2["obligations"]["offset"], 2);

    for (flag, expected_id) in [
        ("broken", "config::export"),
        ("broad-only", "config::load_defaults"),
        ("gap_declared", "inv_gap_only"),
        ("indirect", "req_indirect"),
    ] {
        let filtered = run_json(
            repo.root(),
            &[
                "vet",
                "--section",
                "obligations",
                "--status",
                flag,
                "--json",
            ],
            false,
        );
        let items = filtered["obligations"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{flag}: {filtered:#}");
        assert_eq!(items[0]["entity"]["id"], expected_id);
    }

    // Compact Markdown hides resolved verifier paths; `--full` expands them.
    let compact = run_text(repo.root(), &["vet", "--section", "obligations"]);
    assert!(
        compact.contains("[partial | broad_only]") && !compact.contains("tests/integration.rs")
    );
    let full = run_text(repo.root(), &["vet", "--section", "obligations", "--full"]);
    assert!(full.contains("tests/integration.rs"));
}

#[test]
fn obligations_pin_drift_tracks_short_names_relocated_verifiers_and_repeated_labels() {
    let repo = rust_repo("pins");
    repo.write(
        "src/lib.rs",
        r#"
pub fn reload() -> bool { true }
pub fn export() -> bool { true }
pub fn check_a(x: i32) -> bool {
    // @ael-label guard
    x > 0
}
pub fn check_b(y: i32) -> bool {
    // @ael-label guard
    y > 0
}
#[cfg(test)]
mod tests {
    #[test] fn test_reload_ok() { assert!(super::reload()); }
    #[test] fn guard_works() { assert!(super::check_a(1) && super::check_b(1)); }
}
"#,
    )
    .write(
        "tests/relocated_a.rs",
        "#[test] fn test_relocated_ok() { assert_eq!(2 + 2, 4); }\n",
    )
    .with_kcl_mod("pins", &[])
    .spec(
        "system.k",
        &spec_kcl(
            r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "reload") { title = "Reload", statement = "Reloads." }
ael.Operation(ref.component("core"), "export") { title = "Export", statement = "Exports." }
ael.Operation(ref.component("core"), "guard") { title = "Guard", statement = "Guards inputs." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("reload")) {
    code = [impl.symbol("reload")]
    verifiers = [impl.symbol("test_reload_ok")]
}
impl.Bind(ref.component("core").operation("export")) {
    code = [impl.symbol("export")]
    verifiers = [impl.symbol("test_relocated_ok")]
}
impl.Bind(ref.component("core").operation("guard")) {
    code = [impl.label("guard")]
    verifiers = [impl.symbol("guard_works")]
}
"#,
        ),
    );
    assert!(run(repo.root(), &["pin"], false).status.success());

    let clean = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    for id in ["core::reload", "core::export", "core::guard"] {
        assert_eq!(obligation(&clean, id)["status"], "linked");
    }

    // Drift signature + verifier body, relocate verifier file, and mutate one repeated code label.
    repo.write(
        "src/lib.rs",
        r#"
pub fn reload(strict: bool) -> bool { strict }
pub fn export() -> bool { true }
pub fn check_a(x: i32) -> bool {
    // @ael-label guard
    x > 0
}
pub fn check_b(y: i32) -> bool {
    // @ael-label guard
    y >= 10
}
#[cfg(test)]
mod tests {
    #[test] fn test_reload_ok() { assert!(!super::reload(false)); }
    #[test] fn guard_works() { assert!(super::check_a(1) && super::check_b(10)); }
}
"#,
    );
    repo.remove("tests/relocated_a.rs");
    repo.write(
        "tests/relocated_b.rs",
        "#[test] fn test_relocated_ok() { assert_eq!(2 + 2, 4); }\n",
    );

    let drifted = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );
    assert_eq!(
        obligation(&drifted, "core::reload")["code_anchors"][0]["pin_state"],
        "drifted"
    );
    assert_eq!(
        obligation(&drifted, "core::reload")["verifiers"][0]["pin_state"],
        "drifted"
    );
    assert_eq!(
        obligation(&drifted, "core::export")["verifiers"][0]["pin_state"],
        "drifted"
    );
    assert_eq!(
        obligation(&drifted, "core::guard")["code_anchors"][0]["pin_state"],
        "drifted"
    );
    for id in ["core::reload", "core::export", "core::guard"] {
        assert_eq!(obligation(&drifted, id)["status"], "broken");
    }
}

#[test]
fn obligations_realizer_provenance_handles_ops_flows_components_and_broken_realizers() {
    let repo = rust_repo("provenance");
    repo.write(
        "src/lib.rs",
        r#"
pub fn op_linked() -> bool { true }
pub fn op_missing() -> bool { true }
pub fn op_broken() -> bool { true }
pub fn step() -> bool { true }
#[cfg(test)]
mod tests {
    #[test] fn test_linked_ok() { assert!(super::op_linked()); }
    #[test] fn test_flow_ok() { assert!(super::step()); }
    #[test] fn test_direct_ok() { assert!(super::op_broken()); }
}
"#,
    )
    .with_kcl_mod("provenance", &[])
    .spec(
        "system.k",
        &spec_kcl(
            r#"
ael.Component("core") {
    title = "Core", statement = "Core."
    satisfies = [ref.requirement("req_comp_only")]
}
ael.Requirement("req_comp_only") { title = "Comp only", statement = "Component glob only." }
ael.Requirement("req_via_flow") { title = "Via flow", statement = "Realized by flow." }
ael.Requirement("req_broken_plus_missing") { title = "Broken + missing", statement = "Zero valid realizers." }
ael.Requirement("req_broken_plus_linked") { title = "Broken + linked", statement = "One valid, one broken." }
ael.Requirement("req_direct_survives") { title = "Direct survives", statement = "Direct verifier + broken realizer." }

ael.Operation(ref.component("core"), "op_linked") {
    title = "Linked", statement = "Linked."
    satisfies = [ref.requirement("req_broken_plus_linked")]
}
ael.Operation(ref.component("core"), "op_missing") {
    title = "Missing", statement = "Missing."
    satisfies = [ref.requirement("req_broken_plus_missing")]
}
ael.Operation(ref.component("core"), "op_broken") {
    title = "Broken", statement = "Broken."
    satisfies = [
        ref.requirement("req_broken_plus_missing"),
        ref.requirement("req_broken_plus_linked"),
        ref.requirement("req_direct_survives"),
    ]
}
ael.Operation(ref.component("core"), "step") { title = "Step", statement = "Step." }
ael.Flow("req_flow") {
    mode = "pipeline", title = "Flow", statement = "Flow."
    steps = [ref.component("core").operation("step")]
    satisfies = [ref.requirement("req_via_flow")]
}

impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("op_linked")) {
    code = [impl.symbol("op_linked", "src/lib.rs")]
    verifiers = [impl.symbol("test_linked_ok")]
}
impl.Bind(ref.component("core").operation("op_missing")) {
    code = [impl.symbol("op_missing", "src/lib.rs")]
}
impl.Bind(ref.component("core").operation("op_broken")) {
    code = [impl.symbol("op_broken", "src/lib.rs")]
    verifiers = [impl.symbol("nonexistent_test")]
}
impl.Bind(ref.flow("req_flow")) {
    code = [impl.symbol("step", "src/lib.rs")]
    verifiers = [impl.symbol("test_flow_ok")]
}
impl.Bind(ref.requirement("req_direct_survives")) {
    verifiers = [impl.symbol("test_direct_ok")]
}
"#,
        ),
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "obligations", "--json"],
        false,
    );

    // Component-only stays missing.
    let comp = obligation(&report, "req_comp_only");
    assert_eq!(comp["status"], "missing");
    assert_eq!(comp["realizer_summary"]["component_only_realizers"], 1);

    // Flow realizer counts as indirect evidence.
    let flow = obligation(&report, "req_via_flow");
    assert_eq!(flow["status"], "indirect");
    assert_eq!(flow["realizer_evidence"][0]["kind"], "flow");

    // Broken + missing => broken (0 covered); broken + linked => indirect (1/2 covered); direct survives broken realizer.
    let bm = obligation(&report, "req_broken_plus_missing");
    assert_eq!(bm["status"], "broken");
    assert_eq!(bm["realizer_summary"]["covered_operational_realizers"], 0);

    let bl = obligation(&report, "req_broken_plus_linked");
    assert_eq!(bl["status"], "indirect");
    assert_eq!(bl["realizer_summary"]["covered_operational_realizers"], 1);
    assert_eq!(bl["realizer_summary"]["realizers_with_broken_verifiers"], 1);

    let direct = obligation(&report, "req_direct_survives");
    assert_eq!(direct["status"], "linked");
    assert_eq!(
        direct["realizer_summary"]["realizers_with_broken_verifiers"],
        1
    );
}
