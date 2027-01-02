//! 3-pass KCL compiler tests: `spec/import-isolation`, `spec/unresolved-ref` collisions,
//! `.ael/ext/*.k` repo-local extensions (1-arg and 2-arg component-scoped), `import ael.ref`,
//! declarative `impl.Bind` slots, `[ael] ignore` in `kcl.mod`, `Change` + `WaiverRule`
//! validation.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ael_kcl::{
    KclError, init_workspace_with_ignores, load_ignore_patterns, load_workspace,
    load_workspace_with_timeout,
};
use ael_model::{
    Confidentiality, DataIntegrity, EntityKey, EntityKind, FileRef, PackId, Privilege, Rule,
    Severity, SymbolRef, VerifierAnchor, VerifierKind, WaiverRule,
};
use ael_testkit::TestRepo;
use rstest::rstest;

use crate::check;

const PORTABLE_KCL_MOD: &str = "\
[package]
name = \"kcl_test_fixture\"
edition = \"v0.13.3\"
version = \"0.1.0\"

[dependencies]
ael = { path = \".gen/ael\" }
";

fn workspace(files: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", PORTABLE_KCL_MOD);
    for (path, content) in files {
        repo.write(path, content);
    }
    repo
}

#[test]
fn slow_kcl_evaluation_returns_a_compile_timeout() {
    let repo = workspace(&[(
        ".ael/slow.k",
        "_x = [i for i in range(5000) for j in range(5000) if j < 0]\n",
    )]);
    let timeout = Duration::from_millis(200);
    let started = Instant::now();
    let err = load_workspace_with_timeout(repo.root(), timeout).unwrap_err();
    let elapsed = started.elapsed();

    assert!(
        matches!(err.downcast_ref::<KclError>(), Some(KclError::CompileTimeout { timeout: actual }) if *actual == timeout),
        "{err:#}"
    );
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
}

#[rstest]
#[case::sibling_directory(
    r#"
        //- .ael/storage/wal.k
        ael.Component("wal") {**_doc}

        //- .ael/engine/core.k
        import ael
        import ..storage # error: spec/import-isolation
    "#
)]
#[case::sibling_file(
    r#"
        //- .ael/subsystems/a.k
        import ael
        import .b # error: spec/import-isolation

        //- .ael/subsystems/b.k
        ael.Component("b") {**_doc}
    "#
)]
#[case::change_by_absolute_path(
    r#"
        //- .ael/engine/core.k
        import ael
        import changes.foo # error: spec/import-isolation
    "#
)]
#[case::change_by_relative_path(
    r#"
        //- .ael/engine/core.k
        import ael
        import ..changes.foo # error: spec/import-isolation
    "#
)]
#[case::subsystem_from_a_change(
    r#"
        //- .ael/storage/wal.k
        ael.Component("wal") {**_doc}

        //- .ael/changes/foo.k
        import ael.change
        import ..storage # error: spec/import-isolation
        change.Change("foo") {title = "Fixture", statement = "S.", rationale = "R."}
    "#
)]
#[case::path_outside_the_workspace(
    r#"
        //- .ael/system.k
        import ael
        import ..ext # error: spec/import-isolation escapes the `.ael/` workspace
    "#
)]
fn import_isolation(#[case] fixture: &str) {
    check(fixture);
}

/// AEL exposes no KCL stdlib modules.
#[rstest]
fn stdlib_imports_are_rejected(
    #[values("file", "json", "yaml", "crypto", "datetime", "net")] module: &str,
) {
    check(
        &r#"
            //- .ael/system.k
            import ael
            import MODULE # error: spec/import-isolation
        "#
        .replace("MODULE", module),
    );
}

/// KCL would import the built-in package instead of the directory.
#[rstest]
fn directories_named_like_ambient_packages_cannot_be_imported(
    #[values("net", "datetime", "collection")] module: &str,
) {
    check(
        &r#"
            //- .ael/MODULE/value.k
            text = "Local."

            //- .ael/system.k
            import ael
            import MODULE # error: spec/import-isolation built-in
        "#
        .replace("MODULE", module),
    );
}

#[test]
fn duplicate_entity_id() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("dup") {**_doc}
            ael.Component("dup") {**_doc} # error: spec/duplicate-id duplicate entity id
        "#,
    );
}

#[test]
fn duplicate_change_id_across_files() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("core") {**_doc}

            //- .ael/changes/a.k
            change.Change("dup") {**_doc, rationale = "R."}

            //- .ael/changes/b.k
            change.Change("dup") {**_doc, rationale = "R."} # error: spec/duplicate-id duplicate active Change id
        "#,
    );
}

#[test]
fn waiver_rule_is_not_a_reference() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("core") {**_doc}

            //- .ael/changes/ref_rule.k
            _core = ref.Component("core")
            change.Change("ref_rule") {
                **_doc
                rationale = "R."
                waivers = [
                    change.Waiver {rule = _core, scope = [_core], reason = "R."} # error: spec/schema
                ]
            }
        "#,
    );
}

#[test]
fn waivers_name_one_waivable_rule() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("core") {**_doc}

            //- .ael/changes/bad_waiver.k
            _core = [ref.Component("core")]
            change.Change("bad_waiver") {
                **_doc
                rationale = "R."
                waivers = [
                    change.Waiver {rule = "arch/deprecated-caller", scope = _core, reason = "Not waivable."} # error: spec/invalid-waiver non-waivable rule
                    change.Waiver {rule = "spec/*", scope = _core, reason = "Model category."} # error: spec/invalid-waiver `spec/*`
                    change.Waiver {rule = "drift", scope = _core, reason = "Bare category."} # error: spec/invalid-waiver `drift`
                    change.Waiver {rule = "bogus/not-a-rule", scope = _core, reason = "Unknown rule."} # error: spec/invalid-waiver `bogus/not-a-rule`
                ]
            }
        "#,
    );
}

#[rstest]
#[case::unknown_pack(
    r#"
        //- .ael/kcl.mod
        [package]
        name = "bad"
        edition = "v0.13.3"
        version = "0.1.0"

        [dependencies]
        ael = { path = ".gen/ael" }

        [ael]
        packs = ["nonexistent"]

        //- .ael/system.k
        ael.Component("c") {**_doc}
    "#,
    &["unknown pack `nonexistent`"]
)]
#[case::dependency_outside_the_workspace(
    r#"
        //- outside/kcl.mod
        [package]
        name = "ext_dep"
        edition = "v0.13.3"
        version = "0.1.0"

        //- outside/lib.k
        secret = "nope"

        //- .ael/kcl.mod
        [package]
        name = "escape_dep"
        edition = "v0.13.3"
        version = "0.1.0"

        [dependencies]
        ael = { path = ".gen/ael" }
        ext_dep = { path = "../outside" }

        //- .ael/system.k
        import ael
        import ext_dep
        ael.Component("c") {title = "Fixture", statement = ext_dep.secret}
    "#,
    &["ext_dep", "outside `.ael/`"]
)]
#[case::ael_outside_the_workspace(
    r#"
        //- outside-ael/kcl.mod
        [package]
        name = "ael"
        edition = "v0.13.3"
        version = "0.1.0"

        //- outside-ael/base.k
        # spoofed ontology

        //- .ael/kcl.mod
        [package]
        name = "escape_ael"
        edition = "v0.13.3"
        version = "0.1.0"

        [dependencies]
        ael = { path = "../outside-ael" }

        //- .ael/system.k
        ael.Component("c") {**_doc}
    "#,
    &["ael", "outside `.ael/`"]
)]
fn invalid_manifests_are_rejected(#[case] fixture: &str, #[case] expected: &[&str]) {
    let repo = TestRepo::from_fixture(fixture);
    let message = format!("{:#}", load_workspace(repo.root()).unwrap_err());
    for text in expected {
        assert!(message.contains(text), "`{text}` is missing:\n{message}");
    }
}

#[test]
fn planted_files_in_gen_dir_are_pruned_and_never_compiled() {
    let repo = workspace(&[
        (
            ".ael/system.k",
            "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core component.\" }\n",
        ),
        (
            ".ael/.gen/ael/impl/evil.k",
            "import ael\nimport ael.ref\n\n\
             ael.Component(\"planted_evil\") { title = \"Fixture\", statement = \"Planted component.\", binds = [Bind {code = [glob(\"src/evil/**\")]}] }\n",
        ),
        (
            ".ael/.gen/ael/rogue_sub/extra.k",
            "import ael\nael.Component(\"planted_sub\") { title = \"Fixture\", statement = \"Planted subdir.\" }\n",
        ),
        (".ael/.gen/extra_dir/junk.k", "# rogue file\n"),
        (
            ".ael/.gen/packs/security/bind.k",
            "# stale disabled pack file\n",
        ),
    ]);

    let ws = load_workspace(repo.root()).expect("compile workspace after pruning .gen/");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors after pruning .gen/: {:?}",
        ws.graph.diagnostics
    );

    // Only the legitimate authored component compiled; planted entities & bindings never ran.
    assert_eq!(ws.graph.entities.len(), 1);
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "core"))
    );
    assert!(
        !ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "planted_evil"))
    );
    assert!(
        ws.graph
            .owned_globs(&EntityKey::new(EntityKind::Component, "core"))
            .is_empty(),
        "planted impl.Bind in `.ael/.gen/ael/impl/evil.k` must never take effect"
    );

    // All planted files and unexpected directories were deleted from `.ael/.gen/`.
    assert!(!repo.path(".ael/.gen/ael/impl/evil.k").exists());
    assert!(!repo.path(".ael/.gen/ael/rogue_sub").exists());
    assert!(!repo.path(".ael/.gen/extra_dir").exists());
    assert!(!repo.path(".ael/.gen/packs").exists());
}

#[test]
fn symlinked_gen_dir_and_gen_subdirs_are_rejected_without_writing_outside() {
    use std::os::unix::fs::symlink;

    // 1. Symlinked `.ael/.gen -> <outside_dir>` fails cleanly without writing anything outside.
    {
        let outside = TestRepo::non_git();
        let repo = TestRepo::from_fixture(
            r#"
                //- .ael/system.k
                ael.Component("core") { **_doc }
            "#,
        );
        symlink(outside.root(), repo.path(".ael/.gen")).unwrap();

        let err = load_workspace(repo.root()).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("symlink"),
            "expected symlink error for `.ael/.gen`, got: {msg}"
        );
        let outside_entries: Vec<_> = fs::read_dir(outside.root())
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            outside_entries.is_empty(),
            "symlinked `.ael/.gen` must not write anything to outside dir, found: {outside_entries:?}"
        );
    }

    // 2. Symlinked `.ael/.gen/ael -> <outside_dir>` fails cleanly without loading planted files
    //    or mutating `<outside_dir>`.
    {
        let outside = TestRepo::non_git();
        outside.write(
            "evil.k",
            "import ael\nael.Component(\"evil\") { title = \"Fixture\", statement = \"Evil.\" }\n",
        );
        let repo = TestRepo::from_fixture(
            r#"
                //- .ael/system.k
                ael.Component("core") { **_doc }
            "#,
        );
        fs::create_dir_all(repo.path(".ael/.gen")).unwrap();
        symlink(outside.root(), repo.path(".ael/.gen/ael")).unwrap();

        let err = load_workspace(repo.root()).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("symlink"),
            "expected symlink error for `.ael/.gen/ael`, got: {msg}"
        );
        assert!(
            outside.path("evil.k").is_file(),
            "outside dir contents must not be deleted through symlinked `.ael/.gen/ael`"
        );
        assert!(
            !outside.path("base.k").exists(),
            "ontology files must not be written into outside dir through symlinked `.ael/.gen/ael`"
        );
    }

    // 3. Symlinked file inside `.ael/.gen/ael/impl/bind.k -> <outside_file>` is rejected cleanly
    //    without overwriting `<outside_file>`.
    {
        let outside = TestRepo::non_git();
        outside.write("sentinel.txt", "untouched");
        let repo = TestRepo::from_fixture(
            r#"
                //- .ael/system.k
                ael.Component("core") { **_doc }
            "#,
        );
        fs::create_dir_all(repo.path(".ael/.gen/ael/impl")).unwrap();
        symlink(
            outside.path("sentinel.txt"),
            repo.path(".ael/.gen/ael/impl/bind.k"),
        )
        .unwrap();

        let err = load_workspace(repo.root()).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("symlink"),
            "expected symlink error for `.ael/.gen/ael/impl/bind.k`, got: {msg}"
        );
        assert_eq!(
            fs::read_to_string(outside.path("sentinel.txt")).unwrap(),
            "untouched"
        );
    }
}

#[rstest]
#[case::empty_entity_title(
    r#"
        //- .ael/system.k
        ael.Component("core") { title = "", statement = "Core." } # error: spec/schema title must be non-empty
    "#
)]
#[case::state_removed_field(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, form = "cache", guarantees = { durability = "Lost.", isolation = "Whole." } } # error: spec/schema Cannot add member 'form' to schema 'State'
    "#
)]
#[case::state_missing_guarantees(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, access = "owner_only" } # error: spec/schema attribute 'guarantees' of State is required
    "#
)]
#[case::state_missing_isolation(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, guarantees = { durability = "Lost." } } # error: spec/schema State must answer `guarantees.isolation`
    "#
)]
#[case::state_blank_durability(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, guarantees = { durability = " ", isolation = "Whole." } } # error: spec/schema State must answer `guarantees.durability`
    "#
)]
#[case::state_copy_without_freshness(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, derived_from = [ref.State("copy")], guarantees = { durability = "Lost.", isolation = "Whole." } } # error: spec/schema State with `derived_from` must answer `guarantees.freshness`
    "#
)]
#[case::state_empty_derived_from(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, derived_from = [], guarantees = { durability = "Lost.", isolation = "Whole.", freshness = "Current." } } # error: spec/schema State derived_from must be non-empty when set
    "#
)]
#[case::state_scalar_derived_from(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("src") { owner = ref.Component("c"), **_doc, guarantees = { durability = "Disk.", isolation = "Whole." } }
        ael.State("copy") { owner = ref.Component("c"), **_doc, derived_from = ref.State("src"), guarantees = { durability = "Lost.", isolation = "Whole.", freshness = "Current." } } # error: spec/schema expected [StateRef | ExternRef]
    "#
)]
#[case::state_freshness_without_source(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, guarantees = { durability = "Lost.", isolation = "Whole.", freshness = "Current." } } # error: spec/schema `guarantees.freshness` is only for a copy
    "#
)]
#[case::state_unknown_guarantee(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, guarantees = { durability = "Lost.", isolation = "Whole.", ordering = "FIFO." } } # error: spec/schema Cannot add member 'ordering' to `guarantees`
    "#
)]
#[case::state_guarantees_not_a_block(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("copy") { owner = ref.Component("c"), **_doc, guarantees = "Lost." } # error: spec/schema expected a `guarantees` block
    "#
)]
#[case::tradeoff_missing_rationale(
    r#"
        //- .ael/system.k
        ael.Requirement("r1") { **_doc }
        ael.Requirement("r2") { **_doc }
        ael.Tradeoff("t1") { # error: spec/schema Tradeoff rationale must be non-empty
            **_doc
            sides = [
                ael.TradeoffSide { item = ref.Requirement("r1"), direction = "improves", explanation = "better" }
                ael.TradeoffSide { item = ref.Requirement("r2"), direction = "degrades", explanation = "worse" }
            ]
        }
    "#
)]
#[case::waiver_empty_scope(
    r#"
        //- .ael/changes/fixture.k
        change.Change("mig") {
            **_doc
            rationale = "Why."
            waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [], reason = "temp" }] # error: spec/schema Waiver scope must be non-empty
        }
    "#
)]
#[case::change_empty_id(
    r#"
        //- .ael/changes/fixture.k
        change.Change("") { # error: spec/schema Change ID must be non-empty
            **_doc
            rationale = "Why."
        }
    "#
)]
#[case::empty_entity_statement(
    r#"
        //- .ael/system.k
        ael.Component("oops") { title = "Fixture", statement = "" } # error: spec/schema statement must be non-empty
    "#
)]
#[case::empty_entity_id(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.State("") { owner = ref.Component("c"), title = "Fixture", statement = "Empty ID.", guarantees = { durability = "None.", isolation = "None." } } # error: spec/schema Entity id must be non-empty
    "#
)]
#[case::tradeoff_duplicate_side_item(
    r#"
        //- .ael/system.k
        ael.Requirement("r1") { **_doc }
        ael.Tradeoff("t_dup") { # error: spec/schema Tradeoff sides must reference distinct items
            title = "Fixture", statement = "Duplicate side tension."
            rationale = "Why."
            sides = [
                ael.TradeoffSide { item = ref.Requirement("r1"), direction = "improves", explanation = "better" }
                ael.TradeoffSide { item = ref.Requirement("r1"), direction = "degrades", explanation = "worse" }
            ]
        }
    "#
)]
#[case::use_blank_purpose(
    r#"
        //- .ael/system.k
        ael.Component("rdb") { title = "Fixture", statement = "Snapshot writer." }
        ael.Component("replication") {
            title = "Fixture", statement = "Primary-to-replica streaming."
            uses = [ref.Component("rdb", purpose = "   ")] # error: spec/schema `purpose` on `ref.Component("rdb")` must be non-empty when set
        }
    "#
)]
#[case::forbid_blank_reason(
    r#"
        //- .ael/system.k
        ael.Component("edge") { **_doc }
        ael.Component("core") {
            **_doc
            forbids = [ref.Component("edge", reason = "   ")] # error: spec/schema `reason` on `ref.Component("edge")` must be non-empty when set
        }
    "#
)]
#[case::step_without_run_or_action(
    r#"
        //- .ael/system.k
        ael.Component("edge") { **_doc }
        ael.Flow("bad_flow") {
            title = "Fixture", statement = "Bad flow."
            steps = [ael.Step {on_error = ref.Flow("bad_flow")}] # error: spec/schema Step must declare run or action
        }
    "#
)]
#[case::step_blank_action(
    r#"
        //- .ael/system.k
        ael.Extern("edge") { **_doc }
        ael.Flow("bad_flow") {
            title = "Fixture", statement = "Bad flow."
            steps = [ael.Step { run = ref.Extern("edge"), action = "   " }] # error: spec/schema Step action must be non-empty when set
        }
    "#
)]
#[case::step_rejects_component_run(
    r#"
        //- .ael/system.k
        ael.Component("edge") { **_doc }
        ael.Flow("bad_flow") {
            **_doc
            steps = [ael.Step { run = ref.Component("edge") }] # error: spec/schema expected OperationRef | FlowRef | ExternRef
        }
    "#
)]
#[case::invariant_scope_rejects_requirement(
    r#"
        //- .ael/system.k
        ael.Requirement("r1") { **_doc }
        ael.Invariant("i1") {
            **_doc
            scope = [ref.Requirement("r1")] # error: spec/schema expected [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef]
        }
    "#
)]
#[case::invariant_rejects_removed_category(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Invariant("i1") {
            **_doc
            category = "safety" # error: spec/schema Cannot add member 'category' to schema 'Invariant'
            scope = [ref.Component("c")]
        }
    "#
)]
#[case::flow_recovers_rejects_operation(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Operation("op") { owner = ref.Component("c"), **_doc }
        ael.Flow("f") {
            **_doc
            recovers = [ref.Operation("op")] # error: spec/schema expected [StateRef | ComponentRef]
            steps = [ael.Step { action = "Recovers." }]
        }
    "#
)]
#[case::decision_motivated_by_rejects_component(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Decision("d") {
            **_doc
            rationale = "Why."
            motivated_by = [ref.Component("c")] # error: spec/schema expected [RequirementRef | InvariantRef | TradeoffRef]
        }
    "#
)]
#[case::decision_affects_rejects_requirement(
    r#"
        //- .ael/system.k
        ael.Requirement("r1") { **_doc }
        ael.Decision("d") {
            **_doc
            rationale = "Why."
            affects = [ref.Requirement("r1")] # error: spec/schema expected [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef]
        }
    "#
)]
#[case::tradeoff_through_rejects_requirement(
    r#"
        //- .ael/system.k
        ael.Requirement("r1") { **_doc }
        ael.Requirement("r2") { **_doc }
        ael.Tradeoff("t") {
            **_doc
            rationale = "Why."
            sides = [
                ael.TradeoffSide { item = ref.Requirement("r1"), direction = "improves", explanation = "better" }
                ael.TradeoffSide { item = ref.Requirement("r2"), direction = "degrades", explanation = "worse" }
            ]
            through = [ref.Requirement("r1")] # error: spec/schema expected [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef]
        }
    "#
)]
#[case::tradeoff_rejects_removed_via(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Requirement("r1") { **_doc }
        ael.Requirement("r2") { **_doc }
        ael.Tradeoff("t") {
            **_doc
            rationale = "Why."
            sides = [
                ael.TradeoffSide { item = ref.Requirement("r1"), direction = "improves", explanation = "better" }
                ael.TradeoffSide { item = ref.Requirement("r2"), direction = "degrades", explanation = "worse" }
            ]
            via = [ref.Component("c")] # error: spec/schema Cannot add member 'via' to schema 'Tradeoff'
        }
    "#
)]
#[case::change_motivated_by_rejects_component(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        //- .ael/changes/mig.k
        change.Change("mig") {
            **_doc
            rationale = "Why."
            motivated_by = [ref.Component("c")] # error: spec/schema expected [RequirementRef | InvariantRef | DecisionRef | TradeoffRef | AssumptionRef]
        }
    "#
)]
#[case::change_deprecates_rejects_decision(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Decision("d") { **_doc, rationale = "Why.", affects = [ref.Component("c")] }
        //- .ael/changes/mig.k
        change.Change("mig") {
            **_doc
            rationale = "Why."
            deprecates = [ref.Decision("d")] # error: spec/schema expected [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef]
        }
    "#
)]
#[case::blank_documented_title(
    r#"
        //- .ael/system.k
        ael.Component("c") { title = "   ", statement = "Runs." } # error: spec/schema title must be non-empty
    "#
)]
#[case::blank_documented_statement(
    r#"
        //- .ael/system.k
        ael.Component("c") { title = "C", statement = " \t " } # error: spec/schema statement must be non-empty
    "#
)]
#[case::blank_documented_description(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc, description = "   " } # error: spec/schema description must be non-empty when set
    "#
)]
#[case::blank_documented_rationale(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc, rationale = "   " } # error: spec/schema rationale must be non-empty when set
    "#
)]
#[case::blank_entity_id(
    r#"
        //- .ael/system.k
        ael.Component("   ") { **_doc } # error: spec/schema Entity id must be non-empty
    "#
)]
#[case::blank_entity_subtype(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc, subtype = "   " } # error: spec/schema Entity subtype must be non-empty when set
    "#
)]
#[case::blank_ref_id(
    r#"
        //- .ael/system.k
        ael.Component("c") {
            **_doc
            uses = [ael.ComponentRef { id = "   " }] # error: spec/schema reference id must be non-empty
        }
    "#
)]
#[case::blank_interface_compatibility(
    r#"
        //- .ael/system.k
        ael.Interface("api") { **_doc, mechanism = "api", compatibility = "   " } # error: spec/schema Interface compatibility must be non-empty when set
    "#
)]
#[case::blank_transition_condition(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Operation("seal") { owner = ref.Component("c"), **_doc, writes = [ref.State("log")] }
        ael.State("log") {
            owner = ref.Component("c")
            **_doc
            guarantees = { durability = "Disk.", isolation = "Whole." }
            phases = [ael.Phase("open"), ael.Phase("sealed")]
            transitions = [ael.Transition { from = ref.Phase("open"), to = ref.Phase("sealed"), via = [ref.Operation("seal")], condition = "  " }] # error: spec/schema Transition condition must be non-empty when set
        }
    "#
)]
#[case::blank_operation_pre(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Operation("op") { owner = ref.Component("c"), **_doc, pre = ["   "] } # error: spec/schema Operation pre entries must be non-empty
    "#
)]
#[case::blank_operation_post(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Operation("op") { owner = ref.Component("c"), **_doc, post = [""] } # error: spec/schema Operation post entries must be non-empty
    "#
)]
#[case::blank_operation_error_description(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Operation("op") { owner = ref.Component("c"), **_doc, errors = { bad = "   " } } # error: spec/schema Operation errors keys and descriptions must be non-empty
    "#
)]
#[case::blank_operation_error_key(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Operation("op") { owner = ref.Component("c"), **_doc, errors = { "  " = "Fails." } } # error: spec/schema Operation errors keys and descriptions must be non-empty
    "#
)]
#[case::blank_decision_rejected_alternative_value(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Decision("d") { **_doc, rationale = "Why.", affects = [ref.Component("c")], rejected_alternatives = { alt = "  " } } # error: spec/schema Decision rejected_alternatives keys and explanations must be non-empty
    "#
)]
#[case::blank_decision_rejected_alternative_key(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        ael.Decision("d") { **_doc, rationale = "Why.", affects = [ref.Component("c")], rejected_alternatives = { " " = "Slow." } } # error: spec/schema Decision rejected_alternatives keys and explanations must be non-empty
    "#
)]
#[case::blank_tradeoff_side_explanation(
    r#"
        //- .ael/system.k
        ael.Requirement("r1") { **_doc }
        ael.Requirement("r2") { **_doc }
        ael.Tradeoff("t") {
            **_doc
            rationale = "Why."
            sides = [
                ael.TradeoffSide { item = ref.Requirement("r1"), direction = "improves", explanation = "  " } # error: spec/schema TradeoffSide explanation must be non-empty
                ael.TradeoffSide { item = ref.Requirement("r2"), direction = "degrades", explanation = "worse" }
            ]
        }
    "#
)]
#[case::blank_assumption_if_broken(
    r#"
        //- .ael/system.k
        ael.Assumption("a") { **_doc, if_broken = "   " } # error: spec/schema Assumption if_broken must be non-empty
    "#
)]
#[case::blank_waiver_reason(
    r#"
        //- .ael/system.k
        ael.Component("c") { **_doc }
        //- .ael/changes/mig.k
        change.Change("mig") {
            **_doc
            rationale = "Why."
            waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("c")], reason = "   " }] # error: spec/schema Waiver reason must be non-empty
        }
    "#
)]
#[case::blank_change_base(
    r#"
        //- .ael/changes/mig.k
        change.Change("mig") { # error: spec/schema Change base must be non-empty
            **_doc
            base = "   "
            rationale = "Why."
        }
    "#
)]
#[case::blank_impl_purpose(
    r#"
        //- .ael/system.k
        ael.Component("c") {
            **_doc
            binds = [impl.Bind { code = [impl.Glob("src/**") { purpose = "   " }] }] # error: spec/schema Glob purpose must be non-empty when specified
        }
    "#
)]
#[case::blank_impl_symbol_name(
    r#"
        //- .ael/system.k
        ael.Component("c") {
            **_doc
            binds = [impl.Bind { code = [impl.Symbol("   ")] }] # error: spec/schema Symbol name must be non-empty
        }
    "#
)]
fn ontology_kcl_checks_reject_invalid_declarations(#[case] fixture: &str) {
    check(fixture);
}

#[test]
fn state_derived_from_accepts_multiple_state_and_extern_sources() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Component("cache_svc") { **_doc }
            ael.Extern("upstream_api") { **_doc }
            ael.State("primary") {
                owner = ref.Component("cache_svc")
                **_doc
                guarantees = { durability = "Disk.", isolation = "Serializable." }
            }
            ael.State("materialized") {
                owner = ref.Component("cache_svc")
                **_doc
                derived_from = [ref.State("primary"), ref.Extern("upstream_api")]
                guarantees = {
                    durability = "Lost on restart."
                    isolation = "Whole snapshots."
                    freshness = "At most 5 seconds behind primary and upstream_api."
                }
            }
        "#,
    );
    let ws = load_workspace(repo.root()).expect("compile derived_from list");
    assert!(!ws.graph.has_errors(), "{:#?}", ws.graph.diagnostics);
    let state = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::State, "materialized"))
        .and_then(ael_model::Entity::as_state)
        .expect("materialized state");
    assert_eq!(
        state.derived_from,
        vec![
            ael_model::DerivedFromTarget::State(ael_model::StateRef::new("primary").unwrap()),
            ael_model::DerivedFromTarget::Extern(
                ael_model::ExternRef::new("upstream_api").unwrap()
            ),
        ]
    );
}

#[test]
fn a_step_that_is_not_an_ael_step_is_reported_at_its_own_line() {
    check(
        r#"
            //- .ael/system.k
            ael.Component("edge") {**_doc}
            ael.Operation("save") {**_doc, owner = ref.Component("edge")}
            ael.Flow("upload") {
                **_doc
                steps = [
                    ael.Step {action = "Reads the request."}
                    "Checks the size." # error: spec/schema write `ael.Step {action = "..."}` around the text
                    ref.Operation("save") # error: spec/schema write `ael.Step {run = ref.Operation("save")}`
                    ael.Step(ref.Operation("save")) { # error: spec/schema `ael.Step` has no argument: write `ael.Step {run = ref.Operation("save")}`
                        action = "Replies."
                    }
                ]
            }
        "#,
    );
}

/// The entry is computed, so only KCL sees it, and KCL knows the line of the field.
#[test]
fn a_computed_step_of_the_wrong_type_is_reported_at_the_field() {
    check(
        r#"
            //- .ael/system.k
            _steps = ["Reads the request."]
            ael.Flow("upload") {
                **_doc
                steps = _steps # error: spec/schema expected [Step]
            }
        "#,
    );
}

#[test]
fn kcl_schema_error_isolates_directory_preserves_spans_and_suppresses_cascade() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            import ael
            import ael.ref

            ael.Component("root") {
                title = "Fixture", statement = "Root coordinator."
                uses = [
                    ref.Component("healthy_sub")
                    ref.Component("broken_sub")
                    ref.Component("really_missing")
                ]
            }

            //- .ael/healthy_sub/sub.k
            import ael
            ael.Component("healthy_sub") { title = "Fixture", statement = "Healthy subsystem." }

            //- .ael/broken_sub/sub.k
            import ael
            import ael.ref

            ael.Component("broken_sub") { title = "Fixture", statement = "Broken subsystem." }
            ael.Requirement("r1") { title = "Fixture", statement = "R1." }
            ael.Tradeoff("bad_t") {
                title = "Fixture", statement = "Dup."
                rationale = "Because."
                sides = [
                    ael.TradeoffSide { item = ref.Requirement("r1"), direction = "improves", explanation = "up" }
                    ael.TradeoffSide { item = ref.Requirement("r1"), direction = "degrades", explanation = "down" }
                ]
            }

            //- .ael/syntax_err/bad.k
            import ael
            ael.Component("syntax_sub") { title = "Fixture", statement = 
        "#,
    );

    let ws = load_workspace(repo.root()).expect("schema and syntax errors must return diagnostics");

    // Healthy directories still compile into the graph.
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "root"))
    );
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "healthy_sub"))
    );

    // Both failing directories emit located SpecSchema diagnostics (a syntax error may produce
    // multiple parser diagnostics for the same line).
    let schema_diags: Vec<_> = ws
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecSchema)
        .collect();
    assert!(
        schema_diags.len() >= 2,
        "expected SpecSchema diagnostics from both failing directories, got {schema_diags:?}"
    );

    let tradeoff_diag = schema_diags
        .iter()
        .find(|d| {
            d.message
                .contains("Tradeoff sides must reference distinct items")
        })
        .expect("tradeoff distinct-item SpecSchema diagnostic");
    let loc = tradeoff_diag.loc.as_ref().expect("tradeoff loc");
    assert!(loc.file.ends_with("broken_sub/sub.k"), "got {:?}", loc.file);
    assert_eq!(loc.line, 6, "expected exact Tradeoff line 6, got {:?}", loc);
    assert_eq!(
        tradeoff_diag.entity,
        Some(EntityKey::new(EntityKind::Tradeoff, "bad_t"))
    );

    let syntax_diag = schema_diags
        .iter()
        .find(|d| {
            d.loc
                .as_ref()
                .is_some_and(|l| l.file.ends_with("syntax_err/bad.k"))
        })
        .expect("syntax error SpecSchema diagnostic");
    assert_eq!(syntax_diag.severity, Severity::Error);

    // Unresolved-ref cascade into `broken_sub` is suppressed, while genuinely missing refs still fire.
    let unresolved: Vec<_> = ws
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecUnresolvedRef)
        .collect();
    assert_eq!(
        unresolved.len(),
        1,
        "expected only `component.really_missing` unresolved ref, got {unresolved:?}"
    );
    assert!(
        unresolved[0].message.contains("component.really_missing"),
        "got {:?}",
        unresolved[0]
    );
}

#[test]
fn three_pass_compiler_isolates_changes_ext_dir_and_manifest_ignores() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/kcl.mod
            [package]
            name = "kcl_test_fixture"
            edition = "v0.13.3"
            version = "0.1.0"

            [dependencies]
            ael = { path = ".gen/ael" }

            [ael]
            ignore = ["legacy/**", "generated/**"]

            //- .ael/ext/worker.k
            schema WorkerOp[_id: str](ael.Operation):
                id = _id
                subtype = "worker_op"
                retries: int = 1

            //- .ael/system.k
            ael.Requirement("fast") {
                title = "Fixture", statement = "Fast execution."
            }

            ael.Invariant("safe") {
                title = "Fixture", statement = "Never corrupts state."
                scope = [ref.Component("worker")]
            }

            //- .ael/worker/worker.k
            import ael
            import ael.impl
            import ael.ref
            import ext

            ael.Component("worker") {
                title = "Fixture", statement = "Background worker."
                satisfies = [ref.Requirement("fast")]
                preserves = [ref.Invariant("safe")]
                binds = [impl.Bind {code = [impl.Glob("src/core/**")]}]
            }

            ext.WorkerOp("dispatch") {
                owner = ref.Component("worker")
                title = "Fixture", statement = "Dispatch queued worker task."
                retries = 3
            }

            //- .ael/changes/migrate_worker.k
            change.Change("migrate_worker") {
                title = "Fixture", statement = "Migrate worker queue."
                rationale = "Eliminate lock contention."
                base = "origin/main"
                motivated_by = [ref.Requirement("fast")]
                deprecates = [ref.Component("worker")]
                waivers = [
                    change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("worker")], reason = "Transitional blocking call" }
                    change.Waiver { rule = "lint/orphan-requirement", scope = [ref.Component("worker")], reason = "Transitional requirement staging" }
                ]
            }
        "#,
    );

    assert!(!repo.path(".ael/.gen").exists());
    let ws = load_workspace(repo.root()).expect("load workspace");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );

    // Live graph has ONLY the 4 live entities (ext/ and changes/ stay outside live graph).
    assert_eq!(ws.graph.entities.len(), 4);
    assert!(
        ws.graph
            .resolve_exact("component.worker")
            .is_some_and(|e| e.key == EntityKey::new(EntityKind::Component, "worker"))
    );
    assert_eq!(
        ws.graph
            .owned_globs(&EntityKey::new(EntityKind::Component, "worker")),
        vec!["src/core/**"]
    );
    let dispatch = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Operation, "dispatch"))
        .expect("operation.dispatch");
    assert_eq!(dispatch.subtype.as_deref(), Some("worker_op"));
    assert_eq!(dispatch.extra.get("retries"), Some(&serde_json::json!(3)));
    assert!(dispatch.loc.is_some());

    // Manifest `[ael] ignore` loaded without KCL evaluation.
    assert_eq!(ws.settings.ignore, vec!["legacy/**", "generated/**"]);
    assert_eq!(
        load_ignore_patterns(&repo.path(".ael")).unwrap(),
        vec!["legacy/**", "generated/**"]
    );

    // Pass 3: Change + typed WaiverRules loaded accurately.
    assert_eq!(ws.active_changes.len(), 1);
    let chg = &ws.active_changes[0];
    assert_eq!(chg.id, "change.migrate_worker");
    assert_eq!(chg.base, "origin/main");
    assert_eq!(
        chg.deprecates,
        vec![ael_model::DeprecateTarget::Component(
            ael_model::ComponentRef::new("worker").unwrap()
        )]
    );
    assert_eq!(chg.waivers.len(), 2);
    assert_eq!(
        chg.waivers[0].rule,
        WaiverRule::Rule(Rule::ArchForbiddenDep)
    );
    assert_eq!(
        chg.waivers[1].rule,
        WaiverRule::Rule(Rule::LintOrphanRequirement)
    );
}

#[test]
fn change_rejects_the_old_base_rev_field() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Component("svc") {
                **_doc
            }

            //- .ael/changes/migrate.k
            change.Change("migrate") {
                **_doc
                rationale = "Old spelling."
                base_rev = "main"
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("load workspace");
    let schema_errors: Vec<_> = ws
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecSchema)
        .collect();
    assert!(
        schema_errors.iter().any(|d| d.message.contains("base_rev")),
        "`base_rev` must be a schema error, got {:?}",
        ws.graph.diagnostics
    );
    assert!(ws.active_changes.is_empty(), "{:?}", ws.active_changes);
}

#[test]
fn ext_and_stdlib_imports_are_permitted() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/ext/components.k
            schema RootExt[_id: str](ael.Component):
                id = _id
                subtype = "root_ext"

            //- .ael/ext/ops.k
            schema OpExt[_id: str](ael.Operation):
                id = _id
                subtype = "op_ext"

            //- .ael/system.k
            import ael
            import ext

            ext.RootExt("svc") {
                title = "Fixture", statement = "Root extended component."
            }

            //- .ael/sub/nested/core.k
            import ael
            import ael.ref
            import math
            import ext

            _unused = math.floor(1.5)

            ext.OpExt("run") {
                owner = ref.Component("svc")
                title = "Fixture", statement = "Execute service loop."
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("ext/ directory and stdlib imports permitted");
    assert!(
        !ws.graph.has_errors(),
        "expected zero errors, got {:?}",
        ws.graph.diagnostics
    );
    assert_eq!(ws.graph.entities.len(), 2);
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Operation, "run"))
    );
}

#[test]
fn load_ignore_patterns_works_without_ael_dir_and_without_touching_gen() {
    let empty = TestRepo::non_git();
    let empty_ignores = load_ignore_patterns(&empty.path(".ael")).unwrap();
    assert!(empty_ignores.is_empty());
    assert!(!empty.path(".ael").exists());

    let repo = TestRepo::non_git();
    repo.spec(
        "kcl.mod",
        "[package]\nname = \"ign\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n\
         [ael]\nignore = [\"ignored/**\"]\n",
    );
    let ignores = load_ignore_patterns(&repo.path(".ael")).unwrap();
    assert_eq!(ignores, vec!["ignored/**"]);
    assert!(!repo.path(".ael/.gen").exists());
}

#[test]
fn multilevel_extension_inheritance_and_root_import_isolation() {
    // 1. Multi-level extension hierarchy (`ChildOp` -> `BaseOp` -> `ael.Operation`) in `.ael/ext/`,
    //    plus a 2-arg `State` extension subclass inheriting `id` and `component` automatically.
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/ext/ops.k
            schema BaseOp[_id: str](ael.Operation):
                id = _id
                base_tag: str = "v1"

            schema ChildOp[_id: str](BaseOp):
                subtype = "child_op"
                priority: int = 10

            schema DomainState[_id: str](ael.State):
                id = _id
                subtype = "domain_state"
                sharded: bool = True

            //- .ael/system.k
            import ael
            import ael.ref
            import ext

            ael.Component("svc") { title = "Fixture", statement = "Core service." }
            ext.DomainState("store") { owner = ref.Component("svc"), title = "Fixture", statement = "Sharded state store.", guarantees = { durability = "None.", isolation = "Readers see whole entries." } }
            ext.ChildOp("handle") {
                owner = ref.Component("svc")
                title = "Fixture", statement = "Handle inbound request."
                reads = [ref.State("store")]
                priority = 42
            }
            ael.Operation("caller") {
                owner = ref.Component("svc")
                title = "Fixture", statement = "Call handle operation."
                calls = [ref.Operation("handle")]
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("multi-level 2-arg extension compiles");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );
    let handle = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Operation, "handle"))
        .expect("operation.handle");
    assert_eq!(handle.subtype.as_deref(), Some("child_op"));
    assert_eq!(handle.extra.get("priority"), Some(&serde_json::json!(42)));
    assert_eq!(handle.extra.get("base_tag"), Some(&serde_json::json!("v1")));

    let store = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::State, "store"))
        .expect("state.store");
    assert_eq!(store.subtype.as_deref(), Some("domain_state"));
    assert_eq!(store.extra.get("sharded"), Some(&serde_json::json!(true)));

    // 2. Root live file importing a subsystem directory directly is rejected.
    let bad = TestRepo::from_fixture(
        r#"
            //- .ael/engine/core.k
            ael.Component("core") { **_doc }

            //- .ael/system.k
            import ael
            import engine
            ael.Component("root") { title = "Fixture", statement = "Root." }
        "#,
    );
    let ws_bad = load_workspace(bad.root()).expect("returns SpecImportIsolation diagnostic");
    assert!(
        ws_bad
            .graph
            .diagnostics
            .iter()
            .any(|d| d.rule == Rule::SpecImportIsolation),
        "expected spec/import-isolation, got {:?}",
        ws_bad.graph.diagnostics
    );
}

#[test]
fn ref_constructors_and_impl_bind_slots() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Requirement("req_1") { title = "Fixture", statement = "Req 1." }
            ael.Invariant("inv_1") {
                title = "Fixture", statement = "Inv 1."
                scope = [ref.Component("auth")]
                binds = [
                    impl.Bind {
                        verifiers = [
                            impl.Symbol("test_issue_token"),
                            impl.Symbol("test_ttl"),
                            impl.File("fuzz/corpus/jwt.bin"),
                        ]
                    }
                ]
            }
            ael.Component("auth") {
                title = "Fixture", statement = "Auth service."
                satisfies = [ref.Requirement("req_1")]
                preserves = [ref.Invariant("inv_1")]
            }
            ael.Extern("tanstack") {
                title = "Fixture", statement = "Client data cache."
                binds = [
                    impl.Bind {
                        code = [impl.Package("@tanstack/react-query") {purpose = "Client data cache"}]
                    }
                ]
            }
            ael.State("tokens") {
                owner = ref.Component("auth")
                title = "Fixture", statement = "Token store."
                guarantees = { durability = "None.", isolation = "None." }
            }
            ael.Operation("issue") {
                owner = ref.Component("auth")
                title = "Fixture", statement = "Issue token."
                writes = [ref.State("tokens")]
                binds = [
                    impl.Bind {
                        code = [
                            impl.File("src/auth/issue.rs"),
                            impl.File("src/auth/mod.rs"),
                            impl.Symbol("issue_token"),
                            impl.Symbol("sign_jwt"),
                        ]
                    }
                ]
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("load workspace with ael.ref and impl.Bind slots");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );

    let state_key = EntityKey::new(EntityKind::State, "tokens");
    let op_key = EntityKey::new(EntityKind::Operation, "issue");
    let inv_key = EntityKey::new(EntityKind::Invariant, "inv_1");
    let pkg_key = EntityKey::new(EntityKind::Extern, "tanstack");
    assert!(ws.graph.entities.contains_key(&state_key));
    assert!(ws.graph.entities.contains_key(&op_key));

    let f_issue = FileRef::new("src/auth/issue.rs");
    let f_mod = FileRef::new("src/auth/mod.rs");
    assert_eq!(ws.graph.file_refs(&op_key), vec![&f_issue, &f_mod]);
    let s_issue = SymbolRef::new("issue_token");
    let s_jwt = SymbolRef::new("sign_jwt");
    assert_eq!(ws.graph.symbol_refs(&op_key), vec![&s_issue, &s_jwt]);
    let packages = ws.graph.packages(&pkg_key);
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0].name, "@tanstack/react-query");
    assert_eq!(
        ws.graph.package_purpose(&pkg_key, "@tanstack/react-query"),
        Some("Client data cache")
    );
    assert!(ws.graph.has_verifiers_for(&inv_key));
    let anchor = |kind, target: &str| VerifierAnchor {
        kind,
        target: target.to_string(),
    };
    assert_eq!(
        ws.graph.verifiers_for(&inv_key),
        vec![
            anchor(VerifierKind::Symbol, "test_issue_token"),
            anchor(VerifierKind::Symbol, "test_ttl"),
            anchor(VerifierKind::File, "fuzz/corpus/jwt.bin"),
        ]
    );
}

/// Schema errors of a component whose `code` list holds `anchor`, as `(line, message)`. The list
/// starts on line 7.
fn anchor_errors(anchor: &str) -> Vec<(u64, String)> {
    let repo = workspace(&[(
        ".ael/system.k",
        &format!(
            "import ael\nimport ael.impl\n\n\
             ael.Component(\"core\") {{\n    title = \"Core\", statement = \"Core.\"\n    \
             binds = [impl.Bind {{ code = [\n{anchor}\n] }}]\n}}\n"
        ),
    )]);
    let ws = load_workspace(repo.root()).expect("load workspace");
    ws.compile_errors()
        .into_iter()
        .map(|error| {
            assert_eq!(error.rule, Rule::SpecSchema, "{anchor}");
            let loc = error.loc.as_ref().expect("located error");
            assert!(loc.file.ends_with(".ael/system.k"), "{anchor}: {loc:?}");
            (loc.line, error.message.clone())
        })
        .collect()
}

#[test]
fn every_anchor_reports_wrong_values_where_they_are_written() {
    for (schema, field) in [
        ("Symbol", "name"),
        ("Glob", "pattern"),
        ("File", "path"),
        ("Package", "name"),
    ] {
        for (arguments, detail) in [
            // No config block: KCL alone would report the line of the `check` in the schema.
            (r#"("")"#, format!("{schema} {field} must be non-empty")),
            (
                r#"("") {purpose = "Runs."}"#,
                format!("{schema} {field} must be non-empty"),
            ),
            (
                r#"("a") {purpose = ""}"#,
                format!("{schema} purpose must be non-empty when specified"),
            ),
            ("()", "expected 1 positional argument, found 0".to_owned()),
            (
                r#" {purpose = "Runs."}"#,
                "expected 1 positional argument, found 0".to_owned(),
            ),
            (
                r#"("a", "Runs.")"#,
                "takes 1 positional argument but 2 were given".to_owned(),
            ),
            (
                r#"("a", purpose = "Runs.")"#,
                "unexpected keyword argument 'purpose'".to_owned(),
            ),
            (
                &format!(r#"("a") {{{field} = "b"}}"#),
                format!("`impl.{schema}` takes the {field} as its argument: remove `{field}`"),
            ),
            (
                r#"("a") {file = "src/a.rs"}"#,
                format!("Cannot add member 'file' to schema '{schema}'"),
            ),
        ] {
            let anchor = format!("impl.File(\"src/ok.rs\")\nimpl.{schema}{arguments}");
            let errors = anchor_errors(&anchor);
            let [(line, message)] = errors.as_slice() else {
                panic!("{anchor}: expected one error, got {errors:?}");
            };
            assert_eq!(*line, 8, "{anchor}: {message}");
            assert!(message.contains(&detail), "{anchor}: {message}");
        }
    }
}

#[test]
fn an_anchor_built_from_a_variable_or_helper_reports_the_line_of_its_schema() {
    for (anchor, line) in [
        (r#"*[impl.Symbol(name) for name in ["run", ""]]"#, 7),
        ("if True:\n    impl.File(\"\")", 8),
        ("impl.Symbol(\n    \"\"\n)", 7),
    ] {
        let errors = anchor_errors(anchor);
        assert!(
            matches!(errors.as_slice(), [(at, message)]
                if *at == line && message.contains("must be non-empty")),
            "{anchor}: {errors:?}"
        );
    }
}

#[test]
fn lowercase_anchor_functions_fail_where_they_are_written() {
    for (function, replacement) in [
        ("symbol", "Symbol"),
        ("glob", "Glob"),
        ("file", "File"),
        ("package", "Package"),
    ] {
        let errors = anchor_errors(&format!("impl.File(\"src/ok.rs\")\nimpl.{function}(\"a\")"));
        assert!(
            matches!(errors.as_slice(), [(8, msg)] if msg.contains(&format!("use `impl.{replacement}(...)` instead"))),
            "{function}: {errors:?}"
        );
    }
}
#[test]
fn multi_bind_security_pack_and_init_workspace_e2e() {
    let repo = TestRepo::non_git();

    // 1. Scaffold via `init_workspace_with_ignores` with `--pack security`.
    let report =
        init_workspace_with_ignores(repo.root(), Some("my-demo"), &[PackId::Security], &[])
            .unwrap();
    assert_eq!(report.package_name, "my_demo");
    assert_eq!(report.packs, vec![PackId::Security]);
    assert!(repo.path(".ael/kcl.mod").exists());
    assert!(repo.path(".ael/.gitignore").exists());
    // Refuses overwrite cleanly.
    assert!(init_workspace_with_ignores(repo.root(), None, &[], &[]).is_err());

    // 2. Two files whose entities have `impl.Bind` and `security.Bind`.
    repo.write_fixture(
        r#"
            //- .ael/arch.k
            import ael
            import ael.impl
            import ael.ref
            import packs.security as security

            ael.Invariant("valid_input") {
                title = "Fixture", statement = "Validated before priv."
                scope = [ref.Component("edge"), ref.Component("core")]
                binds = [impl.Bind {verifiers = [impl.Symbol("test_valid")]}]
            }

            ael.Component("edge") {
                title = "Fixture", statement = "Edge proxy."
                uses = [ref.Component("core")]
                preserves = [ref.Invariant("valid_input")]
                binds = [impl.Bind {code = [impl.Glob("src/edge/**"), impl.Glob("src/http/**"), impl.Symbol("EdgeServer")]}]
            }
            ael.Interface("http") {
                mechanism = "api", title = "Fixture", statement = "Public HTTP API."
                binds = [security.Bind {integrity = "untrusted", confidentiality = "public"}]
            }
            ael.Operation("ingest") {
                owner = ref.Component("edge")
                title = "Fixture", statement = "Ingest HTTP request."
                exposed_on = ref.Interface("http")
                calls = [ref.Operation("sanitize")]
            }
            ael.Operation("sanitize") {
                owner = ref.Component("edge")
                title = "Fixture", statement = "Validate and sanitize payload."
                calls = [ref.Operation("exec")]
                binds = [security.Bind {sanitizes = [ref.Invariant("valid_input")]}]
            }

            //- .ael/core.k
            import ael
            import ael.ref
            import packs.security as security

            ael.Component("core") {
                title = "Fixture", statement = "Privileged core."
                preserves = [ref.Invariant("valid_input")]
                binds = [security.Bind {privilege = "privileged"}]
            }
            ael.Operation("exec") {
                owner = ref.Component("core")
                title = "Fixture", statement = "Execute privileged operation."
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("compile scaffolded workspace with security pack");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );
    assert!(ws.packs.contains(&PackId::Security));
    let edge_key = EntityKey::new(EntityKind::Component, "edge");
    assert_eq!(
        ws.graph.owned_globs(&edge_key),
        vec!["src/edge/**", "src/http/**"]
    );
    let edge_server = SymbolRef::new("EdgeServer");
    assert_eq!(ws.graph.symbol_refs(&edge_key), vec![&edge_server]);
    assert_eq!(
        ws.graph
            .verifiers_for(&EntityKey::new(EntityKind::Invariant, "valid_input"))
            .len(),
        1
    );
    assert_eq!(
        ws.graph
            .component_privilege(&EntityKey::new(EntityKind::Component, "core")),
        Privilege::Privileged
    );
    assert_eq!(
        ws.graph
            .data_integrity(&EntityKey::new(EntityKind::Interface, "http")),
        DataIntegrity::Untrusted
    );
    assert_eq!(
        ws.graph
            .data_confidentiality(&EntityKey::new(EntityKind::Interface, "http")),
        Confidentiality::Public
    );
}

#[test]
fn pack_materialization_never_writes_outside_gen_packs() {
    let repo = TestRepo::from_fixture(
        r#"
            //- external_packs/kcl.mod
            # sentinel untouched

            //- external_packs/security/keep.txt
            keep

            //- .ael/kcl.mod
            [package]
            name = "pack_boundary"
            edition = "v0.13.3"
            version = "0.1.0"

            [dependencies]
            ael = { path = ".gen/ael" }
            packs = { path = "../external_packs" }

            [ael]
            packs = ["security"]

            //- .ael/system.k
            import ael
            import packs.security as security

            ael.Component("api") { title = "Fixture", statement = "API.", binds = [security.Bind {privilege = "untrusted"}] }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("compile workspace with built-in security pack");
    assert!(!ws.graph.has_errors(), "{:?}", ws.graph.diagnostics);
    assert_eq!(
        fs::read_to_string(repo.path("external_packs/kcl.mod")).unwrap(),
        "# sentinel untouched\n",
        "pack materialization must never overwrite an external packs directory"
    );
    assert!(
        repo.path("external_packs/security/keep.txt").is_file(),
        "external packs directory contents must remain untouched"
    );
    assert!(
        repo.path(".ael/.gen/packs/security/bind.k").is_file(),
        "built-in pack must materialize inside compiler-owned `.ael/.gen/packs`"
    );
}

#[test]
fn main_k_and_target_dir_are_compiled_and_id_kwarg_component_ref_discovered() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/main.k
            ael.Component("auth") { **_doc }
            ael.Operation("login") { owner = ref.Component(id = "auth"), **_doc }

            //- .ael/target/mod.k
            ael.Component("target_mod") { title = "Fixture", statement = "Target subsystem." }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("compile main.k and target/mod.k");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );
    let login = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Operation, "login"))
        .expect("operation.login from main.k");
    assert!(
        login.loc.is_some(),
        "Pass-1 discovery must extract source location for `ref.Component(id = ...)`"
    );
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "target_mod")),
        "`.ael/target/mod.k` must not be silently skipped"
    );
}

#[test]
fn component_uses_accepts_components_and_interfaces_with_an_optional_purpose() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Interface("rdb_format") {
                mechanism = "format"
                title = "Fixture", statement = "Binary snapshot format."
            }

            ael.Component("keyspace") {
                title = "Fixture", statement = "In-memory keyspace store."
            }

            ael.Component("rdb") {
                title = "Fixture", statement = "Snapshot writer."
                implements = [ref.Interface("rdb_format")]
            }

            ael.Component("replication") {
                title = "Fixture", statement = "Primary-to-replica streaming."
                uses = [
                    ref.Component("keyspace")
                    ref.Component("rdb", purpose = "Streams full RDB snapshots on PSYNC2 fallback.")
                    ref.Interface("rdb_format", purpose = "Sends snapshots to replicas.")
                ]
            }
        "#,
    );

    let ws = load_workspace(repo.root()).expect("compile workspace");
    assert!(!ws.graph.has_errors(), "{:#?}", ws.graph.diagnostics);

    let uses: Vec<_> = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Component, "replication"))
        .and_then(ael_model::Entity::as_component)
        .expect("replication component")
        .uses
        .iter()
        .map(|entry| (entry.key().to_string(), entry.purpose.as_deref()))
        .collect();
    assert_eq!(
        uses,
        [
            ("component.keyspace".into(), None),
            (
                "component.rdb".into(),
                Some("Streams full RDB snapshots on PSYNC2 fallback.")
            ),
            (
                "interface.rdb_format".into(),
                Some("Sends snapshots to replicas.")
            ),
        ]
    );
}

#[test]
fn component_forbid_and_simplified_flow_steps_compile_and_enforce_checks() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Requirement("layering") {
                title = "Fixture", statement = "Embedders link the core without the HTTP edge."
            }

            ael.Component("edge") {
                title = "Fixture", statement = "HTTP edge layer."
            }

            ael.Component("core") {
                title = "Fixture", statement = "Pure core domain."
                forbids = [
                    ref.Component("edge", per = ref.Requirement("layering"), reason = "Prevents circular layering.")
                ]
            }

            ael.Extern("edge_gateway") {
                title = "Fixture", statement = "External HTTP edge gateway."
            }

            ael.Operation("apply") {
                owner = ref.Component("core")
                title = "Fixture", statement = "Apply domain command."
            }

            ael.Flow("request_pipeline") {
                title = "Fixture", statement = "End-to-end request flow."
                steps = [
                    ael.Step {
                        run = ref.Extern("edge_gateway")
                        action = "Parses HTTP payload and authenticates caller."
                    }
                    ael.Step {run = ref.Operation("apply")}
                    ael.Step {action = "Emits structured audit log."}
                ]
            }
        "#,
    );

    let ws = load_workspace(repo.root())
        .expect("compile workspace with an explained forbid and each form of `ael.Step`");
    assert!(!ws.graph.has_errors(), "{:#?}", ws.graph.diagnostics);

    let core = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Component, "core"))
        .and_then(ael_model::Entity::as_component)
        .expect("core component");
    assert_eq!(core.forbids.len(), 1);
    assert_eq!(
        core.forbids[0].per.as_ref().map(ael_model::ForbidRule::key),
        Some(EntityKey::new(EntityKind::Requirement, "layering"))
    );
    assert_eq!(
        core.forbids[0].reason.as_deref(),
        Some("Prevents circular layering.")
    );

    let flow = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Flow, "request_pipeline"))
        .and_then(ael_model::Entity::as_flow)
        .expect("request_pipeline flow");
    assert_eq!(flow.steps.len(), 3);
    assert_eq!(
        flow.steps[0].action.as_deref(),
        Some("Parses HTTP payload and authenticates caller.")
    );
    assert_eq!(flow.steps[1].action, None);
    assert_eq!(flow.steps[2].run, None);
    assert_eq!(
        flow.steps[2].action.as_deref(),
        Some("Emits structured audit log.")
    );

    // Duplicate `forbids` target emits `spec/invalid-dependency`.
    let bad = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Component("edge") { **_doc }
            ael.Component("core") {
                **_doc
                forbids = [
                    ref.Component("edge")
                    ref.Component("edge", reason = "Duplicate target.")
                ]
            }
        "#,
    );
    let ws_bad = load_workspace(bad.root()).expect("compile workspace with duplicate forbids");
    assert!(
        ws_bad
            .graph
            .diagnostics
            .iter()
            .any(|d| d.rule == Rule::SpecInvalidDependency && d.severity == Severity::Error),
        "expected spec/invalid-dependency for duplicate forbids, got: {:#?}",
        ws_bad.graph.diagnostics
    );
}

#[test]
fn init_workspace_with_ignores_writes_single_ael_section_and_round_trips() {
    // 1. Ignores + packs together in a single `[ael]` table, deduplicated and sorted.
    let repo_both = TestRepo::non_git();
    // Pass a path ending in `sub/..` where `Path::file_name()` returns `None`.
    fs::create_dir_all(repo_both.path("sub")).unwrap();
    let dotdot_root = repo_both.path("sub").join("..");
    assert!(dotdot_root.file_name().is_none());

    let ignores = vec![
        "vendor/**".to_owned(),
        "  ".to_owned(),
        "fixtures/**".to_owned(),
        "vendor/**".to_owned(),
        "src/lib.rs".to_owned(),
    ];
    let report = init_workspace_with_ignores(
        &dotdot_root,
        Some("billing-engine"),
        &[PackId::Security],
        &ignores,
    )
    .unwrap();
    assert_eq!(report.package_name, "billing_engine");
    assert_eq!(report.packs, vec![PackId::Security]);

    let manifest = fs::read_to_string(repo_both.path(".ael/kcl.mod")).unwrap();
    assert_eq!(
        manifest.matches("[ael]").count(),
        1,
        "manifest must contain exactly one [ael] section:\n{manifest}"
    );
    assert!(manifest.contains("packs = [\"security\"]"));
    assert!(manifest.contains("ignore = [\"fixtures/**\", \"src/lib.rs\", \"vendor/**\"]"));
    assert_eq!(
        load_ignore_patterns(&repo_both.path(".ael")).unwrap(),
        vec!["fixtures/**", "src/lib.rs", "vendor/**"]
    );

    // 2. Ignores only (no `packs` key emitted).
    let repo_ignores_only = TestRepo::non_git();
    let report_only = init_workspace_with_ignores(
        repo_ignores_only.root(),
        Some("edge-gateway"),
        &[],
        &["generated/**".to_owned(), "".to_owned()],
    )
    .unwrap();
    assert_eq!(report_only.package_name, "edge_gateway");
    assert!(report_only.packs.is_empty());

    let manifest_only = fs::read_to_string(repo_ignores_only.path(".ael/kcl.mod")).unwrap();
    assert_eq!(manifest_only.matches("[ael]").count(), 1);
    let ael_section = manifest_only.split_once("[ael]").expect("[ael] section").1;
    assert!(!ael_section.contains("packs ="));
    assert!(ael_section.contains("ignore = [\"generated/**\"]"));
    assert_eq!(
        load_ignore_patterns(&repo_ignores_only.path(".ael")).unwrap(),
        vec!["generated/**"]
    );

    // 3. Empty/whitespace-only ignores + no packs omits `[ael]` entirely.
    let repo_plain = TestRepo::non_git();
    let report_plain =
        init_workspace_with_ignores(repo_plain.root(), Some("kv-store"), &[], &["".to_owned()])
            .unwrap();
    assert_eq!(report_plain.package_name, "kv_store");
    let manifest_plain = fs::read_to_string(repo_plain.path(".ael/kcl.mod")).unwrap();
    assert!(!manifest_plain.contains("[ael]"));
    assert!(
        load_ignore_patterns(&repo_plain.path(".ael"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn concurrent_compiles_of_same_ael_dir_do_not_collide_in_gen() {
    use std::sync::{Arc, Barrier};

    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Component("core") { **_doc }
        "#,
    );
    let root = repo.root().to_path_buf();

    // Repeatedly wipe `.ael/.gen/` and race four concurrent compiles against the same directory
    // so `prune_gen_dir`, `reject_symlinks_under`, and `write_if_changed` overlap on cold runs.
    for _ in 0..4 {
        let _ = fs::remove_dir_all(root.join(".ael/.gen"));
        let barrier = Arc::new(Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let r = root.clone();
                let b = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    b.wait();
                    let ws = load_workspace(&r).expect("concurrent compile must succeed");
                    assert_eq!(ws.graph.entities.len(), 1);
                })
            })
            .collect();
        for h in handles {
            h.join().expect("compiler thread panicked");
        }
    }
}

#[test]
fn gap_rejects_blank_reasons_and_non_obligation_targets() {
    for (kind, reason, rule) in [
        ("Requirement", "   ", Rule::SpecSchema),
        ("Component", "Untested", Rule::SpecInvalidBind),
    ] {
        let spec = format!(
            r#"import ael
import ael.impl
ael.{kind}("example") {{
    title = "Example", statement = "Holds an example."
    binds = [impl.Bind {{gaps = [impl.Gap {{ reason = "{reason}" }}]}}]
}}
"#
        );
        let repo = workspace(&[(".ael/system.k", &spec)]);
        let ws = load_workspace(repo.root()).unwrap();
        assert!(
            ws.graph.diagnostics.iter().any(|d| d.rule == rule),
            "{kind}: {:?}",
            ws.graph.diagnostics
        );
    }
}

#[test]
fn pass_one_errors_preserve_manifest_settings() {
    let manifest = format!(
        r#"{PORTABLE_KCL_MOD}
[ael]
packs = ["security"]
experimental = ["lang:rust"]
ignore = ["vendor/**"]
track_assets = ["assets/**"]
[ael.source_roots]
python = ["lib"]
"#
    );
    for (source, rule) in [
        (
            "import ael\nimport changes.foo\n",
            Rule::SpecImportIsolation,
        ),
        (
            r#"import ael
ael.Component("dup") { title = "One", statement = "First." }
ael.Component("dup") { title = "Two", statement = "Second." }
"#,
            Rule::SpecDuplicateId,
        ),
    ] {
        let repo = workspace(&[(".ael/kcl.mod", &manifest), (".ael/system.k", source)]);
        let ws = load_workspace(repo.root()).unwrap();
        assert!(ws.graph.diagnostics.iter().any(|d| d.rule == rule));
        assert_eq!(ws.packs, BTreeSet::from([PackId::Security]));
        let settings = ws.index_settings();
        assert_eq!(settings.ignore, ["vendor/**"]);
        assert_eq!(settings.track_assets, ["assets/**"]);
        assert_eq!(settings.source_roots["python"], ["lib"]);
        assert_eq!(
            settings.experimental,
            BTreeSet::from(["lang:rust".parse().unwrap()])
        );
    }
}

const REGIME_EXT: &str = r#"import ael

schema Regime(ael.Regime):
    journal_mode?: ["WAL" | "DELETE"]
    synchronous?: ["NORMAL" | "FULL"]
"#;

#[rstest]
#[case::measure(
    r#"
        //- .ael/system.k
        ael.Measure("lag") { title = "Lag", statement = "Write delay." } # error: spec/schema attribute 'Measure' not found
    "#
)]
#[case::bound(
    r#"
        //- .ael/system.k
        limit = ael.Bound { op = "<=", limit = 400 } # error: spec/schema attribute 'Bound' not found
    "#
)]
#[case::ref_measure(
    r#"
        //- .ael/system.k
        target = ref.Measure("lag") # error: spec/schema attribute 'Measure' not found in 'module 'ael.ref''
    "#
)]
#[case::bounds(
    r#"
        //- .ael/system.k
        ael.Requirement("fast") {
            title = "Fast", statement = "Fast."
            bounds = [] # error: spec/schema Cannot add member 'bounds' to schema 'Requirement'
        }
    "#
)]
#[case::side_measures(
    r#"
        //- .ael/system.k
        side = ael.TradeoffSide {
            item = ref.Requirement("a"), direction = "improves", explanation = "x"
            measures = [] # error: spec/schema Cannot add member 'measures' to schema 'TradeoffSide'
        }
    "#
)]
fn removed_measure_and_bound_names_fail_at_the_authored_line(#[case] fixture: &str) {
    check(fixture);
}

/// Compile one invariant whose `holds_in` is the KCL expression `holds_in`.
fn compile_regimes(ext: &str, holds_in: &str) -> ael_model::Graph {
    let system = format!(
        "import ael\nimport ael.impl\nimport ael.ref\nimport ext\n\n\
         ael.Component(\"wal\") {{ title = \"WAL\", statement = \"Append frames.\", preserves = [ref.Invariant(\"durable\")] }}\n\
         ael.Invariant(\"durable\") {{\n    title = \"Durable\", statement = \"Commits survive.\"\n    \
         scope = [ref.Component(\"wal\")]\n    holds_in = {holds_in}\n    \
         binds = [impl.Bind {{ gaps = [impl.Gap {{ reason = \"Fixture.\" }}] }}]\n}}\n"
    );
    let repo = workspace(&[(".ael/ext/regime.k", ext), (".ael/system.k", &system)]);
    load_workspace(repo.root())
        .expect("spec errors are diagnostics")
        .graph
}

#[test]
fn regimes_reach_the_model_sorted_by_field_and_value() {
    let graph = compile_regimes(
        REGIME_EXT,
        r#"[
        ext.Regime {synchronous = ["NORMAL", "FULL"], journal_mode = ["WAL"]}
        ext.Regime {journal_mode = ["DELETE"]}
    ]"#,
    );
    assert!(graph.diagnostics.is_empty(), "{:?}", graph.diagnostics);
    let durable = &graph.entities[&EntityKey::new(EntityKind::Invariant, "durable")];
    assert_eq!(
        serde_json::to_string(durable.holds_in()).unwrap(),
        r#"[{"journal_mode":["DELETE"]},{"journal_mode":["WAL"],"synchronous":["FULL","NORMAL"]}]"#
    );
}

#[test]
fn malformed_regimes_are_schema_errors_at_the_guarantee() {
    let untyped = "import ael\n\nschema Regime(ael.Regime):\n    level?: any\n";
    for (case, ext, holds_in) in [
        ("no regime", REGIME_EXT, "[]"),
        ("no fields", REGIME_EXT, "[ext.Regime {}]"),
        ("the base schema", REGIME_EXT, "[ael.Regime {}]"),
        (
            "one empty alternative",
            REGIME_EXT,
            r#"[ext.Regime {journal_mode = ["WAL"]}, ext.Regime {}]"#,
        ),
        ("no values", REGIME_EXT, "[ext.Regime {journal_mode = []}]"),
        (
            "undeclared field",
            REGIME_EXT,
            r#"[ext.Regime {journal_mod = ["WAL"]}]"#,
        ),
        (
            "undeclared value",
            REGIME_EXT,
            r#"[ext.Regime {journal_mode = ["wal"]}]"#,
        ),
        ("a scalar", untyped, r#"[ext.Regime {level = "FULL"}]"#),
        ("numbers", untyped, "[ext.Regime {level = [1, 2]}]"),
    ] {
        let graph = compile_regimes(ext, holds_in);
        let [diagnostic] = graph.diagnostics.as_slice() else {
            panic!(
                "{case}: expected one diagnostic, got {:?}",
                graph.diagnostics
            );
        };
        assert_eq!(diagnostic.rule, Rule::SpecSchema, "{case}");
        let loc = diagnostic.loc.as_ref().expect(case);
        assert_eq!(loc.file, Path::new(".ael/system.k"), "{case}");
    }
}

#[test]
fn only_guarantees_accept_a_condition() {
    let repo = workspace(&[
        (".ael/ext/regime.k", REGIME_EXT),
        (
            ".ael/system.k",
            "import ael\nimport ext\n\n\
             ael.Requirement(\"r\") {\n    title = \"R\", statement = \"Commits survive.\"\n    \
             holds_in = [ext.Regime {journal_mode = [\"WAL\"]}]\n}\n",
        ),
    ]);
    let graph = load_workspace(repo.root()).unwrap().graph;
    assert!(
        graph.diagnostics.iter().any(|d| d.rule == Rule::SpecSchema),
        "{:?}",
        graph.diagnostics
    );
}

#[test]
fn unused_regime_fields_are_reported_at_their_declaration() {
    let unused = |ext: &str, holds_in: &str| -> Vec<(PathBuf, u64)> {
        let graph = compile_regimes(ext, holds_in);
        graph
            .diagnostics
            .into_iter()
            .map(|d| {
                assert_eq!(d.rule, Rule::LintUnusedRegimeField);
                let loc = d.loc.expect("declaration site");
                (loc.file, loc.line)
            })
            .collect()
    };
    let wal = r#"[ext.Regime {journal_mode = ["WAL"]}]"#;
    assert_eq!(
        unused(REGIME_EXT, wal),
        [(PathBuf::from(".ael/ext/regime.k"), 5)]
    );
    assert!(
        unused(
            REGIME_EXT,
            r#"[ext.Regime {journal_mode = ["WAL"]}, ext.Regime {synchronous = ["FULL"]}]"#
        )
        .is_empty()
    );
    // Fields of an extension of an extension count too.
    let indirect = REGIME_EXT.replace("schema Regime(ael.Regime)", "schema Base(ael.Regime)")
        + "\nschema Regime(Base):\n    page_size?: [str]\n";
    assert_eq!(unused(&indirect, wal).len(), 2);
}

const VENDOR_EXT: &str = r#"import ael

schema Vendor[_id: str](ael.Extern):
    id = _id
    subtype = "vendor"
    tier: str
"#;

#[test]
fn extern_schema_declares_extern_entities_through_subclasses_and_loops() {
    let compile = |etcd: &str| {
        let repo = workspace(&[
            (".ael/ext/vendor.k", VENDOR_EXT),
            (
                ".ael/system.k",
                &format!(
                    r#"import ael
import ael.ref
import ext

ael.Component("api") {{ title = "API", statement = "Serves.", uses = [ref.{etcd}("etcd")] }}
ael.{etcd}("etcd") {{ title = "etcd", statement = "Stores." }}
ext.Vendor("s3") {{ title = "S3", statement = "Stores.", tier = "gold" }}
_shards = [ael.Extern("shard_${{i}}") {{ title = "Shard", statement = "Stores." }} for i in range(2)]
"#
                ),
            ),
        ]);
        let ws = load_workspace(repo.root()).unwrap();
        assert!(!ws.graph.has_errors(), "{:?}", ws.graph.diagnostics);
        ws.graph
    };
    let externs = |graph: &ael_model::Graph| -> Vec<String> {
        graph
            .entities
            .values()
            .filter(|entity| entity.as_extern().is_some())
            .map(|entity| entity.key.id.to_string())
            .collect()
    };

    let before = compile("Component");
    let after = compile("Extern");
    assert_eq!(externs(&before), ["s3", "shard_0", "shard_1"]);
    assert_eq!(externs(&after), ["etcd", "s3", "shard_0", "shard_1"]);

    // Changing `etcd` between Component and Extern removes one key and adds the other,
    // and updates `api`'s `uses` target.
    for (base, head) in [(&before, &after), (&after, &before)] {
        let diff = base.diff(head, &[]);
        let mut changed: Vec<_> = diff.changes.iter().map(|c| c.key().to_string()).collect();
        changed.sort();
        assert_eq!(changed, ["component.api", "component.etcd", "extern.etcd"]);
    }
}

#[test]
fn invalid_extern_declarations_are_reported_at_the_authored_line() {
    let flagged = |schema: &str| {
        format!(
            "{schema}(\"etcd\") {{\n    title = \"etcd\"\n    statement = \"Stores.\"\n    external = True\n}}"
        )
    };
    for (body, rule, message, line) in [
        (
            flagged("ael.Component"),
            Rule::SpecSchema,
            "Cannot add member 'external' to schema 'Component'",
            7,
        ),
        (
            flagged("ael.Extern"),
            Rule::SpecSchema,
            "Cannot add member 'external' to schema 'Extern'",
            7,
        ),
    ] {
        let repo = workspace(&[(
            ".ael/system.k",
            &format!("import ael\nimport ael.ref\n\n{body}\n"),
        )]);
        let ws = load_workspace(repo.root()).unwrap();
        let [diag] = ws.graph.diagnostics.as_slice() else {
            panic!("{body}: {:?}", ws.graph.diagnostics);
        };
        assert_eq!(diag.rule, rule, "{body}");
        assert!(diag.message.contains(message), "{}", diag.message);
        let loc = diag.loc.as_ref().unwrap();
        assert_eq!(
            (loc.file.as_path(), loc.line),
            (Path::new(".ael/system.k"), line),
            "{body}"
        );
    }

    // Component and Extern have separate per-kind namespaces, so matching ids coexist.
    let shared_id = workspace(&[(
        ".ael/system.k",
        "import ael\n\n\
         ael.Component(\"etcd\") { title = \"etcd\", statement = \"Wraps etcd.\" }\n\
         ael.Extern(\"etcd\") { title = \"etcd\", statement = \"Stores.\" }\n",
    )]);
    let ws = load_workspace(shared_id.root()).unwrap();
    assert!(!ws.graph.has_errors(), "{:?}", ws.graph.diagnostics);
    assert!(
        ws.graph
            .entities
            .contains_key(&"component.etcd".parse().unwrap())
    );
    assert!(
        ws.graph
            .entities
            .contains_key(&"extern.etcd".parse().unwrap())
    );
}

#[test]
fn removed_component_visibility_is_reported_at_the_authored_line() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            import ael
            import ael.ref

            ael.Component("langs") { title = "Languages", statement = "Registers packs." }
            ael.Component("lang_go") {
                title = "Go"
                statement = "Extracts Go."
                parent = ref.Component("langs")
                visibility = "internal"
            }
        "#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    let [diag] = ws.graph.diagnostics.as_slice() else {
        panic!("{:?}", ws.graph.diagnostics);
    };
    assert_eq!(diag.rule, Rule::SpecSchema);
    let message = "Cannot add member 'visibility' to schema 'Component'";
    assert!(diag.message.contains(message), "{}", diag.message);
    let loc = diag.loc.as_ref().unwrap();
    assert_eq!(
        (loc.file.as_path(), loc.line),
        (Path::new(".ael/system.k"), 9)
    );
}

#[test]
fn removed_operation_interface_is_reported_at_the_authored_line() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            import ael
            import ael.ref

            ael.Interface("cli") { title = "CLI", statement = "Runs commands.", mechanism = "api" }
            ael.Component("app") { title = "App", statement = "Serves commands." }
            ael.Operation("run") {
                owner = ref.Component("app")
                title = "Run"
                statement = "Runs one command."
                interface = ref.Interface("cli")
            }
        "#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    let [diag] = ws.graph.diagnostics.as_slice() else {
        panic!("{:?}", ws.graph.diagnostics);
    };
    assert_eq!(diag.rule, Rule::SpecSchema);
    let message = "Cannot add member 'interface' to schema 'Operation'";
    assert!(diag.message.contains(message), "{}", diag.message);
    let loc = diag.loc.as_ref().unwrap();
    assert_eq!(
        (loc.file.as_path(), loc.line),
        (Path::new(".ael/system.k"), 10)
    );
}

#[test]
fn schema_identity_fields_cannot_be_overridden() {
    // Every core entity schema and Extern freezes `kind` via a singleton string literal type.
    for (schema, expected, extra) in [
        ("Component", "component", ""),
        ("Extern", "extern", ""),
        ("Interface", "interface", ", mechanism = \"api\""),
        (
            "State",
            "state",
            ", owner = ref.Component(\"api\"), guarantees = { durability = \"None.\", isolation = \"None.\" }",
        ),
        ("Operation", "operation", ", owner = ref.Component(\"api\")"),
        (
            "Flow",
            "flow",
            ", steps = [ael.Step { action = \"Runs.\" }]",
        ),
        ("Requirement", "requirement", ""),
        (
            "Invariant",
            "invariant",
            ", scope = [ref.Component(\"api\")]",
        ),
        (
            "Decision",
            "decision",
            ", rationale = \"R.\", affects = [ref.Component(\"api\")]",
        ),
        (
            "Tradeoff",
            "tradeoff",
            ", rationale = \"R.\", sides = [ael.TradeoffSide { item = ref.Requirement(\"r\"), direction = \"improves\", explanation = \"A.\" }, ael.TradeoffSide { item = ref.Invariant(\"i\"), direction = \"degrades\", explanation = \"B.\" }]",
        ),
        ("Assumption", "assumption", ", if_broken = \"Breaks.\""),
    ] {
        let other = if expected == "component" {
            "flow"
        } else {
            "component"
        };
        check(&format!(
            "//- .ael/system.k\n\
             ael.Component(\"api\") {{**_doc}}\n\
             ael.{schema}(\"x\") {{ kind = \"{other}\", **_doc{extra} }} # error: spec/schema expected str({expected}), got str({other})\n"
        ));
    }

    // Core ref schemas freeze `kind`, and Phase/Change reject constructor-argument overrides.
    check(
        r#"
            //- .ael/r1/ref_kind.k
            _r = ael.ComponentRef { id = "db", kind = "flow" } # error: spec/schema expected str(component), got str(flow)

            //- .ael/r2/extern_ref_kind.k
            _e = ael.ExternRef { id = "db", kind = "flow" } # error: spec/schema expected str(extern), got str(flow)

            //- .ael/system.k
            ael.Component("api") {**_doc}
            ael.State("s") {
                **_doc, owner = ref.Component("api")
                guarantees = { durability = "None.", isolation = "None." }
                phases = [ael.Phase("open") { name = "closed" }] # error: spec/schema Phase name must equal `open`, got `closed`
            }

            //- .ael/changes/c.k
            change.Change("retire") { # error: spec/schema id must equal `change.retire`, got `change.other`
                id = "change.other", **_doc, rationale = "R."
            }
        "#,
    );
}

#[test]
fn id_overrides_and_reserved_prefixes_are_rejected() {
    // Static Pass-1 rejections: direct `id = ...` on arg-taking schemas and reserved `__ael_*` names.
    check(
        r#"
            //- .ael/ext/kinds.k
            import ael
            schema Service[slug: str](ael.Component):
                id = slug
            schema Command[slug: str, comp: ael.ComponentRef](ael.Operation):
                id = "${comp.id}::${slug}"
                owner = comp
            schema ZeroArg(ael.Component):
                runtime = "service"

            //- .ael/ok/ok.k
            import ext
            ext.ZeroArg { id = "zero_ok", title = "Ok", statement = "Allowed without ctor args." }

            //- .ael/system.k
            import ael
            import ael.ref
            import ext
            ael.Component("api") { title = "Api", statement = "Serves." }
            ael.Component("x1") {
                id = "y" # error: spec/schema cannot override `id` on `ael.Component`
                title = "X", statement = "X."
            }
            ext.Service("x2") {
                id = "y" # error: spec/schema cannot override `id` on `ext.Service`
                title = "X", statement = "X."
            }
            ext.Command("x3", ref.Component("api")) {
                id = "api::y" # error: spec/schema cannot override `id` on `ext.Command`
                title = "X", statement = "X."
            }
            ael.Component("r") {
                __ael_loc = "fake:1" # error: spec/schema reserved `__ael_` prefix
                __ael_ctor_id = "y" # error: spec/schema reserved `__ael_` prefix
                title = "R", statement = "R."
            }

            //- .ael/changes/c.k
            import ael.change
            change.Change("c") {
                __ael_loc = "x:1" # error: spec/schema reserved `__ael_` prefix
                title = "C", statement = "C.", rationale = "R."
            }
        "#,
    );

    // Runtime `__ael_ctor_id` sealing catches config-union overrides (`_base | { id = "y" }`).
    check(
        r#"
            //- .ael/ext/kinds.k
            import ael
            schema Command[slug: str, comp: ael.ComponentRef](ael.Operation):
                id = "${comp.id}::${slug}"
                owner = comp

            //- .ael/system.k
            import ael
            import ael.ref
            import ext
            ael.Component("api") { title = "Api", statement = "Serves." }
            _base = ael.Component("x") { title = "X", statement = "X." } # error: spec/schema `id` must equal constructor id `x`, got `y`
            _spoof = _base | { id = "y" }
            _cmd = ext.Command("x", ref.Component("api")) { title = "X", statement = "X." } # error: spec/schema `id` must equal constructor id `api::x`, got `api::y`
            _cmd_spoof = _cmd | { id = "api::y" }
        "#,
    );
}

#[test]
fn multilevel_and_conditional_subclasses_seal_ids() {
    let valid = TestRepo::from_fixture(
        r#"
            //- .ael/ext/kinds.k
            import ael
            schema Service[slug: str](ael.Component):
                id = "svc_${slug}"
            schema SubService[slug: str](Service):
                tier?: str
            schema Conditional[slug: str](ael.Component):
                if slug.startswith("svc_"):
                    id = slug
                else:
                    id = "svc_${slug}"
            schema Suffixed[slug: str](Service):
                id = "${id}_v2"

            //- .ael/system.k
            import ext.kinds
            kinds.SubService("api") { title = "API", statement = "Serves.", tier = "edge" }
            kinds.Conditional("worker") { title = "Worker", statement = "Runs." }
            kinds.Conditional("svc_cron") { title = "Cron", statement = "Schedules." }
            kinds.Suffixed("billing") { title = "Billing", statement = "Bills." }
        "#,
    );
    let ws = load_workspace(valid.root()).unwrap();
    assert!(
        ws.graph.diagnostics.is_empty(),
        "{:?}",
        ws.graph.diagnostics
    );
    for id in [
        "component.svc_api",
        "component.svc_worker",
        "component.svc_cron",
        "component.svc_billing_v2",
    ] {
        assert!(
            ws.graph
                .entities
                .contains_key(&id.parse::<EntityKey>().unwrap()),
            "missing {id}"
        );
    }

    check(
        r#"
            //- .ael/ext/kinds.k
            import ael
            schema Service[slug: str](ael.Component):
                id = "svc_${slug}"
            schema SubService[slug: str](Service):
                tier?: str

            //- .ael/system.k
            import ael
            import ext.kinds
            kinds.SubService("api") {
                id = "other" # error: spec/schema cannot override `id` on `kinds.SubService`
                title = "API", statement = "Serves."
            }
            _cfg = { id = "spoof", title = "S", statement = "S." }
            ael.Component { **_cfg } # error: spec/schema `ael.Component` requires an entity id constructor argument
            _dict = { "__ael_ctor_id": "y" for _ in [1] } # error: spec/schema reserved `__ael_` prefix
        "#,
    );
}

#[test]
fn single_file_relative_private_schema_and_elif_waiver_discovery() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/ext/a.k
            import ael
            schema _Base(ael.Regime):
                unused_a?: [str]
            schema Svc[slug: str](ael.Component):
                id = "svc_${slug}"

            //- .ael/ext/b.k
            schema Foo(_Base):
                local_field?: [str]
            schema _Base:
                other?: str

            //- .ael/sub/helpers.k
            import ael
            schema LocalComp[slug: str](ael.Component):
                id = "local_${slug}"

            //- .ael/sub/main.k
            import .helpers
            import ext.a
            helpers.LocalComp("one") { title = "One", statement = "One." }
            a.Svc("two") { title = "Two", statement = "Two." }

            //- .ael/system.k
            import ext
            ext.Svc("three") { title = "Three", statement = "Three." }

            //- .ael/changes/c.k
            import ael.change
            import ael.ref
            _mode = 2
            change.Change("c") {
                title = "C", statement = "C.", rationale = "R."
                waivers = [
                    if _mode == 1:
                        change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("svc_two")], reason = "r1" }
                    elif _mode == 2:
                        change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("missing_comp")], reason = "r2" }
                    else:
                        change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("svc_three")], reason = "r3" }
                ]
            }
        "#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    assert!(
        !ws.graph
            .diagnostics
            .iter()
            .any(|d| d.rule == Rule::LintUnusedRegimeField && d.message.contains("local_field"))
    );
    let diag = ws
        .graph
        .diagnostics
        .iter()
        .find(|d| d.message.contains("missing_comp"))
        .unwrap();
    assert_eq!(diag.loc.as_ref().map(|l| l.line), Some(10));
}

#[test]
fn generated_entities_get_exact_file_and_line_provenance() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/ext/make.k
            import ael
            requirement = lambda slug: str -> ael.Requirement {
                ael.Requirement(slug) { title = "R", statement = "R." }
            }

            //- .ael/system.k
            import ael
            import ael.ref
            import ext
            _shards = [
                ael.Component(n) { title = "S", statement = "S.", uses = [ref.Component("missing")] }
                for n in ["a", "b"]
            ]
            _flag = lambda s: str -> ael.Requirement {
                ael.Requirement(s) { title = "F", statement = "F." }
            }
            _all = [_flag("x"), ext.requirement("p")]
        "#,
    );
    let ws = load_workspace(repo.root()).expect("compile generated entities");
    let got: Vec<_> = [
        (EntityKind::Component, "a"),
        (EntityKind::Component, "b"),
        (EntityKind::Requirement, "x"),
        (EntityKind::Requirement, "p"),
    ]
    .into_iter()
    .map(|(k, id)| {
        let loc = ws.graph.entities[&EntityKey::new(k, id)]
            .loc
            .as_ref()
            .unwrap();
        (id, loc.file.to_string_lossy().into_owned(), loc.line)
    })
    .collect();
    assert_eq!(
        got,
        [
            ("a", ".ael/system.k".into(), 5),
            ("b", ".ael/system.k".into(), 5),
            ("x", ".ael/system.k".into(), 9),
            ("p", ".ael/ext/make.k".into(), 3),
        ]
    );
    assert!(
        ws.graph
            .entities
            .values()
            .all(|e| !serde_json::to_string(e).unwrap().contains("__ael_"))
    );
    let unresolved_lines: Vec<_> = ws
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecUnresolvedRef)
        .map(|d| d.loc.as_ref().map(|loc| loc.line))
        .collect();
    assert_eq!(unresolved_lines, [Some(5), Some(5)]);
}

#[test]
fn step_subclass_passes_while_aliased_exec_and_other_args_report_migration_hint() {
    check(
        r#"
            //- .ael/ext/step.k
            import ael
            schema Step[_run: ael.OperationRef](ael.Step):
                run = _run

            //- .ael/ok/ok.k
            import ael
            import ael.ref
            import ext
            ael.Component("core") { title = "Core", statement = "Runs." }
            ael.Operation("run") { owner = ref.Component("core"), title = "Run", statement = "Runs." }
            ael.Flow("ok") { title = "Ok", statement = "Ok.", steps = [ext.Step(ref.Operation("run")) {}] }

            //- .ael/system.k
            import ael as core
            import ael.ref
            core.Flow("bad") {
                title = "Bad", statement = "Bad."
                steps = [
                    core.Step(exec = ref.Operation("run")) {} # error: spec/schema `ael.Step` has no argument: write `ael.Step {run = ref.Operation("run")}`
                    core.Step(exec = ref.Operation("run")) # error: spec/schema `ael.Step` has no argument: write `ael.Step {run = ref.Operation("run")}`
                    core.Step(other = ref.Operation("run")) # error: spec/schema `ael.Step` has no argument: write `ael.Step {run = ref.Operation("run")}`
                ]
            }
        "#,
    );
}

#[test]
fn unrelated_regime_schema_and_private_regime_attrs_are_ignored() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/ext/other.k
            schema Regime:
                unrelated?: [str]

            //- .ael/ext/real.k
            import ael as core
            schema Base(core.Regime):
                _private?: str
                active?: [str]
                unused_base?: [str]

            //- .ael/system.k
            import ael
            import ael.ref
            import ext
            ael.Component("core") { title = "Core", statement = "Runs." }
            ael.Invariant("safe") {
                title = "Safe", statement = "Stays safe."
                scope = [ref.Component("core")]
                holds_in = [ext.Base { active = ["on"] }]
            }
        "#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    let unused: Vec<_> = ws
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::LintUnusedRegimeField)
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        unused,
        ["regime field `unused_base` is not set by any `holds_in`"]
    );
}

#[test]
fn unrelated_live_dir_still_evaluates_when_ext_fails() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/ext/broken.k
            import packs.security

            //- .ael/uses_ext/a.k
            import ael
            import ext
            ael.Component("uses_ext") { title = "Uses", statement = "Uses ext." }

            //- .ael/independent/b.k
            import ael
            ael.Component("independent") { title = "Independent", statement = "Stands alone." }
        "#,
    );
    let ws = load_workspace(repo.root()).unwrap();
    assert!(
        ws.graph
            .diagnostics
            .iter()
            .any(|d| d.message.contains("the `security` pack is not enabled"))
    );
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "independent"))
    );
    assert!(
        !ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "uses_ext"))
    );
}

#[rstest]
#[case::bind_unverified(
    r#"
        //- .ael/system.k
        ael.Invariant("i") {
            **_doc, scope = [ref.Component("c")]
            binds = [impl.Bind { unverified = [] }] # error: spec/schema use `gaps = [impl.Gap { reason = "..." }]` instead
        }
    "#
)]
#[case::bind_packages(
    r#"
        //- .ael/system.k
        ael.Extern("e") {
            **_doc
            binds = [impl.Bind { packages = [] }] # error: spec/schema use `code = [impl.Package("...")]` instead
        }
    "#
)]
#[case::bind_owns(
    r#"
        //- .ael/system.k
        ael.Component("c") {
            **_doc
            binds = [impl.Bind { owns = [] }] # error: spec/schema use `code = [impl.Glob("...")]` instead
        }
    "#
)]
#[case::bind_target(
    r#"
        //- .ael/system.k
        ael.Component("c") {
            **_doc
            binds = [impl.Bind { target = ref.Component("c") }] # error: spec/schema move this `Bind` into the entity's `binds = [...]` list
        }
    "#
)]
#[case::verified_by(
    r#"
        //- .ael/system.k
        ael.Requirement("r") {
            **_doc
            verified_by = [] # error: spec/schema use `binds = [impl.Bind { verifiers = [...] }]` instead
        }
    "#
)]
#[case::decision_governs(
    r#"
        //- .ael/system.k
        ael.Decision("d") {
            **_doc, rationale = "R.", affects = [ref.Component("c")]
            governs = [ref.Component("c")] # error: spec/schema use `affects` instead
        }
    "#
)]
#[case::invariant_category(
    r#"
        //- .ael/system.k
        ael.Invariant("i") {
            **_doc, scope = [ref.Component("c")]
            category = "safety" # error: spec/schema remove `category`; `lint/unverified-invariant` checks every `Invariant`
        }
    "#
)]
#[case::tradeoff_via(
    r#"
        //- .ael/system.k
        ael.Tradeoff("t") {
            **_doc, rationale = "R."
            sides = [
                ael.TradeoffSide { item = ref.Requirement("r"), direction = "improves", explanation = "A." }
                ael.TradeoffSide { item = ref.Invariant("i"), direction = "degrades", explanation = "B." }
            ]
            via = [ref.Component("c")] # error: spec/schema use `through` instead
        }
    "#
)]
#[case::component_external(
    r#"
        //- .ael/system.k
        ael.Component("e") {
            **_doc
            external = True # error: spec/schema declare external dependencies with `ael.Extern("<id>")` instead
        }
    "#
)]
#[case::component_visibility(
    r#"
        //- .ael/system.k
        ael.Component("c") {
            **_doc
            visibility = "internal" # error: spec/schema remove `visibility` and declare boundaries with `forbids` instead
        }
    "#
)]
#[case::component_consumes(
    r#"
        //- .ael/system.k
        ael.Component("c") {
            **_doc
            consumes = [ref.Interface("api")] # error: spec/schema move interface references into `uses` instead
        }
    "#
)]
#[case::flow_trigger(
    r#"
        //- .ael/system.k
        ael.Flow("f") {
            **_doc, steps = [ael.Step { action = "Runs." }]
            trigger = "cron" # error: spec/schema use `triggered_by` instead
        }
    "#
)]
#[case::operation_interface(
    r#"
        //- .ael/system.k
        ael.Operation("op") {
            **_doc, owner = ref.Component("c")
            interface = ref.Interface("api") # error: spec/schema use `exposed_on` instead
        }
    "#
)]
#[case::change_base_rev(
    r#"
        //- .ael/changes/c.k
        import ael.change
        change.Change("c") {
            title = "C", statement = "C.", rationale = "R."
            base_rev = "main" # error: spec/schema use `base` instead
        }
    "#
)]
#[case::impl_lowercase(
    r#"
        //- .ael/system.k
        _x = impl.symbol("foo") # error: spec/schema use `impl.Symbol(...)` instead
    "#
)]
#[case::impl_label(
    r#"
        //- .ael/system.k
        _x = impl.label("foo") # error: spec/schema remove `impl.label`; bind a test or function in `verifiers` instead
    "#
)]
#[case::ael_constraint(
    r#"
        //- .ael/system.k
        ael.Constraint("c") { **_doc } # error: spec/schema use `ael.Invariant` (for runtime properties) or `ael.Requirement`
    "#
)]
#[case::ael_config(
    r#"
        //- .ael/system.k
        ael.Config("cfg") { **_doc } # error: spec/schema extend `ael.Regime` in `.ael/ext/` and use `holds_in`
    "#
)]
#[case::ael_forbid(
    r#"
        //- .ael/system.k
        _x = ael.Forbid(ref.Component("c")) # error: spec/schema pass `per` or `reason` directly on `ref.Component(..., per = ..., reason = ...)` in `forbids`
    "#
)]
#[case::security_label(
    r#"
        //- .ael/kcl.mod
        [package]
        name = "fixture"
        edition = "v0.11.2"
        version = "0.0.1"
        [dependencies]
        ael = { path = ".gen/ael" }
        packs = { path = ".gen/packs" }
        [ael]
        packs = ["security"]
        //- .ael/system.k
        import ael.ref
        import packs.security as security
        _x = security.Label(ref.Component("c")) # error: spec/schema use `security.Bind` inside the entity's `binds = [...]` list instead
    "#
)]
#[case::component_ref_operation(
    r#"
        //- .ael/system.k
        _x = ref.Component("c").operation("op") # error: spec/schema use `ref.Operation("<id>")` instead
    "#
)]
fn removed_names_report_migration_hints(#[case] fixture: &str) {
    check(fixture);
}

#[test]
fn removed_name_hints_replace_fuzzy_kcl_guesses_without_affecting_real_typos() {
    // `via` on `Tradeoff` gets our exact hint and drops any KCL `, did you mean ...` guess.
    let removed = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Tradeoff("t") {
                **_doc, rationale = "R."
                sides = [
                    ael.TradeoffSide { item = ref.Requirement("r"), direction = "improves", explanation = "A." }
                    ael.TradeoffSide { item = ref.Invariant("i"), direction = "degrades", explanation = "B." }
                ]
                via = [ref.Component("c")]
            }
        "#,
    );
    let ws = load_workspace(removed.root()).unwrap();
    let msg = &ws.graph.diagnostics[0].message;
    assert!(msg.contains("use `through` instead"), "{msg}");
    assert!(!msg.contains("did you mean"), "{msg}");

    // A genuine typo keeps KCL's fuzzy suggestion intact.
    let typo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Component("c") {
                title = "C", statement = "Runs."
                forbid = []
            }
        "#,
    );
    let ws_typo = load_workspace(typo.root()).unwrap();
    assert!(
        ws_typo
            .graph
            .diagnostics
            .iter()
            .any(|d| d.message.contains("did you mean")),
        "{:?}",
        ws_typo.graph.diagnostics
    );
}
