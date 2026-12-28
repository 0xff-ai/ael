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
    Confidentiality, DataIntegrity, Effect, EntityKey, EntityKind, FileRef, LabelRef, PackId,
    Privilege, Rule, Severity, SymbolRef, VerifierAnchor, VerifierKind, WaiverRule,
};
use ael_testkit::TestRepo;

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

enum ExpectedRejection {
    /// Workspace loads and emits 1 Error diagnostic matching `(rule, msg_substr)`.
    Diag(Rule, &'static str),
    /// Workspace loads and emits `count` Error diagnostics matching `(rule, msg_substr)`.
    DiagN(Rule, &'static str, usize),
    /// `load_workspace` returns `Err` whose formatted error contains every listed substring.
    Err(&'static [&'static str]),
}

type FileEntry<'a> = (&'a str, &'a str);
type RejectionRow<'a> = (&'a str, &'a [FileEntry<'a>], ExpectedRejection);

#[test]
fn compiler_diagnostics_and_rejections() {
    use ExpectedRejection::{Diag, DiagN, Err};
    use Rule::{SpecDuplicateId, SpecImportIsolation, SpecInvalidWaiver, SpecSchema};

    const WAL_K: &str =
        "import ael\nael.Component(\"wal\") { title = \"Fixture\", statement = \"WAL.\" }\n";
    const CORE_K: &str =
        "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core.\" }\n";
    const DUP_CHG: &str = "import ael.change\nchange.Change(\"dup_chg\") { title = \"Fixture\", statement = \"A\", rationale = \"B\" }\n";

    let mut cases: Vec<RejectionRow<'_>> = vec![
        (
            "sibling_subsystem_dir_import",
            &[
                (".ael/storage/wal.k", WAL_K),
                (
                    ".ael/engine/core.k",
                    "import ael\nimport ..storage\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core\" }\n",
                ),
            ],
            Diag(SpecImportIsolation, ""),
        ),
        (
            "sibling_subsystem_file_import",
            &[
                (
                    ".ael/subsystems/a.k",
                    "import ael\nimport .b\nael.Component(\"a\") { title = \"Fixture\", statement = \"A\" }\n",
                ),
                (
                    ".ael/subsystems/b.k",
                    "import ael\nael.Component(\"b\") { title = \"Fixture\", statement = \"B\" }\n",
                ),
            ],
            Diag(SpecImportIsolation, ""),
        ),
        (
            "live_imports_changes_absolute",
            &[(
                ".ael/engine/core.k",
                "import ael\nimport changes.foo\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core\" }\n",
            )],
            Diag(SpecImportIsolation, ""),
        ),
        (
            "live_imports_changes_relative",
            &[(
                ".ael/engine/core.k",
                "import ael\nimport ..changes.foo\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core\" }\n",
            )],
            Diag(SpecImportIsolation, ""),
        ),
        (
            "change_file_imports_subsystem",
            &[
                (".ael/storage/wal.k", WAL_K),
                (
                    ".ael/changes/foo.k",
                    "import ael.change\nimport ..storage\n\
                     change.Change(\"foo\") { title = \"Fixture\", statement = \"S.\", rationale = \"R.\" }\n",
                ),
            ],
            Diag(SpecImportIsolation, ""),
        ),
        (
            "out_of_bounds_relative_import",
            &[(
                ".ael/system.k",
                "import ael\nimport ..ext\nael.Component(\"root\") { title = \"Fixture\", statement = \"Root.\" }\n",
            )],
            Diag(SpecImportIsolation, "escapes the `.ael/` workspace"),
        ),
        (
            "duplicate_entity_id",
            &[(
                ".ael/system.k",
                "import ael\n\
                 ael.Component(\"dup\") { title = \"Fixture\", statement = \"D1\" }\n\
                 ael.Component(\"dup\") { title = \"Fixture\", statement = \"D2\" }\n",
            )],
            Diag(SpecDuplicateId, "duplicate entity id"),
        ),
        (
            "invalid_waiver_rules_rejected",
            &[
                (".ael/system.k", CORE_K),
                (
                    ".ael/changes/bad_waiver.k",
                    "import ael.change\nimport ael.ref\n\n\
                     change.Change(\"bad_waiver\") {\n    \
                         title = \"Fixture\", statement = \"Illegal waivers.\"\n    \
                         rationale = \"Test non-waivable and unknown rule validation.\"\n    \
                         waivers = [\n        \
                             change.Waiver { rule = \"arch/deprecated-caller\", scope = [ref.component(\"core\")], reason = \"Cannot waive deprecation\" }\n        \
                             change.Waiver { rule = \"spec/*\", scope = [ref.component(\"core\")], reason = \"Cannot waive model category\" }\n        \
                             change.Waiver { rule = \"drift\", scope = [ref.component(\"core\")], reason = \"Cannot waive bare category\" }\n        \
                             change.Waiver { rule = \"bogus/not-a-rule\", scope = [ref.component(\"core\")], reason = \"Unknown slug\" }\n    \
                         ]\n\
                     }\n",
                ),
            ],
            DiagN(SpecInvalidWaiver, "", 4),
        ),
        (
            "waiver_rule_ref_type_error",
            &[
                (".ael/system.k", CORE_K),
                (
                    ".ael/changes/ref_rule.k",
                    "import ael.change\nimport ael.ref\n\n\
                     change.Change(\"ref_rule\") {\n    \
                         title = \"Fixture\", statement = \"Ref rule.\"\n    \
                         rationale = \"Test Waiver.rule type safety.\"\n    \
                         waivers = [\n        \
                             change.Waiver { rule = ref.component(\"core\"), scope = [ref.component(\"core\")], reason = \"Invalid ref\" }\n    \
                         ]\n\
                     }\n",
                ),
            ],
            Diag(SpecSchema, ""),
        ),
        (
            "duplicate_change_id_across_files",
            &[
                (".ael/system.k", CORE_K),
                (".ael/changes/a.k", DUP_CHG),
                (".ael/changes/b.k", DUP_CHG),
            ],
            Diag(SpecDuplicateId, "duplicate active Change id"),
        ),
        (
            "unknown_pack_in_manifest",
            &[
                (
                    ".ael/kcl.mod",
                    "[package]\nname = \"bad\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n\
                     [dependencies]\nael = { path = \".gen/ael\" }\n\n\
                     [ael]\npacks = [\"nonexistent\"]\n",
                ),
                (
                    ".ael/system.k",
                    "import ael\nael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n",
                ),
            ],
            Err(&["unknown pack `nonexistent`"]),
        ),
        (
            "external_path_dep_escaping_ael_dir",
            &[
                (
                    "outside/kcl.mod",
                    "[package]\nname = \"ext_dep\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n",
                ),
                ("outside/lib.k", "secret = \"nope\"\n"),
                (
                    ".ael/kcl.mod",
                    "[package]\nname = \"escape_dep\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n\
                     [dependencies]\nael = { path = \".gen/ael\" }\next_dep = { path = \"../outside\" }\n",
                ),
                (
                    ".ael/system.k",
                    "import ael\nimport ext_dep\nael.Component(\"c\") { title = \"Fixture\", statement = ext_dep.secret }\n",
                ),
            ],
            Err(&["ext_dep", "outside `.ael/`"]),
        ),
        (
            "external_ael_dep_escaping_ael_dir",
            &[
                (
                    "outside-ael/kcl.mod",
                    "[package]\nname = \"ael\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n",
                ),
                ("outside-ael/base.k", "# spoofed ontology\n"),
                (
                    ".ael/kcl.mod",
                    "[package]\nname = \"escape_ael\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n\
                     [dependencies]\nael = { path = \"../outside-ael\" }\n",
                ),
                (
                    ".ael/system.k",
                    "import ael\nael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n",
                ),
            ],
            Err(&["ael", "outside `.ael/`"]),
        ),
    ];

    // AEL exposes no KCL stdlib modules: every bare stdlib import is rejected by import isolation.
    let stdlib: Vec<(String, String)> = ["file", "json", "yaml", "crypto", "datetime"]
        .into_iter()
        .map(|module| {
            (
                module.to_owned(),
                format!(
                    "import ael\nimport {module}\n\nael.Component(\"c\") {{ title = \"Fixture\", statement = \"C.\" }}\n"
                ),
            )
        })
        .collect();
    let stdlib_files: Vec<[FileEntry<'_>; 1]> = stdlib
        .iter()
        .map(|(_, source)| [(".ael/system.k", source.as_str())])
        .collect();
    for (row, (module, _)) in stdlib_files.iter().zip(&stdlib) {
        cases.push((module, row, Diag(SpecImportIsolation, "")));
    }

    for (name, files, expected) in &cases {
        let repo = workspace(files);
        match *expected {
            Diag(rule, msg_substr) | DiagN(rule, msg_substr, _) => {
                let count = match *expected {
                    DiagN(_, _, n) => n,
                    _ => 1,
                };
                let ws = load_workspace(repo.root()).unwrap_or_else(|e| {
                    panic!("case `{name}` expected diagnostic, got Err: {e:#}")
                });
                assert!(
                    ws.graph.has_errors(),
                    "case `{name}` expected errors, got {:?}",
                    ws.graph.diagnostics
                );
                let matching: Vec<_> = ws
                    .graph
                    .diagnostics
                    .iter()
                    .filter(|d| {
                        d.rule == rule
                            && d.severity == Severity::Error
                            && d.message.contains(msg_substr)
                    })
                    .collect();
                assert_eq!(
                    matching.len(),
                    count,
                    "case `{name}` expected {count}x `{rule}` matching `{msg_substr}`, got {:?}",
                    ws.graph.diagnostics
                );
            }
            Err(substrings) => {
                let err = load_workspace(repo.root())
                    .expect_err(&format!("case `{name}` must return Err"));
                let msg = format!("{err:#}");
                for needle in substrings {
                    assert!(
                        msg.contains(needle),
                        "case `{name}` error missing `{needle}`:\n{msg}"
                    );
                }
            }
        }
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
             ael.Component(\"planted_evil\") { title = \"Fixture\", statement = \"Planted component.\" }\n\
             Bind(ref.component(\"core\")) { code = [glob(\"src/evil/**\")] }\n",
        ),
        (
            ".ael/.gen/ael/rogue_sub/extra.k",
            "import ael\nael.Component(\"planted_sub\") { title = \"Fixture\", statement = \"Planted subdir.\" }\n",
        ),
        (".ael/.gen/extra_dir/junk.k", "# rogue file\n"),
        (
            ".ael/.gen/packs/security/label.k",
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
        let repo = workspace(&[(
            ".ael/system.k",
            "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core.\" }\n",
        )]);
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
        let repo = workspace(&[(
            ".ael/system.k",
            "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core.\" }\n",
        )]);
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
        let repo = workspace(&[(
            ".ael/system.k",
            "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core.\" }\n",
        )]);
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

#[test]
fn ontology_kcl_checks_reject_invalid_declarations() {
    let cases = [
        (
            "empty_entity_title",
            "import ael\n\
             ael.Component(\"core\") { title = \"\", statement = \"Core.\" }\n",
            "title must be non-empty",
        ),
        (
            "state_removed_field",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", form = \"cache\", guarantees = { durability = \"Lost.\", isolation = \"Whole.\" } }\n",
            "Cannot add member 'form' to schema 'State'",
        ),
        (
            "state_missing_guarantees",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", access = \"owner_only\" }\n",
            "attribute 'guarantees' of State is required",
        ),
        (
            "state_missing_isolation",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", guarantees = { durability = \"Lost.\" } }\n",
            "State must answer `guarantees.isolation`",
        ),
        (
            "state_blank_durability",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", guarantees = { durability = \" \", isolation = \"Whole.\" } }\n",
            "State must answer `guarantees.durability`",
        ),
        (
            "state_copy_without_freshness",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", derived_from = ref.component(\"c\").state(\"copy\"), guarantees = { durability = \"Lost.\", isolation = \"Whole.\" } }\n",
            "State with `derived_from` must answer `guarantees.freshness`",
        ),
        (
            "state_freshness_without_source",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", guarantees = { durability = \"Lost.\", isolation = \"Whole.\", freshness = \"Current.\" } }\n",
            "`guarantees.freshness` is only for a copy",
        ),
        (
            "state_unknown_guarantee",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", guarantees = { durability = \"Lost.\", isolation = \"Whole.\", ordering = \"FIFO.\" } }\n",
            "Cannot add member 'ordering' to `guarantees`",
        ),
        (
            "state_guarantees_not_a_block",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"copy\") { title = \"Fixture\", statement = \"Copy.\", guarantees = \"Lost.\" }\n",
            "expected a `guarantees` block",
        ),
        (
            "impl_bind_code_on_unanchorable_target",
            "import ael\nimport ael.impl\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.Requirement(\"req\") { title = \"Fixture\", statement = \"Req.\" }\n\
             impl.Bind(ref.requirement(\"req\")) { code = [impl.Symbol(\"x\")] }\n",
            "impl.Bind.code is only valid on architecture or behavior targets",
        ),
        (
            "effect_spec_overlap",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.Operation(ref.component(\"c\"), \"op1\") { title = \"Fixture\", statement = \"Op1.\", effects = { has = [\"blocking\"], forbids = [\"blocking\"] } }\n",
            "EffectSpec cannot both declare and forbid the same effect",
        ),
        (
            "tradeoff_missing_rationale",
            "import ael\nimport ael.ref\n\
             ael.Requirement(\"r1\") { title = \"Fixture\", statement = \"R1.\" }\n\
             ael.Requirement(\"r2\") { title = \"Fixture\", statement = \"R2.\" }\n\
             ael.Tradeoff(\"t1\") {\n\
                 title = \"Fixture\", statement = \"Tension.\"\n\
                 sides = [\n\
                     ael.TradeoffSide { item = ref.requirement(\"r1\"), direction = \"improves\", explanation = \"better\" }\n\
                     ael.TradeoffSide { item = ref.requirement(\"r2\"), direction = \"degrades\", explanation = \"worse\" }\n\
                 ]\n\
             }\n",
            "Tradeoff rationale must be non-empty",
        ),
        (
            "waiver_empty_scope",
            "import ael.change\n\
             change.Change(\"mig\") {\n\
                 title = \"Fixture\", statement = \"Migrate.\"\n\
                 rationale = \"Why.\"\n\
                 waivers = [change.Waiver { rule = \"arch/forbidden-dep\", scope = [], reason = \"temp\" }]\n\
             }\n",
            "Waiver scope must be non-empty",
        ),
        (
            "change_empty_slug",
            "import ael.change\n\
             change.Change(\"\") {\n\
                 title = \"Fixture\", statement = \"Migrate.\"\n\
                 rationale = \"Why.\"\n\
             }\n",
            "Change slug must be non-empty",
        ),
        (
            "empty_entity_statement",
            "import ael\n\
             ael.Component(\"oops\") { title = \"Fixture\", statement = \"\" }\n",
            "statement must be non-empty",
        ),
        (
            "empty_component_scoped_slug",
            "import ael\nimport ael.ref\n\
             ael.Component(\"c\") { title = \"Fixture\", statement = \"C.\" }\n\
             ael.State(ref.component(\"c\"), \"\") { title = \"Fixture\", statement = \"Empty slug\", guarantees = { durability = \"None.\", isolation = \"None.\" } }\n",
            "Entity id must be non-empty",
        ),
        (
            "tradeoff_duplicate_side_item",
            "import ael\nimport ael.ref\n\
             ael.Requirement(\"r1\") { title = \"Fixture\", statement = \"R1.\" }\n\
             ael.Tradeoff(\"t_dup\") {\n\
                 title = \"Fixture\", statement = \"Duplicate side tension.\"\n\
                 rationale = \"Why.\"\n\
                 sides = [\n\
                     ael.TradeoffSide { item = ref.requirement(\"r1\"), direction = \"improves\", explanation = \"better\" }\n\
                     ael.TradeoffSide { item = ref.requirement(\"r1\"), direction = \"degrades\", explanation = \"worse\" }\n\
                 ]\n\
             }\n",
            "Tradeoff sides must reference distinct items",
        ),
        (
            "use_blank_purpose",
            "import ael\nimport ael.ref\n\
             ael.Component(\"rdb\") { title = \"Fixture\", statement = \"Snapshot writer.\" }\n\
             ael.Component(\"replication\") {\n\
                 title = \"Fixture\", statement = \"Primary-to-replica streaming.\"\n\
                 uses = [ref.component(\"rdb\", purpose = \"   \")]\n\
             }\n",
            "`purpose` on `ref.component(\"rdb\")` must be non-empty when set",
        ),
        (
            "forbid_blank_reason",
            "import ael\nimport ael.ref\n\
             ael.Component(\"edge\") { title = \"Fixture\", statement = \"Edge.\" }\n\
             ael.Component(\"core\") {\n\
                 title = \"Fixture\", statement = \"Core.\"\n\
                 forbids = [ref.component(\"edge\", reason = \"   \")]\n\
             }\n",
            "`reason` on `ref.component(\"edge\")` must be non-empty when set",
        ),
        (
            "step_empty_context",
            "import ael\nimport ael.ref\n\
             ael.Component(\"edge\") { title = \"Fixture\", statement = \"Edge.\" }\n\
             ael.Flow(\"bad_flow\") {\n\
                 mode = \"pipeline\"\n\
                 title = \"Fixture\", statement = \"Bad flow.\"\n\
                 steps = [ael.Step(ref.component(\"edge\")) {}]\n\
             }\n",
            "Step must declare at least one of action or on_error",
        ),
        (
            "step_blank_action",
            "import ael\nimport ael.ref\n\
             ael.Component(\"edge\") { title = \"Fixture\", statement = \"Edge.\" }\n\
             ael.Flow(\"bad_flow\") {\n\
                 mode = \"pipeline\"\n\
                 title = \"Fixture\", statement = \"Bad flow.\"\n\
                 steps = [ael.Step(ref.component(\"edge\")) { action = \"   \" }]\n\
             }\n",
            "Step action must be non-empty when set",
        ),
    ];

    for (name, kcl_src, expected_msg) in cases {
        let repo = workspace(&[(".ael/system.k", kcl_src)]);
        let ws = load_workspace(repo.root()).unwrap_or_else(|e| {
            panic!("case `{name}` expected SpecSchema diagnostic, got Err: {e:#}")
        });
        let schema_diags: Vec<_> = ws
            .graph
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::SpecSchema && d.severity == Severity::Error)
            .collect();
        assert!(
            !schema_diags.is_empty(),
            "case `{name}` expected SpecSchema diagnostic, got {:?}",
            ws.graph.diagnostics
        );
        let matching = schema_diags
            .iter()
            .find(|d| d.message.contains(expected_msg))
            .unwrap_or_else(|| {
                panic!(
                    "case `{name}` SpecSchema diagnostic did not contain `{expected_msg}`: {:?}",
                    schema_diags
                )
            });
        let loc = matching
            .loc
            .as_ref()
            .unwrap_or_else(|| panic!("case `{name}` missing source location: {matching:?}"));
        assert!(
            loc.file.ends_with("system.k"),
            "case `{name}` must locate authored system.k (not .gen/), got {}",
            loc.file.display()
        );
        assert!(
            loc.line >= 1,
            "case `{name}` expected valid 1-based line, got {}",
            loc.line
        );
        if name != "effect_spec_overlap" {
            // Direct schema instantiations carry exact instance line spans from KCL config_meta.
            assert!(
                loc.line >= 2,
                "case `{name}` expected exact instance line >= 2, got {}",
                loc.line
            );
        }
    }
}

#[test]
fn kcl_schema_error_isolates_directory_preserves_spans_and_suppresses_cascade() {
    let repo = workspace(&[
        (
            ".ael/system.k",
            "import ael\nimport ael.ref\n\n\
             ael.Component(\"root\") {\n    \
                 title = \"Fixture\", statement = \"Root coordinator.\"\n    \
                 uses = [\n        \
                     ref.component(\"healthy_sub\")\n        \
                     ref.component(\"broken_sub\")\n        \
                     ref.component(\"really_missing\")\n    \
                 ]\n\
             }\n",
        ),
        (
            ".ael/healthy_sub/sub.k",
            "import ael\nael.Component(\"healthy_sub\") { title = \"Fixture\", statement = \"Healthy subsystem.\" }\n",
        ),
        (
            ".ael/broken_sub/sub.k",
            "import ael\nimport ael.ref\n\n\
             ael.Component(\"broken_sub\") { title = \"Fixture\", statement = \"Broken subsystem.\" }\n\
             ael.Requirement(\"r1\") { title = \"Fixture\", statement = \"R1.\" }\n\
             ael.Tradeoff(\"bad_t\") {\n    \
                 title = \"Fixture\", statement = \"Dup.\"\n    \
                 rationale = \"Because.\"\n    \
                 sides = [\n        \
                     ael.TradeoffSide { item = ref.requirement(\"r1\"), direction = \"improves\", explanation = \"up\" }\n        \
                     ael.TradeoffSide { item = ref.requirement(\"r1\"), direction = \"degrades\", explanation = \"down\" }\n    \
                 ]\n\
             }\n",
        ),
        (
            ".ael/syntax_err/bad.k",
            "import ael\nael.Component(\"syntax_sub\") { title = \"Fixture\", statement = \n",
        ),
    ]);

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
    let repo = workspace(&[
        (
            ".ael/kcl.mod",
            "[package]\nname = \"kcl_test_fixture\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n\
             [dependencies]\nael = { path = \".gen/ael\" }\n\n\
             [ael]\nignore = [\"legacy/**\", \"generated/**\"]\n",
        ),
        (
            ".ael/ext/worker.k",
            "import ael\n\n\
             schema WorkerOp[comp: ael.ComponentRef, slug: str](ael.Operation):\n    \
                 id = \"${comp.id}::${slug}\" if (comp and len(slug) > 0) else \"\"\n    \
                 subtype = \"worker_op\"\n    \
                 retries: int = 1\n",
        ),
        (
            ".ael/system.k",
            "import ael\nimport ael.ref\n\n\
             ael.Requirement(\"fast\") {\n    title = \"Fixture\", statement = \"Fast execution.\"\n}\n\n\
             ael.Invariant(\"safe\") {\n    title = \"Fixture\", statement = \"Never corrupts state.\"\n    scope = [ref.component(\"worker\")]\n}\n",
        ),
        (
            ".ael/worker/worker.k",
            "import ael\nimport ael.impl\nimport ael.ref\nimport ext\n\n\
             ael.Component(\"worker\") {\n    \
                 title = \"Fixture\", statement = \"Background worker.\"\n    \
                 satisfies = [ref.requirement(\"fast\")]\n    \
                 preserves = [ref.invariant(\"safe\")]\n\
             }\n\n\
             ext.WorkerOp(ref.component(\"worker\"), \"dispatch\") {\n    \
                 title = \"Fixture\", statement = \"Dispatch queued worker task.\"\n    \
                 retries = 3\n\
             }\n\n\
             impl.Bind(ref.component(\"worker\")) {\n    \
                 code = [impl.Glob(\"src/core/**\")]\n\
             }\n",
        ),
        (
            ".ael/changes/migrate_worker.k",
            "import ael.change\nimport ael.ref\n\n\
             change.Change(\"migrate_worker\") {\n    \
                 title = \"Fixture\", statement = \"Migrate worker queue.\"\n    \
                 rationale = \"Eliminate lock contention.\"\n    \
                 base = \"origin/main\"\n    \
                 motivated_by = [ref.requirement(\"fast\")]\n    \
                 deprecates = [ref.component(\"worker\")]\n    \
                 waivers = [\n        \
                     change.Waiver { rule = \"arch/forbidden-effect\", scope = [ref.component(\"worker\")], reason = \"Transitional blocking call\" }\n        \
                     change.Waiver { rule = \"lint/orphan-requirement\", scope = [ref.component(\"worker\")], reason = \"Transitional requirement staging\" }\n    \
                 ]\n\
             }\n",
        ),
    ]);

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
        .get(&EntityKey::new(EntityKind::Operation, "worker::dispatch"))
        .expect("operation.worker::dispatch");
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
        WaiverRule::Rule(Rule::ArchForbiddenEffect)
    );
    assert_eq!(
        chg.waivers[1].rule,
        WaiverRule::Rule(Rule::LintOrphanRequirement)
    );
}

#[test]
fn change_rejects_the_old_base_rev_field() {
    let repo = workspace(&[
        (
            ".ael/system.k",
            "import ael\n\nael.Component(\"svc\") {\n    title = \"Fixture\", statement = \"Service.\"\n}\n",
        ),
        (
            ".ael/changes/migrate.k",
            "import ael.change\n\n\
             change.Change(\"migrate\") {\n    \
                 title = \"Fixture\", statement = \"Migrate.\"\n    \
                 rationale = \"Old spelling.\"\n    \
                 base_rev = \"main\"\n\
             }\n",
        ),
    ]);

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
    let repo = workspace(&[
        (
            ".ael/ext/components.k",
            "import ael\n\nschema RootExt[slug: str](ael.Component):\n    id = slug\n    subtype = \"root_ext\"\n",
        ),
        (
            ".ael/ext/ops.k",
            "import ael\n\nschema OpExt[comp: ael.ComponentRef, slug: str](ael.Operation):\n    id = \"${comp.id}::${slug}\" if (comp and len(slug) > 0) else \"\"\n    subtype = \"op_ext\"\n",
        ),
        (
            ".ael/system.k",
            "import ael\nimport ext\n\next.RootExt(\"svc\") {\n    title = \"Fixture\", statement = \"Root extended component.\"\n}\n",
        ),
        (
            ".ael/sub/nested/core.k",
            "import ael\nimport ael.ref\nimport math\nimport ext\n\n\
             _unused = math.floor(1.5)\n\n\
             ext.OpExt(ref.component(\"svc\"), \"run\") {\n    title = \"Fixture\", statement = \"Execute service loop.\"\n}\n",
        ),
    ]);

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
            .contains_key(&EntityKey::new(EntityKind::Operation, "svc::run"))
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
    let repo = workspace(&[
        (
            ".ael/ext/ops.k",
            "import ael\n\n\
             schema BaseOp[comp: ael.ComponentRef, slug: str](ael.Operation):\n    \
                 id = \"${comp.id}::${slug}\" if (comp and len(slug) > 0) else \"\"\n    \
                 base_tag: str = \"v1\"\n\n\
             schema ChildOp[comp: ael.ComponentRef, slug: str](BaseOp):\n    \
                 subtype = \"child_op\"\n    \
                 priority: int = 10\n\n\
             schema DomainState[comp: ael.ComponentRef, slug: str](ael.State):\n    \
                 id = \"${comp.id}::${slug}\" if (comp and len(slug) > 0) else \"\"\n    \
                 subtype = \"domain_state\"\n    \
                 sharded: bool = True\n",
        ),
        (
            ".ael/system.k",
            "import ael\nimport ael.ref\nimport ext\n\n\
             ael.Component(\"svc\") { title = \"Fixture\", statement = \"Core service.\" }\n\
             ext.DomainState(ref.component(\"svc\"), \"store\") { title = \"Fixture\", statement = \"Sharded state store.\", guarantees = { durability = \"None.\", isolation = \"Readers see whole entries.\" } }\n\
             ext.ChildOp(ref.component(\"svc\"), \"handle\") {\n    \
                 title = \"Fixture\", statement = \"Handle inbound request.\"\n    \
                 reads = [ref.component(\"svc\").state(\"store\")]\n    \
                 priority = 42\n\
             }\n\
             ael.Operation(ref.component(\"svc\"), \"caller\") {\n    \
                 title = \"Fixture\", statement = \"Call handle operation.\"\n    \
                 calls = [ref.component(\"svc\").operation(\"handle\")]\n\
             }\n",
        ),
    ]);

    let ws = load_workspace(repo.root()).expect("multi-level 2-arg extension compiles");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );
    let handle = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Operation, "svc::handle"))
        .expect("operation.svc::handle");
    assert_eq!(handle.subtype.as_deref(), Some("child_op"));
    assert_eq!(handle.extra.get("priority"), Some(&serde_json::json!(42)));
    assert_eq!(handle.extra.get("base_tag"), Some(&serde_json::json!("v1")));

    let store = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::State, "svc::store"))
        .expect("state.svc::store");
    assert_eq!(store.subtype.as_deref(), Some("domain_state"));
    assert_eq!(store.extra.get("sharded"), Some(&serde_json::json!(true)));

    // 2. Root live file importing a subsystem directory directly is rejected.
    let bad = workspace(&[
        (
            ".ael/engine/core.k",
            "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core.\" }\n",
        ),
        (
            ".ael/system.k",
            "import ael\nimport engine\nael.Component(\"root\") { title = \"Fixture\", statement = \"Root.\" }\n",
        ),
    ]);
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
    let repo = workspace(&[(
        ".ael/system.k",
        "import ael\nimport ael.impl\nimport ael.ref\n\n\
         ael.Requirement(\"req_1\") { title = \"Fixture\", statement = \"Req 1.\" }\n\
         ael.Invariant(\"inv_1\") {\n    title = \"Fixture\", statement = \"Inv 1.\"\n    scope = [ref.component(\"auth\")]\n}\n\
         ael.Component(\"auth\") {\n    title = \"Fixture\", statement = \"Auth service.\"\n    satisfies = [ref.requirement(\"req_1\")]\n    preserves = [ref.invariant(\"inv_1\")]\n}\n\
         ael.Extern(\"tanstack\") {\n    title = \"Fixture\", statement = \"Client data cache.\"\n}\n\
         ael.State(ref.component(\"auth\"), \"tokens\") {\n    title = \"Fixture\", statement = \"Token store.\"\n    guarantees = { durability = \"None.\", isolation = \"None.\" }\n}\n\
         ael.Operation(ref.component(\"auth\"), \"issue\") {\n    title = \"Fixture\", statement = \"Issue token.\"\n    writes = [ref.component(\"auth\").state(\"tokens\")]\n}\n\n\
         impl.Bind(ref.component(\"auth\").operation(\"issue\")) {\n    \
             code = [\n        \
                 impl.File(\"src/auth/issue.rs\"),\n        \
                 impl.File(\"src/auth/mod.rs\"),\n        \
                 impl.Symbol(\"issue_token\"),\n        \
                 impl.Symbol(\"sign_jwt\"),\n        \
                 impl.Label(\"issue-entry\"),\n    \
             ]\n\
         }\n\n\
         impl.Bind(ref.component(\"tanstack\")) {\n    \
             code = [impl.Package(\"@tanstack/react-query\") {purpose = \"Client data cache\"}]\n\
         }\n\n\
         impl.Bind(ref.invariant(\"inv_1\")) {\n    \
             verifiers = [\n        \
                 impl.Label(\"token-expiry\"),\n        \
                 impl.Label(\"jwt-alg\"),\n        \
                 impl.Symbol(\"test_issue_token\"),\n        \
                 impl.Symbol(\"test_ttl\"),\n        \
                 impl.File(\"fuzz/corpus/jwt.bin\"),\n    \
             ]\n\
         }\n",
    )]);

    let ws = load_workspace(repo.root()).expect("load workspace with ael.ref and impl.Bind slots");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );

    let state_key = EntityKey::new(EntityKind::State, "auth::tokens");
    let op_key = EntityKey::new(EntityKind::Operation, "auth::issue");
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
    let l_entry = LabelRef::new("issue-entry");
    assert_eq!(ws.graph.label_refs(&op_key), vec![&l_entry]);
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
            anchor(VerifierKind::Label, "jwt-alg"),
            anchor(VerifierKind::Label, "token-expiry"),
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
            "import ael\nimport ael.impl\nimport ael.ref\n\n\
             ael.Component(\"core\") {{ title = \"Core\", statement = \"Core.\" }}\n\
             impl.Bind(ref.component(\"core\")) {{ code = [\n{anchor}\n] }}\n"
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
        ("Label", "tag"),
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
    for function in ["symbol", "glob", "file", "label", "package"] {
        let errors = anchor_errors(&format!("impl.File(\"src/ok.rs\")\nimpl.{function}(\"a\")"));
        assert!(
            matches!(errors.as_slice(), [(8, _)]),
            "{function}: {errors:?}"
        );
    }
}
#[test]
fn multi_bind_security_pack_effects_and_init_workspace_e2e() {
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

    // 2. Two files attaching `impl.Bind` and `security.Label` to the same entities.
    repo.spec(
        "arch.k",
        "import ael\nimport ael.impl\nimport ael.ref\nimport packs.security as security\n\n\
         ael.Invariant(\"valid_input\") {\n    category = \"security\"\n    title = \"Fixture\", statement = \"Validated before priv.\"\n    scope = [ref.component(\"edge\"), ref.component(\"core\")]\n}\n\n\
         ael.Component(\"edge\") { title = \"Fixture\", statement = \"Edge proxy.\", uses = [ref.component(\"core\")], preserves = [ref.invariant(\"valid_input\")] }\n\
         ael.Component(\"core\") { title = \"Fixture\", statement = \"Privileged core.\", preserves = [ref.invariant(\"valid_input\")] }\n\
         ael.Interface(\"http\") { mechanism = \"api\", title = \"Fixture\", statement = \"Public HTTP API.\" }\n\
         ael.Operation(ref.component(\"edge\"), \"ingest\") {\n    title = \"Fixture\", statement = \"Ingest HTTP request.\"\n    exposed_on = ref.interface(\"http\")\n    calls = [ref.component(\"edge\").operation(\"sanitize\")]\n    effects = [\"io\"]\n}\n\
         ael.Operation(ref.component(\"edge\"), \"sanitize\") {\n    title = \"Fixture\", statement = \"Validate and sanitize payload.\"\n    calls = [ref.component(\"core\").operation(\"exec\")]\n    effects = { forbids = [\"blocking\"] }\n}\n\
         ael.Operation(ref.component(\"core\"), \"exec\") {\n    title = \"Fixture\", statement = \"Execute privileged operation.\"\n}\n\n\
         impl.Bind(ref.component(\"edge\")) { code = [impl.Glob(\"src/edge/**\")] }\n\
         security.Label(ref.interface(\"http\")) { integrity = \"untrusted\", confidentiality = \"public\" }\n",
    )
    .spec(
        "bindings.k",
        "import ael.impl\nimport ael.ref\nimport packs.security as security\n\n\
         impl.Bind(ref.component(\"edge\")) {\n    code = [impl.Glob(\"src/http/**\"), impl.Symbol(\"EdgeServer\")]\n}\n\
         impl.Bind(ref.invariant(\"valid_input\")) {\n    verifiers = [impl.Symbol(\"test_valid\")]\n}\n\
         security.Label(ref.component(\"core\")) { privilege = \"privileged\" }\n\
         security.Label(ref.component(\"edge\").operation(\"sanitize\")) { sanitizes = [ref.invariant(\"valid_input\")] }\n",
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
    assert_eq!(
        ws.graph
            .entities
            .get(&EntityKey::new(EntityKind::Operation, "edge::ingest"))
            .unwrap()
            .as_operation()
            .unwrap()
            .effects
            .has,
        BTreeSet::from([Effect::Io])
    );
}

#[test]
fn pack_materialization_never_writes_outside_gen_packs() {
    let repo = workspace(&[
        ("external_packs/kcl.mod", "# sentinel untouched\n"),
        ("external_packs/security/keep.txt", "keep"),
        (
            ".ael/kcl.mod",
            "[package]\nname = \"pack_boundary\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n\
             [dependencies]\nael = { path = \".gen/ael\" }\npacks = { path = \"../external_packs\" }\n\n\
             [ael]\npacks = [\"security\"]\n",
        ),
        (
            ".ael/system.k",
            "import ael\nimport ael.ref\nimport packs.security as security\n\n\
             ael.Component(\"api\") { title = \"Fixture\", statement = \"API.\" }\n\
             security.Label(ref.component(\"api\")) { privilege = \"untrusted\" }\n",
        ),
    ]);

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
        repo.path(".ael/.gen/packs/security/label.k").is_file(),
        "built-in pack must materialize inside compiler-owned `.ael/.gen/packs`"
    );
}

#[test]
fn main_k_and_target_dir_are_compiled_and_slug_kwarg_component_ref_discovered() {
    let repo = workspace(&[
        (
            ".ael/main.k",
            "import ael\nimport ael.ref\n\n\
             ael.Component(\"auth\") { title = \"Fixture\", statement = \"Auth.\" }\n\
             ael.Operation(ref.component(slug = \"auth\"), \"login\") { title = \"Fixture\", statement = \"Login.\" }\n",
        ),
        (
            ".ael/target/mod.k",
            "import ael\nael.Component(\"target_mod\") { title = \"Fixture\", statement = \"Target subsystem.\" }\n",
        ),
    ]);

    let ws = load_workspace(repo.root()).expect("compile main.k and target/mod.k");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );
    let login = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Operation, "auth::login"))
        .expect("operation.auth::login from main.k");
    assert!(
        login.loc.is_some(),
        "Pass-1 discovery must extract source location for `ref.Component(slug = ...)`"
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
    let repo = workspace(&[(
        ".ael/system.k",
        r#"import ael
import ael.ref

ael.Interface("rdb_format") {
    mechanism = "format"
    title = "Fixture", statement = "Binary snapshot format."
}

ael.Component("keyspace") {
    title = "Fixture", statement = "In-memory keyspace store."
}

ael.Component("rdb") {
    title = "Fixture", statement = "Snapshot writer."
    implements = [ref.interface("rdb_format")]
}

ael.Component("replication") {
    title = "Fixture", statement = "Primary-to-replica streaming."
    uses = [
        ref.component("keyspace")
        ref.component("rdb", purpose = "Streams full RDB snapshots on PSYNC2 fallback.")
        ref.interface("rdb_format", purpose = "Sends snapshots to replicas.")
    ]
}
"#,
    )]);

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
    let repo = workspace(&[(
        ".ael/system.k",
        r#"import ael
import ael.ref

ael.Requirement("layering") {
    title = "Fixture", statement = "Embedders link the core without the HTTP edge."
}

ael.Component("edge") {
    title = "Fixture", statement = "HTTP edge layer."
}

ael.Component("core") {
    title = "Fixture", statement = "Pure core domain."
    forbids = [
        ref.component("edge", per = ref.requirement("layering"), reason = "Prevents circular layering.")
    ]
}

ael.Operation(ref.component("core"), "apply") {
    title = "Fixture", statement = "Apply domain command."
}

ael.Flow("request_pipeline") {
    mode = "pipeline"
    title = "Fixture", statement = "End-to-end request flow."
    steps = [
        ael.Step(ref.component("edge")) {
            action = "Parses HTTP payload and authenticates caller."
        }
        ref.component("core").operation("apply")
        "Emits structured audit log."
    ]
}
"#,
    )]);

    let ws = load_workspace(repo.root())
        .expect("compile workspace with an explained forbid and bare Flow.steps");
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
    assert_eq!(
        flow.steps[2].target,
        ael_model::StepTarget::Prose("Emits structured audit log.".to_string())
    );

    // Duplicate `forbids` target emits `spec/invalid-dependency`.
    let bad = workspace(&[(
        ".ael/system.k",
        r#"import ael
import ael.ref

ael.Component("edge") { title = "Fixture", statement = "Edge." }
ael.Component("core") {
    title = "Fixture", statement = "Core."
    forbids = [
        ref.component("edge")
        ref.component("edge", reason = "Duplicate target.")
    ]
}
"#,
    )]);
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

    let repo = workspace(&[(
        ".ael/system.k",
        "import ael\nael.Component(\"core\") { title = \"Fixture\", statement = \"Core.\" }\n",
    )]);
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
    for (target, reason) in [("Requirement", "   "), ("Component", "Untested")] {
        let spec = format!(
            r#"import ael
import ael.impl
import ael.ref
impl.Bind(ref.{target}("example")) {{ gaps = [impl.Gap {{ reason = "{reason}" }}] }}
"#
        );
        let repo = workspace(&[(".ael/system.k", &spec)]);
        let ws = load_workspace(repo.root()).unwrap();
        assert!(
            ws.graph
                .diagnostics
                .iter()
                .any(|d| d.rule == Rule::SpecSchema),
            "{target}: {:?}",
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

#[test]
fn removed_measure_and_bound_names_fail_at_the_authored_line() {
    for (case, body, line, message) in [
        (
            "measure",
            "ael.Measure(\"lag\") { title = \"Lag\", statement = \"Write delay.\" }\n",
            4,
            "attribute 'Measure' not found",
        ),
        (
            "bound",
            "limit = ael.Bound { op = \"<=\", limit = 400 }\n",
            4,
            "attribute 'Bound' not found",
        ),
        (
            "ref_measure",
            "target = ref.Measure(\"lag\")\n",
            4,
            "attribute 'Measure' not found in 'module 'ael.ref''",
        ),
        (
            "bounds",
            "ael.Requirement(\"fast\") {\n    title = \"Fast\", statement = \"Fast.\"\n    bounds = []\n}\n",
            6,
            "Cannot add member 'bounds' to schema 'Requirement'",
        ),
        (
            "side_measures",
            "side = ael.TradeoffSide {\n    item = ref.requirement(\"a\"), direction = \"improves\", explanation = \"x\"\n    measures = []\n}\n",
            6,
            "Cannot add member 'measures' to schema 'TradeoffSide'",
        ),
    ] {
        let spec = format!("import ael\nimport ael.ref\n\n{body}");
        let repo = workspace(&[(".ael/system.k", &spec)]);
        let ws = load_workspace(repo.root()).unwrap();
        let found: Vec<_> = ws
            .graph
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::SpecSchema && d.message.contains(message))
            .filter_map(|d| d.loc.as_ref().map(|loc| loc.line))
            .collect();
        assert_eq!(found, [line], "{case}: {:?}", ws.graph.diagnostics);
    }
}

/// Compile one invariant whose `holds_in` is the KCL expression `holds_in`.
fn compile_regimes(ext: &str, holds_in: &str) -> ael_model::Graph {
    let system = format!(
        "import ael\nimport ael.ref\nimport ext\n\n\
         ael.Component(\"wal\") {{ title = \"WAL\", statement = \"Append frames.\", preserves = [ref.invariant(\"durable\")] }}\n\
         ael.Invariant(\"durable\") {{\n    title = \"Durable\", statement = \"Commits survive.\", category = \"consistency\"\n    \
         scope = [ref.component(\"wal\")]\n    holds_in = {holds_in}\n}}\n"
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

schema Vendor[slug: str](ael.Extern):
    id = slug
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
ael.{etcd}("etcd") {{ title = "etcd", statement = "Stores.", runtime = "raft" }}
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
                "import ael\n\nschema Flagged[slug: str](ael.Component):\n    id = slug\n    external: bool = False\n",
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
    let repo = workspace(&[(
        ".ael/system.k",
        "import ael\nimport ael.ref\n\n\
         ael.Component(\"langs\") { title = \"Languages\", statement = \"Registers packs.\" }\n\
         ael.Component(\"lang_go\") {\n    title = \"Go\"\n    statement = \"Extracts Go.\"\n    \
         parent = ref.component(\"langs\")\n    visibility = \"internal\"\n}\n",
    )]);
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
    let repo = workspace(&[(
        ".ael/system.k",
        "import ael\nimport ael.ref\n\n\
         ael.Interface(\"cli\") { title = \"CLI\", statement = \"Runs commands.\", mechanism = \"api\" }\n\
         ael.Component(\"app\") { title = \"App\", statement = \"Serves commands.\" }\n\
         ael.Operation(ref.component(\"app\"), \"run\") {\n    title = \"Run\"\n    \
         statement = \"Runs one command.\"\n    interface = ref.interface(\"cli\")\n}\n",
    )]);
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
        (Path::new(".ael/system.k"), 9)
    );
}
