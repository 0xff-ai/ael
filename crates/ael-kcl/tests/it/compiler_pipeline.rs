//! 3-pass KCL compiler tests: `spec/import-isolation`, `spec/unresolved-ref` collisions,
//! `.ael/ext/*.k` repo-local extensions (1-arg and 2-arg component-scoped), `import ael.ref`,
//! declarative `impl.Bind` slots, `[ael] ignore` in `kcl.mod`, `Change` + `WaiverRule`
//! validation.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use ael_kcl::{
    KclError, init_workspace_with_ignores, load_ignore_patterns, load_workspace,
    load_workspace_with_timeout,
};
use ael_model::{
    Confidentiality, DataIntegrity, Effect, EntityKey, EntityKind, FileRef, LabelRef, PackId,
    Privilege, Rule, Severity, SymbolRef, VerifierAnchor, VerifierKind, WaiverRule,
};
use ael_testkit::{TestRepo, fixture_path, fixture_str};

const PORTABLE_KCL_MOD: &str = fixture_str!("compiler_pipeline/shared/portable/.ael/kcl.mod");

fn workspace(files: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", PORTABLE_KCL_MOD);
    for (path, content) in files {
        repo.write(path, content);
    }
    repo
}

/// A non-git workspace seeded with the portable manifest, overlaid with the scenario `dir`.
fn scenario(dir: &Path) -> TestRepo {
    let repo = workspace(&[]);
    repo.copy_dir(dir);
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

#[test]
fn compiler_diagnostics_and_rejections() {
    use ExpectedRejection::{Diag, DiagN, Err};
    use Rule::{SpecDuplicateId, SpecImportIsolation, SpecInvalidWaiver, SpecSchema};

    let scenarios = fixture_path!("compiler_pipeline/compiler_diagnostics_and_rejections");
    let cases: [(&str, ExpectedRejection); 13] = [
        (
            "sibling_subsystem_dir_import",
            Diag(SpecImportIsolation, ""),
        ),
        (
            "sibling_subsystem_file_import",
            Diag(SpecImportIsolation, ""),
        ),
        (
            "live_imports_changes_absolute",
            Diag(SpecImportIsolation, ""),
        ),
        (
            "live_imports_changes_relative",
            Diag(SpecImportIsolation, ""),
        ),
        (
            "change_file_imports_subsystem",
            Diag(SpecImportIsolation, ""),
        ),
        (
            "out_of_bounds_relative_import",
            Diag(SpecImportIsolation, "escapes the `.ael/` workspace"),
        ),
        (
            "duplicate_entity_id",
            Diag(SpecDuplicateId, "duplicate entity id"),
        ),
        (
            "invalid_waiver_rules_rejected",
            DiagN(SpecInvalidWaiver, "", 4),
        ),
        ("waiver_rule_ref_type_error", Diag(SpecSchema, "")),
        (
            "duplicate_change_id_across_files",
            Diag(SpecDuplicateId, "duplicate active Change id"),
        ),
        (
            "unknown_pack_in_manifest",
            Err(&["unknown pack `nonexistent`"]),
        ),
        (
            "external_path_dep_escaping_ael_dir",
            Err(&["ext_dep", "outside `.ael/`"]),
        ),
        (
            "external_ael_dep_escaping_ael_dir",
            Err(&["ael", "outside `.ael/`"]),
        ),
    ];

    for (name, expected) in cases {
        assert_rejection(name, &scenario(&scenarios.join(name)), &expected);
    }

    // AEL exposes no KCL stdlib modules: every bare stdlib import is rejected by import isolation.
    for module in ["file", "json", "yaml", "crypto", "datetime"] {
        let source = format!(
            "import ael\nimport {module}\n\nael.Component(\"c\") {{ title = \"Fixture\", statement = \"C.\" }}\n"
        );
        assert_rejection(
            module,
            &workspace(&[(".ael/system.k", &source)]),
            &Diag(SpecImportIsolation, ""),
        );
    }
}

/// Asserts that the workspace `repo` loads with the outcome `expected`; `name` labels failures.
fn assert_rejection(name: &str, repo: &TestRepo, expected: &ExpectedRejection) {
    use ExpectedRejection::{Diag, DiagN, Err};
    match *expected {
        Diag(rule, msg_substr) | DiagN(rule, msg_substr, _) => {
            let count = match *expected {
                DiagN(_, _, n) => n,
                _ => 1,
            };
            let ws = load_workspace(repo.root())
                .unwrap_or_else(|e| panic!("case `{name}` expected diagnostic, got Err: {e:#}"));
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
            let err =
                load_workspace(repo.root()).expect_err(&format!("case `{name}` must return Err"));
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

#[test]
fn symlinked_kcl_file_inside_ael_dir_is_rejected() {
    use std::os::unix::fs::symlink;

    let outside = TestRepo::non_git();
    outside.write(
        "outside.k",
        "import ael\nael.Component(\"escaped\") { title = \"Fixture\", statement = \"Outside.\" }\n",
    );

    let repo = workspace(&[]);
    symlink(outside.path("outside.k"), repo.path(".ael/linked.k")).unwrap();

    let err = load_workspace(repo.root()).unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("symlink"),
        "expected symlink rejection for `.ael/linked.k`, got: {msg}"
    );
}

#[test]
fn planted_files_in_gen_dir_are_pruned_and_never_compiled() {
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/planted_files_in_gen_dir_are_pruned_and_never_compiled"
    ));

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
        ("empty_entity_title", "title must be non-empty"),
        (
            "cache_missing_invalidation",
            "Cache state must declare an invalidation policy",
        ),
        (
            "impl_bind_code_on_unanchorable_target",
            "impl.Bind.code is only valid on architecture or behavior targets",
        ),
        (
            "effect_spec_overlap",
            "EffectSpec cannot both declare and forbid the same effect",
        ),
        (
            "tradeoff_missing_rationale",
            "Tradeoff rationale must be non-empty",
        ),
        ("waiver_empty_scope", "Waiver scope must be non-empty"),
        ("change_empty_slug", "Change slug must be non-empty"),
        ("empty_entity_statement", "statement must be non-empty"),
        ("empty_component_scoped_slug", "Entity id must be non-empty"),
        (
            "tradeoff_duplicate_side_item",
            "Tradeoff sides must reference distinct items",
        ),
        ("bound_non_finite_limit", "Bound limit must be finite"),
        (
            "use_empty_context",
            "Use must declare at least one of purpose, via, or parts",
        ),
        (
            "use_blank_purpose",
            "Use purpose must be non-empty when set",
        ),
        (
            "forbid_empty_context",
            "Forbid must declare at least one of per or reason",
        ),
        (
            "forbid_blank_reason",
            "Forbid reason must be non-empty when set",
        ),
        (
            "step_empty_context",
            "Step must declare at least one of action or on_error",
        ),
        (
            "step_blank_action",
            "Step action must be non-empty when set",
        ),
    ];

    let scenarios =
        fixture_path!("compiler_pipeline/ontology_kcl_checks_reject_invalid_declarations");
    for (name, expected_msg) in cases {
        let repo = scenario(&scenarios.join(name));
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
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/kcl_schema_error_isolates_directory_preserves_spans_and_suppresses_cascade"
    ));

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
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/three_pass_compiler_isolates_changes_ext_dir_and_manifest_ignores"
    ));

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
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/change_rejects_the_old_base_rev_field"
    ));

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
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/ext_and_stdlib_imports_are_permitted"
    ));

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
    repo.copy_dir(fixture_path!(
        "compiler_pipeline/load_ignore_patterns_works_without_ael_dir_and_without_touching_gen"
    ));
    let ignores = load_ignore_patterns(&repo.path(".ael")).unwrap();
    assert_eq!(ignores, vec!["ignored/**"]);
    assert!(!repo.path(".ael/.gen").exists());
}

#[test]
fn multilevel_extension_inheritance_and_root_import_isolation() {
    // 1. Multi-level extension hierarchy (`ChildOp` -> `BaseOp` -> `ael.Operation`) in `.ael/ext/`,
    //    plus 2-arg `State` and `Config` extension subclasses inheriting `id` and `component` automatically.
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/multilevel_extension_inheritance_and_root_import_isolation/inheritance"
    ));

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

    let mode = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Config, "svc::mode"))
        .expect("config.svc::mode");
    assert_eq!(mode.subtype.as_deref(), Some("domain_config"));
    assert_eq!(mode.extra.get("hot_reload"), Some(&serde_json::json!(true)));

    // 2. Root live file importing a subsystem directory directly is rejected.
    let bad = scenario(&fixture_path!(
        "compiler_pipeline/multilevel_extension_inheritance_and_root_import_isolation/root_import_isolation"
    ));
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
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/ref_constructors_and_impl_bind_slots"
    ));

    let ws = load_workspace(repo.root()).expect("load workspace with ael.ref and impl.Bind slots");
    assert!(
        !ws.graph.has_errors(),
        "unexpected errors: {:?}",
        ws.graph.diagnostics
    );

    let state_key = EntityKey::new(EntityKind::State, "auth::tokens");
    let cfg_key = EntityKey::new(EntityKind::Config, "auth::ttl");
    let op_key = EntityKey::new(EntityKind::Operation, "auth::issue");
    let inv_key = EntityKey::new(EntityKind::Invariant, "inv_1");
    let pkg_key = EntityKey::new(EntityKind::Component, "tanstack");
    assert!(ws.graph.entities.contains_key(&state_key));
    assert!(ws.graph.entities.contains_key(&cfg_key));
    assert!(ws.graph.entities.contains_key(&op_key));

    let f_issue = FileRef::new("src/auth/issue.rs");
    let f_mod = FileRef::new("src/auth/mod.rs");
    assert_eq!(ws.graph.file_refs(&op_key), vec![&f_issue, &f_mod]);
    let s_issue = SymbolRef::new("issue_token");
    let s_jwt = SymbolRef::in_file("sign_jwt", "src/auth/issue.rs");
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
            anchor(VerifierKind::Symbol, "tests/auth.rs#test_ttl"),
            anchor(VerifierKind::Label, "jwt-alg"),
            anchor(VerifierKind::Label, "token-expiry"),
            anchor(VerifierKind::File, "fuzz/corpus/jwt.bin"),
        ]
    );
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
    repo.copy_dir(fixture_path!(
        "compiler_pipeline/multi_bind_security_pack_effects_and_init_workspace_e2e"
    ));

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
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/pack_materialization_never_writes_outside_gen_packs"
    ));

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
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/main_k_and_target_dir_are_compiled_and_slug_kwarg_component_ref_discovered"
    ));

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
        "Pass-1 discovery must extract source location for `ref.component(slug = ...)`"
    );
    assert!(
        ws.graph
            .entities
            .contains_key(&EntityKey::new(EntityKind::Component, "target_mod")),
        "`.ael/target/mod.k` must not be silently skipped"
    );
}

#[test]
fn component_use_compiles_with_bare_refs_and_enforces_dependency_checks() {
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/component_use_compiles_with_bare_refs_and_enforces_dependency_checks/valid"
    ));

    let ws = load_workspace(repo.root()).expect("compile workspace with ael.Use");
    assert!(!ws.graph.has_errors(), "{:#?}", ws.graph.diagnostics);

    let repl = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Component, "replication"))
        .and_then(ael_model::Entity::as_component)
        .expect("replication component");
    assert_eq!(repl.uses.len(), 2);
    assert!(repl.uses[0].is_bare());
    assert_eq!(repl.uses[0].target.key().id.as_str(), "keyspace");
    assert_eq!(repl.uses[1].target.key().id.as_str(), "rdb");
    assert_eq!(
        repl.uses[1].purpose.as_deref(),
        Some("Streams full RDB snapshots on PSYNC2 fallback.")
    );
    assert_eq!(repl.uses[1].via.len(), 1);
    assert_eq!(repl.uses[1].parts.len(), 1);

    // Cross-entity `Use` violations emit `spec/invalid-dependency`:
    // duplicate target, `via` interface not implemented by target, and `parts` not owned by target.
    let bad = scenario(&fixture_path!(
        "compiler_pipeline/component_use_compiles_with_bare_refs_and_enforces_dependency_checks/invalid"
    ));

    let ws_bad = load_workspace(bad.root()).expect("compile workspace with invalid Use");
    let invalid_dep_diags: Vec<_> = ws_bad
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecInvalidDependency && d.severity == Severity::Error)
        .collect();
    assert_eq!(
        invalid_dep_diags.len(),
        3,
        "expected 3 spec/invalid-dependency diagnostics (dup target, via, parts), got: {:#?}",
        ws_bad.graph.diagnostics
    );
}

#[test]
fn component_forbid_and_simplified_flow_steps_compile_and_enforce_checks() {
    let repo = scenario(&fixture_path!(
        "compiler_pipeline/component_forbid_and_simplified_flow_steps_compile_and_enforce_checks/valid"
    ));

    let ws =
        load_workspace(repo.root()).expect("compile workspace with ael.Forbid and bare Flow.steps");
    assert!(!ws.graph.has_errors(), "{:#?}", ws.graph.diagnostics);

    let core = ws
        .graph
        .entities
        .get(&EntityKey::new(EntityKind::Component, "core"))
        .and_then(ael_model::Entity::as_component)
        .expect("core component");
    assert_eq!(core.forbids.len(), 1);
    assert_eq!(core.forbids[0].per.len(), 1);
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
    let bad = scenario(&fixture_path!(
        "compiler_pipeline/component_forbid_and_simplified_flow_steps_compile_and_enforce_checks/invalid"
    ));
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
    for (target, reason) in [
        ("requirement", "   "),
        ("component", "Untested"),
        ("measure", "Missing benchmark"),
    ] {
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
    let manifest = fixture_path!("compiler_pipeline/shared/pass_one_manifest");
    let scenarios = fixture_path!("compiler_pipeline/pass_one_errors_preserve_manifest_settings");
    for (case, rule) in [
        ("import_isolation", Rule::SpecImportIsolation),
        ("duplicate_entity_id", Rule::SpecDuplicateId),
    ] {
        let repo = scenario(&manifest);
        repo.copy_dir(scenarios.join(case));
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
