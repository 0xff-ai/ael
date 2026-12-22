use ael_engine::{ChallengeOptions, Engine, EngineConfig};

#[test]
fn challenge_suppresses_sole_file_evidence_only_for_purposed_non_ast_verifiers() {
    let repo = ael_testkit::TestRepo::non_git();
    repo.write("src/server.c", "void serve(void) {}\n")
        .write("tests/unit/expire.tcl", "test {active expiry} {}\n")
        .write("tests/unit/raw.tcl", "test {unexplained} {}\n")
        .write(
            "tests/unit/ast_suite.c",
            "void test_ast_suite(void) {}\n",
        )
        .with_kcl_mod("redis_like", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("server") {
    title = "Server"
    statement = "Serves commands."
}

ael.Invariant("purposed_tcl") {
    title = "Purposed Tcl"
    statement = "Expired keys disappear before reads."
    scope = [ref.component("server")]
}

ael.Invariant("unpurposed_tcl") {
    title = "Unpurposed Tcl"
    statement = "Replica DEL propagates on expiry."
    scope = [ref.component("server")]
}

ael.Invariant("purposed_c") {
    title = "Purposed C"
    statement = "C unit suite checks timer wheel bounds."
    scope = [ref.component("server")]
}

impl.Bind(ref.component("server")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.invariant("purposed_tcl")) {
    verifiers = [impl.file("tests/unit/expire.tcl", purpose = "Asserts GET returns nil after PEXPIRE elapses.")]
}

impl.Bind(ref.invariant("unpurposed_tcl")) {
    verifiers = [impl.file("tests/unit/raw.tcl")]
}

impl.Bind(ref.invariant("purposed_c")) {
    verifiers = [impl.file("tests/unit/ast_suite.c", purpose = "Runs all timer wheel assertions.")]
}
"#,
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).expect("engine");
    let report = engine
        .challenge(&ChallengeOptions {
            evidence: true,
            ..Default::default()
        })
        .expect("challenge");

    let rows = report.evidence.unwrap().items;
    let files: Vec<_> = rows
        .iter()
        .flat_map(|row| row.verifiers.iter().filter_map(|v| v.file.as_deref()))
        .collect();
    assert_eq!(files, ["tests/unit/ast_suite.c", "tests/unit/raw.tcl"]);
}

#[test]
fn ignored_test_imports_use_the_loaded_snapshot() {
    use ael_testkit::middleware::{AUTH, AUTH_TEST, middleware_repo};

    let repo = middleware_repo();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.edit_contracts(&[AUTH.into()]).unwrap();
    let index = engine.cached_index().unwrap();
    assert!(!index.contains_file(AUTH_TEST));
    let bound = ael_engine::BoundWorkspace::new(
        repo.root(),
        &engine.cached_workspace().unwrap().graph,
        index,
    );
    repo.write(AUTH_TEST, "export {};\n");

    let contract = ael_engine::EditContract::for_path(&bound, None, AUTH_TEST).unwrap();
    assert_eq!(contract.under_test, [AUTH]);
}
