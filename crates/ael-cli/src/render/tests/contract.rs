use super::diff::engine;
use crate::render;
use ael_engine::{EditContract, EditContractItem, Engine, HistoryBatch, HistoryBatchItem};
use ael_model::views::{FileKind, ItemError, ItemErrorCode};
use ael_testkit::{
    TestRepo,
    middleware::{AUTH, HMAC, middleware_repo, scope_repo},
};

fn scope_contract(engine: &mut Engine, path: &str) -> (EditContract, String) {
    let batch = engine.edit_contracts(&[path.to_owned()]).unwrap();
    let markdown = render::contract(&batch, false);
    let [EditContractItem::Ok { contract, .. }] =
        <[EditContractItem; 1]>::try_from(batch.items).expect("one contract item")
    else {
        panic!("expected a successful contract");
    };
    (*contract, markdown)
}

#[test]
fn contract_verify_section_and_also_in_scope_cover_file_component_and_unowned_scopes() {
    let repo = scope_repo();
    let mut eng = engine(&repo);

    let (contract, md) = scope_contract(&mut eng, "src/lib.rs");
    assert!(!contract.verifiers.is_empty() && contract.component_verifiers.len() == 1);
    let (local, component) = md.split_once("## Its component").unwrap();
    assert!(
        local.contains("## This file")
            && local.contains("tests/run.rs")
            && local.contains("[no bound verifier]")
            && component.contains("tests/core_rule.rs")
    );

    let (contract, md) = scope_contract(&mut eng, "src/helper.rs");
    assert!(contract.verifiers.is_empty());
    let targets: Vec<_> = contract
        .component_verifiers
        .iter()
        .map(|v| (v.entity.as_str(), v.target.as_str()))
        .collect();
    assert_eq!(targets, [("invariant.core_rule", "tests/core_rule.rs")]);
    assert!(md.contains("`tests/core_rule.rs`"));
    let scope = &contract.also_in_scope;
    assert_eq!(
        (
            &scope.operations[..],
            &scope.invariants[..],
            &scope.requirements[..],
            &scope.decisions[..],
        ),
        (
            &["operation.run".to_owned()][..],
            &["invariant.run_rule".to_owned()][..],
            &["requirement.run_limit".to_owned()][..],
            &["decision.run_design".to_owned()][..],
        )
    );
    for id in [
        "`operation.run`",
        "`invariant.run_rule`",
        "`requirement.run_limit`",
        "`decision.run_design`",
    ] {
        assert!(md.contains(id), "missing {id}");
    }

    let (contract, md) = scope_contract(&mut eng, "loose/free.rs");
    assert!(contract.owners.is_empty());
    assert!(md.contains("bind/unbound-file") && !md.contains("## Also in scope"));
}

#[test]
fn contract_of_a_non_code_check_file_lists_its_own_check() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("other_fixture", &[])
        .write_fixture(
            r#"
                //- src/lib.rs
                pub fn serve() {}

                //- proofs/api.tla
                ---- MODULE api ----
                ====

                //- .ael/system.k
                ael.Component("api") { **_doc, binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
                ael.Operation("serve") {
                    owner = ref.Component("api")
                    **_doc
                    binds = [impl.Bind {code = [impl.Symbol("serve")], verifiers = [impl.File("proofs/api.tla")]}]
                }
            "#,
        );
    let (proof, md) = scope_contract(&mut engine(&repo), "proofs/api.tla");
    assert_eq!(proof.kind, FileKind::Other);
    assert_eq!(
        proof
            .verifiers
            .iter()
            .map(|c| (c.entity.as_str(), c.target.as_str()))
            .collect::<Vec<_>>(),
        [("operation.serve", "proofs/api.tla")]
    );
    assert!(md.contains("`proofs/api.tla` — operation.serve"));
}

#[test]
fn middleware_contract_batches_history_prospective_files_and_partial_warnings() {
    let repo = middleware_repo();
    let mut eng = engine(&repo);

    let batch = eng
        .edit_contracts(&[AUTH.to_owned(), "../outside".to_owned()])
        .unwrap();
    let batch_md = render::contract(&batch, false);
    assert!(
        batch_md.contains("\n\n---\n\n# Edit contract: ../outside\n") && batch_md.ends_with('\n')
    );

    let report = eng.history("invariant.valid_token", 0).unwrap();
    let hist = HistoryBatch {
        items: vec![
            HistoryBatchItem::Ok {
                target: "invariant.valid_token".into(),
                history: Box::new(report.clone()),
            },
            HistoryBatchItem::Error {
                target: "nope".into(),
                error: ItemError::new(ItemErrorCode::UnknownTarget, "No entity matches."),
            },
        ],
    };
    let hist_md = render::history(&hist, false);
    assert!(
        hist_md.starts_with(render::history::item(&report, false).trim_end())
            && hist_md.contains("decision.auth_tokens")
            && hist_md.ends_with("\n\n---\n\n# History: `nope`\n\n> No entity matches.\n")
    );
    let wire = serde_json::to_value(&hist).unwrap();
    assert_eq!(
        (
            &wire["items"][0]["history"]["entity"]["id"],
            &wire["items"][1]["error"]["code"]
        ),
        (&"valid_token".into(), &"unknown_target".into())
    );

    let (_, md) = scope_contract(&mut eng, AUTH);
    let (local, component) = md.split_once("## Its component").unwrap();
    assert!(
        ["compress", "csrf", "cache"]
            .iter()
            .all(|s| !local.contains(s))
    );
    assert!(
        component.contains("src/middleware/compress/index.test.ts")
            && component.contains("src/middleware/jwt/jwt.test.ts")
            && md.contains("child of `component.middleware`")
            && md.contains("Reject invalid tokens.")
            && md.contains("Middleware honors ordering.")
            && md.matches("`component.adapter`").count() == 1
    );
    assert!(
        scope_contract(&mut eng, HMAC)
            .1
            .contains("(does not exist yet)")
    );

    repo.write_fixture(
        r#"
            //- .ael/broken/bad.k
            ael.Component("broken") { unknown_field = true }
        "#,
    );
    let (_, partial) = scope_contract(&mut engine(&repo), AUTH);
    assert!(
        partial.starts_with(
            "> Warning: partial spec compilation; rules from unhealthy directories may be missing."
        ) && partial.contains("component.auth_middleware")
    );
}
