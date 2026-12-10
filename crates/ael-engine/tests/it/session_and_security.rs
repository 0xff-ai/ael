use std::fs;

use ael_ast::{SymbolIndex, SymbolKind};
use ael_engine::{
    AnchorResolution, CheckOptions, CheckReport, ContextOptions, DEFAULT_HISTORY_COMMIT_LIMIT,
    DiffTarget, Engine, EngineConfig, EngineError, GitRepo, GitRev, GuideTopic, KnownFindings,
    ShowQuery, ShowReport, SpecDir, SpecMutationOutcome, SpecPath,
};
use ael_model::{EntityKind, Rule, Severity, SymbolRef};
use ael_testkit::TestRepo;

use crate::{
    accepted_opts, assert_diag, assert_no_rule, frozen_head_opts, strict_opts,
    write_minimal_workspace,
};

#[test]
fn split_invalidation_reloads_only_stale_layers() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("initial commit");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // 1. Cold load refreshes spec and source; immediate repeat is a full cache hit.
    let s1 = engine.refresh_if_stale().unwrap();
    assert!(s1.spec_reloaded && s1.source_reloaded);
    assert!(!engine.refresh_if_stale().unwrap().any_reloaded());

    // 2. Editing source file rebuilds SymbolIndex ONLY (no KCL recompile).
    repo.write(
        "src/lib.rs",
        "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { 2 }\n",
    );
    let s3 = engine.refresh_if_stale().unwrap();
    assert!(!s3.spec_reloaded && s3.source_reloaded);
    assert_eq!(engine.cached_index().unwrap().resolve("beta").count(), 1);

    // 3. Editing `.ael/system.k` without changing `policy.ignore` recompiles KCL ONLY.
    repo.spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service updated." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run primary logic." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) {
    code = [
        impl.symbol("alpha", file = "src/lib.rs")
        impl.symbol("beta", file = "src/lib.rs")
    ]
}
"#,
    );
    let s4 = engine.refresh_if_stale().unwrap();
    assert!(s4.spec_reloaded && !s4.source_reloaded);

    // 4. Editing `.ael/kcl.mod` to change `[ael] ignore` reloads BOTH spec and source.
    repo.spec(
        "kcl.mod",
        "[package]\nname = \"repo\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\npacks = { path = \".gen/packs\" }\n\n[ael]\nignore = [\"generated/**\"]\n",
    );
    let s5 = engine.refresh_if_stale().unwrap();
    assert!(s5.spec_reloaded && s5.source_reloaded);

    // 5. OID-keyed Git revision cache sees new HEAD commit immediately while keeping prior OIDs.
    let diff_before = engine.diff(&GitRev::head(), &DiffTarget::Worktree).unwrap();
    assert!(!diff_before.diff.changes.is_empty());
    let entries_before = engine.cached_git_entries();
    assert!(entries_before > 0);

    repo.commit("second commit");
    let diff_after = engine.diff(&GitRev::head(), &DiffTarget::Worktree).unwrap();
    assert!(diff_after.diff.changes.is_empty());
    assert!(engine.cached_git_entries() > entries_before);
}

#[test]
fn spec_changes_against_a_base_with_ael_need_acceptance() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("spec baseline");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert!(engine.check(&CheckOptions::default()).unwrap().passed());

    // Edited, untracked, and deleted `.ael/` files each fail with an error.
    let system = fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    repo.spec(
        "system.k",
        &system.replace("Core service.", "Core service, edited."),
    );
    repo.spec("extra.k", "# untracked spec file\n");
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(report.is_readonly_spec_violation());
    assert!(!report.passed());
    for file in [".ael/system.k", ".ael/extra.k"] {
        assert_diag(
            report.diagnostics(),
            Rule::ModelReadonlySpec,
            Some(Severity::Error),
            file,
            file,
        );
    }

    // Accepting the change clears `model/readonly-spec` and the check passes.
    let accepted = engine.check(&accepted_opts()).unwrap();
    assert!(accepted.passed(), "{}", accepted.render_text());
    assert_no_rule(
        accepted.diagnostics(),
        Rule::ModelReadonlySpec,
        "accepted change",
    );

    // Committing the change makes it the base.
    repo.commit("accept spec change");
    assert!(engine.check(&CheckOptions::default()).unwrap().passed());
    repo.remove(".ael/extra.k");
    assert_diag(
        engine
            .check(&CheckOptions::default())
            .unwrap()
            .diagnostics(),
        Rule::ModelReadonlySpec,
        Some(Severity::Error),
        ".ael/extra.k",
        "deleted spec file",
    );
}

#[test]
fn accepting_a_spec_change_downgrades_nothing_else() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("spec baseline");
    repo.spec("extra.k", "# untracked spec file\n");
    repo.write("src/lib.rs", "pub fn renamed() -> i32 { 1 }\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let plain = engine.check(&CheckOptions::default()).unwrap();
    let accepted = engine.check(&accepted_opts()).unwrap();
    assert_diag(
        accepted.diagnostics(),
        Rule::BindBrokenAnchor,
        Some(Severity::Error),
        "alpha",
        "broken anchor with --yes",
    );
    assert!(!accepted.passed());
    assert!(!accepted.is_readonly_spec_violation());
    let without_spec_rule = |report: &ael_engine::CheckReport| {
        report
            .diagnostics()
            .iter()
            .filter(|d| d.rule != Rule::ModelReadonlySpec)
            .map(|d| (d.rule, d.severity, d.message.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(without_spec_rule(&plain), without_spec_rule(&accepted));
}

#[test]
fn accepting_a_spec_that_fails_to_compile_shows_its_errors() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("spec baseline");
    repo.spec("broken.k", "broken = (\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let schema_errors = |report: &ael_engine::CheckReport| {
        report
            .diagnostics()
            .iter()
            .filter(|d| d.rule == Rule::ModelSchema && d.severity == Severity::Error)
            .count()
    };

    let plain = engine.check(&CheckOptions::default()).unwrap();
    assert!(plain.is_readonly_spec_violation());
    assert!(schema_errors(&plain) > 0, "{}", plain.render_text());

    let accepted = engine.check(&accepted_opts()).unwrap();
    assert!(!accepted.passed());
    assert!(!accepted.is_readonly_spec_violation());
    assert_eq!(schema_errors(&plain), schema_errors(&accepted));
}

#[test]
fn a_spec_change_that_cannot_load_blocks_the_check_until_accepted() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("spec baseline");
    repo.spec("kcl.mod", "[package\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let blocked = engine.check(&CheckOptions::default()).unwrap();
    let ael_engine::CheckOutcome::ReadonlySpecBlocked { diagnostics } = &blocked.outcome else {
        panic!("{}", blocked.render_text());
    };
    assert!(
        diagnostics
            .iter()
            .any(|d| d.rule == Rule::ModelReadonlySpec && d.message.contains(".ael/kcl.mod")),
        "{}",
        blocked.render_text()
    );

    let err = engine.check(&accepted_opts()).unwrap_err();
    assert!(
        matches!(err, ael_engine::EngineError::Compile(_)),
        "{err:#}"
    );
}

#[test]
fn spec_is_writable_when_the_base_has_no_ael() {
    let mut repo = TestRepo::new();
    repo.write("README.md", "Before AEL.\n");
    repo.commit("code without a spec");
    write_minimal_workspace(&repo);
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&frozen_head_opts()).unwrap();
    assert!(report.passed(), "{}", report.render_text());
    assert_no_rule(
        report.diagnostics(),
        Rule::ModelReadonlySpec,
        "no base spec",
    );
}

fn only_new() -> CheckOptions {
    CheckOptions {
        only_new: true,
        ..CheckOptions::default()
    }
}

#[test]
fn an_implicit_base_is_absent_before_the_first_commit_or_outside_git() {
    for repo in [TestRepo::new(), TestRepo::non_git()] {
        write_minimal_workspace(&repo);
        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine.check(&CheckOptions::default()).unwrap();
        assert!(report.passed(), "{}", report.render_text());
        let report = engine.check(&only_new()).unwrap();
        assert!(report.passed() && report.known == Some(KnownFindings::default()));

        // An explicit base must resolve.
        assert!(engine.check(&frozen_head_opts()).is_err());
        let mut configured =
            Engine::new(EngineConfig::new(repo.root()).with_base(Some(GitRev::head()))).unwrap();
        assert!(configured.check(&CheckOptions::default()).is_err());
    }
}

#[test]
fn spec_fs_containment_and_spec_mutations() {
    // 1. Path validation table.
    for invalid in [
        "",
        "/etc/passwd.k",
        "../escape.k",
        "sub/../../escape.k",
        ".gen/refs.k",
        ".git/config.k",
        "notes.txt",
        ".notes",
        "dir/",
    ] {
        assert!(
            SpecPath::parse(invalid).is_err(),
            "expected err for {invalid:?}"
        );
    }
    assert_eq!(
        SpecPath::parse("./system/core.k").unwrap().segments(),
        &["system", "core.k"]
    );

    // 2. Structured EngineError variants & codes (`MissingCorpus` on empty dir).
    let empty = TestRepo::non_git();
    let mut empty_engine = Engine::new(EngineConfig::new(empty.root())).unwrap();
    let missing_err = empty_engine.map().unwrap_err();
    assert!(matches!(missing_err, EngineError::MissingCorpus));
    assert_eq!(missing_err.code(), "missing_corpus");

    let repo = TestRepo::non_git();
    write_minimal_workspace(&repo);

    // 3. Spec writes update the cache, and deletes are safe.
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let asm_spec = "import ael\n\nael.Assumption(\"followup\") {\n    title = \"Fixture\", statement = \"Added via architect write_spec.\"\n    if_broken = \"Re-evaluate write path.\"\n}\n";
    let followup_path = SpecPath::parse("assumptions/followup.k").unwrap();
    assert_eq!(
        engine.write_spec(&followup_path, asm_spec).unwrap(),
        SpecMutationOutcome::Written {
            path: ".ael/assumptions/followup.k".to_string(),
            bytes: asm_spec.len(),
        }
    );
    assert!(repo.path(".ael/assumptions/followup.k").exists());

    match engine
        .show(&ShowQuery::ByKind(EntityKind::Assumption))
        .unwrap()
    {
        ShowReport::ByKind { entities, .. } => {
            assert_eq!(entities.len(), 1);
            assert_eq!(entities[0].key.id.as_str(), "followup");
        }
        other => panic!("expected ByKind report, got {other:?}"),
    }

    assert_eq!(
        engine.delete_spec(&followup_path).unwrap(),
        SpecMutationOutcome::Deleted {
            path: ".ael/assumptions/followup.k".to_string(),
        }
    );
    assert!(!repo.path(".ael/assumptions/followup.k").exists());

    // 5. Symlink escape containment on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let outside = TestRepo::non_git();
        outside.write("victim.k", "secret");
        symlink(outside.path("victim.k"), repo.path(".ael/escape.k")).unwrap();
        symlink(outside.root(), repo.path(".ael/escape_dir")).unwrap();

        let spec_dir = SpecDir::new(repo.root());
        for rel in ["escape.k", "escape_dir/victim.k"] {
            let p = SpecPath::parse(rel).unwrap();
            assert!(spec_dir.write_k(&p, "pwned").is_err(), "{rel}");
            assert!(spec_dir.delete_k(&p).is_err(), "{rel}");
            assert_eq!(
                fs::read_to_string(outside.path("victim.k")).unwrap(),
                "secret"
            );
        }
    }
}

#[test]
fn scan_works_without_ael_dir() {
    let schema_err = "schema".parse::<GuideTopic>().unwrap_err().to_string();
    assert!(schema_err.contains("ael doc schema"), "{schema_err}");
    assert!("nonexistent".parse::<GuideTopic>().is_err());

    let bare = TestRepo::non_git();
    bare.write("src/main.rs", "pub fn entry() {}\n");
    let mut engine = Engine::new(EngineConfig::new(bare.root())).unwrap();
    let scan = engine
        .scan_report(&ael_engine::ScanOptions {
            symbols: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(scan.groups.items.len(), 1);
    let md = scan.render_markdown();
    assert!(md.contains("entry"), "{md}");
}

#[test]
fn engine_check_evaluates_active_change_freeze_and_waivers_end_to_end() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("legacy") { title = "Fixture", statement = "Legacy subsystem." }
ael.Component("caller") { title = "Fixture", statement = "Caller subsystem." }
impl.Bind(ref.component("legacy")) { owns = [impl.glob("src/legacy.rs")] }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller.rs")] }
"#,
        )
        .write("src/legacy.rs", "pub fn legacy_fn() {}\n")
        .write("src/caller.rs", "pub fn call_fn() {}\n");
    repo.commit("baseline");

    repo.spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("legacy") { title = "Fixture", statement = "Legacy subsystem." }
ael.Component("caller") {
    title = "Fixture", statement = "Caller subsystem."
    uses = [ref.component("legacy")]
    forbids = [ref.component("legacy")]
}
impl.Bind(ref.component("legacy")) { owns = [impl.glob("src/legacy.rs")] }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller.rs")] }
"#,
    )
    .spec(
        "changes/freeze_legacy.k",
        r#"import ael.change
import ael.ref

change.Change("freeze_legacy") {
    title = "Fixture", statement = "Freeze legacy callers."
    rationale = "Prevent new dependencies on legacy."
    base = "HEAD"
    deprecates = [ref.component("legacy")]
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("caller")]
            reason = "Temporary waiver during migration."
        }
    ]
}
"#,
    );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(!report.passed());
    assert_diag(
        report.diagnostics(),
        Rule::ArchDeprecatedCaller,
        None,
        "",
        "frozen legacy caller",
    );
    assert_no_rule(report.diagnostics(), Rule::ArchForbiddenDep, "waived rule");
    let eval = report.evaluated().unwrap();
    assert_eq!(eval.change_report.waived.len(), 1);
    assert_eq!(
        eval.change_report.waived[0].diagnostic.rule,
        Rule::ArchForbiddenDep
    );
}

#[test]
fn readonly_spec_base_catches_committed_signature_drift_as_error() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("v1");

    // Commit a signature mutation to an anchored operation so `git status` is clean.
    repo.write("src/lib.rs", "pub fn alpha(extra: i32) -> i32 { extra }\n");
    repo.commit("mutate signature");

    let base = GitRev::parse("HEAD~1").unwrap();

    // 1. The default check (compares vs HEAD) sees no drift.
    let mut locker = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let default_report = locker.check(&CheckOptions::default()).unwrap();
    assert!(default_report.passed());
    assert_no_rule(
        default_report.diagnostics(),
        Rule::DriftSignatureChanged,
        "default vs HEAD",
    );

    // 2. `--base HEAD~1` AND an engine whose default base is `HEAD~1` both fail with Error.
    let mut fresh =
        Engine::new(EngineConfig::new(repo.root()).with_base(Some(base.clone()))).unwrap();
    for (label, report) in [
        (
            "base_head_minus_1",
            locker
                .check(&CheckOptions {
                    base: Some(base),
                    ..CheckOptions::default()
                })
                .unwrap(),
        ),
        (
            "config_base",
            fresh.check(&CheckOptions::default()).unwrap(),
        ),
    ] {
        assert!(!report.passed(), "{label}");
        assert_diag(
            report.diagnostics(),
            Rule::DriftSignatureChanged,
            Some(Severity::Error),
            "HEAD~1",
            label,
        );
    }
}

#[test]
fn guard_critical_section_drift_blocks_bypass_and_ignores_unrelated_edits() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("wal") { title = "Fixture", statement = "Write-ahead log." }
ael.Invariant("wal_durability") {
    category = "safety"
    title = "Fixture", statement = "Committed batches must write and sync the WAL before returning."
    scope = [ref.component("wal")]
}
ael.Operation(ref.component("wal"), "commit") {
    preserves = [ref.invariant("wal_durability")]
    title = "Fixture", statement = "Commit a write batch."
}
impl.Bind(ref.component("wal")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("wal").operation("commit")) {
    code = [impl.symbol("commit", file = "src/batch.rs")]
}
impl.Bind(ref.invariant("wal_durability")) {
    verified_by = [impl.label("wal_fsync_barrier")]
}
"#,
        )
        .write(
            "src/batch.rs",
            r#"pub fn commit(skip_wal: bool) -> i32 {
    let _ = skip_wal;
    // @ael-label wal_fsync_barrier
    write_wal();
    fsync_wal();
    1
}

pub fn helper() -> i32 { 10 }
fn write_wal() {}
fn fsync_wal() {}
"#,
        );
    repo.commit("v1");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // 1. Unrelated helper edit + comment inside labeled section must NOT fire.
    repo.write(
        "src/batch.rs",
        r#"pub fn commit(skip_wal: bool) -> i32 {
    let _ = skip_wal;
    // @ael-label wal_fsync_barrier
    // extra comment
    write_wal();
    fsync_wal();
    1
}

pub fn helper() -> i32 { 42 }
fn write_wal() {}
fn fsync_wal() {}
"#,
    );
    let clean = engine.check(&CheckOptions::default()).unwrap();
    assert!(clean.passed(), "{:?}", clean.diagnostics());

    // 2. Wrapping the labeled section in `if !skip_wal` fires an error.
    repo.write(
        "src/batch.rs",
        r#"pub fn commit(skip_wal: bool) -> i32 {
    if !skip_wal {
        // @ael-label wal_fsync_barrier
        write_wal();
        fsync_wal();
    }
    1
}

pub fn helper() -> i32 { 42 }
fn write_wal() {}
fn fsync_wal() {}
"#,
    );
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(!report.passed());
    assert_diag(
        report.diagnostics(),
        Rule::DriftLabelModified,
        Some(Severity::Error),
        "wal_fsync_barrier",
        "critical section wrap",
    );
}

#[test]
fn git_rev_cache_retargets_moved_non_head_branch_and_tags() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("v1");

    // Point a non-HEAD branch, lightweight tag, and annotated tag at v1.
    repo.branch("release")
        .annotated_tag("v-ann", "v1 annotated");
    repo.git(&["tag", "v-light"]);

    // Advance `main` (`HEAD`) to v2.
    repo.spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service v2." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run primary logic." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("alpha", file = "src/lib.rs")]
}
"#,
    );
    repo.commit("v2");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    for rev_name in ["release", "v-light", "v-ann"] {
        let rev = GitRev::parse(rev_name).unwrap();
        assert!(
            !engine
                .diff(&rev, &DiffTarget::Worktree)
                .unwrap()
                .diff
                .changes
                .is_empty(),
            "expected diff vs `{rev_name}` at v1 to report changes"
        );
    }

    // Retarget branch and both tags to HEAD (v2) without moving HEAD itself.
    repo.branch("release")
        .annotated_tag("v-ann", "v2 annotated");
    repo.git(&["tag", "-f", "v-light", "HEAD"]);

    for rev_name in ["release", "v-light", "v-ann"] {
        let rev = GitRev::parse(rev_name).unwrap();
        let report = engine.diff(&rev, &DiffTarget::Worktree).unwrap();
        assert!(
            report.diff.changes.is_empty(),
            "moved `{rev_name}` must immediately resolve to v2, got: {:?}",
            report.diff.changes
        );
    }
}

#[test]
fn first_query_honors_ignore_and_graph_only_queries_skip_the_index() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.spec(
        "kcl.mod",
        "[package]\nname = \"repo\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\npacks = { path = \".gen/packs\" }\n\n[ael]\nignore = [\"generated/**\"]\n",
    )
    .spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run primary logic." }
impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**"), impl.glob("generated/**")]
}
impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("alpha", file = "src/lib.rs")]
}
"#,
    )
    .write("generated/gen.rs", "pub fn generated_fn() -> i32 { 9 }\n");
    repo.commit("workspace with ignore");

    // 1. Graph-only queries must NOT eagerly build SymbolIndex.
    let mut graph_only = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let _ = graph_only.map().unwrap();
    let _ = graph_only
        .show(&ShowQuery::ByKind(EntityKind::Component))
        .unwrap();
    let _ = graph_only.show(&ShowQuery::All).unwrap();
    let _ = graph_only
        .history("component.core", DEFAULT_HISTORY_COMMIT_LIMIT)
        .unwrap();
    assert!(graph_only.cached_workspace().is_some());
    assert!(graph_only.cached_index().is_none());

    // 2. First edit contract honors `[ael] ignore`.
    let mut contract_engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let batch = contract_engine
        .edit_contracts(&["generated/gen.rs".to_string()])
        .unwrap();
    assert!(
        !contract_engine
            .cached_index()
            .unwrap()
            .contains_file("generated/gen.rs")
    );
    let [ael_engine::EditContractItem::Ok { contract, .. }] = batch.items.as_slice() else {
        panic!("expected one contract: {batch:?}");
    };
    assert!(!contract.boundaries_enforced, "{contract:?}");
    assert!(contract.anchors.is_empty(), "{contract:?}");
}

#[test]
fn working_tree_dirty_lines_reports_modified_and_ignores_untracked_and_deleted() {
    let mut repo = TestRepo::new();
    repo.write(
        "src/tracked.rs",
        "pub fn one() -> i32 { 1 }\npub fn two() -> i32 { 2 }\npub fn three() -> i32 { 3 }\n",
    )
    .write("src/deleted.rs", "pub fn gone() {}\n");
    repo.commit("initial");

    repo.write(
        "src/tracked.rs",
        "pub fn one() -> i32 { 1 }\npub fn two() -> i32 { 22 }\npub fn three() -> i32 { 3 }\n",
    )
    .write("src/untracked.rs", "pub fn fresh() {}\n")
    .remove("src/deleted.rs");

    let dirty = GitRepo::new(repo.root()).working_tree_dirty_lines(&[
        "src/tracked.rs",
        "src/untracked.rs",
        "src/deleted.rs",
    ]);
    assert_eq!(
        dirty
            .get("src/tracked.rs")
            .map(|s| s.iter().copied().collect::<Vec<_>>()),
        Some(vec![2]),
        "expected only line 2 dirty in src/tracked.rs, got: {dirty:?}"
    );
    assert!(!dirty.contains_key("src/untracked.rs"));
    assert!(!dirty.contains_key("src/deleted.rs"));
}

#[test]
fn verification_symbol_ref_resolves_callable_methods() {
    let mut index = SymbolIndex::default();
    index.insert_verification_only(
        "tests/test_core.py",
        "\nimport unittest\n\nclass CoreTestCase(unittest.TestCase):\n    def test_alpha(self):\n        pass\n",
    );
    index.insert_verification_only("tests/consts.rs", "pub const THRESHOLD: usize = 42;\n");

    let method_sym = SymbolRef::in_file("CoreTestCase::test_alpha", "tests/test_core.py");
    let (res, matches) = AnchorResolution::resolve_verification(&index, &method_sym);
    assert_eq!(matches.len(), 1);
    assert!(
        matches!(res, AnchorResolution::Unique(span) if span.kind() == SymbolKind::Method && span.kind().is_callable()),
        "expected Unique callable Method, got {res:?}"
    );

    // Non-callable class and const symbols must be rejected as Missing.
    for (name, file) in [
        ("CoreTestCase", "tests/test_core.py"),
        ("THRESHOLD", "tests/consts.rs"),
    ] {
        let sym = SymbolRef::in_file(name, file);
        let (res, matches) = AnchorResolution::resolve_verification(&index, &sym);
        assert!(matches!(res, AnchorResolution::Missing), "{name}: {res:?}");
        assert!(matches.is_empty());
    }
}

#[test]
fn readonly_spec_cannot_be_bypassed_by_git_index_flags_or_untracked_config() {
    struct BypassCase {
        name: &'static str,
        mutate: fn(&TestRepo),
        needle: &'static str,
    }

    let cases = [
        BypassCase {
            name: "assume_unchanged_edit",
            mutate: |r| {
                r.git(&["update-index", "--assume-unchanged", ".ael/system.k"]);
                let orig = fs::read_to_string(r.path(".ael/system.k")).unwrap();
                r.spec(
                    "system.k",
                    &orig.replace("Core service.", "Tampered service."),
                );
            },
            needle: "",
        },
        BypassCase {
            name: "skip_worktree_edit",
            mutate: |r| {
                r.git(&["update-index", "--skip-worktree", ".ael/system.k"]);
                let orig = fs::read_to_string(r.path(".ael/system.k")).unwrap();
                r.spec(
                    "system.k",
                    &orig.replace("Core service.", "Skip-worktree tampered."),
                );
            },
            needle: "",
        },
        BypassCase {
            name: "show_untracked_no_extra_spec",
            mutate: |r| {
                r.git(&["config", "status.showUntrackedFiles", "no"]);
                r.spec("extra.k", "# unauthorized file\n");
            },
            needle: ".ael/extra.k",
        },
        BypassCase {
            name: "show_untracked_no_hidden_file",
            mutate: |r| {
                r.git(&["config", "status.showUntrackedFiles", "no"]);
                r.spec(".hidden", "");
            },
            needle: ".ael/.hidden",
        },
    ];

    for case in cases {
        let mut repo = TestRepo::new();
        write_minimal_workspace(&repo);
        repo.spec(
            "sub/nested.k",
            "import ael\nael.Requirement(\"nested_req\") { title = \"Fixture\", statement = \"Nested spec.\" }\n",
        );
        repo.commit("baseline");

        // Clean baseline with nested `.ael/sub/` directories must pass readonly-spec cleanly.
        let mut clean_engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let clean_report = clean_engine.check(&CheckOptions::default()).unwrap();
        assert!(
            clean_report
                .diagnostics()
                .iter()
                .all(|d| d.rule != Rule::ModelReadonlySpec),
            "{}: clean nested .ael/sub/ must not trigger model/readonly-spec: {:?}",
            case.name,
            clean_report.diagnostics()
        );

        (case.mutate)(&repo);

        let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = fresh.check(&CheckOptions::default()).unwrap();
        assert!(!report.passed(), "{}: must fail", case.name);
        assert_diag(
            report.diagnostics(),
            Rule::ModelReadonlySpec,
            Some(Severity::Error),
            case.needle,
            case.name,
        );
    }
}

#[test]
fn model_schema_keeps_healthy_directories_queryable_and_guards_deprecated_base() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("healthy") { title = "Fixture", statement = "Healthy component." }
impl.Bind(ref.component("healthy")) { owns = [impl.glob("src/healthy.rs")] }
"#,
        )
        .write("src/healthy.rs", "pub fn ok() {}\n");
    repo.commit("clean baseline");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // Establish a clean lockfile so we can verify partial graphs never overwrite it.
    engine.lock().expect("lock must succeed on clean workspace");
    let orig_lock = fs::read_to_string(repo.path(".ael/ael.lock")).unwrap();
    repo.commit("commit clean lockfile");

    // Healthy `show`, `context`, and `history` must emit no warning banner and omit `compile_errors` in JSON.
    let clean_show = engine.show(&ShowQuery::All).unwrap();
    let clean_ctx = engine
        .context(
            &["component.healthy".to_string()],
            &ContextOptions::default(),
        )
        .unwrap();
    let clean_history = engine
        .history("component.healthy", DEFAULT_HISTORY_COMMIT_LIMIT)
        .unwrap();
    assert!(clean_show.compile_errors().is_empty());
    assert!(clean_ctx.compile_errors.is_empty());
    assert!(clean_history.compile_errors.is_empty());
    assert!(!clean_show.render_markdown().contains("> **Warning:**"));
    assert!(!clean_ctx.render_markdown().contains("> **Warning:**"));
    assert!(!clean_history.render_markdown().contains("> **Warning:**"));
    assert!(
        !serde_json::to_string(&clean_show)
            .unwrap()
            .contains("compile_errors")
    );
    assert!(
        !serde_json::to_string(&clean_ctx)
            .unwrap()
            .contains("compile_errors")
    );
    assert!(
        !serde_json::to_string(&clean_history)
            .unwrap()
            .contains("compile_errors")
    );

    // Introduce a sibling directory with a `model/schema` error in the working tree.
    repo.spec(
        "broken/bad.k",
        r#"import ael
import ael.ref

ael.Component("broken") { title = "Fixture", statement = "Broken dir." }
ael.Requirement("r1") { title = "Fixture", statement = "R1." }
ael.Tradeoff("bad_trd") {
    title = "Fixture", statement = "Dup."
    rationale = "Why."
    sides = [
        ael.TradeoffSide { item = ref.requirement("r1"), direction = "improves", explanation = "up" }
        ael.TradeoffSide { item = ref.requirement("r1"), direction = "degrades", explanation = "down" }
    ]
}
"#,
    );

    // 1. `lock` refuses to overwrite `.ael/ael.lock` from a partial graph.
    let lock_err = engine
        .lock()
        .expect_err("lock must refuse incomplete workspace");
    assert!(
        matches!(lock_err, EngineError::Compile(_)),
        "expected EngineError::Compile, got {lock_err:?}"
    );
    assert_eq!(
        fs::read_to_string(repo.path(".ael/ael.lock")).unwrap(),
        orig_lock,
        "existing `.ael/ael.lock` must remain untouched on compile error"
    );

    // 2. `diff` refuses when worktree has `model/schema` errors.
    let diff_wt_err = engine
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .expect_err("diff must refuse broken worktree");
    assert!(
        matches!(diff_wt_err, EngineError::Compile(_)),
        "expected EngineError::Compile, got {diff_wt_err:?}"
    );
    assert!(
        diff_wt_err.to_string().contains("WORKTREE"),
        "expected error to identify WORKTREE: {diff_wt_err}"
    );

    // 3. `show`, `context`, and `history` keep healthy directories queryable AND surface the warning banner.
    let expected_banner = "> **Warning:** `.ael/` has 1 compile error(s); output reflects healthy directories only. Run `ael check` for details.";

    let shown = engine
        .show(&ShowQuery::All)
        .expect("show must succeed on healthy directory");
    assert_eq!(shown.compile_errors().len(), 1);
    let shown_md = shown.render_markdown();
    assert!(shown_md.starts_with(expected_banner), "{shown_md}");
    assert!(shown_md.contains("component.healthy"), "{shown_md}");

    let ctx = engine
        .context(
            &["component.healthy".to_string()],
            &ContextOptions::default(),
        )
        .expect("context must succeed on healthy directory");
    assert_eq!(ctx.compile_errors.len(), 1);
    let ctx_md = ctx.render_markdown();
    assert!(ctx_md.starts_with(expected_banner), "{ctx_md}");
    assert!(ctx_md.contains("component.healthy"), "{ctx_md}");

    let history = engine
        .history("component.healthy", DEFAULT_HISTORY_COMMIT_LIMIT)
        .expect("history must succeed on healthy directory");
    assert_eq!(history.compile_errors.len(), 1);
    let history_md = history.render_markdown();
    assert!(history_md.starts_with(expected_banner), "{history_md}");
    assert!(history_md.contains("component.healthy"), "{history_md}");

    // 4. `check` surfaces the located `model/schema` diagnostic.
    let report = engine
        .check(&CheckOptions::default())
        .expect("check must return ModelSchema diagnostic");
    assert!(!report.passed());
    assert_diag(
        report.diagnostics(),
        Rule::ModelSchema,
        Some(Severity::Error),
        "Tradeoff sides must reference distinct items",
        "live model/schema diagnostic",
    );

    // 5. Commit the broken directory, fix live workspace:
    //    - `diff` against broken base (`HEAD`) refuses with EngineError::Compile.
    //    - `arch/deprecated-caller` reports the base compile failure.
    repo.commit("base with broken dir");
    repo.remove(".ael/broken/bad.k");

    let diff_base_err = engine
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .expect_err("diff must refuse broken base");
    assert!(
        matches!(diff_base_err, EngineError::Compile(_)),
        "expected EngineError::Compile, got {diff_base_err:?}"
    );
    assert!(
        diff_base_err.to_string().contains("HEAD"),
        "expected error to identify base revision HEAD: {diff_base_err}"
    );

    repo.spec(
        "changes/dep.k",
        r#"import ael.change
import ael.ref

change.Change("dep") {
    title = "Fixture", statement = "Deprecate healthy."
    rationale = "Test base schema guard."
    base = "HEAD"
    deprecates = [ref.component("healthy")]
}
"#,
    );
    let dep_report = engine
        .check(&CheckOptions::default())
        .expect("check with broken base");
    assert!(!dep_report.passed());
    assert_diag(
        dep_report.diagnostics(),
        Rule::ArchDeprecatedCaller,
        Some(Severity::Error),
        "model/schema",
        "base model/schema guard",
    );
}

#[cfg(unix)]
#[test]
fn warm_engine_spec_cache_invalidates_when_symlink_planted_in_ael() {
    use std::os::unix::fs::symlink;

    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("baseline");

    let outside = TestRepo::non_git();
    outside.write("evil.k", "# outside\n");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let s1 = engine.refresh_if_stale().unwrap();
    assert!(s1.spec_reloaded);
    assert!(!engine.refresh_if_stale().unwrap().any_reloaded());

    // Planting a symlink under `.ael/` must invalidate the warm spec cache and fail compilation.
    symlink(outside.path("evil.k"), repo.path(".ael/link.k")).unwrap();
    let err = engine
        .refresh_if_stale()
        .expect_err("symlink planted in `.ael/` must invalidate cache and fail compile");
    assert!(
        matches!(err, EngineError::Compile(_)),
        "expected EngineError::Compile, got {err:?}"
    );

    // Removing the symlink restores a clean reload.
    fs::remove_file(repo.path(".ael/link.k")).unwrap();
    assert!(engine.refresh_if_stale().is_ok());
}

#[test]
fn planted_gen_file_under_readonly_spec_is_pruned_and_does_not_clear_unowned_file() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/owned.rs")] }
"#,
        )
        .write("src/owned.rs", "pub fn owned() -> i32 { 1 }\n");
    repo.commit("baseline");

    // Add an unowned source file and attempt to smuggle an `impl.Bind` inside `.ael/.gen/ael/impl/`.
    repo.write("src/unowned.rs", "pub fn rogue() -> i32 { 2 }\n");
    let evil_path = repo.path(".ael/.gen/ael/impl/evil.k");
    fs::create_dir_all(evil_path.parent().unwrap()).unwrap();
    fs::write(
        &evil_path,
        "import ael.ref\n_evil = Bind(ref.component(\"core\")) { owns = [glob(\"src/**\")] }\n",
    )
    .unwrap();

    let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = fresh
        .check(&CheckOptions::default())
        .expect("check should prune `.ael/.gen` and evaluate");
    assert!(!report.passed(), "unowned file must still fail check");
    assert_diag(
        report.diagnostics(),
        Rule::BindUnownedFile,
        Some(Severity::Error),
        "src/unowned.rs",
        "planted .ael/.gen/ael/impl/evil.k must not suppress bind/unowned-file",
    );
    assert!(
        !evil_path.exists(),
        "compiler must prune unexpected `.ael/.gen/ael/impl/evil.k`"
    );
}

#[test]
fn cross_crate_rust_workspace_imports_trigger_arch_forbidden_dep_with_forbid_detail() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Constraint("crate_isolation") {
    category = "security"
    title = "Fixture", statement = "caller_crate must never depend on forbidden_crate."
    scope = [ref.component("caller_crate")]
}

ael.Component("forbidden_crate") {
    title = "Fixture", statement = "Restricted internal crate."
}

ael.Component("caller_crate") {
    title = "Fixture", statement = "Caller crate."
    forbids = [
        ael.Forbid(ref.component("forbidden_crate")) {
            per = [ref.constraint("crate_isolation")]
            reason = "Enforce strict workspace crate boundary."
        }
    ]
}

impl.Bind(ref.component("forbidden_crate")) {
    owns = [impl.glob("crates/forbidden-crate/**")]
}

impl.Bind(ref.component("caller_crate")) {
    owns = [impl.glob("crates/caller-crate/**")]
}
"#,
        )
        .write(
            "crates/forbidden-crate/src/lib.rs",
            "pub mod secret;\npub struct TopLevel;\n",
        )
        .write("crates/forbidden-crate/src/secret.rs", "pub fn leak() {}\n")
        .write(
            "crates/caller-crate/src/lib.rs",
            r#"use forbidden_crate::secret::leak;
use forbidden_crate::TopLevel;

pub fn entry() {
    let _ = TopLevel;
    leak();
}
"#,
        );
    repo.commit("rust workspace forbidden dep");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(!report.passed());
    assert_no_rule(report.diagnostics(), Rule::ModelSchema, "clean schema");

    let forbidden: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep && d.severity == Severity::Error)
        .collect();
    assert_eq!(
        forbidden.len(),
        2,
        "expected both cross-crate Rust imports to trigger arch/forbidden-dep, got all diagnostics: {:#?}",
        report.diagnostics()
    );
    for needle in ["forbidden_crate::secret::leak", "forbidden_crate::TopLevel"] {
        let diag = forbidden
            .iter()
            .find(|d| d.message.contains(needle))
            .unwrap_or_else(|| {
                panic!("missing arch/forbidden-dep for `{needle}` in: {forbidden:#?}")
            });
        assert!(
            diag.message.contains("constraint.crate_isolation"),
            "missing Forbid `per` detail for `{needle}`: {}",
            diag.message
        );
        assert!(
            diag.message
                .contains("Enforce strict workspace crate boundary."),
            "missing Forbid `reason` detail for `{needle}`: {}",
            diag.message
        );
    }
}

#[test]
fn check_banner_doc_hints_resolved_verifiers_readonly_helper_and_barrel_file_note() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core service."
}

ael.Invariant("safe") {
    category  = "safety"
    title = "Fixture", statement = "Safety invariant."
    scope     = [ref.component("core")]
}

ael.Operation(ref.component("core"), "run") {
    title = "Fixture", statement = "Run work."
    preserves = [ref.invariant("safe")]
}

impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/core/**")]
}

impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("run_work")]
}

impl.Bind(ref.invariant("safe")) {
    verified_by = [
        impl.symbol("test_present"),
        impl.symbol("test_missing"),
    ]
}
"#,
        )
        .write("src/core/mod.rs", "pub fn run_work() -> i32 { 1 }\n")
        .write("src/lib.rs", "pub mod core;\n")
        .write(
            "tests/core_tests.rs",
            "#[test]\nfn test_present() {\n    assert_eq!(1, 1);\n}\n",
        );
    repo.commit("baseline");

    // 1. The banner names no role. The check prints resolved verifiers, `doc:` hints, and the
    //    barrel-file ignore hint on pure re-export `src/lib.rs`.
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(!report.is_readonly_spec_violation());
    let eval = report.evaluated().expect("evaluated check");
    assert_eq!(eval.resolved_verifiers, 1);
    assert_eq!(eval.total_verifiers, 2);
    let text = report.render_text();
    assert!(
        text.starts_with("ael check: "),
        "unexpected banner:\n{text}"
    );
    assert!(
        text.contains("verified by: 1/2 anchors resolved (not executed; run your test suite)"),
        "missing resolved verifiers summary:\n{text}"
    );
    assert!(
        text.contains("    doc: ael doc bind/missing-verifier"),
        "missing doc hint in rendered diagnostics:\n{text}"
    );
    assert!(
        text.contains("pure re-export/barrel file") && text.contains("[ael] ignore"),
        "missing barrel-file ignore note on src/lib.rs:\n{text}"
    );

    // 2. An explicit `HEAD` base with a clean `.ael/` is no violation.
    let ro_report = engine.check(&frozen_head_opts()).unwrap();
    assert!(
        ro_report.render_text().starts_with("ael check: "),
        "explicit base must not change the banner:\n{}",
        ro_report.render_text()
    );
    assert!(!ro_report.is_readonly_spec_violation());

    // 3. A check with edited `.ael/system.k` flags `is_readonly_spec_violation()`.
    repo.spec("system.k", "import ael\n# tampered\n");
    let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let blocked = fresh.check(&CheckOptions::default()).unwrap();
    assert!(blocked.is_readonly_spec_violation());
    assert!(
        blocked.render_text().starts_with("ael check: "),
        "the banner names no role:\n{}",
        blocked.render_text()
    );
}

#[test]
fn lock_is_current_tracks_missing_current_and_stale_lockfile_without_writing() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("baseline");

    let mut locker = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // 1. A missing lockfile is not current, and asking does not create one.
    assert!(!locker.lock_is_current().unwrap());
    assert!(!repo.path(".ael/ael.lock").exists());

    // 2. After `engine.lock()` the lockfile is current.
    locker.lock().unwrap();
    let lock_bytes_before = fs::read(repo.path(".ael/ael.lock")).unwrap();
    assert!(locker.lock_is_current().unwrap());

    // 3. A body-only edit keeps it current: the lock holds no code bodies.
    repo.write("src/lib.rs", "pub fn alpha() -> i32 { 99 }\n");
    assert!(locker.lock_is_current().unwrap());

    // 4. A signature edit makes it stale without mutating `.ael/ael.lock`.
    repo.write("src/lib.rs", "pub fn alpha() -> i64 { 99 }\n");
    assert!(!locker.lock_is_current().unwrap());
    assert_eq!(
        fs::read(repo.path(".ael/ael.lock")).unwrap(),
        lock_bytes_before,
        "lock_is_current must never write to `.ael/ael.lock`"
    );
}

#[test]
fn missing_lockfile_is_one_needs_lock_warning_that_fails_strict() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.commit("baseline");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(report.passed(), "{}", report.render_text());
    let [diag] = report.diagnostics() else {
        panic!("expected one diagnostic:\n{}", report.render_text());
    };
    assert_eq!(diag.rule, Rule::DriftNeedsLock);
    assert_eq!(diag.severity, Severity::Warning);
    assert!(
        diag.message.contains("`.ael/ael.lock` is missing") && diag.message.contains("1 "),
        "{}",
        diag.message
    );
    let strict = strict_opts();
    assert!(!engine.check(&strict).unwrap().passed());

    engine.lock().unwrap();
    repo.commit("lock");
    let locked = engine.check(&strict).unwrap();
    assert!(locked.passed(), "{}", locked.render_text());
}

#[test]
fn spec_dir_rejects_symlinked_ael_dir_and_fifo_target() {
    use std::os::unix::fs::symlink;
    use std::process::Command;

    // 1. Symlinked `.ael/` directory must be refused by write_k and delete_k.
    let linked = TestRepo::non_git();
    let outside = TestRepo::non_git();
    outside.write("system.k", "import ael\n");
    symlink(outside.root(), linked.path(".ael")).unwrap();
    let p = SpecPath::parse("system.k").unwrap();
    let sd = SpecDir::new(linked.root());
    assert!(sd.write_k(&p, "# pwned\n").is_err());
    assert!(sd.delete_k(&p).is_err());
    assert_eq!(
        fs::read_to_string(outside.path("system.k")).unwrap(),
        "import ael\n"
    );

    // 2. Non-regular FIFO target inside real `.ael/` must be refused without hanging.
    let repo = TestRepo::non_git();
    write_minimal_workspace(&repo);
    let fifo = repo.path(".ael/pipe.k");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let pipe_path = SpecPath::parse("pipe.k").unwrap();
    let real_sd = SpecDir::new(repo.root());
    assert!(real_sd.write_k(&pipe_path, "# nope\n").is_err());
    assert!(real_sd.delete_k(&pipe_path).is_err());
    assert!(fifo.symlink_metadata().is_ok());
}

#[test]
fn greenfield_spec_first_check_validates_pure_model_without_source_files() {
    let repo = TestRepo::non_git();
    let model = r#"import ael
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Computes values independently of the API."
    forbids = [ael.Forbid(ref.component("api")) { reason = "The core can run without the API." }]
    preserves = [ref.invariant("pure_core")]
}

ael.Component("api") {
    title = "API"
    statement = "Exposes core computations to clients."
    uses = [ael.Use(ref.component("core")) { purpose = "Delegates computations to the core." }]
}

ael.Invariant("pure_core") {
    category = "safety"
    title = "Pure core"
    statement = "The core computes results without calling the API."
    scope = [ref.component("core")]
}
"#;
    repo.with_kcl_mod("greenfield", &[]).spec("system.k", model);
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let options = CheckOptions::default();
    let report = engine.check(&options).unwrap();
    assert!(report.passed(), "{}", report.render_text());
    assert_eq!(report.error_count(), 0);
    assert_diag(
        report.diagnostics(),
        Rule::LintUnverifiedInvariant,
        Some(Severity::Warning),
        "pure_core",
        "spec before implementation",
    );

    let contradictory_model = model.replace(
        "    preserves =",
        "    uses = [ael.Use(ref.component(\"api\")) { purpose = \"Calls back into the API.\" }]\n    preserves =",
    );
    repo.spec("system.k", &contradictory_model);
    let report = engine.check(&options).unwrap();
    assert!(!report.passed(), "{}", report.render_text());
    assert_diag(
        report.diagnostics(),
        Rule::ArchForbiddenDep,
        Some(Severity::Error),
        "component.core declares `uses` on forbidden component component.api",
        "contradictory spec before implementation",
    );

    repo.spec("system.k", model)
        .write(
            "src/core.rs",
            r#"pub fn double(value: u8) -> u16 {
    u16::from(value) * 2
}

#[test]
fn computes_without_api() {
    assert_eq!(double(200), 400);
}
"#,
        )
        .spec(
            "bindings.k",
            r#"import ael.impl
import ael.ref

impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/core.rs")]
    code = [impl.symbol("double", file = "src/core.rs")]
}

impl.Bind(ref.invariant("pure_core")) {
    verified_by = [impl.symbol("computes_without_api", file = "src/core.rs")]
}
"#,
        );
    engine.lock().unwrap();
    let report = engine.check(&strict_opts()).unwrap();
    assert!(
        report.passed() && report.diagnostics().is_empty(),
        "{}",
        report.render_text()
    );
}

fn extract_fenced_kcl_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut in_kcl = false;
    let mut current = String::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if !in_kcl && trimmed == "```kcl" {
            in_kcl = true;
            current.clear();
        } else if in_kcl && trimmed == "```" {
            blocks.push(std::mem::take(&mut current));
            in_kcl = false;
        } else if in_kcl {
            current.push_str(line);
            current.push('\n');
        }
    }
    blocks
}

#[test]
fn guide_kcl_blocks_compile_and_pass_strict_check_with_negative_extension_check() {
    let authoring_md = GuideTopic::Authoring.markdown();
    let workflow_md = GuideTopic::Workflow.markdown();
    let overview_md = GuideTopic::Overview.markdown();

    let authoring_blocks = extract_fenced_kcl_blocks(authoring_md);
    assert_eq!(
        authoring_blocks.len(),
        3,
        "authoring.md should contain vertical slice, Endpoint schema, and Endpoint instance"
    );
    let workflow_blocks = extract_fenced_kcl_blocks(workflow_md);
    assert_eq!(
        workflow_blocks.len(),
        1,
        "workflow.md should contain the Change migration block"
    );
    assert!(
        extract_fenced_kcl_blocks(overview_md).is_empty(),
        "overview.md should not contain unverified KCL blocks"
    );

    // 1. Instantiate all 3 KCL blocks from authoring.md in one hermetic workspace.
    let mut auth_repo = TestRepo::new();
    auth_repo
        .with_kcl_mod("guide_authoring", &[])
        .write("src/ledger/posting.rs", "pub struct Ledger;\n")
        .write("src/accounts/balance.rs", "pub fn read_balance() {}\n")
        .write("src/api/http.rs", "pub fn put_entry() {}\n")
        .write(
            "tests/settlement.rs",
            "#[test]\nfn rejects_unbalanced_entry() {}\n",
        )
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("accounts") {
    title = "Fixture", statement = "Maintains cached account balances derived from committed ledger postings."
}

ael.Component("api") {
    title = "Fixture", statement = "Receives external client posting requests."
}

impl.Bind(ref.component("accounts")) {
    owns = [impl.glob("src/accounts/**")]
}

impl.Bind(ref.component("api")) {
    owns = [impl.glob("src/api/**")]
}
"#,
        )
        .spec("ledger/ledger.k", &authoring_blocks[0])
        .spec("ext/endpoint.k", &authoring_blocks[1])
        .spec("api/endpoints.k", &authoring_blocks[2]);
    auth_repo.commit("init authoring guide workspace");

    let mut engine = Engine::new(EngineConfig::new(auth_repo.root())).unwrap();
    engine.lock().expect("authoring guide blocks must compile");
    auth_repo.commit("lock authoring guide workspace");
    let report = engine
        .check(&strict_opts())
        .expect("authoring guide blocks must compile");
    assert!(
        report.passed() && report.diagnostics().is_empty(),
        "authoring.md KCL blocks failed strict check:\n{}",
        report.render_text()
    );

    // 2. Negative check: Endpoint with `idempotent = True` and missing `idempotency_header`
    //    must fail KCL `check:`.
    let neg_repo = TestRepo::non_git();
    neg_repo
        .with_kcl_mod("guide_neg", &[])
        .write("src/api/http.rs", "pub fn put_entry() {}\n")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("api") {
    title = "Fixture", statement = "Receives external client write requests."
}

impl.Bind(ref.component("api")) {
    owns = [impl.glob("src/api/**")]
}
"#,
        )
        .spec("ext/endpoint.k", &authoring_blocks[1])
        .spec(
            "api/bad_endpoint.k",
            r#"import ael.ref
import ext

ext.Endpoint(ref.component("api"), "bad_put") {
    title = "Fixture", statement = "Missing required idempotency header."
    idempotent = True
}
"#,
        );
    let mut neg_engine = Engine::new(EngineConfig::new(neg_repo.root())).unwrap();
    let neg_report = neg_engine
        .check(&CheckOptions::default())
        .expect("check returns structured ModelSchema diagnostic");
    assert!(!neg_report.passed());
    assert_diag(
        neg_report.diagnostics(),
        Rule::ModelSchema,
        Some(Severity::Error),
        "idempotent endpoints must declare idempotency_header",
        "negative Endpoint extension check",
    );

    // 3. Instantiate the workflow.md Change block in a hermetic workspace with its host entities.
    let mut wf_repo = TestRepo::new();
    wf_repo
        .with_kcl_mod("guide_workflow", &[])
        .write("src/legacy_signer.rs", "pub fn sign() {}\n")
        .write("src/gateway.rs", "pub fn refund() {}\n")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("legacy_signer") {
    title = "Fixture", statement = "Legacy static signing key component."
}

ael.State(ref.component("legacy_signer"), "signing_key") {
    title = "Fixture", statement = "Legacy static signing key material."
    form = "store"
    persistence = "memory"
    access = "shared_read"
}

ael.Component("gateway") {
    title = "Fixture", statement = "Payment gateway handling refunds."
    forbids = [ael.Forbid(ref.component("legacy_signer")) { reason = "Static signing keys are being retired." }]
}

ael.Operation(ref.component("gateway"), "refund") {
    title = "Fixture", statement = "Processes a refund request."
    reads = [ref.component("legacy_signer").state("signing_key")]
}

impl.Bind(ref.component("legacy_signer")) {
    owns = [impl.glob("src/legacy_signer.rs")]
}

impl.Bind(ref.component("gateway")) {
    owns = [impl.glob("src/gateway.rs")]
}
"#,
        );
    wf_repo.commit("init workflow base");
    let _ = std::process::Command::new("git")
        .current_dir(wf_repo.root())
        .args(["branch", "-M", "main"])
        .status();
    wf_repo.spec("changes/retire_legacy_signer.k", &workflow_blocks[0]);

    let mut wf_engine = Engine::new(EngineConfig::new(wf_repo.root())).unwrap();
    let wf_report = wf_engine
        .check(&CheckOptions {
            strict: true,
            yes: true,
            ..Default::default()
        })
        .expect("workflow guide Change block must compile");
    assert!(
        wf_report.passed() && wf_report.diagnostics().is_empty(),
        "workflow.md Change KCL block failed strict check:\n{}",
        wf_report.render_text()
    );
}

#[test]
fn doc_compact_templates_deduplicate_modules_and_helpers() {
    let report = ael_engine::doc_reference(
        &[
            "Component".to_owned(),
            "State".to_owned(),
            "Operation".to_owned(),
            "Flow".to_owned(),
            "impl.Bind".to_owned(),
        ],
        false,
    )
    .expect("variadic compact templates");
    let md = report.render_markdown();

    // Compact templates (no 5-column field tables, no repeated top banner).
    assert!(!md.contains("| Field | Type | Required |"), "{md}");
    assert!(!md.contains("# AEL ontology schema reference"), "{md}");
    assert!(md.contains("KCL template"), "{md}");
    assert!(md.contains("# auto-set:"), "{md}");
    assert!(md.contains("# inherits Entity:"), "{md}");
    assert!(md.contains("# check:"), "{md}");

    // Module `ael.arch` appears once for consecutive `Component` + `State`.
    assert_eq!(
        md.matches("## Module `ael.arch`").count(),
        1,
        "expected deduplicated ael.arch module header:\n{md}"
    );
    // Helper `EffectSpec` is shared by Operation & Flow but inlined only once.
    assert_eq!(
        md.matches("- `EffectSpec`").count(),
        1,
        "expected EffectSpec helper inlined once:\n{md}"
    );
    // `impl.Bind` surfaces `impl.glob` / `impl.symbol` constructors.
    assert!(md.contains("impl.glob("), "{md}");
    assert!(md.contains("impl.symbol("), "{md}");

    // Unknown topic returns typed UnknownTopic with `invalid_input` code.
    let err = ael_engine::doc_reference(&["bogus-topic".to_owned()], false)
        .expect_err("bogus topic must fail");
    assert!(matches!(err, EngineError::UnknownTopic(ref t) if t == "bogus-topic"));
    assert_eq!(err.code(), "invalid_input");
}

#[test]
fn rust_reexport_and_inline_forbidden_dep_explain_hop_and_collapse_inline_volume() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write(
            "src/lib.rs",
            "pub mod journal;\npub mod tx;\npub use tx::TxDb;\n",
        )
        .write(
            "src/tx/mod.rs",
            "pub struct TxDb;\nimpl TxDb { pub fn open() {} }\n",
        )
        .write("src/journal/reexp.rs", "use crate::TxDb;\npub fn a() {}\n")
        .write(
            "src/journal/inline.rs",
            concat!(
                "pub fn b() {\n",
                "    crate::tx::TxDb::open();\n",
                "    crate::tx::TxDb::open();\n",
                "    crate::tx::TxDb::open();\n",
                "    crate::tx::TxDb::open();\n",
                "}\n",
            ),
        )
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("root") {
    title = "Fixture", statement = "Crate root."
    uses = [ref.component("journal"), ref.component("tx")]
}
impl.Bind(ref.component("root")) { owns = [impl.glob("src/lib.rs")] }

ael.Component("tx") { title = "Fixture", statement = "Transaction engine." }
impl.Bind(ref.component("tx")) { owns = [impl.glob("src/tx/**")] }

ael.Component("journal") {
    title = "Fixture", statement = "WAL journal."
    forbids = [ref.component("tx")]
}
impl.Bind(ref.component("journal")) { owns = [impl.glob("src/journal/**")] }
"#,
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    let forbidden: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .collect();
    assert_eq!(
        forbidden.len(),
        2,
        "expected 1 re-export diagnostic + 1 collapsed inline diagnostic: {forbidden:#?}"
    );

    let reexp_diag = forbidden
        .iter()
        .find(|d| d.loc.as_ref().is_some_and(|l| l.file.ends_with("reexp.rs")))
        .expect("reexp.rs diagnostic");
    assert!(
        reexp_diag
            .message
            .contains("re-exported at `src/lib.rs:3` from `src/tx/mod.rs`"),
        "expected re-export hop explanation:\n{}",
        reexp_diag.message
    );

    let inline_diag = forbidden
        .iter()
        .find(|d| {
            d.loc
                .as_ref()
                .is_some_and(|l| l.file.ends_with("inline.rs"))
        })
        .expect("inline.rs diagnostic");
    assert!(
        inline_diag.message.contains("(+3 more in file)"),
        "expected collapsed inline occurrence count:\n{}",
        inline_diag.message
    );

    // Cross-crate disjoint ownership: `app forbids core` where `core` owns `crates/core-x/src/lib.rs`
    // and a separate component owns `crates/core-x/src/internal.rs`. Importing `core_x::Thing`
    // (re-exported via `pub use internal::Thing`) must STILL trigger `app forbids core`.
    let ws_repo = TestRepo::new();
    ws_repo
        .with_kcl_mod("ws", &[])
        .write(
            "crates/core-x/src/lib.rs",
            "pub mod internal;\npub use internal::Thing;\n",
        )
        .write("crates/core-x/src/internal.rs", "pub struct Thing;\n")
        .write(
            "crates/app/src/lib.rs",
            "use core_x::Thing;\npub fn run() {}\n",
        )
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core facade root."
    uses = [ref.component("core_internal")]
}
impl.Bind(ref.component("core")) { owns = [impl.glob("crates/core-x/src/lib.rs")] }

ael.Component("core_internal") { title = "Fixture", statement = "Core internals." }
impl.Bind(ref.component("core_internal")) { owns = [impl.glob("crates/core-x/src/internal.rs")] }

ael.Component("app") {
    title = "Fixture", statement = "App surface."
    forbids = [ref.component("core")]
}
impl.Bind(ref.component("app")) { owns = [impl.glob("crates/app/src/**")] }
"#,
        );
    let mut ws_engine = Engine::new(EngineConfig::new(ws_repo.root())).unwrap();
    let ws_rep = ws_engine.check(&CheckOptions::default()).unwrap();
    assert!(
        ws_rep.diagnostics().iter().any(|d| {
            d.rule == Rule::ArchForbiddenDep
                && d.message.contains("component.core")
                && d.loc
                    .as_ref()
                    .is_some_and(|l| l.file.ends_with("crates/app/src/lib.rs"))
        }),
        "cross-crate re-export must retain target crate root ownership:\n{:#?}",
        ws_rep.diagnostics()
    );
}

#[test]
fn extensible_parent_catchall_and_child_wildcard_globs_own_new_sibling_dirs() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("extensible_globs", &[])
        .write("src/adapter/bun.ts", "export const bunOnly = () => 1;\n")
        .write(
            "src/plugins/basic-auth/index.ts",
            "export const basicAuth = () => true;\n",
        )
        .write(
            "src/plugins/cache/index.ts",
            "export const cache = () => true;\n",
        )
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("adapter") {
    title = "Fixture", statement = "Runtime-specific adapter bindings."
}
impl.Bind(ref.component("adapter")) {
    owns = [impl.glob("src/adapter/**")]
}

ael.Component("plugins") {
    title = "Fixture", statement = "Runtime-portable plugin tree."
    forbids = [ael.Forbid(ref.component("adapter")) { reason = "Plugins must stay runtime-portable." }]
}
impl.Bind(ref.component("plugins")) {
    owns = [impl.glob("src/plugins/**")]
}

ael.Component("auth_plugins") {
    parent = ref.component("plugins")
    title = "Fixture", statement = "Authentication plugins matching the *-auth convention."
}
impl.Bind(ref.component("auth_plugins")) {
    owns = [impl.glob("src/plugins/*-auth/**")]
}
"#,
        );
    repo.commit("base");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let base_rep = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        base_rep.diagnostics().is_empty(),
        "baseline should be clean:\n{:#?}",
        base_rep.diagnostics()
    );

    // An engineer adds a brand-new sibling auth plugin AND an unrelated sibling plugin folder:
    // both stay owned (zero `bind/unowned-file`) without editing `.ael/`.
    repo.write(
        "src/plugins/hmac-auth/index.ts",
        "export const hmacAuth = () => true;\n",
    )
    .write(
        "src/plugins/custom/index.ts",
        "export const custom = () => true;\n",
    );

    let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let clean_rep = fresh.check(&CheckOptions::default()).unwrap();
    assert!(
        !clean_rep
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::BindUnownedFile),
        "new sibling dirs should be owned by wildcard/catch-all globs:\n{:#?}",
        clean_rep.diagnostics()
    );

    // Inspecting the new auth plugin targets `auth_plugins` via specificity, while importing the
    // forbidden `adapter` from either new sibling directory is blocked by inherited `forbids`.
    repo.write(
        "src/plugins/hmac-auth/index.ts",
        "import { bunOnly } from '../../adapter/bun'\nexport const hmacAuth = () => bunOnly();\n",
    )
    .write(
        "src/plugins/custom/index.ts",
        "import { bunOnly } from '../../adapter/bun'\nexport const custom = () => bunOnly();\n",
    );

    let mut bad_engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let bad_rep = bad_engine.check(&CheckOptions::default()).unwrap();
    assert!(
        bad_rep.diagnostics().iter().any(|d| {
            d.rule == Rule::ArchForbiddenDep
                && d.loc
                    .as_ref()
                    .is_some_and(|l| l.file.ends_with("src/plugins/hmac-auth/index.ts"))
        }),
        "new auth plugin must inherit parent forbids:\n{:#?}",
        bad_rep.diagnostics()
    );
    assert!(
        bad_rep.diagnostics().iter().any(|d| {
            d.rule == Rule::ArchForbiddenDep
                && d.loc
                    .as_ref()
                    .is_some_and(|l| l.file.ends_with("src/plugins/custom/index.ts"))
        }),
        "new catch-all sibling plugin must enforce parent forbids:\n{:#?}",
        bad_rep.diagnostics()
    );
}

#[test]
fn rust_external_forbids_match_component_ids_and_normalized_packages() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core."
    forbids = [ref.component("gix"), ref.component("runtime")]
}
ael.Component("gix") {
    title = "Fixture", statement = "Git library."
    external = True
}
ael.Component("runtime") {
    title = "Fixture", statement = "External runtime."
    external = True
}
impl.Bind(ref.component("runtime")) { packages = ["kcl-lang"] }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
"#,
        )
        .write(
            "src/lib.rs",
            "use gix::ObjectId;\nuse ::kcl_lang::run;\npub fn local() {}\n",
        );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    for target in ["component.gix", "component.runtime"] {
        assert!(
            report.diagnostics().iter().any(|diag| {
                diag.rule == Rule::ArchForbiddenDep && diag.message.contains(target)
            }),
            "{}",
            report.render_text()
        );
    }
}

#[test]
fn check_reports_one_lock_finding_per_shared_symbol_with_operation_decisions() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run." }
ael.Decision("component_storage") {
    title = "Fixture", statement = "Choose storage."
    rationale = "Keep the component simple."
    governs = [ref.component("core")]
}
ael.Decision("operation_contract") {
    title = "Fixture", statement = "Return the count."
    rationale = "Callers need the count."
    governs = [ref.component("core").operation("run")]
}
impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**")]
    code = [impl.symbol("run")]
}
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run")] }
"#,
        )
        .write("src/lib.rs", "pub fn run() -> u32 { 1 }\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let unlocked = engine.check(&CheckOptions::default()).unwrap();
    let [missing] = unlocked.diagnostics() else {
        panic!("expected one diagnostic:\n{}", unlocked.render_text());
    };
    assert_eq!(missing.rule, Rule::DriftNeedsLock);
    assert!(missing.message.contains("`.ael/ael.lock` is missing"));

    engine.lock().unwrap();
    repo.write("src/lib.rs", "pub fn run() -> u32 { 2 }\n");
    let body_only = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        body_only.diagnostics().is_empty(),
        "{}",
        body_only.render_text()
    );

    // An empty lock leaves both bindings of `run` unlocked: one warning names both.
    let lock_bytes = fs::read(repo.path(".ael/ael.lock")).unwrap();
    repo.write(".ael/ael.lock", "{}\n");
    let shared = engine.check(&CheckOptions::default()).unwrap();
    let [diag] = shared.diagnostics() else {
        panic!("expected one diagnostic:\n{}", shared.render_text());
    };
    assert_eq!(diag.rule, Rule::DriftNeedsLock);
    assert_eq!(diag.entity.as_ref().unwrap().kind, EntityKind::Operation);
    assert!(
        diag.message.ends_with("(also bound to component.core)"),
        "{}",
        diag.message
    );
    fs::write(repo.path(".ael/ael.lock"), lock_bytes).unwrap();

    repo.write("src/lib.rs", "pub fn run() -> u64 { 2 }\n");
    let report = engine.check(&CheckOptions::default()).unwrap();
    let [diag] = report.diagnostics() else {
        panic!("expected one diagnostic:\n{}", report.render_text());
    };
    assert_eq!(diag.rule, Rule::DriftSignatureChanged);
    assert_eq!(diag.severity, Severity::Error);
    assert_eq!(diag.entity.as_ref().unwrap().kind, EntityKind::Operation);
    let decisions: Vec<_> = diag
        .governing_decisions
        .iter()
        .map(|d| d.key.id.as_str())
        .collect();
    assert_eq!(decisions, ["operation_contract"]);
}

#[test]
fn only_new_check_includes_gitignored_tracked_source_in_the_baseline() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.write("unowned.ts", "export function unowned() {}\n");
    repo.commit("track unowned source");
    repo.write(".gitignore", "unowned.ts\n");
    repo.commit("ignore tracked source");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(!report.passed());
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|diag| diag.rule == Rule::BindUnownedFile)
    );
    let report = engine.check(&only_new()).unwrap();
    assert!(!report.passed());
    assert!(report.diagnostics().is_empty(), "{}", report.render_text());
}

#[test]
fn only_new_check_counts_known_findings_and_keeps_the_full_verdict() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.write("unowned.ts", "export function unowned() {}\n");
    repo.commit("base with an unowned file");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&only_new()).unwrap();
    assert!(report.diagnostics().is_empty(), "{}", report.render_text());
    assert_eq!(
        report.known,
        Some(KnownFindings {
            errors: 1,
            warnings: 1,
            spec_errors: 0,
        })
    );
    assert!(!report.passed());
    assert!(
        report
            .render_text()
            .ends_with("note: the full workspace check failed. Only new diagnostics are shown.\n")
    );
    assert!(!engine.check(&CheckOptions::default()).unwrap().passed());
}

#[test]
fn only_new_check_ignores_reexport_line_shifts() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("root") { title = "Fixture", statement = "Crate root." }
ael.Component("private") { title = "Fixture", statement = "Private API." }
ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids = [ref.component("private")]
}
impl.Bind(ref.component("root")) { owns = [impl.glob("src/lib.rs")] }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller.rs")] }
impl.Bind(ref.component("private")) { owns = [impl.glob("src/private.rs")] }
"#,
        )
        .write(
            "src/lib.rs",
            "mod private;\nmod caller;\npub use private::Secret;\n",
        )
        .write("src/private.rs", "pub struct Secret;\n")
        .write("src/caller.rs", "use crate::Secret;\npub fn call() {}\n");
    repo.commit("base");
    repo.write(
        "src/lib.rs",
        "// Barrel.\nmod private;\nmod caller;\npub use private::Secret;\n",
    );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        report.diagnostics().iter().any(|diag| {
            diag.rule == Rule::ArchForbiddenDep
                && diag.message.contains("re-exported at `src/lib.rs:4`")
        }),
        "{}",
        report.render_text()
    );
    let report = engine.check(&only_new()).unwrap();
    assert!(report.diagnostics().is_empty(), "{}", report.render_text());
}

#[test]
fn warm_baseline_check_reuses_diagnostics_without_reading_exported_blobs() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    repo.write("unowned.ts", "export function unowned() {}\n")
        .write(
            "baseline-only.txt",
            "blob needed only for snapshot export\n",
        );
    repo.commit("base");
    let opts = only_new();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let first = engine.check(&opts).unwrap();
    assert!(
        first
            .known
            .is_some_and(|known| known != KnownFindings::default())
    );

    let output = repo.git(&["rev-parse", "HEAD:baseline-only.txt"]);
    let oid = std::str::from_utf8(&output.stdout).unwrap().trim();
    repo.remove(&format!(".git/objects/{}/{}", &oid[..2], &oid[2..]));
    let second = engine.check(&opts).unwrap();
    assert_eq!(first.known, second.known);
    assert_eq!(first.diagnostics(), second.diagnostics());
}

#[test]
fn warm_baseline_check_invalidates_when_a_change_base_ref_moves() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).spec(
        "legacy.k",
        r#"import ael

ael.Component("legacy") { title = "Fixture", statement = "Legacy API.", external = True }
"#,
    );
    let older = repo.commit("before the caller");
    repo.spec(
        "caller.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Existing caller."
    uses = [ref.component("legacy")]
}
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/**")] }
"#,
    )
    .write("src/lib.rs", "pub fn call() {}\n")
    .write("unowned.ts", "export function unowned() {}\n");
    repo.commit("with the caller");
    repo.branch("migration-base");
    repo.spec(
        "changes/migration.k",
        r#"import ael.change
import ael.ref

change.Change("migration") {
    title = "Fixture", statement = "Migrate legacy callers."
    rationale = "Freeze the set of inbound callers."
    base = "migration-base"
    deprecates = [ref.component("legacy")]
}
"#,
    );
    let pinned = GitRev::parse(repo.commit("trusted base with active migration")).unwrap();
    let opts = CheckOptions {
        base: Some(pinned),
        ..only_new()
    };
    let has = |report: &CheckReport, rule| report.diagnostics().iter().any(|d| d.rule == rule);
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let full = engine
        .check(&CheckOptions {
            only_new: false,
            ..opts.clone()
        })
        .unwrap();
    assert!(has(&full, Rule::BindUnownedFile));
    let first = engine.check(&opts).unwrap();
    // The base has the unowned file, so only-new hides it.
    assert!(
        !has(&first, Rule::BindUnownedFile),
        "{}",
        first.render_text()
    );
    assert!(!has(&first, Rule::ArchDeprecatedCaller));

    repo.git(&["branch", "-f", "migration-base", &older]);
    let full = engine
        .check(&CheckOptions {
            only_new: false,
            ..opts.clone()
        })
        .unwrap();
    assert!(has(&full, Rule::ArchDeprecatedCaller));
    // A stale cached base would not have the deprecated caller, so only-new would show it.
    let second = engine.check(&opts).unwrap();
    assert!(
        !has(&second, Rule::ArchDeprecatedCaller),
        "{}",
        second.render_text()
    );
}

#[test]
fn bare_forbidden_import_reports_the_target_boundary_decision() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Constraint("portable_core") {
    category = "platform"
    title = "Fixture", statement = "The core uses only portable types."
    scope = [ref.component("middleware")]
}
ael.Requirement("cheap_storage") { title = "Fixture", statement = "Adapters store records cheaply." }
ael.Component("middleware") {
    title = "Fixture", statement = "Portable middleware."
    forbids = [ref.component("adapter")]
}
ael.Component("adapter") { title = "Fixture", statement = "Platform adapter." }
ael.Decision("adapter_boundary") {
    title = "Fixture", statement = "Host types stay in adapters."
    rationale = "Middleware should run on every host."
    motivated_by = [ref.constraint("portable_core")]
    governs = [ref.component("adapter")]
}
ael.Decision("adapter_storage") {
    title = "Fixture", statement = "Use an in-memory map."
    rationale = "Keep writes cheap."
    motivated_by = [ref.requirement("cheap_storage")]
    governs = [ref.component("adapter")]
}
impl.Bind(ref.component("middleware")) { owns = [impl.glob("src/middleware.ts")] }
impl.Bind(ref.component("adapter")) { owns = [impl.glob("src/adapter.ts")] }
"#,
        )
        .write(
            "src/middleware.ts",
            "import './adapter';\nexport function auth() {}\n",
        )
        .write("src/adapter.ts", "export function adapt() {}\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    let diagnostic = report
        .diagnostics()
        .iter()
        .find(|diag| diag.rule == Rule::ArchForbiddenDep)
        .unwrap_or_else(|| panic!("{}", report.render_text()));
    let decisions: Vec<_> = diagnostic
        .governing_decisions
        .iter()
        .map(|d| d.key.id.as_str())
        .collect();
    assert_eq!(decisions, ["adapter_boundary"]);
}

/// `core` owns `src/**` and forbids the external `gix` component.
const CORE_FORBIDS_GIX_SPEC: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core."
    forbids = [ref.component("gix")]
}
ael.Component("gix") { title = "Fixture", statement = "Git library.", external = True }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
"#;

#[test]
fn check_report_schema_covers_serialized_outcomes_and_closes_the_root() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", CORE_FORBIDS_GIX_SPEC)
        .write("src/lib.rs", "pub fn entry() {}\n");
    repo.commit("clean workspace");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let options = CheckOptions::default();
    let clean = engine.check(&options).unwrap();
    repo.write("src/lib.rs", "use gix::ObjectId;\npub fn entry() {}\n");
    let dirty = engine.check(&options).unwrap();
    repo.spec(
        "changes/migration.k",
        r#"import ael.change
import ael.ref

change.Change("migration") {
    title = "Fixture", statement = "Temporarily use the Git library."
    rationale = "Migration in progress."
    base = "HEAD"
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("core")]
            reason = "Temporary import."
        }
        change.Waiver {
            rule = "drift/signature-changed"
            scope = [ref.component("core")]
            reason = "Unused waiver."
        }
    ]
}
"#,
    );
    let waived = engine.check(&accepted_opts()).unwrap();
    repo.spec("kcl.mod", "[package\n");
    let blocked = engine.check(&options).unwrap();

    let schema = ael_engine::schema::schema_by_name("CheckReport").unwrap();
    assert_eq!(schema["$schema"], ael_engine::schema::SCHEMA_DIALECT);
    assert_eq!(schema["unevaluatedProperties"], false);
    let common = schema["properties"].as_object().unwrap();
    let branches = schema["oneOf"].as_array().unwrap();
    let assert_required_fields = |schema: &serde_json::Value, wire: &serde_json::Value| {
        for field in schema["required"].as_array().into_iter().flatten() {
            assert!(
                wire.get(field.as_str().unwrap()).is_some(),
                "{field}: {wire}"
            );
        }
    };

    for (report, status, has_diagnostics, has_waivers) in [
        (clean, "evaluated", false, false),
        (dirty, "evaluated", true, false),
        (waived, "evaluated", false, true),
        (blocked, "readonly_spec_blocked", true, false),
    ] {
        let wire = serde_json::to_value(report).unwrap();
        assert_eq!(wire["status"], status);
        assert_eq!(
            wire["diagnostics"]
                .as_array()
                .is_some_and(|v| !v.is_empty()),
            has_diagnostics,
            "{wire}"
        );
        for field in ["waived", "unused_waivers"] {
            assert_eq!(wire.get(field).is_some(), has_waivers, "{wire}");
            if has_waivers {
                assert!(!wire[field].as_array().unwrap().is_empty(), "{wire}");
            }
        }
        if has_waivers {
            let change = &wire["active_changes"][0];
            assert!(change.is_object() && change.get("description").is_none());
            assert_required_fields(&schema["$defs"]["Change"], change);
        }

        let branch = branches
            .iter()
            .find(|branch| branch["properties"]["status"]["const"] == status)
            .unwrap();
        assert!(branch.get("$ref").is_none(), "{branch}");
        assert!(branch.get("additionalProperties").is_none(), "{branch}");
        assert!(branch.get("unevaluatedProperties").is_none(), "{branch}");
        let specific = branch["properties"].as_object().unwrap();
        assert_required_fields(&schema, &wire);
        assert_required_fields(branch, &wire);
        let mut wire = wire.as_object().unwrap().clone();
        let unevaluated = |object: &serde_json::Map<String, serde_json::Value>| {
            object
                .keys()
                .filter(|key| !common.contains_key(*key) && !specific.contains_key(*key))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert!(unevaluated(&wire).is_empty(), "{wire:?}");
        wire.insert("extra".to_owned(), 1.into());
        assert_eq!(unevaluated(&wire), ["extra"]);
    }
}

#[test]
fn same_file_inline_rust_module_shadows_external_component() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", CORE_FORBIDS_GIX_SPEC)
        .write(
            "src/local.rs",
            "mod gix { pub struct ObjectId; }\nuse gix::ObjectId;\n",
        )
        .write("src/external.rs", "use gix::ObjectId;\n");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    let forbidden: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|diag| diag.rule == Rule::ArchForbiddenDep)
        .collect();
    assert_eq!(forbidden.len(), 1, "{forbidden:#?}");
    assert!(forbidden[0].message.contains("component.gix"));
    assert!(
        forbidden[0]
            .loc
            .as_ref()
            .unwrap()
            .file
            .ends_with("src/external.rs")
    );
}

#[test]
fn prospective_gitignored_source_matches_created_source_boundaries() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", CORE_FORBIDS_GIX_SPEC)
        .write(".gitignore", "/src/local/\n")
        .write("src/lib.rs", "pub fn entry() {}\n");
    repo.commit("track the ignore rule");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let file = "src/local/extra.rs";
    let paths = [file.to_owned(), "src/future.rs".to_owned()];
    for exists in [false, true] {
        if exists {
            repo.write(file, "pub fn extra() {}\n");
        }
        let batch = engine.edit_contracts(&paths).unwrap();
        for (index, item) in batch.items.iter().enumerate() {
            let ael_engine::EditContractItem::Ok { contract, .. } = item else {
                panic!("{item:?}");
            };
            let ignored = index == 0;
            assert_eq!(contract.exists, ignored && exists, "{item:?}");
            assert_eq!(contract.boundaries_enforced, !ignored, "{item:?}");
            assert_eq!(contract.forbids.is_empty(), ignored, "{item:?}");
        }
    }
}

#[test]
fn map_markdown_ends_with_a_newline() {
    let repo = TestRepo::new();
    write_minimal_workspace(&repo);
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let map = engine.map().unwrap();
    assert!(map.render_markdown().ends_with('\n'));
}

fn check_matches_cold(
    repo: &TestRepo,
    engine: &mut Engine,
    opts: &CheckOptions,
) -> ael_engine::CheckReport {
    let warm = engine.check(opts).unwrap();
    let mut cold = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let cold = cold.check(opts).unwrap();
    assert_eq!(
        serde_json::to_value(&warm).unwrap(),
        serde_json::to_value(&cold).unwrap(),
    );
    warm
}

#[test]
fn warm_check_matches_cold_across_barrel_manifest_and_worktree_changes() {
    const SPEC: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids = [ref.component("private")]
}
ael.Component("permitted") { title = "Fixture", statement = "Permitted." }
ael.Component("private") { title = "Fixture", statement = "Private." }

impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("permitted")) { owns = [impl.glob("src/permitted/**")] }
impl.Bind(ref.component("private")) { owns = [impl.glob("src/private/**")] }
"#;
    const CALLER: &str = "src/caller/index.mjs";
    const BARREL: &str = "src/permitted/gateway.mjs";
    const CLEAN_CALLER: &str = "export const value = 0;\n";
    const IMPORT: &str =
        "import { hidden } from '../permitted/gateway.mjs';\nexport const value = hidden;\n";
    const EMPTY_BARREL: &str = "export const hidden = 0;\n";
    const PRIVATE_BARREL: &str =
        "export * from '../private/origin.mjs';\nexport * from './empty.js';\n";

    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", SPEC)
        .write("package.json", r#"{"type":"commonjs"}"#)
        .write("src/private/origin.mjs", "export const hidden = 17;\n")
        .write("src/permitted/empty.js", "void 0;\n")
        .write(BARREL, EMPTY_BARREL)
        .write(CALLER, CLEAN_CALLER);
    repo.commit("initial corpus");
    let opts = frozen_head_opts();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let has_rule = |engine: &mut Engine, rule| {
        check_matches_cold(&repo, engine, &opts)
            .diagnostics()
            .iter()
            .any(|d| d.rule == rule)
    };

    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
    repo.write(CALLER, IMPORT).write(BARREL, PRIVATE_BARREL);
    assert!(!has_rule(&mut engine, Rule::ArchForbiddenDep));
    repo.write("package.json", r#"{"type":"module"}"#);
    assert!(has_rule(&mut engine, Rule::ArchForbiddenDep));
    repo.write(BARREL, EMPTY_BARREL);
    assert!(!has_rule(&mut engine, Rule::ArchForbiddenDep));
    repo.write(BARREL, PRIVATE_BARREL);
    assert!(has_rule(&mut engine, Rule::ArchForbiddenDep));
    repo.write(CALLER, CLEAN_CALLER);
    assert!(!has_rule(&mut engine, Rule::ArchForbiddenDep));
    repo.write(CALLER, IMPORT);
    assert!(has_rule(&mut engine, Rule::ArchForbiddenDep));
    repo.write("src/stray.ts", "export const unowned = true;\n");
    assert!(has_rule(&mut engine, Rule::BindUnownedFile));
    repo.remove("src/stray.ts");
    assert!(!has_rule(&mut engine, Rule::BindUnownedFile));

    fs::rename(
        repo.root().join(CALLER),
        repo.root().join("src/renamed.mjs"),
    )
    .unwrap();
    assert!(has_rule(&mut engine, Rule::BindUnownedFile));
    repo.spec(
        "system.k",
        &SPEC.replace("src/caller/**", "src/renamed.mjs"),
    );
    assert!(has_rule(&mut engine, Rule::ModelReadonlySpec));
    let accepted = CheckOptions {
        yes: true,
        ..opts.clone()
    };
    let locker = check_matches_cold(&repo, &mut engine, &accepted);
    assert!(
        !locker
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::BindUnownedFile)
    );
    repo.spec("system.k", SPEC);
    assert!(!has_rule(&mut engine, Rule::ModelReadonlySpec));
    repo.remove("src/renamed.mjs")
        .write(CALLER, CLEAN_CALLER)
        .write(BARREL, EMPTY_BARREL);

    let new_spec = SPEC.replace("Caller.", "Updated caller.");
    repo.spec("system.k", &new_spec);
    assert!(has_rule(&mut engine, Rule::ModelReadonlySpec));
    repo.commit("update trusted corpus");
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
    repo.spec("system.k", SPEC);
    assert!(
        check_matches_cold(&repo, &mut engine, &opts)
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::ModelReadonlySpec)
    );
    repo.spec("system.k", &new_spec);
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
}

#[test]
fn warm_check_detects_same_size_large_source_edit_with_restored_mtime() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    let rel = "src/lib.rs";
    let padding = format!("// {}\n", "x".repeat(128 * 1024));
    let original = format!("pub fn alpha() -> i32 {{ 1 }}\n{padding}");
    repo.write(rel, &original).write(
        "Cargo.toml",
        "[package]\nname = \"repo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.commit("initial corpus");

    let opts = CheckOptions::default();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"repo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
    let path = repo.root().join(rel);
    let mtime = fs::metadata(&path).unwrap().modified().unwrap();
    repo.write(rel, &original.replace("alpha", "other"));
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();

    let report = check_matches_cold(&repo, &mut engine, &opts);
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::BindBrokenAnchor)
    );
}

#[test]
fn warm_check_revalidates_file_anchors_outside_the_source_index() {
    let mut repo = TestRepo::new();
    write_minimal_workspace(&repo);
    let system = fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    repo.spec(
        "system.k",
        &system.replace(
            r#"impl.symbol("alpha", file = "src/lib.rs")"#,
            r#"impl.symbol("alpha", file = "src/lib.rs"), impl.file("README.md")"#,
        ),
    )
    .write("README.md", "Run instructions.\n");
    repo.commit("initial corpus");
    let opts = CheckOptions::default();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());

    repo.remove("README.md");
    let report = check_matches_cold(&repo, &mut engine, &opts);
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::BindBrokenAnchor)
    );

    repo.write("README.md", "Run instructions.\n");
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
}

#[test]
fn warm_check_matches_cold_after_go_module_changes() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids = [ref.component("private")]
}
ael.Component("private") { title = "Fixture", statement = "Private." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("cmd/**")] }
impl.Bind(ref.component("private")) { owns = [impl.glob("internal/**")] }
"#,
        )
        .write("go.mod", "module example.com/other\n")
        .write(
            "cmd/main.go",
            "package main\nimport _ \"example.com/repo/internal/private\"\n",
        )
        .write("internal/private/private.go", "package private\n");
    repo.commit("initial corpus");
    let opts = CheckOptions::default();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());

    repo.write("go.mod", "module example.com/repo\n");
    assert!(
        check_matches_cold(&repo, &mut engine, &opts)
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::ArchForbiddenDep)
    );
    repo.remove("go.mod");
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
}

#[test]
fn warm_check_revalidates_unindexed_import_targets() {
    let mut repo = TestRepo::new();
    let target = "private/extra.ts";
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids = [ref.component("private")]
}
ael.Component("private") { title = "Fixture", statement = "Private." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("caller/**")] }
impl.Bind(ref.component("private")) { owns = [impl.glob("private/**")] }
"#,
        )
        .write(".gitignore", "/private/extra.ts\n")
        .write("caller/main.ts", "import '../private/extra';\n")
        .write("private/known.ts", "export const known = true;\n");
    repo.commit("initial corpus");
    let opts = CheckOptions::default();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());

    repo.write(target, "export const extra = true;\n");
    assert!(
        check_matches_cold(&repo, &mut engine, &opts)
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::ArchForbiddenDep)
    );
    assert!(!engine.cached_index().unwrap().contains_file(target));
    repo.remove(target);
    assert!(check_matches_cold(&repo, &mut engine, &opts).passed());
}
