use super::*;
use ael_ast::SymbolIndex;
use ael_testkit::middleware::{AUTH, AUTH_TEST, HMAC, middleware_repo};
use ael_testkit::{TestRepo, kcl};

/// Prefix a spec body with only the `ael` import.
fn kcl_core(body: &str) -> String {
    format!("import ael\n\n{body}")
}

#[test]
fn contract_partial_batch_warns_and_keeps_available_items() {
    let repo = middleware_repo();
    repo.spec(
        "broken/bad.k",
        &kcl_core(
            r#"
ael.Component("broken") { unknown_field = true }
"#,
        ),
    );
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let paths = [AUTH.to_owned()];
    assert_eq!(
        EditContractBatch::for_paths(&bound, None, &paths).corpus_status,
        CorpusStatus::Complete
    );
    assert!(!workspace.compile_error_messages().is_empty());
    let batch =
        EditContractBatch::for_paths_with_status(&bound, None, &paths, CorpusStatus::Partial);
    assert_eq!(batch.corpus_status, CorpusStatus::Partial);
    assert_eq!(
        serde_json::to_value(&batch).unwrap()["corpus_status"],
        "partial"
    );
    assert!(matches!(
        batch.items.as_slice(),
        [EditContractItem::Ok { .. }]
    ));
}

#[test]
fn contract_component_anchor_keeps_sibling_invariant_at_component_scope() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let contract = EditContract::for_path(&bound, None, AUTH).unwrap();
    assert!(
        contract.anchors[0]
            .entities
            .iter()
            .any(|key| key == "component.auth_middleware")
    );
    let jwt = contract
        .invariants
        .iter()
        .find(|rule| rule.entity == "invariant.jwt_algorithm_pinned_by_caller")
        .unwrap();
    assert_eq!(jwt.scope, ScopeLevel::Component);
    assert!(
        !contract
            .verifiers
            .iter()
            .any(|verifier| verifier.entity == jwt.entity)
    );
}

#[test]
fn contract_test_file_lists_only_verifiers_in_that_file() {
    let repo = middleware_repo();
    let file = "src/utils/buffer.test.ts";
    repo.write(file, "export function checksBuffer() {}\n")
        .spec(
            "buffer.k",
            &kcl(r#"
ael.Invariant("buffer_size") {
title = "Fixture", statement = "Buffer sizes are stable."
scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("buffer_size")) {
verified_by = [
    impl.symbol("checksBuffer"),
    impl.file("src/middleware/jwt/jwt.test.ts")
]
}
"#),
        );
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    assert!(
        workspace.compile_errors().is_empty(),
        "{:?}",
        workspace.compile_error_summary()
    );
    let index = SymbolIndex::build(repo.root(), effective_ignore_filter(&[]).patterns());
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let contract = EditContract::for_path(&bound, None, file).unwrap();
    let [verifier] = contract.verifiers.as_slice() else {
        panic!("expected one bound verifier, got {:?}", contract.verifiers);
    };
    assert_eq!(verifier.entity, "invariant.buffer_size");
    assert_eq!(verifier.kind, "symbol");
    assert_eq!(verifier.file.as_deref(), Some(file));
    assert_eq!(verifier.line, Some(1));
}

#[test]
fn contract_directory_uses_glob_ownership() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let paths = ["src/middleware/bearer-auth/", "src/middleware/bearer-auth"].map(str::to_owned);
    let batch = EditContractBatch::for_paths(&bound, None, &paths);
    let [EditContractItem::Ok { contract, .. }] = batch.items.as_slice() else {
        panic!("expected one directory contract, got {:?}", batch.items);
    };
    assert_eq!(serde_json::to_value(contract.kind).unwrap(), "directory");
    assert!(contract.exists);
    assert!(contract.boundaries_enforced);
    assert_eq!(
        contract
            .forbids
            .iter()
            .map(|rule| rule.target.as_str())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "component.adapter",
            "component.client",
            "component.jsx",
            "component.tooling"
        ])
    );
    assert!(contract.owners.iter().any(|owner| {
        owner.primary
            && owner.entity == "component.auth_middleware"
            && owner.glob == "src/middleware/bearer-auth/**"
    }));
}

#[test]
fn contract_directory_matches_extension_globs_even_before_children_are_indexed() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("directory_contract", &[])
        .write("src/caller.ts", "export function caller() {}")
        .write("src/nested/other.ts", "export function other() {}")
        .spec(
            "system.k",
            &kcl(r#"ael.Component("caller") {
title = "Fixture", statement = "Call application services."
forbids = [ref.component("callee")]
}
ael.Component("callee") { title = "Fixture", statement = "Provide an isolated service." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/*.ts")] }
"#),
        );
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    assert!(
        workspace.compile_errors().is_empty(),
        "{:?}",
        workspace.compile_errors()
    );
    let index = SymbolIndex::default();
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let contract = EditContract::for_path(&bound, None, "src").unwrap();

    assert_eq!(serde_json::to_value(contract.kind).unwrap(), "directory");
    assert!(contract.boundaries_enforced);
    assert_eq!(contract.owners[0].glob, "src/*.ts");
    assert_eq!(contract.forbids[0].target, "component.callee");
    assert!(
        !EditContract::for_path(&bound, None, "src/nested")
            .unwrap()
            .boundaries_enforced
    );
}

#[test]
fn contract_predicts_indexed_kind_for_a_bench_prefixed_source_file() {
    let repo = middleware_repo();
    let file = "src/middleware/bearer-auth/bench_parser.ts";
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let filter = effective_ignore_filter(&[]);
    let before = SymbolIndex::build(repo.root(), filter.patterns());
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &before);
    let prospective = EditContract::for_path(&bound, None, file).unwrap();
    assert!(!prospective.exists);
    assert_eq!(prospective.kind, FileKind::Source);
    assert!(prospective.boundaries_enforced);

    repo.write(file, "export function parse() {}");
    let after = SymbolIndex::build(repo.root(), filter.patterns());
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &after);
    let existing = EditContract::for_path(&bound, None, file).unwrap();
    assert!(after.contains_file(file));
    assert!(existing.exists);
    assert_eq!(existing.kind, prospective.kind);
    assert_eq!(
        existing.boundaries_enforced,
        prospective.boundaries_enforced
    );
}

#[test]
fn contract_does_not_repeat_listed_entities_in_scope() {
    let repo = ael_testkit::middleware::scope_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let contract = EditContract::for_path(&bound, None, "src/lib.rs").unwrap();
    let listed = contract.listed_entities();
    assert!(listed.contains("invariant.run_rule"), "{listed:?}");
    for (_, ids) in contract.also_in_scope.groups() {
        assert!(
            ids.iter().all(|id| !listed.contains(id.as_str())),
            "{ids:?}"
        );
    }
    assert!(contract.also_in_scope.operations.is_empty(), "{contract:?}");
}

#[test]
fn contract_forbid_reports_the_declared_subtree_once() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let contract = EditContract::for_path(&bound, None, AUTH).unwrap();
    let jsx_targets: Vec<_> = contract
        .forbids
        .iter()
        .filter(|rule| rule.target.starts_with("component.jsx"))
        .map(|rule| rule.target.as_str())
        .collect();
    assert_eq!(jsx_targets, ["component.jsx"]);
}

#[test]
fn contract_keeps_only_file_local_operations_and_verifiers() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    if let Some(errors) = workspace.compile_error_summary() {
        panic!("invalid middleware fixture:\n{errors}");
    }
    let index = SymbolIndex::build(
        repo.root(),
        crate::drift::effective_ignore_filter(&[]).patterns(),
    );
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let contract = EditContract::for_path(&bound, None, AUTH).unwrap();
    assert_eq!(contract.uses, ["component.crypto"]);
    assert_eq!(
        contract
            .owners
            .iter()
            .filter(|owner| owner.primary)
            .map(|owner| owner.entity.as_str())
            .collect::<Vec<_>>(),
        ["component.audit", "component.auth_middleware"]
    );
    assert_eq!(contract.anchors.len(), 1);
    assert!(
        contract.anchors[0]
            .signature
            .as_deref()
            .unwrap()
            .contains("token: string")
    );
    assert_eq!(
        contract
            .verifiers
            .iter()
            .map(|verifier| verifier.file.as_deref().unwrap())
            .collect::<Vec<_>>(),
        [AUTH_TEST, "src/middleware/bearer-auth/invariant.test.ts"]
    );
    assert_eq!(contract.tests, ["src/middleware/bearer-auth/extra.test.ts"]);
    assert_eq!(contract.decisions.len(), 1);
    assert_eq!(contract.decisions[0].entity, "decision.auth_tokens");
    assert_eq!(contract.forbidden_effects.len(), 1);
    assert_eq!(contract.forbidden_effects[0].entity, "flow.request");

    let test = EditContract::for_path(&bound, None, AUTH_TEST).unwrap();
    assert!(matches!(test.kind, FileKind::Test));
    assert!(!test.boundaries_enforced);
    assert_eq!(test.verifiers.len(), 1);
    assert_eq!(test.verifiers[0].file.as_deref(), Some(AUTH_TEST));
    assert_eq!(test.under_test, [AUTH]);
}

#[test]
fn contract_projects_live_signature_and_lock_state() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let graph = &workspace.graph;
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), graph, &index);
    let lock = bound.compute_lock();
    let contract = EditContract::for_path(&bound, Some(&lock), AUTH).unwrap();
    assert_eq!(contract.anchors[0].lock_state, LockState::Match);
    let unlocked = EditContract::for_path(&bound, Some(&Lockfile::new()), AUTH).unwrap();
    assert_eq!(unlocked.anchors[0].lock_state, LockState::Unlocked);

    for (source, expected) in [
        (
            "export function authorize(token: string): boolean { return false; }",
            LockState::Match,
        ),
        (
            "export function authorize(token: number): boolean { return false; }",
            LockState::SignatureChanged,
        ),
    ] {
        repo.write(AUTH, source);
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), graph, &index);
        let edited = EditContract::for_path(&bound, Some(&lock), AUTH).unwrap();
        assert_eq!(edited.anchors[0].lock_state, expected);
    }
}

#[test]
fn contract_batch_keeps_prospective_files_and_isolates_escapes() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::default();
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.path("escape")).unwrap();
    let paths = [HMAC, "/tmp/escape.ts", HMAC, "escape/future.ts", AUTH].map(str::to_owned);
    let batch = EditContractBatch::for_paths(&bound, None, &paths);
    let [
        EditContractItem::Ok { file, contract },
        EditContractItem::Error { error, .. },
        EditContractItem::Error {
            error: symlink_error,
            ..
        },
        EditContractItem::Ok { .. },
    ] = batch.items.as_slice()
    else {
        panic!("unexpected batch: {batch:?}");
    };
    assert_eq!(file, HMAC);
    assert!(!contract.exists);
    assert_eq!(contract.owners.len(), 1);
    assert_eq!(contract.owners[0].entity, "component.middleware");
    assert!(contract.owners[0].primary);
    assert_eq!(
        contract
            .forbids
            .iter()
            .map(|rule| rule.target.as_str())
            .collect::<Vec<_>>(),
        ["component.adapter", "component.client", "component.tooling"]
    );
    assert!(contract.notes.iter().any(|note| {
        matches!(note.code, ContractNoteCode::SiblingComponentNotMatched)
            && note.message.contains("auth_middleware")
    }));
    assert!(matches!(error.code, ItemErrorCode::OutsideRepo));
    assert!(matches!(symlink_error.code, ItemErrorCode::OutsideRepo));
}
