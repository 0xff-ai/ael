use crate::render::{render_check_sarif, render_check_sarif_string};
use ael_engine::{CheckOutcome::*, *};
use ael_model::{Diagnostic, Rule::*, SourceLoc};
use ael_testkit::{TestRepo, kcl};
use serde_json::{Value, json};

const SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const FILE: &str = "src/middleware.ts";
const HASH: &str = "primaryLocationLineHash";

fn string(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn validate(report: &CheckReport, repo: &TestRepo) -> Vec<Value> {
    let sarif = render_check_sarif(report);
    assert_eq!(sarif["$schema"], SCHEMA);
    assert_eq!(sarif["version"], "2.1.0");
    let runs = sarif["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    let driver = &runs[0]["tool"]["driver"];
    assert_eq!(driver["name"], "ael");
    assert_eq!(driver["version"], env!("CARGO_PKG_VERSION"));
    assert!(string(&driver["informationUri"]).starts_with("https://"));
    let rules = driver["rules"].as_array().unwrap();
    let docs = rules_reference(None).unwrap();
    for rule in rules {
        let doc = docs.rules.iter().find(|d| rule["id"] == d.id).unwrap();
        for field in ["shortDescription", "fullDescription"] {
            assert!(!string(&rule[field]["text"]).is_empty());
        }
        assert!(string(&rule["help"]["text"]).contains(&doc.fix_in_code));
        assert_eq!(rule["defaultConfiguration"]["level"], json!(doc.severity));
    }
    let results = runs[0]["results"].as_array().unwrap();
    assert_eq!(results.len(), report.diagnostics().len());
    for (r, d) in results.iter().zip(report.diagnostics()) {
        assert_eq!(r["ruleId"], d.rule.as_str());
        let matching = rules.iter().filter(|rule| rule["id"] == r["ruleId"]);
        assert_eq!(matching.count(), 1);
        assert_eq!(r["level"], json!(d.severity));
        let hash = string(&r["partialFingerprints"][HASH]);
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        if let Some(locations) = r.get("locations") {
            for loc in locations.as_array().unwrap() {
                let uri = string(&loc["physicalLocation"]["artifactLocation"]["uri"]);
                assert!(!uri.contains(['\\', ':']));
                assert!(uri.split('/').all(|s| !matches!(s, "" | "." | "..")));
            }
        }
    }
    for pretty in [false, true] {
        let rendered = render_check_sarif_string(report, pretty).unwrap();
        assert_eq!(rendered.contains('\n'), pretty);
        assert_eq!(serde_json::from_str::<Value>(&rendered).unwrap(), sarif);
        assert!(!rendered.contains(repo.root().to_str().unwrap()));
    }
    results.clone()
}

#[test]
fn sarif_findings_across_commits() {
    let mut repo = TestRepo::new();
    let spec = kcl(r#"
            ael.Requirement("portable_core") { title="Core", statement="Every host runs the middleware." }
            ael.Component("middleware") {
                title="Middleware", statement="Portable."
                forbids=[ref.Component("adapter", per=ref.Requirement("portable_core"))]
                satisfies=[ref.Requirement("portable_core")]
                binds = [impl.Bind {code = [impl.Glob("src/middleware.ts")]}]
            }
            ael.Component("adapter") { title="Adapter", statement="Host.", binds = [impl.Bind {code = [impl.Glob("src/adapter.ts")]}] }
            ael.Decision("adapter_boundary") {
                title="Boundary", statement="Host types stay in adapters."
                rationale="Middleware should run on every host."
                motivated_by=[ref.Requirement("portable_core")], affects = [ref.Component("adapter")]
            }
        "#);
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", &spec)
        .write(FILE, "export function auth() {}\n")
        .write("src/adapter.ts", "export function adapt() {}\n");
    repo.commit("initial architecture");
    let engine = |r: &TestRepo| Engine::new(EngineConfig::new(r.root())).unwrap();
    let clean = engine(&repo).check(&Default::default()).unwrap();
    assert!(matches!(clean.outcome, Evaluated(_)));
    assert!(validate(&clean, &repo).is_empty());

    let [first, moved] = [("", 1), ("// Header.\n\n", 3)].map(|(prefix, line)| {
        let src = format!("{prefix}import './adapter';\nexport function auth() {{}}\n");
        repo.write(FILE, &src);
        repo.commit("forbidden import");
        let report = engine(&repo).check(&Default::default()).unwrap();
        let results = validate(&report, &repo);
        let mut pairs = results.iter().zip(report.diagnostics());
        let (r, d) = pairs.find(|(_, d)| d.rule == ArchForbiddenDep).unwrap();
        let loc = &r["locations"][0]["physicalLocation"];
        assert_eq!(loc["artifactLocation"]["uri"], FILE);
        assert_eq!(loc["region"]["startLine"], line);
        let text = string(&r["message"]["text"]);
        let rationale = "Middleware should run on every host.";
        for part in [d.message.as_str(), &d.fix_in_code, rationale] {
            assert!(text.contains(part), "{text}");
        }
        let props = &r["properties"];
        assert_eq!(props["entity"], json!(d.entity));
        assert_eq!(props["fix_in_code"], d.fix_in_code);
        assert_eq!(props["escalate_hint"], d.escalate_hint);
        assert_eq!(props["doc"], "ael doc arch/forbidden-dep");
        assert_eq!(props["governing_decisions"], json!(d.governing_decisions));
        r["partialFingerprints"][HASH].clone()
    });
    assert_eq!(first, moved);

    repo.spec("kcl.mod", "[package\n");
    let opts = CheckOptions {
        base: Some(GitRev::head()),
        ..Default::default()
    };
    let mut report = engine(&repo).check(&opts).unwrap();
    assert!(matches!(report.outcome, ReadonlySpecBlocked { .. }));
    let r = &validate(&report, &repo)[0];
    assert_eq!(r["ruleId"], "spec/readonly");
    let loc = &r["locations"][0]["physicalLocation"];
    assert_eq!(loc["artifactLocation"]["uri"], ".ael/kcl.mod");

    let mut result = |d: Diagnostic, path: Option<_>, line| {
        let loc = path.map(|file| SourceLoc { file, line });
        let diagnostics = vec![d.with_loc(loc).enrich(Vec::new())];
        report.outcome = ReadonlySpecBlocked { diagnostics };
        validate(&report, &repo).remove(0)
    };
    let mut readonly = |path| result(Diagnostic::new(SpecReadonly, "Spec changed."), path, 12);
    let windows = [r"C:\runner\host.ts", r"\\server\runner\host.ts"];
    let other = [None, Some(repo.path("host.ts")), Some("../host.ts".into())];
    for path in other.into_iter().chain(windows.map(|p| Some(p.into()))) {
        let r = readonly(path);
        assert!(r.get("locations").is_none());
        assert!(!r.to_string().contains("host.ts"));
    }
    let r = readonly(Some(r".\src\.\file #é%.ts".into()));
    let uri = &r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"];
    assert_eq!(uri, "src/file%20%23%C3%A9%25.ts");
    let [first, moved] = [3, 9].map(|line| {
        let msg = format!(
            "`middleware` imports `adapter`, re-exported at `src/index.ts:{line}` from `src/adapter.ts`"
        );
        let d = Diagnostic::new(ArchForbiddenDep, msg).with_detail(
            ael_model::DiagnosticDetail::ForbiddenImport {
                target: ael_model::EntityKey::new(ael_model::EntityKind::Component, "adapter"),
                reexport: Some(ael_model::ReexportHop {
                    file: "src/index.ts".into(),
                    line,
                    origin: "src/adapter.ts".into(),
                }),
                precedent: None,
            },
        );
        let r = result(d, Some(FILE.into()), line);
        r["partialFingerprints"][HASH].clone()
    });
    assert_eq!(first, moved);
}
