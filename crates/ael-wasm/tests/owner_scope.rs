use std::collections::BTreeSet;

use ael_engine::{Engine, EngineConfig};
use ael_model::views::{EditContract, EditContractItem, ScopeLevel};
use ael_testkit::TestRepo;
use ael_wasm::{GitMetadata, build_workbench_bundle};

fn file_contracts(spec: &str, file: &str) -> [EditContract; 2] {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("shared", &[]).spec("system.k", spec);
    repo.write(file, "pub fn enqueue() {}\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let native = engine.edit_contracts(&[file.to_owned()]).unwrap();
    let bundle = build_workbench_bundle(repo.root(), GitMetadata::default()).unwrap();
    let wasi = &bundle.files[bundle.index.files[file].index].contract;
    let [
        ael_engine::EditContractItem::Ok {
            contract: local, ..
        },
    ] = native.items.as_slice()
    else {
        panic!("{native:?}")
    };
    let [
        EditContractItem::Ok {
            contract: declared, ..
        },
    ] = wasi.items.as_slice()
    else {
        panic!("{wasi:?}")
    };
    [local.inner.clone(), declared.as_ref().clone()]
}

fn primary(contract: &EditContract) -> BTreeSet<&str> {
    contract
        .owners
        .iter()
        .filter(|owner| owner.primary)
        .map(|owner| owner.entity.as_str())
        .collect()
}

const NESTED: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("store") { title = "Store", statement = "Store jobs." }
ael.Component("outer") { title = "Outer", statement = "Manage jobs.", uses = [ref.component("store")], satisfies = [ref.requirement("offline")] }
ael.Component("inner") { title = "Inner", statement = "Queue jobs.", parent = ref.component("outer") }
impl.Bind(ref.component("outer")) { code = [impl.glob("src/leaf/**")] }
impl.Bind(ref.component("inner")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("inner"), "enqueue") { title = "Enqueue", statement = "Queue a job." }
impl.Bind(ref.component("inner").operation("enqueue")) {
    code = [impl.file("src/leaf/jobs.rs", purpose = "Queue a job.")]
}
ael.Invariant("ordered") {
    title = "Order", statement = "Preserve order.", scope = [ref.component("inner")]
}
ael.Invariant("local") {
    title = "Local", statement = "Use local storage.", rationale = "Support offline use."
    scope = [ref.component("outer")]
}
ael.Requirement("offline") { title = "Offline", statement = "Users queue jobs without a network." }
"#;

#[test]
fn parity_leaf_owns_file_even_when_parent_glob_is_more_specific() {
    for contract in file_contracts(NESTED, "src/leaf/jobs.rs") {
        assert_eq!(primary(&contract), BTreeSet::from(["component.inner"]));
        assert!(
            contract
                .owners
                .iter()
                .any(|o| o.entity == "component.outer" && !o.primary)
        );
        assert!(contract.dependencies.is_empty());
        assert!(contract.uses.is_empty());
    }
}

#[test]
fn parity_unrelated_owners_contribute_both_dependencies() {
    let [mut native, wasi] = file_contracts(
        r#"import ael
import ael.impl
import ael.ref

ael.Component("store") { title = "Store", statement = "Store jobs." }
ael.Component("audit") { title = "Audit", statement = "Audit jobs." }
ael.Component("alpha") { title = "Alpha", statement = "Save jobs.", uses = [ref.component("store")] }
ael.Component("beta") { title = "Beta", statement = "Log jobs.", uses = [ref.component("audit")] }
impl.Bind(ref.component("alpha")) { code = [impl.glob("src/leaf/**")] }
impl.Bind(ref.component("beta")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("alpha"), "enqueue") { title = "Enqueue", statement = "Queue a job." }
impl.Bind(ref.component("alpha").operation("enqueue")) {
    code = [impl.file("src/leaf/shared.rs", purpose = "Queue a job.")]
}
"#,
        "src/leaf/shared.rs",
    );
    for contract in [&native, &wasi] {
        assert_eq!(
            primary(contract),
            BTreeSet::from(["component.alpha", "component.beta"])
        );
        assert_eq!(contract.uses, ["component.audit", "component.store"]);
        assert_eq!(
            contract
                .dependencies
                .iter()
                .map(|d| (d.from.as_str(), d.to.as_str()))
                .collect::<Vec<_>>(),
            [
                ("component.alpha", "component.store"),
                ("component.beta", "component.audit")
            ]
        );
    }
    // Only the native engine indexes source imports. This file has none.
    for dependency in &mut native.dependencies {
        assert_eq!(
            dependency.observed_import_lines.take(),
            Some(BTreeSet::new())
        );
    }
    assert_eq!(native.dependencies, wasi.dependencies);
}

#[test]
fn parity_scoped_rules_and_operation_bindings() {
    let [native, wasi] = file_contracts(NESTED, "src/leaf/jobs.rs");
    assert_eq!(native.invariants[0].entity, "invariant.local");
    assert_eq!(native.invariants[0].scope, ScopeLevel::Ancestor);
    assert_eq!(native.invariants[1].entity, "invariant.ordered");
    assert_eq!(native.invariants[1].scope, ScopeLevel::Component);
    assert_eq!(native.also_in_scope.requirements, ["requirement.offline"]);
    let operation = "operation.inner::enqueue";
    assert!(native.operations.contains_key(operation));
    assert_eq!(native.code_bindings[0].entity, operation);
    let fields = |c: &EditContract| {
        serde_json::json!([c.invariants, c.also_in_scope, c.operations, c.code_bindings])
    };
    assert_eq!(fields(&native), fields(&wasi));
}

#[test]
fn parity_forbids_order_self_edge_exemption_and_canonical_obligations() {
    let spec = r#"import ael
import ael.impl
import ael.ref

ael.Component("zeta") { title = "Zeta", statement = "Zeta service." }
ael.Component("alpha") { title = "Alpha", statement = "Alpha service." }
ael.Component("parent") {
    title = "Parent", statement = "Parent layer."
    forbids = [
        { target = ref.component("zeta"), reason = "No zeta" },
        { target = ref.component("alpha"), reason = "No alpha" },
        { target = ref.component("child"), reason = "Parent forbids child subtree" },
    ]
}
ael.Component("child") {
    title = "Child", statement = "Child module."
    parent = ref.component("parent")
}
impl.Bind(ref.component("child")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("child"), "run") {
    title = "Run", statement = "Run work."
    effects = { forbids = ["unsafe"] }
}
ael.Operation(ref.component("child"), "helper") {
    title = "Helper", statement = "Sibling operation in scope."
}
impl.Bind(ref.component("child").operation("run")) {
    code = [impl.file("src/work.rs", purpose = "Runs work.")]
    gaps = [impl.Gap { reason = "Edge case pending" }]
}
ael.Decision("strict_layering") {
    title = "Strict layering", statement = "Isolate child."
    rationale = "Keep dependencies clean."
    affects = [ref.component("child")]
}
"#;
    let [native, wasi] = file_contracts(spec, "src/work.rs");
    fn forbid_pairs(c: &EditContract) -> Vec<(&str, &str)> {
        c.forbids
            .iter()
            .map(|r| (r.target.as_str(), r.declared_by.as_str()))
            .collect()
    }
    assert_eq!(
        forbid_pairs(&native),
        vec![
            ("component.alpha", "component.parent"),
            ("component.zeta", "component.parent"),
        ],
        "native must sort forbids by (target, declared_by) and exempt self-edge"
    );
    assert_eq!(
        forbid_pairs(&native),
        forbid_pairs(&wasi),
        "WASI and native must derive identical self-edge-exempt sorted forbids"
    );
    let canonical = |c: &EditContract| {
        serde_json::json!({
            "forbids": c.forbids,
            "forbidden_effects": c.forbidden_effects,
            "uses": c.uses,
            "operations": c.operations,
            "decisions": c.decisions,
            "invariants": c.invariants,
            "assumptions": c.assumptions,
            "unverified_gaps": c.unverified_gaps,
            "also_in_scope": c.also_in_scope,
        })
    };
    assert_eq!(canonical(&native), canonical(&wasi));
}

#[test]
fn parity_literal_separators_owner_order_and_last_equal_glob() {
    let [native, wasi] = file_contracts(
        r#"import ael
import ael.impl
import ael.ref

ael.Component("alpha") { title = "Alpha", statement = "All sources." }
ael.Component("beta") { title = "Beta", statement = "Nested sources." }
ael.Component("flat") { title = "Flat", statement = "Top level only." }
impl.Bind(ref.component("alpha")) { code = [impl.glob("ui/**")] }
impl.Bind(ref.component("beta")) {
    code = [impl.glob("ui/src/ael/a*i.ts"), impl.glob("ui/src/ael/a?i.ts"), impl.glob("ui/src/ael/[a]pi.ts"), impl.file("ui/src/ael/api.ts")]
}
impl.Bind(ref.component("flat")) { code = [impl.glob("ui/src/*.ts")] }
"#,
        "ui/src/ael/api.ts",
    );
    for contract in [native, wasi] {
        assert_eq!(
            contract
                .owners
                .iter()
                .map(|o| (o.entity.as_str(), o.glob.as_str()))
                .collect::<Vec<_>>(),
            [
                ("component.alpha", "ui/**"),
                ("component.beta", "ui/src/ael/a?i.ts")
            ]
        );
    }
}

#[test]
fn parity_declared_verifier_target() {
    let [native, wasi] = file_contracts(
        r#"import ael
import ael.impl
import ael.ref

ael.Component("jobs") { title = "Jobs", statement = "Queue jobs." }
ael.Operation(ref.component("jobs"), "enqueue") { title = "Add", statement = "Add job." }
impl.Bind(ref.component("jobs").operation("enqueue")) {
    code = [impl.file("src/jobs.rs")]
    verifiers = [impl.symbol("check", "tests/jobs.rs")]
}
"#,
        "src/jobs.rs",
    );
    for contract in [native, wasi] {
        assert_eq!(contract.verifiers[0].target, "tests/jobs.rs#check");
    }
}

#[test]
fn source_does_not_inherit_unrelated_verifiers_by_path() {
    let [native, wasi] = file_contracts(
        r#"import ael
import ael.impl
import ael.ref
ael.Component("jobs") { title = "Jobs", statement = "Queue jobs." }
ael.Operation(ref.component("jobs"), "enqueue") { title = "Add", statement = "Add job." }
impl.Bind(ref.component("jobs").operation("enqueue")) {
    code = [impl.file("src/jobs.rs")]
    verifiers = [impl.file("tests/jobs.rs")]
}
ael.Invariant("durable") {
    title = "Durable", statement = "Persist jobs."
    scope = [ref.component("jobs")]
}
impl.Bind(ref.invariant("durable")) { verifiers = [impl.file("src/jobs.rs")] }
"#,
        "src/jobs.rs",
    );
    for contract in [native, wasi] {
        assert_eq!(contract.kind, ael_model::FileKind::Source);
        assert_eq!(contract.verifiers.len(), 1);
        assert_eq!(contract.verifiers[0].target, "tests/jobs.rs");
    }
}

#[test]
fn parity_nested_primary_owner_forbids_exempt_self_while_keeping_inherited_forbids() {
    let spec = r#"import ael
import ael.impl
import ael.ref

ael.Component("modules") {
    title = "Modules", statement = "Optional features."
    forbids = [ref.component("vault"), ref.component("external")]
}
ael.Component("vault") {
    title = "Vault", statement = "Holds credentials."
    parent = ref.component("modules")
}
ael.Component("external") { title = "External", statement = "External dependency.", external = True }
impl.Bind(ref.component("modules")) { code = [impl.glob("src/modules/**")] }
impl.Bind(ref.component("vault")) { code = [impl.glob("src/modules/vault/**")] }
ael.Operation(ref.component("vault"), "read") { title = "Read", statement = "Read key." }
impl.Bind(ref.component("vault").operation("read")) {
    code = [impl.file("src/modules/vault/config.rs")]
}
"#;
    let [native, wasi] = file_contracts(spec, "src/modules/vault/config.rs");
    fn forbid_pairs(c: &EditContract) -> Vec<(&str, &str)> {
        c.forbids
            .iter()
            .map(|r| (r.target.as_str(), r.declared_by.as_str()))
            .collect()
    }
    assert_eq!(
        forbid_pairs(&native),
        vec![("component.external", "component.modules")]
    );
    assert_eq!(
        forbid_pairs(&wasi),
        forbid_pairs(&native),
        "WASI and native file contracts must both govern forbids by primary owner"
    );

    // Native directory contracts preserve directory-wide forbids across all overlapping owners.
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("shared", &[])
        .spec("system.k", spec)
        .write("src/modules/vault/config.rs", "pub fn read() {}\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let dir_batch = engine
        .edit_contracts(&["src/modules/vault".to_owned()])
        .unwrap();
    let [
        ael_engine::EditContractItem::Ok {
            contract: dir_contract,
            ..
        },
    ] = dir_batch.items.as_slice()
    else {
        panic!("{dir_batch:?}")
    };
    assert_eq!(
        forbid_pairs(&dir_contract.inner),
        vec![
            ("component.external", "component.modules"),
            ("component.vault", "component.modules"),
        ]
    );
}
