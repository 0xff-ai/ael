use std::path::Path;
use std::process::{Command, Output};

use ael_engine::{
    BreakingChange, CheckReport, DiffReport, EditContractBatch, EditContractItem, EntityChange,
    MapReport,
};
use ael_model::{
    CorpusStatus, EntityKey, EntityKind, FileKind, ItemErrorCode, MapPinStatus, PinState, Rule,
};
use ael_testkit::TestRepo;
use serde::de::DeserializeOwned;

const TWO_COMPONENT_SPEC: &str = r#"import ael
import ael.impl
import ael.ref
ael.Component("api") { title = "API", statement = "Handles incoming requests.", forbids = [ref.component("storage")] }
ael.Component("storage") { title = "Storage", statement = "Persists durable records." }
ael.Invariant("isolated_storage") { title = "Isolated storage", statement = "API never imports storage directly.", scope = [ref.component("api")] }
ael.Operation(ref.component("api"), "handle") { title = "Handle", statement = "Serve one API request.", preserves = [ref.invariant("isolated_storage")] }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/api*.rs"), impl.glob("src/lib.rs")] }
impl.Bind(ref.component("storage")) { owns = [impl.glob("src/storage*.rs")] }
impl.Bind(ref.component("api").operation("handle")) { code = [impl.symbol("handle", file = "src/api.rs", purpose = "Request handler.")] }
impl.Bind(ref.invariant("isolated_storage")) { verified_by = [impl.file("src/api.rs")] }
"#;

const VIEWS_SPEC: &str = r#"ael.Interface("store") { title = "Store", statement = "Write records.", mechanism = "api" }
ael.Component("storage") { title = "Storage", statement = "Store records.", implements = [ref.interface("store")] }
ael.Component("api") {
    title = "API", statement = "Handle requests."
    uses = [ael.Use(ref.component("storage")) { via = [ref.interface("store")], parts = [ref.component("storage").operation("list")] }]
}
impl.Bind(ref.component("storage")) { owns = [impl.glob("src/storage.rs")] }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/api.rs")] }
ael.Operation(ref.component("storage"), "persist") { title = "Persist", statement = "Write." }
ael.Operation(ref.component("storage"), "list") { title = "List", statement = "Read." }
ael.Operation(ref.component("api"), "handle") {
    title = "Handle", statement = "Accept requests."
    calls = [ref.component("storage").operation("persist")], preserves = [ref.invariant("latency")]
    rationale = "Clients time out."
}
impl.Bind(ref.component("api").operation("handle")) { code = [impl.symbol("handle")] }
ael.Config(ref.component("api"), "mode") { title = "Mode", statement = "Delivery mode.", values = ["sync", "async"] }
ael.Assumption("local") { title = "Local", statement = "Storage is local.", if_broken = "Remote writes may stall." }
ael.Measure("lag") { title = "Lag", statement = "Write delay.", unit = "ms", scope = [ref.component("api")] }
ael.Constraint("local_storage") {
    title = "Storage location", category = "platform", statement = "Use local storage."
    description = "Except during migration."
    scope = [ref.component("storage")]
    when = [ael.ConfigGate { config = ref.component("api").config("mode"), any_of = ["sync"] }]
    rationale = "Network partitions interrupt writes."
}
ael.Invariant("latency") {
    title = "Latency", statement = "Bound write delay."
    description = "Excludes recovery."
    scope = [ref.component("api"), ref.component("storage")]
    when = [ael.ConfigGate { config = ref.component("api").config("mode"), any_of = ["sync"] }]
    assumes = [ref.assumption("local")]
    bounds = [ael.Bound { measure = ref.measure("lag"), op = "<=", limit = 20, workload = "single writer" }]
}
"#;

const SHARED_FACTS: &str = "Excludes recovery.\nconfig.api::mode\nsync\nassumption.local\nmeasure.lag` <= 20 ms (workload: single writer)";
const DEPENDENCY_FACTS: &str = "via interface.store\nUse.parts operation.storage::list\nOperation.calls operation.api::handle → operation.storage::persist\nobserved import lines 1";

fn run_ael(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(root)
        .env("AEL_NO_DAEMON", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("AEL_BASE")
        .args(args)
        .output()
        .expect("spawn ael")
}

fn json<T: DeserializeOwned>(root: &Path, args: &[&str], expected_exit: i32) -> (Output, T) {
    let output = run_ael(root, args);
    assert_eq!(output.status.code(), Some(expected_exit), "{output:?}");
    let value = serde_json::from_slice(&output.stdout).expect("valid JSON DTO");
    (output, value)
}

fn assert_map_report(report: MapReport, pin_status: MapPinStatus) {
    assert_eq!(report.corpus_status, CorpusStatus::Complete);
    assert_eq!(report.pin_status, pin_status);
    assert!(
        report
            .components
            .iter()
            .map(|c| c.id.as_str())
            .eq(["api", "storage"])
    );
    let api = report.components.iter().find(|c| c.id == "api").unwrap();
    assert_eq!(api.forbids, ["storage"]);
    assert_eq!(report.total_entities, 4);
}

fn assert_contains_all(view: &str, facts: &str) {
    for fact in facts.lines() {
        assert!(view.contains(fact), "missing {fact}");
    }
}

fn has_entity_change(report: &DiffReport, key: &EntityKey, removed: bool) -> bool {
    report.diff.changes.iter().any(|change| match change {
        EntityChange::Added { key: found, .. } => !removed && found == key,
        EntityChange::Removed { key: found, .. } => removed && found == key,
        _ => false,
    })
}

fn fixture_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"contract_fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .write("src/lib.rs", "pub mod api;\npub mod storage;\n")
    .write("src/api.rs", "pub fn handle() -> usize { 1 }\n")
    .write("src/storage.rs", "pub fn persist() -> usize { 2 }\n")
    .with_kcl_mod("contract_fixture", &[])
    .spec("system.k", TWO_COMPONENT_SPEC);
    assert!(
        run_ael(repo.root(), &["pin"]).status.success(),
        "initial pin failed"
    );
    repo.commit("feat: baseline fixture");
    repo
}

#[test]
fn check_json_contract() {
    let edited = TWO_COMPONENT_SPEC.replace("Handles incoming requests.", "Handles HTTP requests.");
    let forbidden = "use crate::storage::persist;\npub fn handle() -> usize { persist() }\n";
    let check = &["check", "--json"][..];
    let allow = &["check", "--allow-spec-edit", "--json"];
    let orphan = Some(("loose/orphan.rs", "pub fn orphan() {}\n"));
    let import = Some(("src/api.rs", forbidden));
    let spec = Some((".ael/system.k", edited.as_str()));
    for (edit, args, exit, rule) in [
        (None, check, 0, None),
        (orphan, check, 1, Some(Rule::BindUnownedFile)),
        (import, check, 1, Some(Rule::ArchForbiddenDep)),
        (spec, check, 3, Some(Rule::SpecReadonly)),
        (spec, allow, 0, None),
    ] {
        let repo = fixture_repo();
        if let Some((path, content)) = edit {
            repo.write(path, content);
        }
        let (_, report) = json::<CheckReport>(repo.root(), args, exit);
        assert_eq!(report.is_readonly_spec_violation(), exit == 3);
        if let Some(expected) = rule {
            assert!(
                report.diagnostics().iter().any(|d| d.rule == expected),
                "{expected:?}"
            );
        } else {
            assert!(report.passed());
            assert_eq!(report.error_count(), 0);
            assert!(report.evaluated().unwrap().diagnostics.is_empty());
        }
    }
}

#[test]
fn map_json_contract() {
    let args = ["map", "--json"];
    let repo = fixture_repo();
    for status in [MapPinStatus::Present, MapPinStatus::Missing] {
        if status == MapPinStatus::Missing {
            repo.remove(".ael/ael.pins");
        }
        let (_, report) = json::<MapReport>(repo.root(), &args, 0);
        assert_map_report(report, status);
    }
    let output = run_ael(TestRepo::new().root(), &args);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

fn diff(spec: &str, breaking: bool) -> DiffReport {
    let mut repo = fixture_repo();
    let base = repo.commit("chore: base marker");
    if spec != TWO_COMPONENT_SPEC {
        repo.spec("system.k", spec);
        repo.commit("fixture change");
    }
    let args = [
        "diff",
        "--base",
        &base,
        "HEAD",
        "--fail-on-breaking",
        "--json",
    ];
    let (_, report) = json::<DiffReport>(repo.root(), &args, i32::from(breaking));
    assert_eq!(report.has_breaking_changes(), breaking);
    report
}

#[test]
fn diff_json_contract() {
    let unchanged = diff(TWO_COMPONENT_SPEC, false).diff;
    assert!(unchanged.changes.is_empty());
    assert!(unchanged.breaking_changes.is_empty());
    assert!(unchanged.contract_text_changes.is_empty());

    let metrics =
        r#"ael.Component("metrics") { title = "Metrics", statement = "Collects counters." }"#;
    let added = diff(&format!("{TWO_COMPONENT_SPEC}\n{metrics}"), false);
    let key = EntityKey::new(EntityKind::Component, "metrics");
    assert!(has_entity_change(&added, &key, false));

    let removed = TWO_COMPONENT_SPEC
        .lines()
        .filter(|line| {
            !line.starts_with(r#"ael.Component("storage")"#)
                && !line.starts_with(r#"impl.Bind(ref.component("storage"))"#)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let report = diff(&removed, true);
    let key = EntityKey::new(EntityKind::Component, "storage");
    assert!(has_entity_change(&report, &key, true));
    assert!(
        report
            .diff
            .breaking_changes
            .iter()
            .any(|c| matches!(c, BreakingChange::EntityRemoved { key: found } if found == &key))
    );

    let revised = TWO_COMPONENT_SPEC.replace(
        "API never imports storage directly.",
        "API must never import the storage module directly.",
    );
    let changes = diff(&revised, false).diff.contract_text_changes;
    let key = EntityKey::new(EntityKind::Invariant, "isolated_storage");
    assert!(changes.iter().any(|c| c.key == key));
}

#[test]
fn edit_contract_json_contract() {
    for (targets, expected_exit, expect_first_exists, expect_outside_error) in [
        (&["src/api.rs"][..], 0, true, false),
        (&["src/api_v2.rs"][..], 0, false, false),
        (&["src/api.rs", "../outside.rs"][..], 4, true, true),
    ] {
        let repo = fixture_repo();
        let mut args = vec!["contract", "--json"];
        args.extend_from_slice(targets);
        let (output, batch) = json::<EditContractBatch>(repo.root(), &args, expected_exit);
        assert_eq!(batch.corpus_status, CorpusStatus::Complete);
        assert_eq!(batch.items.len(), targets.len());
        let EditContractItem::Ok { file, contract } = &batch.items[0] else {
            panic!("first contract item failed")
        };
        assert_eq!(file, targets[0]);
        assert_eq!(contract.kind, FileKind::Source);
        assert_eq!(contract.exists, expect_first_exists);
        assert!(contract.owners.iter().any(|o| o.entity == "component.api"));
        assert!(
            contract
                .forbids
                .iter()
                .any(|f| f.target == "component.storage")
        );
        if expect_first_exists {
            let wire: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let item = &wire["items"][0]["contract"];
            let id = "operation.api::handle";
            assert_eq!(item["operations"][id]["title"], "Handle");
            assert_eq!(item["anchors"][0]["purposes"][id][0], "Request handler.");
            assert!(item["anchors"][0].get("operation").is_none());
            assert!(
                contract
                    .anchors
                    .iter()
                    .any(|a| a.symbol == "crate::api::handle"
                        && a.pin_state == PinState::Match
                        && a.entities.iter().any(|e| e == id))
            );
        }
        if expect_outside_error {
            assert!(
                matches!(&batch.items[1], EditContractItem::Error { error, .. } if error.code == ItemErrorCode::OutsideRepo)
            );
        }
    }
}

#[test]
fn compact_views_keep_inherited_conditions_and_dependency_origins() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("views", &[])
        .write("src/storage.rs", "pub fn persist() {}")
        .write(
            "src/api.rs",
            "use crate::storage::persist;\npub fn handle() {}",
        )
        .spec("system.k", &ael_testkit::kcl(VIEWS_SPEC));
    let render = |args: &[&str]| {
        let out = run_ael(repo.root(), args);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let compact = render(&["contract", "src/api.rs"]);
    let full = render(&["contract", "--full", "src/api.rs"]);
    let inherited = render(&["contract", "src/storage.rs"]);
    let inspect = render(&["inspect", "operation.api::handle"]);
    let map = render(&["map"]);
    for view in [&map, &inherited] {
        let rule = view.split_once("constraint.local_storage").unwrap().1;
        assert!(rule.contains("Except during migration.") && rule.contains("config.api::mode"));
    }
    assert!(!inherited.contains("Network partitions interrupt writes."));
    assert!(
        render(&["contract", "--full", "src/storage.rs"])
            .contains("Network partitions interrupt writes.")
    );
    for view in [&compact, &full, &inherited, &inspect, &map] {
        assert_contains_all(view, SHARED_FACTS);
    }
    assert!(
        inspect.contains("preserves: `invariant.latency`")
            && inspect.find("Accept requests.").unwrap()
                < inspect.find("## Must not violate").unwrap()
    );
    assert!(!compact.contains("Clients time out."));
    assert!(full.contains("Clients time out."));
    for view in [compact, full] {
        assert_contains_all(&view, DEPENDENCY_FACTS);
        assert!(!view.contains("Use.parts operation.storage::persist"));
    }
}
