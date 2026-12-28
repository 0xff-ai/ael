use crate::render;
use ael_engine::{CheckOptions, ContextOptions, Engine, EngineConfig, ShowQuery};
use ael_testkit::{TestRepo, kcl};

#[test]
fn partial_reports_warn_and_keep_healthy_entities() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            "import ael\nael.Component(\"healthy\") { title = \"Fixture\", statement = \"Healthy component.\" }\n",
        )
        .spec(
            "broken/bad.k",
            "import ael\nael.Component(\"broken\") { unknown_field = true }\n",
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
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("core") { title = "Fixture", statement = "Core service." }
ael.Invariant("safe") { category = "safety", title = "Fixture", statement = "Safety invariant.", scope = [ref.component("core")] }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run work.", preserves = [ref.invariant("safe")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run_work")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.symbol("test_present"), impl.symbol("test_missing")] }
"#),
        )
        .write("src/core/mod.rs", "pub fn run_work() -> i32 { 1 }\n")
        .write("src/lib.rs", "pub mod core;\n")
        .write("tests/core_tests.rs", "#[test]\nfn test_present() {}\n");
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
