//! Pins and history written by earlier versions: the ID of an operation or state held its
//! component, and some kinds of entity no longer exist.

use std::fs;

use ael_engine::{
    DEFAULT_HISTORY_COMMIT_LIMIT, Engine, EngineConfig, PINS_REL_PATH, ProvenanceEvent,
};
use ael_model::{AgentDiagnostic, Rule, Severity};
use ael_testkit::{TestRepo, kcl};

use crate::{accepted_opts, open_engine};

const SPEC: &str = r#"
ael.Component("core") { title = "Core", statement = "Runs jobs.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
ael.Operation("run") {
    owner = ref.Component("core")
    title = "Run", statement = "Runs one job."
    binds = [impl.Bind {code = [impl.Symbol("run")]}]
}
ael.Operation("stop") {
    owner = ref.Component("core")
    title = "Stop", statement = "Stops the job."
    binds = [impl.Bind {code = [impl.Symbol("stop")]}]
}
"#;

const LIB: &str = "pub fn run(x: i32) -> i32 {\n    x\n}\n\npub fn stop() {}\n";

/// A repository whose pin file has the entries of `SPEC` under `<component>::<id>` keys, and the
/// pin file that the current version writes.
fn repo_with_old_pins() -> (TestRepo, String) {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", &kcl(SPEC))
        .write("src/lib.rs", LIB);
    open_engine(&repo).pin().unwrap();
    let current = fs::read_to_string(repo.path(PINS_REL_PATH)).unwrap();
    let old = current
        .replace("operation.run", "operation.core::run")
        .replace("operation.stop", "operation.core::stop");
    assert_ne!(old, current);
    repo.write(PINS_REL_PATH, &old);
    repo.commit("pins under the old ids");
    (repo, current)
}

fn needs_update(diagnostics: &[AgentDiagnostic]) -> Vec<&AgentDiagnostic> {
    let rule = |d: &&AgentDiagnostic| d.rule == Rule::PinNeedsUpdate;
    diagnostics.iter().filter(rule).collect()
}

#[test]
fn check_reports_old_pin_keys_once_and_pin_renames_them_without_changing_a_hash() {
    let (repo, current) = repo_with_old_pins();
    let mut engine = open_engine(&repo);

    let report = engine.check(&accepted_opts()).unwrap();
    let warnings = needs_update(report.diagnostics());
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:#?}")
    };
    assert_eq!(warning.severity, Severity::Warning);
    for part in [
        "2 entries",
        "`operation.core::run`",
        "`operation.run`",
        "`ael pin`",
    ] {
        assert!(
            warning.message.contains(part),
            "{part}: {}",
            warning.message
        );
    }

    let delta = engine.pin().unwrap().delta.unwrap();
    assert_eq!(delta.items.len(), 2, "{delta:?}");
    assert!(
        delta.items.iter().all(|item| item.contains("renamed to")),
        "{delta:?}"
    );
    let written = fs::read_to_string(repo.path(PINS_REL_PATH)).unwrap();
    assert_eq!(written, current);
    let report = engine.check(&accepted_opts()).unwrap();
    assert!(needs_update(report.diagnostics()).is_empty());
}

#[test]
fn an_entry_for_a_removed_kind_is_reported_and_dropped_by_pin() {
    let (mut repo, current) = repo_with_old_pins();
    let entry = r#""entities": {
    "constraint.wal_only": {"verifier_files": {"tests/wal.rs": {"content_hash": "00"}}},"#;
    repo.write(
        PINS_REL_PATH,
        &current.replacen("\"entities\": {", entry, 1),
    );
    repo.commit("pins of an older version");
    let mut engine = open_engine(&repo);

    let report = engine.check(&accepted_opts()).unwrap();
    let warnings = needs_update(report.diagnostics());
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:#?}")
    };
    assert_eq!(warning.severity, Severity::Warning);
    assert!(
        warning.message.contains("`constraint.wal_only`"),
        "{warning:?}"
    );
    assert!(!engine.pins_are_current().unwrap());
    engine.migrate_pins().unwrap_err();

    let delta = engine.pin().unwrap().delta.unwrap();
    let [removed] = delta.items.as_slice() else {
        panic!("{delta:?}")
    };
    assert!(
        removed.contains("`constraint.wal_only` (removed"),
        "{removed}"
    );
    let written = fs::read_to_string(repo.path(PINS_REL_PATH)).unwrap();
    assert_eq!(written, current);
    assert!(engine.pins_are_current().unwrap());
}

#[test]
fn pin_lists_a_signature_that_changed_under_an_old_key() {
    let (repo, _) = repo_with_old_pins();
    repo.write("src/lib.rs", &LIB.replace("x: i32", "x: i64"));
    let delta = open_engine(&repo).pin().unwrap().delta.unwrap();
    let (renamed, changed): (Vec<_>, Vec<_>) = delta
        .items
        .iter()
        .partition(|item| item.contains("renamed to"));
    assert_eq!((renamed.len(), changed.len()), (2, 1), "{delta:?}");
    assert!(changed[0].contains("operation.run"), "{delta:?}");
}

/// Subject and event of each commit in the history of `operation.write`, when `old` is the spec of
/// the commit before the one that declares it.
fn history_of_write(old: &str) -> Vec<(String, ProvenanceEvent)> {
    const COMPONENT: &str =
        "ael.Component(\"store\") { title = \"Store\", statement = \"Persists records.\" }\n";
    const CURRENT: &str = r#"
ael.Operation("write") {
    owner = ref.Component("store")
    title = "Write", statement = "Syncs a record before it returns."
    binds = [impl.Bind {code = [impl.Symbol("write_record")]}]
}
"#;
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", &kcl(&format!("{COMPONENT}{old}")));
    repo.commit("old notation");
    repo.spec("system.k", &kcl(&format!("{COMPONENT}{CURRENT}")));
    repo.commit("new notation");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .history("operation.write", DEFAULT_HISTORY_COMMIT_LIMIT)
        .unwrap();
    report
        .git
        .commits()
        .iter()
        .map(|commit| (commit.subject.clone(), commit.event))
        .collect()
}

#[test]
fn history_follows_an_operation_to_its_new_id() {
    // Released versions spelled the owner `ref.component`.
    for owner in ["ref.Component(\"store\")", "ref.component(\"store\")"] {
        // The name connects the revisions in the first spec, and only the anchor in the second.
        for old in [
            format!(
                r#"
ael.Operation({owner}, "purge") {{ title = "Purge", statement = "Drops old records." }}
ael.Operation({owner}, "write") {{ title = "Write", statement = "Adds one entry." }}
"#
            ),
            format!(
                r#"
ael.Operation({owner}, "append") {{ title = "Append", statement = "Adds one entry." }}
impl.Bind({owner}.operation("append")) {{ code = [impl.Symbol("write_record")] }}
"#
            ),
        ] {
            assert_eq!(
                history_of_write(&old),
                [
                    ("new notation".into(), ProvenanceEvent::Renamed),
                    ("old notation".into(), ProvenanceEvent::Introduced),
                ],
                "{old}"
            );
        }
    }
}
