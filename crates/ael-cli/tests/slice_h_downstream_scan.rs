use std::process::{Command, Output};

use ael_testkit::TestRepo;
use serde_json::Value;

fn run(repo: &TestRepo, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .args(args)
        .output()
        .unwrap()
}

fn json(repo: &TestRepo, args: &[&str]) -> Value {
    let output = run(repo, &[args, &["--json"]].concat());
    assert!(output.status.success(), "{args:?} {output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn files_page_matches_vet_ownership_and_excludes_ignored_files() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Core", statement = "Runs." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
"#,
        )
        .write("src/lib.rs", "pub fn run() {}")
        .write("other.rs", "pub fn other() {}")
        .write("src/skip.rs", "pub fn skip() {}")
        .write("src/data.txt", "asset");
    let manifest = std::fs::read_to_string(repo.root().join(".ael/kcl.mod")).unwrap();
    repo.spec(
        "kcl.mod",
        &format!("{manifest}\n[ael]\nignore = [\"src/skip.rs\"]\ntrack_assets = [\"**/*.txt\"]\n"),
    );
    let vet = json(&repo, &["vet"]);
    let page = json(
        &repo,
        &[
            "scan",
            "--section",
            "files",
            "--limit",
            "1",
            "--offset",
            "1",
        ],
    );
    assert_eq!(
        page["files"]["total"],
        vet["owned_files"].as_u64().unwrap() + vet["unowned_files"].as_u64().unwrap()
    );
    assert_eq!(page["files"]["total"], 3);
    let row = &page["files"]["items"][0];
    assert_eq!(row["file"], "src/data.txt");
    assert_eq!(row["components"][0], "core");
    assert_eq!(row["role"], "asset");
    assert_eq!(row["indexed"], false);
    assert!(
        page["files"]["next_command"]
            .as_str()
            .unwrap()
            .contains("--offset 2")
    );
    let scoped = json(
        &repo,
        &[
            "scan",
            "--section",
            "files",
            "--path",
            "src",
            "--limit",
            "0",
        ],
    );
    assert_eq!(scoped["files"]["total"], 2);
    assert_eq!(scoped["files"]["items"][1]["language"], "Rust");
    let bad = run(&repo, &["scan", "--section", "bogus"]);
    assert!(!bad.status.success());
    let error = String::from_utf8_lossy(&bad.stderr);
    assert!(
        error.contains("files") && error.contains("fidelity"),
        "{error}"
    );
}

#[test]
fn single_shortcuts_page_without_unrelated_tables_or_git() {
    let mut repo = TestRepo::new();
    for name in ["alpha", "beta"] {
        repo.write(
            &format!("src/{name}.rs"),
            &format!("pub fn {name}() {{}}\n#[test] fn check_{name}() {{}}"),
        );
    }
    repo.commit("initial");
    for section in ["tests", "symbols"] {
        let shortcut = json(
            &repo,
            &[
                "scan",
                &format!("--{section}"),
                "--offset",
                "1",
                "--limit",
                "1",
            ],
        );
        let explicit = json(
            &repo,
            &[
                "scan",
                "--section",
                section,
                "--offset",
                "1",
                "--limit",
                "1",
            ],
        );
        assert_eq!(shortcut, explicit);
        assert_eq!(explicit[section]["items"].as_array().unwrap().len(), 1);
        assert_eq!(explicit["git"]["git_available"], true);
        assert_eq!(explicit["git"]["disabled"], false);
        assert_eq!(explicit["git"]["commits_scanned"], 0);
        assert_eq!(explicit["groups"]["total"], 0);
        assert_eq!(explicit["fidelity"]["partial"], false);
    }
    let overview = json(&repo, &["scan", "--symbols", "--tests"]);
    assert_eq!(overview["git"]["commits_scanned"], 1);
    assert_eq!(overview["symbols"]["total"], 2);
    assert_eq!(overview["tests"]["total"], 2);
}

#[test]
fn method_imports_are_leads_and_targets_round_trip() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .spec(
            "system.k",
            "import ael\nael.Component(\"core\") { title = \"Core\", statement = \"Runs.\" }",
        )
        .write(
            "src/hono-base.ts",
            "export class Hono { request() {} }\nexport function request() {}",
        )
        .write(
            "src/app.ts",
            "import { Hono } from './hono-base';\nnew Hono().request();",
        )
        .write(
            "src/other.ts",
            "import { request } from './hono-base';\nrequest();",
        );
    let canonical = "src/hono-base.ts#src::hono-base::Hono::request";
    for spelling in [
        "Hono::request",
        "src::hono-base::Hono::request",
        "src/hono-base.ts#Hono::request",
        canonical,
    ] {
        let refs = json(&repo, &["scan", "--refs", spelling]);
        assert_eq!(refs["target"]["canonical"], canonical, "{refs:#}");
        let incoming = &refs["incoming_production"];
        assert_eq!(incoming["total"], 1, "{refs:#}");
        assert_eq!(incoming["items"][0]["precision"], "enclosing_type");
        assert_eq!(refs["file_leads"]["items"][0]["file"], "src/other.ts");
        let contract = json(&repo, &["contract", spelling]);
        assert_eq!(contract["items"][0]["file"], canonical);
    }
    let direct = json(&repo, &["scan", "--refs", "src/hono-base.ts#request"]);
    assert_eq!(
        direct["incoming_production"]["items"][0]["precision"],
        "symbol"
    );
    repo.write("src/two.ts", "export class Hono { request() {} }");
    for args in [
        vec!["contract", "Hono::request"],
        vec!["scan", "--refs", "Hono::request"],
    ] {
        let out = run(&repo, &args);
        assert_eq!(out.status.code(), Some(2));
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            error.contains("src/two.ts#Hono::request")
                && error.contains("src/hono-base.ts#Hono::request"),
            "{error}"
        );
    }
}

fn governed_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .write("src/lib.rs", "pub fn alpha() {}\npub fn beta() {}\n#[test] fn check_both() {}\n")
        .spec("system.k", r#"import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Core", statement = "Runs." }
ael.Requirement("valid") { title = "Valid", statement = "Inputs stay valid." }
ael.Invariant("safe") { title = "Safe", statement = "State stays safe.", scope = [ref.component("core")] }
ael.Decision("guard") { title = "Guard", statement = "Guard every entry.", rationale = "Safety.", affects = [ref.component("core")] }
ael.Decision("validate") { title = "Validate", statement = "Validate on entry.", rationale = "Safety.", affects = [ref.requirement("valid")] }
ael.Operation(ref.component("core"), "alpha") {
    title = "Alpha"
    statement = "First operation."
    satisfies = [ref.requirement("valid")]
    preserves = [ref.invariant("safe")]
}
ael.Operation(ref.component("core"), "beta") {
    title = "Beta"
    statement = "Second operation."
    satisfies = [ref.requirement("valid")]
    preserves = [ref.invariant("safe")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("valid")) {
    verifiers = [impl.symbol("check_both")]
    gaps = [impl.Gap { reason = "Empty inputs are untested." }]
}
impl.Bind(ref.component("core").operation("alpha")) { code = [impl.symbol("alpha")] }
impl.Bind(ref.component("core").operation("beta")) { code = [impl.symbol("beta")] }
"#);
    repo.commit("governed");
    repo
}

fn markdown(repo: &TestRepo, args: &[&str]) -> String {
    let out = run(repo, args);
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn contracts_scope_siblings_and_share_claims_only_in_markdown() {
    let repo = governed_repo();
    let args = ["contract", "src/lib.rs#alpha", "src/lib.rs#beta"];
    let batch = json(&repo, &args);
    for (i, name) in ["alpha", "beta"].iter().enumerate() {
        let c = &batch["items"][i]["contract"];
        assert_eq!(c["operations"].as_object().unwrap().len(), 1);
        assert!(
            c["operations"]
                .get(format!("operation.core::{name}"))
                .is_some()
        );
        assert_eq!(c["requirements"][0]["entity"], "requirement.valid");
        assert_eq!(c["verifiers"][0]["target"], "check_both");
        assert_eq!(
            c["unverified_gaps"][0]["reason"],
            "Empty inputs are untested."
        );
    }
    let text = markdown(&repo, &args);
    for fact in [
        "Inputs stay valid.",
        "State stays safe.",
        "Guard every entry.",
        "Empty inputs are untested.",
        "check_both",
    ] {
        assert_eq!(text.matches(fact).count(), 1, "{text}");
    }
    assert!(text.find("Inputs stay valid.").unwrap() < text.find("# Edit contract").unwrap());
    assert!(
        text.contains("ael inspect --full ")
            && text.contains("operation.core::alpha operation.core::beta"),
        "{text}"
    );
    let single = markdown(&repo, &args[..2]);
    assert!(
        single.contains("Inputs stay valid.") && !single.contains("Second operation."),
        "{single}"
    );
}

#[test]
fn inspect_promotes_shared_claims_before_their_roots() {
    let repo = governed_repo();
    for mode in [vec![], vec!["--full"]] {
        let args = [
            vec!["inspect", "operation.core::alpha", "operation.core::beta"],
            mode,
        ]
        .concat();
        let text = markdown(&repo, &args);
        for fact in ["Inputs stay valid.", "State stays safe."] {
            assert_eq!(text.matches(fact).count(), 1, "{text}");
            assert!(
                text.find(fact).unwrap() < text.find("First operation.").unwrap(),
                "{text}"
            );
        }
        assert!(text.contains("Invariant `invariant.safe`"), "{text}");
        assert_eq!(
            text.contains("Inspect shared claims with"),
            !args.contains(&"--full"),
            "{text}"
        );
        assert!(text.contains("requirement.valid"), "{text}");
    }
}

#[test]
fn impact_reuses_the_changed_ledger_and_keeps_uncovered_paths_advisory() {
    let mut repo = governed_repo();
    repo.write(
        "src/lib.rs",
        "pub fn alpha() { println!(\"edited\"); }\npub fn beta() {}\n#[test] fn check_both() {}\n",
    )
    .write("loose.rs", "pub fn loose() {}");
    let vet = json(
        &repo,
        &[
            "vet",
            "--section",
            "obligations",
            "--changed",
            "--limit",
            "0",
        ],
    );
    let report = json(&repo, &["diff", "--impact", "--fail-on-breaking"]);
    let summary = &report["changed_obligations"];
    let rows = summary["touched"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["entity"]["id"] == "core::alpha"));
    assert!(!rows.iter().any(|r| r["entity"]["id"] == "core::beta"));
    assert_eq!(
        rows.len(),
        vet["obligations"]["total"].as_u64().unwrap() as usize
    );
    for expected in vet["obligations"]["items"].as_array().unwrap() {
        let row = rows
            .iter()
            .find(|r| r["entity"] == expected["entity"])
            .unwrap();
        assert_eq!(row["status"], expected["status"]);
        assert_eq!(row["evidence_precision"], expected["evidence_precision"]);
    }
    for count in ["status_counts", "precision_counts"] {
        assert_eq!(
            summary[count]
                .as_object()
                .unwrap()
                .values()
                .map(|n| n.as_u64().unwrap())
                .sum::<u64>(),
            rows.len() as u64
        );
    }
    assert_eq!(summary["uncovered_paths"], serde_json::json!(["loose.rs"]));
    let scoped = json(&repo, &["diff", "--impact", "--path", "src/lib.rs"]);
    assert_eq!(
        scoped["changed_obligations"]["uncovered_paths"],
        serde_json::json!([])
    );
    let rev = repo.commit("body and loose file");
    repo.write("src/lib.rs", "pub fn unrelated() {}");
    let committed = json(&repo, &["diff", "--impact", "--base", "HEAD~1", &rev]);
    assert_eq!(committed["changed_obligations"], *summary);
}

#[test]
fn baseline_delta_tracks_known_and_new_findings_for_incremental_checks() {
    let mut repo = governed_repo();
    repo.write("old.rs", "pub fn old() {}");
    repo.commit("preexisting failure");
    let strict_inc = run(&repo, &["check", "--strict", "--incremental", "--json"]);
    assert_eq!(strict_inc.status.code(), Some(0), "{strict_inc:?}");
    let report: Value = serde_json::from_slice(&strict_inc.stdout).unwrap();
    let delta = &report["baseline_delta"];
    assert_eq!(delta["new_errors"], 0);
    assert!(delta["known_errors"].as_u64().unwrap() >= 1);
    assert!(report["diagnostics"].as_array().unwrap().is_empty());

    repo.write("new.rs", "pub fn new() {}");
    let full = run(&repo, &["check", "--strict", "--base", "HEAD", "--json"]);
    let incremental = run(&repo, &["check", "--incremental", "--json"]);
    assert_eq!(full.status.code(), Some(1));
    assert_eq!(incremental.status.code(), Some(1));
    let full: Value = serde_json::from_slice(&full.stdout).unwrap();
    let new: Value = serde_json::from_slice(&incremental.stdout).unwrap();
    assert!(full.get("baseline_delta").is_none());
    assert!(full.get("incremental_base").is_none());
    assert!(full["diagnostics"].as_array().unwrap().len() >= 2);
    assert_eq!(new["baseline_delta"]["new_errors"], 1);
    assert_eq!(new["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(new["diagnostics"][0]["loc"]["file"], "new.rs");
}

#[test]
fn absolute_and_relative_hash_paths_share_the_same_repository_target() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .spec(
            "system.k",
            "import ael\nael.Component(\"core\") { title = \"Core\", statement = \"Runs.\" }",
        )
        .write("src/part#one.ts", "export function read() {}");
    let file = "src/part#one.ts";
    for path in [repo.root().join(file), "src/../src/part#one.ts".into()] {
        for suffix in ["", "#read"] {
            let query = format!("{}{suffix}", path.display());
            let refs = json(&repo, &["scan", "--refs", &query]);
            let contract = json(&repo, &["contract", &query]);
            assert_eq!(refs["target"]["file"], file);
            assert_eq!(
                refs["target"]["canonical"],
                contract["items"][0]["contract"]["canonical"]
            );
        }
    }
}

#[test]
fn shared_contract_wire_model_retains_the_resolved_declaration_and_rules() {
    let report = json(&governed_repo(), &["contract", "src/lib.rs#alpha"]);
    let batch: ael_model::views::EditContractBatch =
        serde_json::from_value(report.clone()).unwrap();
    assert_eq!(serde_json::to_value(batch).unwrap(), report);
}

#[test]
fn shortcuts_keep_manifest_grouping_and_partial_index_warnings() {
    let repo = TestRepo::new();
    repo.write("Cargo.toml", "[workspace]\nmembers = ['one', 'two']\n");
    for name in ["one", "two"] {
        repo.write(
            &format!("{name}/Cargo.toml"),
            &format!("[package]\nname = '{name}'\nversion = '0.1.0'\n"),
        )
        .write(&format!("{name}/src/lib.rs"), "pub fn example() {}");
    }
    repo.write("src/broken.rs", "pub fn broken( {");
    for flag in ["--symbols", "--tests"] {
        let report = json(&repo, &["scan", flag]);
        assert_eq!(report["group_by"], "unit");
        assert!(markdown(&repo, &["scan", flag]).contains("Partial index"));
        let bad = run(&repo, &["scan", "--section", "files", flag]);
        assert_eq!(bad.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&bad.stderr).contains(flag));
    }
}

#[test]
fn git_sections_explain_disabled_history_even_when_empty() {
    let repo = TestRepo::new();
    for section in ["hotspots", "cochange", "groups"] {
        let text = markdown(&repo, &["scan", "--git-window", "0", "--section", section]);
        assert!(text.contains("**Git:** disabled"), "{text}");
    }
}

#[test]
fn tracked_test_assets_retain_indexed_role_without_a_compiled_spec() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .write("tests/read.rs", "#[test] fn reads() {}");
    let manifest = std::fs::read_to_string(repo.root().join(".ael/kcl.mod")).unwrap();
    repo.spec(
        "kcl.mod",
        &format!("{manifest}\n[ael]\ntrack_assets = ['tests/**']\n"),
    );
    let files = json(&repo, &["scan", "--section", "files"]);
    let row = &files["files"]["items"][0];
    assert_eq!(row["file"], "tests/read.rs");
    assert_eq!(row["role"], "test");
    assert_eq!(row["indexed"], true);
}

#[test]
fn private_names_and_indexed_dot_targets_are_symbols_unless_a_path_exists() {
    use ael_engine::TargetSpec;
    for name in ["#private", "Hono::#private", "Hono.#private"] {
        assert_eq!(
            TargetSpec::parse(name, |_| false),
            TargetSpec::Symbol(name.into())
        );
    }
    assert_eq!(
        TargetSpec::parse("Hono.#private", |s| s == "Hono."),
        TargetSpec::FileSymbol {
            file: "Hono.".into(),
            symbol: "private".into()
        }
    );
    let repo = governed_repo();
    repo.write("src/hono.ts", "export class Hono { request() {} }");
    let refs = json(&repo, &["scan", "--refs", "Hono.request"]);
    let contract = json(&repo, &["contract", "Hono.request", "future.rs"]);
    assert_eq!(
        refs["target"]["canonical"],
        "src/hono.ts#src::hono::Hono::request"
    );
    assert_eq!(
        contract["items"][0]["contract"]["canonical"],
        refs["target"]["canonical"]
    );
    assert_eq!(contract["items"][1]["contract"]["exists"], false);
    repo.write("Hono.request", "literal");
    assert_eq!(
        json(&repo, &["contract", "Hono.request"])["items"][0]["contract"]["canonical"],
        "Hono.request"
    );
}

#[test]
fn rootless_contract_recognizes_normalized_literal_hash_paths() {
    use ael_engine::{BoundWorkspace, EditContractBatch, Engine, EngineConfig};
    let repo = TestRepo::new();
    repo.write("src/part#one.ts", "export class Hono {}");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.scan().unwrap();
    let graph = ael_model::Graph::default();
    let bound = BoundWorkspace::in_memory(&graph, engine.cached_index().unwrap());
    let result = EditContractBatch::for_targets(
        &bound,
        None,
        &["src/../src/part#one.ts".into()],
        &[],
        ael_model::views::CorpusStatus::Complete,
    );
    let batch = serde_json::to_value(result).unwrap();
    assert_eq!(
        batch["items"][0]["contract"]["canonical"],
        "src/part#one.ts"
    );
}

#[test]
fn method_imports_keep_namespace_fallbacks_and_separate_other_named_imports() {
    let repo = governed_repo();
    repo.write(
        "src/hono.ts",
        "export class Hono { request() {} } export class Other {}",
    );
    for file in ["app", "app.test"] {
        repo.write(&format!("src/{file}.ts"), "import * as api from './hono';\nimport { Other } from './hono';\nnew api.Hono().request();");
    }
    let report = json(&repo, &["scan", "--refs", "Hono::request"]);
    for group in ["incoming_production", "incoming_tests"] {
        assert_eq!(report[group]["total"], 1, "{report:#}");
        assert_eq!(report[group]["items"][0]["precision"], "file_fallback");
        assert_eq!(report[group]["items"][0]["line"], 1);
    }
    assert_eq!(report["file_leads"]["total"], 2);
    assert!(
        report["file_leads"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["line"] == 2)
    );
}

#[test]
fn whole_file_contracts_follow_requirements_and_batch_keeps_every_via() {
    let repo = governed_repo();
    let report = json(&repo, &["contract", "src/lib.rs"]);
    let contract = &report["items"][0]["contract"];
    assert_eq!(contract["requirements"][0]["entity"], "requirement.valid");
    assert_eq!(contract["verifiers"][0]["target"], "check_both");
    assert!(
        contract["decisions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["entity"] == "decision.validate")
    );
    let full = markdown(
        &repo,
        &["contract", "--full", "src/lib.rs#alpha", "src/lib.rs#beta"],
    );
    let rule = full
        .lines()
        .find(|line| line.contains("Inputs stay valid."))
        .unwrap();
    assert!(
        rule.contains("operation.core::alpha") && rule.contains("operation.core::beta"),
        "{rule}"
    );
    assert_eq!(full.matches("Inputs stay valid.").count(), 1);
    let batch = markdown(
        &repo,
        &["contract", "src/lib.rs#check_both", "src/lib.rs#beta"],
    );
    assert!(!batch.contains("No file-local bindings."), "{batch}");
}

#[test]
fn compact_inspect_chooses_scope_by_resolved_roots() {
    let repo = governed_repo();
    let matched = markdown(&repo, &["inspect", "operation.core::"]);
    assert_eq!(
        matched.matches("Inputs stay valid.").count(),
        1,
        "{matched}"
    );
    let one = markdown(&repo, &["inspect", "operation.core::alpha"]);
    let repeated = markdown(&repo, &["inspect", "operation.core::alpha", "alpha"]);
    assert_eq!(repeated, one);
}

fn touched_ids(repo: &TestRepo) -> Vec<String> {
    let report = json(repo, &["diff", "--impact"]);
    report["changed_obligations"]["touched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["entity"]["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn impact_pairs_renamed_paths_before_intersecting_symbol_lines() {
    let repo = governed_repo();
    repo.git(&["mv", "src/lib.rs", "src/moved.rs"]);
    let report = json(&repo, &["diff", "--impact"]);
    assert_eq!(report["files"][0]["status"], "renamed");
    assert!(
        report["changed_obligations"]["touched"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{report:#}"
    );
    let vet = json(&repo, &["vet", "--section", "obligations", "--changed"]);
    assert_eq!(vet["obligations"]["total"], 0);
    repo.write(
        "src/moved.rs",
        "pub fn alpha() { work(); }\npub fn beta() {}\n#[test] fn check_both() {}\n",
    );
    let ids = touched_ids(&repo);
    assert!(ids.iter().any(|id| id == "core::alpha"), "{ids:?}");
    assert!(!ids.iter().any(|id| id == "core::beta"), "{ids:?}");
}

#[test]
fn impact_seeds_only_the_edited_label_body_in_a_shared_file() {
    let mut repo = governed_repo();
    let spec = std::fs::read_to_string(repo.root().join(".ael/system.k")).unwrap();
    repo.spec(
        "system.k",
        &spec.replace("code = [impl.symbol(", "code = [impl.label("),
    );
    let source = "pub fn first() -> i32 {\n    // @ael-label alpha\n    1\n}\npub fn second() -> i32 {\n    // @ael-label beta\n    2\n}\n#[test] fn check_both() {}\n";
    repo.write("src/lib.rs", source);
    repo.commit("two labeled bodies");
    repo.write("src/lib.rs", &source.replace("    1", "    3"));
    let ids = touched_ids(&repo);
    assert!(ids.iter().any(|id| id == "core::alpha"), "{ids:?}");
    assert!(!ids.iter().any(|id| id == "core::beta"), "{ids:?}");
}

#[test]
fn impact_ignores_spec_line_shifts_but_keeps_statement_edits() {
    let repo = governed_repo();
    let spec = std::fs::read_to_string(repo.root().join(".ael/system.k")).unwrap();
    repo.spec("system.k", &format!("# Shift source lines\n{spec}"));
    assert!(touched_ids(&repo).is_empty());
    repo.spec(
        "system.k",
        &format!(
            "# Shift source lines\n{}",
            spec.replace("First operation.", "First updated.")
        ),
    );
    let ids = touched_ids(&repo);
    assert!(ids.iter().any(|id| id == "core::alpha"), "{ids:?}");
    assert!(!ids.iter().any(|id| id == "core::beta"), "{ids:?}");
}

#[test]
fn blocked_check_only_suggests_unfiltered_output_when_findings_were_suppressed() {
    let mut repo = governed_repo();
    repo.spec("broken.k", "broken = (\n");
    repo.commit("preexisting spec errors");
    for (flags, suppressed) in [
        (vec!["--base", "HEAD"], false),
        (vec!["--strict", "--incremental"], true),
        (vec!["--incremental"], true),
    ] {
        let out = run(&repo, &[&["check"][..], &flags].concat());
        assert_eq!(out.status.code(), Some(1));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("Code verification blocked"), "{text}");
        assert_eq!(
            text.contains("without `--incremental`"),
            suppressed,
            "{text}"
        );
    }
}

#[test]
fn task_queries_expand_requirements_without_reclassifying_local_evidence() {
    use ael_engine::{Engine, EngineConfig};
    let repo = governed_repo();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let paths = ["src/lib.rs".to_owned()];
    let local = serde_json::to_value(engine.edit_contracts(&paths).unwrap()).unwrap();
    let task =
        serde_json::to_value(engine.edit_contracts_with_symbols(&paths, &[]).unwrap()).unwrap();
    assert!(local["items"][0]["contract"].get("verifiers").is_none());
    assert_eq!(
        task["items"][0]["contract"]["verifiers"][0]["entity"],
        "requirement.valid"
    );
}

#[test]
fn whole_file_query_keeps_decisions_local_except_for_satisfied_claims() {
    use ael_testkit::middleware::{AUTH, middleware_repo};
    let report = json(&middleware_repo(), &["contract", AUTH]);
    let decisions = report["items"][0]["contract"]["decisions"]
        .as_array()
        .unwrap();
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    assert_eq!(decisions[0]["entity"], "decision.auth_tokens");
}

#[test]
fn diff_impact_markdown_deduplicates_component_obligations_and_importers_note() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("compact_impact", &[])
        .write(
            "Cargo.toml",
            "[package]\nname = \"compact_impact\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .write(
            "src/lib.rs",
            "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { 2 }\npub fn gamma() -> i32 { 3 }\n",
        )
        .spec(
            "system.k",
            &ael_testkit::kcl(r#"
ael.Component("core") { title = "Core", statement = "Core component." }
ael.Invariant("positive") { title = "Positive", statement = "Always positive.", scope = [ref.component("core")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.invariant("positive")) {
    gaps = [impl.Gap { reason = "Multi-sentence gap detail omitted from compact chains." }]
}
"#),
        );
    assert!(run(&repo, &["pin"]).status.success());
    repo.commit("initial");
    repo.write(
        "src/lib.rs",
        "pub fn alpha() -> i32 { 10 }\npub fn beta() -> i32 { 20 }\npub fn gamma() -> i32 { 30 }\n",
    );

    let out = run(&repo, &["diff", "--impact"]);
    assert!(out.status.success(), "{out:?}");
    let md = String::from_utf8_lossy(&out.stdout);
    assert!(
        md.contains("## Component scope obligations (2 unique)"),
        "{md}"
    );
    assert_eq!(md.matches("- `invariant.positive`:").count(), 1, "{md}");
    assert!(!md.contains("Multi-sentence gap detail omitted"), "{md}");
    assert_eq!(
        md.to_ascii_lowercase().matches("import-level only").count(),
        1,
        "{md}"
    );
    assert_eq!(md.matches("[unanchoredsymbol]").count(), 1, "{md}");
    assert!(md.contains("(3 symbols:"), "{md}");
}

#[test]
fn contract_markdown_keeps_default_compact_and_expands_purposes_under_full() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("compact_contract", &[])
        .write(
            "Cargo.toml",
            "[package]\nname = \"compact_contract\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n")
        .write(
            "tests/alpha.rs",
            "#[test]\nfn checks_alpha() { assert_eq!(1, 1); }\n#[test]\nfn checks_core() { assert_eq!(2, 2); }\n",
        )
        .spec(
            "system.k",
            &ael_testkit::kcl(r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "alpha") { title = "Alpha", statement = "Returns one." }
ael.Invariant("core_inv") { title = "Core inv", statement = "Core stays safe.", scope = [ref.component("core")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("alpha")) {
    code = [impl.symbol("alpha", file = "src/lib.rs")]
    verifiers = [impl.symbol("checks_alpha", file = "tests/alpha.rs", purpose = "Direct verifier purpose stays visible.")]
}
impl.Bind(ref.invariant("core_inv")) {
    verifiers = [impl.symbol("checks_core", file = "tests/alpha.rs", purpose = "Inherited verifier essay hidden by default.")]
    gaps = [impl.Gap { reason = "Inherited gap essay hidden on symbol query." }]
}
"#),
        );

    let compact = String::from_utf8(run(&repo, &["contract", "src/lib.rs#alpha"]).stdout).unwrap();
    let full =
        String::from_utf8(run(&repo, &["contract", "--full", "src/lib.rs#alpha"]).stdout).unwrap();
    assert!(
        compact.contains("Direct verifier purpose stays visible."),
        "{compact}"
    );
    assert!(
        !compact.contains("Inherited verifier essay hidden by default."),
        "{compact}"
    );
    assert!(
        !compact.contains("Inherited gap essay hidden on symbol query."),
        "{compact}"
    );
    assert!(compact.contains("(import-level only)"), "{compact}");
    assert!(
        full.contains("Inherited verifier essay hidden by default."),
        "{full}"
    );
    assert!(
        full.contains("Inherited gap essay hidden on symbol query."),
        "{full}"
    );
}
