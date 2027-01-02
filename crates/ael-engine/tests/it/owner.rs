//! Pins and history written by earlier versions: the ID of an operation or state held its
//! component, and some kinds of entity no longer exist.

use std::fs;

use ael_engine::{
    DEFAULT_HISTORY_COMMIT_LIMIT, DiffTarget, Engine, EngineConfig, GitRev, PINS_REL_PATH,
    ProvenanceEvent, SignatureDiff,
};
use ael_model::{AgentDiagnostic, PinState, Rule, Severity};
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
    let mut engine = open_engine(&repo);

    let report = engine.check(&accepted_opts()).unwrap();
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged
                && d.entity
                    .as_ref()
                    .is_some_and(|e| e.to_string() == "operation.run")),
        "{:#?}",
        report.diagnostics()
    );

    let delta = engine.pin().unwrap().delta.unwrap();
    let (renamed, changed): (Vec<_>, Vec<_>) = delta
        .items
        .iter()
        .partition(|item| item.contains("renamed to"));
    assert_eq!((renamed.len(), changed.len()), (2, 1), "{delta:?}");
    assert!(changed[0].contains("operation.run"), "{delta:?}");
}

#[test]
fn diff_and_contract_match_legacy_owner_qualified_pin_keys() {
    let (repo, _) = repo_with_old_pins();
    let mut engine = open_engine(&repo);

    let [before_contract] = crate::index_config::contracts(&mut engine, ["src/lib.rs"]);
    let before_run = before_contract
        .anchors
        .iter()
        .find(|a| a.symbol.ends_with("run"))
        .expect("run anchor");
    assert_eq!(before_run.pin_state, PinState::Match);

    repo.write("src/lib.rs", &LIB.replace("x: i32", "x: i64"));
    let mut engine = open_engine(&repo);

    let [after_contract] = crate::index_config::contracts(&mut engine, ["src/lib.rs"]);
    let after_run = after_contract
        .anchors
        .iter()
        .find(|a| a.symbol.ends_with("run"))
        .expect("run anchor");
    assert_eq!(after_run.pin_state, PinState::SignatureChanged);

    let diff = engine.diff(&GitRev::head(), &DiffTarget::Worktree).unwrap();
    assert!(
        diff.drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged
                && d.entity
                    .as_ref()
                    .is_some_and(|e| e.to_string() == "operation.run")),
        "{:#?}",
        diff.drift_findings
    );
    assert!(
        !diff
            .pinned_changes
            .iter()
            .any(|c| c.entity.to_string() == "operation.core::run"),
        "legacy base pin key must normalize instead of reporting removed/repointed: {:#?}",
        diff.pinned_changes
    );
}

#[test]
fn legacy_owner_qualified_pin_quotes_signature_drift_in_check_and_diff() {
    let (repo, _) = repo_with_old_pins();
    repo.write("src/lib.rs", &LIB.replace("x: i32", "x: i64"));
    let mut engine = open_engine(&repo);
    let expected = SignatureDiff {
        before: "pub fn run(x: i32) -> i32".into(),
        after: "pub fn run(x: i64) -> i32".into(),
        members: Vec::new(),
    };

    let report = engine.check(&accepted_opts()).unwrap();
    let check_finding = report
        .diagnostics()
        .iter()
        .find(|d| {
            d.rule == Rule::DriftSignatureChanged
                && d.entity
                    .as_ref()
                    .is_some_and(|e| e.to_string() == "operation.run")
        })
        .unwrap_or_else(|| panic!("{:#?}", report.diagnostics()));
    assert!(
        check_finding.message.ends_with(&expected.to_string()),
        "{check_finding:#?}"
    );

    let unpinned = engine.diff(&GitRev::head(), &DiffTarget::Worktree).unwrap();
    let diff_finding = unpinned
        .drift_findings
        .iter()
        .find(|d| {
            d.rule == Rule::DriftSignatureChanged
                && d.entity
                    .as_ref()
                    .is_some_and(|e| e.to_string() == "operation.run")
        })
        .unwrap_or_else(|| panic!("{:#?}", unpinned.drift_findings));
    assert!(
        diff_finding.message.ends_with(&expected.to_string()),
        "{diff_finding:#?}"
    );

    engine.pin().unwrap();
    let repinned = engine.diff(&GitRev::head(), &DiffTarget::Worktree).unwrap();
    let [change] = repinned.pinned_changes.as_slice() else {
        panic!("{:#?}", repinned.pinned_changes);
    };
    assert_eq!(change.entity.to_string(), "operation.run");
    assert_eq!(change.signature.as_ref(), Some(&expected));
}

#[test]
fn legacy_label_pin_entries_are_reported_and_removed_by_pin() {
    let (mut repo, current) = repo_with_old_pins();
    let with_labels = current.replacen(
        "\"operation.run\": {",
        "\"invariant.safe\": {\"labels\": {\"guard\": {\"scope_hashes\": [\"aa\"]}}},\n    \"operation.run\": {\n      \"labels\": {\"entry\": {\"scope_hashes\": [\"bb\"]}},",
        1,
    );
    assert_ne!(with_labels, current);
    repo.write(PINS_REL_PATH, &with_labels);
    repo.commit("pins with legacy labels");
    let mut engine = open_engine(&repo);

    let report = engine.check(&accepted_opts()).unwrap();
    let warnings = needs_update(report.diagnostics());
    let [warning] = warnings.as_slice() else {
        panic!("{warnings:#?}")
    };
    assert_eq!(warning.severity, Severity::Warning);
    assert!(warning.message.contains("impl.Label"), "{warning:?}");
    assert!(!engine.pins_are_current().unwrap());
    engine.migrate_pins().unwrap_err();

    let preview = engine.preview_pins().unwrap().delta.unwrap();
    assert_eq!(preview.items.len(), 2, "{preview:?}");
    assert!(
        preview.items.iter().all(|item| item.contains("impl.Label")),
        "{preview:?}"
    );

    let delta = engine.pin().unwrap().delta.unwrap();
    assert_eq!(delta.items, preview.items);
    let written = fs::read_to_string(repo.path(PINS_REL_PATH)).unwrap();
    assert_eq!(written, current);
    assert!(engine.pins_are_current().unwrap());
}

#[test]
fn non_source_repo_can_drop_file_only_removed_kind_but_refuses_source_backed_one() {
    let mut repo = TestRepo::new();
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("api") { **_doc }
            ael.Invariant("safe") {
                **_doc, category = "safety", scope = [ref.Component("api")]
                binds = [impl.Bind {verifiers = [impl.File("proof.txt")]}]
            }

            //- proof.txt
            original
        "#,
    );
    open_engine(&repo).pin().unwrap();
    let current = fs::read_to_string(repo.path(PINS_REL_PATH)).unwrap();
    let inject = |body| {
        current.replacen(
            "\"entities\": {",
            &format!("\"entities\": {{\"constraint.wal_only\": {{{body}}},"),
            1,
        )
    };

    // Source-backed removed kind is refused without an indexed language; file-only is dropped.
    repo.write(
        PINS_REL_PATH,
        &inject(r#""signatures":{"src::run":{"file":"src/lib.rs","signature_hash":"00"}}"#),
    );
    repo.commit("source-backed unknown kind");
    assert!(open_engine(&repo).pin().is_err());

    repo.write(
        PINS_REL_PATH,
        &inject(r#""verifier_files":{"proof.txt":{"content_hash":"00"}}"#),
    );
    repo.commit("file-only unknown kind");
    let delta = open_engine(&repo).pin().unwrap().delta.unwrap();
    assert!(
        delta
            .items
            .iter()
            .any(|i| i.contains("`constraint.wal_only` (removed")),
        "{delta:?}"
    );
    assert_eq!(
        fs::read_to_string(repo.path(PINS_REL_PATH)).unwrap(),
        current
    );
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
