use std::collections::BTreeSet;

use ael_engine::{Engine, EngineConfig};
use ael_model::views::{EditContract, EditContractItem, ScopeLevel};
use ael_testkit::TestRepo;
use ael_wasm::{GitMetadata, build_workbench_bundle};

fn file_contracts(scenario: &str, file: &str) -> [EditContract; 2] {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("shared", &[])
        .copy_dir(ael_testkit::fixture_path!("owner_scope").join(scenario));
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

#[test]
fn parity_leaf_owns_file_even_when_parent_glob_is_more_specific() {
    for contract in file_contracts("shared/nested", "src/leaf/jobs.rs") {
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
        "parity_unrelated_owners_contribute_both_dependencies",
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
    let [native, wasi] = file_contracts("shared/nested", "src/leaf/jobs.rs");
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

#[test]
fn parity_forbids_order_self_edge_exemption_and_canonical_obligations() {
    let [native, wasi] = file_contracts(
        "parity_forbids_order_self_edge_exemption_and_canonical_obligations",
        "src/work.rs",
    );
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
            "constraints": c.constraints,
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
        "parity_literal_separators_owner_order_and_last_equal_glob",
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
    let [native, wasi] = file_contracts("parity_declared_verifier_target", "src/jobs.rs");
    for contract in [native, wasi] {
        assert_eq!(contract.verifiers[0].target, "tests/jobs.rs#check");
    }
}

#[test]
fn source_does_not_inherit_unrelated_verifiers_by_path() {
    let [native, wasi] = file_contracts(
        "source_does_not_inherit_unrelated_verifiers_by_path",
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
    let [native, wasi] = file_contracts(
        "parity_nested_primary_owner_forbids_exempt_self_while_keeping_inherited_forbids/base",
        "src/modules/vault/config.rs",
    );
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
        .copy_dir(ael_testkit::fixture_path!("owner_scope").join(
            "parity_nested_primary_owner_forbids_exempt_self_while_keeping_inherited_forbids/base",
        ))
        .copy_dir(ael_testkit::fixture_path!("owner_scope").join(
            "parity_nested_primary_owner_forbids_exempt_self_while_keeping_inherited_forbids/read",
        ));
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
