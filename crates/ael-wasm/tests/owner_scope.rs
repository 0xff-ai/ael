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
ael.Component("outer") { title = "Outer", statement = "Manage jobs.", uses = [ref.component("store")] }
ael.Component("inner") { title = "Inner", statement = "Queue jobs.", parent = ref.component("outer") }
impl.Bind(ref.component("outer")) { owns = [impl.glob("src/leaf/**")] }
impl.Bind(ref.component("inner")) { owns = [impl.glob("src/**")] }
ael.Operation(ref.component("inner"), "enqueue") { title = "Enqueue", statement = "Queue a job." }
impl.Bind(ref.component("inner").operation("enqueue")) {
    code = [impl.file("src/leaf/jobs.rs", purpose = "Queue a job.")]
}
ael.Invariant("ordered") {
    title = "Order", statement = "Preserve order.", scope = [ref.component("inner")]
}
ael.Constraint("local") {
    title = "Local", statement = "Use local storage.", rationale = "Support offline use."
    category = "platform", scope = [ref.component("outer")]
}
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
impl.Bind(ref.component("alpha")) { owns = [impl.glob("src/leaf/**")] }
impl.Bind(ref.component("beta")) { owns = [impl.glob("src/**")] }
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
    assert_eq!(native.invariants[0].entity, "invariant.ordered");
    assert_eq!(native.invariants[0].scope, ScopeLevel::Component);
    assert_eq!(native.constraints[0].entity, "constraint.local");
    assert_eq!(native.constraints[0].scope, ScopeLevel::Ancestor);
    let operation = "operation.inner::enqueue";
    assert!(native.operations.contains_key(operation));
    assert_eq!(native.code_bindings[0].entity, operation);
    let fields = |c: &EditContract| {
        serde_json::json!([c.invariants, c.constraints, c.operations, c.code_bindings])
    };
    assert_eq!(fields(&native), fields(&wasi));
}
