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
    #[values("file", "json", "yaml", "crypto", "datetime")] module: &str,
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
        ael.State("copy") { owner = ref.Component("c"), **_doc, derived_from = ref.State("copy"), guarantees = { durability = "Lost.", isolation = "Whole." } } # error: spec/schema State with `derived_from` must answer `guarantees.freshness`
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
        ael.Component("edge") { **_doc }
        ael.Flow("bad_flow") {
            title = "Fixture", statement = "Bad flow."
            steps = [ael.Step { run = ref.Component("edge"), action = "   " }] # error: spec/schema Step action must be non-empty when set
        }
    "#
)]
fn ontology_kcl_checks_reject_invalid_declarations(#[case] fixture: &str) {
    check(fixture);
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
                    ael.Step(ref.Component("edge")) { # error: spec/schema `ael.Step` has no argument: write `ael.Step {run = ref.Component("edge")}`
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
        vec![EntityKey::new(EntityKind::Component, "worker")]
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
    let pkg_key = EntityKey::new(EntityKind::Component, "tanstack");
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
    for function in ["symbol", "glob", "file", "package"] {
        let errors = anchor_errors(&format!("impl.File(\"src/ok.rs\")\nimpl.{function}(\"a\")"));
        assert!(
            matches!(errors.as_slice(), [(8, _)]),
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
                category = "security"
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

            ael.Operation("apply") {
                owner = ref.Component("core")
                title = "Fixture", statement = "Apply domain command."
            }

            ael.Flow("request_pipeline") {
                title = "Fixture", statement = "End-to-end request flow."
                steps = [
                    ael.Step {
                        run = ref.Component("edge")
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
        "import ael\nimport ael.ref\nimport ext\n\n\
         ael.Component(\"wal\") {{ title = \"WAL\", statement = \"Append frames.\", preserves = [ref.Invariant(\"durable\")] }}\n\
         ael.Invariant(\"durable\") {{\n    title = \"Durable\", statement = \"Commits survive.\", category = \"consistency\"\n    \
         scope = [ref.Component(\"wal\")]\n    holds_in = {holds_in}\n}}\n"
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
fn extern_schema_marks_components_external_through_subclasses_and_loops() {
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
    let external = |graph: &ael_model::Graph| -> Vec<String> {
        graph
            .entities
            .values()
            .filter(|entity| entity.as_component().unwrap().is_external())
            .map(|entity| entity.key.id.to_string())
            .collect()
    };

    let before = compile("Component");
    let after = compile("Extern");
    assert_eq!(external(&before), ["s3", "shard_0", "shard_1"]);
    assert_eq!(external(&after), ["etcd", "s3", "shard_0", "shard_1"]);

    // Changing the schema of `etcd` amends that entity and no other.
    for (base, head) in [(&before, &after), (&after, &before)] {
        let diff = base.diff(head, &[]);
        let changed: Vec<_> = diff.changes.iter().map(|c| c.key().to_string()).collect();
        assert_eq!(changed, ["component.etcd"]);
    }
}

#[test]
fn invalid_extern_declarations_are_reported_at_the_authored_line() {
    let flagged = |schema: &str| {
        format!(
            "{schema}(\"etcd\") {{\n    title = \"etcd\"\n    statement = \"Stores.\"\n    external = True\n}}"
        )
    };
    let shared_id = "ael.Component(\"etcd\") { title = \"etcd\", statement = \"Stores.\" }\n\
                     ael.Extern(\"etcd\") { title = \"etcd\", statement = \"Stores.\" }";
    for (body, rule, message, line) in [
        (
            flagged("ael.Component"),
            Rule::SpecSchema,
            "Cannot add member 'external' to schema 'Component'",
            8,
        ),
        (
            flagged("ael.Extern"),
            Rule::SpecSchema,
            "Cannot add member 'external' to schema 'Extern'",
            8,
        ),
        (
            flagged("ext.Flagged"),
            Rule::SpecSchema,
            "`component.etcd` sets the reserved field `external`",
            5,
        ),
        (
            shared_id.to_owned(),
            Rule::SpecDuplicateId,
            "duplicate entity id `etcd` for kind `component`",
            6,
        ),
    ] {
        let repo = workspace(&[
            (
                ".ael/ext/flagged.k",
                "import ael\n\nschema Flagged[_id: str](ael.Component):\n    id = _id\n    external: bool = False\n",
            ),
            (
                ".ael/system.k",
                &format!("import ael\nimport ael.ref\nimport ext\n\n{body}\n"),
            ),
        ]);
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

/// Assert that `declaration`, on line 6 of `.ael/system.k`, is rejected there by `spec/schema`.
fn assert_rejected_on_line_6(name: &str, declaration: &str, expected: &str) {
    let system = format!(
        "import ael\nimport ael.ref\n\n\
         ael.Component(\"api\") {{ title = \"Api\", statement = \"Serves.\" }}\n\
         ael.Component(\"db\") {{ title = \"Db\", statement = \"Stores.\" }}\n\
         {declaration}\n"
    );
    let repo = workspace(&[(".ael/system.k", &system)]);
    let ws = load_workspace(repo.root()).unwrap_or_else(|err| panic!("`{name}`: {err:#}"));
    assert!(
        ws.graph.diagnostics.iter().any(|d| {
            d.rule == Rule::SpecSchema
                && d.message.contains(expected)
                && d.loc
                    .as_ref()
                    .is_some_and(|loc| loc.file.ends_with("system.k") && loc.line == 6)
        }),
        "`{name}` must be rejected on line 6 with `{expected}`: {:?}",
        ws.graph.diagnostics
    );
}

#[test]
fn entity_kind_cannot_be_overridden() {
    for kind in EntityKind::ALL {
        let (head, tail) = kind.as_str().split_at(1);
        let schema = format!("{}{tail}", head.to_uppercase());
        let other = if kind == EntityKind::Component {
            EntityKind::Flow
        } else {
            EntityKind::Component
        };
        let extra = match kind {
            EntityKind::Interface => ", mechanism = \"api\"",
            EntityKind::State => {
                ", owner = ref.Component(\"api\"), guarantees = { durability = \"None.\", isolation = \"None.\" }"
            }
            EntityKind::Operation => ", owner = ref.Component(\"api\")",
            EntityKind::Flow => ", steps = [ael.Step { action = \"Runs.\" }]",
            EntityKind::Invariant => ", scope = [ref.Component(\"api\")]",
            EntityKind::Decision => ", rationale = \"R.\", affects = [ref.Component(\"api\")]",
            EntityKind::Tradeoff => {
                ", rationale = \"R.\", sides = [ael.TradeoffSide { item = ref.Requirement(\"r\"), direction = \"improves\", explanation = \"A.\" }, ael.TradeoffSide { item = ref.Invariant(\"i\"), direction = \"degrades\", explanation = \"B.\" }]"
            }
            EntityKind::Assumption => ", if_broken = \"Breaks.\"",
            _ => "",
        };
        assert_rejected_on_line_6(
            kind.as_str(),
            &format!(
                "ael.{schema}(\"x\") {{ kind = \"{other}\", title = \"X\", statement = \"X.\"{extra} }}"
            ),
            &format!("expected str({kind}), got str({other})"),
        );
    }
    assert_rejected_on_line_6(
        "extern",
        "ael.Extern(\"ext_x\") { kind = \"flow\", title = \"X\", statement = \"X.\" }",
        "expected str(component), got str(flow)",
    );
}

#[test]
fn ref_kind_cannot_be_overridden() {
    for (ref_schema, expected_kind) in [
        ("RequirementRef", "requirement"),
        ("InvariantRef", "invariant"),
        ("InterfaceRef", "interface"),
        ("StateRef", "state"),
        ("OperationRef", "operation"),
        ("FlowRef", "flow"),
        ("DecisionRef", "decision"),
        ("TradeoffRef", "tradeoff"),
        ("AssumptionRef", "assumption"),
        ("ComponentRef", "component"),
        ("ExternRef", "component"),
    ] {
        let other = if expected_kind == "component" {
            "flow"
        } else {
            "component"
        };
        assert_rejected_on_line_6(
            ref_schema,
            &format!("_r = ael.{ref_schema} {{ id = \"db\", kind = \"{other}\" }}"),
            &format!("expected str({expected_kind}), got str({other})"),
        );
    }
}

#[test]
fn phase_and_change_id_cannot_be_overridden() {
    let repo = TestRepo::from_fixture(
        r#"
            //- .ael/system.k
            ael.Component("api") { title = "Api", statement = "Serves." }
            ael.State("s") {
                owner = ref.Component("api")
                title = "S", statement = "S."
                guarantees = { durability = "None.", isolation = "None." }
                phases = [ael.Phase("open") { name = "closed" }] # error: spec/schema Phase name must equal `open`, got `closed`
            }

            //- .ael/changes/c.k
            change.Change("retire") { # error: spec/schema id must equal `change.retire`, got `change.other`
                id = "change.other"
                title = "Retire", statement = "Retires.", rationale = "R."
            }
        "#,
    );
    let ws = load_workspace(repo.root()).expect("load workspace");
    assert!(
        ws.graph
            .diagnostics
            .iter()
            .any(|d| d.rule == Rule::SpecSchema
                && d.message
                    .contains("Phase name must equal `open`, got `closed`")),
        "{:?}",
        ws.graph.diagnostics
    );
    assert!(
        ws.graph
            .diagnostics
            .iter()
            .any(|d| d.rule == Rule::SpecSchema
                && d.message
                    .contains("id must equal `change.retire`, got `change.other`")),
        "{:?}",
        ws.graph.diagnostics
    );
}

#[test]
fn id_overrides_and_reserved_prefixes_are_rejected() {
    // Direct id override in config block of core entity.
    assert_rejected_on_line_6(
        "direct_id",
        "ael.Component(\"x\") { id = \"y\", title = \"X\", statement = \"X.\" }",
        "cannot override `id` on `ael.Component`",
    );

    // Config-union `_base | { id = "y" }` override caught at runtime via `__ael_ctor_id`.
    let repo = workspace(&[(
        ".ael/system.k",
        "import ael\n\n\
         _base = ael.Component(\"x\") { title = \"X\", statement = \"X.\" }\n\
         _spoof = _base | { id = \"y\" }\n",
    )]);
    let ws = load_workspace(repo.root()).expect("load workspace");
    assert!(
        ws.graph.diagnostics.iter().any(|d| {
            d.rule == Rule::SpecSchema
                && d.message
                    .contains("`id` must equal constructor id `x`, got `y`")
        }),
        "config-union id spoof must be rejected: {:?}",
        ws.graph.diagnostics
    );

    // Direct and config-union id overrides on ext subclasses.
    const EXT_K: &str = "import ael\n\n\
        schema Service[slug: str](ael.Component):\n    id = slug\n\n\
        schema Command[slug: str, comp: ael.ComponentRef](ael.Operation):\n    \
            id = \"${comp.id}::${slug}\"\n    owner = comp\n";
    for (decl, expected) in [
        (
            "ext.Service(\"x\") { id = \"y\", title = \"X\", statement = \"X.\" }",
            "cannot override `id` on `ext.Service`",
        ),
        (
            "_b = ext.Service(\"x\") { title = \"X\", statement = \"X.\" }\n_s = _b | { id = \"y\" }",
            "`id` must equal constructor id `x`, got `y`",
        ),
        (
            "ext.Command(\"x\", ref.Component(\"api\")) { id = \"api::y\", title = \"X\", statement = \"X.\" }",
            "cannot override `id` on `ext.Command`",
        ),
        (
            "_c = ext.Command(\"x\", ref.Component(\"api\")) { title = \"X\", statement = \"X.\" }\n_s = _c | { id = \"api::y\" }",
            "`id` must equal constructor id `api::x`, got `api::y`",
        ),
    ] {
        let system = format!(
            "import ael\nimport ael.ref\nimport ext\n\n\
             ael.Component(\"api\") {{ title = \"Api\", statement = \"Serves.\" }}\n\
             {decl}\n"
        );
        let repo = workspace(&[(".ael/ext/kinds.k", EXT_K), (".ael/system.k", &system)]);
        let ws = load_workspace(repo.root()).expect("load workspace");
        assert!(
            ws.graph
                .diagnostics
                .iter()
                .any(|d| d.rule == Rule::SpecSchema && d.message.contains(expected)),
            "`{decl}`: {:?}",
            ws.graph.diagnostics
        );
    }

    // Attempts to spoof `__ael_ctor_id` or `__ael_loc` are rejected in Pass 1.
    for (file, body, expected) in [
        (
            ".ael/system.k",
            "import ael\nael.Component(\"x\") { __ael_loc = \"fake:1\", title = \"X\", statement = \"X.\" }\n",
            "reserved `__ael_` prefix",
        ),
        (
            ".ael/system.k",
            "import ael\nael.Component(\"x\") { __ael_ctor_id = \"y\", title = \"X\", statement = \"X.\" }\n",
            "reserved `__ael_` prefix",
        ),
        (
            ".ael/ext/bad.k",
            "import ael\nschema Bad(ael.Component):\n    __ael_ctor_id = \"y\"\n",
            "reserved `__ael_` prefix",
        ),
        (
            ".ael/changes/c.k",
            "import ael.change\nchange.Change(\"c\") { __ael_loc = \"x:1\", title = \"C\", statement = \"C.\", rationale = \"R.\" }\n",
            "reserved `__ael_` prefix",
        ),
    ] {
        let repo = workspace(&[(file, body)]);
        let ws = load_workspace(repo.root()).expect("load workspace");
        assert!(
            ws.graph
                .diagnostics
                .iter()
                .any(|d| d.rule == Rule::SpecSchema && d.message.contains(expected)),
            "`{file}` / `{body}`: {:?}",
            ws.graph.diagnostics
        );
    }
}

#[test]
fn extension_without_args_can_set_its_id() {
    let repo = workspace(&[
        (
            ".ael/ext/service.k",
            "import ael\n\nschema Service(ael.Component):\n    runtime = \"service\"\n",
        ),
        (
            ".ael/system.k",
            "import ext\n\next.Service { id = \"api\", title = \"Api\", statement = \"Serves.\" }\n",
        ),
    ]);
    let ws = load_workspace(repo.root()).expect("compile extension without arguments");
    assert!(!ws.graph.has_errors(), "{:?}", ws.graph.diagnostics);
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "api"))
    );
}

#[test]
fn generated_entities_always_get_exact_file_and_line_provenance() {
    let repo = workspace(&[
        (
            ".ael/system.k",
            "import ael\nimport ael.ref\n\n\
             ael.Component(\"api\") { title = \"Api\", statement = \"Serves.\" }\n\
             _shards = [\n    \
                 ael.Component(name) { title = \"Shard\", statement = \"Stores.\", uses = [ref.Component(\"missing\")] }\n    \
                 for name in [\"a\", \"b\"]\n\
             ]\n\
             _more = [\n    \
                 ael.Component(name) { title = \"More\", statement = \"Stores.\" }\n    \
                 for name in [\"c\", \"d\"]\n\
             ]\n\
             _flag = lambda slug: str -> ael.Requirement {\n    \
                 ael.Requirement(slug) { title = \"Flag\", statement = \"Toggles.\" }\n\
             }\n\
             _flags = [_flag(\"x\"), _flag(\"y\")]\n",
        ),
        (
            ".ael/sibling.k",
            "import ael\n\n\
             _sib = [\n    \
                 ael.Component(name) { title = \"Sib\", statement = \"Runs.\" }\n    \
                 for name in [\"s1\", \"s2\"]\n\
             ]\n",
        ),
        (
            ".ael/ext/make.k",
            "import ael\n\n\
             requirement = lambda slug: str -> ael.Requirement {\n    \
                 ael.Requirement(slug) { title = \"R\", statement = \"R.\" }\n\
             }\n",
        ),
        (
            ".ael/mixed/mixed.k",
            "import ael\nimport ext\n\n\
             _p = ext.requirement(\"p\")\n\
             _q = [ael.Requirement(n) { title = \"Q\", statement = \"Q.\" } for n in [\"q\"]]\n",
        ),
    ]);
    let ws = load_workspace(repo.root()).expect("compile generated entities");
    let loc_of = |kind, id: &str| {
        let loc = ws.graph.entities[&EntityKey::new(kind, id)]
            .loc
            .as_ref()
            .expect("entity has exact runtime loc");
        (loc.file.to_string_lossy().into_owned(), loc.line)
    };
    assert_eq!(
        loc_of(EntityKind::Component, "api"),
        (".ael/system.k".into(), 4)
    );
    assert_eq!(
        loc_of(EntityKind::Component, "a"),
        (".ael/system.k".into(), 6)
    );
    assert_eq!(
        loc_of(EntityKind::Component, "b"),
        (".ael/system.k".into(), 6)
    );
    assert_eq!(
        loc_of(EntityKind::Component, "c"),
        (".ael/system.k".into(), 10)
    );
    assert_eq!(
        loc_of(EntityKind::Component, "d"),
        (".ael/system.k".into(), 10)
    );
    assert_eq!(
        loc_of(EntityKind::Component, "s1"),
        (".ael/sibling.k".into(), 4)
    );
    assert_eq!(
        loc_of(EntityKind::Component, "s2"),
        (".ael/sibling.k".into(), 4)
    );
    assert_eq!(
        loc_of(EntityKind::Requirement, "x"),
        (".ael/system.k".into(), 14)
    );
    assert_eq!(
        loc_of(EntityKind::Requirement, "y"),
        (".ael/system.k".into(), 14)
    );
    assert_eq!(
        loc_of(EntityKind::Requirement, "p"),
        (".ael/ext/make.k".into(), 4)
    );
    assert_eq!(
        loc_of(EntityKind::Requirement, "q"),
        (".ael/mixed/mixed.k".into(), 5)
    );

    // Verify private `__ael_*` fields never leak into serialized entity JSON.
    for entity in ws.graph.entities.values() {
        let json = serde_json::to_string(entity).unwrap();
        assert!(!json.contains("__ael_"), "leaked private field: {json}");
    }

    let unresolved: Vec<_> = ws
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecUnresolvedRef)
        .map(|d| d.loc.as_ref().map(|loc| loc.line))
        .collect();
    assert_eq!(unresolved, vec![Some(6), Some(6)]);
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
            schema Child(Regime):
                child_unrelated?: [str]

            //- .ael/ext/real.k
            import ael as core
            schema Base(core.Regime):
                _private?: str
                active?: [str]
                unused_base?: [str]
            schema Sub(Base):
                _sub_private?: str
                unused_sub?: [str]

            //- .ael/system.k
            import ael
            import ael.ref
            import ext
            ael.Component("core") { title = "Core", statement = "Runs." }
            ael.Invariant("safe") {
                title = "Safe", statement = "Stays safe.", category = "safety"
                scope = [ref.Component("core")]
                holds_in = [ext.Sub { active = ["on"] }]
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
        [
            "regime field `unused_base` is not set by any `holds_in`",
            "regime field `unused_sub` is not set by any `holds_in`",
        ]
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
            .any(|d| d.message.contains("the `security` pack is not enabled")),
        "{:?}",
        ws.graph.diagnostics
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
