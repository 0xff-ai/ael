use super::*;

use ael_model::views::{ImportAvailability, ScopeLevel};
use ael_testkit::TestRepo;
use ael_testkit::middleware::{AUTH, AUTH_TEST, HMAC, middleware_repo};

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
fn contract_of_an_owned_file_scopes_component_rules_and_forbids() {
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

    // A forbid on a parent component is listed once, not once for each child.
    let jsx_targets: Vec<_> = contract
        .forbids
        .iter()
        .filter(|rule| rule.target.starts_with("component.jsx"))
        .map(|rule| rule.target.as_str())
        .collect();
    assert_eq!(jsx_targets, ["component.jsx"]);
}

#[test]
fn contract_test_file_lists_only_verifiers_in_that_file() {
    let repo = middleware_repo();
    let file = "src/utils/buffer.test.ts";
    repo.write(file, "test('checks buffer', () => {});\n")
        .write_fixture(
            r#"
                //- .ael/buffer.k
                ael.Invariant("buffer_size") {
                title = "Fixture", statement = "Buffer sizes are stable."
                scope = [ref.Component("middleware")]
                binds = [
                    impl.Bind {
                        verifiers = [
                            impl.Symbol("checks_buffer"),
                            impl.File("src/middleware/jwt/jwt.test.ts")
                        ]
                    }
                ]
                }
            "#,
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
        .write_fixture(
            r#"
                //- src/caller.ts
                export function caller() {}

                //- src/nested/other.ts
                export function other() {}

                //- .ael/system.k
                ael.Component("caller") {
                title = "Fixture", statement = "Call application services."
                forbids = [ref.Component("callee")]
                binds = [impl.Bind {code = [impl.Glob("src/*.ts")]}]
                }
                ael.Component("callee") { title = "Fixture", statement = "Provide an isolated service." }
            "#,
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
        .write_fixture(
            r#"
                //- src/queue.rs
                pub fn route() {}
                pub fn store() {}

                //- .ael/system.k
                ael.Component("queue") {
                    title = "Queue"
                    statement = "Accepts jobs."
                    binds = [
                        impl.Bind {
                            code = [impl.Glob("src/**"), impl.Symbol("route") {purpose = "Public entry point."}]
                        }
                    ]
                }
                ael.Requirement("ticket") {
                    title = "Submission receipt", statement = "Callers can track a submitted job."
                    binds = [impl.Bind {verifiers = [impl.File("tests/ticket.rs")]}]
                }
                ael.Operation("enqueue") {
                    owner = ref.Component("queue")
                    title = "Enqueue", statement = "Queue a job."
                    description = "Retries reuse the same ticket."
                    rationale = "Clients can lose a reply."
                    satisfies = [ref.Requirement("ticket")]
                    effects = { has = ["io", "blocking"], forbids = ["unsafe"] }
                    post = ["Return a ticket."]
                    binds = [
                        impl.Bind {
                            code = [
                                impl.Symbol("route") {purpose = "Read the job."}
                                impl.Symbol("route") {purpose = "Reject invalid tickets."}
                                impl.Symbol("store") {purpose = "Persist the job."}
                                impl.Symbol("store") {purpose = "Queue a job."}
                            ]
                        }
                    ]
                }
                ael.Operation("inspect") {
                    owner = ref.Component("queue")
                    title = "Inspect", statement = "Look up a ticket."
                    errors = { expired = "Request a new ticket." }
                    binds = [
                        impl.Bind {
                            code = [
                                impl.Symbol("route") {purpose = "Read the ticket."}
                                impl.File("src/queue.rs") {purpose = "Look up a ticket."}
                            ]
                        }
                    ]
                }
            "#,
        );
    let contract = scope_contract(&repo, "src/queue.rs");
    let [route, store] = contract.anchors.as_slice() else {
        panic!("one entry per symbol: {contract:?}");
    };
    let enqueue = "operation.enqueue";
    let inspect = "operation.inspect";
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
        .write_fixture(
            r#"
                //- src/queue.rs
                pub fn save() {
                    // @ael-label receipt
                    commit();
                }

                //- src/other.rs
                pub fn other() {
                    // @ael-label receipt
                    skip();
                }

                //- tests/queue.rs
                #[test] fn retry() {}

                //- .ael/system.k
                ael.Component("queue") {
                    title = "Queue"
                    statement = "Accepts jobs."
                    binds = [impl.Bind {code = [impl.Glob("src/queue.rs") {purpose = "Records job IDs."}]}]
                }
                ael.Component("other") { title = "Other", statement = "Serves reports.", binds = [impl.Bind {code = [impl.Glob("src/other.rs")]}] }
                ael.Operation("submit") {
                    owner = ref.Component("queue")
                    title = "Submit", statement = "Return the original ticket on retry."
                    preserves = [ref.Invariant("recoverable")]
                    binds = [
                        impl.Bind {
                            code = [impl.File("src/queue.rs") {purpose = "Records job IDs."}]
                            verifiers = [impl.File("tests/queue.rs") {purpose = "Resubmits a job."}]
                        }
                    ]
                }
                ael.Invariant("recoverable") {
                    title = "Recovery", statement = "Published tickets survive a restart."
                    scope = [ref.Operation("submit")]
                }
                ael.Operation("confirm") {
                    owner = ref.Component("queue")
                    title = "Confirm", statement = "Wait for commit."
                    binds = [impl.Bind {code = [impl.Label("receipt") {purpose = "Releases the receipt."}]}]
                }
            "#,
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
    assert!(entities.contains("operation.submit"));
    assert!(entities.contains("operation.confirm"));
    let contract = EditContract::for_path(&bound, None, "src/queue.rs").unwrap();
    assert!(contract.anchors.is_empty());
    assert_eq!(contract.operations.len(), 2);
    assert!(contract.also_in_scope.operations.is_empty());
    let [verifier] = contract.verifiers.as_slice() else {
        panic!("one direct test expected: {contract:?}");
    };
    assert_eq!(verifier.entity, "operation.submit");
    assert_eq!(verifier.target, "tests/queue.rs");
    let wire = serde_json::to_value(&contract).unwrap();
    assert_eq!(wire["invariants"][0]["scope"], "binding");
    let bindings = wire["code_bindings"].as_array().unwrap();
    assert_eq!(bindings.len(), 2);
    assert_eq!(bindings[0]["entity"], "operation.confirm");
    assert_eq!(bindings[0]["label"]["tag"], "receipt");
    assert_eq!(bindings[0]["label"]["line"], 2);
    assert_eq!(bindings[1]["entity"], "operation.submit");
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
        .write_fixture(
            r#"
                //- src/module.h
                int load(void);

                //- tests/abi.rs
                #[test] fn load_old_module() {}

                //- .ael/system.k
                ael.Component("modules") { title = "Modules", statement = "Runs extensions.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
                ael.Interface("abi") {
                    title = "ABI"
                    statement = "Loads modules."
                    mechanism = "plugin"
                    binds = [impl.Bind {code = [impl.File("src/module.h")]}]
                }
                ael.Invariant("stable") {
                    title = "Stable ABI", statement = "Older modules still load."
                    scope = [ref.Interface("abi"), ref.Component("modules")]
                    binds = [impl.Bind {verifiers = [impl.File("tests/abi.rs")]}]
                }
            "#,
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
        .write_fixture(
            r#"
                //- wire.txt
                v2

                //- tests/compat.rs
                #[test] fn read_old_data() {}

                //- .ael/system.k
                ael.Interface("format") {
                    title = "Format", statement = "Reads previous messages.", mechanism = "api"
                    binds = [impl.Bind {code = [impl.File("wire.txt")], verifiers = [impl.File("tests/compat.rs")]}]
                }
            "#,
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
    repo.with_kcl_mod("qualifications", &[]).write_fixture(
        r#"
            //- src/tasks.rs
            pub fn publish() {}
            pub fn confirm() {}

            //- src/other.rs
            pub fn list() {}

            //- tests/ids.rs
            #[test]
            fn rejects_duplicate() {}

            //- .ael/system.k
            ael.Component("tasks") {
                title = "Tasks", statement = "Queue jobs."
                preserves = [ref.Invariant("recoverable")]
                binds = [impl.Bind {code = [impl.Glob("src/**")]}]
            }
            schema Regime(ael.Regime):
                mode?: ["offline" | "local" | "remote"]
                confirm?: ["early" | "synced"]

            ael.Operation("publish") {
                owner = ref.Component("tasks")
                title = "Publish", statement = "Accept a job."
                preserves = [ref.Invariant("durable")]
                binds = [impl.Bind {code = [impl.Symbol("publish")]}]
            }
            ael.Operation("confirm") {
                owner = ref.Component("tasks")
                title = "Confirm", statement = "Confirm the job."
                preserves = [ref.Invariant("durable")]
                binds = [impl.Bind {code = [impl.Symbol("confirm")]}]
            }
            ael.Operation("deduplicate") {
                owner = ref.Component("tasks")
                title = "Deduplicate", statement = "Reject duplicate job IDs."
                preserves = [ref.Invariant("unique_ticket")]
            }
            ael.Invariant("unique_ticket") {
                title = "Tickets", statement = "Job IDs are unique."
                scope = [
                    ref.Operation("publish")
                    ref.Operation("deduplicate")
                ]
                binds = [impl.Bind {verifiers = [impl.File("tests/ids.rs")]}]
            }
            ael.Assumption("storage") {
                title = "Stable medium", statement = "The device honors a sync."
                status = "challenged", if_broken = "A confirmed job can disappear."
            }
            ael.Invariant("durable") {
                title = "Durable", statement = "Confirm only after sync."
                description = "A receipt alone never confirms a job."
                scope = [ref.Component("tasks")]
                holds_in = [Regime {confirm = ["synced"], mode = ["remote", "local"]}]
                assumes = [ref.Assumption("storage")]
            }
            ael.Invariant("recoverable") {
                title = "Recovery", statement = "Rebuild the queue on restart."
                scope = [ref.Component("tasks")]
                assumes = [ref.Assumption("storage")]
            }
            ael.Invariant("local_only") {
                title = "Local", statement = "Keep all jobs on this host."
                rationale = "The offline host cannot reach the broker."
                scope = [ref.Component("tasks")]
                holds_in = [Regime {mode = ["offline"]}]
            }
        "#,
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
        assert_eq!(
            durable["holds_in"],
            serde_json::json!([{ "confirm": ["synced"], "mode": ["local", "remote"] }])
        );
        assert_eq!(wire["invariants"][1]["holds_in"][0]["mode"][0], "offline");
        assert_eq!(wire["assumptions"][0]["status"], "challenged");
        if path == "src/tasks.rs" {
            let publish = &wire["operations"]["operation.publish"];
            let confirm = &wire["operations"]["operation.confirm"];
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
fn contract_separates_calls_and_interfaces_from_imports() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("compact_fidelity", &[])
        .write_fixture(
            r#"
                //- src/api.rs
                pub fn submit() {}

                //- src/storage.rs
                pub fn put() {}
                pub fn list() {}

                //- .ael/system.k
                ael.Interface("jobs") { title = "Jobs API", statement = "Stores jobs.", mechanism = "api" }
                ael.Component("storage") {
                    title = "Storage", statement = "Owns durable journal."
                    implements = [ref.Interface("jobs")]
                    binds = [impl.Bind {code = [impl.Glob("src/storage.rs")]}]
                }
                ael.State("journal") { owner = ref.Component("storage"), title = "Journal", access = "shared_read", statement = "Durable log.", guarantees = { durability = "Acknowledged jobs survive power loss.", isolation = "Readers see only complete jobs." } }
                ael.Operation("put") {
                    owner = ref.Component("storage")
                    title = "Put"
                    statement = "Append one job."
                    binds = [impl.Bind {code = [impl.Symbol("put")]}]
                }
                ael.Operation("list") {
                    owner = ref.Component("storage")
                    title = "List"
                    statement = "List jobs."
                    binds = [impl.Bind {code = [impl.Symbol("list")]}]
                }

                ael.Invariant("bounded_memory") {
                    title = "Bounded memory", statement = "Accepted writes stay within one allowance of the limit."
                    description = "Applies only while eviction is enabled."
                    scope = [ref.Component("api")]
                }
                ael.Component("api") {
                    title = "API", statement = "Accepts jobs."
                    preserves = [ref.Invariant("bounded_memory")]
                    uses = [ref.Component("storage"), ref.Interface("jobs", purpose = "Submits jobs.")]
                    binds = [impl.Bind {code = [impl.Glob("src/api.rs")]}]
                }
                ael.Operation("submit") {
                    owner = ref.Component("api")
                    title = "Submit", statement = "Submit a job."
                    calls = [ref.Operation("put")]
                    binds = [impl.Bind {code = [impl.Symbol("submit")]}]
                }
            "#,
        );

    for (source, expected) in [
        ("pub fn submit() {}", vec![]),
        ("use crate::storage::list;\npub fn submit() {}", vec![1]),
    ] {
        repo.write("src/api.rs", source);
        let contract = scope_contract(&repo, "src/api.rs");
        let wire = serde_json::to_value(contract).unwrap();
        assert_eq!(
            wire["uses"],
            serde_json::json!(["component.storage", "interface.jobs"])
        );
        // The import of `list` adds no called operation, and nothing reaches the interface edge.
        assert_eq!(
            wire["dependencies"],
            serde_json::json!([
                {
                    "from": "component.api",
                    "to": "component.storage",
                    "parts": {
                        "operation.put": { "declared_callers": ["operation.submit"] }
                    },
                    "observed_import_lines": expected,
                },
                {
                    "from": "component.api",
                    "to": "interface.jobs",
                    "purpose": "Submits jobs.",
                },
            ])
        );
    }
}

fn protection_and_symbol_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("protection", &[])
        .write_fixture(
            r#"
                //- src/lib.rs
                pub fn run() {}

                //- tests/whole.rs
                #[test] fn whole_case() {}

                //- tests/pinned.rs
                #[test] fn pinned_one() {}
                #[test] fn pinned_two() {}

                //- tests/unpinned.rs
                #[test] fn unpinned_case() {}

                //- .ael/system.k
                ael.Component("core") { title = "Core", statement = "Runs core work.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
                ael.Requirement("req_run") {
                    title = "Run"
                    statement = "Run executes safely."
                    binds = [impl.Bind {verifiers = [impl.Symbol("pinned_one")]}]
                }
                ael.Operation("run") {
                    owner = ref.Component("core")
                    title = "Run", statement = "Execute core work."
                    satisfies = [ref.Requirement("req_run")]
                    binds = [impl.Bind {code = [impl.Symbol("run")]}]
                }
                ael.Invariant("whole_a") {
                    title = "Whole A"
                    statement = "Check A."
                    scope = [ref.Component("core")]
                    binds = [impl.Bind {verifiers = [impl.File("tests/whole.rs")]}]
                }
                ael.Invariant("whole_b") {
                    title = "Whole B"
                    statement = "Check B."
                    scope = [ref.Component("core")]
                    binds = [impl.Bind {verifiers = [impl.File("tests/whole.rs")]}]
                }
                ael.Invariant("whole_c") {
                    title = "Whole C"
                    statement = "Check C."
                    scope = [ref.Component("core")]
                    binds = [impl.Bind {verifiers = [impl.File("tests/whole.rs")]}]
                }
                ael.Invariant("whole_d") {
                    title = "Whole D"
                    statement = "Check D."
                    scope = [ref.Component("core")]
                    binds = [impl.Bind {verifiers = [impl.File("tests/whole.rs")]}]
                }
                ael.Invariant("pinned") {
                    title = "Pinned"
                    statement = "Pinned check."
                    scope = [ref.Component("core")]
                    binds = [
                        impl.Bind {
                            verifiers = [
                                impl.Symbol("pinned_one")
                                impl.Symbol("pinned_two")
                            ]
                        }
                    ]
                }
            "#,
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
    assert_eq!(contract.verifiers[0].target, "pinned_one");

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
