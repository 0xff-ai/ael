use std::collections::BTreeSet;
use std::fs;

use ael_ast::SymbolIndex;
use ael_engine::{
    AnchorResolution, BoundWorkspace, BreakingChange, CheckOptions, CodeDriftComparer, DiffReport,
    DiffTarget, DriftBase, Engine, EngineConfig, EntityChange, GitRepo, GitRev, ImportPrecedence,
    LOCK_REL_PATH, SpecDir, effective_ignore_filter,
};
use ael_model::{
    EntityKey, EntityKind, FileRef, Graph, ImplBinding, LabelRef, Rule, Severity, SymbolRef,
    VerifierRef,
};
use ael_testkit::TestRepo;
use serde_json::json;

use crate::{
    accepted_opts, accepted_strict_opts, assert_diag, assert_no_rule, bind_owns, bind_symbols,
    empty_bind, entity, frozen_head_opts, graph, strict_opts,
};

#[test]
fn default_ignores_coverage_symbols_and_granularity() {
    let ignores = effective_ignore_filter(&["src/core/gen.rs".to_string()]);
    assert!(ignores.patterns().iter().any(|p| p == "tests/**"));
    assert!(ignores.patterns().iter().any(|p| p == "src/core/gen.rs"));

    let mut index = SymbolIndex::default();
    for name in ["a", "b", "c", "d"] {
        index.insert(
            &format!("src/{name}.rs"),
            &format!("pub const LIMIT_{name}: usize = 1;\npub fn {name}() {{}}\n"),
        );
    }

    // Constants must NOT inflate coverage symbol counts (uses `is_coverage_symbol()`).
    let g_one = graph(
        vec![entity(
            json!({"kind": "component", "id": "core", "statement": "Core component."}),
        )],
        vec![bind_owns("core", &["src/a.rs", "src/b.rs"])],
    );
    let cov = BoundWorkspace::in_memory(&g_one, &index).coverage();
    assert_eq!(cov.total_public_symbols, 4);
    assert_eq!(cov.modeled_public_symbols, 2);
}

#[test]
fn workspace_drift_rules_and_signature_severity_by_tier() {
    let mut repo = TestRepo::new();
    repo.write(
        "src/sealed/core.rs",
        "use crate::forbidden::secret::hidden;\npub fn sealed_op(x: i32) -> i32 { hidden() + x }\n",
    )
    .write("src/forbidden/secret.rs", "pub fn hidden() -> i32 { 42 }\n")
    .write("src/unowned/orphan.rs", "pub fn orphan() {}\n");
    repo.commit("initial commit");

    // Mutate signature of anchored function in working tree.
    repo.write(
        "src/sealed/core.rs",
        "use crate::forbidden::secret::hidden;\npub fn sealed_op(x: i64) -> i64 { (hidden() as i64) + x }\n",
    );

    let graph = graph(
        vec![
            entity(json!({
                "kind": "component",
                "id": "sealed_cmp",
                "statement": "Sealed component.",
                "forbids": [{"kind": "component", "id": "forbidden_cmp"}]
            })),
            entity(
                json!({"kind": "component", "id": "forbidden_cmp", "statement": "Forbidden component."}),
            ),
            entity(json!({
                "kind": "operation",
                "id": "sealed_cmp::sealed_op",
                "component": {"kind": "component", "id": "sealed_cmp"},
                "statement": "Sealed operation."
            })),
            entity(json!({
                "kind": "invariant",
                "id": "check_inv",
                "statement": "Must be tested and proved."
            })),
        ],
        vec![
            bind_owns("sealed_cmp", &["src/sealed/**"]),
            bind_owns("forbidden_cmp", &["src/forbidden/**"]),
            bind_symbols(
                EntityKind::Operation,
                "sealed_cmp::sealed_op",
                &[
                    "src/sealed/core.rs#sealed_op",
                    "src/sealed/core.rs#missing_sym",
                ],
            ),
            ImplBinding {
                verified_by: vec![
                    VerifierRef::Symbol(SymbolRef::new("nonexistent_test")),
                    VerifierRef::File(FileRef::new("proofs/missing.tla")),
                ],
                ..empty_bind(EntityKind::Invariant, "check_inv")
            },
        ],
    );

    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    let head = GitRev::head();
    let diags = BoundWorkspace::new(repo.root(), &graph, &index)
        .verify_code(&DriftBase::new(&head), &ignore);

    for (rule, sev, needle) in [
        (Rule::BindUnownedFile, None, ""),
        (Rule::BindBrokenAnchor, None, ""),
        (Rule::BindMissingVerifier, None, "nonexistent_test"),
        (Rule::BindMissingVerifier, None, "proofs/missing.tla"),
        (Rule::ArchForbiddenDep, None, ""),
        (
            Rule::DriftSignatureChanged,
            Some(Severity::Error),
            "sealed_op",
        ),
    ] {
        assert_diag(&diags, rule, sev, needle, "workspace_drift");
    }

    // `.ael/` is writable while the base has none.
    repo.spec("seed.k", "# seed\n");
    assert!(
        GitRepo::new(repo.root())
            .check_readonly_spec(&GitRev::head())
            .unwrap()
            .is_empty()
    );
    repo.commit("add a spec");

    // check_readonly_spec ignores `.ael/.gen/**` and flags `.ael/tamper.k`.
    repo.spec(".gen/generated.k", "# gen\n");
    assert!(
        GitRepo::new(repo.root())
            .check_readonly_spec(&GitRev::head())
            .unwrap()
            .is_empty()
    );

    repo.spec("tamper.k", "# tamper\n");
    let frozen_diags = GitRepo::new(repo.root())
        .check_readonly_spec(&GitRev::head())
        .unwrap();
    assert_eq!(frozen_diags.len(), 1);
    assert_eq!(frozen_diags[0].rule, Rule::ModelReadonlySpec);
}

#[test]
fn diff_handles_aliases_layer3_extra_fields_granularity_and_git_revisions() {
    let g_before = Graph::build(
        vec![entity(json!({
            "kind": "component",
            "id": "old_engine",
            "statement": "Old engine.",
            "custom_tier": "bronze"
        }))],
        Vec::new(),
    );
    let g_after = Graph::build(
        vec![
            entity(json!({
                "kind": "component",
                "id": "new_engine",
                "aliases": ["old_engine"],
                "statement": "Old engine.",
                "custom_tier": "gold"
            })),
            entity(json!({
                "kind": "component",
                "id": "extra_comp",
                "statement": "Pure structural addition."
            })),
        ],
        Vec::new(),
    );

    let report = DiffReport::from_graphs(
        GitRev::parse("base").unwrap(),
        DiffTarget::Revision(GitRev::parse("head").unwrap()),
        &g_before,
        &g_after,
        Vec::new(),
    );
    assert_eq!(report.base.as_str(), "base");
    assert_eq!(
        report.head,
        DiffTarget::Revision(GitRev::parse("head").unwrap())
    );

    // Alias-matched rename captures extension `extra` field change (`custom_tier`).
    let (key, from_key, fields) = report
        .diff
        .changes
        .iter()
        .find_map(|c| match c {
            EntityChange::RenamedEntity {
                key,
                from_key,
                fields,
                ..
            } => Some((key, from_key, fields)),
            _ => None,
        })
        .expect("expected alias-matched RenamedEntity change");
    assert_eq!(key.id.as_str(), "new_engine");
    assert_eq!(from_key.id.as_str(), "old_engine");
    assert!(
        fields
            .iter()
            .any(|fc| fc.field == "custom_tier" && fc.after == Some(json!("gold"))),
        "extension extra field must diff cleanly: {fields:?}"
    );
    assert!(
        report
            .render_markdown()
            .contains("Review note (granularity)")
    );

    // End-to-end `Engine::diff` against a real Git repo.
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            "import ael\nimport ael.impl\nimport ael.ref\n\nael.Component(\"alpha\") {\n    title = \"Fixture\", statement = \"Alpha.\"\n}\nimpl.Bind(ref.component(\"alpha\")) {\n    owns = [impl.glob(\"src/lib.rs\")]\n    code = [impl.symbol(\"run\")]\n}\n",
        )
        .write(
            "src/lib.rs",
            "pub fn run() -> i32 { internal_helper(1) }\nfn internal_helper(a: i32) -> i32 { a }\n",
        );
    repo.commit("v1");

    repo.spec(
        "system.k",
        "import ael\nimport ael.impl\nimport ael.ref\n\nael.Component(\"alpha\") {\n    title = \"Fixture\", statement = \"Alpha v2.\"\n    visibility = \"internal\"\n}\nimpl.Bind(ref.component(\"alpha\")) {\n    owns = [impl.glob(\"src/lib.rs\")]\n    code = [impl.symbol(\"run\")]\n}\n",
    )
    .write(
        "src/lib.rs",
        "pub fn run(x: i32) -> i32 { internal_helper(x as i64) as i32 }\nfn internal_helper(a: i64) -> i64 { a }\n",
    );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let git_diff = engine.diff(&GitRev::head(), &DiffTarget::Worktree).unwrap();
    assert!(git_diff.has_breaking_changes());
    assert!(git_diff.diff.breaking_changes.iter().any(|b| matches!(
        b,
        BreakingChange::FieldChanged { key, field }
            if *key == EntityKey::new(EntityKind::Component, "alpha") && field == "visibility"
    )));
    assert_diag(
        &git_diff.drift_findings,
        Rule::DriftSignatureChanged,
        None,
        "run",
        "concretely anchored `run`",
    );
    assert!(
        !git_diff
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged && d.message.contains("internal_helper")),
        "unanchored private helper must not fire DriftSignatureChanged: {:?}",
        git_diff.drift_findings
    );
}

#[test]
fn symbol_bindings_language_agnostic_import_specificity() {
    let repo = TestRepo::non_git();
    repo.write("src/inner/leaf.rs", "pub fn leaf_fn() {}\n")
        .write(
            "src/caller.rs",
            "use crate::inner::leaf::leaf_fn;\npub fn call() { leaf_fn(); }\n",
        );

    let index = SymbolIndex::build(repo.root(), &[]);
    let graph = graph(
        vec![
            entity(json!({"kind": "component", "id": "outer", "statement": "Outer component."})),
            entity(json!({"kind": "component", "id": "inner", "statement": "Inner component."})),
        ],
        vec![
            bind_owns("outer", &["src/**"]),
            bind_owns("inner", &["src/inner/**"]),
        ],
    );
    let bindings = BoundWorkspace::in_memory(&graph, &index);
    let import_span = index
        .file("src/caller.rs")
        .iter()
        .find(|s| s.is_import())
        .expect("import span");
    let resolved = bindings.import_components(import_span);

    assert_eq!(
        resolved.get(&EntityKey::new(EntityKind::Component, "inner")),
        Some(&ImportPrecedence::Primary)
    );
    assert_eq!(
        resolved.get(&EntityKey::new(EntityKind::Component, "outer")),
        Some(&ImportPrecedence::Secondary)
    );
}

#[test]
fn check_drift_enforces_inherited_forbids_and_target_subtrees() {
    let mut repo = TestRepo::new();
    repo.write("src/secret/sub/vault.rs", "pub fn vault() {}\n")
        .write("src/child/worker.rs", "pub fn work() {}\n");
    repo.commit("init");

    // Child component imports a subcomponent of a component forbidden by its parent.
    repo.write(
        "src/child/worker.rs",
        "use crate::secret::sub::vault::vault;\npub fn work() { vault(); }\n",
    );

    let graph = graph(
        vec![
            entity(json!({
                "kind": "component",
                "id": "parent_zone",
                "statement": "Parent zone.",
                "forbids": [{"kind": "component", "id": "secret_root"}]
            })),
            entity(json!({
                "kind": "component",
                "id": "child_worker",
                "statement": "Child worker.",
                "parent": {"kind": "component", "id": "parent_zone"}
            })),
            entity(json!({"kind": "component", "id": "secret_root", "statement": "Secret root."})),
            entity(json!({
                "kind": "component",
                "id": "secret_leaf",
                "statement": "Secret leaf.",
                "parent": {"kind": "component", "id": "secret_root"}
            })),
        ],
        vec![
            bind_owns("child_worker", &["src/child/**"]),
            bind_owns("secret_leaf", &["src/secret/sub/**"]),
        ],
    );

    let drift = CodeDriftComparer::check_drift(
        repo.root(),
        &graph,
        &[],
        &GitRev::head(),
        &DiffTarget::Worktree,
    )
    .unwrap();
    assert_diag(
        &drift,
        Rule::ArchForbiddenDep,
        Some(Severity::Error),
        "",
        "inherited parent forbids + target subtree",
    );
}

#[test]
fn resolve_scoped_anchor_disambiguates_c_prototypes_from_definitions() {
    let mut index = SymbolIndex::default();
    index.insert(
        "src/server.h",
        "typedef struct client client;\nextern int global_counter;\nvoid processCommand(void);\n",
    );
    index.insert(
        "src/server.c",
        "struct client { int fd; };\nint global_counter = 0;\nstatic void local_step(void);\nstatic void local_step(void) {}\nvoid processCommand(void) {}\n",
    );
    index.insert("src/other.c", "void dupFn(void) {}\n");
    index.insert("src/second.c", "void dupFn(void) {}\n");

    let owned: BTreeSet<String> = [
        "src/server.h",
        "src/server.c",
        "src/other.c",
        "src/second.c",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();

    for sym in [
        "processCommand",
        "client",
        "global_counter",
        "src/server.c#local_step",
    ] {
        let (res, _) = AnchorResolution::resolve_scoped(&index, &owned, sym);
        assert!(
            matches!(res, AnchorResolution::Unique(s) if s.file == "src/server.c" && s.is_definition()),
            "expected unique definition in src/server.c for {sym}, got {res:?}"
        );
    }

    let (res, _) = AnchorResolution::resolve_scoped(&index, &owned, "dupFn");
    assert!(matches!(res, AnchorResolution::Ambiguous));
}

#[test]
fn impl_bind_files_verifies_existing_repo_files_and_flags_missing_or_escaping() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("repo", &[])
        .write("proto/api.proto", "syntax = \"proto3\";\nservice Api {}\n")
        .write("src/lib.rs", "pub fn serve() {}\n");

    #[cfg(unix)]
    let _outside = {
        use std::os::unix::fs::symlink;
        let outside = TestRepo::non_git();
        outside.write("secret.proto", "syntax = \"proto3\";\n");
        symlink(
            outside.path("secret.proto"),
            repo.path("proto/escape.proto"),
        )
        .unwrap();
        outside
    };

    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    let iface_key = EntityKey::new(EntityKind::Interface, "grpc_api");

    let mut cases: Vec<(&str, &str, Option<&str>)> = vec![
        ("existing_file", "proto/api.proto", None),
        (
            "missing_file",
            "proto/missing.proto",
            Some("proto/missing.proto"),
        ),
        (
            "path_traversal",
            "../outside.proto",
            Some("../outside.proto"),
        ),
    ];
    #[cfg(unix)]
    cases.push((
        "symlink_escape",
        "proto/escape.proto",
        Some("proto/escape.proto"),
    ));

    for (name, file_ref, expect_broken) in cases {
        repo.spec(
            "system.k",
            &format!(
                r#"import ael
import ael.impl
import ael.ref

ael.Component("api") {{ title = "Fixture", statement = "API service." }}
ael.Interface("grpc_api") {{ mechanism = "wire", title = "Fixture", statement = "gRPC wire contract." }}
impl.Bind(ref.component("api")) {{ owns = [impl.glob("src/**")] }}
impl.Bind(ref.interface("grpc_api")) {{ code = [impl.file("{file_ref}")] }}
"#
            ),
        );
        let ws = ael_kcl::load_workspace(repo.root()).unwrap();
        let diags = BoundWorkspace::new(repo.root(), &ws.graph, &index).verify_anchors();
        match expect_broken {
            None => assert!(diags.is_empty(), "{name}: expected clean, got {diags:?}"),
            Some(needle) => assert!(
                diags.iter().any(|d| d.rule == Rule::BindBrokenAnchor
                    && d.entity == Some(iface_key.clone())
                    && d.message.contains(needle)),
                "{name}: expected BindBrokenAnchor mentioning {needle:?}, got {diags:?}"
            ),
        }
    }
}

#[test]
fn grounding_lock_end_to_end_drift_and_readonly_lockfile() {
    let write_src = |repo: &TestRepo, body_expr: &str, sig: &str, guard_stmt: &str| {
        repo.write(
            "src/lib.rs",
            &format!(
                r#"pub fn {sig} {{
{body_expr}
}}

pub fn enforce_invariant(flag: bool) -> i32 {{
    // @ael-label safety_barrier
    if flag {{
        {guard_stmt}
    }} else {{
        0
    }}
}}
"#
            ),
        );
    };
    let reset_baseline = |repo: &TestRepo| {
        write_src(repo, "    x + 1", "process(x: i32) -> i32", "1");
        repo.write("config/settings.toml", "mode = \"strict\"\n");
    };

    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core component."
}

ael.Invariant("positive_output") {
    category = "safety"
    title = "Fixture", statement = "Guard check must protect critical update."
    scope = [ref.component("core")]
}

ael.Operation(ref.component("core"), "process") {
    title = "Fixture", statement = "Process input value."
    preserves = [ref.invariant("positive_output")]
}

impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**")]
}

impl.Bind(ref.component("core").operation("process")) {
    code = [
        impl.file("config/settings.toml")
        impl.symbol("process", file = "src/lib.rs")
    ]
}

impl.Bind(ref.invariant("positive_output")) {
    verified_by = [impl.label("safety_barrier")]
}
"#,
    );
    reset_baseline(&repo);
    repo.commit("initial corpus");

    let mut locker = Engine::new(EngineConfig::new(repo.root())).unwrap();

    // 1. Lock, verify LockReport counts + on-disk lockfile, and commit it.
    let report = locker.lock().unwrap();
    assert_eq!(report.path, LOCK_REL_PATH);
    assert_eq!(report.entities, 2);
    assert_eq!(report.signatures, 1);
    assert_eq!(report.verifiers, 0);
    assert_eq!(report.labels, 1);
    assert!(repo.path(LOCK_REL_PATH).is_file());
    assert!(SpecDir::new(repo.root()).read_lock().unwrap().is_some());
    repo.commit("commit ael lock");

    let clean = locker.check(&strict_opts()).unwrap();
    assert!(clean.passed(), "expected clean check, got: {clean:?}");

    // 2. Named mutation table against the committed lockfile (each case commits its change
    //    so post-commit drift is verified via `.ael/ael.lock`, not merely worktree diff).
    struct LockCase {
        name: &'static str,
        mutate: fn(&TestRepo),
        expect_strict_pass: bool,
        want: &'static [(Rule, Severity, &'static str)],
    }

    let cases: &[LockCase] = &[
        LockCase {
            name: "whitespace_and_comment_only",
            mutate: |r| {
                r.write(
                    "src/lib.rs",
                    "pub fn process(x: i32) -> i32 {\n    // comment only\n\n    x   +   1\n}\n\npub fn enforce_invariant(flag: bool) -> i32 {\n    // @ael-label safety_barrier\n    if flag {\n        1\n    } else {\n        0\n    }\n}\n",
                );
            },
            expect_strict_pass: true,
            want: &[],
        },
        LockCase {
            name: "body_token_change",
            mutate: |r| {
                r.write(
                    "src/lib.rs",
                    "pub fn process(x: i32) -> i32 {\n    x + 2\n}\n\npub fn enforce_invariant(flag: bool) -> i32 {\n    // @ael-label safety_barrier\n    if flag {\n        1\n    } else {\n        0\n    }\n}\n",
                );
            },
            // The lock holds signatures, not code bodies.
            expect_strict_pass: true,
            want: &[],
        },
        LockCase {
            name: "bound_file_edit",
            mutate: |r| {
                r.write("config/settings.toml", "mode = \"relaxed\"\n");
            },
            // `code` files are not locked.
            expect_strict_pass: true,
            want: &[],
        },
        LockCase {
            name: "signature_change",
            mutate: |r| {
                r.write(
                    "src/lib.rs",
                    "pub fn process(x: i64) -> i64 {\n    x + 2\n}\n\npub fn enforce_invariant(flag: bool) -> i32 {\n    // @ael-label safety_barrier\n    if flag {\n        1\n    } else {\n        0\n    }\n}\n",
                );
            },
            expect_strict_pass: false,
            want: &[(Rule::DriftSignatureChanged, Severity::Error, "process")],
        },
        LockCase {
            name: "labeled_scope_change",
            mutate: |r| {
                r.write(
                    "src/lib.rs",
                    "pub fn process(x: i32) -> i32 {\n    x + 1\n}\n\npub fn enforce_invariant(flag: bool) -> i32 {\n    // @ael-label safety_barrier\n    if flag {\n        42\n    } else {\n        0\n    }\n}\n",
                );
            },
            expect_strict_pass: false,
            want: &[(Rule::DriftLabelModified, Severity::Error, "safety_barrier")],
        },
        LockCase {
            name: "label_detached_from_protected_scope",
            mutate: |r| {
                r.write(
                    "src/lib.rs",
                    "pub fn process(x: i32) -> i32 {\n    x + 1\n}\n\npub fn enforce_invariant(flag: bool) -> i32 {\n    let _ = flag;\n    0\n}\n// @ael-label safety_barrier\n",
                );
            },
            expect_strict_pass: false,
            want: &[(Rule::DriftLabelModified, Severity::Error, "safety_barrier")],
        },
    ];

    for case in cases {
        reset_baseline(&repo);
        (case.mutate)(&repo);
        repo.commit(case.name);

        let strict_res = locker.check(&strict_opts()).unwrap();
        assert_eq!(
            strict_res.passed(),
            case.expect_strict_pass,
            "{}: strict pass mismatch: {:?}",
            case.name,
            strict_res.diagnostics()
        );
        for &(rule, sev, needle) in case.want {
            assert_diag(strict_res.diagnostics(), rule, Some(sev), needle, case.name);
        }
    }

    // 3. Refresh via engine.lock() -> an accepted strict check passes, while a plain check
    //    blocks an uncommitted or tampered `.ael/ael.lock` via ModelReadonlySpec.
    write_src(&repo, "    x + 2", "process(x: i64) -> i64", "42");
    repo.commit("drifted state before relock");
    assert_eq!(locker.lock().unwrap().entities, 2);
    let accepted = locker.check(&accepted_strict_opts()).unwrap();
    assert!(accepted.passed(), "{}", accepted.render_text());

    let uncommitted_lock = locker.check(&CheckOptions::default()).unwrap();
    assert!(!uncommitted_lock.passed());
    assert_diag(
        uncommitted_lock.diagnostics(),
        Rule::ModelReadonlySpec,
        None,
        "",
        "uncommitted lockfile",
    );

    repo.commit("commit refreshed lockfile");
    assert!(locker.check(&CheckOptions::default()).unwrap().passed());

    repo.write(LOCK_REL_PATH, "{\"entities\":{}}\n");
    let tampered_lock = locker.check(&CheckOptions::default()).unwrap();
    assert!(!tampered_lock.passed());
    assert_diag(
        tampered_lock.diagnostics(),
        Rule::ModelReadonlySpec,
        None,
        "",
        "tampered lockfile",
    );
}

#[test]
fn ambiguous_checks_symbol_fails_with_shortest_unique_suffix_suggestions() {
    let repo = TestRepo::non_git();
    repo.write("src/lib.rs", "pub fn run() {}\n")
        .write("tests/alpha.rs", "#[test]\nfn test_dup() {}\n")
        .write("tests/beta.rs", "#[test]\nfn test_dup() {}\n");

    let graph = graph(
        vec![
            entity(json!({"kind": "component", "id": "core", "statement": "Core component."})),
            entity(json!({
                "kind": "invariant",
                "id": "inv_dup",
                "statement": "Verified by test_dup.",
                "scope": [{"kind": "component", "id": "core"}]
            })),
        ],
        vec![
            bind_owns("core", &["src/**"]),
            ImplBinding {
                verified_by: vec![VerifierRef::Symbol(SymbolRef::new("test_dup"))],
                ..empty_bind(EntityKind::Invariant, "inv_dup")
            },
        ],
    );

    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    let diags = BoundWorkspace::new(repo.root(), &graph, &index).verify_anchors();
    let diag = diags
        .iter()
        .find(|d| d.rule == Rule::BindMissingVerifier)
        .expect("expected BindMissingVerifier for an ambiguous verifier symbol");
    assert!(diag.message.contains("ambiguous"), "got: {}", diag.message);
    assert!(
        diag.message.contains("alpha::test_dup") && diag.message.contains("beta::test_dup"),
        "expected shortest unique suffix suggestions, got: {}",
        diag.message
    );
}

#[test]
fn modifying_bound_checks_symbol_or_file_triggers_drift_check_modified() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core component." }
ael.Invariant("inv_checked") {
    category = "safety"
    title = "Fixture", statement = "Verified by unit test and formal proof."
    scope = [ref.component("core")]
}
ael.Operation(ref.component("core"), "op") {
    title = "Fixture", statement = "Core op."
    preserves = [ref.invariant("inv_checked")]
}
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.invariant("inv_checked")) {
    verified_by = [
        impl.symbol("tests::spec::test_invariant")
        impl.file("proofs/inv.tla")
    ]
}
"#,
        )
        .write("src/lib.rs", "pub fn op() {}\n")
        .write(
            "tests/spec.rs",
            "#[test]\nfn test_invariant() {\n    assert_eq!(1, 1);\n}\n",
        )
        .write(
            "proofs/inv.tla",
            "---- MODULE inv ----\nInv == TRUE\n====\n",
        );
    repo.commit("initial");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert_eq!(engine.lock().unwrap().verifiers, 2);
    repo.commit("lock verifiers");

    struct CheckMutation {
        name: &'static str,
        mutate: fn(&TestRepo),
        want_needles: &'static [&'static str],
    }
    let cases = [
        CheckMutation {
            name: "whitespace_and_comment_only",
            mutate: |r| {
                r.write(
                    "tests/spec.rs",
                    "#[test]\nfn test_invariant() {\n    // harmless comment\n    assert_eq!(1,   1);\n}\n",
                );
            },
            want_needles: &[],
        },
        CheckMutation {
            name: "modified_test_body_and_proof_file",
            mutate: |r| {
                r.write(
                    "tests/spec.rs",
                    "#[test]\nfn test_invariant() {\n    assert_eq!(2, 2);\n}\n",
                )
                .write(
                    "proofs/inv.tla",
                    "---- MODULE inv ----\nInv == FALSE\n====\n",
                );
            },
            want_needles: &["test_invariant", "proofs/inv.tla"],
        },
    ];

    for case in cases {
        (case.mutate)(&repo);
        if case.want_needles.is_empty() {
            let res = engine.check(&strict_opts()).unwrap();
            assert!(res.passed(), "{}: {:?}", case.name, res.diagnostics());
            continue;
        }
        // `--yes` accepts `.ael/` changes only; check drift stays an error.
        for (mode, report, want_sev, want_pass) in [
            (
                "default",
                engine.check(&CheckOptions::default()).unwrap(),
                Severity::Error,
                false,
            ),
            (
                "frozen",
                engine.check(&frozen_head_opts()).unwrap(),
                Severity::Error,
                false,
            ),
            (
                "accepted",
                engine.check(&accepted_opts()).unwrap(),
                Severity::Error,
                false,
            ),
        ] {
            assert_eq!(report.passed(), want_pass, "{}/{mode}", case.name);
            let matching: Vec<_> = report
                .diagnostics()
                .iter()
                .filter(|d| d.rule == Rule::DriftVerifierModified)
                .collect();
            assert_eq!(
                matching.len(),
                case.want_needles.len(),
                "{}/{mode}: {matching:?}",
                case.name
            );
            assert!(matching.iter().all(|d| d.severity == want_sev));
            for needle in case.want_needles {
                assert!(
                    matching.iter().any(|d| d.message.contains(needle)),
                    "{}/{mode}: missing {needle:?} in {matching:?}",
                    case.name
                );
            }
        }
    }
}

#[test]
fn lock_anchor_relocation_respelling_and_unrecorded_table() {
    let write_spec = |repo: &TestRepo, code_expr: &str| {
        repo.spec(
            "system.k",
            &format!(
                r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {{ title = "Fixture", statement = "Core component." }}
ael.Operation(ref.component("core"), "work") {{ title = "Fixture", statement = "Do work." }}
impl.Bind(ref.component("core")) {{ owns = [impl.glob("src/**")] }}
impl.Bind(ref.component("core").operation("work")) {{ code = {code_expr} }}
"#
            ),
        );
    };
    let reset = |repo: &TestRepo| {
        write_spec(repo, "[impl.symbol(\"do_work\")]");
        repo.write("src/lib.rs", "pub mod a;\npub mod b;\n")
            .write(
                "src/a.rs",
                "pub fn do_work(x: i32) -> i32 { x + 1 }\npub fn bar() {}\n",
            )
            .write("src/b.rs", "pub fn placeholder() {}\n");
    };

    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]);
    reset(&repo);
    repo.commit("initial");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    repo.commit("lock");

    // 1. Re-spelling `do_work` -> `a::do_work` (same canonical symbol) must NOT warn.
    write_spec(&repo, "[impl.symbol(\"a::do_work\")]");
    let respelled = engine.check(&accepted_strict_opts()).unwrap();
    assert!(
        respelled.passed(),
        "respelled: {:?}",
        respelled.diagnostics()
    );
    assert_eq!(respelled.warning_count(), 0);

    // 2. Adding an unrecorded anchor warns DriftNeedsLock.
    write_spec(&repo, "[impl.symbol(\"a::do_work\"), impl.symbol(\"bar\")]");
    let unrecorded = engine.check(&accepted_opts()).unwrap();
    assert_diag(
        unrecorded.diagnostics(),
        Rule::DriftNeedsLock,
        Some(Severity::Warning),
        "is not in `.ael/ael.lock`",
        "unrecorded anchor",
    );
    assert_diag(
        unrecorded.diagnostics(),
        Rule::DriftNeedsLock,
        Some(Severity::Warning),
        "bar",
        "unrecorded anchor mentions bar",
    );

    // 3. Moving `do_work` unchanged from `src/a.rs` to `src/b.rs` reports `moved from`.
    reset(&repo);
    repo.write("src/a.rs", "pub fn placeholder_a() {}\n")
        .write("src/b.rs", "pub fn do_work(x: i32) -> i32 { x + 1 }\n");
    let moved_report = engine.check(&CheckOptions::default()).unwrap();
    let moved = moved_report
        .diagnostics()
        .iter()
        .find(|d| d.rule == Rule::DriftNeedsLock && d.message.contains("moved from"))
        .unwrap_or_else(|| {
            panic!(
                "expected DriftNeedsLock mentioning 'moved from', got: {:?}",
                moved_report.diagnostics()
            )
        });
    assert_eq!(moved.severity, Severity::Warning);
    assert!(moved.message.contains("src/a.rs"));
    assert!(moved.message.contains("src/b.rs"));
}

#[cfg(unix)]
#[test]
fn read_lock_rejects_symlinked_ael_dir_and_lockfile() {
    use std::os::unix::fs::symlink;

    let outside = TestRepo::non_git();
    outside.write("ael.lock", "{\"entities\":{}}\n");

    // 1. Missing `.ael/` returns Ok(None).
    let empty_repo = TestRepo::non_git();
    assert!(
        SpecDir::new(empty_repo.root())
            .read_lock()
            .unwrap()
            .is_none()
    );

    // 2. Symlinked `.ael/` directory must be refused.
    let symlink_dir_repo = TestRepo::non_git();
    symlink(outside.root(), symlink_dir_repo.path(".ael")).unwrap();
    let dir_err = SpecDir::new(symlink_dir_repo.root())
        .read_lock()
        .unwrap_err();
    assert!(format!("{dir_err:#}").contains("symlink"), "{dir_err:#}");

    // 3. Real `.ael/` directory containing symlinked `ael.lock` must be refused.
    let symlink_file_repo = TestRepo::non_git();
    fs::create_dir_all(symlink_file_repo.path(".ael")).unwrap();
    symlink(
        outside.path("ael.lock"),
        symlink_file_repo.path(LOCK_REL_PATH),
    )
    .unwrap();
    let file_err = SpecDir::new(symlink_file_repo.root())
        .read_lock()
        .unwrap_err();
    assert!(format!("{file_err:#}").contains("symlink"), "{file_err:#}");
}

#[test]
fn workspace_drift_in_monorepo_subdirectory_uses_relative_git_paths() {
    let mut repo = TestRepo::new();
    repo.write(
        "packages/service/src/lib.rs",
        "pub fn work(x: i32) -> i32 { x }\n",
    );
    repo.commit("initial monorepo commit");

    repo.write(
        "packages/service/src/lib.rs",
        "pub fn work(x: i64) -> i64 { x }\n",
    );

    let graph = graph(
        vec![
            entity(
                json!({"kind": "component", "id": "svc", "statement": "Nested service component."}),
            ),
            entity(json!({
                "kind": "operation",
                "id": "svc::work",
                "component": {"kind": "component", "id": "svc"},
                "statement": "Work operation."
            })),
        ],
        vec![
            bind_owns("svc", &["src/**"]),
            bind_symbols(EntityKind::Operation, "svc::work", &["src/lib.rs#work"]),
        ],
    );

    let sub = repo.path("packages/service");
    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(&sub, ignore.patterns());
    let head = GitRev::head();
    let diags =
        BoundWorkspace::new(&sub, &graph, &index).verify_code(&DriftBase::new(&head), &ignore);
    assert_diag(
        &diags,
        Rule::DriftSignatureChanged,
        None,
        "work",
        "monorepo subdirectory",
    );
}

#[test]
fn label_partial_and_complete_deletion_drift_and_flow_scoping() {
    let mut repo = TestRepo::new();
    repo.write(
        "src/lib.rs",
        "pub fn guard_a(ok: bool) -> i32 {\n    // @ael-label safety_gate\n    if ok { 1 } else { 0 }\n}\n\npub fn guard_b(ok: bool) -> i32 {\n    // @ael-label safety_gate\n    if ok { 1 } else { 0 }\n}\n",
    );
    repo.commit("two safety_gate labels");

    // Scope invariant via a `Flow` stepping through `core::guard_a`.
    let graph = graph(
        vec![
            entity(json!({"kind": "component", "id": "core", "statement": "Core component."})),
            entity(json!({
                "kind": "operation",
                "id": "core::guard_a",
                "component": {"kind": "component", "id": "core"},
                "statement": "Guarded op."
            })),
            entity(json!({
                "kind": "flow",
                "id": "guarded_flow",
                "statement": "Guarded pipeline.",
                "mode": "pipeline",
                "steps": [{"kind": "operation", "id": "core::guard_a"}]
            })),
            entity(json!({
                "kind": "invariant",
                "id": "gate_inv",
                "category": "safety",
                "statement": "Every gate must stay guarded.",
                "scope": [{"kind": "flow", "id": "guarded_flow"}]
            })),
        ],
        vec![
            bind_owns("core", &["src/**"]),
            ImplBinding {
                verified_by: vec![VerifierRef::Label(LabelRef::new("safety_gate"))],
                ..empty_bind(EntityKind::Invariant, "gate_inv")
            },
        ],
    );

    // 1. Clean baseline passes anchor check cleanly (Flow-scoped label resolves).
    let ignore = effective_ignore_filter(&[]);
    let base_index = SymbolIndex::build(repo.root(), ignore.patterns());
    assert!(
        BoundWorkspace::new(repo.root(), &graph, &base_index)
            .verify_anchors()
            .is_empty()
    );

    // 2. Partial vs complete deletion table for both `verify_code` and `check_drift`.
    let cases = [
        (
            "partial_deletion",
            "pub fn guard_a(ok: bool) -> i32 {\n    // @ael-label safety_gate\n    if ok { 1 } else { 0 }\n}\n\npub fn guard_b(ok: bool) -> i32 {\n    if ok { 1 } else { 0 }\n}\n",
            (Rule::DriftLabelModified, "fewer occurrences"),
            Rule::BindMissingVerifier,
            (Rule::DriftLabelModified, "fewer occurrences"),
        ),
        (
            "complete_deletion",
            "pub fn guard_a(ok: bool) -> i32 {\n    if ok { 1 } else { 0 }\n}\n\npub fn guard_b(ok: bool) -> i32 {\n    if ok { 1 } else { 0 }\n}\n",
            (Rule::BindMissingVerifier, ""),
            Rule::DriftLabelModified,
            (Rule::DriftLabelModified, "removed"),
        ),
    ];

    let head = GitRev::head();
    for (name, src, (check_rule, check_needle), check_forbid, (diff_rule, diff_needle)) in cases {
        repo.write("src/lib.rs", src);
        let idx = SymbolIndex::build(repo.root(), ignore.patterns());
        let check_diags = BoundWorkspace::new(repo.root(), &graph, &idx)
            .verify_code(&DriftBase::new(&head), &ignore);
        assert_diag(&check_diags, check_rule, None, check_needle, name);
        assert_no_rule(&check_diags, check_forbid, name);

        let diff_diags = CodeDriftComparer::check_drift(
            repo.root(),
            &graph,
            &[],
            &GitRev::head(),
            &DiffTarget::Worktree,
        )
        .unwrap();
        assert_diag(&diff_diags, diff_rule, None, diff_needle, name);
    }
}

#[test]
fn worktree_diff_catches_untracked_forbidden_imports_and_unowned_errors() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("api") {
    title = "Fixture", statement = "HTTP layer."
    forbids   = [ref.component("storage")]
}
ael.Component("storage") { title = "Fixture", statement = "Storage layer." }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/api/**")] }
impl.Bind(ref.component("storage")) { owns = [impl.glob("src/storage/**")] }
"#,
        )
        .write("src/api/mod.rs", "pub fn handle() {}\n")
        .write("src/storage/mod.rs", "pub fn save() {}\n");
    repo.commit("baseline");

    // Add TWO untracked production files: one inside `api` with a forbidden import, one unowned.
    repo.write(
        "src/api/bypass.rs",
        "use crate::storage::save;\npub fn sneak() { save(); }\n",
    )
    .write("src/rogue.rs", "pub fn rogue() {}\n");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .diff(&GitRev::head(), &DiffTarget::Worktree)
        .expect("worktree diff");

    assert_diag(
        &report.drift_findings,
        Rule::ArchForbiddenDep,
        None,
        "src/api/bypass.rs",
        "untracked forbidden import",
    );
    assert_diag(
        &report.drift_findings,
        Rule::BindUnownedFile,
        Some(Severity::Error),
        "src/rogue.rs",
        "untracked unowned file",
    );
    assert!(report.has_breaking_changes());
}

#[test]
fn deleting_last_indexed_source_file_still_flags_broken_anchors() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Invariant("guard_check") {
    category  = "safety"
    title = "Fixture", statement = "Guard stays present."
    scope     = [ref.component("core")]
}
ael.Component("core") {
    title = "Fixture", statement = "Core."
    preserves = [ref.invariant("guard_check")]
}
impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**")]
    code = [impl.symbol("run")]
}
impl.Bind(ref.invariant("guard_check")) {
    verified_by = [impl.label("only_guard")]
}
"#,
        )
        .write(
            "src/lib.rs",
            "pub fn run(ok: bool) -> i32 {\n    // @ael-label only_guard\n    if !ok { return -1; }\n    0\n}\n",
        );
    repo.commit("baseline");

    repo.remove("src/lib.rs");

    let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = fresh.check(&CheckOptions::default()).unwrap();
    assert!(!report.passed());
    assert_diag(
        report.diagnostics(),
        Rule::BindBrokenAnchor,
        None,
        "",
        "deleted last source file",
    );
    assert_diag(
        report.diagnostics(),
        Rule::BindMissingVerifier,
        None,
        "",
        "deleted last source file",
    );
}

#[test]
fn diff_emits_drift_invariant_changed_with_source_loc_relocked_label_and_gate_banner() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("ledger_repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("ledger") {
    title = "Fixture", statement = "Ledger component."
}

ael.Invariant("wal_before_balance") {
    category  = "safety"
    title = "Fixture", statement = "WAL must flush before balance update."
    scope     = [ref.component("ledger")]
}

ael.Operation(ref.component("ledger"), "transfer") {
    title = "Fixture", statement = "Transfer funds."
    preserves = [ref.invariant("wal_before_balance")]
}

impl.Bind(ref.component("ledger")) {
    owns = [impl.glob("src/ledger/**")]
}

impl.Bind(ref.component("ledger").operation("transfer")) {
    code = [impl.symbol("Ledger::transfer_count")]
}

impl.Bind(ref.invariant("wal_before_balance")) {
    verified_by = [
        impl.symbol("test_wal_before_balance"),
        impl.label("wal_barrier"),
    ]
}
"#,
        )
        .write(
            "src/ledger/mod.rs",
            r#"pub struct Ledger;

impl Ledger {
    pub fn transfer_count(&self, n: u64) -> u64 {
        n + 1
    }

    pub fn guard_wal(&self, n: u64) -> u64 {
        // @ael-label wal_barrier
        if n == 0 {
            return 0;
        }
        n
    }
}
"#,
        )
        .write(
            "tests/ledger_tests.rs",
            "#[test]\nfn test_wal_before_balance() {\n    assert_eq!(1, 1);\n}\n",
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().expect("write baseline lock");
    let v1 = repo.commit("v1 baseline with lock");

    // 1. Edit only `transfer_count` (without touching `@ael-label wal_barrier`):
    //    emits `drift/invariant-changed` (warning-only, non-breaking).
    repo.write(
        "src/ledger/mod.rs",
        r#"pub struct Ledger;

impl Ledger {
    pub fn transfer_count(&self, n: u64) -> u64 {
        n + 2
    }

    pub fn guard_wal(&self, n: u64) -> u64 {
        // @ael-label wal_barrier
        if n == 0 {
            return 0;
        }
        n
    }
}
"#,
    );

    let warning_diff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();

    // Invariant drift uses `Rule::DriftInvariantChanged`, cites triggering file + symbol,
    // and attaches source `loc` in `src/ledger/mod.rs` (not `.ael/system.k`).
    assert_no_rule(
        &warning_diff.drift_findings,
        Rule::ArchInvariantCoverage,
        "ael diff must not misuse arch/invariant-coverage",
    );
    let inv_diag = warning_diff
        .drift_findings
        .iter()
        .find(|d| d.rule == Rule::DriftInvariantChanged)
        .unwrap_or_else(|| {
            panic!(
                "expected drift/invariant-changed, got: {:?}",
                warning_diff.drift_findings
            )
        });
    assert_eq!(inv_diag.severity, Severity::Warning);
    assert!(
        inv_diag.message.contains("src/ledger/mod.rs")
            && inv_diag.message.contains("Ledger::transfer_count")
            && inv_diag.message.contains("verified by:"),
        "unexpected invariant drift message: {}",
        inv_diag.message
    );
    let loc = inv_diag.loc.as_ref().expect("source provenance loc");
    assert!(
        loc.file.ends_with("src/ledger/mod.rs"),
        "loc must point to changed source file, not .ael/system.k: {loc:?}"
    );
    assert_eq!(loc.line, 4);

    // `render_markdown_with_gate(true)` prints explicit PASS banner when only warnings exist,
    // while `render_markdown()` omits the gate banner.
    assert!(!warning_diff.has_breaking_changes());
    assert!(!warning_diff.render_markdown().contains("**Gate:**"));
    let pass_md = warning_diff.render_markdown_with_gate(true);
    assert!(
        pass_md.contains("**Gate:** PASS (warnings do not fail --fail-on-breaking)"),
        "expected PASS gate line in gated markdown:\n{pass_md}"
    );

    // 2. Now edit the `@ael-label wal_barrier` critical section WITHOUT re-locking:
    //    `ael diff --fail-on-breaking` MUST block with `drift/label-modified` (Error).
    repo.write(
        "src/ledger/mod.rs",
        r#"pub struct Ledger;

impl Ledger {
    pub fn transfer_count(&self, n: u64) -> u64 {
        n + 2
    }

    pub fn guard_wal(&self, n: u64) -> u64 {
        // @ael-label wal_barrier
        if n == 0 {
            return 42;
        }
        n
    }
}
"#,
    );

    let unlocked_diff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert_diag(
        &unlocked_diff.drift_findings,
        Rule::DriftLabelModified,
        Some(Severity::Error),
        "wal_barrier",
        "label drift without a re-lock",
    );
    assert!(unlocked_diff.has_breaking_changes());
    let fail_md = unlocked_diff.render_markdown_with_gate(true);
    assert!(
        fail_md.contains("**Gate:** FAIL"),
        "expected FAIL gate line in gated markdown:\n{fail_md}"
    );

    // 3. Re-lock `.ael/ael.lock` via `engine.lock()`: a matching re-lock passes automation
    //    and renders in `Locked changes — review required`.
    let lock_report = engine.lock().expect("re-lock lockfile");
    let lock_txt = lock_report.render_text();
    assert!(
        lock_txt.contains("delta:     1 changed")
            && lock_txt.contains("label `wal_barrier` on `invariant.wal_before_balance` (updated)"),
        "expected the lock delta to list only the label (bodies are not locked):\n{lock_txt}"
    );

    let relocked_diff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        !relocked_diff.has_breaking_changes(),
        "a matching re-lock must pass automation: {:?}",
        relocked_diff.diff.breaking_changes
    );
    assert_eq!(relocked_diff.locked_changes.len(), 1);
    assert_eq!(
        relocked_diff.locked_changes[0].status,
        ael_engine::LockedChangeStatus::Relocked
    );
    let review_md = relocked_diff.render_markdown_with_gate(true);
    assert!(
        review_md.contains("Locked changes — review required")
            && review_md.contains("**Gate:** PASS (review required"),
        "expected review-required section in gated markdown:\n{review_md}"
    );
}

#[test]
fn base_protected_lock_handles_test_only_edits_fake_relock_stale_restore_and_removed_verifiers() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service." }
ael.Invariant("durable") {
    category = "safety"
    title = "Fixture", statement = "Committed state survives crash."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.invariant("durable")) {
    verified_by = [impl.symbol("test_durable")]
}
"#,
        )
        .write("src/lib.rs", "pub fn save() -> bool { true }\n")
        .write(
            "tests/durable_test.rs",
            "#[test]\nfn test_durable() { assert!(true); }\n",
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().expect("initial lock");
    let v1 = repo.commit("v1 locked");

    // 1. Edit ONLY the locked test file (zero production file changes): must STILL fail diff!
    repo.write(
        "tests/durable_test.rs",
        "#[test]\nfn test_durable() { /* weakened */ }\n",
    );
    let unlocked = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(unlocked.has_breaking_changes());
    assert_diag(
        &unlocked.drift_findings,
        Rule::DriftVerifierModified,
        Some(Severity::Error),
        "test_durable",
        "test-only edit without a re-lock",
    );

    // 2. Tamper `.ael/ael.lock` with a bogus hash that does NOT match live test source:
    //    must STILL fail (a matching re-lock requires lock entry == live head source).
    let raw_lock = std::fs::read_to_string(repo.path(".ael/ael.lock")).unwrap();
    let fake_lock = raw_lock.replace("\"body_hash\": \"", "\"body_hash\": \"deadbeef");
    assert_ne!(raw_lock, fake_lock);
    std::fs::write(repo.path(".ael/ael.lock"), fake_lock).unwrap();
    let fake_diff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        fake_diff.has_breaking_changes(),
        "fake lock hash that disagrees with live source must fail"
    );

    // 3. Stale-base restoration: commit the drifted test while lockfile still holds v1 hash,
    //    then restore test source back to v1 without changing `.ael/ael.lock` -> clean!
    std::fs::write(repo.path(".ael/ael.lock"), &raw_lock).unwrap();
    let stale_base = repo.commit("v2 stale base lock");
    repo.write(
        "tests/durable_test.rs",
        "#[test]\nfn test_durable() { assert!(true); }\n",
    );
    let restored = engine
        .diff(&GitRev::parse(&stale_base).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        !restored.has_breaking_changes() && restored.locked_changes.is_empty(),
        "restoring source back to base lock hash must be a clean restoration: {restored:?}"
    );

    // 4. Remove the bound check in `.ael/system.k`: non-blocking `LockedChange (RemovedOrRepointed)`.
    repo.spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service." }
ael.Invariant("durable") {
    category = "safety"
    title = "Fixture", statement = "Committed state survives crash."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
"#,
    );
    let removed_check = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        !removed_check.has_breaking_changes(),
        "removing check binding touches .ael/ (CODEOWNERS) and is advisory: {:?}",
        removed_check.diff.breaking_changes
    );
    assert_eq!(removed_check.locked_changes.len(), 1);
    assert_eq!(
        removed_check.locked_changes[0].status,
        ael_engine::LockedChangeStatus::RemovedOrRepointed
    );
    assert_eq!(
        removed_check.locked_changes[0].entity,
        EntityKey::new(EntityKind::Invariant, "durable")
    );
}

#[test]
fn non_waivable_lock_waiver_fails_check_and_diff_while_waivable_drift_waiver_applies_in_both() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "Fixture", statement = "Component A."
    forbids = [ref.component("b")]
    preserves = [ref.invariant("checked")]
}
ael.Component("b") { title = "Fixture", statement = "Component B." }
ael.Invariant("checked") {
    category = "safety"
    title = "Fixture", statement = "Checked invariant."
    scope = [ref.component("a")]
}
impl.Bind(ref.component("a")) { owns = [impl.glob("src/a.rs")] }
impl.Bind(ref.component("b")) { owns = [impl.glob("src/b.rs")] }
impl.Bind(ref.invariant("checked")) { verified_by = [impl.symbol("test_checked")] }
"#,
        )
        .write("src/a.rs", "pub fn alpha() {}\n")
        .write("src/b.rs", "pub fn beta() {}\n")
        .write("tests/check_test.rs", "#[test]\nfn test_checked() {}\n");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().expect("lock baseline");
    let v1 = repo.commit("v1");

    // 1. Waiver targeting `drift/verifier-modified` MUST be rejected in BOTH `check` and `diff`.
    repo.spec(
        "changes/bad_waiver.k",
        r#"import ael.change
import ael.ref

change.Change("bad_waiver") {
    title = "Fixture", statement = "Try to waive verifier-modified."
    rationale = "Should be rejected."
    base = "HEAD"
    waivers = [
        change.Waiver {
            rule = "drift/verifier-modified"
            scope = [ref.invariant("checked")]
            reason = "Not allowed."
        }
    ]
}
"#,
    );
    let chk = engine.check(&accepted_opts()).unwrap();
    assert!(!chk.passed());
    assert_diag(
        chk.diagnostics(),
        Rule::ModelInvalidWaiver,
        Some(Severity::Error),
        "drift/verifier-modified",
        "check rejects lock rule waiver",
    );
    let dff = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(dff.has_breaking_changes());
    assert_diag(
        &dff.drift_findings,
        Rule::ModelInvalidWaiver,
        Some(Severity::Error),
        "drift/verifier-modified",
        "diff rejects lock rule waiver",
    );

    // 2. Replace with a valid scoped waiver on `arch/forbidden-dep` plus an unused waiver on
    //    `drift/signature-changed`: both `check` and `diff` apply the waiver, suppress breaking,
    //    and report applied + unused waivers cleanly.
    repo.spec(
        "changes/bad_waiver.k",
        r#"import ael.change
import ael.ref

change.Change("mig_dep") {
    title = "Fixture", statement = "Temporary forbidden import waiver."
    rationale = "Migration in flight."
    base = "HEAD"
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("a")]
            reason = "Temporary call during split."
        }
        change.Waiver {
            rule = "drift/signature-changed"
            scope = [ref.component("b")]
            reason = "Unused placeholder."
        }
    ]
}
"#,
    );
    repo.write(
        "src/a.rs",
        "use crate::b::beta;\npub fn alpha() { beta(); }\n",
    );

    let chk_waived = engine.check(&accepted_opts()).unwrap();
    assert!(
        chk_waived.passed(),
        "waived forbidden-dep should pass check"
    );
    let chk_txt = chk_waived.render_text();
    assert!(
        chk_txt.contains("waived:")
            && chk_txt.contains("arch/forbidden-dep")
            && chk_txt.contains("unused waivers:")
            && chk_txt.contains("drift/signature-changed"),
        "expected both applied and unused waivers in check text:\n{chk_txt}"
    );

    let dff_waived = engine
        .diff(&GitRev::parse(&v1).unwrap(), &DiffTarget::Worktree)
        .unwrap();
    assert!(
        !dff_waived.has_breaking_changes(),
        "waived forbidden-dep must not fail diff --fail-on-breaking: {:?}",
        dff_waived.diff.breaking_changes
    );
    assert_eq!(dff_waived.waived_drift.len(), 1);
    assert_eq!(dff_waived.unmatched_waivers.len(), 1);
    let dff_md = dff_waived.render_markdown();
    assert!(
        dff_md.contains("Waived in this diff") && dff_md.contains("unmatched in this diff"),
        "expected waived + unmatched waiver sections in diff markdown:\n{dff_md}"
    );
}

#[test]
fn shared_symbol_body_edit_passes_signature_drift_dedups_and_lock_preflight() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run." }
impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**")]
    code = [impl.symbol("run", file = "src/lib.rs")]
}
impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("run", file = "src/lib.rs")]
}
"#,
        )
        .write("src/lib.rs", "pub fn run() -> i32 { 1 }\n");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().expect("lock baseline");
    repo.commit("v1");

    // 1. Body-only edit to `run` (bound by BOTH component.core and operation.core::run) passes
    //    strict: the lock holds signatures, not bodies.
    repo.write("src/lib.rs", "pub fn run() -> i32 { 2 }\n");
    let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let body_rep = fresh.check(&strict_opts()).unwrap();
    assert!(body_rep.passed(), "{}", body_rep.render_text());
    assert!(body_rep.diagnostics().is_empty());

    //    A signature edit deduplicates to one finding with a repo-relative `loc.file`.
    repo.write("src/lib.rs", "pub fn run() -> i64 { 2 }\n");
    let fresh_rep = fresh.check(&strict_opts()).unwrap();
    assert!(!fresh_rep.passed());
    assert_eq!(
        fresh_rep.diagnostics().len(),
        1,
        "shared symbol signature drift must deduplicate across component + operation: {:?}",
        fresh_rep.diagnostics()
    );
    assert_eq!(fresh_rep.diagnostics()[0].rule, Rule::DriftSignatureChanged);
    let loc = fresh_rep.diagnostics()[0].loc.as_ref().expect("loc");
    assert_eq!(loc.file, std::path::Path::new("src/lib.rs"));

    // 2. Corrupt prior `.ael/ael.lock` recovers cleanly via `engine.lock()` (no `--force` needed).
    std::fs::write(repo.path(".ael/ael.lock"), "{corrupt json").unwrap();
    engine
        .lock()
        .expect("lock must recover from corrupt prior lockfile when anchors are sound");

    // 3. Broken anchor blocks `engine.lock()` preflight without clobbering `.ael/ael.lock`.
    let good_lock = std::fs::read_to_string(repo.path(".ael/ael.lock")).unwrap();
    repo.write("src/lib.rs", "pub fn renamed_run() -> i32 { 2 }\n");
    assert!(
        engine.lock().is_err(),
        "lock preflight must refuse to write when bind/broken-anchor exists"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path(".ael/ael.lock")).unwrap(),
        good_lock
    );
}

#[test]
fn shared_symbol_signature_drift_reports_the_operation_and_other_binding() {
    let mut repo = TestRepo::new();
    let file = "src/core.rs";
    let symbol = "src/core.rs#run";
    repo.write(file, "pub fn run(arg: u32) -> u32 { arg }\n");
    repo.commit("baseline");

    let graph = graph(
        vec![
            entity(json!({"kind": "component", "id": "core", "statement": "Core."})),
            entity(json!({
                "kind": "operation", "id": "core::run", "statement": "Run.",
                "component": {"kind": "component", "id": "core"}
            })),
        ],
        vec![
            bind_owns("core", &["src/**"]),
            bind_symbols(EntityKind::Component, "core", &[symbol]),
            bind_symbols(EntityKind::Operation, "core::run", &["run"]),
        ],
    );
    let ignore = effective_ignore_filter(&[]);
    let before = SymbolIndex::build(repo.root(), ignore.patterns());
    let lock = BoundWorkspace::new(repo.root(), &graph, &before).compute_lock();

    repo.write(file, "pub fn run(arg: u64) -> u64 { arg }\n");
    let after = SymbolIndex::build(repo.root(), ignore.patterns());
    let bound = BoundWorkspace::new(repo.root(), &graph, &after);
    for locked in [false, true] {
        if locked {
            fs::create_dir(repo.path(".ael")).unwrap();
            SpecDir::new(repo.root()).write_lock(&lock).unwrap();
        }
        let diagnostics = bound.verify_code(&DriftBase::new(&GitRev::head()), &ignore);
        let signatures: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.rule == Rule::DriftSignatureChanged)
            .collect();
        assert_eq!(signatures.len(), 1, "locked={locked}: {diagnostics:?}");
        let signature = signatures[0];
        assert_eq!(
            signature.entity.as_ref().unwrap().kind,
            EntityKind::Operation
        );
        assert!(signature.message.contains("also bound to component.core"));
    }
}

#[test]
fn changed_files_includes_untracked_but_excludes_git_ignored_paths() {
    let mut repo = TestRepo::new();
    repo.write(".gitignore", "/src/ignored/\n")
        .write("src/modified.rs", "fn old() {}\n");
    repo.commit("baseline");
    repo.write("src/modified.rs", "fn updated() {}\n")
        .write("src/new/nested.rs", "fn added() {}\n")
        .write("src/ignored/hidden.rs", "fn hidden() {}\n");

    let paths = GitRepo::new(repo.root())
        .changed_files(&GitRev::head(), &DiffTarget::Worktree)
        .unwrap();
    assert_eq!(paths, ["src/modified.rs", "src/new/nested.rs"]);
}

#[test]
fn base_drift_reports_an_invalid_explicit_revision() {
    let mut repo = TestRepo::new();
    repo.write("src/main.rs", "pub fn run() {}\n");
    repo.commit("baseline");
    let graph = Graph::build(Vec::new(), Vec::new());
    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    let revision = GitRev::parse("missing-base").unwrap();
    let diagnostics = BoundWorkspace::new(repo.root(), &graph, &index)
        .verify_code(&DriftBase::new(&revision), &ignore);
    assert!(
        diagnostics
            .iter()
            .any(|d| { d.severity == Severity::Error && d.message.contains("missing-base") }),
        "{diagnostics:?}"
    );
}

#[test]
fn glob_ownership_resolves_prospective_ignored_and_directory_paths() {
    let index = SymbolIndex::default();
    let graph = graph(
        vec![
            entity(json!({"kind": "component", "id": "adapter", "statement": "Adapter."})),
            entity(json!({"kind": "component", "id": "middleware", "statement": "Middleware."})),
            entity(json!({
                "kind": "component", "id": "auth_middleware", "statement": "Bearer auth.",
                "parent": {"kind": "component", "id": "middleware"}
            })),
            entity(json!({"kind": "component", "id": "peer", "statement": "Overlapping peer."})),
        ],
        vec![
            bind_owns("adapter", &["src/adapter/**"]),
            bind_owns("middleware", &["src/middleware/**"]),
            bind_owns("auth_middleware", &["src/middleware/bearer-auth/**"]),
            bind_owns("peer", &["src/middleware/bearer-auth/**"]),
        ],
    );
    let bound = BoundWorkspace::in_memory(&graph, &index);
    let ids = |owners: Vec<&EntityKey>| {
        owners
            .into_iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(bound.owners_for_any_path("src/adapter/bun/bearer-auth.ts")),
        ["component.adapter"]
    );
    assert_eq!(
        ids(bound.owners_for_any_path("./src/middleware/bearer-auth/")),
        [
            "component.auth_middleware",
            "component.middleware",
            "component.peer"
        ]
    );
    assert_eq!(
        ids(bound
            .file_components("src/adapter/bun/index.ts")
            .into_iter()
            .collect()),
        ["component.adapter"]
    );
}

#[test]
fn inherited_forbidden_import_reports_the_leaf_and_finds_an_allowed_precedent() {
    let mut repo = TestRepo::new();
    let file = "src/middleware/bearer-auth/auth.ts";
    let related = "src/middleware/bearer-auth/example.ts";
    repo.write(
        file,
        "import { getConnInfo as info } from '../../adapter/bun';\n",
    )
    .write(
        related,
        "import {\n  GetConnInfo as example\n} from '../../helper';\n",
    )
    .write(
        "src/adapter/bun/index.ts",
        "export function getConnInfo() {}\n",
    )
    .write("src/helper.ts", "export function GetConnInfo() {}\n")
    .write(
        "src/middleware/a_forbidden.ts",
        "import { getConnInfo } from '../adapter/bun';\n",
    )
    .write(
        "src/middleware/z_other.ts",
        "import { GetConnInfo } from '../helper';\n",
    );
    repo.commit("baseline");

    let graph = graph(
        vec![
            entity(json!({
                "kind": "component", "id": "middleware", "statement": "Middleware.",
                "forbids": [{"kind": "component", "id": "adapter"}]
            })),
            entity(json!({
                "kind": "component", "id": "auth_middleware", "statement": "Bearer auth.",
                "parent": {"kind": "component", "id": "middleware"}
            })),
            entity(json!({"kind": "component", "id": "adapter", "statement": "Adapter."})),
            entity(json!({"kind": "component", "id": "helper", "statement": "Helper."})),
        ],
        vec![
            bind_owns("middleware", &["src/middleware/**"]),
            bind_owns("auth_middleware", &["src/middleware/bearer-auth/**"]),
            bind_owns("adapter", &["src/adapter/**"]),
            bind_owns("helper", &["src/helper.ts"]),
        ],
    );
    let ignore = effective_ignore_filter(&["src/adapter/bun/index.ts".to_string()]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    assert!(!index.contains_file("src/adapter/bun/index.ts"));
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    let diagnostics = bound.verify_code(&DriftBase::new(&GitRev::head()), &ignore);
    let forbidden: Vec<_> = diagnostics
        .iter()
        .filter(|d| {
            d.rule == Rule::ArchForbiddenDep
                && d.loc
                    .as_ref()
                    .is_some_and(|loc| loc.file == std::path::Path::new(file))
        })
        .collect();
    assert_eq!(forbidden.len(), 1, "{diagnostics:?}");
    let hit = forbidden[0];
    assert_eq!(
        hit.entity.as_ref().unwrap().to_string(),
        "component.auth_middleware"
    );
    assert!(
        hit.message
            .contains("inherited from `component.middleware`")
    );
    assert_eq!(
        bound.forbidden_dep_precedent(hit),
        Some(format!(
            "precedent: {related}:1 imports `GetConnInfo` from `../../helper` (component.helper)."
        ))
    );
}

#[test]
fn scoped_governing_decisions_include_direct_and_leaf_governance_once() {
    let graph = Graph::build(
        vec![
            entity(json!({"kind": "component", "id": "middleware", "statement": "Middleware."})),
            entity(json!({
                "kind": "component", "id": "auth", "statement": "Bearer auth.",
                "parent": {"kind": "component", "id": "middleware"}
            })),
            entity(json!({
                "kind": "operation", "id": "auth::bearer", "statement": "Authorize.",
                "component": {"kind": "component", "id": "auth"}
            })),
            entity(json!({
                "kind": "decision", "id": "compression", "statement": "Compress responses.",
                "governs": [{"kind": "component", "id": "middleware"}]
            })),
            entity(json!({
                "kind": "decision", "id": "tokens", "statement": "Use tokens.",
                "governs": [{"kind": "component", "id": "auth"}]
            })),
            entity(json!({
                "kind": "decision", "id": "auth_headers", "statement": "Use authorizing headers.",
                "governs": [
                    {"kind": "operation", "id": "auth::bearer"},
                    {"kind": "component", "id": "auth"}
                ]
            })),
            entity(json!({
                "kind": "decision", "id": "validate", "statement": "Validate headers.",
                "governs": [{"kind": "operation", "id": "auth::bearer"}]
            })),
        ],
        Vec::new(),
    );
    let index = SymbolIndex::default();
    let bound = BoundWorkspace::in_memory(&graph, &index);
    let operation = graph
        .entities
        .keys()
        .find(|key| key.kind == EntityKind::Operation)
        .unwrap();
    let decisions = bound.scoped_governing_decisions(operation);
    let keys: Vec<_> = decisions.into_iter().map(|d| d.key.to_string()).collect();
    assert_eq!(
        keys,
        [
            "decision.auth_headers",
            "decision.tokens",
            "decision.validate"
        ]
    );
}

/// Change waiving `drift/signature-changed` for `core.first` only.
const WAIVE_FIRST_OPERATION_CHANGE: &str = r#"import ael.change
import ael.ref

change.Change("waive_first") {
    title = "Fixture", statement = "Migrate the first operation."
    rationale = "The second operation still depends on the signature."
    base = "HEAD"
    waivers = [change.Waiver {
        rule = "drift/signature-changed"
        scope = [ref.component("core").operation("first")]
        reason = "The first operation accepts the new signature."
    }]
}
"#;

#[test]
fn scoped_signature_waiver_leaves_the_other_operation_in_a_plain_check() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "first") { title = "Fixture", statement = "First." }
ael.Operation(ref.component("core"), "second") { title = "Fixture", statement = "Second." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("first")) {
    code = [impl.symbol("run", file = "src/lib.rs")]
}
impl.Bind(ref.component("core").operation("second")) { code = [impl.symbol("run")] }
"#,
        )
        .spec("changes/waive_first.k", WAIVE_FIRST_OPERATION_CHANGE)
        .write("src/lib.rs", "pub fn run() -> u32 { 1 }\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    let full_lock = SpecDir::new(repo.root()).read_lock().unwrap().unwrap();
    let mut partial_lock = full_lock.clone();
    partial_lock
        .entities
        .retain(|key, _| key.id.as_str() != "core::second");

    for (locked, lock) in [
        ("none", None),
        ("full", Some(&full_lock)),
        ("partial", Some(&partial_lock)),
    ] {
        repo.write("src/lib.rs", "pub fn run() -> u32 { 1 }\n");
        if let Some(lock) = lock {
            SpecDir::new(repo.root()).write_lock(lock).unwrap();
        } else {
            repo.remove(LOCK_REL_PATH);
        }
        repo.commit("baseline");
        repo.write("src/lib.rs", "pub fn run() -> u64 { 1 }\n");

        let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = fresh.check(&frozen_head_opts()).unwrap();
        assert!(
            !report.passed(),
            "locked={locked}: {}",
            report.render_text()
        );
        let signatures: Vec<_> = report
            .diagnostics()
            .iter()
            .filter(|diag| diag.rule == Rule::DriftSignatureChanged)
            .collect();
        assert_eq!(signatures.len(), 1, "locked={locked}: {signatures:?}");
        assert_eq!(
            signatures[0].entity.as_ref().unwrap().id.as_str(),
            "core::second"
        );
        assert!(!signatures[0].message.contains("core::first"));
    }
}

/// Change waiving `arch/forbidden-dep` for sibling `a` only.
const WAIVE_SIBLING_A_CHANGE: &str = r#"import ael.change
import ael.ref

change.Change("waive_a") {
    title = "Fixture", statement = "Migrate the first sibling."
    rationale = "Only the first sibling may use the target temporarily."
    base = "HEAD"
    waivers = [change.Waiver {
        rule = "arch/forbidden-dep"
        scope = [ref.component("a")]
        reason = "Temporary migration dependency."
    }]
}
"#;

#[test]
fn scoped_forbidden_waiver_leaves_the_other_sibling_and_collapses_target_owners() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("parent") {
    title = "Fixture", statement = "Parent."
    forbids = [ael.Forbid(ref.component("target")) { per = [ref.decision("boundary")] }]
}
ael.Component("a") {
    title = "Fixture", statement = "First sibling."
    parent = ref.component("parent")
}
ael.Component("b") {
    title = "Fixture", statement = "Second sibling."
    parent = ref.component("parent")
}
ael.Component("target") { title = "Fixture", statement = "Target." }
ael.Component("nested") {
    title = "Fixture", statement = "Nested target."
    parent = ref.component("target")
}
ael.Decision("irrelevant") {
    title = "Fixture", statement = "Use gzip."
    rationale = "Reduce bandwidth."
    governs = [ref.component("b")]
}
ael.Decision("boundary") {
    title = "Fixture", statement = "Keep the target isolated."
    rationale = "The source must remain portable."
    governs = [ref.component("parent")]
}
impl.Bind(ref.component("a")) { owns = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("b")) { owns = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("target")) { owns = [impl.glob("src/vendor_api/**")] }
impl.Bind(ref.component("nested")) { owns = [impl.glob("src/vendor_api/child.ts")] }
"#,
        )
        .spec("changes/waive_a.k", WAIVE_SIBLING_A_CHANGE)
        .write("src/caller.ts", "export function call() {}\n")
        .write("src/vendor_api/child.ts", "export function run() {}\n");
    repo.commit("baseline");
    repo.write(
        "src/caller.ts",
        "import { run } from './vendor_api/child';\nexport function call() { run(); }\n",
    );

    let mut fresh = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = fresh.check(&frozen_head_opts()).unwrap();
    assert!(!report.passed());
    let forbidden: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|diag| diag.rule == Rule::ArchForbiddenDep)
        .collect();
    assert_eq!(forbidden.len(), 1, "{}", report.render_text());
    assert_eq!(forbidden[0].entity.as_ref().unwrap().id.as_str(), "b");
    let decisions: Vec<_> = forbidden[0]
        .governing_decisions
        .iter()
        .map(|decision| decision.key.id.as_str())
        .collect();
    assert_eq!(decisions, ["boundary"]);
}

#[test]
fn historical_diff_ignores_unindexed_import_targets_in_the_live_tree() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids = [ref.component("target")]
}
ael.Component("target") { title = "Fixture", statement = "Target." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("target")) { owns = [impl.glob("src/vendor_api/**")] }
"#,
        )
        .write("src/caller.ts", "export function call() {}\n")
        .write("src/vendor_api/other.ts", "export function other() {}\n");
    let base = GitRev::parse(repo.commit("baseline")).unwrap();
    repo.write(
        "src/caller.ts",
        "import './vendor_api/live';\nexport function call() {}\n",
    );
    repo.commit("import without a target");
    let head = DiffTarget::Revision(GitRev::head());

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let before = engine.diff(&base, &head).unwrap();
    repo.write("src/vendor_api/live.ts", "export function run() {}\n");
    let after = engine.diff(&base, &head).unwrap();

    assert_no_rule(
        &before.drift_findings,
        Rule::ArchForbiddenDep,
        "historical diff",
    );
    assert_eq!(before.drift_findings, after.drift_findings);
    let worktree = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    assert_diag(
        &worktree.drift_findings,
        Rule::ArchForbiddenDep,
        None,
        "src/caller.ts",
        "live import target",
    );
}

#[test]
fn forbidden_import_precedent_skips_violating_files_and_same_component_shims() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids = [ref.component("target")]
}
ael.Component("helper") { title = "Fixture", statement = "Portable helper." }
ael.Component("target") { title = "Fixture", statement = "Forbidden target." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("helper")) { owns = [impl.glob("src/helper.ts")] }
impl.Bind(ref.component("target")) { owns = [impl.glob("src/target.ts")] }
"#,
        )
        .write(
            "src/caller/a_violation.ts",
            "import { run } from '../helper';\nimport { stop } from '../target';\nexport function a() { run(); stop(); }\n",
        )
        .write(
            "src/caller/b_shim.ts",
            "import { run } from './shim';\nexport function b() { run(); }\n",
        )
        .write(
            "src/caller/c_good.ts",
            "import { run } from '../helper';\nexport function c() { run(); }\n",
        )
        .write(
            "src/caller/z_original.ts",
            "import { run } from '../target';\nexport function z() { run(); }\n",
        )
        .write("src/caller/shim.ts", "export function run() {}\n")
        .write("src/helper.ts", "export function run() {}\n")
        .write("src/target.ts", "export function run() {}\nexport function stop() {}\n");
    repo.commit("baseline");

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    let original = report
        .diagnostics()
        .iter()
        .find(|diag| {
            diag.rule == Rule::ArchForbiddenDep
                && diag
                    .loc
                    .as_ref()
                    .is_some_and(|loc| loc.file.ends_with("z_original.ts"))
        })
        .unwrap();
    assert!(
        original
            .fix_in_code
            .contains("precedent: src/caller/c_good.ts:1"),
        "{}",
        original.fix_in_code
    );
}

#[test]
fn revision_diff_applies_sibling_waivers_before_collapsing_forbids() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("parent") {
    title = "Fixture", statement = "Parent."
    forbids = [ref.component("private")]
}
ael.Component("a") {
    title = "Fixture", statement = "Waived sibling."
    parent = ref.component("parent")
}
ael.Component("b") {
    title = "Fixture", statement = "Unwaived sibling."
    parent = ref.component("parent")
}
ael.Component("private") { title = "Fixture", statement = "Private." }
impl.Bind(ref.component("a")) { owns = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("b")) { owns = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("private")) { owns = [impl.glob("private/**")] }
"#,
        )
        .spec("changes/waive_a.k", WAIVE_SIBLING_A_CHANGE)
        .write("private/api.ts", "export function run() {}\n")
        .write("src/caller.ts", "export function call() {}\n");
    let base = GitRev::parse(repo.commit("base")).unwrap();
    repo.write(
        "src/caller.ts",
        "import { run } from '../private/api';\nexport function call() { run(); }\n",
    );
    let head = DiffTarget::Revision(GitRev::parse(repo.commit("import")).unwrap());
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    for report in [
        Engine::new(EngineConfig::new(repo.root()))
            .unwrap()
            .diff(&base, &head)
            .unwrap(),
        engine.diff(&base, &head).unwrap(),
    ] {
        let sources: Vec<_> = report
            .drift_findings
            .iter()
            .filter(|diag| diag.rule == Rule::ArchForbiddenDep)
            .map(|diag| diag.entity.as_ref().unwrap().id.as_str())
            .collect();
        assert_eq!(sources, ["b"], "{report:?}");
        assert!(report.has_breaking_changes());
    }
}

#[test]
fn revision_diff_resolves_committed_assets_without_the_live_file() {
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
ael.Component("private") { title = "Fixture", statement = "Private policy." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("private")) { owns = [impl.glob("private/**")] }
"#,
        )
        .write("src/caller.ts", "export function call() {}\n")
        .write("private/helper.ts", "export function helper() {}\n");
    let base = GitRev::parse(repo.commit("base")).unwrap();
    repo.write("private/policy.json", "{}\n").write(
        "src/caller.ts",
        "import '../private/policy.json';\nexport function call() {}\n",
    );
    let head = DiffTarget::Revision(GitRev::parse(repo.commit("import asset")).unwrap());
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    for live_file_exists in [true, false] {
        if !live_file_exists {
            repo.remove("private/policy.json");
        }
        let direct = Engine::new(EngineConfig::new(repo.root()))
            .unwrap()
            .diff(&base, &head)
            .unwrap();
        let session = engine.diff(&base, &head).unwrap();
        for report in [direct, session] {
            assert!(report.has_breaking_changes(), "{report:?}");
            assert!(
                report.drift_findings.iter().any(|diag| {
                    diag.rule == Rule::ArchForbiddenDep && diag.message.contains("policy.json")
                }),
                "{report:?}"
            );
        }
        assert!(
            CodeDriftComparer::check_drift(repo.root(), &workspace.graph, &[], &base, &head)
                .unwrap()
                .iter()
                .any(|diag| diag.rule == Rule::ArchForbiddenDep
                    && diag.message.contains("policy.json"))
        );
    }
}

#[test]
fn path_ownership_includes_uncreated_files_and_directory_descendants() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("middleware") { title = "Fixture", statement = "Middleware." }
impl.Bind(ref.component("middleware")) {
    owns = [impl.glob("src/middleware/hmac-auth/**"), impl.glob("src/middleware/bearer-auth/index.ts")]
}
"#,
        )
        .write("src/middleware/bearer-auth/index.ts", "export function auth() {}\n");
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    for path in [
        "src/middleware/hmac-auth/index.ts",
        "src/middleware/hmac-auth/",
        "src/middleware/bearer-auth",
        "src/middleware/bearer-auth/",
    ] {
        let ids: Vec<_> = bound
            .entities_for_path(path)
            .iter()
            .map(|entity| entity.key.id.as_str())
            .collect();
        assert_eq!(ids, ["middleware"], "{path}");
    }
}

#[test]
fn revision_diff_keeps_signature_drift_for_the_unwaived_operation() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "first") { title = "Fixture", statement = "First." }
ael.Operation(ref.component("core"), "second") { title = "Fixture", statement = "Second." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("first")) { code = [impl.symbol("run")] }
impl.Bind(ref.component("core").operation("second")) { code = [impl.symbol("run")] }
"#,
        )
        .spec("changes/waive_first.k", WAIVE_FIRST_OPERATION_CHANGE)
        .write("src/lib.rs", "pub fn run() -> u32 { 1 }\n");
    let base = GitRev::parse(repo.commit("base")).unwrap();
    repo.write("src/lib.rs", "pub fn run() -> u64 { 1 }\n");
    let head = DiffTarget::Revision(GitRev::parse(repo.commit("change signature")).unwrap());
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .diff(&base, &head)
        .unwrap();
    let owners: Vec<_> = report
        .drift_findings
        .iter()
        .filter(|diag| diag.rule == Rule::DriftSignatureChanged)
        .map(|diag| diag.entity.as_ref().unwrap().id.as_str())
        .collect();
    assert_eq!(owners, ["core::second"], "{report:?}");
    assert_eq!(report.waived_drift.len(), 1);
}

#[test]
fn manifest_only_esm_change_invalidates_warm_engine_and_fails_revision_diff() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids   = [ref.component("private")]
}
ael.Component("permitted") { title = "Fixture", statement = "Permitted." }
ael.Component("private") { title = "Fixture", statement = "Private." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("permitted")) { owns = [impl.glob("src/permitted/**")] }
impl.Bind(ref.component("private")) { owns = [impl.glob("src/private/**")] }
"#,
        )
        .write("package.json", r#"{"type":"commonjs"}"#)
        .write("src/private/origin.mjs", "export const hidden = 17;\n")
        .write("src/permitted/empty.js", "void 0;\n")
        .write(
            "src/permitted/gateway.mjs",
            "export * from '../private/origin.mjs';\nexport * from './empty.js';\n",
        )
        .write(
            "src/caller/index.mjs",
            "import { hidden } from '../permitted/gateway.mjs';\nexport const value = hidden;\n",
        );
    let base_sha = repo.commit("commonjs base");
    let base = GitRev::parse(base_sha).unwrap();

    // Warm engine sees clean check under CommonJS manifest.
    let mut engine =
        ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root().to_path_buf())).unwrap();
    let initial = engine.check(&ael_engine::CheckOptions::default()).unwrap();
    assert!(initial.passed(), "{initial:?}");

    // Flip ONLY package.json to ESM; warm engine MUST immediately invalidate and catch the dep.
    repo.write("package.json", r#"{"type":"module"}"#);
    let after_edit = engine.check(&ael_engine::CheckOptions::default()).unwrap();
    assert!(!after_edit.passed(), "{after_edit:?}");
    assert!(
        after_edit
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::ArchForbiddenDep),
        "{after_edit:?}"
    );

    // Commit manifest-only change; two-revision diff MUST catch the newly exposed forbidden dep.
    let head = DiffTarget::Revision(GitRev::parse(repo.commit("switch to esm")).unwrap());
    let diff = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .diff(&base, &head)
        .unwrap();
    assert!(diff.has_breaking_changes(), "{diff:?}");
    assert!(
        diff.drift_findings
            .iter()
            .any(|d| d.rule == Rule::ArchForbiddenDep),
        "{diff:?}"
    );
}

const LOCK_FIXTURE_SPEC: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "run") {
    title = "Fixture", statement = "Run."
    preserves = [ref.invariant("safe")]
}
ael.Invariant("safe") {
    category = "safety"
    title = "Fixture", statement = "Run stays safe."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**")]
    code = [impl.file("src/data.txt"), impl.symbol("run", file = "src/lib.rs")]
}
impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("run", file = "src/lib.rs")]
}
impl.Bind(ref.invariant("safe")) {
    verified_by = [
        impl.symbol("tests::spec::run_is_safe")
        impl.file("proofs/safe.tla")
        impl.label("guard")
    ]
}
"#;

const LOCK_FIXTURE_LIB: &str = "pub fn run(x: i32) -> i32 {\n    x * 2\n}\n\nfn guard(x: i32) -> i32 {\n    // @ael-label guard\n    if x < 0 {\n        return 0;\n    }\n    x\n}\n";

/// Commit a spec that binds a shared signature, a `code` file, a verifier symbol, a verifier
/// file, and a label, then lock and commit the lock.
fn locked_fixture() -> (TestRepo, Engine, String) {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", LOCK_FIXTURE_SPEC)
        .write("src/lib.rs", LOCK_FIXTURE_LIB)
        .write("src/data.txt", "mode = strict\n")
        .write(
            "tests/spec.rs",
            "#[test]\nfn run_is_safe() {\n    assert_eq!(1, 1);\n}\n",
        )
        .write("proofs/safe.tla", "---- MODULE safe ----\n====\n");
    repo.commit("fixture");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    let rev = repo.commit("lock");
    (repo, engine, rev)
}

#[test]
fn lock_records_signatures_verifiers_and_labels_but_no_code_bodies_or_files() {
    let (repo, mut engine, _) = locked_fixture();
    let lock: serde_json::Value =
        serde_json::from_slice(&fs::read(repo.path(LOCK_REL_PATH)).unwrap()).unwrap();
    let entities = lock["entities"].as_object().unwrap();
    for key in ["component.core", "operation.core::run"] {
        let entry = entities[key].as_object().unwrap();
        assert_eq!(entry.keys().collect::<Vec<_>>(), ["signatures"], "{key}");
        let signatures = entry["signatures"].as_object().unwrap();
        assert_eq!(signatures.len(), 1, "{key}");
        for signature in signatures.values() {
            assert_eq!(
                signature.as_object().unwrap().keys().collect::<Vec<_>>(),
                ["file", "signature_hash"],
                "{key}"
            );
        }
    }
    let invariant = entities["invariant.safe"].as_object().unwrap();
    assert_eq!(
        invariant.keys().collect::<Vec<_>>(),
        ["labels", "verifier_files", "verifier_symbols"]
    );
    let verifier = invariant["verifier_symbols"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert!(verifier["body_hash"].is_string(), "{verifier}");

    // What `ael lock` computes, lock verification accepts.
    let clean = engine.check(&strict_opts()).unwrap();
    assert!(clean.diagnostics().is_empty(), "{}", clean.render_text());

    // Editing a `code` file or an anchored body changes nothing the lock records.
    repo.write("src/data.txt", "mode = relaxed\n")
        .write("src/lib.rs", &LOCK_FIXTURE_LIB.replace("x * 2", "x * 3"));
    let edited = engine.check(&strict_opts()).unwrap();
    assert!(edited.diagnostics().is_empty(), "{}", edited.render_text());
    assert!(engine.lock_is_current().unwrap());
}

#[test]
fn lock_entries_the_spec_no_longer_binds_need_lock_until_relocked() {
    let (repo, mut engine, _) = locked_fixture();
    repo.spec(
        "system.k",
        &LOCK_FIXTURE_SPEC
            .replace(
                "impl.Bind(ref.component(\"core\").operation(\"run\")) {\n    code = [impl.symbol(\"run\", file = \"src/lib.rs\")]\n}\n",
                "",
            )
            .replace("        impl.file(\"proofs/safe.tla\")\n", ""),
    );

    // The spec edit and the relock are `.ael/` changes, accepted as an architect would.
    let accepted_strict = accepted_strict_opts();
    let report = engine.check(&accepted_opts()).unwrap();
    assert!(report.passed(), "{}", report.render_text());
    let leftovers: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::DriftNeedsLock && d.message.contains("no longer binds it"))
        .collect();
    assert_eq!(leftovers.len(), 2, "{}", report.render_text());
    assert!(leftovers.iter().all(|d| d.severity == Severity::Warning));
    assert!(
        leftovers
            .iter()
            .any(|d| d.message.contains("verifier file `proofs/safe.tla`"))
    );
    assert!(leftovers.iter().any(|d| {
        d.entity
            .as_ref()
            .is_some_and(|e| e.kind == EntityKind::Operation)
            && d.message.contains("the signature of")
    }));
    assert!(!engine.check(&accepted_strict).unwrap().passed());

    engine.lock().unwrap();
    let relocked = engine.check(&accepted_strict).unwrap();
    assert!(
        relocked.diagnostics().is_empty(),
        "{}",
        relocked.render_text()
    );
}

#[test]
fn diff_lists_a_relocked_signature_as_review_required_and_an_unlocked_one_as_a_blocker() {
    let (repo, mut engine, v1) = locked_fixture();
    let base = GitRev::parse(&v1).unwrap();
    repo.write(
        "src/lib.rs",
        &LOCK_FIXTURE_LIB.replace("run(x: i32) -> i32", "run(x: i64) -> i64"),
    );

    // Not re-locked: a blocking `drift/signature-changed` error, and no review item.
    let unlocked = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    assert_diag(
        &unlocked.drift_findings,
        Rule::DriftSignatureChanged,
        Some(Severity::Error),
        "run",
        "unlocked signature in diff",
    );
    assert!(unlocked.has_breaking_changes());
    assert!(unlocked.locked_changes.is_empty());

    // Re-locked: review required, not breaking, and tagged as a signature.
    engine.lock().unwrap();
    let relocked = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    assert_no_rule(
        &relocked.drift_findings,
        Rule::DriftSignatureChanged,
        "relocked signature",
    );
    assert!(
        !relocked.has_breaking_changes(),
        "{:?}",
        relocked.diff.breaking_changes
    );
    assert!(relocked.has_review_required());
    let signatures: Vec<_> = relocked
        .locked_changes
        .iter()
        .filter(|d| d.kind == ael_engine::LockedChangeKind::Signature)
        .collect();
    assert_eq!(signatures.len(), 2, "{:?}", relocked.locked_changes);
    assert!(signatures.iter().all(|d| {
        d.status == ael_engine::LockedChangeStatus::Relocked
            && d.target.ends_with("run")
            && d.file.as_deref() == Some("src/lib.rs")
    }));
    let md = relocked.render_markdown();
    assert!(
        md.contains("signature `crate::run` on `operation.core::run`"),
        "{md}"
    );
}

#[test]
fn signature_change_fails_check_until_relocked() {
    let (repo, mut engine, _) = locked_fixture();
    repo.write(
        "src/lib.rs",
        &LOCK_FIXTURE_LIB.replace("run(x: i32) -> i32", "run(x: i64) -> i64"),
    );
    let changed = engine.check(&CheckOptions::default()).unwrap();
    assert!(!changed.passed());
    assert_diag(
        changed.diagnostics(),
        Rule::DriftSignatureChanged,
        Some(Severity::Error),
        "run",
        "locked signature change",
    );

    // The relock is a `.ael/` change, accepted as an architect would.
    engine.lock().unwrap();
    let relocked = engine.check(&accepted_strict_opts()).unwrap();
    assert!(
        relocked.diagnostics().is_empty(),
        "{}",
        relocked.render_text()
    );
}

#[test]
fn ambiguous_anchor_suggests_only_its_own_declarations_never_a_near_name() {
    let repo = TestRepo::non_git();
    repo.write(
        "src/app.py",
        "def render():\n    pass\n\ndef render():\n    return 1\n\ndef render_x():\n    pass\n",
    );
    let graph = graph(
        vec![entity(
            json!({"kind": "component", "id": "core", "statement": "Core component."}),
        )],
        vec![
            bind_owns("core", &["src/**"]),
            bind_symbols(EntityKind::Component, "core", &["render"]),
        ],
    );
    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    let diags = BoundWorkspace::new(repo.root(), &graph, &index).verify_anchors();
    let diag = diags
        .iter()
        .find(|d| d.rule == Rule::BindBrokenAnchor)
        .expect("expected BindBrokenAnchor for an ambiguous symbol");
    assert!(diag.message.contains("ambiguous"), "got: {}", diag.message);
    assert!(!diag.message.contains("render_x"), "got: {}", diag.message);
}

#[test]
fn go_build_variants_resolve_to_one_declaration_but_separate_packages_stay_ambiguous() {
    let repo = TestRepo::non_git();
    repo.write(
        "binding/binding.go",
        "//go:build !nomsgpack\n\npackage binding\n\ntype Binding interface{}\n",
    )
    .write(
        "binding/binding_nomsgpack.go",
        "//go:build nomsgpack\n\npackage binding\n\ntype Binding interface{}\n",
    )
    .write("cmd/a/main.go", "package main\n\nfunc Run() {}\n")
    .write("cmd/b/main.go", "package main\n\nfunc Run() {}\n");
    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    let owned: BTreeSet<String> = BTreeSet::new();
    for anchor in ["Binding", "binding.Binding", "binding::Binding"] {
        let (resolution, _) = AnchorResolution::resolve_scoped(&index, &owned, anchor);
        let AnchorResolution::Unique(span) = resolution else {
            panic!("{anchor}: {resolution:?}")
        };
        assert_eq!(span.file.as_str(), "binding/binding.go", "{anchor}");
    }
    let (resolution, matches) = AnchorResolution::resolve_scoped(&index, &owned, "main.Run");
    assert_eq!(resolution, AnchorResolution::Ambiguous, "{matches:?}");
}

/// The forbidden-import precedent offered for `file` in a graph where `api` forbids `store`, and
/// `facade` and `other` are allowed.
fn facade_precedent(repo: &TestRepo, file: &str) -> Option<String> {
    let graph = graph(
        vec![
            entity(json!({
                "kind": "component", "id": "api", "statement": "API.",
                "forbids": [{"kind": "component", "id": "store"}]
            })),
            entity(json!({"kind": "component", "id": "store", "statement": "Store."})),
            entity(json!({"kind": "component", "id": "facade", "statement": "Facade."})),
            entity(json!({"kind": "component", "id": "other", "statement": "Other."})),
        ],
        vec![
            bind_owns("api", &["api/**"]),
            bind_owns("store", &["store/**"]),
            bind_owns("facade", &["facade/**"]),
            bind_owns("other", &["other/**"]),
        ],
    );
    let ignore = effective_ignore_filter(&[]);
    let index = SymbolIndex::build(repo.root(), ignore.patterns());
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    let diagnostics = bound.verify_code(&DriftBase::new(&GitRev::head()), &ignore);
    let forbidden: Vec<_> = diagnostics
        .iter()
        .filter(|d| {
            d.rule == Rule::ArchForbiddenDep
                && d.loc
                    .as_ref()
                    .is_some_and(|loc| loc.file == std::path::Path::new(file))
        })
        .collect();
    assert_eq!(forbidden.len(), 1, "{diagnostics:?}");
    bound.forbidden_dep_precedent(forbidden[0])
}

#[test]
fn go_forbidden_import_precedent_is_a_package_declaring_every_name_the_import_reads() {
    let mut repo = TestRepo::new();
    repo.write("go.mod", "module example.com/app\n")
        .write(
            "store/store.go",
            "package store\n\ntype Client struct{}\n\nfunc Open() {}\n",
        )
        .write(
            "facade/facade.go",
            "package facade\n\nimport \"example.com/app/store\"\n\ntype Client = store.Client\n\nfunc Open() {}\n",
        )
        .write("other/other.go", "package other\n\ntype Client struct{}\n")
        .write(
            "api/bad.go",
            "package api\n\nimport \"example.com/app/store\"\n\nvar bad store.Client\n\nfunc Bad() { store.Open() }\n",
        )
        .write(
            "api/coincidence.go",
            "package api\n\nimport \"example.com/app/other\"\n\nvar same other.Client\n",
        )
        .write(
            "api/good.go",
            "package api\n\nimport \"example.com/app/facade\"\n\nvar good facade.Client\n",
        );
    repo.commit("baseline");
    // `other` also declares a `Client`, but not the `Open` the forbidden import reads too.
    assert_eq!(
        facade_precedent(&repo, "api/bad.go"),
        Some(
            "precedent: api/good.go:3 imports `Client` from `example.com/app/facade` \
             (component.facade)."
                .to_owned()
        )
    );
}

#[test]
fn python_forbidden_import_precedent_reads_the_same_name_through_an_allowed_module() {
    let mut repo = TestRepo::new();
    repo.write("store/__init__.py", "")
        .write("store/client.py", "class Client:\n    pass\n")
        .write(
            "facade/__init__.py",
            "from store.client import Client as _Client\n\nclass Client(_Client):\n    pass\n",
        )
        .write("api/__init__.py", "")
        .write("api/bad.py", "from store.client import Client\n")
        .write("api/good.py", "import facade\n\ndef run():\n    return facade.Client()\n");
    repo.commit("baseline");
    // A module that only re-exports the store's class would reach the store itself.
    assert_eq!(
        facade_precedent(&repo, "api/bad.py"),
        Some("precedent: api/good.py:1 imports `Client` from `facade` (component.facade).".to_owned())
    );
}
