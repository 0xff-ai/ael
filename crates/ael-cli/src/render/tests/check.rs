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
fn check_banner_doc_hints_resolved_verifiers_and_pin_delta_rendering() {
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
        text.starts_with("ael check: ")
            && text.contains("verified by: 1/2 anchors resolved")
            && text.matches("Explain a rule with ael doc <rule>.").count() == 1
            && text.contains("fix: ")
            && text.contains("ask: ")
            && !text.contains("doc: ")
            && !text.contains("%)")
    );

    let frozen = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .check(&CheckOptions {
            base: Some(ael_engine::GitRev::head()),
            ..Default::default()
        })
        .unwrap();
    assert!(
        !frozen.is_readonly_spec_violation() && render::check(&frozen).starts_with("ael check: ")
    );

    let mut pin = ael_engine::PinReport {
        path: ".ael/ael.pins".into(),
        entities: 1,
        signatures: 2,
        verifiers: 3,
        labels: 4,
        delta: None,
    };
    let header =
        "ael pin: wrote .ael/ael.pins — 1 entities (2 signatures, 3 verifiers, 4 labels)\n";
    assert_eq!(render::pin(&pin, false), header);
    pin.delta = Some(Default::default());
    assert_eq!(
        render::pin(&pin, false),
        format!("{header}delta:     no changes\n")
    );
    pin.delta.as_mut().unwrap().items = (0..30).map(|i| format!("op_{i}: added")).collect();
    let preview = render::pin(&pin, true);
    assert!(preview.contains("would write .ael/ael.pins") && !preview.contains("... and"));
    assert_eq!(
        preview.lines().filter(|l| l.starts_with("  - ")).count(),
        30
    );
}
