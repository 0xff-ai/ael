use std::path::PathBuf;

use ael_engine::sarif::{render_check_sarif, render_check_sarif_string};
use ael_engine::{
    CheckOptions, CheckOutcome, CheckReport, Engine, EngineConfig, GitRev, rules_reference,
};
use ael_model::{Rule, SourceLoc};
use ael_testkit::TestRepo;
use serde_json::Value;

const RATIONALE: &str = "Middleware should run on every host.";

fn workspace() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Constraint("portable_core") {
    category = "platform"
    title = "Fixture", statement = "The core uses only portable types."
    scope = [ref.component("middleware")]
}
ael.Component("middleware") {
    title = "Fixture", statement = "Portable middleware."
    forbids = [ref.component("adapter")]
}
ael.Component("adapter") { title = "Fixture", statement = "Platform adapter." }
ael.Decision("adapter_boundary") {
    title = "Fixture", statement = "Host types stay in adapters."
    rationale = "Middleware should run on every host."
    motivated_by = [ref.constraint("portable_core")]
    governs = [ref.component("adapter")]
}
impl.Bind(ref.component("middleware")) { owns = [impl.glob("src/middleware.ts")] }
impl.Bind(ref.component("adapter")) { owns = [impl.glob("src/adapter.ts")] }
"#,
        )
        .write("src/middleware.ts", "export function auth() {}\n")
        .write("src/adapter.ts", "export function adapt() {}\n");
    repo.commit("initial architecture");
    repo
}

fn check(repo: &TestRepo, options: &CheckOptions) -> CheckReport {
    Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .check(options)
        .unwrap()
}

fn validate(report: &CheckReport, repo: &TestRepo) -> Value {
    let sarif = render_check_sarif(report);
    assert_eq!(
        sarif["$schema"],
        "https://json.schemastore.org/sarif-2.1.0.json"
    );
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(sarif["runs"].as_array().unwrap().len(), 1);
    let run = &sarif["runs"][0];
    let driver = &run["tool"]["driver"];
    assert_eq!(driver["name"], "ael");
    assert_eq!(driver["version"], env!("CARGO_PKG_VERSION"));
    assert!(
        driver["informationUri"]
            .as_str()
            .unwrap()
            .starts_with("https://")
    );
    let rules = driver["rules"].as_array().unwrap();
    let docs = rules_reference(None).unwrap();
    for rule in rules {
        let doc = docs
            .rules
            .iter()
            .find(|doc| rule["id"] == doc.slug)
            .unwrap();
        assert!(
            !rule["shortDescription"]["text"]
                .as_str()
                .unwrap()
                .is_empty()
        );
        assert!(!rule["fullDescription"]["text"].as_str().unwrap().is_empty());
        assert!(
            rule["help"]["text"]
                .as_str()
                .unwrap()
                .contains(&doc.fix_in_code)
        );
        assert_eq!(
            rule["defaultConfiguration"]["level"],
            serde_json::to_value(doc.severity).unwrap()
        );
    }

    let results = run["results"].as_array().unwrap();
    assert_eq!(results.len(), report.diagnostics().len());
    for (result, diagnostic) in results.iter().zip(report.diagnostics()) {
        assert_eq!(result["ruleId"], diagnostic.rule.as_str());
        assert_eq!(
            rules
                .iter()
                .filter(|rule| rule["id"] == result["ruleId"])
                .count(),
            1
        );
        assert_eq!(
            result["level"],
            serde_json::to_value(diagnostic.severity).unwrap()
        );
        let hash = result["partialFingerprints"]["primaryLocationLineHash"]
            .as_str()
            .unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
        if let Some(locations) = result.get("locations") {
            for location in locations.as_array().unwrap() {
                let uri = location["physicalLocation"]["artifactLocation"]["uri"]
                    .as_str()
                    .unwrap();
                assert!(!uri.starts_with('/'));
                assert!(!uri.contains(['\\', ':']));
                assert!(
                    uri.split('/')
                        .all(|segment| !matches!(segment, "" | "." | ".."))
                );
            }
        }
    }

    // Both renderings are the same document; only the pretty one carries newlines and neither
    // may leak the host checkout path.
    let compact = render_check_sarif_string(report, false).unwrap();
    let pretty = render_check_sarif_string(report, true).unwrap();
    for rendered in [&compact, &pretty] {
        assert_eq!(serde_json::from_str::<Value>(rendered).unwrap(), sarif);
        assert!(!rendered.contains(repo.root().to_str().unwrap()));
    }
    assert!(!compact.contains('\n') && pretty.contains('\n'));
    sarif
}

#[test]
fn sarif_evaluated_clean() {
    let repo = workspace();
    let report = check(&repo, &CheckOptions::default());
    assert!(matches!(report.outcome, CheckOutcome::Evaluated(_)));
    assert!(report.diagnostics().is_empty(), "{}", report.render_text());
    validate(&report, &repo);
}

#[test]
fn sarif_forbidden_dep_preserves_guidance_and_fingerprint_across_commits() {
    let mut repo = workspace();
    let check_import = |repo: &TestRepo, line| {
        let report = check(repo, &CheckOptions::default());
        let sarif = validate(&report, repo);
        let result = sarif["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["ruleId"] == Rule::ArchForbiddenDep.as_str())
            .unwrap_or_else(|| panic!("{}", report.render_text()));
        let diagnostic = report
            .diagnostics()
            .iter()
            .find(|d| d.rule == Rule::ArchForbiddenDep)
            .unwrap();
        let physical = &result["locations"][0]["physicalLocation"];
        assert_eq!(physical["artifactLocation"]["uri"], "src/middleware.ts");
        assert_eq!(physical["region"]["startLine"], line);
        let message = result["message"]["text"].as_str().unwrap();
        for text in [&diagnostic.message, &diagnostic.fix_in_code] {
            assert!(message.contains(text), "{message}");
        }
        assert!(message.contains(RATIONALE), "{message}");
        let props = &result["properties"];
        assert_eq!(
            props["entity"],
            serde_json::to_value(&diagnostic.entity).unwrap()
        );
        assert_eq!(props["fix_in_code"], diagnostic.fix_in_code);
        assert_eq!(props["escalate_hint"], diagnostic.escalate_hint);
        assert_eq!(props["doc"], "ael doc arch/forbidden-dep");
        assert_eq!(
            props["governing_decisions"],
            serde_json::to_value(&diagnostic.governing_decisions).unwrap()
        );
        result["partialFingerprints"]["primaryLocationLineHash"].clone()
    };

    let import = "import './adapter';\nexport function auth() {}\n";
    repo.write("src/middleware.ts", import);
    repo.commit("introduce forbidden dependency");
    let original = check_import(&repo, 1);
    repo.write("src/middleware.ts", &format!("// Header.\n\n{import}"));
    repo.commit("move the same import");
    assert_eq!(original, check_import(&repo, 3));
}

#[test]
fn sarif_readonly_spec_blocked() {
    let repo = workspace();
    repo.spec("kcl.mod", "[package\n");
    let report = check(
        &repo,
        &CheckOptions {
            base: Some(GitRev::head()),
            ..CheckOptions::default()
        },
    );
    assert!(matches!(
        report.outcome,
        CheckOutcome::ReadonlySpecBlocked { .. }
    ));
    let sarif = validate(&report, &repo);
    let result = &sarif["runs"][0]["results"][0];
    assert_eq!(result["ruleId"], "model/readonly-spec");
    assert_eq!(
        result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        ".ael/kcl.mod"
    );
}

#[test]
fn sarif_normalizes_and_encodes_local_paths_and_omits_host_paths() {
    let repo = workspace();
    let report = check(&repo, &CheckOptions::default());
    let make_report = |path: Option<PathBuf>| CheckReport {
        outcome: CheckOutcome::ReadonlySpecBlocked {
            diagnostics: vec![
                ael_model::Diagnostic::new(Rule::ModelReadonlySpec, "Spec changed.")
                    .with_loc(path.map(|file| SourceLoc { file, line: 12 }))
                    .enrich(Vec::new()),
            ],
        },
        ..report.clone()
    };
    let path = PathBuf::from(r".\src\.\file #é%.ts");
    let sarif = validate(&make_report(Some(path)), &repo);
    assert_eq!(
        sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "src/file%20%23%C3%A9%25.ts"
    );

    for path in [
        None,
        Some(repo.root().join("host.ts")),
        Some(PathBuf::from(r"C:\runner\host.ts")),
        Some(PathBuf::from(r"\\server\runner\host.ts")),
        Some(PathBuf::from("../host.ts")),
    ] {
        let sarif = validate(&make_report(path), &repo);
        let result = &sarif["runs"][0]["results"][0];
        assert!(result.get("locations").is_none(), "{result}");
        assert!(!result.to_string().contains("host.ts"));
    }
}

#[test]
fn sarif_fingerprint_is_the_finding_identity_used_by_only_new() {
    let repo = workspace();
    let report = check(&repo, &CheckOptions::default());
    let fingerprint = |line: u64| {
        let message = format!(
            "`middleware` imports `adapter`, re-exported at `src/index.ts:{line}` from `src/adapter.ts`"
        );
        let report = CheckReport {
            outcome: CheckOutcome::ReadonlySpecBlocked {
                diagnostics: vec![
                    ael_model::Diagnostic::new(Rule::ArchForbiddenDep, message)
                        .with_loc(Some(SourceLoc {
                            file: "src/middleware.ts".into(),
                            line,
                        }))
                        .enrich(Vec::new()),
                ],
            },
            ..report.clone()
        };
        render_check_sarif(&report)["runs"][0]["results"][0]["partialFingerprints"]
            ["primaryLocationLineHash"]
            .clone()
    };
    // A re-export that moves to another line is the same finding.
    assert_eq!(fingerprint(3), fingerprint(9));
}
