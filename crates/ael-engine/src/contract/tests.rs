use super::*;
use crate::history::{HistoryBatch, HistoryBatchItem, HistoryReport};
use ael_ast::SymbolIndex;
use ael_testkit::TestRepo;

/// Prefix a spec body with the `ael`, `ael.impl`, and `ael.ref` imports every fixture needs.
fn kcl(body: &str) -> String {
    format!("import ael\nimport ael.impl\nimport ael.ref\n\n{body}")
}

/// Prefix a spec body with only the `ael` import.
fn kcl_core(body: &str) -> String {
    format!("import ael\n\n{body}")
}

const AUTH: &str = "src/middleware/bearer-auth/index.ts";
const AUTH_TEST: &str = "src/middleware/bearer-auth/index.test.ts";
const HMAC: &str = "src/middleware/hmac-auth/index.ts";

fn middleware_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("contract_fixture", &[])
        .write(
            AUTH,
            "export function authorize(token: string): boolean { return !!token; }\n",
        )
        .write(
            AUTH_TEST,
            "import { authorize } from './index';\nauthorize('token');\n",
        )
        .write(
            "src/middleware/bearer-auth/extra.test.ts",
            "import './index';\n",
        )
        .write(
            "src/middleware/bearer-auth/invariant.test.ts",
            "import './index';\n",
        )
        .write("src/middleware/jwt/jwt.test.ts", "export {};\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("adapter") { title = "Fixture", statement = "Adapter." }
ael.Component("client") { title = "Fixture", statement = "Client." }
ael.Component("tooling") { title = "Fixture", statement = "Tooling." }
ael.Component("jsx") { title = "Fixture", statement = "JSX." }
ael.Component("jsx_runtime") {
parent = ref.component("jsx")
title = "Fixture", statement = "JSX runtime."
}
ael.Component("audit") { title = "Fixture", statement = "Audit hooks." }
impl.Bind(ref.component("audit")) { owns = [impl.glob("src/middleware/bearer-auth/index.ts")] }
ael.Component("crypto") { title = "Fixture", statement = "Crypto." }
ael.Component("middleware") {
title = "Fixture", statement = "Middleware."
preserves = [ref.invariant("all_middleware")]
uses = [ref.component("jsx")]
forbids = [
    ael.Forbid(ref.component("adapter")) { reason = "Middleware does not load adapters." }
    ref.component("client")
    ref.component("tooling")
]
}
impl.Bind(ref.component("middleware")) { owns = [impl.glob("src/middleware/**")] }
ael.Component("auth_middleware") {
parent = ref.component("middleware")
title = "Fixture", statement = "Authentication middleware."
uses = [ref.component("crypto")]
forbids = [ref.component("jsx"), ref.component("client")]
}
impl.Bind(ref.component("auth_middleware")) {
owns = [impl.glob("src/middleware/bearer-auth/**")]
code = [impl.symbol("authorize")]
}
ael.Operation(ref.component("auth_middleware"), "authorize") {
title = "Fixture", statement = "Validate the token."
pre = ["A token was supplied."]
post = ["Only valid tokens are accepted."]
errors = { invalid = "Invalid token." }
preserves = [ref.invariant("valid_token")]
}
impl.Bind(ref.component("auth_middleware").operation("authorize")) {
code = [impl.symbol("authorize")]
verified_by = [impl.file("src/middleware/bearer-auth/index.test.ts")]
}
ael.Invariant("valid_token") {
title = "Fixture", statement = "Reject invalid tokens."
scope = [ref.component("auth_middleware").operation("authorize")]
}
impl.Bind(ref.invariant("valid_token")) {
verified_by = [impl.file("src/middleware/bearer-auth/invariant.test.ts")]
}
ael.Invariant("jwt_algorithm_pinned_by_caller") {
title = "Fixture", statement = "The JWT caller pins an algorithm."
scope = [ref.component("auth_middleware")]
}
impl.Bind(ref.invariant("jwt_algorithm_pinned_by_caller")) {
verified_by = [impl.file("src/middleware/jwt/jwt.test.ts")]
}
ael.Invariant("all_middleware") {
title = "Fixture", statement = "Middleware honors ordering."
scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("all_middleware")) {
verified_by = [impl.file("src/middleware/compress/index.test.ts")]
}
ael.Decision("auth_tokens") {
title = "Token validation"
statement = "Use token validation."
rationale = "Authentication needs an explicit validation step."
governs = [ref.component("auth_middleware").operation("authorize")]
motivated_by = [ref.invariant("valid_token")]
}
ael.Decision("parent_only") {
title = "Fixture", statement = "Share the parent transport."
rationale = "Middleware shares the parent transport."
governs = [ref.component("middleware")]
}
ael.Flow("validate") {
mode = "pipeline"
title = "Fixture", statement = "Validate."
steps = [ref.component("auth_middleware").operation("authorize")]
}
ael.Flow("request") {
mode = "pipeline"
title = "Fixture", statement = "Handle a request."
steps = [ref.flow("validate")]
effects = { forbids = ["io"] }
}
"#),
        );
    for id in ["compress", "csrf", "cache"] {
        repo.write(
            &format!("src/middleware/{id}/index.ts"),
            &format!("export function {id}(): void {{}}\n"),
        )
        .write(
            &format!("src/middleware/{id}/index.test.ts"),
            "export function test_middleware(): void {}\n",
        )
        .spec(
            &format!("{id}.k"),
            &format!(
                r#"
import ael
import ael.impl
import ael.ref

ael.Component("{id}") {{
parent = ref.component("middleware")
title = "Fixture", statement = "Sibling middleware."
}}
impl.Bind(ref.component("{id}")) {{ owns = [impl.glob("src/middleware/{id}/**")] }}
ael.Operation(ref.component("{id}"), "{id}") {{ title = "Fixture", statement = "Run middleware." }}
impl.Bind(ref.component("{id}").operation("{id}")) {{
code = [impl.symbol("{id}")]
verified_by = [impl.file("src/middleware/{id}/index.test.ts")]
}}
"#,
            ),
        );
    }
    repo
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
    let markdown = batch.render_markdown();
    assert!(markdown.starts_with(
        "> Warning: partial spec compilation; rules from unhealthy directories may be missing."
    ));
    assert!(markdown.contains("component.auth_middleware"));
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

fn scope_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("scope_fixture", &[])
        .write("src/lib.rs", "pub fn run() {}\n")
        .write("src/helper.rs", "pub fn help() {}\n")
        .write("tests/core_rule.rs", "#[test]\nfn core_rule() {}\n")
        .write("tests/run.rs", "#[test]\nfn run() {}\n")
        .write("loose/free.rs", "pub fn free() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("core") { title = "Fixture", statement = "Core." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
ael.Operation(ref.component("core"), "run") {
title = "Fixture", statement = "Run."
preserves = [ref.invariant("run_rule")]
}
impl.Bind(ref.component("core").operation("run")) {
code = [impl.symbol("run")]
verified_by = [impl.file("tests/run.rs")]
}
ael.Invariant("core_rule") {
title = "Fixture", statement = "Core stays consistent."
scope = [ref.component("core")]
}
impl.Bind(ref.invariant("core_rule")) { verified_by = [impl.file("tests/core_rule.rs")] }
ael.Invariant("run_rule") {
title = "Fixture", statement = "Run is idempotent."
scope = [ref.component("core").operation("run")]
}
ael.Constraint("run_limit") {
category = "resource"
title = "Fixture", statement = "Run stays under a second."
scope = [ref.component("core").operation("run")]
}
ael.Decision("run_design") {
title = "Fixture", statement = "Run in one pass."
rationale = "Simpler."
governs = [ref.component("core").operation("run")]
}
"#),
        );
    repo
}

fn scope_contract(repo: &TestRepo, path: &str) -> (EditContract, String) {
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    assert_eq!(workspace.compile_error_messages(), Vec::<String>::new());
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let batch = EditContractBatch::for_paths(&bound, None, &[path.to_owned()]);
    let markdown = batch.render_markdown();
    let [EditContractItem::Ok { contract, .. }] = batch.items.as_slice() else {
        panic!("expected one contract: {batch:?}");
    };
    (contract.as_ref().clone(), markdown)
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
    owns = [impl.glob("src/**")]
    code = [impl.symbol("route", purpose = "Public entry point.")]
}
ael.Requirement("ticket") {
    title = "Submission receipt", statement = "Callers can track a submitted job."
}
impl.Bind(ref.requirement("ticket")) { verified_by = [impl.file("tests/ticket.rs")] }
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
    let (contract, markdown) = scope_contract(&repo, "src/queue.rs");
    let [route, store] = contract.anchors.as_slice() else {
        panic!("one entry per symbol: {contract:?}");
    };
    let enqueue = "operation.queue::enqueue";
    let inspect = "operation.queue::inspect";
    assert_eq!(route.entities, ["component.queue", enqueue, inspect]);
    assert_eq!(store.entities, [enqueue]);
    assert_eq!(route.purpose.as_deref(), Some("Public entry point."));
    assert_eq!(route.operation.as_ref().unwrap().title, "Enqueue");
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
    assert!(contract.verifiers.is_empty(), "{markdown}");
    assert!(!markdown.contains("tests/ticket.rs"), "{markdown}");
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
    for detail in [
        "Queue a job.",
        "Retries reuse the same ticket.",
        "Clients can lose a reply.",
        "Return a ticket.",
        "requirement.ticket",
        "blocking",
        "unsafe",
        "Look up a ticket.",
        "Request a new ticket.",
        "Public entry point.",
        "Read the job.",
        "Reject invalid tickets.",
        "Read the ticket.",
        "Persist the job.",
    ] {
        assert_eq!(markdown.matches(detail).count(), 1, "{detail}\n{markdown}");
    }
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
    owns = [impl.glob("src/queue.rs", purpose = "Records job IDs.")]
}
ael.Component("other") { title = "Other", statement = "Serves reports." }
impl.Bind(ref.component("other")) { owns = [impl.glob("src/other.rs")] }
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
    verified_by = [impl.file("tests/queue.rs", purpose = "Resubmits a job.")]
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
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let entities: BTreeSet<_> = bound
        .entities_for_path("src/queue.rs")
        .into_iter()
        .map(|entity| entity.key.to_string())
        .collect();
    assert!(entities.contains("operation.queue::submit"));
    assert!(entities.contains("operation.queue::confirm"));
    let (contract, md) = scope_contract(&repo, "src/queue.rs");
    assert!(contract.anchors.is_empty());
    assert_eq!(contract.operations.len(), 2, "{md}");
    assert!(contract.also_in_scope.operations.is_empty(), "{md}");
    let [verifier] = contract.verifiers.as_slice() else {
        panic!("one direct test expected: {md}");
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
    for fact in [
        "Records job IDs.",
        "Return the original ticket on retry.",
        "Published tickets survive a restart.",
        "Resubmits a job.",
        "@ael-label receipt",
        "Releases the receipt.",
        "Wait for commit.",
    ] {
        assert_eq!(md.matches(fact).count(), 1, "{md}");
    }
    assert!(md.contains("ael history operation.queue::"), "{md}");
    for file in ["src/other.rs", "tests/queue.rs"] {
        let (other, md) = scope_contract(&repo, file);
        assert!(other.operations.is_empty(), "{md}");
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
impl.Bind(ref.component("modules")) { owns = [impl.glob("src/**")] }
ael.Interface("abi") { title = "ABI", statement = "Loads modules.", mechanism = "plugin" }
impl.Bind(ref.interface("abi")) { code = [impl.file("src/module.h")] }
ael.Invariant("stable") {
    title = "Stable ABI", statement = "Older modules still load."
    scope = [ref.interface("abi"), ref.component("modules")]
}
impl.Bind(ref.invariant("stable")) { verified_by = [impl.file("tests/abi.rs")] }
"#),
        );
    let (contract, md) = scope_contract(&repo, "src/module.h");
    let [rule] = contract.invariants.as_slice() else {
        panic!("one rule expected: {md}");
    };
    assert_eq!(rule.via, "interface.abi");
    assert!(contract.verifiers.is_empty(), "{md}");
    let [fallback] = contract.component_verifiers.as_slice() else {
        panic!("missing component test: {md}");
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
    verified_by = [impl.file("tests/compat.rs")]
}
"#),
        );
    let (contract, md) = scope_contract(&repo, "wire.txt");
    assert!(contract.owners.is_empty() && !contract.boundaries_enforced);
    let [verifier] = contract.verifiers.as_slice() else {
        panic!("missing compatibility check: {md}");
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
impl.Bind(ref.component("tasks")) { owns = [impl.glob("src/**")] }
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
impl.Bind(ref.invariant("unique_ticket")) { verified_by = [impl.file("tests/ids.rs")] }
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
fn map_keeps_the_scope_and_qualifications_of_each_rule() {
    let repo = task_rules();
    let map = crate::Engine::new(crate::EngineConfig::new(repo.root()))
        .unwrap()
        .map()
        .unwrap();
    let markdown = map.render_markdown();
    let wire = serde_json::to_value(&map).unwrap();
    let durable = &wire["invariants"][0];
    assert_eq!(durable["entity"], "invariant.durable");
    assert_eq!(durable["when"][0]["config"]["id"], "tasks::confirm");
    assert_eq!(durable["when"][1]["any_of"][0], "remote");
    assert_eq!(durable["assumes"][0], "assumption.storage");
    assert_eq!(durable["bounds"][0]["limit"], 20.0);
    assert_eq!(durable["bounds"][0]["unit"], "ms");
    assert_eq!(wire["constraints"][0]["when"][0]["any_of"][0], "offline");
    let recovery = &wire["invariants"][1];
    assert_eq!(recovery["entity"], "invariant.recoverable");
    assert!(recovery.get("when").is_none() && recovery.get("bounds").is_none());
    let (local, rest) = markdown.split_once("invariant.durable").unwrap();
    let (durable, others) = rest.split_once("invariant.recoverable").unwrap();
    assert!(local.contains("offline") && !local.contains("synced"));
    for detail in [
        "A receipt alone never confirms a job.",
        "config.tasks::confirm",
        "synced",
        "remote",
        "assumption.storage",
        "measure.lag",
        "<= 20 ms (single job)",
    ] {
        assert_eq!(durable.matches(detail).count(), 1, "{detail}\n{markdown}");
    }
    assert!(!others.contains("synced"));
    assert!(others.contains("operation.tasks::publish"));
    assert!(others.contains("operation.tasks::deduplicate"));
    let decoded: crate::map::MapReport = serde_json::from_value(wire).unwrap();
    assert_eq!(decoded.render_markdown(), markdown);
}

#[test]
fn contract_qualifies_each_operation_and_rule_and_shares_its_assumptions() {
    let repo = task_rules();
    for path in ["src/tasks.rs", "src/other.rs"] {
        let (contract, markdown) = scope_contract(&repo, path);
        assert!(
            contract.verifiers.is_empty(),
            "deduplication is implemented elsewhere"
        );
        assert_eq!(
            markdown.contains("Job IDs are unique."),
            path == "src/tasks.rs",
            "{markdown}"
        );
        let wire = serde_json::to_value(&contract).unwrap();
        let durable = &wire["invariants"][0];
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
            assert_eq!(markdown.matches("preserves").count(), 2, "{markdown}");
            let operations = markdown.split("## Invariants").next().unwrap();
            assert!(operations.contains("local") && operations.contains("remote"));
            assert!(!operations.contains("synced"));
        } else {
            assert!(!markdown.contains("Accept a job."), "{markdown}");
        }
        for detail in [
            "Confirm only after sync.",
            "A receipt alone never confirms a job.",
            "The offline host cannot reach the broker.",
            "Rebuild the queue on restart.",
            "Keep all jobs on this host.",
            "config.tasks::confirm",
            "`synced`",
            "`offline`",
            "measure.lag",
            "<= 20 ms (single job)",
            "The device honors a sync.",
            "challenged",
            "A confirmed job can disappear.",
        ] {
            assert_eq!(markdown.matches(detail).count(), 1, "{detail}\n{markdown}");
        }
    }
}

#[test]
fn contract_verify_section_covers_file_component_and_unowned_scopes() {
    let repo = scope_repo();

    // A file with its own verifier keeps it and skips the component fallback.
    let (contract, markdown) = scope_contract(&repo, "src/lib.rs");
    assert!(!contract.verifiers.is_empty(), "{contract:?}");
    assert!(contract.component_verifiers.is_empty(), "{contract:?}");
    assert!(
        !markdown.contains("Run the verifiers of its component"),
        "{markdown}"
    );

    // A file without one falls back to the component's verifiers.
    let (contract, markdown) = scope_contract(&repo, "src/helper.rs");
    assert!(contract.verifiers.is_empty(), "{contract:?}");
    let targets: Vec<_> = contract
        .component_verifiers
        .iter()
        .map(|verifier| (verifier.entity.as_str(), verifier.target.as_str()))
        .collect();
    assert_eq!(targets, [("invariant.core_rule", "tests/core_rule.rs")]);
    assert!(
        markdown.contains("Run the verifiers of its component:\n- `tests/core_rule.rs`"),
        "{markdown}"
    );

    // An unowned file still gets a verify section and no scope list.
    let (contract, markdown) = scope_contract(&repo, "loose/free.rs");
    assert!(contract.owners.is_empty(), "{contract:?}");
    assert!(
        markdown.contains("## Verify after editing\nNo verifier covers this file.\n"),
        "{markdown}"
    );
    assert!(!markdown.contains("## Also in scope"), "{markdown}");
}

#[test]
fn contract_lists_unlisted_entities_in_scope_by_id() {
    let repo = scope_repo();
    let (contract, markdown) = scope_contract(&repo, "src/helper.rs");
    let scope = &contract.also_in_scope;
    assert_eq!(scope.operations, ["operation.core::run"]);
    assert_eq!(scope.invariants, ["invariant.run_rule"]);
    assert_eq!(scope.constraints, ["constraint.run_limit"]);
    assert_eq!(scope.decisions, ["decision.run_design"]);
    for listed in [
        "`operation.core::run`",
        "`invariant.run_rule`",
        "`constraint.run_limit`",
        "`decision.run_design`",
    ] {
        assert!(markdown.contains(listed), "missing {listed}:\n{markdown}");
    }
}

#[test]
fn contract_of_a_non_code_check_file_lists_its_own_check() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("other_fixture", &[])
        .write("src/lib.rs", "pub fn serve() {}\n")
        .write("proofs/api.tla", "---- MODULE api ----\n====\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("api") { title = "Fixture", statement = "API." }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/**")] }
ael.Operation(ref.component("api"), "serve") { title = "Fixture", statement = "Serve." }
impl.Bind(ref.component("api").operation("serve")) {
code = [impl.symbol("serve")]
verified_by = [impl.file("proofs/api.tla")]
}
"#),
        );
    let (proof, markdown) = scope_contract(&repo, "proofs/api.tla");
    assert_eq!(proof.kind, FileKind::Other);
    let verifiers: Vec<_> = proof
        .verifiers
        .iter()
        .map(|c| (c.entity.as_str(), c.target.as_str()))
        .collect();
    assert_eq!(verifiers, [("operation.api::serve", "proofs/api.tla")]);
    assert!(
        markdown.contains("## Verify after editing\n- `proofs/api.tla` — operation.api::serve"),
        "{markdown}"
    );
}

#[test]
fn contract_does_not_repeat_listed_entities_in_scope() {
    let repo = scope_repo();
    let (contract, _) = scope_contract(&repo, "src/lib.rs");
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
fn contract_batch_markdown_separates_success_and_error_items() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let index = SymbolIndex::default();
    let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
    let batch =
        EditContractBatch::for_paths(&bound, None, &[AUTH.to_owned(), "../outside".to_owned()]);
    let markdown = batch.render_markdown();
    assert!(
        markdown.contains("\n\n---\n\n# Edit contract: ../outside\n"),
        "{markdown}"
    );
    assert!(markdown.ends_with('\n'));
}

#[test]
fn history_batch_renders_each_item_with_the_history_template() {
    let repo = middleware_repo();
    let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
    let report = HistoryReport::build(repo.root(), &workspace, "invariant.valid_token", 0).unwrap();
    let batch = HistoryBatch {
        items: vec![
            HistoryBatchItem::Ok {
                target: "invariant.valid_token".to_owned(),
                history: Box::new(report.clone()),
            },
            HistoryBatchItem::Error {
                target: "nope".to_owned(),
                error: ItemError::new(ItemErrorCode::UnknownTarget, "No entity matches."),
            },
        ],
    };
    let markdown = batch.render_markdown(false);
    assert!(
        markdown.starts_with(report.render_markdown().trim_end()),
        "{markdown}"
    );
    assert!(markdown.contains("decision.auth_tokens"), "{markdown}");
    assert!(
        markdown.ends_with("\n\n---\n\n# History: `nope`\n\n> No entity matches.\n"),
        "{markdown}"
    );
    let wire = serde_json::to_value(&batch).unwrap();
    assert_eq!(wire["items"][0]["history"]["entity"]["id"], "valid_token");
    assert_eq!(wire["items"][1]["error"]["code"], "unknown_target");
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
    let markdown = contract.render_markdown(AUTH);
    for sibling in ["compress", "csrf", "cache"] {
        assert!(!markdown.contains(sibling), "{markdown}");
    }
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
    assert!(
        markdown.contains("child of `component.middleware`"),
        "{markdown}"
    );
    assert!(markdown.contains("Reject invalid tokens."), "{markdown}");
    assert_eq!(
        markdown.matches("Middleware honors ordering.").count(),
        1,
        "{markdown}"
    );
    assert_eq!(
        markdown
            .matches("The JWT caller pins an algorithm.")
            .count(),
        1,
        "{markdown}"
    );

    assert_eq!(markdown.matches("`component.adapter`").count(), 1);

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
    assert!(batch.render_markdown().contains("(does not exist yet)"));
}
