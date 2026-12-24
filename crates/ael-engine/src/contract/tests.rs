use super::*;

use ael_model::views::{ImportAvailability, ScopeLevel};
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
    let paths = [AUTH.to_owned()];
    let mut engine = crate::Engine::new(crate::EngineConfig::new(repo.root())).unwrap();
    let batch = engine.edit_contracts(&paths).unwrap();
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
    let contract = scope_contract(&repo, AUTH);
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
    repo.write(file, "test('checks buffer', () => {});\n").spec(
        "buffer.k",
        &kcl(r#"
ael.Invariant("buffer_size") {
title = "Fixture", statement = "Buffer sizes are stable."
scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("buffer_size")) {
verifiers = [
    impl.symbol("checks_buffer"),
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
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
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
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let paths = ["src/middleware/bearer-auth/", "src/middleware/bearer-auth"].map(str::to_owned);
    let batch = EditContractBatch::for_paths(&bound, None, &paths, CorpusStatus::Complete);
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
impl.Bind(ref.component("caller")) { code = [impl.glob("src/*.ts")] }
"#),
        );
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    assert!(
        workspace.compile_errors().is_empty(),
        "{:?}",
        workspace.compile_errors()
    );
    let index = ael_langs::builtins().new_index();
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
    let before = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &before);
    let prospective = EditContract::for_path(&bound, None, file).unwrap();
    assert!(!prospective.exists);
    assert_eq!(prospective.kind, FileKind::Source);
    assert!(prospective.boundaries_enforced);

    repo.write(file, "export function parse() {}");
    let after = ael_langs::builtins().build_index(repo.root(), &[]);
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
    let contract = scope_contract(&repo, "src/lib.rs");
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
    let contract = scope_contract(&repo, AUTH);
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
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let contract = EditContract::for_path(&bound, None, AUTH).unwrap();
    assert_eq!(contract.uses, ["component.crypto"]);
    let inherited = contract
        .invariants
        .iter()
        .find(|rule| rule.entity == "invariant.all_middleware")
        .unwrap();
    assert_eq!(inherited.scope, ScopeLevel::Ancestor);
    assert_eq!(inherited.via, "component.middleware");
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
fn contract_projects_live_signature_and_pin_state() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let graph = &workspace.graph;
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), graph, &index);
    let pin = bound.compute_pins();
    let contract = EditContract::for_path(&bound, Some(&pin), AUTH).unwrap();
    assert_eq!(contract.anchors[0].pin_state, PinState::Match);
    let unpinned = EditContract::for_path(&bound, Some(&Pinfile::new()), AUTH).unwrap();
    assert_eq!(unpinned.anchors[0].pin_state, PinState::Unpinned);

    for (source, expected) in [
        (
            "export function authorize(token: string): boolean { return false; }",
            PinState::Match,
        ),
        (
            "export function authorize(token: number): boolean { return false; }",
            PinState::SignatureChanged,
        ),
    ] {
        repo.write(AUTH, source);
        let index = ael_langs::builtins().build_index(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), graph, &index);
        let edited = EditContract::for_path(&bound, Some(&pin), AUTH).unwrap();
        assert_eq!(edited.anchors[0].pin_state, expected);
    }
}

#[test]
fn contract_batch_keeps_prospective_files_and_isolates_escapes() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = ael_langs::builtins().new_index();
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.path("escape")).unwrap();
    let paths = [HMAC, "/tmp/escape.ts", HMAC, "escape/future.ts", AUTH].map(str::to_owned);
    let batch = EditContractBatch::for_paths(&bound, None, &paths, CorpusStatus::Complete);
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

fn scope_contract(repo: &TestRepo, path: &str) -> EditContract {
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    assert_eq!(workspace.compile_error_messages(), Vec::<String>::new());
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    EditContract::for_path(&bound, None, path).unwrap()
}

#[test]
fn contract_groups_bodies_by_operation_and_purposes_by_symbol_and_owner() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("shared_symbols", &[])
        .write("src/queue.rs", "pub fn route() {}\npub fn store() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("queue") { title = "Queue", statement = "Accepts jobs." }
impl.Bind(ref.component("queue")) {
    code = [impl.glob("src/**"), impl.symbol("route", purpose = "Public entry point.")]
}
ael.Requirement("ticket") {
    title = "Submission receipt", statement = "Callers can track a submitted job."
}
impl.Bind(ref.requirement("ticket")) { verifiers = [impl.file("tests/ticket.rs")] }
ael.Operation(ref.component("queue"), "enqueue") {
    title = "Enqueue", statement = "Queue a job."
    description = "Retries reuse the same ticket."
    rationale = "Clients can lose a reply."
    satisfies = [ref.requirement("ticket")]
    effects = { has = ["io", "blocking"], forbids = ["unsafe"] }
    post = ["Return a ticket."]
}
impl.Bind(ref.component("queue").operation("enqueue")) {
    code = [
        impl.symbol("route", purpose = "Read the job.")
        impl.symbol("route", "src/queue.rs", purpose = "Reject invalid tickets.")
        impl.symbol("store", purpose = "Persist the job.")
        impl.symbol("store", "src/queue.rs", purpose = "Queue a job.")
    ]
}
ael.Operation(ref.component("queue"), "inspect") {
    title = "Inspect", statement = "Look up a ticket."
    errors = { expired = "Request a new ticket." }
}
impl.Bind(ref.component("queue").operation("inspect")) {
    code = [
        impl.symbol("route", purpose = "Read the ticket.")
        impl.file("src/queue.rs", purpose = "Look up a ticket.")
    ]
}
"#),
        );
    let contract = scope_contract(&repo, "src/queue.rs");
    let [route, store] = contract.anchors.as_slice() else {
        panic!("one entry per symbol: {contract:?}");
    };
    let enqueue = "operation.queue::enqueue";
    let inspect = "operation.queue::inspect";
    assert_eq!(route.entities, ["component.queue", enqueue, inspect]);
    assert_eq!(store.entities, [enqueue]);
    assert_eq!(route.purposes["component.queue"], ["Public entry point."]);
    assert_eq!(contract.operations[enqueue].title, "Enqueue");
    let data = serde_json::to_value(&contract).unwrap();
    assert_eq!(data["operations"][inspect]["title"], "Inspect");
    assert_eq!(data["operations"][enqueue]["post"][0], "Return a ticket.");
    assert_eq!(
        data["operations"][enqueue]["direct_effects"],
        serde_json::json!(["blocking", "io"])
    );
    assert_eq!(
        data["operations"][enqueue]["satisfies"],
        serde_json::json!(["requirement.ticket"])
    );
    assert!(data["operations"][inspect].get("direct_effects").is_none());
    assert!(data["operations"][inspect].get("satisfies").is_none());
    assert_eq!(data["forbidden_effects"][0]["effects"][0], "unsafe");
    assert!(contract.verifiers.is_empty());
    assert_eq!(
        data["anchors"][0]["purposes"][enqueue],
        serde_json::json!(["Read the job.", "Reject invalid tickets."])
    );
    assert_eq!(
        data["anchors"][0]["purposes"][inspect][0],
        "Read the ticket."
    );
    assert_eq!(
        data["anchors"][1]["purposes"][enqueue][0],
        "Persist the job."
    );
    assert_eq!(data["anchors"][1]["purposes"][enqueue][1], "Queue a job.");
    assert_eq!(data["code_bindings"][0]["purpose"], "Look up a ticket.");
}

#[test]
fn contract_follows_code_bound_to_files_and_scoped_labels_without_fabricating_symbols() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("sections", &[])
        .write(
            "src/queue.rs",
            "pub fn save() {\n    // @ael-label receipt\n    commit();\n}\n",
        )
        .write(
            "src/other.rs",
            "pub fn other() {\n    // @ael-label receipt\n    skip();\n}\n",
        )
        .write("tests/queue.rs", "#[test] fn retry() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("queue") { title = "Queue", statement = "Accepts jobs." }
impl.Bind(ref.component("queue")) {
    code = [impl.glob("src/queue.rs", purpose = "Records job IDs.")]
}
ael.Component("other") { title = "Other", statement = "Serves reports." }
impl.Bind(ref.component("other")) { code = [impl.glob("src/other.rs")] }
ael.Operation(ref.component("queue"), "submit") {
    title = "Submit", statement = "Return the original ticket on retry."
    preserves = [ref.invariant("recoverable")]
}
ael.Invariant("recoverable") {
    title = "Recovery", statement = "Published tickets survive a restart."
    scope = [ref.component("queue").operation("submit")]
}
impl.Bind(ref.component("queue").operation("submit")) {
    code = [impl.file("src/queue.rs", purpose = "Records job IDs.")]
    verifiers = [impl.file("tests/queue.rs", purpose = "Resubmits a job.")]
}
ael.Operation(ref.component("queue"), "confirm") {
    title = "Confirm", statement = "Wait for commit."
}
impl.Bind(ref.component("queue").operation("confirm")) {
    code = [impl.label("receipt", purpose = "Releases the receipt.")]
}
"#),
        );
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    assert!(workspace.compile_error_messages().is_empty());
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let entities: BTreeSet<_> = bound
        .entities_for_path("src/queue.rs")
        .into_iter()
        .map(|entity| entity.key.to_string())
        .collect();
    assert!(entities.contains("operation.queue::submit"));
    assert!(entities.contains("operation.queue::confirm"));
    let contract = EditContract::for_path(&bound, None, "src/queue.rs").unwrap();
    assert!(contract.anchors.is_empty());
    assert_eq!(contract.operations.len(), 2);
    assert!(contract.also_in_scope.operations.is_empty());
    let [verifier] = contract.verifiers.as_slice() else {
        panic!("one direct test expected: {contract:?}");
    };
    assert_eq!(verifier.entity, "operation.queue::submit");
    assert_eq!(verifier.target, "tests/queue.rs");
    let wire = serde_json::to_value(&contract).unwrap();
    assert_eq!(wire["invariants"][0]["scope"], "binding");
    let bindings = wire["code_bindings"].as_array().unwrap();
    assert_eq!(bindings.len(), 2);
    assert_eq!(bindings[0]["entity"], "operation.queue::confirm");
    assert_eq!(bindings[0]["label"]["tag"], "receipt");
    assert_eq!(bindings[0]["label"]["line"], 2);
    assert_eq!(bindings[1]["entity"], "operation.queue::submit");
    assert!(bindings[1].get("label").is_none());
    assert_eq!(bindings[1]["purpose"], "Records job IDs.");
    assert_eq!(wire["owners"][0]["purpose"], bindings[1]["purpose"]);
    for file in ["src/other.rs", "tests/queue.rs"] {
        let other = scope_contract(&repo, file);
        assert!(other.operations.is_empty());
        assert!(
            serde_json::to_value(other)
                .unwrap()
                .get("code_bindings")
                .is_none()
        );
    }
}

#[test]
fn contract_keeps_component_checks_when_the_same_rule_applies_through_a_file_binding() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("module", &[])
        .write("src/module.h", "int load(void);")
        .write("tests/abi.rs", "#[test] fn load_old_module() {}")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("modules") { title = "Modules", statement = "Runs extensions." }
impl.Bind(ref.component("modules")) { code = [impl.glob("src/**")] }
ael.Interface("abi") { title = "ABI", statement = "Loads modules.", mechanism = "plugin" }
impl.Bind(ref.interface("abi")) { code = [impl.file("src/module.h")] }
ael.Invariant("stable") {
    title = "Stable ABI", statement = "Older modules still load."
    scope = [ref.interface("abi"), ref.component("modules")]
}
impl.Bind(ref.invariant("stable")) { verifiers = [impl.file("tests/abi.rs")] }
"#),
        );
    let contract = scope_contract(&repo, "src/module.h");
    let [rule] = contract.invariants.as_slice() else {
        panic!("one rule expected: {contract:?}");
    };
    assert_eq!(rule.via, "interface.abi");
    assert!(contract.verifiers.is_empty());
    let [fallback] = contract.component_verifiers.as_slice() else {
        panic!("missing component test: {contract:?}");
    };
    assert_eq!(fallback.entity, rule.entity);
    assert_eq!(fallback.target, "tests/abi.rs");
}

#[test]
fn contract_lists_verifiers_for_an_interface_bound_directly_to_a_file() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("wire", &[])
        .write("wire.txt", "v2")
        .write("tests/compat.rs", "#[test] fn read_old_data() {}")
        .spec(
            "system.k",
            &kcl(r#"
ael.Interface("format") {
    title = "Format", statement = "Reads previous messages.", mechanism = "api"
}
impl.Bind(ref.interface("format")) {
    code = [impl.file("wire.txt")]
    verifiers = [impl.file("tests/compat.rs")]
}
"#),
        );
    let contract = scope_contract(&repo, "wire.txt");
    assert!(contract.owners.is_empty() && !contract.boundaries_enforced);
    let [verifier] = contract.verifiers.as_slice() else {
        panic!("missing compatibility check: {contract:?}");
    };
    assert_eq!(verifier.entity, "interface.format");
    assert_eq!(verifier.target, "tests/compat.rs");
}

fn task_rules() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("qualifications", &[])
        .write("src/tasks.rs", "pub fn publish() {}\npub fn confirm() {}\n")
        .write("src/other.rs", "pub fn list() {}\n")
        .write("tests/ids.rs", "#[test]\nfn rejects_duplicate() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("tasks") {
    title = "Tasks", statement = "Queue jobs."
    preserves = [ref.invariant("recoverable")]
}
impl.Bind(ref.component("tasks")) { code = [impl.glob("src/**")] }
ael.Config(ref.component("tasks"), "mode") {
    title = "Mode", statement = "Select the delivery mode."
    values = ["offline", "local", "remote"]
}
ael.Config(ref.component("tasks"), "confirm") {
    title = "Confirmation", statement = "Choose when to confirm a job."
    values = ["early", "synced"]
}
ael.Operation(ref.component("tasks"), "publish") {
    title = "Publish", statement = "Accept a job."
    when = [ael.ConfigGate { config = ref.component("tasks").config("mode"), any_of = ["local", "remote"] }]
    preserves = [ref.invariant("durable")]
}
impl.Bind(ref.component("tasks").operation("publish")) { code = [impl.symbol("publish")] }
ael.Operation(ref.component("tasks"), "confirm") {
    title = "Confirm", statement = "Confirm the job."
    preserves = [ref.invariant("durable")]
}
impl.Bind(ref.component("tasks").operation("confirm")) { code = [impl.symbol("confirm")] }
ael.Operation(ref.component("tasks"), "deduplicate") {
    title = "Deduplicate", statement = "Reject duplicate job IDs."
    preserves = [ref.invariant("unique_ticket")]
}
ael.Invariant("unique_ticket") {
    title = "Tickets", statement = "Job IDs are unique."
    scope = [
        ref.component("tasks").operation("publish")
        ref.component("tasks").operation("deduplicate")
    ]
}
impl.Bind(ref.invariant("unique_ticket")) { verifiers = [impl.file("tests/ids.rs")] }
ael.Assumption("storage") {
    title = "Stable medium", statement = "The device honors a sync."
    status = "challenged", if_broken = "A confirmed job can disappear."
}
ael.Measure("lag") {
    title = "Lag", statement = "Time from sync to confirmation.", unit = "ms"
    scope = [ref.component("tasks")]
}
ael.Invariant("durable") {
    title = "Durable", statement = "Confirm only after sync."
    description = "A receipt alone never confirms a job."
    scope = [ref.component("tasks")]
    when = [
        ael.ConfigGate { config = ref.component("tasks").config("confirm"), any_of = ["synced"] }
        ael.ConfigGate { config = ref.component("tasks").config("mode"), any_of = ["remote"] }
    ]
    assumes = [ref.assumption("storage")]
    bounds = [ael.Bound { measure = ref.measure("lag"), op = "<=", limit = 20, workload = "single job" }]
}
ael.Invariant("recoverable") {
    title = "Recovery", statement = "Rebuild the queue on restart."
    scope = [ref.component("tasks")]
    assumes = [ref.assumption("storage")]
}
ael.Constraint("local_only") {
    title = "Local", category = "policy", statement = "Keep all jobs on this host."
    rationale = "The offline host cannot reach the broker."
    scope = [ref.component("tasks")]
    when = [ael.ConfigGate { config = ref.component("tasks").config("mode"), any_of = ["offline"] }]
}
"#),
        );
    repo
}

#[test]
fn contract_qualifies_each_operation_and_rule_and_shares_its_assumptions() {
    let repo = task_rules();
    for path in ["src/tasks.rs", "src/other.rs"] {
        let contract = scope_contract(&repo, path);
        assert!(
            contract.verifiers.is_empty(),
            "deduplication is implemented elsewhere"
        );
        let wire = serde_json::to_value(&contract).unwrap();
        assert_eq!(contract.assumptions.len(), 1);
        assert_eq!(
            contract
                .invariants
                .iter()
                .any(|rule| rule.entity == "invariant.unique_ticket"),
            path == "src/tasks.rs"
        );
        let durable = &wire["invariants"][0];
        assert_eq!(
            durable["scope"],
            if path == "src/tasks.rs" {
                "symbol"
            } else {
                "component"
            }
        );
        assert_eq!(durable["entity"], "invariant.durable");
        assert_eq!(durable["assumes"][0], "assumption.storage");
        assert_eq!(durable["when"][0]["config"]["id"], "tasks::confirm");
        assert_eq!(durable["when"][0]["any_of"][0], "synced");
        assert_eq!(durable["when"][1]["any_of"][0], "remote");
        assert_eq!(durable["bounds"][0]["measure"]["id"], "lag");
        assert_eq!(durable["bounds"][0]["limit"], 20.0);
        assert_eq!(durable["bounds"][0]["unit"], "ms");
        assert_eq!(wire["constraints"][0]["when"][0]["any_of"][0], "offline");
        assert_eq!(wire["assumptions"][0]["status"], "challenged");
        if path == "src/tasks.rs" {
            let publish = &wire["operations"]["operation.tasks::publish"];
            let confirm = &wire["operations"]["operation.tasks::confirm"];
            assert_eq!(
                publish["when"][0]["any_of"],
                serde_json::json!(["local", "remote"])
            );
            assert!(confirm.get("when").is_none());
            for operation in [publish, confirm] {
                assert_eq!(
                    operation["preserves"],
                    serde_json::json!(["invariant.durable"])
                );
            }
        }
    }
}

#[test]
fn contract_separates_declared_parts_calls_and_routes_from_imports() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("compact_fidelity", &[])
        .write("src/api.rs", "pub fn submit() {}\n")
        .write("src/storage.rs", "pub fn put() {}\npub fn list() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Interface("jobs") { title = "Jobs API", statement = "Stores jobs.", mechanism = "api" }
ael.Component("storage") {
    title = "Storage", statement = "Owns durable journal."
    implements = [ref.interface("jobs")]
}
impl.Bind(ref.component("storage")) { code = [impl.glob("src/storage.rs")] }
ael.State(ref.component("storage"), "journal") { title = "Journal", form = "log", access = "shared_read", statement = "Durable log." }
ael.Config(ref.component("storage"), "retention") { title = "Retention", statement = "Keep window." }
ael.Operation(ref.component("storage"), "put") { title = "Put", statement = "Append one job." }
ael.Operation(ref.component("storage"), "list") { title = "List", statement = "List jobs." }
impl.Bind(ref.component("storage").operation("put")) { code = [impl.symbol("put")] }
impl.Bind(ref.component("storage").operation("list")) { code = [impl.symbol("list")] }

ael.Measure("memory_allowance") {
    title = "Memory allowance", statement = "Reported usage above limit.", unit = "bytes"
    scope = [ref.component("api")]
}
ael.Invariant("bounded_memory") {
    title = "Bounded memory", statement = "Accepted writes stay within one allowance of the limit."
    description = "Applies only while eviction is enabled."
    scope = [ref.component("api")]
    bounds = [ael.Bound {
        measure = ref.measure("memory_allowance")
        op = "<="
        limit = 4096
        workload = "fill to limit plus 100 KiB while evicting"
    }]
}
ael.Component("api") {
    title = "API", statement = "Accepts jobs."
    preserves = [ref.invariant("bounded_memory")]
    uses = [ael.Use(ref.component("storage")) {
        via = [ref.interface("jobs")]
        parts = [
            ref.component("storage").config("retention"),
            ref.component("storage").state("journal"),
            ref.component("storage").operation("list"),
        ]
    }]
}
impl.Bind(ref.component("api")) { code = [impl.glob("src/api.rs")] }
ael.Operation(ref.component("api"), "submit") {
    title = "Submit", statement = "Submit a job."
    calls = [ref.component("storage").operation("put")]
}
impl.Bind(ref.component("api").operation("submit")) { code = [impl.symbol("submit")] }
"#),
        );

    for (source, expected) in [
        ("pub fn submit() {}", vec![]),
        ("use crate::storage::list;\npub fn submit() {}", vec![1]),
    ] {
        repo.write("src/api.rs", source);
        let contract = scope_contract(&repo, "src/api.rs");
        let wire = serde_json::to_value(contract).unwrap();
        let dep = &wire["dependencies"][0];
        assert_eq!(dep["via"][0], "interface.jobs");
        assert_eq!(dep["parts"]["operation.storage::list"]["declared"], true);
        assert!(
            dep["parts"]["operation.storage::list"]
                .get("declared_callers")
                .is_none()
        );
        assert_eq!(dep["parts"]["operation.storage::put"]["declared"], false);
        assert_eq!(
            dep["parts"]["operation.storage::put"]["declared_callers"][0],
            "operation.api::submit"
        );
        assert_eq!(dep["observed_import_lines"], serde_json::json!(expected));
    }
}

fn protection_and_symbol_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("protection", &[])
        .write("src/lib.rs", "pub fn run() {}\n")
        .write("tests/whole.rs", "#[test] fn whole_case() {}\n")
        .write("tests/pinned.rs", "#[test] fn pinned_one() {}\n#[test] fn pinned_two() {}\n")
        .write("tests/unpinned.rs", "#[test] fn unpinned_case() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("core") { title = "Core", statement = "Runs core work." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
ael.Requirement("req_run") { title = "Run", statement = "Run executes safely." }
ael.Operation(ref.component("core"), "run") {
    title = "Run", statement = "Execute core work."
    satisfies = [ref.requirement("req_run")]
}
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run", file = "src/lib.rs")] }
impl.Bind(ref.requirement("req_run")) { verifiers = [impl.symbol("pinned_one", file = "tests/pinned.rs")] }
ael.Invariant("whole_a") { title = "Whole A", statement = "Check A.", scope = [ref.component("core")] }
ael.Invariant("whole_b") { title = "Whole B", statement = "Check B.", scope = [ref.component("core")] }
ael.Invariant("whole_c") { title = "Whole C", statement = "Check C.", scope = [ref.component("core")] }
ael.Invariant("whole_d") { title = "Whole D", statement = "Check D.", scope = [ref.component("core")] }
impl.Bind(ref.invariant("whole_a")) { verifiers = [impl.file("tests/whole.rs")] }
impl.Bind(ref.invariant("whole_b")) { verifiers = [impl.file("tests/whole.rs")] }
impl.Bind(ref.invariant("whole_c")) { verifiers = [impl.file("tests/whole.rs")] }
impl.Bind(ref.invariant("whole_d")) { verifiers = [impl.file("tests/whole.rs")] }
ael.Invariant("pinned") { title = "Pinned", statement = "Pinned check.", scope = [ref.component("core")] }
impl.Bind(ref.invariant("pinned")) {
    verifiers = [
        impl.symbol("pinned_one", "tests/pinned.rs")
        impl.symbol("pinned_two", "tests/pinned.rs")
    ]
}
"#),
        );
    repo
}

#[test]
fn contract_projects_test_file_protection_states() {
    let repo = protection_and_symbol_repo();
    let whole = scope_contract(&repo, "tests/whole.rs");
    assert_eq!(
        whole.test_protection,
        Some(TestFileProtectionDto {
            protection: TestFileProtectionKind::WholeFile,
            whole_file_claims: vec![
                "invariant.whole_a".to_owned(),
                "invariant.whole_b".to_owned(),
                "invariant.whole_c".to_owned(),
                "invariant.whole_d".to_owned(),
            ],
            pinned_symbols: Vec::new(),
        })
    );

    let pinned = scope_contract(&repo, "tests/pinned.rs");
    assert_eq!(
        pinned.test_protection,
        Some(TestFileProtectionDto {
            protection: TestFileProtectionKind::SymbolPinned,
            whole_file_claims: Vec::new(),
            pinned_symbols: vec!["pinned_one".to_owned(), "pinned_two".to_owned()],
        })
    );

    let unpinned = scope_contract(&repo, "tests/unpinned.rs");
    assert_eq!(
        unpinned.test_protection,
        Some(TestFileProtectionDto {
            protection: TestFileProtectionKind::Unpinned,
            whole_file_claims: Vec::new(),
            pinned_symbols: Vec::new(),
        })
    );

    let production = scope_contract(&repo, "src/lib.rs");
    assert_eq!(production.test_protection, None);
    assert!(
        serde_json::to_value(&production)
            .unwrap()
            .get("test_protection")
            .is_none()
    );
}

#[test]
fn contract_symbol_targets_focus_fallback_and_errors() {
    let repo = protection_and_symbol_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    assert!(workspace.compile_error_messages().is_empty());
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);

    // Focused symbol target projects requirements, verifiers, and importer availability.
    let focused = EditContractBatch::for_targets(
        &bound,
        None,
        &["src/lib.rs#run".to_owned()],
        &[],
        CorpusStatus::Complete,
    );
    let [EditContractItem::Ok { file, contract }] = focused.items.as_slice() else {
        panic!("expected focused symbol contract, got {:?}", focused.items);
    };
    assert_eq!(file, "src/lib.rs#crate::run");
    let target = contract.target_symbol.as_ref().expect("target_symbol");
    assert_eq!(target.symbol, "crate::run");
    assert_eq!(
        target.observed_importers.availability,
        Some(ImportAvailability::Available)
    );
    assert_eq!(contract.requirements[0].entity, "requirement.req_run");
    assert_eq!(contract.verifiers[0].target, "tests/pinned.rs#pinned_one");

    // Existing file with unindexed (macro) symbol falls back to file contract with note.
    let fallback = EditContractBatch::for_targets(
        &bound,
        None,
        &["src/lib.rs#MacroGenerated".to_owned()],
        &[],
        CorpusStatus::Complete,
    );
    let [EditContractItem::Ok { file, contract }] = fallback.items.as_slice() else {
        panic!("expected file fallback, got {:?}", fallback.items);
    };
    assert_eq!(file, "src/lib.rs");
    assert!(contract.target_symbol.is_none());
    assert!(
        contract
            .resolution_note
            .as_deref()
            .is_some_and(|n| n.contains("MacroGenerated"))
    );

    // Missing file, unknown bare --symbol, mixed batch, and path escape return typed errors.
    for (targets, symbols, expected) in [
        (
            vec!["src/missing.rs#MacroGenerated".to_owned()],
            vec![],
            ItemErrorCode::UnknownTarget,
        ),
        (
            vec![],
            vec!["MacroGenerated".to_owned()],
            ItemErrorCode::UnknownTarget,
        ),
        (
            vec!["../outside.rs#MacroGenerated".to_owned()],
            vec![],
            ItemErrorCode::OutsideRepo,
        ),
    ] {
        let batch = EditContractBatch::for_targets(
            &bound,
            None,
            &targets,
            &symbols,
            CorpusStatus::Complete,
        );
        assert!(
            matches!(batch.items.as_slice(), [EditContractItem::Error { error, .. }] if error.code == expected),
            "{targets:?} {symbols:?}: {:?}",
            batch.items
        );
    }
    let mixed = EditContractBatch::for_targets(
        &bound,
        None,
        &["src/lib.rs".to_owned()],
        &["MacroGenerated".to_owned()],
        CorpusStatus::Complete,
    );
    assert!(matches!(
        mixed.items.as_slice(),
        [EditContractItem::Ok { .. }, EditContractItem::Error { error, .. }]
            if error.code == ItemErrorCode::UnknownTarget
    ));
}
