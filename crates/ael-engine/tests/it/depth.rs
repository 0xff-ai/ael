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
fn drafting_reports_every_file_setting_and_missing_purpose_in_text_and_json() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("shared.tcl", "test shared {}")
        .write("explained.tcl", "test explained {}");
    let mut spec = String::from("import ael\nimport ael.ref\nimport ael.impl\n");
    for i in 0..10 {
        repo.write(&format!("case{i}.tcl"), "test case {}");
        spec.push_str(&format!(
            r#"
ael.Component("case{i}") {{ title = "Case", statement = "Runs case {i}." }}
ael.Config(ref.component("case{i}"), "limit") {{ title = "Limit", statement = "Limits entries." }}
impl.Bind(ref.component("case{i}")) {{ verified_by = [impl.file("case{i}.tcl")] }}
"#
        ));
    }
    for id in ["reader", "writer"] {
        spec.push_str(&format!(
            r#"
ael.Component("{id}") {{ title = "Shared", statement = "Handles {id}." }}
impl.Bind(ref.component("{id}")) {{
    verified_by = [impl.file("shared.tcl")]
}}
ael.Operation(ref.component("{id}"), "run") {{ title = "Run", statement = "Runs {id}." }}
impl.Bind(ref.component("{id}").operation("run")) {{
    verified_by = [impl.file("explained.tcl", purpose = "Checks {id} ordering.")]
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
    assert!(text.contains("explained.tcl"), "{text}");
    for i in 0..10 {
        assert!(text.contains(&format!("case{i}.tcl")), "{text}");
        assert!(text.contains(&format!("config.case{i}::limit")), "{text}");
    }
    let shared = text
        .lines()
        .find(|line| line.contains("shared.tcl"))
        .unwrap();
    for id in ["reader", "writer"] {
        assert!(shared.contains(&format!("component.{id}")), "{text}");
    }
    let payload = serde_json::to_value(report).unwrap();
    assert_eq!(payload["depth"].as_array().unwrap().len(), 22);
}

#[test]
fn drafting_groups_symbol_mentions_by_kind_and_preserves_every_field() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("store.c", "void flushBuffer(void) {}\nvoid append(void) {}\n")
        .spec("system.k", r#"import ael
import ael.impl
import ael.ref

ael.Component("store") { title = "Store", statement = "Uses flushBuffer for writes." }
impl.Bind(ref.component("store")) {
    owns = [impl.glob("store.c", "Calls flushBuffer.")]
}
ael.Operation(ref.component("store"), "append") {
    title = "Append"
    statement = "Clients append to the WAL."
    pre = ["Fill server.aof_buf."]
    post = ["Calls `flushBuffer` then flushBuffer again.", "Advances aof_current_size and aof_last_fsync."]
    errors = { Failed = "Stops in flushBuffer." }
}
ael.Operation(ref.component("store"), "save") {
    title = "Save"
    statement = "Runs flushBuffer."
}
"#);
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .check(&CheckOptions {
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let text = report.render_text();
    assert_eq!(text.matches("depth/symbol-in-prose").count(), 2, "{text}");
    assert!(
        text.contains("store::append.pre[0]: server.aof_buf"),
        "{text}"
    );
    assert!(
        text.contains("store::append.errors.Failed: flushBuffer"),
        "{text}"
    );
    assert!(
        text.contains("store::save.statement: flushBuffer"),
        "{text}"
    );
    let payload = serde_json::to_value(report).unwrap();
    let findings = payload["depth"].as_array().unwrap();
    assert_eq!(findings.len(), 6, "{text}");
    let post = findings.iter().find(|f| f["field"] == "post[0]").unwrap();
    assert_eq!(post["symbols"], serde_json::json!(["flushBuffer"]));
    let post = findings.iter().find(|f| f["field"] == "post[1]").unwrap();
    assert_eq!(
        post["symbols"],
        serde_json::json!(["aof_current_size", "aof_last_fsync"])
    );
    assert_eq!(text.matches("reads, writes").count(), 1);
    assert_eq!(text.matches("implements, consumes").count(), 1);
}
