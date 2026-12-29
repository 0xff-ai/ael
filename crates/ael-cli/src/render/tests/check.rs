use crate::render;
use ael_engine::{CheckOptions, ContextOptions, Engine, EngineConfig, ShowQuery};
use ael_testkit::TestRepo;

#[test]
fn partial_reports_warn_and_keep_healthy_entities() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("repo", &[]).write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("healthy") { title = "Fixture", statement = "Healthy component." }

            //- .ael/broken/bad.k
            ael.Component("broken") { unknown_field = true }
        "#,
    );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let target = "component.healthy";
    for rendered in [
        render::show(&engine.show(&ShowQuery::All).unwrap()),
        render::context(
            &engine
                .context(&[target.into()], &ContextOptions::default())
                .unwrap(),
        ),
        render::history::item(&engine.history(target, 0).unwrap(), false),
    ] {
        assert!(rendered.starts_with("> **Warning:**") && rendered.contains("`component.healthy`"));
    }
}

#[test]
fn check_reports_resolved_verifiers_and_actionable_guidance() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("core") { title = "Fixture", statement = "Core service.", binds = [impl.Bind {code = [impl.Glob("src/core/**")]}] }
                ael.Invariant("safe") {
                    category = "safety"
                    title = "Fixture"
                    statement = "Safety invariant."
                    scope = [ref.Component("core")]
                    binds = [impl.Bind {verifiers = [impl.Symbol("test_present"), impl.Symbol("test_missing")]}]
                }
                ael.Operation("run") {
                    owner = ref.Component("core")
                    title = "Fixture"
                    statement = "Run work."
                    preserves = [ref.Invariant("safe")]
                    binds = [impl.Bind {code = [impl.Symbol("run_work")]}]
                }

                //- src/core/mod.rs
                pub fn run_work() -> i32 { 1 }

                //- src/lib.rs
                pub mod core;

                //- tests/core_tests.rs
                #[test]
                fn test_present() {}
            "#,
        );
    repo.commit("baseline");

    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .check(&CheckOptions::default())
        .unwrap();
    assert!(!report.is_readonly_spec_violation());
    let eval = report.evaluated().unwrap();
    assert_eq!((eval.resolved_verifiers, eval.total_verifiers), (1, 2));
    let text = render::check(&report);
    assert!(
        text.contains("1/2") && text.contains("test_missing"),
        "{text}"
    );
    assert!(
        text.contains("ael doc") && text.contains("fix:") && text.contains("ask:"),
        "{text}"
    );
}

#[test]
fn pin_preview_includes_every_change() {
    let mut pin = ael_engine::PinReport {
        path: ".ael/ael.pins".into(),
        entities: 1,
        signatures: 2,
        verifiers: 3,
        labels: 4,
        delta: Some(Default::default()),
    };
    pin.delta.as_mut().unwrap().items = (0..30).map(|i| format!("op_{i}: added")).collect();
    let preview = render::pin(&pin, true);
    for change in pin.delta.unwrap().items {
        assert_eq!(preview.matches(&change).count(), 1, "{preview}");
    }
}
