use ael_engine::session::DepthAdvisory;
use ael_engine::{CheckOptions, Engine, EngineConfig};
use ael_testkit::TestRepo;

#[test]
fn interval_like_config_values_prompt_review_at_each_use_without_changing_strict() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("ranges", &[]).spec(
        "system.k",
        r#"import ael
import ael.ref

ael.Component("pool") { title = "Pool", statement = "Runs jobs." }
ael.Config(ref.component("pool"), "size") {
    title = "Workers", statement = "Select the worker count."
    values = ["1", "2-128"], default = "1"
}
ael.Config(ref.component("pool"), "mode") {
    title = "Mode", statement = "Select the scheduling policy."
    values = ["v1-rc2", "2026-04", "x86-64", "hot", "-1"]
}
ael.Operation(ref.component("pool"), "run") {
    title = "Run", statement = "Run a job."
    when = [
        ael.ConfigGate { config = ref.component("pool").config("mode"), any_of = ["hot"] }
        ael.ConfigGate { config = ref.component("pool").config("size"), any_of = ["2-128"] }
    ]
}
ael.Constraint("workers") {
    category = "resource", title = "Workers", statement = "Workers can read the queue."
    scope = [ref.component("pool")]
    when = [ael.ConfigGate { config = ref.component("pool").config("size"), any_of = ["1", "2-128"] }]
}
ael.Config(ref.component("pool"), "ports") {
    title = "Port span", statement = "Accepts a single literal span."
}
ael.Operation(ref.component("pool"), "listen") {
    title = "Listen", statement = "Start the listener."
    when = [ael.ConfigGate { config = ref.component("pool").config("ports"), any_of = ["3..=8"] }]
}
"#,
    );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    let strict = CheckOptions {
        strict: true,
        ..Default::default()
    };
    let plain = engine.check(&strict).unwrap();
    assert!(plain.passed(), "{plain:?}");
    assert!(!plain.render_text().contains("depth/config-range"));
    let report = engine
        .check(&CheckOptions {
            depth: true,
            ..strict
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let text = report.render_text();
    let json = serde_json::to_value(report).unwrap();
    let advice = json["depth"].as_array().unwrap();
    assert_eq!(advice.len(), 2, "{text}");
    assert!(
        advice
            .iter()
            .all(|finding| finding["kind"] == "config_range")
    );
    let workers = advice.iter().find(|f| f["value"] == "2-128").unwrap();
    assert_eq!(workers["config"]["id"], "pool::size");
    let locations = workers["locations"].as_array().unwrap();
    assert_eq!(locations.len(), 3);
    for location in [
        "config.pool::size.values[1]",
        "operation.pool::run.when[1].any_of[0]",
        "constraint.workers.when[0].any_of[1]",
    ] {
        assert!(locations.iter().any(|entry| entry == location));
        assert_eq!(text.matches(location).count(), 1, "{text}");
    }
    assert!(
        text.contains("operation.pool::listen.when[0].any_of[0]"),
        "{text}"
    );
    assert_eq!(text.matches("exact strings").count(), 1, "{text}");
}

#[test]
fn depth_pairs_a_sole_file_purpose_with_the_qualified_promise_it_is_meant_to_test() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("claims", &[])
        .write("tests/read.tcl", "test read {}")
        .write("tests/write.tcl", "test write {}")
        .write("tests/latency.rs", "#[test] fn measure_read() {}")
        .spec(
            "system.k",
            r#"import ael
import ael.ref
import ael.impl

ael.Component("store") { title = "Store", statement = "Keeps entries." }
ael.Operation(ref.component("store"), "save") {
    title = "Store", statement = "Saves an entry."
    preserves = [ref.invariant("durable")]
}
ael.Operation(ref.component("store"), "get") {
    title = "Read", statement = "Reads an entry."
    satisfies = [ref.requirement("latency")]
}
ael.Config(ref.component("store"), "mode") {
    title = "Mode", statement = "Controls sync.", values = ["fast", "safe"]
}
ael.Assumption("power") {
    title = "Power", statement = "Completed syncs survive power loss."
    if_broken = "The journal can lose data."
}
ael.Invariant("durable") {
    title = "Receipts", statement = "New entries survive a restart."
    description = "Retries return the original receipt."
    scope = [ref.component("store")]
    when = [ael.ConfigGate { config = ref.component("store").config("mode"), any_of = ["safe"] }]
    assumes = [ref.assumption("power")]
}
impl.Bind(ref.invariant("durable")) {
    verified_by = [
        impl.file("tests/write.tcl", purpose = "Checks the receipt ID.")
        impl.file("tests/write.tcl", purpose = "Reads the entry after writing it.")
    ]
}
ael.Measure("delay") {
    title = "Latency", statement = "Time to read one entry.", unit = "ms"
    scope = [ref.component("store")]
}
impl.Bind(ref.measure("delay")) { verified_by = [impl.symbol("measure_read", "tests/latency.rs")] }
ael.Requirement("latency") {
    title = "Read delay", statement = "A read completes within the latency budget."
    bounds = [ael.Bound { measure = ref.measure("delay"), op = "<=", limit = 20, workload = "warm cache" }]
}
impl.Bind(ref.requirement("latency")) {
    verified_by = [impl.file("tests/read.tcl", purpose = "Checks the returned value.")]
}
"#,
        );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.lock().unwrap();
    let strict = CheckOptions {
        strict: true,
        ..Default::default()
    };
    let plain = engine.check(&strict).unwrap();
    assert!(plain.passed(), "{plain:?}");
    assert!(!plain.render_text().contains("Checks the receipt ID."));
    let report = engine
        .check(&CheckOptions {
            depth: true,
            ..strict
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let text = report.render_depth(false, true);
    let json = serde_json::to_value(report).unwrap();
    let advice = json["depth"].as_array().unwrap();
    assert_eq!(advice.len(), 2, "{text}");
    let write = advice
        .iter()
        .find(|a| a["file"] == "tests/write.tcl")
        .unwrap();
    assert_eq!(write["sole"], 1);
    assert_eq!(write["missing_purpose"], serde_json::json!([]));
    let claim = &write["claims"][0];
    assert_eq!(claim["entity"]["id"], "durable");
    assert_eq!(claim["purposes"].as_array().unwrap().len(), 2);
    assert_eq!(claim["when"][0]["any_of"][0], "safe");
    assert_eq!(claim["assumes"][0]["id"], "power");
    for detail in [
        "invariant.durable",
        "New entries survive a restart.",
        "Retries return the original receipt.",
        "component.store",
        "config.store::mode",
        "safe",
        "assumption.power",
        "Checks the receipt ID.",
        "Reads the entry after writing it.",
        "requirement.latency",
        "A read completes within the latency budget.",
        "measure.delay",
        "<= 20 ms (warm cache)",
        "Checks the returned value.",
    ] {
        assert_eq!(text.matches(detail).count(), 1, "{detail}\n{text}");
    }
}

#[test]
fn review_pairs_the_only_test_file_with_the_operations_own_conditions_and_outcomes() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("jobs", &[])
        .write("tests/queue.tcl", "test read {}")
        .spec(
            "system.k",
            r#"import ael
import ael.ref
import ael.impl

ael.Component("jobs") { title = "Jobs", statement = "Runs submitted jobs." }
ael.Config(ref.component("jobs"), "mode") {
    title = "Mode", statement = "Controls admission.", values = ["open", "closed"]
}
ael.Operation(ref.component("jobs"), "submit") {
    title = "Submit", statement = "Requests a slot."
    when = [ael.ConfigGate { config = ref.component("jobs").config("mode"), any_of = ["open"] }]
    pre = ["Supply a unique key."]
    post = ["An idle worker accepts the job.", "A busy worker queues it."]
    errors = { Duplicate = "The original job stays queued.", Full = "Retry later." }
}
impl.Bind(ref.component("jobs").operation("submit")) {
    verified_by = [impl.file("tests/queue.tcl", purpose = "Reads a pending job by key.")]
}
ael.Operation(ref.component("jobs"), "cancel") {
    title = "Cancel", statement = "Withdraws a pending job."
    errors = { Started = "A running job continues." }
}
impl.Bind(ref.component("jobs").operation("cancel")) {
    verified_by = [impl.file("tests/queue.tcl")]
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
    let text = report.render_depth(false, true);
    let json = serde_json::to_value(report).unwrap();
    let advice = json["depth"].as_array().unwrap();
    assert_eq!(advice.len(), 1, "{text}");
    assert_eq!(advice[0]["file"], "tests/queue.tcl");
    assert_eq!(advice[0]["sole"], 2);
    let claims = advice[0]["claims"].as_array().unwrap();
    assert_eq!(claims.len(), 2, "{text}");
    let cancel = claims
        .iter()
        .find(|c| c["entity"]["id"] == "jobs::cancel")
        .unwrap();
    assert_eq!(cancel["purposes"], serde_json::json!([]));
    assert_eq!(
        advice[0]["missing_purpose"],
        serde_json::json!([cancel["entity"]])
    );
    assert_eq!(cancel["errors"]["Started"], "A running job continues.");
    let claim = claims
        .iter()
        .find(|c| c["entity"]["id"] == "jobs::submit")
        .unwrap();
    assert_eq!(claim["when"][0]["any_of"][0], "open");
    assert_eq!(claim["pre"][0], "Supply a unique key.");
    assert_eq!(claim["post"].as_array().unwrap().len(), 2);
    assert_eq!(
        claim["errors"]["Duplicate"],
        "The original job stays queued."
    );
    assert_eq!(claim["errors"]["Full"], "Retry later.");
    assert_eq!(claim["purposes"][0], "Reads a pending job by key.");
    for detail in [
        "operation.jobs::cancel",
        "Withdraws a pending job.",
        "A running job continues.",
        "missing purpose",
        "operation.jobs::submit",
        "config.jobs::mode",
        "Supply a unique key.",
        "An idle worker accepts the job.",
        "A busy worker queues it.",
        "The original job stays queued.",
        "Retry later.",
        "Reads a pending job by key.",
    ] {
        assert_eq!(text.matches(detail).count(), 1, "{detail}\n{text}");
    }
}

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
        shared_file @ DepthAdvisory::FileVerifier {
            file,
            entities,
            sole,
            missing_purpose,
            ..
        },
    ] = depth.as_slice()
    else {
        panic!("unexpected advice: {depth:?}");
    };
    assert_eq!(entity.to_string(), "config.store::size");
    assert_eq!(file, "tests/shared.tcl");
    assert_eq!((*entities, *sole), (2, 1));
    assert_eq!(missing_purpose, &["component.store".parse().unwrap()]);

    // Both targets contribute to the count, even though only one needs a purpose.
    let text = report.render_text();
    let shared = text.lines().find(|line| line.contains(file)).unwrap();
    for target in ["component.store", "operation.store::write"] {
        assert_eq!(shared.matches(target).count(), 1, "{text}");
    }
    assert!(!text.contains("tests/other.tcl"), "{text}");
    let evidence = serde_json::to_value(shared_file).unwrap();
    assert_eq!(
        evidence["also_cited_by"],
        serde_json::json!([{ "kind": "operation", "id": "store::write" }])
    );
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
    spec.push_str(
        r#"
ael.Component("auditor") { title = "Auditor", statement = "Audits both paths." }
impl.Bind(ref.component("auditor")) {
    verified_by = [impl.file("shared.tcl", purpose = "Checks the audit entry.")]
}
"#,
    );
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
    let (summary, _) = text.split_once("[advisory]").unwrap();
    assert!(summary.contains("10 unreferenced settings"), "{summary}");
    assert!(summary.contains("12 test files"), "{summary}");
    assert!(summary.contains(".depth") && summary.contains("--json"));
    assert_eq!(text.matches("ael inspect <id>").count(), 1, "{text}");
    assert_eq!(text.matches("set_at").count(), 1, "{text}");
    assert!(
        text.lines()
            .any(|line| line.contains("set_at") && line.contains("boot")),
        "{text}"
    );
    let plain = engine
        .check(&CheckOptions::default())
        .unwrap()
        .render_text();
    assert!(!plain.contains("ael inspect <id>"), "{plain}");
    for i in 0..10 {
        assert!(text.contains(&format!("case{i}.tcl")), "{text}");
        assert!(text.contains(&format!("config.case{i}::limit")), "{text}");
    }
    let shared = text
        .lines()
        .find(|line| line.contains("shared.tcl"))
        .unwrap();
    let explained = text
        .lines()
        .find(|line| line.contains("explained.tcl"))
        .unwrap();
    for id in ["reader", "writer", "auditor"] {
        assert_eq!(
            shared.matches(&format!("component.{id}")).count(),
            1,
            "{text}"
        );
    }
    for id in ["reader", "writer"] {
        assert!(
            explained.contains(&format!("operation.{id}::run")),
            "{text}"
        );
    }
    let payload = serde_json::to_value(report).unwrap();
    assert_eq!(payload["depth"].as_array().unwrap().len(), 22);
    let evidence = payload["depth"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["file"] == "explained.tcl")
        .unwrap();
    assert_eq!(
        evidence["sole_for"],
        serde_json::json!([
            { "kind": "operation", "id": "reader::run" },
            { "kind": "operation", "id": "writer::run" },
        ])
    );
}

#[test]
fn scoped_draft_shows_feedback_before_unowned_files_without_losing_errors() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("src/other.rs", "pub fn unrelated() {}")
        .write("src/another.rs", "pub fn elsewhere() {}")
        .spec(
            "system.k",
            r#"import ael
ael.Component("store") { title = "Store", statement = "Runs flush_buffer." }
"#,
        );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let options = CheckOptions {
        depth: true,
        ..Default::default()
    };
    let report = engine.check(&options).unwrap();
    assert!(!report.passed());
    assert_eq!(report.error_count(), 2);
    let text = report.render_depth(true, false);
    let (review, files) = text.split_once("[ERROR]").unwrap();
    assert!(review.contains("store.statement: flush_buffer"), "{text}");
    for path in ["src/other.rs", "src/another.rs"] {
        assert!(files.contains(path), "{text}");
    }
    assert_eq!(files.matches("doc: ael doc bind/unowned-file").count(), 1);
    let plain = engine.check(&CheckOptions::default()).unwrap();
    assert_eq!(plain.error_count(), report.error_count());
    assert!(!plain.render_text().contains("flush_buffer"));
}

#[test]
fn review_includes_relationship_and_binding_prose_but_skips_anchor_targets() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .write("src/lib.rs", "pub fn update_cache() {}")
        .write("tests/read_cache.tcl", "test hits {}")
        .spec(
            "system.k",
            r#"import ael
import ael.ref
import ael.impl
ael.Component("api") {
    title = "API", statement = "Reads account balances."
    runtime = "Runs inside process_pool."
    uses = [ael.Use(ref.component("store")) { purpose = "Reads balance_cache." }]
    forbids = [ael.Forbid(ref.component("ui")) { reason = "Bypasses render_page." }]
}
ael.Component("ui") { title = "UI", statement = "Shows balances." }
ael.Component("store") { title = "Store", statement = "Stores balances." }
ael.State(ref.component("store"), "balances") {
    title = "Balances", statement = "Caches account balances.", form = "cache"
    invalidation = "Refreshed by update_cache."
    consistency = "Reads the last committed_version."
}
ael.Interface("snapshot") {
    title = "Snapshot", statement = "Exchanges balances.", mechanism = "format"
    compatibility = "Retains old_format."
    delivery = "Calls send_bytes."
}
impl.Bind(ref.component("store")) {
    owns = [impl.glob("src/lib.rs", purpose = "Routes read_requests.")]
    code = [impl.symbol("update_cache", purpose = "Called from sync_balances.")]
    verified_by = [impl.file("tests/read_cache.tcl", purpose = "Checks cache_hits.")]
}
"#,
        );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .check(&CheckOptions {
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let fields = report
        .evaluated()
        .unwrap()
        .depth
        .as_ref()
        .unwrap()
        .iter()
        .filter_map(|finding| match finding {
            DepthAdvisory::SymbolInProse { field, symbols, .. } => {
                Some((field.as_str(), symbols.join(", ")))
            }
            _ => None,
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(
        fields,
        [
            ("runtime", "process_pool"),
            ("impl.Bind.owns[src/lib.rs].purpose", "read_requests"),
            (
                "impl.Bind.code[symbol:update_cache].purpose",
                "sync_balances"
            ),
            (
                "impl.Bind.verified_by[file:tests/read_cache.tcl].purpose",
                "cache_hits"
            ),
            ("uses[0].purpose", "balance_cache"),
            ("forbids[0].reason", "render_page"),
            ("invalidation", "update_cache"),
            ("consistency", "committed_version"),
            ("compatibility", "old_format"),
            ("delivery", "send_bytes"),
        ]
        .into_iter()
        .map(|(field, name)| (field, name.to_owned()))
        .collect()
    );
}

#[test]
fn migration_prose_and_waiver_reasons_are_reviewed_without_scanning_references() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("migration", &[])
        .write("store.c", "void copyBalance(void) {}\n")
        .spec(
            "system.k",
            r#"import ael
import ael.ref
import ael.impl
ael.Component("old_store") { title = "Store", statement = "Keeps balances." }
impl.Bind(ref.component("old_store")) { owns = [impl.glob("store.c")] }
ael.Component("billing_api") {
    title = "Billing", statement = "Reads account balances."
    uses = [ref.component("old_store")]
    forbids = [ref.component("old_store")]
}
"#,
        )
        .spec(
            "changes/move_billing.k",
            r#"import ael.change
import ael.ref
change.Change("move_billing") {
    title = "Remove read_balance"
    statement = "Switch from get_total to current_total."
    description = "Keep copyBalance until the transfer finishes."
    rationale = "balance_cache may lag behind the ledger."
    motivated_by = [ref.component("old_store")]
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("billing_api")]
            reason = "The last customer still needs the old_reader."
        }
    ]
}
"#,
        );
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .check(&CheckOptions {
            strict: true,
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let text = report.render_depth(true, false);
    let payload = serde_json::to_value(report).unwrap();
    let findings = payload["depth"].as_array().unwrap();
    assert_eq!(findings.len(), 5, "{text}");
    for (field, symbols) in [
        ("title", vec!["read_balance"]),
        ("statement", vec!["get_total", "current_total"]),
        ("description", vec!["copyBalance"]),
        ("rationale", vec!["balance_cache"]),
        ("waivers[0].reason", vec!["old_reader"]),
    ] {
        let item = findings.iter().find(|f| f["field"] == field).unwrap();
        assert_eq!(item["change"], "change.move_billing");
        assert_eq!(item["symbols"], serde_json::json!(symbols));
        let row = format!("move_billing.{field}: {}", symbols.join(", "));
        assert_eq!(text.matches(&row).count(), 1, "{text}");
    }
    assert_eq!(text.matches("motivated_by, deprecates").count(), 1);
}

#[test]
fn nested_extension_prose_is_reviewed_without_treating_structured_values_as_prose() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "ext/records.k",
            r#"import ael

schema Stage:
    kind: "file_write" | "flush_buffer"
    recovery: str

schema Store[slug: str](ael.Component):
    id = slug
    subtype = "record_store"
    stages: [Stage]
    executor: str
"#,
        )
        .spec(
            "system.k",
            r#"import ext

ext.Store("store") {
    title = "Store", statement = "Publishes a record."
    executor = "io_thread", runtime = "in_process"
    stages = [
        {kind = "file_write", recovery = "Keep the old record."}
        {kind = "flush_buffer", recovery = "Set error_flag and return."}
    ]
}
"#,
        );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .check(&CheckOptions {
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let Some([DepthAdvisory::SymbolInProse { field, symbols, .. }]) =
        report.evaluated().unwrap().depth.as_deref()
    else {
        panic!("{}", report.render_text());
    };
    assert_eq!(field, "stages[1].recovery");
    assert_eq!(symbols, &["error_flag"]);
}

#[test]
fn prose_review_distinguishes_explicit_calls_from_ordinary_words_and_notation() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("calls", &[])
        .write("queue.c", "void dispatch(int n) {}\nvoid flush(void) {}\n")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("queue") {
    title = "Queue"
    statement = "A flush may dispatch a batch in O(n) time."
}
impl.Bind(ref.component("queue")) { owns = [impl.glob("queue.c")] }
ael.Operation(ref.component("queue"), "submit") {
    title = "Submit a batch"
    statement = "Calls dispatch(count) — flush() then flush() and spool.ready()."
    description = "See write(2). Accepts item(s) up to max(bytes, limit)."
    post = ["Checks isEmpty() before retry_count"]
}
"#,
        );
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .check(&CheckOptions {
            strict: true,
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{report:?}");
    let payload = serde_json::to_value(&report).unwrap();
    let fields = payload["depth"].as_array().unwrap();
    assert_eq!(fields.len(), 2, "{}", report.render_text());
    assert_eq!(fields[0]["field"], "statement");
    assert_eq!(
        fields[0]["symbols"],
        serde_json::json!(["dispatch", "flush", "spool.ready"])
    );
    assert_eq!(fields[1]["field"], "post[0]");
    assert_eq!(
        fields[1]["symbols"],
        serde_json::json!(["isEmpty", "retry_count"])
    );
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
    let text = report.render_depth(true, false);
    assert_eq!(text.matches("depth/symbol-in-prose").count(), 2, "{text}");
    let (summary, _) = text.split_once("[advisory]").unwrap();
    assert!(summary.contains("7 prose fields"), "{summary}");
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
    assert_eq!(findings.len(), 8, "{text}");
    assert!(
        findings
            .iter()
            .any(|a| a["reason"] == "prose_only_operation")
    );
    let purpose = findings
        .iter()
        .find(|f| f["field"] == "impl.Bind.owns[store.c].purpose")
        .unwrap();
    assert_eq!(purpose["symbols"], serde_json::json!(["flushBuffer"]));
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

#[test]
fn public_contract_types_are_role_specific_and_member_access_stays_visible() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("store", &[])
        .write(
            "store.rs",
            "pub struct PublicRecord;\nstruct PrivateRecord;\n",
        )
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref
ael.Component("store") { title = "Store", statement = "Stores records." }
impl.Bind(ref.component("store")) { owns = [impl.glob("store.rs")] }
ael.Interface("reader") {
    title = "Reader", mechanism = "api"
    statement = "Returns PublicRecord from PrivateRecord using PublicRecord.key."
}
ael.Operation(ref.component("store"), "read") {
    title = "Read", statement = "Reads a record."
    post = ["Returns PublicRecord."]
}
"#,
        );
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .check(&CheckOptions {
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{}", report.render_text());
    let json = serde_json::to_value(report).unwrap();
    let hits = |field: &str| {
        json["depth"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["kind"] == "symbol_in_prose" && a["field"] == field)
            .unwrap()
    };
    assert_eq!(
        hits("statement")["symbols"],
        serde_json::json!(["PrivateRecord", "PublicRecord.key"])
    );
    assert_eq!(
        hits("post[0]")["symbols"],
        serde_json::json!(["PublicRecord"])
    );
}

#[test]
fn lowercase_functions_need_code_context_in_prose() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("store", &[])
        .write(
            "store.c",
            "void without(void) {}\nvoid sdsrange(void) {}\nvoid flush(void) {}\nvoid dispatch(void) {}\n",
        )
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref
ael.Component("store") {
    title = "Store"
    statement = "A flush may dispatch without calling sdsrange."
    description = "Use `sdsrange` to trim the buffer."
    rationale = "Calls sdsrange() on retry."
}
impl.Bind(ref.component("store")) { owns = [impl.glob("store.c")] }
"#,
        );
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .check(&CheckOptions {
            depth: true,
            ..Default::default()
        })
        .unwrap();
    assert!(report.passed(), "{}", report.render_text());
    let json = serde_json::to_value(report).unwrap();
    let hits = json["depth"].as_array().unwrap();
    assert_eq!(hits.len(), 2, "{hits:?}");
    for (hit, field) in hits.iter().zip(["description", "rationale"]) {
        assert_eq!(hit["field"], field);
        assert_eq!(hit["symbols"], serde_json::json!(["sdsrange"]));
        assert_eq!(hit["confidence"], "indexed");
    }
}

#[test]
fn universal_review_distinguishes_literals_from_behavior() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("store", &[]);
    let draft = r#"import ael
import ael.ref
ael.Component("store") { title = "Store", statement = "Stores data." }
ael.Operation(ref.component("store"), "save") {
    title = "Save", statement = "Writes data."
    post = [
        "Select 'always' for durability."
        "Select appendfsync=always."
        "Select `every` or \"unconditionally\"."
        "Always flushes."
        "The 'always' policy always syncs before returning."
        "Every write is recorded."
        "Flushes unconditionally."
    ]
}
"#;
    let review = |source: &str| {
        repo.spec("system.k", source);
        let report = Engine::new(EngineConfig::new(repo.root()))
            .unwrap()
            .check(&CheckOptions {
                depth: true,
                ..Default::default()
            })
            .unwrap();
        assert!(report.passed(), "{}", report.render_text());
        report
            .evaluated()
            .unwrap()
            .depth
            .as_ref()
            .unwrap()
            .iter()
            .filter_map(|a| match a {
                DepthAdvisory::UnqualifiedUniversal { field, .. } => Some(field.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(review(draft), ["post[3]", "post[4]", "post[5]", "post[6]"]);
    let settings = r#"
ael.Config(ref.component("store"), "mode") {
    title = "Mode", statement = "Selects a sync policy.", values = ["always", "no"]
}
ael.Config(ref.component("store"), "interval") {
    title = "Interval", statement = "Selects a write interval."
}
ael.Operation(ref.component("store"), "notify") {
    title = "Notify", statement = "Announces changes."
    when = [ael.ConfigGate { config = ref.component("store").config("interval"), any_of = ["every"] }]
}
"#;
    assert_eq!(review(&format!("{draft}{settings}")), ["post[6]"]);
}
