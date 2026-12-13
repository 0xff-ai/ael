use ael_engine::session::DepthAdvisory;
use ael_engine::{CheckOptions, Engine, EngineConfig};
use ael_testkit::TestRepo;

#[test]
fn drafting_feedback_distinguishes_unused_settings_and_shared_test_evidence() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("tests/shared.tcl", "test shared {}")
        .write("tests/other.tcl", "test other {}")
        .spec(
            "system.k",
            r#"import ael
import ael.ref
import ael.impl

ael.Component("store") { title = "Store", statement = "Stores entries." }
ael.Config(ref.component("store"), "sync") { title = "Sync", statement = "Controls writes." }
ael.Config(ref.component("store"), "size") { title = "Size", statement = "Limits entries." }
ael.Operation(ref.component("store"), "write") {
    title = "Write", statement = "Commits an entry."
    when = [ael.ConfigGate { config = ref.component("store").config("sync"), any_of = ["yes"] }]
}
impl.Bind(ref.component("store")) {
    verified_by = [impl.file("tests/shared.tcl")]
}
impl.Bind(ref.component("store").operation("write")) {
    verified_by = [
        impl.file("tests/shared.tcl", purpose = "Rejects invalid entries.")
        impl.file("tests/other.tcl", purpose = "Exercises sync failure.")
    ]
}
"#,
        );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    let report = engine
        .check(&CheckOptions {
            strict: true,
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let depth = report.evaluated().unwrap().depth.as_ref().unwrap();
    let [
        DepthAdvisory::UnreferencedConfig { entity },
        DepthAdvisory::FileVerifier {
            file,
            entities,
            sole,
            missing_purpose,
        },
    ] = depth.as_slice()
    else {
        panic!("unexpected advice: {depth:?}");
    };
    assert_eq!(entity.to_string(), "config.store::size");
    assert_eq!(file, "tests/shared.tcl");
    assert_eq!((*entities, *sole), (2, 1));
    assert_eq!(missing_purpose, &["component.store".parse().unwrap()]);
}

#[test]
fn drafting_summary_prioritizes_shared_evidence_and_keeps_all_details_in_json() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("shared.tcl", "test shared {}");
    let mut spec = String::from("import ael\nimport ael.ref\nimport ael.impl\n");
    for i in 0..10 {
        repo.write(&format!("case{i}.tcl"), "test case {}");
        spec.push_str(&format!(
            r#"
ael.Component("case{i}") {{ title = "Case", statement = "Runs case {i}." }}
impl.Bind(ref.component("case{i}")) {{ verified_by = [impl.file("case{i}.tcl")] }}
"#
        ));
    }
    for id in ["reader", "writer"] {
        spec.push_str(&format!(
            r#"
ael.Component("{id}") {{ title = "Shared", statement = "Handles {id}." }}
impl.Bind(ref.component("{id}")) {{
    verified_by = [impl.file("shared.tcl", purpose = "Checks {id} ordering.")]
}}
"#
        ));
    }
    repo.spec("system.k", &spec);
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .check(&CheckOptions {
            depth: true,
            ..Default::default()
        })
        .unwrap();
    let text = report.render_text();
    assert!(
        text.contains("shared.tcl") && text.contains("--json"),
        "{text}"
    );
    assert!(!text.contains("case9.tcl"), "{text}");
    let payload = serde_json::to_value(report).unwrap();
    assert_eq!(payload["depth"].as_array().unwrap().len(), 11);
}
