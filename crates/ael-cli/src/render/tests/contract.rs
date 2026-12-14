use crate::render;
use ael_engine::{
    Engine, EngineConfig,
    contract::{EditContract, EditContractItem, FileKind, ItemError, ItemErrorCode},
    history::{HistoryBatch, HistoryBatchItem},
};
use ael_testkit::{
    TestRepo, kcl,
    middleware::{AUTH, HMAC, middleware_repo, scope_repo},
};

fn engine(repo: &TestRepo) -> Engine {
    Engine::new(EngineConfig::new(repo.root())).unwrap()
}

fn scope_contract(engine: &mut Engine, path: &str) -> (EditContract, String) {
    let batch = engine.edit_contracts(&[path.to_owned()]).unwrap();
    let markdown = render::contract(&batch, false);
    let [EditContractItem::Ok { contract, .. }]: [EditContractItem; 1] =
        batch.items.try_into().expect("one contract item")
    else {
        panic!("expected a successful contract");
    };
    (*contract, markdown)
}

#[test]
fn contract_verify_section_covers_file_component_and_unowned_scopes() {
    let repo = scope_repo();
    let mut engine = engine(&repo);

    // A file with its own verifier keeps it and skips the component fallback.
    let (contract, markdown) = scope_contract(&mut engine, "src/lib.rs");
    assert!(!contract.verifiers.is_empty(), "{contract:?}");
    assert!(contract.component_verifiers.is_empty(), "{contract:?}");
    assert!(
        !markdown.contains("Run the verifiers of its component"),
        "{markdown}"
    );

    // A file without one falls back to the component's verifiers.
    let (contract, markdown) = scope_contract(&mut engine, "src/helper.rs");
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
    let (contract, markdown) = scope_contract(&mut engine, "loose/free.rs");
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
    let (contract, markdown) = scope_contract(&mut engine(&repo), "src/helper.rs");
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
    let (proof, markdown) = scope_contract(&mut engine(&repo), "proofs/api.tla");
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
fn contract_batch_markdown_separates_success_and_error_items() {
    let repo = middleware_repo();
    let batch = engine(&repo)
        .edit_contracts(&[AUTH.to_owned(), "../outside".to_owned()])
        .unwrap();
    let markdown = render::contract(&batch, false);
    assert!(
        markdown.contains("\n\n---\n\n# Edit contract: ../outside\n"),
        "{markdown}"
    );
    assert!(markdown.ends_with('\n'));
}

#[test]
fn history_batch_renders_each_item_with_the_history_template() {
    let repo = middleware_repo();
    let report = engine(&repo).history("invariant.valid_token", 0).unwrap();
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
    let markdown = render::history(&batch, false);
    assert!(
        markdown.starts_with(render::history::item(&report, false).trim_end()),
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
fn contract_keeps_file_local_details_and_marks_prospective_files() {
    let repo = middleware_repo();
    let mut engine = engine(&repo);
    let (_, markdown) = scope_contract(&mut engine, AUTH);
    for sibling in ["compress", "csrf", "cache"] {
        assert!(!markdown.contains(sibling), "{markdown}");
    }
    assert!(
        markdown.contains("child of `component.middleware`"),
        "{markdown}"
    );
    assert!(markdown.contains("Reject invalid tokens."), "{markdown}");
    assert!(
        markdown.contains("Middleware honors ordering."),
        "{markdown}"
    );

    assert_eq!(markdown.matches("`component.adapter`").count(), 1);

    let (_, markdown) = scope_contract(&mut engine, HMAC);
    assert!(markdown.contains("(does not exist yet)"));
}

#[test]
fn partial_batch_warns_and_keeps_available_items() {
    let repo = middleware_repo();
    repo.spec(
        "broken/bad.k",
        "import ael\nael.Component(\"broken\") { unknown_field = true }\n",
    );
    let (_, markdown) = scope_contract(&mut engine(&repo), AUTH);
    assert!(markdown.starts_with(
        "> Warning: partial spec compilation; rules from unhealthy directories may be missing."
    ));
    assert!(markdown.contains("component.auth_middleware"));
}
