use ael_engine::{
    BreakingChange, CheckReport, DiffReport, EditContractBatch, EditContractItem, EntityChange,
    MapReport,
};
use ael_model::{
    CorpusStatus, EntityKey, EntityKind, FileKind, ItemErrorCode, MapPinStatus, PinState, Rule,
};
use ael_testkit::{TestRepo, ael, fixture, fixture_str};

const TWO_COMPONENT_SPEC: &str = fixture_str!("cli_contracts/shared/fixture_repo/.ael/system.k");

const SHARED_FACTS: &str = "Excludes recovery.\nconfig.api::mode\nsync\nassumption.local\nmeasure.lag` <= 20 ms (workload: single writer)";
const DEPENDENCY_FACTS: &str = "via interface.store\nUse.parts operation.storage::list\nOperation.calls operation.api::handle → operation.storage::persist\nobserved import lines 1";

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
        .copy_dir(fixture!("cli_contracts/shared/fixture_repo"));
    ael!(&repo, "pin").ok();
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
        let report: CheckReport = ael!(&repo).args(args).exits(exit).json();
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
    let repo = fixture_repo();
    for status in [MapPinStatus::Present, MapPinStatus::Missing] {
        if status == MapPinStatus::Missing {
            repo.remove(".ael/ael.pins");
        }
        let map = ael!(&repo, "map", "--json").ok();
        assert_eq!(map.stdout().lines().count(), 1, "{map}");
        assert_map_report(map.json(), status);
    }
    ael!(&TestRepo::new(), "map", "--json").exits(2);
}

fn diff(spec: &str, breaking: bool) -> DiffReport {
    let mut repo = fixture_repo();
    let base = repo.commit("chore: base marker");
    if spec != TWO_COMPONENT_SPEC {
        repo.spec("system.k", spec);
        repo.commit("fixture change");
    }
    let report: DiffReport = ael!(&repo, "diff", "--base", &base, "HEAD")
        .args(["--fail-on-breaking", "--json"])
        .exits(i32::from(breaking))
        .json();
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
        let output = ael!(&repo, "contract", "--json")
            .args(targets)
            .exits(expected_exit);
        let batch: EditContractBatch = output.json();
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
            let wire: serde_json::Value = output.json();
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
    repo.with_kcl_mod("views", &[]).copy_dir(fixture!(
        "cli_contracts/compact_views_keep_inherited_conditions_and_dependency_origins"
    ));
    let render = |args: &[&str]| ael!(&repo).args(args).ok().stdout().to_owned();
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
