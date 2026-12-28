use std::path::Path;
use std::process::{Command, Output};

use ael_engine::{
    BreakingChange, CheckReport, DiffReport, EditContractBatch, EditContractItem, EntityChange,
    MapReport,
};
use ael_model::{
    CorpusStatus, EntityKey, EntityKind, FileKind, ItemErrorCode, MapPinStatus, PinState, Rule,
};
use ael_testkit::{TestRepo, fixture_path, fixture_str};
use serde::de::DeserializeOwned;

const TWO_COMPONENT_SPEC: &str = fixture_str!("cli_contracts/shared/fixture_repo/.ael/system.k");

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
    repo.with_kcl_mod("contract_fixture", &[])
        .copy_dir(fixture_path!("cli_contracts/shared/fixture_repo"));
    assert!(
        run_ael(repo.root(), &["pin"]).status.success(),
        "initial pin failed"
    );
    repo.commit("feat: baseline fixture");
    repo
}

#[test]
fn check_json_contract() {
    let edited = fixture_str!("cli_contracts/check_json_contract/edited_system.k");
    let forbidden = "use crate::storage::persist;\npub fn handle() -> usize { persist() }\n";
    let check = &["check", "--json"][..];
    let allow = &["check", "--allow-spec-edit", "--json"];
    let orphan = Some(("loose/orphan.rs", "pub fn orphan() {}\n"));
    let import = Some(("src/api.rs", forbidden));
    let spec = Some((".ael/system.k", edited));
    for (edit, args, exit, rule) in [
        (None, check, 0, None),
        (orphan, check, 1, Some(Rule::BindUnboundFile)),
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

    let added = diff(
        fixture_str!("cli_contracts/diff_json_contract/added_system.k"),
        false,
    );
    let key = EntityKey::new(EntityKind::Component, "metrics");
    assert!(has_entity_change(&added, &key, false));

    let removed = fixture_str!("cli_contracts/diff_json_contract/removed_system.k");
    let report = diff(removed, true);
    let key = EntityKey::new(EntityKind::Component, "storage");
    assert!(has_entity_change(&report, &key, true));
    assert!(
        report
            .diff
            .breaking_changes
            .iter()
            .any(|c| matches!(c, BreakingChange::EntityRemoved { key: found } if found == &key))
    );

    let revised = fixture_str!("cli_contracts/diff_json_contract/revised_system.k");
    let changes = diff(revised, false).diff.contract_text_changes;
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
    repo.with_kcl_mod("views", &[]).copy_dir(fixture_path!(
        "cli_contracts/compact_views_keep_inherited_conditions_and_dependency_origins"
    ));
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
