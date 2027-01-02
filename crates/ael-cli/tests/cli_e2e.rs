#[path = "support/http.rs"]
mod http;
mod support;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use ael_testkit::{AelCommand, CliOutput, DaemonGuard, TestRepo, ael, fixture_spec_dir};
use serde_json::{Value, json};

use http::{
    http_raw_request, http_raw_request_with_host, spawn_http_server, spawn_http_server_with,
};

const PORTABLE_SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "Portable fixture."
    binds = [impl.Bind {code = [impl.Glob("src/**")]}]
}

ael.Operation("tick") {
    owner = ref.Component("fixture")
    title = "Fixture", statement = "Run fixture tick."
    binds = [
        impl.Bind {
            code = [
                impl.File("src/lib.rs")
                impl.Symbol("tick")
            ]
        }
    ]
}
"#;

/// `PORTABLE_SYSTEM_K` with `verifiers` on the operation `tick`.
fn with_tick_verifiers(verifiers: &str) -> String {
    let code = "            code = [";
    assert!(PORTABLE_SYSTEM_K.contains(code));
    PORTABLE_SYSTEM_K.replace(
        code,
        &format!("            verifiers = [{verifiers}]\n{code}"),
    )
}

fn ael_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ael")
}

fn alternate_ael_binary() -> (tempfile::TempDir, std::path::PathBuf) {
    let original = Path::new(ael_bin());
    let dir = tempfile::tempdir_in(original.parent().unwrap()).unwrap();
    let binary = dir.path().join("ael");
    // The daemon ID includes the executable path. A hard link avoids writable executable
    // descriptors being inherited by parallel test children between fork and exec.
    fs::hard_link(original, &binary).unwrap();
    (dir, binary)
}

// The helpers below that return a raw `Command`, `Output` or `String` serve the tests that `.ael/`
// binds as verifiers, whose bodies are pinned, and the few that attach their own stdio. Other tests
// use `ael!` and `DaemonGuard`.

/// `ael` in `root`, run in process with no inherited `AEL_BASE`.
fn ael(root: &Path) -> Command {
    let mut command = Command::new(ael_bin());
    command
        .current_dir(root)
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE");
    command
}

/// `ael` in `root`, allowed to start or reuse the worktree daemon, with no inherited `AEL_BASE`.
fn ael_daemon(root: &Path) -> Command {
    let mut command = Command::new(ael_bin());
    command
        .current_dir(root)
        .env_remove("AEL_NO_DAEMON")
        .env_remove("AEL_BASE");
    command
}

fn run_ael(root: &Path, args: &[&str]) -> Output {
    ael(root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .args(args)
        .output()
        .expect("spawn ael")
}

fn ael_stdout(root: &Path, args: &[&str]) -> String {
    success_stdout(run_ael(root, args), args)
}

/// The stdout of `ael args`, which must have succeeded.
fn success_stdout(output: Output, args: &[&str]) -> String {
    assert!(
        output.status.success(),
        "{args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf8 stdout")
}

fn rust_package_repo(name: &str, edition: &str) -> TestRepo {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"{}\"\n",
            edition
        ),
    );
    repo
}

fn portable_repo() -> TestRepo {
    let mut repo = rust_package_repo("portable_fixture", "2024");
    repo.write("src/lib.rs", "pub fn tick() {}\n")
        .with_kcl_mod("portable_fixture", &[])
        .spec("system.k", PORTABLE_SYSTEM_K);
    ael!(&repo, "pin").ok();
    repo.commit("feat: portable fixture");
    repo
}

#[test]
fn version_works_outside_a_workspace() {
    let repo = TestRepo::non_git();
    assert_eq!(
        ael!(&repo, "--version").ok().stdout(),
        concat!("ael ", env!("CARGO_PKG_VERSION"), "\n")
    );
}

#[test]
fn check_sarif_preserves_the_verdict_and_reports_diagnostics() {
    let repo = portable_repo();
    let root = repo.root();
    let clean = ael!(root, "check", "--sarif").ok().into_stdout();
    assert_eq!(clean.lines().count(), 1);
    let clean: Value = serde_json::from_str(&clean).unwrap();
    assert_eq!(clean["version"], "2.1.0");
    assert_eq!(clean["runs"][0]["tool"]["driver"]["name"], "ael");
    assert_eq!(clean["runs"][0]["results"], json!([]));

    repo.write("loose/one.rs", "pub fn one() {}\n");
    let dirty = ael!(root, "check", "--sarif", "--pretty").exits(1);
    assert!(dirty.stdout().starts_with("{\n"));
    let dirty: Value = dirty.json();
    assert_eq!(dirty["version"], "2.1.0");
    let finding = &dirty["runs"][0]["results"][0];
    assert_eq!(finding["ruleId"], "bind/unbound-file");
    assert_eq!(
        finding["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "loose/one.rs"
    );

    repo.spec(
        "system.k",
        &PORTABLE_SYSTEM_K.replace("Portable fixture.", "Updated fixture."),
    );
    let blocked = ael!(root, "check", "--sarif").exits(3);
    let blocked: Value = blocked.json();
    assert_eq!(blocked["version"], "2.1.0");
    let mut rules: Vec<_> = blocked["runs"][0]["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["ruleId"].as_str().unwrap())
        .collect();
    rules.sort_unstable();
    assert_eq!(rules, ["bind/unbound-file", "spec/readonly"]);

    for conflicting in ["--json", "--ndjson"] {
        ael!(root, "check", "--sarif", conflicting).exits(2);
    }
    ael!(root, "check", "--pretty").exits(2);
    let out = ael!(root, "check", "--json", "--pretty").exits(3);
    assert!(out.stdout().starts_with("{\n"));
}

#[test]
fn diff_base_compile_error_leaves_no_clean_artifact() {
    let mut repo = portable_repo();
    repo.spec("broken.k", "invalid = [");
    repo.commit("broken base");
    repo.remove(".ael/broken.k");
    let out = ael!(
        &repo,
        "diff",
        "--base",
        "HEAD",
        "--pr-comment-out",
        "review.md",
        "--fail-on-breaking"
    )
    .exits(1);
    assert!(!out.stderr().is_empty());
    assert!(!repo.path("review.md").exists());
}

#[test]
fn diff_pr_comment_preserves_the_breaking_gate() {
    let repo = portable_repo();
    let root = repo.root();
    let marker = "<!-- ael-diff-comment -->";
    assert!(
        ael!(root, "diff", "--base", "HEAD", "--pr-comment")
            .ok()
            .stdout()
            .is_empty()
    );
    assert!(
        ael!(
            root,
            "diff",
            "--base",
            "HEAD",
            "--pr-comment",
            "--fail-on-breaking"
        )
        .ok()
        .stdout()
        .is_empty()
    );

    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("fixture") { title = "Fixture", statement = "Portable fixture.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
        "#,
    );
    assert!(
        ael!(root, "diff", "--base", "HEAD", "--pr-comment")
            .ok()
            .stdout()
            .starts_with(marker)
    );
    let out = ael!(
        root,
        "diff",
        "--base",
        "HEAD",
        "--pr-comment",
        "--fail-on-breaking"
    )
    .exits(1);
    assert!(out.stdout().starts_with(marker));
    ael!(root, "diff", "--base", "HEAD", "--pr-comment", "--json").exits(2);

    let target = "missing-dir/review.md";
    let unwritable = ael!(root, "diff", "--base", "HEAD", "--pr-comment-out", target).run();
    assert_ne!(unwritable.code(), 0, "{unwritable}");
    assert!(
        unwritable.stderr().contains("missing-dir/review.md"),
        "{unwritable}"
    );
}

#[test]
fn doc_commands_topic_renders_markdown_and_json() {
    let repo = TestRepo::non_git();
    let root = repo.root();

    let markdown = ael!(root, "doc", "commands").ok().into_stdout();
    assert!(markdown.starts_with("# Commands\n"), "{markdown}");
    assert!(markdown.contains("\n## `ael check`\n"), "{markdown}");
    assert!(markdown.contains("\n## Exit codes\n"), "{markdown}");

    let json: Value = ael!(root, "doc", "commands", "--json").ok().json();
    assert_eq!(json["topics"], json!(["commands"]));
    assert_eq!(json["sections"][0]["topic"], "commands");
    assert_eq!(json["sections"][0]["kind"], "commands");
    assert_eq!(
        json["sections"][0]["markdown"].as_str(),
        Some(markdown.as_str())
    );
}

#[test]
fn doc_command_works_outside_git_in_markdown_and_json() {
    let repo = TestRepo::non_git();
    let root = repo.root();

    let index_md = ael!(root, "doc").ok().into_stdout();
    assert!(!index_md.trim().is_empty());
    assert!(
        index_md.len() < 3072,
        "compact `ael doc` index should be < 3 KB, got {} bytes:\n{index_md}",
        index_md.len()
    );
    assert!(index_md.contains("authoring"), "{index_md}");
    assert!(index_md.contains("schema"), "{index_md}");
    assert!(index_md.contains("rules"), "{index_md}");

    let authoring_md = ael!(root, "doc", "authoring").ok().into_stdout();
    assert!(!authoring_md.trim().is_empty());
    assert_ne!(index_md, authoring_md);

    let multi_md = ael!(root, "doc", "Component", "impl.Bind", "kcl.mod")
        .ok()
        .into_stdout();
    assert!(multi_md.contains("Component"), "{multi_md}");
    assert!(multi_md.contains("Bind"), "{multi_md}");
    assert!(multi_md.contains("kcl.mod"), "{multi_md}");

    let rules_compact = ael!(root, "doc", "rules").ok().into_stdout();
    assert!(rules_compact.contains("security/taint"), "{rules_compact}");
    assert!(
        rules_compact.contains("verify/rerun-required"),
        "{rules_compact}"
    );
    let rules_full = ael!(root, "doc", "rules", "--full").ok().into_stdout();
    assert!(
        rules_full.len() > rules_compact.len(),
        "expected `--full` rules output to be longer than compact table"
    );

    let schema_compact = ael!(root, "doc", "schema").ok().into_stdout();
    assert!(schema_compact.contains("Component"), "{schema_compact}");
    let schema_full = ael!(root, "doc", "schema", "--full").ok().into_stdout();
    assert!(
        schema_full.len() > schema_compact.len(),
        "expected `--full` schema output to be longer than compact index"
    );

    let doc_json: Value = ael!(root, "doc", "--json").ok().json();
    assert!(
        doc_json["sections"]
            .as_array()
            .is_some_and(|s| s.len() == 1),
        "{doc_json}"
    );
    let multi_json: Value = ael!(root, "doc", "Component", "verify/rerun-required", "--json")
        .ok()
        .json();
    assert_eq!(
        multi_json["topics"],
        json!(["Component", "verify/rerun-required"])
    );
    assert_eq!(multi_json["sections"].as_array().map(Vec::len), Some(2));

    let unknown = ael!(root, "doc", "DoesNotExist").exits(2);
    assert!(unknown.stdout().is_empty(), "{unknown}");
    assert!(
        unknown
            .stderr()
            .contains("unknown doc topic `DoesNotExist`; run 'ael doc' for available topics"),
        "{unknown}"
    );

    // Removed legacy subcommands are rejected at parse time (exit code 2).
    for removed in ["guide", "rules", "show", "context", "why"] {
        ael!(root, removed).exits(2);
    }
}

#[test]
fn schema_command_works_without_a_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let list = ael!(root, "dev", "json-schema", "--list")
        .ok()
        .into_stdout();
    assert!(list.contains("EditContractBatch"), "{list}");
    let index: Value = ael!(root, "dev", "json-schema", "--list", "--json")
        .ok()
        .json();
    assert_eq!(
        index["dialect"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    let compact = ael!(root, "dev", "json-schema", "EditContractBatch")
        .ok()
        .into_stdout();
    assert_eq!(compact.lines().count(), 1);
    let schema: Value = serde_json::from_str(&compact).unwrap();
    assert_eq!(schema["$schema"], index["dialect"]);
    assert_eq!(schema["additionalProperties"], false);
    assert!(schema["properties"]["items"].is_object());
    let all: Value = ael!(root, "dev", "json-schema", "--all").ok().json();
    assert_eq!(all["EditContractBatch"], schema);
    assert_eq!(
        all.as_object().unwrap().len(),
        index["schemas"].as_array().unwrap().len()
    );
    let pretty = ael!(root, "dev", "json-schema", "EditContractBatch", "--pretty")
        .ok()
        .into_stdout();
    assert!(pretty.lines().count() > 1);
    assert_eq!(serde_json::from_str::<Value>(&pretty).unwrap(), schema);
    ael!(root, "dev", "json-schema", "Unknown").exits(2);
}

fn boundary_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write_fixture(
            r#"
                //- src/caller/index.ts
                export const caller = true;

                //- src/legacy/index.ts
                export const legacy = true;

                //- .ael/system.k
                ael.Component("app") { **_doc }
                ael.Component("legacy") { title = "Fixture", statement = "Legacy services.", binds = [impl.Bind {code = [impl.Glob("src/legacy/**")]}] }
                ael.Component("caller") {
                    parent = ref.Component("app")
                    title = "Fixture", statement = "Independent caller."
                    forbids = [ref.Component("legacy", per = ref.Requirement("standalone"), reason = "Keep the caller independent.")]
                    satisfies = [ref.Requirement("standalone")]
                    binds = [impl.Bind {code = [impl.Glob("src/caller/**")]}]
                }
                ael.Requirement("standalone") {
                    title = "Fixture", statement = "Use standalone services."
                }
            "#,
        );
    repo.commit("initial architecture");
    repo
}

#[test]
fn map_accepts_repeated_global_no_daemon_flag() {
    let repo = portable_repo();
    for args in [
        ["--no-daemon", "--no-daemon", "map"],
        ["--no-daemon", "map", "--no-daemon"],
    ] {
        let out = ael!(&repo).args(args).ok();
        assert!(out.stderr().is_empty(), "{out}");
    }
}

#[test]
fn inspect_mermaid_renders_full_and_focused_architecture() {
    let repo = portable_repo();
    let root = repo.root();
    repo.write_fixture(
        r#"
            //- .ael/unrelated.k
            ael.Component("unrelated") { title = "Fixture", statement = "An unrelated component." }
        "#,
    );
    let full = ael!(root, "inspect", "--mermaid").ok().into_stdout();
    assert!(
        full.contains("fixture") && full.contains("unrelated"),
        "{full}"
    );

    let focused = ael!(
        root,
        "inspect",
        "component.fixture",
        "--mermaid",
        "--with-check"
    )
    .ok()
    .into_stdout();
    assert!(
        focused.contains("fixture") && !focused.contains("unrelated"),
        "{focused}"
    );

    for args in [
        &["inspect", "--with-check"][..],
        &["inspect", "--mermaid", "--json"],
        &["inspect", "component.unknown", "--mermaid"],
        &["inspect", "operation.tick", "--mermaid"],
    ] {
        let out = ael!(root).args(args).exits(2);
        assert!(out.stdout().is_empty(), "{args:?}: {out}");
    }
}

#[test]
fn inspect_mermaid_with_check_highlights_forbidden_imports() {
    let mut repo = boundary_repo();
    with_forbidden_import(&mut repo);
    let diagram = ael!(&repo, "inspect", "component.caller", "--mermaid")
        .ok()
        .into_stdout();
    assert!(
        diagram.lines().any(|line| line.contains("caller")
            && line.contains("forbids")
            && line.contains("legacy")),
        "{diagram}"
    );
    assert!(!diagram.contains("VIOLATION"), "{diagram}");

    let diagram = ael!(
        &repo,
        "inspect",
        "component.caller",
        "--mermaid",
        "--with-check"
    )
    .ok()
    .into_stdout();
    assert!(
        diagram.lines().any(|line| line.contains("caller")
            && line.contains("VIOLATION")
            && line.contains("legacy")),
        "{diagram}"
    );
}

fn with_forbidden_import(repo: &mut TestRepo) {
    repo.write(
        "src/caller/index.ts",
        "import { legacy } from '../legacy/index';\nexport const caller = legacy;\n",
    );
}

#[test]
fn check_matches_external_packages_and_rejects_internal_package_bindings() {
    let repo = boundary_repo();
    repo.write_fixture(
        r#"
            //- .ael/external.k
            ael.Extern("node_fs") {
                title = "Node filesystem"
                statement = "Node's filesystem module."
                binds = [impl.Bind {code = [impl.Package("node:fs"), impl.Package("fs")]}]
            }
            ael.Component("adapter") {
                title = "Adapter"
                statement = "Runs without filesystem access."
                forbids = [ref.Extern("node_fs")]
                binds = [impl.Bind {code = [impl.Glob("src/adapter/**")]}]
            }

            //- src/adapter/index.ts
            import 'node:fs/promises';
        "#,
    );
    let result = ael!(&repo, "check", "--allow-spec-edit", "--strict", "--json").exits(1);
    let report: Value = result.json();
    let [finding] = report["diagnostics"].as_array().unwrap().as_slice() else {
        panic!("{report}");
    };
    assert_eq!(finding["rule"], "arch/forbidden-dep");
    assert!(finding["message"].as_str().unwrap().contains("node_fs"));

    repo.write_fixture(
        r#"
            //- .ael/invalid.k
            ael.Extern("standalone") {
                title = "Standalone"
                statement = "Third-party service."
                binds = [impl.Bind {code = [impl.Glob("src/**")]}]
            }
            ael.Component("local") {
                title = "Local"
                statement = "Repository code."
                binds = [impl.Bind {code = [impl.Package("node:fs")]}]
            }
        "#,
    );
    let result = ael!(&repo, "check", "--allow-spec-edit", "--strict", "--json").exits(1);
    let report: Value = result.json();
    let invalid_targets: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == "spec/invalid-bind")
        .map(|finding| finding["entity"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(invalid_targets, ["standalone", "local"]);
}

fn ael_with_stdin(root: &Path, args: &[&str], input: &[u8], state: Option<&Path>) -> Output {
    let mut command = ael(root);
    command.args(args);
    if let Some(state) = state {
        command.env("XDG_STATE_HOME", state);
    }
    pipe_ael(&mut command, input)
}

fn pipe_ael(command: &mut Command, input: &[u8]) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn contracts_pipe_check_diagnostics_and_keep_siblings_of_errors() {
    let mut repo = boundary_repo();
    with_forbidden_import(&mut repo);
    let root = repo.root();
    let check = ael!(root, "check", "--ndjson").exits(1);
    let diagnostics = check.stdout();
    assert!(diagnostics.contains("arch/forbidden-dep"), "{diagnostics}");

    let mut producer = ael(root)
        .args(["check", "--ndjson"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let piped = ael(root)
        .args(["contract", "-", "--json"])
        .stdin(producer.stdout.take().unwrap())
        .output()
        .unwrap();
    assert_eq!(producer.wait().unwrap().code(), Some(1));
    assert!(piped.status.success(), "{piped:?}");
    let batch: Value = serde_json::from_slice(&piped.stdout).unwrap();
    assert_eq!(batch["items"][0]["file"], "src/caller/index.ts");
    assert_eq!(batch["items"][0]["status"], "ok");

    let mixed = format!("{diagnostics}{{\"file\":\"/tmp/escape.ts\"}}\n");
    let out = ael!(root, "contract", "-", "--json")
        .stdin(mixed.as_bytes())
        .exits(4);
    assert_eq!(out.stderr().lines().count(), 1);
    let batch: Value = out.json();
    assert_eq!(batch["items"][0]["status"], "ok");
    assert_eq!(batch["items"][1]["error"]["code"], "outside_repo");

    let markdown = ael!(root, "contract", "-")
        .stdin(b"src/caller/index.ts\n/tmp/escape.ts\n")
        .exits(4);
    let markdown = markdown.stdout();
    assert!(markdown.contains("src/caller/index.ts"), "{markdown}");
    assert!(
        markdown.contains("# Edit contract: /tmp/escape.ts"),
        "{markdown}"
    );
}

/// `expected` maps JSON pointers to values for each item, in input order.
#[rstest::rstest]
#[case::contract_lines_are_trimmed_and_unquoted(
    &["contract"],
    " \n  src/lib.rs  \r\n \"src/new file.rs\" \n",
    json!([
        {"/file": "src/lib.rs", "/contract/exists": true},
        {"/file": "src/new file.rs", "/contract/exists": false},
    ])
)]
#[case::contract_json_paths_and_objects(
    &["contract", "--stdin-format", "json"],
    r#"[{"file":"src/lib.rs"}, "src/new file.rs", {"path":"src/other.rs"}]"#,
    json!([
        {"/file": "src/lib.rs", "/contract/exists": true},
        {"/file": "src/new file.rs", "/contract/exists": false},
        {"/file": "src/other.rs", "/contract/exists": false},
    ])
)]
#[case::history_json_lines(
    &["history"],
    "\n{\"entity\":\"component.fixture\"}\n{\"entity\":{\"kind\":\"operation\",\"id\":\"tick\"}}\n",
    json!([
        {"/history/entity": {"kind": "component", "id": "fixture"}},
        {"/history/entity": {"kind": "operation", "id": "tick"}},
    ])
)]
#[case::history_json_array(
    &["history", "--stdin-format", "json"],
    r#"[{"kind":"component","id":"fixture"},{"entity":"operation.tick"}]"#,
    json!([
        {"/history/entity": {"kind": "component", "id": "fixture"}},
        {"/history/entity": {"kind": "operation", "id": "tick"}},
    ])
)]
#[case::history_blank_input(&["history"], "\n", json!([]))]
fn batch_stdin_formats(#[case] args: &[&str], #[case] input: &str, #[case] expected: Value) {
    let out = ael!(&portable_repo())
        .args(args)
        .args(["-", "--json"])
        .stdin(input)
        .ok();
    assert_eq!(out.stdout().lines().count(), 1, "{out}");
    let batch: Value = out.json();
    let items = batch["items"].as_array().unwrap();
    let expected = expected.as_array().unwrap();
    assert_eq!(items.len(), expected.len(), "{out}");
    for (item, fields) in items.iter().zip(expected) {
        for (pointer, value) in fields.as_object().unwrap() {
            assert_eq!(item.pointer(pointer), Some(value), "{pointer}: {out}");
        }
    }
}

#[test]
fn empty_contract_batch_reports_actual_corpus_status() {
    let repo = portable_repo();
    let args = ["contract", "-", "--stdin-format", "json", "--json"];
    let out = ael!(&repo).args(args).stdin(b"[]").ok();
    assert_eq!(
        out.stdout(),
        "{\"corpus_status\":\"complete\",\"items\":[]}\n"
    );

    repo.write_fixture(
        r#"
            //- .ael/broken/bad.k
            ael.Component("broken") { invalid_field = True }
        "#,
    );
    let out = ael!(&repo).args(args).stdin(b"[]").ok();
    assert_eq!(
        out.stdout(),
        "{\"corpus_status\":\"partial\",\"items\":[]}\n"
    );

    let missing = TestRepo::non_git();
    let out = ael!(&missing).args(args).stdin(b"[]").exits(2);
    assert!(out.stdout().is_empty(), "{out}");
    assert!(out.stderr().contains(".ael/"), "{out}");
}

#[test]
fn contract_batch_stderr_names_first_three_failures() {
    let repo = portable_repo();
    let out = ael!(&repo, "contract", "-", "--json")
        .stdin(b"src/lib.rs\n../bad-a.rs\n../bad-b.rs\n../bad-c.rs\n../bad-d.rs\n")
        .exits(4);
    assert_eq!(
        out.stderr(),
        "ael contract: 4 of 5 edit contracts failed (../bad-a.rs, ../bad-b.rs, ../bad-c.rs, ...)\n"
    );
}

#[test]
fn inspect_unknown_target_suggests_symbol_and_contract_queries() {
    let repo = portable_repo();
    for target in ["component.unknown", "UnknownSymbol"] {
        for json in [&[][..], &["--json"]] {
            let out = ael!(&repo, "inspect", target).args(json).exits(2);
            assert!(out.stdout().is_empty(), "{out}");
            for hint in ["hint: run 'ael scan --symbols'", "'ael contract FILE'"] {
                assert!(out.stderr().contains(hint), "{out}");
            }
        }
    }
}

#[test]
fn history_batch_reports_partial_failure() {
    let repo = portable_repo();
    let out = ael_with_stdin(
        repo.root(),
        &["history", "-", "--json"],
        b"component.fixture\ncomponent.unknown\n",
        None,
    );
    assert_eq!(out.status.code(), Some(4), "{out:?}");
    let batch: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        batch["items"][0]["history"]["entity"],
        json!({"kind": "component", "id": "fixture"})
    );
    assert_eq!(batch["items"][1]["error"]["code"], "unknown_target");
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "ael history: 1 of 2 history lookups failed (component.unknown)\n"
    );
}

#[test]
fn history_all_unknown_targets_exit_2_with_error_items_intact() {
    let repo = portable_repo();
    let out = ael!(&repo, "history", "component.unknown", "--json").exits(2);
    let batch: Value = out.json();
    assert_eq!(batch["items"][0]["error"]["code"], "unknown_target");
    assert_eq!(
        out.stderr(),
        "ael history: 1 of 1 history lookup failed (component.unknown)\n"
    );

    let out = ael!(
        &repo,
        "history",
        "component.unknown",
        "component.missing",
        "--json"
    )
    .exits(2);
    let batch: Value = out.json();
    let items = batch["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|item| item["error"]["code"] == "unknown_target")
    );
    assert_eq!(
        out.stderr(),
        "ael history: 2 of 2 history lookups failed (component.unknown, component.missing)\n"
    );
}

fn claude_hook(repo: &TestRepo, state: &Path, event: &str) -> CliOutput {
    let input = json!({"session_id": "shared-session", "cwd": repo.root()});
    ael!(repo, "hook", "claude-code", event)
        .env("XDG_STATE_HOME", state)
        .stdin(input.to_string())
        .ok()
}

#[test]
fn claude_hook_blocks_spec_edits_against_the_base() {
    let mut repo = portable_repo();
    repo.spec(
        "system.k",
        &PORTABLE_SYSTEM_K.replace("Portable fixture.", "Updated fixture."),
    );
    let state = tempfile::tempdir().unwrap();
    let blocked = claude_hook(&repo, state.path(), "post-tool-use");
    let blocked: Value = blocked.json();
    assert_eq!(blocked["decision"], "block", "{blocked}");
    assert!(
        blocked["reason"]
            .as_str()
            .unwrap()
            .contains("spec/readonly"),
        "{blocked}"
    );

    repo.commit("accept the spec change");
    for (session, base, blocks) in [("head", None, false), ("parent", Some("HEAD~1"), true)] {
        let input = json!({"session_id": session, "cwd": repo.root()});
        let mut hook = ael!(&repo, "hook", "claude-code", "post-tool-use")
            .env("XDG_STATE_HOME", state.path())
            .stdin(input.to_string());
        if let Some(base) = base {
            hook = hook.env("AEL_BASE", base);
        }
        let out = hook.ok();
        let stdout = out.stdout();
        assert_eq!(
            stdout.contains("spec/readonly"),
            blocks,
            "{session}: {stdout}"
        );
    }
}

struct HookDaemon {
    root: std::path::PathBuf,
    dirs: tempfile::TempDir,
}

impl HookDaemon {
    fn new(repo: &TestRepo) -> Self {
        let dirs = tempfile::tempdir().unwrap();
        Self {
            root: repo.root().to_path_buf(),
            dirs,
        }
    }

    fn command(&self) -> Command {
        self.command_from(Path::new(ael_bin()))
    }

    fn command_from(&self, binary: &Path) -> Command {
        let mut command = Command::new(binary);
        command
            .current_dir(&self.root)
            .env("XDG_STATE_HOME", self.dirs.path().join("state"))
            .env_remove("AEL_NO_DAEMON")
            .env_remove("AEL_BASE");
        command
    }

    fn invoke(&self, command: Command, event: &str) -> Output {
        self.invoke_at(command, event, &self.root)
    }

    fn invoke_at(&self, command: Command, event: &str, cwd: &Path) -> Output {
        use tokio::io::AsyncWriteExt as _;

        let input = serde_json::to_vec(&json!({"session_id": "daemon-hook", "cwd": cwd})).unwrap();
        let mut command = tokio::process::Command::from(command);
        command
            .args(["hook", "claude-code", event])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let out = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                tokio::time::timeout(std::time::Duration::from_secs(15), async {
                    let mut child = command.spawn()?;
                    child.stdin.take().unwrap().write_all(&input).await?;
                    child.wait_with_output().await
                })
                .await
                .unwrap_or_else(|_| panic!("{event} did not close its output within 15 seconds"))
                .unwrap()
            });
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{event}: {out:?}"
        );
        out
    }

    fn hook(&self, event: &str) -> Output {
        self.invoke(self.command(), event)
    }

    fn status(&self, running: bool) -> Value {
        let out = self
            .command()
            .args(["serve", "--status", "--json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(i32::from(!running)), "{out:?}");
        let status: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(status["running"], running, "{status}");
        status
    }

    fn assert_never_started(&self) {
        self.status(false);
        assert!(!self.dirs.path().join("state/ael/daemons").exists());
    }
}

impl Drop for HookDaemon {
    fn drop(&mut self) {
        let _ = self.command().args(["serve", "--stop"]).output();
    }
}

fn assert_boundary_hook_output(event: &str, out: &Output) {
    let response: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|error| panic!("{event}: {error}: {out:?}"));
    if event == "session-start" {
        let context = &response["hookSpecificOutput"];
        assert_eq!(context["hookEventName"], "SessionStart");
        let hint = context["additionalContext"].as_str().unwrap();
        assert!(hint.contains("AEL protects this repository"), "{hint}");
        assert!(!hint.contains("# System map: "), "{hint}");
    } else {
        assert_eq!(response["decision"], "block", "{event}: {response}");
        assert!(
            response["reason"]
                .as_str()
                .unwrap()
                .contains("arch/forbidden-dep")
        );
    }
}

#[test]
fn hook_ecosystem_install_and_uninstall_preserve_user_configuration() {
    use std::os::unix::fs::PermissionsExt as _;

    let repo = boundary_repo();
    let root = repo.root();
    let settings_path = root.join(".claude/settings.json");
    let pre_commit = root.join(".git/hooks/pre-commit");
    let settings = json!({
        "permissions": {"allow": ["Bash(make lint)"], "deny": ["Read(.env)"]},
        "custom": {"enabled": true},
        "hooks": {
            "PostToolUse": [{"matcher": "Edit|Write|MultiEdit", "hooks": [
                {"type": "command", "command": "make lint"}
            ]}],
            "PreToolUse": [{"hooks": [{"type": "command", "command": "true"}]}]
        }
    });
    let user_script = "#!/bin/sh\nprintf '%s\\n' user-check\nexit 0";
    fs::create_dir_all(settings_path.parent().unwrap()).unwrap();
    fs::write(&settings_path, settings.to_string()).unwrap();
    fs::set_permissions(&settings_path, fs::Permissions::from_mode(0o640)).unwrap();
    fs::create_dir_all(pre_commit.parent().unwrap()).unwrap();
    fs::write(&pre_commit, user_script).unwrap();
    fs::set_permissions(&pre_commit, fs::Permissions::from_mode(0o644)).unwrap();

    let args = ["hook", "install", "claude-code", "--json"];
    ael!(root).args(args).ok();
    let installed = fs::read(&settings_path).unwrap();
    ael!(root).args(args).ok();
    assert_eq!(installed, fs::read(&settings_path).unwrap());
    assert_eq!(
        fs::metadata(&settings_path).unwrap().permissions().mode() & 0o777,
        0o640
    );
    let installed_settings: Value = serde_json::from_slice(&installed).unwrap();
    assert_eq!(installed_settings["permissions"], settings["permissions"]);
    assert_eq!(installed_settings["custom"], settings["custom"]);
    assert_eq!(
        installed_settings["hooks"]["PreToolUse"],
        settings["hooks"]["PreToolUse"]
    );
    let post = installed_settings["hooks"]["PostToolUse"]
        .as_array()
        .unwrap();
    assert_eq!(post[0], settings["hooks"]["PostToolUse"][0]);
    assert_eq!(post[1]["matcher"], "Edit|Write|MultiEdit");
    for (event, groups) in [("SessionStart", 1), ("PostToolUse", 2), ("Stop", 1)] {
        let entries = installed_settings["hooks"][event].as_array().unwrap();
        assert_eq!(entries.len(), groups, "{event}: {entries:?}");
        assert_eq!(
            entries.last().unwrap()["hooks"].as_array().unwrap().len(),
            1
        );
    }

    let git_install = ["hook", "install", "git-pre-commit", "--bin", ael_bin()];
    ael!(root).args(git_install).ok();
    let script = fs::read_to_string(&pre_commit).unwrap();
    ael!(root).args(git_install).ok();
    assert_eq!(fs::read_to_string(&pre_commit).unwrap(), script);
    assert!(script.contains(user_script.split_once('\n').unwrap().1));
    assert_ne!(
        fs::metadata(&pre_commit).unwrap().permissions().mode() & 0o100,
        0
    );

    let status: Value = ael!(root, "hook", "status", "--json").ok().json();
    for target in ["claude_code", "git_pre_commit"] {
        assert_eq!(status[target]["state"], "installed", "{status}");
    }
    for event in ["SessionStart", "PostToolUse", "Stop"] {
        assert_eq!(
            status["claude_code"]["events"][event], "installed",
            "{status}"
        );
    }

    let mut repo = repo;
    with_forbidden_import(&mut repo);
    repo.git(&["add", "src/caller/index.ts"]);
    let commit = |message| {
        Command::new("git")
            .current_dir(repo.root())
            .env("AEL_NO_DAEMON", "1")
            .env_remove("AEL_BASE")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "user.name=AEL Test", "-c", "user.email=test@ael.dev"])
            .args(["commit", "-m", message])
            .output()
            .unwrap()
    };
    let bad = commit("forbidden import");
    assert!(!bad.status.success(), "{bad:?}");
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("arch/forbidden-dep"),
        "{bad:?}"
    );
    repo.git(&[
        "restore",
        "--source=HEAD",
        "--staged",
        "--worktree",
        "src/caller/index.ts",
    ]);
    fs::write(
        repo.root().join("src/caller/index.ts"),
        "export const caller = false;\n",
    )
    .unwrap();
    repo.git(&["add", "src/caller/index.ts"]);
    let good = commit("clean edit");
    assert!(good.status.success(), "{good:?}");
    assert!(
        String::from_utf8_lossy(&good.stderr).contains("user-check"),
        "{good:?}"
    );

    ael!(&repo, "hook", "uninstall", "all").ok();
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(settings_path).unwrap()).unwrap(),
        settings
    );
    assert_eq!(fs::read_to_string(pre_commit).unwrap(), user_script);
}

#[test]
fn installed_claude_hook_commands_deliver_map_and_block_forbidden_import() {
    let mut repo = boundary_repo();
    let state = tempfile::tempdir().unwrap();
    ael_stdout(
        repo.root(),
        &[
            "hook",
            "install",
            "claude-code",
            "--bin",
            ael_bin(),
            "--base",
            "HEAD",
        ],
    );
    let settings: Value =
        serde_json::from_slice(&fs::read(repo.root().join(".claude/settings.json")).unwrap())
            .unwrap();
    let run = |repo: &TestRepo, event, details: Value| {
        let command = settings["hooks"][event][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let mut input = json!({
            "session_id": "installed-hooks",
            "cwd": repo.root(),
            "hook_event_name": event,
            "transcript_path": state.path().join("transcript.jsonl"),
            "permission_mode": "default"
        });
        input
            .as_object_mut()
            .unwrap()
            .extend(details.as_object().unwrap().clone());
        let out = pipe_ael(
            Command::new("sh")
                .args(["-c", command])
                .current_dir(repo.root())
                .env("AEL_NO_DAEMON", "1")
                .env("XDG_STATE_HOME", state.path())
                .env_remove("AEL_BASE"),
            &serde_json::to_vec(&input).unwrap(),
        );
        assert!(out.status.success(), "{out:?}");
        out
    };
    assert_boundary_hook_output(
        "session-start",
        &run(&repo, "SessionStart", json!({"source": "startup"})),
    );
    with_forbidden_import(&mut repo);
    let out = run(
        &repo,
        "PostToolUse",
        json!({
            "tool_name": "Edit",
            "tool_input": {"file_path": repo.root().join("src/caller/index.ts")},
            "tool_response": {"success": true}
        }),
    );
    assert_boundary_hook_output("post-tool-use", &out);
}

#[test]
fn hook_dry_run_does_not_create_directories_or_modify_files() {
    let repo = boundary_repo();
    let root = repo.root();
    let files = [".claude", ".git/hooks/pre-commit"];
    for operation in ["install", "uninstall"] {
        ael!(root, "hook", operation, "all", "--dry-run", "--json").ok();
        assert!(files.iter().all(|file| !root.join(file).exists()));
    }
    ael!(root, "hook", "install", "all").ok();
    let files = [".claude/settings.json", ".git/hooks/pre-commit"];
    let before = files.map(|file| fs::read(root.join(file)).unwrap());
    ael!(root, "hook", "uninstall", "all", "--dry-run").ok();
    assert_eq!(before, files.map(|file| fs::read(root.join(file)).unwrap()));
}

#[test]
fn hook_status_tracks_global_partial_and_stale_settings() {
    let repo = boundary_repo();
    let home = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| ael!(&repo).env("HOME", home.path()).args(args).ok();
    let status = || -> Value { run(&["hook", "status", "--global", "--json"]).json() };
    assert_eq!(status()["claude_code"]["state"], "missing");
    // Both spaces and apostrophes must survive the shell hop.
    let bin = home.path().join("AEL's binary");
    std::os::unix::fs::symlink(ael_bin(), &bin).unwrap();
    run(&[
        "hook",
        "install",
        "claude-code",
        "--global",
        "--bin",
        bin.to_str().unwrap(),
    ]);
    assert!(!repo.root().join(".claude").exists());
    let path = home.path().join(".claude/settings.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let command = settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let out = pipe_ael(
        Command::new("sh")
            .env_remove("AEL_BASE")
            .args(["-c", command])
            .current_dir(repo.root())
            .env("AEL_NO_DAEMON", "1"),
        &serde_json::to_vec(&json!({"session_id": "global", "cwd": repo.root()})).unwrap(),
    );
    assert_boundary_hook_output("session-start", &out);
    settings["hooks"].as_object_mut().unwrap().remove("Stop");
    fs::write(&path, settings.to_string()).unwrap();
    assert_eq!(status()["claude_code"]["state"], "partial");
    settings["hooks"]["PostToolUse"][0]["matcher"] = json!("Write");
    fs::write(&path, settings.to_string()).unwrap();
    let stale = status();
    assert_eq!(stale["claude_code"]["state"], "stale");
    assert_eq!(stale["claude_code"]["events"]["PostToolUse"], "stale");
    assert_eq!(stale["claude_code"]["events"]["Stop"], "missing");
    run(&["hook", "uninstall", "claude-code", "--global"]);
    assert_eq!(status()["claude_code"]["state"], "missing");

    fs::write(&path, "{").unwrap();
    assert_eq!(status()["claude_code"]["state"], "invalid");
    let invalid = run(&["hook", "status", "--global"]);
    assert!(
        invalid
            .stdout()
            .contains("Claude Code: invalid configuration ("),
        "{invalid}"
    );
}

#[test]
fn hook_install_rejects_ambiguous_json_before_writing_other_files() {
    let repo = boundary_repo();
    let root = repo.root();
    let path = root.join(".claude/settings.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for contents in [
        r#"{"hooks": {"Stop": [], "Stop": []}}"#,
        r#"{"hooks": {}} // invalid JSON"#,
        r#"{"hooks": []}"#,
    ] {
        fs::write(&path, contents).unwrap();
        let out = ael!(root, "hook", "install", "all").run();
        assert!(out.code() != 0, "{out}");
        assert!(out.stderr().contains("settings.json"), "{out}");
        assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        assert!(!root.join(".git/hooks/pre-commit").exists());
    }
}

const LEGACY: &str = ".claude/skills/ael/SKILL.md";

fn managed_skill(body: &str) -> String {
    let digest = blake3::hash(format!("claude-code-skill{body}").as_bytes()).to_hex();
    format!("{body}\n<!-- ael-managed-skill: {} -->\n", &digest[..16])
}

#[test]
fn skill_reference_and_project_lifecycle() {
    let repo = TestRepo::non_git();
    let run = |args: &[&str]| ael!(&repo).args(args).ok().into_stdout();
    let list = run(&["skill", "list"]);
    let skills = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
    let packaged: BTreeSet<_> = fs::read_dir(&skills)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("SKILL.md").is_file())
        .map(|path| path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    let listed: BTreeSet<_> = list
        .lines()
        .map(|line| line.split_whitespace().next().unwrap().to_owned())
        .collect();
    assert!(!packaged.is_empty());
    assert_eq!(listed, packaged);
    let auto_preview = run(&["skill", "install", "--dry-run"]);
    assert!(
        auto_preview.contains("Skipped .claude/skills/") && auto_preview.contains("--all"),
        "{auto_preview}"
    );
    assert!(auto_preview.contains(".agents/skills/ael-init/SKILL.md"));
    assert!(!auto_preview.contains(".claude/skills/ael-init/SKILL.md"));
    let preview = run(&["skill", "install", "--all", "--dry-run"]);
    assert!(!preview.contains("Skipped .claude/skills/"), "{preview}");
    assert!(!repo.path(".agents").exists());
    assert!(!repo.path(".claude").exists());
    run(&["skill", "install", "--all"]);
    run(&["skill", "install"]);
    run(&["skill", "uninstall", "--dry-run"]);
    for name in &packaged {
        let kind = name.strip_prefix("ael-").unwrap();
        let source = fs::read_to_string(skills.join(name).join("SKILL.md")).unwrap();
        assert_eq!(run(&["skill", "show", name]), source);
        assert_eq!(run(&["skill", "show", kind]), source);
        assert!(source.starts_with(&format!("---\nname: {name}\n")));
        for base in [".agents", ".claude"] {
            let path = format!("{base}/skills/{name}/SKILL.md");
            assert!(preview.contains(&path));
            let installed = fs::read_to_string(repo.path(&path)).unwrap();
            assert_eq!(installed, managed_skill(&source));
            let command = installed
                .rsplit('`')
                .find(|span| span.starts_with("ael skill show "))
                .unwrap();
            let args = command.split_whitespace().skip(1).collect::<Vec<_>>();
            assert_eq!(run(&args), source);
        }
    }
    run(&["skill", "uninstall"]);
    for base in [".agents", ".claude"] {
        assert!(!repo.path(&format!("{base}/skills")).exists(), "{base}");
    }
    let out = ael!(&repo, "doc", "skill").exits(2);
    let err = out.stderr();
    assert!(
        err.contains("ael skill list") && err.contains("ael skill show"),
        "{err}"
    );
}

#[test]
fn skill_migration_requires_all_safe_replacements() {
    let old = managed_skill("---\nname: ael\n---\nOriginal\n");
    let edited = format!("{old}my edits");
    for conflict in [
        None,
        Some(edited.as_bytes()),
        Some(b"external"),
        Some(&[0xff]),
    ] {
        let repo = TestRepo::non_git();
        repo.write(LEGACY, &old);
        let path = repo.path(".claude/skills/ael-edit/SKILL.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, conflict.unwrap_or(old.as_bytes())).unwrap();
        let preview = ael!(&repo, "skill", "install", "--dry-run")
            .ok()
            .into_stdout();
        assert_eq!(fs::read_to_string(repo.path(LEGACY)).unwrap(), old);
        let result = ael!(&repo, "skill", "install").ok().into_stdout();
        assert!(repo.path(".claude/skills/ael-code/SKILL.md").exists());
        if let Some(bytes) = conflict {
            assert!(result.contains("retained") && preview.contains("retained"));
            assert_eq!(fs::read_to_string(repo.path(LEGACY)).unwrap(), old);
            ael!(&repo, "skill", "uninstall").ok();
            assert_eq!(fs::read(path).unwrap(), bytes);
        } else {
            assert!(result.lines().last().unwrap().ends_with(LEGACY));
            assert!(!repo.path(LEGACY).exists());
            assert!(fs::read_to_string(path).unwrap().contains("name: ael-edit"));
        }
    }
}

#[test]
fn skill_commands_preserve_global_legacy_when_home_is_the_project() {
    let repo = TestRepo::non_git();
    let old = managed_skill("legacy");
    repo.write(LEGACY, &old);
    for action in ["install", "uninstall"] {
        let args = ["skill", action];
        ael!(&repo).env("HOME", repo.root()).args(args).ok();
        assert_eq!(fs::read_to_string(repo.path(LEGACY)).unwrap(), old);
    }
}

#[test]
fn hooks_ignore_project_and_global_skills() {
    let repo = initialized_doctor_repo();
    let home = TestRepo::non_git();
    let old = managed_skill("legacy");
    home.write(LEGACY, &old);
    let run = |args: &[&str]| {
        ael!(&repo)
            .env("HOME", home.root())
            .args(args)
            .ok()
            .into_stdout()
    };
    for action in ["install", "uninstall"] {
        run(&["hook", action, "claude-code", "--global"]);
        run(&["hook", action, "claude-code"]);
        assert!(!repo.path(".claude/skills").exists());
        assert_eq!(fs::read_to_string(home.path(LEGACY)).unwrap(), old);
        let status: Value = serde_json::from_str(&run(&["hook", "status", "--json"])).unwrap();
        assert!(status.get("skill").is_none());
    }
    let report: Value = serde_json::from_str(&run(&["doctor", "--json"])).unwrap();
    let detail = doctor_check(&report, "skill")["detail"].as_str().unwrap();
    assert!(
        detail.contains("global") && detail.contains(LEGACY),
        "{detail}"
    );
    assert_eq!(fs::read_to_string(home.path(LEGACY)).unwrap(), old);
}

#[test]
fn claude_hook_from_second_binary_preserves_foreground_workbench() {
    let mut repo = boundary_repo();
    let daemon = HookDaemon::new(&repo);
    let (mut workbench, addr) =
        spawn_http_server_with(|| daemon.command(), &[std::ffi::OsStr::new("--api-only")]);
    let original = daemon.status(true);
    assert_eq!(original["pid"], workbench.child.id());
    assert_eq!(http_request(&addr, "GET", "/api/workspaces").0, 200);

    let (_binary_dir, binary) = alternate_ael_binary();
    for event in ["session-start", "post-tool-use", "stop"] {
        if event == "post-tool-use" {
            with_forbidden_import(&mut repo);
        }
        let out = daemon.invoke(daemon.command_from(&binary), event);
        assert_boundary_hook_output(event, &out);
        assert_eq!(workbench.child.try_wait().unwrap(), None, "{event}");
        let current = daemon.status(true);
        assert_eq!(current["pid"], original["pid"], "{event}");
        assert_eq!(current["http_url"], original["http_url"], "{event}");
        assert_eq!(http_request(&addr, "GET", "/api/workspaces").0, 200);
    }
}

struct PausedHookDaemon<'a> {
    daemon: &'a HookDaemon,
    pid: rustix::process::Pid,
}

impl Drop for PausedHookDaemon<'_> {
    fn drop(&mut self) {
        use rustix::process::{Signal, kill_process};

        let _ = kill_process(self.pid, Signal::CONT);
        let _ = self.daemon.command().args(["serve", "--stop"]).output();
    }
}

#[test]
fn claude_hook_falls_back_promptly_on_held_startup_lock_and_paused_daemon() {
    use std::os::unix::fs::MetadataExt as _;
    use std::time::{Duration, Instant};

    use rustix::fs::{FlockOperation, flock};
    use rustix::process::{Pid, Signal, kill_process};

    let repo = boundary_repo();
    let assert_prompt_hooks = |daemon: &HookDaemon, scenario| {
        for event in ["session-start", "post-tool-use"] {
            if event == "session-start" {
                repo.write("src/caller/index.ts", "export const caller = true;\n");
            } else {
                repo.write(
                    "src/caller/index.ts",
                    "import { legacy } from '../legacy/index';\nexport const caller = legacy;\n",
                );
            }
            let start = Instant::now();
            let out = daemon.hook(event);
            let elapsed = start.elapsed();
            assert!(
                elapsed < Duration::from_secs(4),
                "{scenario}: {event} took {elapsed:?}"
            );
            assert_boundary_hook_output(event, &out);
        }
    };

    let held = HookDaemon::new(&repo);
    let canonical_root = repo.root().canonicalize().unwrap();
    let hash = blake3::hash(canonical_root.as_os_str().as_encoded_bytes());
    let run_dir = held
        .dirs
        .path()
        .join("state/ael/daemons")
        .join(&hash.to_hex()[..16]);
    fs::create_dir_all(&run_dir).unwrap();
    let lock = fs::File::create(run_dir.join("daemon.lock")).unwrap();
    flock(&lock, FlockOperation::LockExclusive).unwrap();
    assert_prompt_hooks(&held, "held startup lock");
    held.status(false);
    assert!(!run_dir.join("daemon.json").exists());
    drop(lock);

    repo.write("src/caller/index.ts", "export const caller = true;\n");
    let daemon = HookDaemon::new(&repo);
    assert_boundary_hook_output("session-start", &daemon.hook("session-start"));
    let info = daemon.status(true);
    let pid = Pid::from_raw(i32::try_from(info["pid"].as_u64().unwrap()).unwrap()).unwrap();
    let lock_path = Path::new(info["socket"].as_str().unwrap()).with_file_name("daemon.lock");
    let lock = fs::File::open(&lock_path).unwrap();
    let paused = PausedHookDaemon {
        daemon: &daemon,
        pid,
    };
    kill_process(pid, Signal::STOP).unwrap();
    assert_prompt_hooks(&daemon, "paused daemon");
    kill_process(pid, Signal::CONT).unwrap();
    assert_eq!(daemon.status(true)["pid"], info["pid"]);
    drop(paused);
    daemon.status(false);
    assert_eq!(
        lock.metadata().unwrap().ino(),
        fs::metadata(lock_path).unwrap().ino()
    );
}

#[test]
fn claude_hook_explicit_non_ael_cwd_does_not_fall_back_to_parent_repo() {
    let repo = boundary_repo();
    let daemon = HookDaemon::new(&repo);
    let outside = tempfile::tempdir().unwrap();
    for event in ["session-start", "post-tool-use", "stop"] {
        let out = daemon.invoke_at(daemon.command(), event, outside.path());
        assert!(out.stdout.is_empty(), "{event}: {out:?}");
        daemon.assert_never_started();
    }
}

#[test]
fn claude_hook_session_start_autostarts_idle_daemon_and_reuses_it() {
    let mut repo = boundary_repo();
    let daemon = HookDaemon::new(&repo);

    let start: Value = serde_json::from_slice(&daemon.hook("session-start").stdout).unwrap();
    let context = &start["hookSpecificOutput"];
    assert_eq!(context["hookEventName"], "SessionStart");
    let hint = context["additionalContext"].as_str().unwrap();
    assert!(
        hint.contains("AEL protects this repository") && !hint.contains("# System map: "),
        "{hint}"
    );
    let status = daemon.status(true);
    let pid = status["pid"].as_u64().unwrap();
    // The auto-started UDS-only server uses the default idle timeout.
    assert!(status["http_url"].is_null(), "{status}");
    let socket = Path::new(status["socket"].as_str().unwrap());
    assert!(
        socket.starts_with(daemon.dirs.path()) && socket.exists(),
        "{status}"
    );

    with_forbidden_import(&mut repo);
    for event in ["post-tool-use", "stop"] {
        let blocked: Value = serde_json::from_slice(&daemon.hook(event).stdout).unwrap();
        assert_eq!(blocked["decision"], "block", "{event}: {blocked}");
        assert!(
            blocked["reason"]
                .as_str()
                .unwrap()
                .contains("arch/forbidden-dep")
        );
        assert_eq!(daemon.status(true)["pid"], pid);
    }

    repo.write("src/caller/index.ts", "export const caller = true;\n");
    let resolved: Value = serde_json::from_slice(&daemon.hook("post-tool-use").stdout).unwrap();
    assert_eq!(
        resolved["hookSpecificOutput"]["hookEventName"],
        "PostToolUse"
    );
    assert!(
        resolved["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("resolved arch/forbidden-dep")
    );
    assert_eq!(daemon.status(true)["pid"], pid);
    assert!(daemon.hook("stop").stdout.is_empty());
    assert_eq!(daemon.status(true)["pid"], pid);
}

#[test]
fn claude_hook_post_tool_use_autostarts_daemon_when_cold() {
    let mut repo = boundary_repo();
    with_forbidden_import(&mut repo);
    let daemon = HookDaemon::new(&repo);

    let blocked: Value = serde_json::from_slice(&daemon.hook("post-tool-use").stdout).unwrap();
    assert_eq!(blocked["decision"], "block");
    let pid = daemon.status(true)["pid"].as_u64().unwrap();
    let blocked: Value = serde_json::from_slice(&daemon.hook("stop").stdout).unwrap();
    assert_eq!(blocked["decision"], "block");
    assert_eq!(daemon.status(true)["pid"], pid);
}

#[test]
fn claude_hook_no_daemon_and_missing_spec_never_spawn_daemon() {
    let repo = boundary_repo();
    let daemon = HookDaemon::new(&repo);
    let mut empty = TestRepo::new();
    empty.write("README.md", "No AEL here.\n");
    empty.commit("initial commit");
    let missing = HookDaemon::new(&empty);

    for event in ["session-start", "post-tool-use", "stop"] {
        let mut flag = daemon.command();
        flag.arg("--no-daemon");
        daemon.invoke(flag, event);
        daemon.assert_never_started();

        let mut env = daemon.command();
        env.env("AEL_NO_DAEMON", "1");
        daemon.invoke(env, event);
        daemon.assert_never_started();

        let out = missing.hook(event);
        assert!(out.stdout.is_empty(), "{event}: {out:?}");
        missing.assert_never_started();
    }
}

#[rstest::rstest]
#[case::no_corpus("no_corpus", &["session-start"])]
#[case::unborn_head("unborn_head", &["post-tool-use", "stop"])]
#[case::no_base_spec("no_base_spec", &["session-start", "post-tool-use", "stop"])]
fn claude_hook_is_silent_without_committed_spec(#[case] mode: &str, #[case] events: &[&str]) {
    let mut repo = TestRepo::new();
    match mode {
        "no_corpus" => {
            repo.write("README.md", "No AEL here.\n");
            repo.commit("initial commit");
        }
        "unborn_head" => {}
        "no_base_spec" => {
            repo.write("src/lib.rs", "pub fn tick() {}\n")
                .with_kcl_mod("fixture", &[])
                .spec("system.k", PORTABLE_SYSTEM_K);
        }
        _ => unreachable!(),
    }
    let state = tempfile::tempdir().unwrap();
    for event in events {
        let out = claude_hook(&repo, state.path(), event);
        assert!(
            out.stdout().is_empty() && out.stderr().is_empty(),
            "{mode}/{event}: {out}"
        );
    }
    if mode == "no_base_spec" {
        // Even with an unowned file added, hooks stay silent until `.ael/**/*.k` is committed to base.
        repo.write("loose/new.rs", "pub fn new() {}\n");
        let out = claude_hook(&repo, state.path(), "post-tool-use");
        assert!(out.stdout().is_empty() && out.stderr().is_empty(), "{out}");
    }
}

#[test]
fn claude_hook_enforces_readonly_spec_on_deleted_pin_deleted_k_and_supports_spec_edit_env() {
    let mut repo = boundary_repo();
    let state = tempfile::tempdir().unwrap();
    // Create and commit a pinfile too.
    ael!(&repo, "pin").ok();
    repo.commit("commit pin");

    // 1. Deleting `.ael/ael.pins` must report `spec/readonly`.
    fs::remove_file(repo.root().join(".ael/ael.pins")).unwrap();
    let out = claude_hook(&repo, state.path(), "post-tool-use");
    let stdout = out.stdout();
    assert!(stdout.contains("spec/readonly"), "{stdout}");

    // 2. Deleting all `.k` files must still report `spec/readonly` (never "no `.k` files").
    fs::remove_file(repo.root().join(".ael/system.k")).unwrap();
    let out = claude_hook(&repo, state.path(), "post-tool-use");
    let stdout = out.stdout();
    assert!(stdout.contains("spec/readonly"), "{stdout}");
    assert!(!stdout.contains("no `.k` files"), "{stdout}");

    // SessionStart with deleted `.k` files also reports `spec/readonly`.
    let start_out = claude_hook(&repo, state.path(), "session-start");
    let start_stdout = start_out.stdout();
    support::assert_human_review(start_stdout);

    // 3. Restoring `.ael/system.k`, editing it, and running with `AEL_ALLOW_SPEC_EDIT=1` accepts the change.
    repo.git(&["checkout", "HEAD", "--", ".ael"]);
    let edited = fs::read_to_string(repo.root().join(".ael/system.k"))
        .unwrap()
        .replace("Independent caller.", "Updated caller description.");
    fs::write(repo.root().join(".ael/system.k"), edited).unwrap();
    let allowed_out = ael!(&repo)
        .env("XDG_STATE_HOME", state.path())
        .env("AEL_ALLOW_SPEC_EDIT", "1")
        .args(["hook", "claude-code", "post-tool-use"])
        .stdin(json!({"session_id": "arch-session", "cwd": repo.root()}).to_string())
        .ok();
    let allowed_stdout = allowed_out.stdout();
    assert!(
        !allowed_stdout.contains("spec/readonly"),
        "AEL_ALLOW_SPEC_EDIT=1 must accept `.ael/` edits: {allowed_stdout}"
    );

    // 4. H1 regression: creating an empty nested `src/b/.ael/` and invoking the hook with
    //    `cwd = src/b` must NOT redirect or silence the root repository's hook!
    fs::create_dir_all(repo.root().join("src/b/.ael")).unwrap();
    let nested_out = ael!(&repo)
        .env("XDG_STATE_HOME", state.path())
        .args(["hook", "claude-code", "post-tool-use"])
        .stdin(
            json!({
                "session_id": "nested-bypass-test",
                "cwd": repo.root().join("src/b")
            })
            .to_string(),
        )
        .ok();
    let nested_stdout = nested_out.stdout();
    assert!(
        nested_stdout.contains("spec/readonly"),
        "empty nested src/b/.ael/ must not silence root hook: {nested_stdout}"
    );

    // 5. Blocker 1 regression: `CLAUDE_PROJECT_DIR` anchors the hook even if `cwd` moves into a
    //    nested `git init` directory inside the worktree.
    let init_status = Command::new("git")
        .args(["init", "-q"])
        .current_dir(repo.root().join("src/b"))
        .status()
        .unwrap();
    assert!(init_status.success());
    let anchored_out = ael!(&repo)
        .env("XDG_STATE_HOME", state.path())
        .env("CLAUDE_PROJECT_DIR", repo.root())
        .args(["hook", "claude-code", "post-tool-use"])
        .stdin(
            json!({
                "session_id": "nested-git-init-test",
                "cwd": repo.root().join("src/b")
            })
            .to_string(),
        )
        .ok();
    let anchored_stdout = anchored_out.stdout();
    assert!(
        anchored_stdout.contains("spec/readonly"),
        "CLAUDE_PROJECT_DIR must anchor hook even when cwd enters a nested git init dir: {anchored_stdout}"
    );
}

#[test]
fn claude_hook_enforces_committed_nested_workspace_spec() {
    let mut repo = TestRepo::new();
    let state = tempfile::tempdir().unwrap();
    let sub = repo.root().join("sub");
    fs::create_dir_all(sub.join("src")).unwrap();
    ael!(&sub, "init").ok();
    fs::write(
        sub.join(".ael/system.k"),
        "import ael\nimport ael.impl\nael.Component(\"core\") { title = \"Core\", statement = \"Core.\", binds = [impl.Bind {code = [impl.Glob(\"src/**\")]}] }\n",
    )
    .unwrap();
    fs::write(sub.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    repo.commit("commit nested sub/.ael workspace");

    // Mutate nested sub/.ael/system.k; hook invoked with cwd=sub must block via spec/readonly.
    fs::write(
        sub.join(".ael/system.k"),
        "import ael\nimport ael.impl\nael.Component(\"core\") { title = \"Mutated\", statement = \"Core.\", binds = [impl.Bind {code = [impl.Glob(\"src/**\")]}] }\n",
    )
    .unwrap();
    let out = ael!(&sub)
        .env("XDG_STATE_HOME", state.path())
        .env_remove("CLAUDE_PROJECT_DIR")
        .args(["hook", "claude-code", "post-tool-use"])
        .stdin(
            json!({
                "session_id": "nested-committed-workspace",
                "cwd": &sub
            })
            .to_string(),
        )
        .ok();
    let stdout = out.stdout();
    assert!(
        stdout.contains("spec/readonly"),
        "committed nested sub/.ael/ must be enforced from sub: {stdout}"
    );
}

#[test]
fn claude_hook_reports_preexisting_spec_errors_that_skip_code_checks() {
    let mut repo = boundary_repo();
    let state = tempfile::tempdir().unwrap();
    repo.spec("broken.k", "broken = (\n");
    repo.commit("pre-existing KCL syntax error");
    with_forbidden_import(&mut repo);

    let out = ael!(&repo, "check", "--ndjson").exits(1);
    let diagnostics = out.stdout();
    assert!(diagnostics.contains("spec/schema"), "{diagnostics}");
    assert!(!diagnostics.contains("arch/forbidden-dep"), "{diagnostics}");

    let out = ael!(&repo, "check", "--incremental", "--json").exits(1);
    let report: Value = out.json();
    assert_eq!(report["phases"]["code_boundaries"], "blocked");
    assert_eq!(report["diagnostics"], json!([]));
    assert!(report["known"]["errors"].as_u64().unwrap() > 0);
    for event in ["post-tool-use", "post-tool-use", "stop"] {
        let out = ael!(&repo, "hook", "claude-code", event)
            .env("XDG_STATE_HOME", state.path())
            .stdin(json!({"session_id":"shared-session","cwd":repo.root()}).to_string())
            .exits(1);
        let response: Value = out.json();
        assert_eq!(response["decision"], "block");
        assert!(
            response["reason"].as_str().unwrap().contains("blocked"),
            "{response}"
        );
    }
}

#[test]
fn claude_hook_groups_named_and_dynamic_import_repairs() {
    let mut repo = boundary_repo();
    let state = tempfile::tempdir().unwrap();
    repo.write_fixture(
        r#"
            //- .ael/allowed.k
            ael.Component("allowed") {
                title = "Fixture"
                statement = "Permitted services."
                binds = [impl.Bind {code = [impl.Glob("src/allowed/**")]}]
            }

            //- src/allowed/index.ts
            export const legacy = false;

            //- src/caller/allowed.ts
            import { legacy } from '../allowed/index';
            export const allowed = legacy;
        "#,
    );
    repo.commit("add permitted import precedent");
    repo.write(
        "src/caller/index.ts",
        "import { legacy } from '../legacy/index';\nexport const caller = import('../legacy/index');\n",
    );

    let out = claude_hook(&repo, state.path(), "post-tool-use");
    let response: Value = out.json();
    assert_eq!(response["decision"], "block");
    let reason = response["reason"].as_str().unwrap();
    assert!(reason.contains("src/caller/index.ts:1:"), "{reason}");
    assert!(reason.contains("src/caller/index.ts:2:"), "{reason}");
    let (fix, escalation) = ael_model::Rule::ArchForbiddenDep.guidance();
    for advice in [fix, escalation, "precedent: src/caller/allowed.ts:1"] {
        assert_eq!(reason.matches(advice).count(), 1, "{reason}");
    }
}

#[test]
fn claude_hook_blocks_added_identical_forbidden_import() {
    let mut repo = boundary_repo();
    let state = tempfile::tempdir().unwrap();
    with_forbidden_import(&mut repo);
    let out = claude_hook(&repo, state.path(), "post-tool-use");
    let response: Value = out.json();
    assert_eq!(response["decision"], "block");

    let source = fs::read_to_string(repo.root().join("src/caller/index.ts")).unwrap();
    let import = source.lines().next().unwrap();
    repo.write("src/caller/index.ts", &format!("\n{source}"));
    let out = claude_hook(&repo, state.path(), "post-tool-use");
    assert!(out.stdout().is_empty(), "{out}");

    repo.write("src/caller/index.ts", &format!("{import}\n{source}"));
    let out = claude_hook(&repo, state.path(), "post-tool-use");
    let response: Value = out.json();
    assert_eq!(response["decision"], "block");
    assert!(response["reason"].as_str().unwrap().contains("1 new error"));
}

#[test]
fn claude_hook_keeps_shared_session_id_independent_per_worktree() {
    let state = tempfile::tempdir().unwrap();
    let mut first = boundary_repo();
    let mut second = boundary_repo();
    for repo in [&mut first, &mut second] {
        with_forbidden_import(repo);
        let out = claude_hook(repo, state.path(), "post-tool-use");
        let response: Value = out.json();
        assert_eq!(response["decision"], "block");
    }
    let files = fs::read_dir(state.path().join("ael/sessions"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .count();
    assert_eq!(files, 2);
}

#[test]
fn claude_hook_ignores_preexisting_head_errors_on_unrelated_edit() {
    let mut repo = boundary_repo();
    let state = tempfile::tempdir().unwrap();
    with_forbidden_import(&mut repo);
    repo.commit("pre-existing forbidden import");
    repo.write("README.md", "# Unrelated edit\n");

    for event in ["post-tool-use", "stop"] {
        let out = claude_hook(&repo, state.path(), event);
        assert!(out.stdout().is_empty(), "{event}: {out}");
    }
}

#[test]
fn claude_code_hook_reports_blocks_resolution_and_stop_loop_guard() {
    let mut repo = boundary_repo();
    let state = tempfile::tempdir().unwrap();
    let invoke = |repo: &TestRepo, event, active| {
        let input = json!({
            "session_id": "cli-hook-test",
            "cwd": repo.root().join("src/caller"),
            "stop_hook_active": active,
        });
        let out = ael!(state.path(), "hook", "claude-code", event)
            .env("XDG_STATE_HOME", state.path())
            .stdin(input.to_string())
            .ok();
        out.json::<Value>()
    };
    let start = invoke(&repo, "session-start", false);
    assert_eq!(start["hookSpecificOutput"]["hookEventName"], "SessionStart");
    let hint = start["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        hint.contains("AEL protects this repository") && !hint.contains("# System map: "),
        "{hint}"
    );

    with_forbidden_import(&mut repo);
    let blocked = invoke(&repo, "post-tool-use", false);
    assert_eq!(blocked["decision"], "block");
    assert!(
        blocked["reason"]
            .as_str()
            .unwrap()
            .contains("arch/forbidden-dep")
    );
    assert_eq!(invoke(&repo, "stop", false)["decision"], "block");
    let guarded = invoke(&repo, "stop", true);
    assert!(guarded["decision"].is_null());
    assert!(
        guarded["systemMessage"]
            .as_str()
            .unwrap()
            .contains("not blocking again")
    );

    repo.write("src/caller/index.ts", "export const caller = true;\n");
    let resolved = invoke(&repo, "post-tool-use", false);
    assert!(
        resolved["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("resolved arch/forbidden-dep")
    );
}

#[test]
fn missing_ael_dir_hint_help_surface_and_quiet_broken_pipe_handling() {
    let empty = TestRepo::new();
    for (args, expected_code) in [
        (&["check"][..], 1),
        (&["map"][..], 2),
        (&["contract", "src/lib.rs"][..], 2),
        (&["inspect", "component.fixture"][..], 2),
        (&["history", "component.fixture"][..], 2),
        (&["diff"][..], 1),
    ] {
        let output = ael!(&empty).args(args).exits(expected_code);
        let stderr = output.stderr();
        assert!(stderr.contains("no `.ael/` here yet"), "{args:?}: {stderr}");
    }

    // Top-level `--help` lists the verbs in order of use, then exit codes and global options.
    let root_help = ael!(&empty, "--help").ok().into_stdout();
    let listed: Vec<&str> = root_help
        .lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(
        listed,
        [
            "setup", "skill", "map", "contract", "inspect", "history", "check", "diff", "watch",
            "pin", "scan", "vet", "init", "doc", "dev", "hook", "serve", "export", "features",
            "doctor", "help",
        ],
        "{root_help}"
    );
    assert!(
        root_help.contains("Exit codes:"),
        "missing exit code legend in --help:\n{root_help}"
    );
    let serve_help = ael!(&empty, "serve", "--help").ok().into_stdout();
    assert!(
        serve_help.contains("--no-daemon"),
        "`ael serve --help` should show the global `--no-daemon` option:\n{serve_help}"
    );

    let live = portable_repo();
    for args in [
        &["map"][..],
        &["contract", "src/lib.rs"],
        &["inspect", "component.fixture"],
        &["history", "component.fixture"],
        &["check", "--json"],
        &["diff", "--base", "HEAD"],
        &["doc", "authoring"],
        &["skill", "show", "code"],
        &["scan", "--json"],
        &["--help"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = ael(live.root()).args(args).stdout(writer).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
    }

    // BrokenPipe must preserve non-zero exit status when `ael check` fails.
    live.write("src/lib.rs", "pub fn broken_rename() {}\n");
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let broken_fail = ael(live.root())
        .args(["check", "--json"])
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(
        broken_fail.status.code(),
        Some(1),
        "failing check piped to closed stdout must preserve exit code 1: {broken_fail:?}"
    );
    assert!(broken_fail.stderr.is_empty());

    // Removed/conflicting CLI flags are rejected at parse time (exit code 2).
    for invalid in [
        &["check", "--format", "json"][..],
        &["inspect"],
        &["inspect", "component.fixture", "--kind", "component"],
        &["inspect", "--all", "--kind", "component"],
        &["inspect", "component.fixture", "--commits", "5"],
        &["contract"],
        &["history"],
        &["map", "--unknown-flag"],
    ] {
        ael!(&live).args(invalid).exits(2);
    }

    let search = ael!(&live, "map", "tick").ok().into_stdout();
    assert!(
        search.starts_with("# Matches: tick\n") && search.contains("operation.tick"),
        "expected the search to surface the matching operation: {search}"
    );
}

#[test]
fn inspect_and_history_take_several_ids() {
    let repo = portable_repo();
    let ids = ["component.fixture", "operation.tick"];
    let inspect = ael!(&repo, "inspect").args(ids).ok();
    assert!(
        inspect
            .stdout()
            .starts_with("# Context: component.fixture, operation.tick\n"),
        "{inspect}"
    );
    let history = ael!(&repo, "history").args(ids).ok();
    assert!(
        history
            .stdout()
            .starts_with("# History: `component.fixture`"),
        "{history}"
    );
    assert!(
        history
            .stdout()
            .contains("\n\n---\n\n# History: `operation.tick`"),
        "{history}"
    );
}

#[test]
fn contract_surfaces_repo_local_extension_fields() {
    let repo = portable_repo();
    repo.write_fixture(
        r#"
            //- .ael/ext/worker.k
            schema WorkerOp[_id: str](ael.Operation):
                id = _id
                executor: str = "io_threads"
                durability_stage: str = "media"
        "#,
    )
    .spec(
        "system.k",
        &PORTABLE_SYSTEM_K
            .replace("import ael.ref", "import ael.ref\nimport ext")
            .replace("ael.Operation(", "ext.WorkerOp("),
    );
    let mut args = vec!["contract", "src/lib.rs"];
    let text = ael!(&repo).args(&args).ok().into_stdout();
    assert!(
        text.contains("executor") && text.contains("\"io_threads\""),
        "{text}"
    );
    assert!(
        text.contains("durability_stage") && text.contains("\"media\""),
        "{text}"
    );
    args.push("--json");
    let json: Value = ael!(&repo).args(args).ok().json();
    assert_eq!(
        json["items"][0]["contract"]["operations"]["operation.tick"]["extra"],
        json!({"durability_stage": "media", "executor": "io_threads"})
    );
}

#[test]
fn scan_jsonl_prints_only_the_selected_section() {
    let repo = setup_repo_with_source();
    repo.write("src/util.rs", "use serde::Serialize;\npub fn util() {}\n");
    let record_types = |args: &[&str]| -> BTreeSet<String> {
        ael!(&repo)
            .args([&["scan", "--jsonl"], args].concat())
            .ok()
            .stdout()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .map(|row| row["record_type"].as_str().unwrap().to_owned())
            .collect()
    };
    let all = record_types(&[]);

    for (args, expected) in [
        (["--section", "files"].as_slice(), "file"),
        (&["--section", "external"], "external_import"),
        (&["--section", "symbols"], "symbol"),
        (&["--symbols"], "symbol"),
    ] {
        assert!(all.contains(expected));
        assert_eq!(record_types(args), BTreeSet::from([expected.to_owned()]));
    }

    ael!(&repo)
        .args(["scan", "--jsonl", "--section", "groups"])
        .exits(2);
}

#[test]
fn scan_anchor_recipes_work_before_and_after_init() {
    let repo = TestRepo::new();
    repo.write("src/main.c", "void tick(void) {}\nvoid tock(void) {}\n")
        .write("src/scenario.tcl", "puts {hello}\n");
    let args = [
        "scan",
        "--anchors",
        "--path",
        "src/main.c",
        "--match",
        "tick",
    ];
    let before = ael!(&repo).args(args).ok().into_stdout();
    assert!(before.contains("owner: unavailable"), "{before}");
    assert!(before.contains(r#"impl.Symbol("tick")"#), "{before}");
    assert!(!before.contains("tock"), "{before}");
    let fallback = ael!(&repo, "scan", "--anchors", "--path", "src/scenario.tcl")
        .ok()
        .into_stdout();
    assert!(
        fallback.contains(r#"impl.File("src/scenario.tcl")"#),
        "{fallback}"
    );
    assert!(fallback.contains("non-AST file"), "{fallback}");
    ael!(&repo, "init").ok();
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("core") { title = "Core", statement = "Main C sources.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
        "#,
    );
    let after = ael!(&repo).args(args).ok().into_stdout();
    assert!(after.contains("owner: component."), "{after}");
    assert!(after.contains(r#"impl.Symbol("tick")"#), "{after}");
}

#[test]
fn inspect_names_the_owner_of_code_anchored_in_another_components_file() {
    let repo = portable_repo();
    repo.write("src/lib.rs", "pub fn other() {}\n")
        .write("engine/clock.rs", "pub fn tick() {}\n")
        .spec(
            "system.k",
            &(PORTABLE_SYSTEM_K.to_owned()
                + r#"
ael.Component("engine") { title = "Engine", statement = "Owns the clock.", binds = [impl.Bind {code = [impl.Glob("engine/**")]}] }
"#),
        );
    let inspected = ael!(&repo, "inspect", "operation.tick").ok().into_stdout();
    assert!(
        inspected.contains("`engine/clock.rs:1-1` (owned by `component.engine`)"),
        "{inspected}"
    );
}

#[test]
fn check_binding_suggestions_are_capped_and_respect_anchor_scope() {
    let repo = portable_repo();
    repo.write(
        "src/lib.rs",
        "pub fn tick_a() {}\npub fn tick_b() {}\npub fn tick_c() {}\n",
    )
    .write(
        "other/verify.rs",
        "pub fn ticks() {}\npub fn verifies() {}\n",
    )
    .spec(
        "system.k",
        &(PORTABLE_SYSTEM_K
            .replace("impl.Symbol(\"tick\")", "impl.Symbol(\"tickz\")")
            .replace(
                "statement = \"Portable fixture.\"",
                "statement = \"Portable fixture.\"\n    preserves = [ref.Invariant(\"verified\")]",
            )
            + r#"
ael.Component("other") { title = "Fixture", statement = "Other.", binds = [impl.Bind {code = [impl.Glob("other/**")]}] }
ael.Invariant("verified") {
    title = "Fixture", statement = "Verified."
    scope = [ref.Component("fixture")]
    binds = [
        impl.Bind {
            verifiers = [
                impl.Symbol("verifys")
                impl.File("other/verfy.rs")
            ]
        }
    ]
}
"#),
    );
    let output = ael!(&repo, "check", "--allow-spec-edit", "--json").exits(1);
    let json: Value = output.json();
    let diagnostics = json["diagnostics"].as_array().unwrap();
    let broken = diagnostics
        .iter()
        .find(|d| d["rule"] == "bind/broken-anchor")
        .unwrap();
    let broken = broken["message"].as_str().unwrap();
    assert!(
        broken.contains("tick_a") && broken.contains("tick_b"),
        "{broken}"
    );
    assert!(
        !broken.contains("tick_c") && !broken.contains("other/verify.rs"),
        "{broken}"
    );
    assert!(broken.contains("fix: impl.Symbol("), "{broken}");
    let missing: Vec<_> = diagnostics
        .iter()
        .filter(|d| d["rule"] == "bind/missing-verifier")
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert_eq!(missing.len(), 2, "{missing:?}");
    assert!(
        missing
            .iter()
            .any(|d| d.contains(r#"fix: impl.Symbol("verifies"#)),
        "{missing:?}"
    );
    assert!(
        missing
            .iter()
            .any(|d| d.contains(r#"fix: impl.File("other/verify.rs")"#)),
        "{missing:?}"
    );
    let text = ael!(&repo, "check", "--allow-spec-edit")
        .run()
        .into_stdout();
    assert!(
        text.lines()
            .any(|line| line == r#"    fix: impl.Symbol("tick_a")"#),
        "{text}"
    );
}

#[test]
fn check_collapses_umbrella_routes_in_text_only() {
    let repo = boundary_repo();
    repo.write("src/caller/aof.c", "#include \"server.h\"\n")
        .write("src/caller/rdb.c", "#include \"server.h\"\n")
        .write("src/caller/direct.c", "#include \"../legacy/ae.h\"\n")
        .write("src/caller/server.h", "#include \"../legacy/ae.h\"\n")
        .write("src/legacy/ae.h", "void ae(void);\n");
    let output = ael!(&repo, "check").exits(1);
    let text = output.stdout();
    assert!(
        text.contains("component.caller -> component.legacy (2 files via src/caller/server.h)"),
        "{text}"
    );
    assert!(
        text.contains("witness: src/caller/aof.c -> src/caller/server.h:1 -> src/legacy/ae.h"),
        "{text}"
    );
    assert!(
        text.contains("hint: Narrow the imports or re-exports in `src/caller/server.h`"),
        "{text}"
    );
    assert!(
        text.contains("`src/caller/direct.c` (component.caller) imports"),
        "{text}"
    );
    assert_eq!(
        text.matches("[ERROR] arch/forbidden-dep  src/").count(),
        3,
        "{text}"
    );
    let json: Value = ael!(&repo, "check", "--json").run().json();
    let paths: std::collections::BTreeSet<_> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule"] == "arch/forbidden-dep")
        .map(|d| d["loc"]["file"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "src/caller/aof.c",
            "src/caller/direct.c",
            "src/caller/rdb.c",
            "src/caller/server.h"
        ]
        .into()
    );
    let ndjson = ael!(&repo, "check", "--ndjson").run().into_stdout();
    assert_eq!(
        ndjson
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>(),
        *json["diagnostics"].as_array().unwrap()
    );
    let sarif: Value = ael!(&repo, "check", "--sarif").run().json();
    let sarif_paths: std::collections::BTreeSet<_> = sarif["runs"][0]["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["ruleId"] == "arch/forbidden-dep")
        .map(|finding| {
            finding["locations"][0]["physicalLocation"]["artifactLocation"]["uri"]
                .as_str()
                .unwrap()
        })
        .collect();
    assert_eq!(sarif_paths, paths);
}

#[test]
fn daemon_check_and_diff_preserve_diagnostic_detail_parity() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("parity", &[]).write_fixture(
        r#"
            //- src/caller/aof.c
            #include "server.h"

            //- src/caller/rdb.c
            #include "server.h"

            //- src/caller/direct.c
            #include "../legacy/ae.h"

            //- src/caller/server.h
            #include "../legacy/ae.h"

            //- src/caller/ok.c
            #include "../allowed/api.h"

            //- src/allowed/api.h
            void allowed_api(void);

            //- src/legacy/ae.h
            void ae(void);

            //- src/ledger/mod.rs
            pub struct Ledger;

            impl Ledger {
                pub fn transfer_count(&self, n: u64) -> u64 {
                    n + 1
                }
            }

            //- tests/ledger_tests.rs
            #[test]
            fn test_wal_before_balance() {
                assert_eq!(1, 1);
            }

            //- .ael/system.k
            ael.Component("caller") {
                title = "Fixture", statement = "Independent caller."
                uses = [ref.Component("allowed")]
                forbids = [ref.Component("legacy", per = ref.Requirement("standalone"), reason = "Keep the caller independent.")]
                satisfies = [ref.Requirement("standalone")]
                binds = [impl.Bind {code = [impl.Glob("src/caller/**")]}]
            }
            ael.Component("allowed") {
                title = "Fixture", statement = "Allowed facade."
                binds = [impl.Bind {code = [impl.Glob("src/allowed/**")]}]
            }
            ael.Component("legacy") {
                title = "Fixture", statement = "Legacy services."
                binds = [impl.Bind {code = [impl.Glob("src/legacy/**")]}]
            }
            ael.Requirement("standalone") {
                title = "Fixture", statement = "Use standalone services."
            }
            ael.Component("ledger") {
                title = "Fixture", statement = "Ledger component."
                binds = [impl.Bind {code = [impl.Glob("src/ledger/**")]}]
            }
            ael.Invariant("wal_before_balance") {
                category = "safety", title = "Fixture", statement = "WAL must flush before balance update."
                scope = [ref.Component("ledger")]
                binds = [impl.Bind {verifiers = [impl.Symbol("test_wal_before_balance")]}]
            }
            ael.Operation("transfer") {
                owner = ref.Component("ledger")
                title = "Fixture", statement = "Transfer funds."
                preserves = [ref.Invariant("wal_before_balance")]
                binds = [impl.Bind {code = [impl.Symbol("Ledger::transfer_count")]}]
            }
        "#,
    );
    let root = repo.root().to_path_buf();
    let _guard = DaemonStopGuard { root: root.clone() };
    ael_stdout(&root, &["pin"]);
    repo.commit("baseline");
    repo.write(
        "src/ledger/mod.rs",
        "pub struct Ledger;\n\nimpl Ledger {\n    pub fn transfer_count(&self, n: u64) -> u64 {\n        n + 2\n    }\n}\n",
    );

    let local_check = run_ael(&root, &["check"]);
    let daemon_check = run_ael_with_daemon(&root, &["check"]);
    assert_eq!(
        daemon_check.status.code(),
        local_check.status.code(),
        "check exit codes differ: local={local_check:?} daemon={daemon_check:?}"
    );
    assert_eq!(
        daemon_check.stdout, local_check.stdout,
        "check stdout must match byte-for-byte between local and daemon"
    );
    assert_eq!(
        daemon_check.stderr, local_check.stderr,
        "check stderr must match byte-for-byte between local and daemon"
    );
    let check_text = String::from_utf8(local_check.stdout).unwrap();
    assert!(
        check_text
            .contains("component.caller -> component.legacy (2 files via src/caller/server.h)"),
        "{check_text}"
    );
    assert!(
        check_text
            .contains("witness: src/caller/aof.c -> src/caller/server.h:1 -> src/legacy/ae.h"),
        "{check_text}"
    );
    assert!(
        check_text.contains("hint: Narrow the imports or re-exports in `src/caller/server.h`"),
        "{check_text}"
    );

    let local_diff = run_ael(&root, &["diff"]);
    let daemon_diff = run_ael_with_daemon(&root, &["diff"]);
    assert_eq!(
        daemon_diff.status.code(),
        local_diff.status.code(),
        "diff exit codes differ: local={local_diff:?} daemon={daemon_diff:?}"
    );
    assert_eq!(
        daemon_diff.stdout, local_diff.stdout,
        "diff stdout must match byte-for-byte between local and daemon"
    );
    assert_eq!(
        daemon_diff.stderr, local_diff.stderr,
        "diff stderr must match byte-for-byte between local and daemon"
    );
    let diff_text = String::from_utf8(local_diff.stdout).unwrap();
    assert!(
        diff_text.contains("**`src/ledger/mod.rs`**")
            && diff_text.contains("transfer_count")
            && diff_text.contains("### Verifiers to run")
            && diff_text.contains("`symbol:test_wal_before_balance`"),
        "{diff_text}"
    );

    let status: Value =
        serde_json::from_str(&ael_daemon_stdout(&root, &["serve", "--status", "--json"])).unwrap();
    assert_eq!(status["running"], true, "expected live daemon: {status}");
}

#[test]
fn vet_reports_coverage_without_creating_a_spec() {
    let repo = TestRepo::non_git();
    repo.write("src/lib.rs", "pub fn example() {}");
    let report: Value = ael!(&repo, "vet", "--json").ok().json();
    assert_eq!(report["unowned_files"], 1);
    assert_eq!(report["advisories"], json!([]));
    assert!(!repo.path(".ael").exists());
}

#[test]
fn vet_reports_non_blocking_phase_advisories() {
    let repo = portable_repo();
    let mut spec = PORTABLE_SYSTEM_K.replace(
        r#"statement = "Run fixture tick.""#,
        r#"statement = "Run fixture tick.", writes = [ref.State("cycle")]"#,
    );
    spec.push_str(r#"
ael.State("cold") {
    owner = ref.Component("fixture")
    title = "Fixture", statement = "Cold."
    guarantees = { durability = "None. Lost when the process exits.", isolation = "Readers see only complete updates." }
    phases = [ael.Phase("idle")]
}
ael.State("cycle") {
    owner = ref.Component("fixture")
    title = "Fixture", statement = "Cycle."
    guarantees = { durability = "None. Lost when the process exits.", isolation = "Readers see only complete updates." }
    phases = [ael.Phase("idle"), ael.Phase("active"), ael.Phase("isolated")]
    transitions = [ael.Transition { from = ref.Phase("idle"), to = ref.Phase("active"), via = [ref.Operation("tick")] }]
}
"#);
    repo.spec("system.k", &spec);
    let default = ael!(&repo, "check", "--allow-spec-edit").ok().into_stdout();
    assert!(!default.contains("depth/"), "{default}");
    let depth = ael!(&repo, "vet", "--full").ok().into_stdout();
    let lines: Vec<_> = depth
        .lines()
        .filter(|line| line.contains("depth/"))
        .collect();
    assert_eq!(
        lines,
        [
            "  [advisory] depth/no-transitions: state.cold declares phases but has no transitions",
            "  [advisory] depth/isolated-phase: state.cycle phase \"isolated\" has no incoming or outgoing transition",
        ]
    );
    let json: Value = ael!(&repo, "vet", "--json").ok().json();
    assert_eq!(json["advisories"].as_array().unwrap().len(), 2);
}

#[test]
fn vet_flags_catchall_root_component_and_allows_extensible_subsystems() {
    let repo = portable_repo();
    repo.write_fixture(
        r#"
            //- src/lib.rs
            pub fn root_helper() {}

            //- src/core.rs
            pub fn core_run() {}

            //- src/plugins/mod.rs
            pub fn load_plugins() {}

            //- src/plugins/auth.rs
            pub fn auth_plugin() {}

            //- .ael/system.k
            ael.Component("src_tree") {
                title = "Source Tree"
                statement = "Catch-all directory wrapper for src."
                binds = [impl.Bind {code = [impl.Glob("src/*")]}]
            }

            ael.Component("core") {
                title = "Core"
                parent = ref.Component("src_tree")
                statement = "Core subsystem."
                binds = [impl.Bind {code = [impl.Glob("src/core.rs")]}]
            }

            ael.Component("plugins") {
                title = "Plugins"
                statement = "Extensible plugin registry."
                binds = [impl.Bind {code = [impl.Glob("src/plugins/**")]}]
            }

            ael.Component("auth_plugin") {
                title = "Auth Plugin"
                parent = ref.Component("plugins")
                statement = "Authentication plugin."
                binds = [impl.Bind {code = [impl.Glob("src/plugins/auth.rs")]}]
            }
        "#,
    );
    ael!(&repo, "pin").ok();

    let depth = ael!(&repo, "vet", "--full").ok().into_stdout();
    let lines: Vec<_> = depth
        .lines()
        .filter(|line| line.contains("depth/"))
        .collect();
    assert_eq!(
        lines,
        [
            "  [advisory] depth/catchall-component: component.src_tree owns top-level catch-all glob \"src/*\" while other components own narrower paths beneath it; split distinct concerns into separate components instead of wrapping a directory",
        ]
    );
    let json: Value = ael!(&repo, "vet", "--json").ok().json();
    let advisories = json["advisories"].as_array().unwrap();
    assert_eq!(advisories.len(), 1);
    assert_eq!(advisories[0]["kind"], "catchall_component");
    assert_eq!(advisories[0]["entity"]["kind"], "component");
    assert_eq!(advisories[0]["entity"]["id"], "src_tree");
    assert_eq!(advisories[0]["glob"], "src/*");
}

#[test]
fn bind_anchor_purpose_surfaces_in_edit_contract_and_context() {
    let repo = portable_repo();
    repo.write_fixture(
        r#"
            //- src/lib.rs
            pub fn tick() {}
            pub fn assert_tick() {}
            #[test] fn checks_tick() {}

            //- .ael/system.k
            ael.Component("fixture") {
                title = "Fixture"
                statement = "Runs the core tick loop."
                binds = [
                    impl.Bind {
                        code = [impl.Glob("src/lib.rs") {purpose = "Entrypoint and tick assertions."}, impl.Symbol("assert_tick") {purpose = "Cross-checks tick state in debug builds."}]
                    }
                ]
            }
            ael.Invariant("tick_sound") {
                title = "Tick sound"
                category = "safety"
                statement = "Tick guard holds."
                scope = [ref.Component("fixture")]
                binds = [
                    impl.Bind {
                        verifiers = [impl.Symbol("checks_tick") {purpose = "Regression test for tick safety."}]
                    }
                ]
            }
            ael.Operation("tick") {
                owner = ref.Component("fixture")
                title = "Tick"
                statement = "Advances one step."
                preserves = [ref.Invariant("tick_sound")]
                binds = [impl.Bind {code = [impl.Symbol("tick") {purpose = "Primary public tick entrypoint."}]}]
            }
        "#,
    );

    ael!(&repo, "pin").ok();
    ael!(&repo, "check", "--allow-spec-edit", "--strict").ok();
    let text = ael!(&repo, "contract", "src/lib.rs").ok().into_stdout();
    assert!(
        text.contains("Entrypoint and tick assertions."),
        "missing glob purpose in contract text:\n{text}"
    );
    assert!(
        text.contains("purpose: Cross-checks tick state in debug builds."),
        "missing code anchor purpose in contract text:\n{text}"
    );
    assert!(
        text.contains("Regression test for tick safety."),
        "missing check purpose in contract text:\n{text}"
    );

    let json: Value = ael!(&repo, "contract", "src/lib.rs", "--json").ok().json();
    let contract = &json["items"][0]["contract"];
    assert_eq!(
        contract["owners"][0]["purpose"],
        "Entrypoint and tick assertions."
    );
    assert_eq!(
        contract["verifiers"][0]["purpose"],
        "Regression test for tick safety."
    );

    let ctx: Value = ael!(&repo, "inspect", "component.fixture", "--json")
        .ok()
        .json();
    let purposes: Vec<_> = ctx["resolved_anchors"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["purpose"].as_str())
        .collect();
    assert!(
        purposes.contains(&"Cross-checks tick state in debug builds."),
        "missing resolved_anchor purpose: {purposes:?}"
    );
}

fn contract_symbol_fixture_repo(name: &str) -> TestRepo {
    let repo = TestRepo::new();
    repo.copy_dir(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/contract_symbol_ownership")
            .join(name),
    );
    repo
}

#[test]
fn contract_surfaces_mixed_file_symbol_ownership_and_omits_it_for_single_owners() {
    let repo = contract_symbol_fixture_repo("mixed_file");

    let json: Value = ael!(&repo, "contract", "src/server/middleware.ts", "--json")
        .ok()
        .json();
    let contract = &json["items"][0]["contract"];
    let symbol_owners = contract["symbol_owners"].as_array().unwrap();
    assert_eq!(symbol_owners.len(), 2, "{contract}");
    assert_eq!(symbol_owners[0]["symbol"], "verify_jwt");
    assert_eq!(symbol_owners[0]["owners"], json!(["component.auth"]));
    assert_eq!(symbol_owners[0]["purpose"], "Verifies bearer tokens.");
    assert_eq!(symbol_owners[1]["symbol"], "route");
    assert_eq!(symbol_owners[1]["owners"], json!(["component.gateway"]));
    assert!(symbol_owners[1].get("purpose").is_none(), "{contract}");

    let owners = contract["owners"].as_array().unwrap();
    let auth = owners
        .iter()
        .find(|owner| owner["entity"] == "component.auth")
        .unwrap();
    assert_eq!(auth["claim"], "symbol");
    assert_eq!(auth["symbols"], json!(["verify_jwt"]));
    assert_eq!(auth["primary"], true);
    let gateway = owners
        .iter()
        .find(|owner| owner["entity"] == "component.gateway")
        .unwrap();
    assert_eq!(gateway["glob"], "src/server/**");
    assert!(gateway.get("claim").is_none(), "{gateway}");
    assert!(gateway.get("symbols").is_none(), "{gateway}");
    assert_eq!(gateway["primary"], true);

    let forbids = contract["forbids"].as_array().unwrap();
    assert!(forbids.iter().any(|rule| {
        rule["target"] == "component.secret" && rule["declared_by"] == "component.auth"
    }));
    assert!(forbids.iter().any(|rule| {
        rule["target"] == "component.secret" && rule["declared_by"] == "component.gateway"
    }));
    let decisions: Vec<_> = contract["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["entity"].as_str())
        .collect();
    assert!(decisions.contains(&"decision.auth_choice"), "{decisions:?}");
    assert!(
        decisions.contains(&"decision.gateway_choice"),
        "{decisions:?}"
    );

    let text = ael!(&repo, "contract", "src/server/middleware.ts")
        .ok()
        .into_stdout();
    assert!(text.contains("**Symbol ownership**"), "{text}");
    assert!(
        text.contains("`verify_jwt` (L1-1) | `component.auth` — Verifies bearer tokens."),
        "{text}"
    );
    assert!(
        text.contains("`route` (L2-2) | `component.gateway`"),
        "{text}"
    );
    assert!(
        text.contains("owner `component.auth` (symbols `verify_jwt`)"),
        "{text}"
    );
    assert!(
        text.contains("owner `component.gateway` (`src/server/**`)"),
        "{text}"
    );
    assert!(text.contains("by component.auth"), "{text}");
    assert!(text.contains("by component.gateway"), "{text}");
    assert!(text.contains("decision.auth_choice"), "{text}");
    assert!(text.contains("decision.gateway_choice"), "{text}");

    let single_json: Value = ael!(&repo, "contract", "src/auth/login.ts", "--json")
        .ok()
        .json();
    assert!(
        single_json["items"][0]["contract"]
            .get("symbol_owners")
            .is_none(),
        "{single_json}"
    );
    let single_text = ael!(&repo, "contract", "src/auth/login.ts")
        .ok()
        .into_stdout();
    assert!(
        !single_text.contains("**Symbol ownership**"),
        "{single_text}"
    );
}

#[test]
fn contract_and_scan_surface_partial_symbols_and_exact_file_owners() {
    let repo = contract_symbol_fixture_repo("partial_symbols");
    let exact_repo = contract_symbol_fixture_repo("exact_file");

    let partial: Value = ael!(&repo, "contract", "src/shared.ts", "--json")
        .ok()
        .json();
    let contract = &partial["items"][0]["contract"];
    let symbols = contract["symbol_owners"].as_array().unwrap();
    assert_eq!(symbols.len(), 2, "{contract}");
    assert_eq!(symbols[0]["symbol"], "claimed");
    assert_eq!(symbols[0]["owners"], json!(["component.auth"]));
    assert_eq!(symbols[1]["symbol"], "orphan");
    assert_eq!(symbols[1]["owners"], json!([]));
    assert!(contract["notes"].as_array().unwrap().iter().any(|note| {
        note["code"] == "unbound_symbols"
            && note["message"]
                .as_str()
                .is_some_and(|m| m.contains("orphan") && m.contains("bind/unbound-symbol"))
    }));

    let exact: Value = ael!(&exact_repo, "contract", "src/exact.rs", "--json")
        .ok()
        .json();
    let exact_contract = &exact["items"][0]["contract"];
    assert!(exact_contract.get("symbol_owners").is_none());
    assert_eq!(exact_contract["owners"][0]["entity"], "component.auth");
    assert_eq!(exact_contract["owners"][0]["claim"], "file");
    assert_eq!(exact_contract["owners"][0]["file"], "src/exact.rs");
    assert_eq!(
        exact_contract["owners"][0]["purpose"],
        "Owned by exact file claim."
    );
    assert!(
        exact_contract["forbids"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["target"] == "component.secret")
    );

    let full: Value = ael!(&repo, "contract", "src/full.ts", "--json").ok().json();
    let full_contract = &full["items"][0]["contract"];
    assert_eq!(
        full_contract["symbol_owners"][0]["owners"],
        json!(["component.auth"])
    );
    assert!(
        !full_contract["notes"]
            .as_array()
            .is_some_and(|notes| notes.iter().any(|note| note["code"] == "unbound_symbols"))
    );

    let files: BTreeSet<_> = ael!(&repo, "scan", "--jsonl")
        .ok()
        .stdout()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["record_type"] == "ownership" && row["component"] == "auth")
        .map(|row| row["file"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        files,
        BTreeSet::from([
            "src/exact.rs".into(),
            "src/shared.ts".into(),
            "src/full.ts".into()
        ])
    );
    let exact_anchors = ael!(&repo, "scan", "--anchors", "--path", "src/exact.rs")
        .ok()
        .into_stdout();
    assert!(
        exact_anchors.contains("owner: component.auth"),
        "{exact_anchors}"
    );
    assert!(
        exact_anchors.contains("binds = [impl.Bind {code = [...], verifiers = [...]}]"),
        "{exact_anchors}"
    );
    let partial_anchors = ael!(&repo, "scan", "--anchors", "--path", "src/shared.ts")
        .ok()
        .into_stdout();
    assert!(
        partial_anchors.contains("owner: component.auth"),
        "{partial_anchors}"
    );
    assert!(
        partial_anchors.contains("unbound symbols (bind/unbound-symbol): orphan"),
        "{partial_anchors}"
    );
    let full_anchors = ael!(&repo, "scan", "--anchors", "--path", "src/full.ts")
        .ok()
        .into_stdout();
    assert!(
        full_anchors.contains("owner: component.auth"),
        "{full_anchors}"
    );
    assert!(!full_anchors.contains("unbound symbols"), "{full_anchors}");
}

#[test]
fn check_spec_change_exit_codes_and_acceptance() {
    let repo = portable_repo();
    let root = repo.root();

    let clean_text = ael!(root, "check").ok().into_stdout();
    assert!(clean_text.starts_with("ael check: "), "{clean_text}");
    let clean_json: Value = ael!(root, "check", "--json").ok().json();
    assert_eq!(clean_json["status"], "evaluated");
    assert!(clean_json.get("role").is_none(), "{clean_json}");

    // A signature change on a pinned anchored symbol is an error: exit 1 with or without `--strict`.
    repo.write("src/lib.rs", "pub fn tick(_x: i32) {}\n");
    ael!(root, "check").exits(1);
    ael!(root, "check", "--strict").exits(1);

    // An uncommitted `.ael/` edit exits 3 without a terminal and requests human review.
    repo.write_fixture(
        r#"
            //- src/lib.rs
            pub fn tick() {}

            //- .ael/extra.k
            ael.Assumption("edit") {
                title = "Fixture", statement = "s"
                if_broken = "b"
            }
        "#,
    );
    let refused = ael!(root, "check", "--strict").exits(3);
    assert!(refused.stderr().is_empty(), "{refused}");
    support::assert_human_review(refused.stdout());
    ael!(root, "check", "--base", "HEAD").exits(3);

    let refused_json = ael!(root, "check", "--json").exits(3);
    assert!(refused_json.stderr().is_empty(), "{refused_json}");
    let refused_json: Value = refused_json.json();
    assert!(
        refused_json["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule"] == "spec/readonly"),
        "{refused_json}"
    );

    for accept in ["--allow-spec-edit", "-y"] {
        let accepted = ael!(root, "check", accept, "--json").ok();
        let accepted: Value = accepted.json();
        assert_eq!(accepted["diagnostics"], json!([]), "{accepted}");
    }

    for removed in [
        &["--role", "coder", "check"][..],
        &["check", "--readonly-spec"],
        &["check", "--require-armed"],
    ] {
        ael!(root).args(removed).exits(2);
    }

    // `init` and `pin` take no role.
    ael!(root, "pin").ok();
    assert!(repo.path(".ael/ael.pins").is_file());
    let fresh = TestRepo::non_git();
    ael!(&fresh, "init").ok();
    assert!(fresh.path(".ael").is_dir());
}

#[test]
fn check_asks_to_accept_a_spec_change_at_a_terminal() {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use std::io::Read as _;

    let repo = portable_repo();
    repo.write_fixture(
        r#"
            //- .ael/extra.k
            ael.Assumption("edit") {
                title = "Fixture", statement = "s"
                if_broken = "b"
            }
        "#,
    );
    let at_terminal = |args: &[&str], answer: &str| {
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let name = ptsname(&master, Vec::new()).unwrap();
        let terminal = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(name.to_str().unwrap())
            .unwrap();
        let mut master = fs::File::from(master);
        let mut reader = master.try_clone().unwrap();
        // Read while `ael` runs: macOS drops unread output once the terminal closes, while Linux
        // keeps it until read. Either way, reading ends with EIO after the terminal closes.
        let reading = std::thread::spawn(move || {
            let mut shown = Vec::new();
            let _ = reader.read_to_end(&mut shown);
            shown
        });
        master.write_all(answer.as_bytes()).unwrap();
        let out = ael(repo.root())
            .args(args)
            .stdin(terminal.try_clone().unwrap())
            .stderr(terminal)
            .output()
            .unwrap();
        let shown = reading.join().unwrap();
        (out, String::from_utf8_lossy(&shown).into_owned())
    };
    for (answer, code) in [("y\n", 0), ("yes\n", 0), ("n\n", 3), ("\n", 3)] {
        let (out, shown) = at_terminal(&["check"], answer);
        assert_eq!(
            out.status.code(),
            Some(code),
            "{answer:?}: {out:?}\n{shown}"
        );
        assert!(
            shown.contains(".ael/extra.k") && shown.contains("Allow spec edit? [y/N]"),
            "{shown}"
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(stdout.contains("spec/readonly"), code == 3, "{stdout}");
    }
    for machine in ["--json", "--ndjson", "--sarif"] {
        let (out, shown) = at_terminal(&["check", machine], "y\n");
        assert_eq!(out.status.code(), Some(3), "{machine}: {out:?}");
        assert!(!shown.contains("Allow spec edit"), "{machine}: {shown}");
    }
}

#[test]
fn check_base_comes_from_the_flag_or_ael_base() {
    let mut repo = portable_repo();
    repo.spec(
        "system.k",
        &PORTABLE_SYSTEM_K.replace("Portable fixture.", "Updated fixture."),
    );
    repo.commit("update the spec");
    let root = repo.root();
    let with_env = |base: &str| ael!(root, "check", "--json").env("AEL_BASE", base);

    ael!(root, "check").ok();
    ael!(root, "check", "--base", "HEAD~1").exits(3);
    with_env("HEAD~1").exits(3);
    with_env("HEAD").ok();

    let missing = ael!(root, "check", "--base", "no-such-rev").exits(2);
    assert!(missing.stderr().contains("no-such-rev"), "{missing}");
}

#[test]
fn check_without_an_implicit_base_allows_spec_edits() {
    let unborn = TestRepo::new();
    unborn
        .write("src/lib.rs", "pub fn tick() {}\n")
        .with_kcl_mod("portable_fixture", &[])
        .spec("system.k", PORTABLE_SYSTEM_K);
    ael!(&unborn, "check").ok();
    ael!(&unborn, "check", "--base", "HEAD").exits(2);

    let outside_git = TestRepo::non_git();
    outside_git
        .write("src/lib.rs", "pub fn tick() {}\n")
        .with_kcl_mod("portable_fixture", &[])
        .spec("system.k", PORTABLE_SYSTEM_K);
    ael!(&outside_git, "check").ok();
}

/// A portable repo whose last commit adds `requirement.extra` to `.ael/`.
fn repo_with_a_committed_spec_change() -> TestRepo {
    let mut repo = portable_repo();
    repo.write_fixture(
        r#"
            //- .ael/extra.k
            ael.Requirement("extra") { title = "Extra", statement = "An extra requirement." }
        "#,
    );
    repo.commit("add a requirement");
    repo
}

#[test]
fn diff_base_comes_from_the_flag_or_ael_base() {
    let repo = repo_with_a_committed_spec_change();
    let root = repo.root();
    let changes = |output: CliOutput| -> Value {
        assert_eq!(output.code(), 0, "{output}");
        output.json::<Value>()["changes"].clone()
    };

    let added = json!([{
        "change": "added",
        "key": { "kind": "requirement", "id": "extra" },
        "title": "Extra",
        "headline": "An extra requirement."
    }]);
    assert_eq!(changes(ael!(root, "diff", "--json").run()), json!([]));
    assert_eq!(
        changes(ael!(root, "diff", "--base", "HEAD~1", "--json").run()),
        added
    );
    assert_eq!(
        changes(ael!(root, "diff", "--json").env("AEL_BASE", "HEAD~1").run()),
        added
    );
    assert_eq!(
        changes(
            ael!(root, "diff", "--base", "HEAD", "--json")
                .env("AEL_BASE", "HEAD~1")
                .run()
        ),
        json!([])
    );
    assert_eq!(
        changes(ael!(root, "diff", "--base", "HEAD~1", "HEAD", "--json").run()),
        added
    );

    ael!(root, "diff", "HEAD~1", "HEAD").exits(2);
}

#[test]
fn watch_base_comes_from_the_flag_or_ael_base() {
    let repo = repo_with_a_committed_spec_change();
    let root = repo.root();
    let watch = ["watch", "--ndjson", "--max-events", "1"];
    let first_event = |output: CliOutput| -> Value {
        assert!(output.code() == 0, "{output}");
        let line = output.stdout();
        serde_json::from_str(line.lines().next().expect("watch event")).unwrap()
    };
    let readonly = |event: &Value| {
        event["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule"] == "spec/readonly")
    };

    let plain = first_event(ael!(root).args(watch).run());
    assert_eq!(plain["status"], "clean", "{plain}");
    let flag = first_event(
        ael!(root)
            .args([&watch[..], &["--base", "HEAD~1"]].concat())
            .run(),
    );
    assert_eq!(flag["status"], "blocked", "{flag}");
    assert!(readonly(&flag), "{flag}");
    let env = first_event(ael!(root).args(watch).env("AEL_BASE", "HEAD~1").run());
    assert!(readonly(&env), "{env}");
}

#[test]
fn map_inspect_history_and_diff_cli_dispatch() {
    let repo = portable_repo();
    let root = repo.root();

    // Exercise one hermetic real-`git` CLI interop commit so bidirectional gix <-> git CLI state stays covered.
    repo.git(&["commit", "--allow-empty", "-qm", "chore: git cli interop"]);

    // `map`, `inspect` (`--kind`, `--all`, `--snippets`, `--scope`), and `history`
    let map_json: Value = ael!(root, "map", "--json").ok().json();
    assert_eq!(map_json["components"][0]["id"], "fixture");

    let by_kind: Value = ael!(root, "inspect", "--kind", "component", "--json")
        .ok()
        .json();
    assert_eq!(by_kind["view"], "by_kind");

    let all_json: Value = ael!(root, "inspect", "--all", "--json").ok().json();
    assert_eq!(all_json["view"], "query");
    assert_eq!(all_json["matches"].as_array().map(Vec::len), Some(2));

    let ctx_md = ael!(root, "inspect", "operation.tick", "--snippets")
        .ok()
        .into_stdout();
    assert!(ctx_md.contains("component.fixture"), "{ctx_md}");
    assert!(ctx_md.contains("pub fn tick"), "{ctx_md}");

    let essential: Value = ael!(
        root,
        "inspect",
        "operation.tick",
        "--snippets",
        "--scope",
        "essential",
        "--json"
    )
    .ok()
    .json();
    assert_eq!(essential["scope"], "essential");

    let history_json: Value = ael!(
        root,
        "history",
        "component.fixture",
        "--commits",
        "5",
        "--json"
    )
    .ok()
    .json();
    let history_json = &history_json["items"][0]["history"];
    assert_eq!(
        history_json["entity"],
        json!({"kind": "component", "id": "fixture"})
    );
    assert_eq!(history_json["git"]["status"], "history");

    // `diff`: non-breaking addition exits 0 with `**Gate:** PASS`; entity removal exits 1 with `**Gate:** FAIL`.
    repo.write_fixture(
        r#"
            //- .ael/extra.k
            ael.Assumption("a") {
                title = "Fixture", statement = "s"
                if_broken = "b"
            }
        "#,
    );
    let pass_diff = ael!(root, "diff", "--base", "HEAD", "--fail-on-breaking").ok();
    let pass_md = pass_diff.stdout();
    assert!(pass_md.contains("**Gate:** PASS"), "{pass_md}");

    repo.remove(".ael/extra.k").write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("fixture") { title = "Fixture", statement = "Portable fixture.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
        "#,
    );
    let fail_diff = ael!(root, "diff", "--base", "HEAD", "--fail-on-breaking").exits(1);
    let fail_md = fail_diff.stdout();
    assert!(fail_md.contains("**Gate:** FAIL"), "{fail_md}");

    // Two-revision diff across the real-`git` commit
    let two_rev: Value = ael!(root, "diff", "--base", "HEAD~1", "HEAD", "--json")
        .ok()
        .json();
    assert_eq!(two_rev["base"], "HEAD~1");
    assert_eq!(two_rev["head"]["kind"], "revision");
    assert_eq!(two_rev["head"]["rev"], "HEAD");
    assert_eq!(two_rev["changes"], json!([]));
}

#[test]
fn cli_init_scaffolds_workspace_with_packs_ignores_and_refuses_overwrite() {
    let repo = TestRepo::non_git();
    let root = repo.root();

    ael!(
        root,
        "init",
        "--name",
        "demo-app",
        "--pack",
        "security",
        "--ignore",
        "generated/**"
    )
    .ok();
    assert!(repo.path(".ael/kcl.mod").is_file());
    let manifest = fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    assert!(manifest.contains("name = \"demo_app\""), "{manifest}");
    assert!(manifest.contains("packs = [\"security\"]"), "{manifest}");
    assert!(
        manifest.contains("ignore = [\"generated/**\"]"),
        "{manifest}"
    );

    let conflict = ael!(root, "init").exits(2);
    assert!(
        conflict.stderr().contains("refusing to overwrite existing"),
        "{conflict}"
    );
    assert_eq!(
        fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap(),
        manifest
    );
}

#[test]
fn setup_requires_a_terminal_or_non_interactive() {
    let repo = TestRepo::non_git();
    let out = ael!(&repo, "setup").exits(2);
    let error = out.stderr();
    for alternative in ["ael init", "ael setup --non-interactive"] {
        assert!(error.contains(alternative), "{error}");
    }
    assert!(!repo.path(".ael").exists());
}

fn setup_repo_with_source() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("src/lib.rs", "pub mod api;\npub mod core;\n")
        .write(
            "src/api/mod.rs",
            "use crate::core::tick;\npub fn run() { tick(); }\n",
        )
        .write("src/core/mod.rs", "pub fn tick() {}\n");
    repo
}

#[test]
fn setup_non_interactive_defaults_to_authoring_with_an_agent() {
    let repo = setup_repo_with_source();
    for i in 0..7 {
        repo.write(&format!("extra{i}/mod.rs"), "pub fn prepare() {}\n");
    }
    let output = ael_stdout(repo.root(), &["setup", "--non-interactive"]);
    assert!(output.contains("10 files"), "{output}");
    assert!(output.contains("1 cross-directory import"), "{output}");
    assert!(output.contains("and 5 more directories"), "{output}");
    assert!(output.contains("Use the ael-init skill to"), "{output}");
    assert!(repo.path(".agents/skills/ael-code/SKILL.md").exists());
    for path in [
        ".ael/kcl.mod",
        ".ael/.gitignore",
        ".agents/skills/ael-init/SKILL.md",
    ] {
        assert!(repo.path(path).is_file(), "{path}");
    }
    assert!(!repo.path(".git/hooks/pre-commit").exists());
    assert!(repo.path(".ael/.gen").is_dir());
    for path in [".ael/system.k", ".ael/ael.pins"] {
        assert!(!repo.path(path).exists(), "{path}");
    }
}

#[test]
fn setup_non_interactive_initializes_an_empty_repository_without_a_spec() {
    let repo = TestRepo::new();
    let output = ael!(&repo, "setup", "--non-interactive").ok().into_stdout();
    assert!(output.contains("  0 files in 0 directories"), "{output}");
    assert!(output.contains("Use the ael-init skill to"), "{output}");
    assert!(
        output.contains("Use the ael-understand skill to"),
        "{output}"
    );
    assert!(output.contains("Use the ael-code skill to"), "{output}");
    assert!(output.contains("Use the ael-edit skill to"), "{output}");
    assert!(!output.contains("✓ ael-init"), "{output}");
    assert!(repo.path(".ael/kcl.mod").is_file());
    assert!(!repo.path(".ael/system.k").exists());
    assert!(repo.path(".agents/skills/ael-init/SKILL.md").is_file());
    let manifest = fs::read(repo.path(".ael/kcl.mod")).unwrap();
    let rerun = ael!(&repo, "setup", "--non-interactive").ok().into_stdout();
    assert!(rerun.contains(".ael/ already present"), "{rerun}");
    assert!(rerun.contains("Use the ael-init skill to"), "{rerun}");
    assert_eq!(fs::read(repo.path(".ael/kcl.mod")).unwrap(), manifest);
}

#[test]
fn setup_preserves_an_edited_universal_skill() {
    let repo = TestRepo::non_git();
    let args = ["setup", "--non-interactive"];
    ael!(&repo).args(args).ok();
    let path = ".agents/skills/ael-init/SKILL.md";
    repo.write(path, "My edited skill\n");
    let output = ael!(&repo).args(args).ok();
    assert!(output.stdout().contains("externally managed"));
    assert_eq!(
        fs::read_to_string(repo.path(path)).unwrap(),
        "My edited skill\n"
    );
}

#[test]
fn setup_rejects_integrations_outside_the_repository() {
    use std::os::unix::fs::symlink;

    for path in [".agents", ".claude", ".claude/skills"] {
        let repo = TestRepo::non_git();
        let shared = tempfile::tempdir().unwrap();
        let target = shared.path().to_path_buf();
        let link = repo.path(path);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&target, link).unwrap();
        let out = ael!(&repo, "setup", "--non-interactive", "--skills", "all").run();
        assert!(out.code() != 0, "{path}: {out}");
        assert!(!repo.path(".ael").exists(), "{path}: {out}");
        assert!(
            out.stderr().contains("outside the repository"),
            "{path}: {out}"
        );
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
        assert!(!repo.path(".agents/skills/ael-init/SKILL.md").exists());
    }
}

#[test]
fn setup_keeps_first_commit_available() {
    let repo = setup_repo_with_source();
    let shown = ael!(&repo, "setup", "--non-interactive").ok().into_stdout();
    // Setup installs skills only; hooks are a separate `ael hook install`.
    assert!(!repo.path(".git/hooks/pre-commit").exists());
    assert!(!repo.path(".claude/settings.json").exists());
    assert!(shown.contains("ael hook install git-pre-commit"), "{shown}");
    repo.git(&["add", "."]);
    let out = repo.git_raw(&[
        "-c",
        "user.name=Setup Test",
        "-c",
        "user.email=setup@example.test",
        "commit",
        "-m",
        "initial architecture workspace",
    ]);
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn setup_preserves_configured_agent_integrations() {
    let repo = portable_repo();
    ael!(
        &repo,
        "hook",
        "install",
        "all",
        "--bin",
        ael_bin(),
        "--base",
        "HEAD"
    )
    .ok();
    let paths = [".claude/settings.json", ".git/hooks/pre-commit"];
    let before = paths.map(|path| fs::read(repo.path(path)).unwrap());
    let shown = ael!(&repo, "setup", "--non-interactive").ok().into_stdout();
    for (path, expected) in paths.into_iter().zip(before) {
        assert!(!shown.contains(&format!("ok {path}")), "{shown}");
        assert_eq!(fs::read(repo.path(path)).unwrap(), expected, "{path}");
    }
    assert!(
        shown.contains("ok .claude/skills/ael-init/SKILL.md (created)"),
        "{shown}"
    );
    assert!(
        shown.contains("Claude Code installed, Git pre-commit installed"),
        "{shown}"
    );
    assert!(!shown.contains("Run checks automatically"), "{shown}");
}

#[test]
fn setup_rolls_back_init_writes_in_a_preexisting_directory() {
    let repo = TestRepo::non_git();
    repo.write(".ael/.gen", "existing file\n");
    let args = ["setup", "--non-interactive", "--skills", "none"];
    let out = run_ael(repo.root(), &args);
    assert!(!out.status.success(), "{out:?}");
    assert!(!repo.path(".ael/kcl.mod").exists());
    assert!(!repo.path(".ael/.gitignore").exists());
    assert_eq!(
        fs::read_to_string(repo.path(".ael/.gen")).unwrap(),
        "existing file\n"
    );
    fs::remove_file(repo.path(".ael/.gen")).unwrap();
    ael_stdout(repo.root(), &args);
    assert!(repo.path(".ael/kcl.mod").is_file());
    assert!(repo.path(".ael/.gen").is_dir());
}

#[test]
fn setup_reuses_a_running_http_workbench() {
    let repo = portable_repo();
    let ui = tempfile::tempdir().unwrap();
    fs::write(
        ui.path().join("index.html"),
        "<!doctype html><title>Workbench fixture</title>",
    )
    .unwrap();
    let (mut server, addr) = spawn_http_server(
        repo.root(),
        &[std::ffi::OsStr::new("--ui-dir"), ui.path().as_os_str()],
    );
    let shown = drive_setup_terminal(
        &repo,
        &["--skills", "none"],
        &[("Open in Workbench", "localhost\r")],
        false,
        None,
    );
    assert!(shown.contains("✓ ael-init"), "{shown}");
    assert!(shown.contains("Run ael skill show ael-init."), "{shown}");
    assert!(
        shown.contains(&format!("Workbench is already running at http://{addr}")),
        "{shown}"
    );
    assert!(server.child.try_wait().unwrap().is_none());
    assert_eq!(http_request(&addr, "GET", "/api/w/self/map").0, 200);
}

#[test]
fn setup_distinguishes_an_api_only_server_from_the_workbench() {
    let repo = portable_repo();
    let (mut server, addr) = spawn_http_server(repo.root(), &[std::ffi::OsStr::new("--api-only")]);
    let shown = drive_setup_terminal(
        &repo,
        &["--skills", "none"],
        &[("Open in Workbench", "localhost\r")],
        false,
        None,
    );
    assert!(
        shown.contains("The Workbench page is unavailable"),
        "{shown}"
    );
    assert!(server.child.try_wait().unwrap().is_none());
    assert_eq!(http_raw_request(&addr, "GET", "/").0, 404);
}

/// Commit the staged changes with the test binary's `ael` on the hook's `PATH`.
fn commit_with_hook(repo: &TestRepo) -> std::process::Output {
    let path = std::env::join_paths(
        std::iter::once(Path::new(ael_bin()).parent().unwrap().to_path_buf()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ),
    )
    .unwrap();
    Command::new("git")
        .current_dir(repo.root())
        .env("PATH", &path)
        .env("AEL_NO_DAEMON", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("AEL_BASE")
        .args([
            "-c",
            "user.name=Hook Test",
            "-c",
            "user.email=hook@example.test",
            "commit",
            "-m",
            "test",
        ])
        .output()
        .unwrap()
}

#[test]
fn setup_hook_checks_staged_architecture_and_allows_it_to_be_unstaged() {
    let repo = setup_repo_with_source();
    ael!(&repo, "setup", "--non-interactive").ok();
    ael!(&repo, "hook", "install", "git-pre-commit").ok();
    let spec = r#"import ael
import ael.impl
import ael.ref

ael.Component("app") { title = "App", statement = "Application crate.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
"#;
    repo.write(".ael/system.k", spec);
    ael!(&repo, "pin").ok();
    repo.git(&["config", "ael.allowSpecEdit", "true"]);
    let commit = || commit_with_hook(&repo);
    repo.write("README.md", "An unrelated file\n")
        .git(&["add", "README.md"]);
    let out = commit();
    assert!(out.status.success(), "{out:?}");

    repo.write(".ael/system.k", &format!("{spec}\nael.Requirement(\"orphan\") {{ title = \"Fixture\", statement = \"No implementation.\" }}\n"))
        .git(&["add", ".ael"]);
    let broken = commit();
    assert!(!broken.status.success(), "{broken:?}");
    assert!(
        String::from_utf8_lossy(&broken.stderr).contains("lint/orphan-requirement"),
        "{broken:?}"
    );

    repo.write(".ael/system.k", spec).git(&["add", ".ael"]);
    let out = commit();
    assert!(out.status.success(), "{out:?}");
    let head = repo.git(&["rev-parse", "HEAD"]).stdout;
    // Staged deletion of `.ael/` must be caught by the pre-commit hook!
    repo.git(&["rm", "-r", ".ael"]);
    let deleted = commit();
    assert!(!deleted.status.success(), "{deleted:?}");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).stdout, head);
}

#[test]
fn git_pre_commit_accepts_a_crlf_verifier_under_autocrlf() {
    let repo = setup_repo_with_source();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write("proof.txt", "line 1\r\nline 2\r\n");
    ael!(&repo, "setup", "--non-interactive").ok();
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("app") {
                title = "App"
                statement = "App."
                preserves = [ref.Invariant("safe")]
                binds = [impl.Bind {code = [impl.Glob("src/**")]}]
            }
            ael.Invariant("safe") {
                category = "safety", title = "Safe", statement = "Safe.", scope = [ref.Component("app")]
                binds = [impl.Bind {verifiers = [impl.File("proof.txt")]}]
            }
        "#,
    );
    ael!(&repo, "pin").ok();
    ael!(&repo, "hook", "install", "git-pre-commit").ok();

    // The hook reads the LF index blob, while the pin came from the CRLF working tree.
    repo.git(&["add", "."]);
    assert_eq!(
        repo.git(&["show", ":proof.txt"]).stdout,
        b"line 1\nline 2\n"
    );
    let out = commit_with_hook(&repo);
    assert!(out.status.success(), "{out:?}");

    repo.write("proof.txt", "line 1\r\nline 2 edited\r\n")
        .git(&["add", "proof.txt"]);
    let edited = commit_with_hook(&repo);
    assert!(!edited.status.success(), "{edited:?}");
    assert!(
        String::from_utf8_lossy(&edited.stderr).contains("drift/verifier-modified"),
        "{edited:?}"
    );
}

#[test]
fn setup_styles_output_only_at_a_color_terminal() {
    let args = ["--non-interactive", "--skills", "none"];

    // `FORCE_COLOR` does not style output that goes through a pipe.
    let repo = setup_repo_with_source();
    let piped = ael!(&repo)
        .arg("setup")
        .args(args)
        .env("TERM", "xterm-256color")
        .env("FORCE_COLOR", "1")
        .env_remove("NO_COLOR")
        .ok();
    for stream in [piped.stdout(), piped.stderr()] {
        assert!(!stream.contains("\x1b["), "{piped}");
    }

    let plain = setup_at_terminal(&setup_repo_with_source(), &args, &[], false);
    assert!(plain.contains("ok .ael/kcl.mod (created)"), "{plain}");
    assert!(!plain.contains("\x1b["), "{plain:?}");

    let repo = setup_repo_with_source();
    let styled = setup_at_terminal(&repo, &["--no-serve"], &["\r", "\r"], true);
    for expected in [
        "\x1b[32mok",
        "\x1b[7m ael-init \x1b[",
        "Scanning repository AST...",
        "Agentic Engineering Language (AEL)",
    ] {
        assert!(styled.contains(expected), "{expected:?} in {styled:?}");
    }
}

#[test]
fn setup_cancels_before_writing() {
    for cancel in ["\x03", "\x1b"] {
        let repo = setup_repo_with_source();
        let shown = setup_at_terminal(&repo, &["--no-serve"], &[cancel], false);
        assert!(shown.contains("Setup stopped."), "{shown}");
        for path in [".ael", ".agents", ".claude", ".git/hooks/pre-commit"] {
            assert!(
                !repo.path(path).exists(),
                "setup wrote {path} before cancellation\n{shown}"
            );
        }
    }
}

#[test]
fn setup_previews_integrations_and_declining_apply_writes_nothing() {
    let repo = setup_repo_with_source();
    repo.write("CLAUDE.md", "Project instructions\n");
    let shown = setup_at_terminal(&repo, &["--no-serve"], &["\r", "n\r"], false);
    for expected in [
        "Agentic Engineering Language (AEL)",
        "Intent",
        "Architecture",
        "Behavior",
        "Reasoning",
        "Coding agents write code faster than people can understand it.",
        "What setup will do",
        "Install agent skills for:",
        "Step 2: Planned changes",
        ".agents/skills/ael-init/SKILL.md",
        ".claude/skills/ael-code/SKILL.md",
        "Setup stopped. No files were written.",
    ] {
        assert!(
            shown.contains(expected),
            "missing {expected:?} in:\n{shown}"
        );
    }
    for unexpected in [
        ".claude/settings.json",
        ".git/hooks/pre-commit",
        "SessionStart",
    ] {
        assert!(
            !shown.contains(unexpected),
            "setup offered {unexpected:?}:\n{shown}"
        );
    }
    for path in [".ael", ".agents", ".claude", ".git/hooks/pre-commit"] {
        assert!(
            !repo.path(path).exists(),
            "setup wrote {path} after declining apply\n{shown}"
        );
    }
}

#[test]
fn setup_initializes_and_hands_off_at_a_terminal() {
    let repo = setup_repo_with_source();
    let shown = setup_at_terminal(&repo, &[], &["\r", "\r"], false);
    assert!(shown.contains("X-ray"), "{shown}");
    assert!(shown.contains("Findings"), "{shown}");
    assert!(
        shown.contains("Start your coding agent at the repository root and paste a prompt:"),
        "{shown}"
    );
    assert!(!shown.contains("How should AEL start?"), "{shown}");
    assert!(shown.contains("Use the ael-init skill to"), "{shown}");
    assert!(shown.contains("Use the ael-understand skill to"), "{shown}");
    assert!(shown.contains("Use the ael-code skill to"), "{shown}");
    assert!(shown.contains("Use the ael-edit skill to"), "{shown}");
    assert!(!shown.contains("✓ ael-init"), "{shown}");
    assert!(!shown.contains("Open in Workbench"), "{shown}");
    assert!(repo.path(".ael/kcl.mod").is_file());
    assert!(!repo.path(".ael/system.k").exists());
    assert!(repo.path(".agents/skills/ael-init/SKILL.md").is_file());
    assert!(!repo.path(".claude").exists());

    // Toggling Claude Code on in a fresh repo installs both skill sets and offers its hook.
    let toggled = setup_repo_with_source();
    let shown = setup_at_terminal(&toggled, &["--no-serve"], &["\x1b[B \r", "\r"], false);
    assert!(
        shown.contains("none detected (installed .agents/skills and .claude/skills)"),
        "{shown}"
    );
    assert!(shown.contains("ael hook install claude-code"), "{shown}");
    assert!(toggled.path(".claude/skills/ael-code/SKILL.md").is_file());

    // Machine-level ~/.claude pre-checks Claude Code automatically in a fresh repo.
    let machine_claude = setup_repo_with_source();
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(".claude")).unwrap();
    let shown = drive_setup_terminal(
        &machine_claude,
        &["--no-serve"],
        &[
            ("Install agent skills for:", "\r"),
            ("Apply these changes?", "\r"),
        ],
        false,
        Some(home.path()),
    );
    assert!(
        shown.contains(".claude/skills/ael-code/SKILL.md")
            && machine_claude
                .path(".claude/skills/ael-code/SKILL.md")
                .is_file(),
        "{shown}"
    );

    // Explicit --skills skips the interactive skill picker.
    let explicit = setup_repo_with_source();
    let shown = drive_setup_terminal(
        &explicit,
        &["--no-serve", "--skills", "auto"],
        &[("Apply these changes?", "\r")],
        false,
        None,
    );
    assert!(!shown.contains("Install agent skills for:"), "{shown}");
    assert!(!explicit.path(".claude").exists());
}

fn setup_at_terminal(repo: &TestRepo, args: &[&str], keys: &[&str], color: bool) -> String {
    let steps: Vec<_> = ["Install agent skills for:", "Apply these changes?"]
        .into_iter()
        .zip(keys.iter().copied())
        .collect();
    drive_setup_terminal(repo, args, &steps, color, None)
}

fn drive_setup_terminal(
    repo: &TestRepo,
    args: &[&str],
    steps: &[(&str, &str)],
    color: bool,
    home: Option<&Path>,
) -> String {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use std::io::Read as _;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    struct TerminalChild(std::process::Child);
    impl Drop for TerminalChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let isolated = tempfile::tempdir().unwrap();
    let default_home = isolated.path().join("home");
    let home = match home {
        Some(dir) => dir,
        None => {
            fs::create_dir(&default_home).unwrap();
            &default_home
        }
    };
    let bin = isolated.path().join("bin");
    fs::create_dir(&bin).unwrap();
    if let Some(paths) = std::env::var_os("PATH")
        && let Some(git) = std::env::split_paths(&paths)
            .map(|dir| dir.join("git"))
            .find(|path| path.is_file())
    {
        std::os::unix::fs::symlink(git, bin.join("git")).unwrap();
    }

    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY;
    // rustix offers `CLOEXEC` for `openpt` on these systems only; macOS has no such flag.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd",
        target_os = "netbsd"
    ))]
    let flags = flags | OpenptFlags::CLOEXEC;
    let master = openpt(flags).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let terminal = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    let mut command = ael(repo.root());
    command
        .arg("setup")
        .args(args)
        .env("HOME", home)
        .env("PATH", &bin)
        .env("TERM", "xterm-256color")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("FORCE_COLOR")
        .env_remove("CLICOLOR_FORCE")
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal);
    if color {
        command.env_remove("NO_COLOR").env("CLICOLOR", "1");
    } else {
        command.env("NO_COLOR", "1");
    }
    let mut child = TerminalChild(command.spawn().unwrap());
    drop(command);
    let mut master = fs::File::from(master);
    let mut reader = master.try_clone().unwrap();
    let (send, receive) = mpsc::channel();
    let read = std::thread::spawn(move || {
        let mut buf = [0; 4096];
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            if send.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut transcript = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    for &(prompt, keys) in steps {
        while !String::from_utf8_lossy(&transcript).contains(prompt) {
            let chunk = receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|err| {
                    panic!(
                        "waiting for {prompt}: {err}\n{}",
                        String::from_utf8_lossy(&transcript)
                    )
                });
            transcript.extend(chunk);
        }
        master.write_all(keys.as_bytes()).unwrap();
    }
    loop {
        match receive.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(chunk) => transcript.extend(chunk),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(err) => panic!(
                "setup did not exit: {err}\n{}",
                String::from_utf8_lossy(&transcript)
            ),
        }
    }
    read.join().unwrap();
    let shown = String::from_utf8(transcript).unwrap();
    assert!(child.0.wait().unwrap().success(), "{shown}");
    shown
}

#[test]
fn cli_init_derives_manifest_name_and_auto_seeds_ignores() {
    let repo = TestRepo::non_git();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"my-scanned-crate\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .write("src/lib.rs", "pub fn boot() {}\n")
    .write("fixtures/data.rs", "pub fn data() {}\n")
    .write("scratch/tmp.rs", "pub fn scratch() {}\n");

    let init_out = ael!(&repo, "init", "--ignore", "scratch/**")
        .ok()
        .into_stdout();
    assert!(init_out.contains("kcl.mod"), "{init_out}");
    assert!(!repo.path(".ael/system.k").exists());

    let manifest = fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    assert!(
        manifest.contains("name = \"my_scanned_crate\""),
        "{manifest}"
    );
    assert!(manifest.contains("fixtures/**"), "{manifest}");
    assert!(manifest.contains("scratch/**"), "{manifest}");
}

#[test]
fn refused_pin_exits_1_and_leaves_the_pin_alone() {
    let repo = portable_repo();
    let root = repo.root().to_path_buf();
    let _guard = DaemonStopGuard { root: root.clone() };
    let pin_before = fs::read(repo.path(".ael/ael.pins")).unwrap();
    let assert_refused = |out: Output, why: &str| {
        assert_eq!(out.status.code(), Some(1), "{why}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("refusing to update `.ael/ael.pins`"),
            "{why}: {out:?}"
        );
        assert_eq!(
            fs::read(repo.path(".ael/ael.pins")).unwrap(),
            pin_before,
            "{why}"
        );
    };

    repo.spec("broken.k", "this is not kcl\n");
    assert_refused(run_ael(&root, &["pin"]), "spec does not compile");
    assert_refused(
        run_ael_with_daemon(&root, &["pin"]),
        "spec does not compile, through the daemon",
    );
    fs::remove_file(repo.path(".ael/broken.k")).unwrap();

    repo.write("src/lib.rs", "pub fn tock() {}\n");
    assert_refused(run_ael(&root, &["pin"]), "unresolved anchor");
}

#[test]
fn cli_pin_writes_signatures_not_bodies_and_check_reports_needs_pin() {
    let repo = portable_repo();
    let root = repo.root();

    // Missing pinfile: plain `check` passes with a `pin/needs-update` warning, `--strict` fails.
    // Removing the committed pin is a `.ael/` change, so both checks accept it.
    fs::remove_file(repo.path(".ael/ael.pins")).unwrap();
    ael!(root, "check", "--allow-spec-edit").ok();
    let missing = ael!(root, "check", "--allow-spec-edit", "--strict", "--json").exits(1);
    let missing: Value = missing.json();
    assert_eq!(missing["diagnostics"][0]["rule"], "pin/needs-update");
    assert!(!repo.path(".ael/ael.pins").exists());

    // `pin` writes `.ael/ael.pins`; `--check` no longer exists.
    let pin_text = ael!(root, "pin").ok().into_stdout();
    assert!(pin_text.contains(".ael/ael.pins"), "{pin_text}");
    assert!(repo.path(".ael/ael.pins").is_file());
    let pin_json: Value = ael!(root, "pin", "--json").ok().json();
    assert_eq!(pin_json["path"], ".ael/ael.pins");
    assert_eq!(pin_json["signatures"], 1);
    ael!(root, "pin", "--check").exits(2);
    ael!(root, "check", "--strict").ok();

    // A body edit changes nothing the pin file records: strict passes and repinning is a no-op.
    let before_bytes = fs::read(repo.path(".ael/ael.pins")).unwrap();
    repo.write("src/lib.rs", "pub fn tick() { let _x = 1; }\n");
    ael!(root, "check", "--strict").ok();
    let repin: ael_engine::PinReport = ael!(root, "pin", "--json").ok().json();
    assert!(repin.delta.unwrap().items.is_empty());
    assert_eq!(fs::read(repo.path(".ael/ael.pins")).unwrap(), before_bytes);
}

#[test]
fn pin_dry_run_previews_exact_deltas_without_writing_and_matches_uds_daemon() {
    let repo = portable_repo();
    let root = repo.root().to_path_buf();
    let pins_path = repo.path(".ael/ael.pins");
    let guard = DaemonGuard::new(ael_bin(), &root);

    // 1. Initial dry-run before `.ael/ael.pins` exists must not create it.
    fs::remove_file(&pins_path).unwrap();
    let dry_text = ael!(&root, "pin", "--dry-run").ok().into_stdout();
    assert!(dry_text.contains("would write .ael/ael.pins"), "{dry_text}");
    assert!(!pins_path.exists());

    // 2. Write initial pins, mutate signature, verify local + UDS daemon parity without writing.
    ael!(&root, "pin").ok();
    let before_bytes = fs::read(&pins_path).unwrap();
    repo.write("src/lib.rs", "pub fn tick(step: u64) -> u64 { step }\n");

    let local_preview: Value = ael!(&root, "pin", "--dry-run", "--json").ok().json();
    assert_eq!(fs::read(&pins_path).unwrap(), before_bytes);

    let daemon_preview: Value = guard
        .ael(&root)
        .args(["pin", "--dry-run", "--json"])
        .ok()
        .json();
    assert_eq!(local_preview, daemon_preview);
    assert_eq!(fs::read(&pins_path).unwrap(), before_bytes);

    // Confirm the live UDS daemon handled `/_cli/pin` directly (no silent local fallback).
    let status: Value = guard
        .ael(&root)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    assert_eq!(status["running"], true, "{status}");
    #[cfg(unix)]
    {
        use std::io::Read as _;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;
        let mut sock = UnixStream::connect(status["socket"].as_str().unwrap()).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let body = r#"{"dry_run":true}"#;
        write!(
            sock,
            "POST /_cli/pin HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut resp = String::new();
        sock.read_to_string(&mut resp).unwrap();
        let (_, resp_body) = resp.split_once("\r\n\r\n").expect("HTTP body");
        assert_eq!(
            serde_json::from_str::<Value>(resp_body).unwrap(),
            local_preview
        );
        assert_eq!(fs::read(&pins_path).unwrap(), before_bytes);
    }

    let actual: Value = ael!(&root, "pin", "--json").ok().json();
    assert_eq!(local_preview, actual);

    // 3. Preview error wording says "preview", not "update", on broken anchors.
    repo.write("src/lib.rs", "pub fn renamed_away() {}\n");
    let err = ael!(&root, "pin", "--dry-run").run();
    assert!(err.code() != 0);
    let stderr = err.stderr();
    assert!(
        stderr.contains("refusing to preview `.ael/ael.pins`"),
        "{stderr}"
    );
}

#[test]
fn doctor_verifies_an_initialized_pinned_and_integrated_workspace() {
    let repo = initialized_doctor_repo();
    ael!(&repo, "pin").ok();
    ael!(&repo, "hook", "install", "all").ok();
    fs::remove_dir_all(repo.path(".ael/.gen")).unwrap();

    let out = run_doctor(&repo, &["--json", "--pretty"], 0);
    assert!(out.stdout().trim().contains('\n'));
    let report: Value = out.json();
    assert_eq!(report["ok"], true);
    for id in [
        "kcl",
        "git",
        "corpus",
        "pin",
        "claude_code",
        "git_pre_commit",
        "daemon",
    ] {
        let check = doctor_check(&report, id);
        assert_eq!(check["status"], "ok", "{check}");
        assert!(check.get("fix").is_none(), "{check}");
    }
    assert_eq!(
        doctor_check(&report, "corpus")["detail"],
        "1 entity compiled"
    );
    assert!(
        doctor_check(&report, "daemon")["detail"]
            .as_str()
            .unwrap()
            .contains("idle/on-demand")
    );
}

#[test]
fn environment_flags_trim_and_ignore_letter_case() {
    let repo = initialized_doctor_repo();
    for (value, on) in [(" True\t", true), ("False", false)] {
        let report: Value = ael!(&repo, "doctor", "--json")
            .env("AEL_NO_DAEMON", value)
            .ok()
            .json();
        let daemon = doctor_check(&report, "daemon")["detail"].as_str().unwrap();
        assert_eq!(daemon.starts_with("disabled"), on, "{value:?}: {daemon}");
    }
}

#[test]
fn doctor_checks_project_skills_without_hooks() {
    let repo = initialized_doctor_repo();
    ael!(&repo, "skill", "install", "--all").ok();
    let check = || {
        let report: Value = run_doctor(&repo, &["--json"], 0).json();
        doctor_check(&report, "skill").clone()
    };
    assert_eq!(check()["status"], "ok");
    repo.write(LEGACY, &managed_skill("legacy"));
    repo.write(".agents/skills/ael-init/SKILL.md", &managed_skill("old"));
    repo.write(".claude/skills/ael-code/SKILL.md", "external");
    fs::remove_file(repo.path(".claude/skills/ael-edit/SKILL.md")).unwrap();
    let health = check();
    assert_eq!(health["status"], "warn");
    for issue in ["legacy", "stale", "externally managed", "missing"] {
        assert!(
            health["detail"].as_str().unwrap().contains(issue),
            "{health}"
        );
    }

    #[cfg(unix)]
    {
        // Chained dangling symlink reports the final missing target, not the intermediate link.
        let skill = repo.path(".claude/skills/ael-edit");
        let mid = repo.path(".claude/skills/mid-link");
        fs::remove_dir(&skill).unwrap();
        std::os::unix::fs::symlink("missing-final", &mid).unwrap();
        std::os::unix::fs::symlink("mid-link", &skill).unwrap();
        let report: Value = ael!(&repo, "doctor", "--json").ok().json();
        let health = doctor_check(&report, "skill");
        assert!(
            health["detail"]
                .as_str()
                .unwrap()
                .contains("is a symbolic link to missing-final, which does not exist"),
            "{health}"
        );
    }
}

#[rstest::rstest]
#[case::uncommitted_spec(
    "spec_changes",
    ".ael/extra.k",
    "import ael\nael.Component(\"extra\") { title = \"Fixture\", statement = \"Untracked component.\" }\n",
    "ael diff"
)]
#[case::pin_drift("pin", "src/lib.rs", "pub fn tick(_x: i32) {}\n", "ael pin")]
fn doctor_warns_with_the_command_that_fixes_an_edit(
    #[case] id: &str,
    #[case] path: &str,
    #[case] contents: &str,
    #[case] fix: &str,
) {
    let mut repo = portable_repo();
    ael!(&repo, "pin").ok();
    repo.commit("pin");
    let warned_fix = || {
        let report: Value = run_doctor(&repo, &["--json"], 0).json();
        let checks = report["checks"].as_array().unwrap();
        checks
            .iter()
            .find(|check| check["id"] == id && check["status"] == "warn")
            .map(|check| check["fix"].clone())
    };
    assert_eq!(warned_fix(), None, "before the edit");
    repo.write(path, contents);
    assert_eq!(warned_fix(), Some(json!(fix)));
}

#[test]
fn doctor_warns_when_installed_hooks_cannot_find_ael() {
    let repo = portable_repo();
    // Only `git` is reachable: AEL embeds KCL, so doctor must not need a `kcl` binary.
    let bin = path_with_only_git();
    let doctor = || {
        ael!(&repo, "doctor")
            .env("HOME", bin.path())
            .env("PATH", bin.path())
            .ok()
            .into_stdout()
    };
    for hook in ["claude-code", "git-pre-commit"] {
        ael!(&repo, "hook", "install", hook, "--bin", ael_bin()).ok();
        let text = doctor();
        assert!(!text.contains("ael is not on PATH"), "{text}");

        ael!(&repo, "hook", "install", hook).ok();
        let text = doctor();
        assert!(
            text.lines()
                .any(|line| line.starts_with("[WARN]") && line.contains("ael is not on PATH")),
            "{text}"
        );
        ael!(&repo, "hook", "uninstall", hook).ok();
    }
}

#[test]
fn doctor_reports_a_disabled_daemon_without_failing() {
    let repo = initialized_doctor_repo();

    let out = run_doctor(&repo, &["--no-daemon"], 0);
    let report = out.stdout();
    assert!(
        report.contains("disabled") && report.contains("--no-daemon"),
        "{report}"
    );
    assert!(
        report
            .lines()
            .filter(|line| line.contains("[OK]"))
            .all(|line| !line.contains("Next:"))
    );
}

fn initialized_doctor_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn tick() {}\n");
    ael!(&repo, "init").ok();
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("core") { title = "Core", statement = "Main crate.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
        "#,
    );
    repo.commit("initialize workspace");
    repo
}

fn doctor_check<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == id)
        .unwrap_or_else(|| panic!("missing check {id}: {report}"))
}

fn run_doctor(repo: &TestRepo, args: &[&str], code: i32) -> CliOutput {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn snapshot(dir: &Path, generated: &Path, files: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path == generated {
                continue;
            }
            if entry.file_type().unwrap().is_dir() {
                snapshot(&path, generated, files);
                files.insert(path, None);
            } else {
                files.insert(path.clone(), Some(fs::read(path).unwrap()));
            }
        }
    }

    let isolated = tempfile::tempdir().unwrap();
    let generated = repo.path(".ael/.gen");
    let mut before = BTreeMap::new();
    snapshot(repo.root(), &generated, &mut before);
    let out = ael!(repo, "doctor")
        .args(args)
        .env_remove("XDG_STATE_HOME")
        .env("HOME", isolated.path())
        .env("TMPDIR", isolated.path())
        .env("XDG_DATA_HOME", isolated.path())
        .env_remove("KCL_PKG_PATH")
        // Exercise the default auto-start policy to catch daemon lifecycle regressions.
        .env_remove("AEL_NO_DAEMON")
        .exits(code);
    assert!(out.stderr().is_empty(), "{out}");
    let mut after = BTreeMap::new();
    snapshot(repo.root(), &generated, &mut after);
    assert_eq!(after, before, "doctor changed the workspace");
    let created: Vec<_> = fs::read_dir(isolated.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(
        created.is_empty(),
        "doctor created entries in the home or temporary directory: {created:?}"
    );
    out
}

fn run_ael_with_daemon(root: &Path, args: &[&str]) -> Output {
    ael_daemon(root).args(args).output().expect("spawn ael")
}

fn ael_daemon_stdout(root: &Path, args: &[&str]) -> String {
    success_stdout(run_ael_with_daemon(root, args), args)
}

struct DaemonStopGuard {
    root: std::path::PathBuf,
}

impl Drop for DaemonStopGuard {
    fn drop(&mut self) {
        let _ = ael_daemon(&self.root).args(["serve", "--stop"]).output();
    }
}

#[test]
fn contract_large_repeated_path_batch_matches_local_over_uds() {
    let repo = portable_repo();
    let root = repo.root();
    let guard = DaemonGuard::new(ael_bin(), root);
    guard.ael(root).args(["check", "--json"]).ok();

    let args = ["contract", "-", "--stdin-format", "json", "--json"];
    let path = format!("{}src//lib.rs", "./".repeat(500));
    let mut paths = vec![path; 2_200];
    paths.extend(["src/new.rs".into(), "src\\lib.rs".into()]);
    let input = serde_json::to_vec(&paths).unwrap();
    assert!(input.len() > 2 * 1024 * 1024);
    let local = ael!(root)
        .args(args)
        .stdin(br#"["src/lib.rs","src/new.rs"]"#)
        .ok();
    let daemon = guard.ael(root).args(args).stdin(input).ok();
    assert_eq!(daemon.stdout(), local.stdout());
}

#[test]
fn uds_accepts_json_bodies_above_the_default_axum_limit() {
    use std::io::Read as _;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let repo = portable_repo();
    let root = repo.root();
    let guard = DaemonGuard::new(ael_bin(), root);
    guard.ael(root).args(["check", "--json"]).ok();
    let status: Value = guard
        .ael(root)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    let mut socket = UnixStream::connect(status["socket"].as_str().unwrap()).unwrap();
    let timeout = Some(Duration::from_secs(5));
    socket.set_read_timeout(timeout).unwrap();
    socket.set_write_timeout(timeout).unwrap();

    let body = format!(
        "{{\"paths\":[\"src/lib.rs\"]}}{}",
        " ".repeat(2 * 1024 * 1024)
    );
    write!(
        socket,
        "POST /_cli/contracts HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ).unwrap();
    // A server rejecting the length can reply before the client finishes writing.
    let sent = socket.write_all(body.as_bytes());
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    sent.unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert_eq!(headers.split_whitespace().nth(1), Some("200"));
    let batch: Value = serde_json::from_str(body).unwrap();
    assert_eq!(batch["items"][0]["file"], "src/lib.rs");
    assert_eq!(batch["items"][0]["status"], "ok");
}

fn http_request(addr: &str, method: &str, path: &str) -> (u16, String, Value) {
    let (status, _head, body) = http_raw_request(addr, method, path);
    let json: Value = serde_json::from_str(&body)
        .unwrap_or_else(|err| panic!("invalid JSON for {method} {path} ({status}): {err}\n{body}"));
    (status, body, json)
}

#[test]
fn per_worktree_daemon_auto_starts_serves_cli_and_stops_cleanly() {
    let repo = portable_repo();
    let root = repo.root();
    let _guard = DaemonStopGuard {
        root: root.to_path_buf(),
    };

    let check_json: Value =
        serde_json::from_str(&ael_daemon_stdout(root, &["check", "--json"])).unwrap();
    assert_eq!(check_json["status"], "evaluated");
    assert!(check_json.get("role").is_none(), "{check_json}");

    let status_json: Value =
        serde_json::from_str(&ael_daemon_stdout(root, &["serve", "--status", "--json"])).unwrap();
    assert!(status_json["pid"].as_u64().is_some());
    assert!(
        status_json["binary_id"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    let socket_path = std::path::PathBuf::from(
        status_json["socket"]
            .as_str()
            .expect("status socket string"),
    );
    assert!(socket_path.exists(), "server socket should exist");
    let daemon_dir = socket_path.parent().expect("socket parent dir");
    let daemon_json_path = daemon_dir.join("daemon.json");
    assert!(
        daemon_json_path.is_file(),
        "daemon.json should live beside socket"
    );
    // `.ael/.gen/` stays strictly compiler-owned (no socket or metadata files).
    assert!(!repo.path(".ael/.gen/ael.sock").exists());
    assert!(!repo.path(".ael/.gen/daemon.json").exists());
    assert!(!repo.path(".ael/.gen/daemon.lock").exists());

    let map_json: Value =
        serde_json::from_str(&ael_daemon_stdout(root, &["map", "--json"])).unwrap();
    assert_eq!(map_json["total_entities"], 2);

    let all_json: Value =
        serde_json::from_str(&ael_daemon_stdout(root, &["inspect", "--all", "--json"])).unwrap();
    assert_eq!(all_json["view"], "query");
    assert_eq!(all_json["matches"].as_array().map(Vec::len), Some(2));

    let history_json: Value = serde_json::from_str(&ael_daemon_stdout(
        root,
        &["history", "component.fixture", "--json"],
    ))
    .unwrap();
    let history_json = &history_json["items"][0]["history"];
    assert_eq!(history_json["entity"]["kind"], "component");
    assert_eq!(history_json["entity"]["id"], "fixture");

    let context_json: Value = serde_json::from_str(&ael_daemon_stdout(
        root,
        &["inspect", "operation.tick", "--json"],
    ))
    .unwrap();
    assert!(
        context_json["entities"]
            .as_array()
            .is_some_and(|arr| !arr.is_empty()),
        "{context_json}"
    );

    let diff_json: Value =
        serde_json::from_str(&ael_daemon_stdout(root, &["diff", "--json"])).unwrap();
    assert_eq!(diff_json["base"], "HEAD");
    assert_eq!(diff_json["head"]["kind"], "worktree");

    // Without a pinfile the daemon's accepted strict check fails on `pin/needs-update`;
    // `/_cli/pin` records the new signature, and the strict check passes once accepted.
    fs::remove_file(repo.path(".ael/ael.pins")).unwrap();
    let missing_pin =
        run_ael_with_daemon(root, &["check", "--allow-spec-edit", "--strict", "--json"]);
    assert_eq!(missing_pin.status.code(), Some(1), "{missing_pin:?}");
    let missing_json: Value = serde_json::from_slice(&missing_pin.stdout).unwrap();
    assert_eq!(missing_json["diagnostics"][0]["rule"], "pin/needs-update");

    repo.write("src/lib.rs", "pub fn tick(_x: i32) {}\n");
    let pin_json: Value =
        serde_json::from_str(&ael_daemon_stdout(root, &["pin", "--json"])).unwrap();
    assert_eq!(pin_json["path"], ".ael/ael.pins");

    // Daemon `/_cli/check` enforces spec/readonly with exit code 3 until accepted.
    let violation = run_ael_with_daemon(root, &["check", "--strict"]);
    assert_eq!(
        violation.status.code(),
        Some(3),
        "expected daemon check to exit 3 on uncommitted .ael/ael.pins: {violation:?}"
    );
    assert!(
        String::from_utf8_lossy(&violation.stdout).contains("spec/readonly"),
        "{}",
        String::from_utf8_lossy(&violation.stdout)
    );
    let accepted = run_ael_with_daemon(root, &["check", "--strict", "--allow-spec-edit"]);
    assert_eq!(accepted.status.code(), Some(0), "{accepted:?}");

    ael_daemon_stdout(root, &["serve", "--stop"]);
    let post_stop_status = run_ael_with_daemon(root, &["serve", "--status"]);
    assert!(!post_stop_status.status.success());
    assert!(!socket_path.exists(), "socket should be cleaned up");
    assert!(
        !daemon_json_path.exists(),
        "daemon.json should be cleaned up"
    );
}

#[test]
fn serve_self_exits_when_worktree_is_deleted() {
    use std::time::{Duration, Instant};

    let repo = portable_repo();
    let root = repo.root().to_path_buf();
    let guard = DaemonGuard::new(ael_bin(), &root);
    let mut child = Command::new(ael_bin())
        .env_remove("AEL_BASE")
        .arg("--root")
        .arg(&root)
        .args(["serve", "--uds-only"])
        .env_remove("AEL_NO_DAEMON")
        .env("AEL_DAEMON_WATCHDOG_MS", "100")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn ael serve --uds-only");

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if guard.ael(&root).args(["serve", "--status"]).run().code() == 0 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for server startup"
        );
        std::thread::sleep(Duration::from_millis(25));
    }

    // Drop the temp repo (deleting the worktree and `.ael/`).
    drop(repo);

    let exit_deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = child.try_wait().expect("poll server exit") {
            assert!(
                status.success(),
                "server should exit cleanly on deleted worktree: {status}"
            );
            break;
        }
        if Instant::now() >= exit_deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("server failed to self-exit after worktree deletion");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn http_serve_rejects_untrusted_hosts() {
    let repo = portable_repo();
    let (_server, addr) = spawn_http_server(repo.root(), &[]);
    let path = "/api/workspaces";
    for host in [
        "evil.example.com",
        "localhost.evil.example.com",
        "unconfigured.tailnet.ts.net",
        "localhost:invalid",
        "evil.example.com@localhost",
    ] {
        let (status, head, body) = http_raw_request_with_host(&addr, "GET", path, host);
        assert_eq!(status, 403, "{host}: {head}\n{body}");
    }
    for host in [
        "127.0.0.1:5273",
        "localhost:5273",
        "[::1]:5273",
        "LOCALHOST",
    ] {
        let (status, head, body) = http_raw_request_with_host(&addr, "GET", path, host);
        assert_eq!(status, 200, "{host}: {head}\n{body}");
    }
}

#[test]
fn ael_ui_http_api_serves_reports_relativizes_paths_and_enforces_boundaries() {
    use std::fmt::Write as _;

    let mut repo = portable_repo();
    let mut big = String::new();
    for i in 1..=1000 {
        writeln!(big, "// {i}").unwrap();
    }
    repo.write("src/big.rs", &big);
    repo.write("src/lib.rs", "pub fn tick() {}\npub fn tock() {}\n");
    repo.write(".gitignore", "src/escape.txt\n");
    repo.commit("feat: add big file and update lib");

    let outside = tempfile::TempDir::new().unwrap();
    let secret_path = outside.path().join("secret.txt");
    fs::write(&secret_path, "top secret\n").unwrap();
    std::os::unix::fs::symlink(&secret_path, repo.path("src/escape.txt")).unwrap();

    let root = repo.root();
    let (_guard, addr) = spawn_http_server(root, &[std::ffi::OsStr::new("--api-only")]);

    let canonical_root = root.canonicalize().unwrap().to_string_lossy().into_owned();

    let (status, _, body) = http_request(&addr, "GET", "/api/workspaces");
    assert_eq!(status, 200);
    assert_eq!(body["workspaces"], json!(["self"]));

    let (status, raw, body) = http_request(&addr, "GET", "/api/w/self/graph");
    assert_eq!(status, 200);
    assert_eq!(body["view"], "query");
    assert_eq!(body["matches"].as_array().map(Vec::len), Some(2));
    assert!(
        !raw.contains(&canonical_root),
        "graph response leaked canonical root {canonical_root}: {raw}"
    );

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/map");
    assert_eq!(status, 200);
    assert_eq!(body["components"][0]["id"], "fixture");
    assert_eq!(body["total_entities"], 2);

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/check");
    assert_eq!(status, 200);
    assert_eq!(body["status"], "evaluated");

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/history/component.fixture");
    assert_eq!(status, 200);
    assert_eq!(body["entity"]["kind"], "component");
    assert_eq!(body["entity"]["id"], "fixture");

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/history/operation.no_such");
    assert_eq!(status, 404);
    assert_eq!(body["error"]["code"], "entity_not_found");

    let (status, _, body) = http_request(
        &addr,
        "GET",
        "/api/w/self/context/operation.tick?scope=essential",
    );
    assert_eq!(status, 200);
    assert_eq!(body["scope"], "essential");

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/diff?a=HEAD~1&b=HEAD");
    assert_eq!(status, 200);
    assert_eq!(body["base"], "HEAD~1");
    assert_eq!(body["head"]["kind"], "revision");

    let (status, _, body) = http_request(
        &addr,
        "GET",
        "/api/w/self/source?file=src%2Fbig.rs&start=10&end=5000",
    );
    assert_eq!(status, 200);
    assert_eq!(body["start"], 10);
    assert_eq!(body["end"], 409);
    assert_eq!(body["lines"].as_array().map(Vec::len), Some(400));

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/git");
    assert_eq!(status, 200);
    assert_eq!(body["dirty"], false);
    assert!(body["head"].as_str().is_some_and(|s| !s.is_empty()));

    let (status, _, body) = http_request(&addr, "GET", "/api/w/nope/graph");
    assert_eq!(status, 404);
    assert_eq!(body["error"]["code"], "unknown_workspace");

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/history/operation.x%3Brm");
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "bad_request");

    let (status, _, body) = http_request(
        &addr,
        "GET",
        "/api/w/self/context/operation.tick?scope=unknown",
    );
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "bad_request");

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/diff?a=-HEAD");
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "bad_request");

    let (status, raw, body) = http_request(
        &addr,
        "GET",
        "/api/w/self/source?file=src%2Fescape.txt&start=1&end=2",
    );
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "invalid_input");
    assert!(
        !raw.contains("secret"),
        "escape response leaked secret: {raw}"
    );

    let (status, _, body) = http_request(
        &addr,
        "GET",
        "/api/w/self/source?file=.git%2Fconfig&start=1&end=2",
    );
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "invalid_input");

    let (status, _, body) = http_request(
        &addr,
        "GET",
        "/api/w/self/source?file=src%2Fmissing.rs&start=1&end=2",
    );
    assert_eq!(status, 404);
    assert_eq!(body["error"]["code"], "file_not_found");

    let (status, _, body) = http_request(
        &addr,
        "GET",
        "/api/w/self/source?file=src%2Fbig.rs&start=5&end=2",
    );
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "bad_request");

    let (status, _, body) = http_request(&addr, "GET", "/api/w/self/nope");
    assert_eq!(status, 404);
    assert_eq!(body["error"]["code"], "not_found");

    let (status, _, body) = http_request(&addr, "POST", "/api/w/self/graph");
    assert_eq!(status, 405);
    assert_eq!(body["error"]["code"], "method_not_allowed");
}

#[test]
fn serve_static_serves_spa_assets_and_returns_404_for_missing_assets() {
    let repo = portable_repo();
    let root = repo.root();
    let ui_dir = tempfile::TempDir::new().unwrap();
    fs::write(
        ui_dir.path().join("index.html"),
        "<html><body>SPA</body></html>",
    )
    .unwrap();
    fs::create_dir_all(ui_dir.path().join("assets")).unwrap();
    fs::write(ui_dir.path().join("assets/app.js"), "console.log('ael');\n").unwrap();

    let (_guard, addr) = spawn_http_server(
        root,
        &[std::ffi::OsStr::new("--ui-dir"), ui_dir.path().as_os_str()],
    );

    let (status, head, body) = http_raw_request(&addr, "GET", "/w/self");
    assert_eq!(status, 200);
    assert!(head.to_ascii_lowercase().contains("text/html"), "{head}");
    assert!(body.contains("SPA"), "{body}");

    // Dotted entity keys in SPA routes must still serve index.html.
    let (status, head, body) = http_raw_request(&addr, "GET", "/w/self/component.engine");
    assert_eq!(status, 200);
    assert!(head.to_ascii_lowercase().contains("text/html"), "{head}");
    assert!(body.contains("SPA"), "{body}");

    let (status, head, body) = http_raw_request(&addr, "GET", "/assets/app.js");
    assert_eq!(status, 200);
    assert!(
        head.to_ascii_lowercase().contains("text/javascript"),
        "{head}"
    );
    assert!(body.contains("console.log('ael')"), "{body}");

    let (status, _, _) = http_raw_request(&addr, "GET", "/assets/missing.js");
    assert_eq!(status, 404);

    let (status, _, _) = http_raw_request(&addr, "GET", "/favicon.ico");
    assert_eq!(status, 404);
}

#[test]
fn serve_tailscale_rejects_explicit_host_and_uds_only_refuses_duplicate_live_server() {
    let repo = portable_repo();
    ael!(&repo, "serve", "--uds-only", "--tailscale").exits(2);
    let conflict = ael!(&repo, "serve", "--host", "0.0.0.0", "--tailscale").exits(2);
    let stderr = conflict.stderr();
    assert!(
        stderr.contains("--host") && stderr.contains("--tailscale"),
        "expected clap conflict error, got: {stderr}"
    );

    let root = repo.root();
    let guard = DaemonGuard::new(ael_bin(), root);
    guard.ael(root).args(["check", "--json"]).ok();

    let duplicate = guard
        .ael(root)
        .arg("--root")
        .arg(root)
        .args(["serve", "--uds-only"])
        .run();
    assert_ne!(duplicate.code(), 0, "{duplicate}");
    let dup_stderr = duplicate.stderr();
    assert!(
        dup_stderr.contains("already running"),
        "expected duplicate server error, got: {dup_stderr}"
    );
}

#[test]
fn state_goes_below_home_with_0700_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let repo = portable_repo();
    let home = tempfile::tempdir().unwrap();
    let ael = |args: &[&str]| {
        ael!(&repo)
            .args(args)
            .env("HOME", home.path())
            .env_remove("KCL_PKG_PATH")
            .env_remove("XDG_STATE_HOME")
            .env_remove("AEL_NO_DAEMON")
            .stdin(json!({"session_id": "home", "cwd": repo.root()}).to_string())
            .ok()
    };
    ael(&["hook", "claude-code", "session-start"]);
    let status: Value = ael(&["serve", "--status", "--json"]).json();
    ael(&["serve", "--stop"]);

    let created = fs::read_dir(home.path()).unwrap();
    let created: Vec<_> = created.map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(created, [".local"]);
    let state = home.path().join(".local/state/ael");
    let daemon = Path::new(status["socket"].as_str().unwrap())
        .parent()
        .unwrap();
    assert_eq!(daemon.parent(), Some(state.join("daemons").as_path()));
    let mode = |dir: &Path| fs::metadata(dir).unwrap().permissions().mode() & 0o777;
    for dir in ["cache", "daemons", "sessions"] {
        assert_eq!(mode(&state.join(dir)), 0o700, "{dir}");
    }
    assert_eq!(mode(daemon), 0o700);
}

fn days_ago(path: &Path, days: u64) {
    let time = std::time::SystemTime::now() - std::time::Duration::from_hours(24 * days);
    fs::File::open(path).unwrap().set_modified(time).unwrap();
}

#[test]
fn commands_run_locally_when_the_daemon_cannot_bind_its_socket() {
    let repo = portable_repo();
    let dirs = tempfile::tempdir().unwrap();
    let start = std::time::Instant::now();
    // Longer than a Unix socket path can be.
    let state = dirs.path().join("s".repeat(120));
    let check = ael!(&repo, "check", "--json")
        .env("XDG_STATE_HOME", &state)
        .env_remove("AEL_NO_DAEMON")
        .ok();
    let elapsed = start.elapsed();
    assert_eq!(check.stdout(), ael!(&repo, "check", "--json").ok().stdout());
    assert!(state.join("ael/daemons").exists(), "a daemon was attempted");
    assert!(
        elapsed < std::time::Duration::from_secs(4),
        "waited {elapsed:?} for a daemon that had exited"
    );
}

#[test]
fn a_daemon_replaces_a_crashed_one_and_deletes_old_directories() {
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};

    use rustix::process::{Pid, Signal, kill_process};

    let repo = portable_repo();
    let daemon = HookDaemon::new(&repo);
    daemon.hook("session-start");
    let mut info = daemon.status(true);
    let dir = Path::new(info["socket"].as_str().unwrap())
        .parent()
        .unwrap()
        .to_path_buf();
    let pid = Pid::from_raw(i32::try_from(info["pid"].as_u64().unwrap()).unwrap()).unwrap();
    kill_process(pid, Signal::KILL).unwrap();

    // After a reboot, the recorded PID can belong to any process.
    info["pid"] = json!(std::process::id());
    info.as_object_mut().unwrap().remove("running");
    fs::write(dir.join("daemon.json"), info.to_string()).unwrap();

    let [unused, listening, locked, recent] =
        ["unused", "listening", "locked", "recent"].map(|name| {
            let sibling = dir.with_file_name(name);
            fs::create_dir(&sibling).unwrap();
            fs::write(sibling.join("daemon.lock"), "").unwrap();
            sibling
        });
    let _listener = UnixListener::bind(listening.join("ael.sock")).unwrap();
    let lock = fs::File::open(locked.join("daemon.lock")).unwrap();
    lock.lock().unwrap();
    for sibling in [&unused, &listening, &locked] {
        days_ago(sibling, 8);
    }

    daemon.hook("post-tool-use");
    assert_ne!(daemon.status(true)["pid"], info["pid"]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while unused.exists() {
        assert!(Instant::now() < deadline, "the unused directory remains");
        std::thread::sleep(Duration::from_millis(10));
    }
    daemon.status(true);
    for sibling in [&listening, &locked, &recent] {
        assert!(sibling.exists(), "{}", sibling.display());
    }
}

#[test]
fn a_new_hook_session_deletes_sessions_idle_for_a_month() {
    let repo = portable_repo();
    let state = tempfile::tempdir().unwrap();
    let sessions = state.path().join("ael/sessions");
    fs::create_dir_all(&sessions).unwrap();
    for (name, days) in [("idle.json", 31), ("idle.lock", 31), ("recent.json", 29)] {
        fs::write(sessions.join(name), "").unwrap();
        days_ago(&sessions.join(name), days);
    }
    claude_hook(&repo, state.path(), "session-start");
    assert!(!sessions.join("idle.json").exists());
    assert!(!sessions.join("idle.lock").exists());
    assert!(sessions.join("recent.json").exists());
}

#[test]
fn active_hook_session_lock_survives_month_old_mtime_and_localappdata_ignored_on_unix() {
    let repo = portable_repo();
    let state = tempfile::tempdir().unwrap();
    let sessions = state.path().join("ael/sessions");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(sessions.join("active.json"), "{}").unwrap();
    fs::write(sessions.join("active.lock"), "").unwrap();
    days_ago(&sessions.join("active.json"), 1);
    days_ago(&sessions.join("active.lock"), 31);

    claude_hook(&repo, state.path(), "session-start");
    assert!(sessions.join("active.json").exists());
    assert!(
        sessions.join("active.lock").exists(),
        "lock file for an active session must not be evicted"
    );

    // LOCALAPPDATA forwarded via WSLENV on Unix must not override HOME.
    let home = tempfile::tempdir().unwrap();
    let win_local = tempfile::tempdir().unwrap();
    let doctor: Value = ael!(&repo, "doctor", "--json")
        .env("HOME", home.path())
        .env("LOCALAPPDATA", win_local.path())
        .env_remove("XDG_STATE_HOME")
        .ok()
        .json();
    let state_dir_detail = doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "state_dir")
        .and_then(|check| check["detail"].as_str())
        .unwrap();
    assert_eq!(
        Path::new(state_dir_detail),
        home.path().join(".local/state/ael")
    );
}

#[test]
fn daemon_recovers_from_corrupted_socket_and_tightens_existing_dir_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let repo = portable_repo();
    let daemon = HookDaemon::new(&repo);
    daemon.hook("session-start");
    let info = daemon.status(true);
    let socket = Path::new(info["socket"].as_str().unwrap()).to_path_buf();
    let dir = socket.parent().unwrap().to_path_buf();
    assert!(
        daemon
            .command()
            .args(["serve", "--stop"])
            .status()
            .unwrap()
            .success()
    );

    // Plant a regular file at `ael.sock`, stale `daemon.json`, and loose `0o755` dir mode.
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(&socket, "not a socket").unwrap();
    fs::write(dir.join("daemon.json"), info.to_string()).unwrap();

    daemon.hook("post-tool-use");
    let recovered = daemon.status(true);
    assert!(recovered["running"].as_bool().unwrap());
    assert_eq!(
        fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[test]
fn empty_ael_dir_does_not_create_gen_directory_on_read_only_check() {
    let repo = TestRepo::non_git();
    fs::create_dir_all(repo.path(".ael")).unwrap();
    for with_mod in [false, true] {
        if with_mod {
            repo.with_kcl_mod("empty_spec", &[]);
        }
        assert_ne!(ael!(&repo, "check", "--json").run().code(), 0);
        assert!(
            !repo.path(".ael/.gen").exists(),
            "read-only check on empty .ael/ (kcl.mod={with_mod}) must not create .ael/.gen"
        );
    }
}

#[test]
fn daemon_replaces_stale_binary_id_server_and_deduplicates_racing_auto_start() {
    use std::sync::Barrier;

    // 1. Four concurrent cold CLI calls behind a barrier converge on one live daemon.
    let repo = portable_repo();
    let root = repo.root().to_path_buf();
    let guard = DaemonGuard::new(ael_bin(), &root);

    let barrier = Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                barrier.wait();
                let report: Value = guard.ael(&root).args(["check", "--json"]).ok().json();
                assert_eq!(report["status"], "evaluated");
            });
        }
    });

    let first_status: Value = guard
        .ael(&root)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    let first_pid = first_status["pid"].as_u64().expect("initial daemon pid");
    let (_binary_dir, binary) = alternate_ael_binary();
    let after_replace: Value = AelCommand::new(&binary, &root)
        .env_remove("AEL_NO_DAEMON")
        .args(["check", "--json"])
        .ok()
        .json();
    assert_eq!(after_replace["status"], "evaluated");

    let second_status: Value = guard
        .ael(&root)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    assert_ne!(
        second_status["pid"].as_u64().unwrap(),
        first_pid,
        "stale binary_id server must be replaced with a fresh daemon PID"
    );
    assert!(
        second_status["binary_id"]
            .as_str()
            .unwrap()
            .contains(binary.canonicalize().unwrap().to_str().unwrap())
    );
}

#[test]
fn gate_script_fails_on_pr_errors_and_accepts_pr_spec_changes_with_a_summary() {
    let mut repo = portable_repo();
    let root = repo.root().to_path_buf();

    // Pin baseline and commit as the trusted base.
    ael!(&root, "pin").ok();
    let base_sha = repo.commit("base pinned");

    // 1. A PR that adds an unowned source file fails `scripts/gate.sh --spec-only`.
    repo.write("extra/unowned.rs", "pub fn sneaky() {}\n");
    repo.commit("pr adding an unowned file");

    let gate_script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/gate.sh")
        .canonicalize()
        .expect("locate scripts/gate.sh");
    let summary_file = repo.path("step_summary.md");

    let gate_fail = Command::new("bash")
        .arg(&gate_script)
        .arg("--spec-only")
        .env("AEL_GATE_ROOT", &root)
        .env("AEL_BIN", ael_bin())
        .env("AEL_BASE", &base_sha)
        .env_remove("AEL_DIFF_OUT")
        .env("GITHUB_STEP_SUMMARY", &summary_file)
        .output()
        .expect("run gate.sh --spec-only");
    assert!(
        !gate_fail.status.success(),
        "PR adding an unowned file must fail gate.sh:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&gate_fail.stdout),
        String::from_utf8_lossy(&gate_fail.stderr),
    );

    // 2. Remove the unowned file and reword an entity statement on the PR (review required).
    //    `gate.sh --spec-only` accepts the `.ael/` change against `AEL_BASE` and passes while
    //    writing `$GITHUB_STEP_SUMMARY` and `::warning::`.
    fs::remove_file(repo.path("extra/unowned.rs")).unwrap();
    let monotonic = r#"import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "Fixture component."
    preserves = [ref.Invariant("monotonic")]
    binds = [impl.Bind {code = [impl.Glob("src/**")]}]
}
ael.Operation("tick") {
    owner = ref.Component("fixture")
    title = "Fixture"
    statement = "Advance clock."
    binds = [impl.Bind {code = [impl.Symbol("tick")]}]
}
ael.Invariant("monotonic") {
    category = "safety"
    title = "Fixture", statement = "Clock strictly advances."
    scope = [ref.Component("fixture")]
    binds = [impl.Bind {verifiers = [impl.File("src/lib.rs")]}]
}
"#;
    repo.spec("system.k", monotonic);
    ael!(&root, "pin").ok();
    let base2 = repo.commit("add invariant");
    repo.spec(
        "system.k",
        &monotonic.replace(
            "Clock strictly advances.",
            "Clock strictly advances on every tick.",
        ),
    );
    repo.commit("reword invariant statement");

    let gate_ok = Command::new("bash")
        .arg(&gate_script)
        .arg("--spec-only")
        .env("AEL_GATE_ROOT", &root)
        .env("AEL_BIN", ael_bin())
        .env("AEL_BASE", &base2)
        .env("AEL_DIFF_OUT", repo.path("review.json"))
        .env("GITHUB_STEP_SUMMARY", &summary_file)
        .output()
        .expect("run gate.sh --spec-only for statement edit");
    let ok_stdout = String::from_utf8_lossy(&gate_ok.stdout);
    assert!(
        gate_ok.status.success(),
        "statement edit should pass gate.sh:\nstdout: {ok_stdout}\nstderr: {}",
        String::from_utf8_lossy(&gate_ok.stderr)
    );
    assert!(
        ok_stdout.contains("::warning::AEL diff requires review"),
        "expected GitHub warning annotation:\n{ok_stdout}"
    );
    let artifact: Value =
        serde_json::from_slice(&fs::read(repo.path("review.json")).unwrap()).unwrap();
    assert_eq!(artifact["status"], "review");
    let body = artifact["body"].as_str().unwrap();
    assert!(body.contains("Clock strictly advances on every tick."));
    assert!(!body.contains("Invariant impact"));
    let summary_text = fs::read_to_string(&summary_file).expect("read GITHUB_STEP_SUMMARY");
    assert!(
        summary_text.contains("Contract text changed — review required"),
        "expected diff summary written to GITHUB_STEP_SUMMARY:\n{summary_text}"
    );
}

#[test]
fn serve_status_json_emits_structured_json_when_stopped_and_running() {
    let repo = portable_repo();
    let root = repo.root();
    let guard = DaemonGuard::new(ael_bin(), root);

    // 1. Stopped daemon: `--status --json` emits valid JSON with running=false and exits 1.
    let stopped = guard
        .ael(root)
        .args(["serve", "--status", "--json"])
        .exits(1);
    let stopped_json: Value = stopped.json();
    assert_eq!(stopped_json["running"], false);
    assert!(stopped_json["root"].as_str().is_some());
    assert!(stopped_json["socket"].is_null());
    assert!(stopped_json["pid"].is_null());

    // 2. Start daemon via normal check, then `--status --json` emits running=true and exits 0.
    guard.ael(root).args(["check", "--json"]).ok();
    let running = guard.ael(root).args(["serve", "--status", "--json"]).ok();
    let running_json: Value = running.json();
    assert_eq!(running_json["running"], true);
    assert!(running_json["pid"].as_u64().is_some());
    assert!(running_json["socket"].as_str().is_some());
}

#[test]
fn cli_and_daemon_verdict_parity_with_and_without_acceptance() {
    let mut repo = portable_repo();
    let root = repo.root().to_path_buf();
    let _guard = DaemonStopGuard { root: root.clone() };

    // Pin so we can test clean, signature drift, and unauthorized `.ael/` edits.
    assert!(run_ael(&root, &["pin"]).status.success());
    repo.commit("pin");

    let assert_parity = |label: &str, accept: bool, expect_exit: i32| {
        let args: &[&str] = if accept {
            &["check", "--allow-spec-edit", "--strict", "--json"]
        } else {
            &["check", "--strict", "--json"]
        };
        let direct = run_ael(&root, args);
        let daemon = run_ael_with_daemon(&root, args);
        let acceptance = if accept { "accepted" } else { "default" };

        assert_eq!(
            direct.status.code(),
            Some(expect_exit),
            "{label} ({acceptance}) direct exit"
        );
        assert_eq!(
            daemon.status.code(),
            Some(expect_exit),
            "{label} ({acceptance}) daemon exit"
        );

        let direct_json: Value = serde_json::from_slice(&direct.stdout).unwrap();
        let daemon_json: Value = serde_json::from_slice(&daemon.stdout).unwrap();
        for (name, val) in [("direct", &direct_json), ("daemon", &daemon_json)] {
            assert!(val.get("role").is_none(), "{label} {name} role");
            assert_eq!(
                val["status"], direct_json["status"],
                "{label} {name} status mismatch"
            );
            assert_eq!(
                val["diagnostics"].as_array().map(Vec::len),
                direct_json["diagnostics"].as_array().map(Vec::len),
                "{label} {name} diagnostics count mismatch"
            );
        }
    };

    // Scenario A: clean repo passes either way across CLI and daemon.
    assert_parity("clean", true, 0);
    assert_parity("clean", false, 0);

    // Scenario B: a signature edit is `drift/signature-changed` (exit 1) either way.
    repo.write("src/lib.rs", "pub fn tick(_x: i32) {}\n");
    assert_parity("signature-drift", true, 1);
    assert_parity("signature-drift", false, 1);

    // Scenario C: an unaccepted `.ael/` edit exits 3 (`spec/readonly`), while an accepted
    // one still fails with exit 1 on signature drift.
    repo.write_fixture(
        r#"
            //- .ael/extra.k
            ael.Assumption("tmp") { **_doc if_broken = "Fix." }
        "#,
    );
    assert_parity("spec-edit", false, 3);
    assert_parity("spec-edit", true, 1);
}

#[test]
fn daemon_and_local_inspect_contract_and_scoped_scan_parity() {
    let mut repo = TestRepo::new();
    let guard = DaemonGuard::new(ael_bin(), repo.root());
    let checks_src: String = (0..12)
        .map(|i| format!("#[test]\nfn chk_{i:02}() {{}}\n"))
        .collect();
    repo.with_kcl_mod("repo", &[])
        .write(
        "src/journal/writer.rs",
        "pub fn append() {}\npub(crate) fn maintenance() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn journal_inline_test() {}\n}\n",
    )
    .write("src/other/mod.rs", "pub fn noop() {}\n")
    .write("tests/suite.rs", &checks_src)
    .write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("journal") { title = "Fixture", statement = "WAL writer.", binds = [impl.Bind {code = [impl.Glob("src/journal/**")]}] }

            ael.Component("other") { **_doc, binds = [impl.Bind {code = [impl.Glob("src/other/**")]}] }

            ael.Operation("append") {
                owner = ref.Component("journal")
                title = "Fixture", statement = "Appends a batch."
                binds = [
                    impl.Bind {
                        code = [impl.Symbol("journal::writer::append")]
                        verifiers = [impl.Symbol("tests::suite::chk_11")]
                    }
                ]
            }

            ael.Invariant("wal_durable") {
                category = "safety"
                scope = [ref.Component("journal")]
                title = "Fixture", statement = "Durable WAL ordering."
                binds = [
                    impl.Bind {
                        verifiers = [
                            impl.Symbol("tests::suite::chk_00"),
                            impl.Symbol("tests::suite::chk_01"),
                            impl.Symbol("tests::suite::chk_02"),
                            impl.Symbol("tests::suite::chk_03"),
                            impl.Symbol("tests::suite::chk_04"),
                            impl.Symbol("tests::suite::chk_05"),
                            impl.Symbol("tests::suite::chk_06"),
                            impl.Symbol("tests::suite::chk_07"),
                            impl.Symbol("tests::suite::chk_08"),
                            impl.Symbol("tests::suite::chk_09"),
                            impl.Symbol("tests::suite::chk_10"),
                        ]
                    }
                ]
            }

            ael.Flow("write_path") {
                title = "Fixture", statement = "Main write pipeline."
                steps = [ael.Step {run = ref.Operation("append")}]
            }
        "#,
    );
    repo.commit("init");

    let root = repo.root();
    let inspect_args = ["inspect", "component.journal", "operation.append"];
    let local_inspect_md = ael!(root).args(inspect_args).ok().into_stdout();
    let daemon_inspect_md = guard.ael(root).args(inspect_args).ok().into_stdout();
    // Confirm the daemon actually started and served the request (not a silent local fallback).
    let status: Value = guard
        .ael(root)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    assert_eq!(status["running"], true, "expected live daemon: {status}");
    assert_eq!(
        daemon_inspect_md, local_inspect_md,
        "daemon and local `inspect` Markdown must match byte-for-byte"
    );
    assert!(
        daemon_inspect_md.contains("chk_11"),
        "daemon context must retain root operation check ahead of cap:\n{daemon_inspect_md}"
    );

    for args in [
        &["inspect", "component.journal", "operation.append", "--json"][..],
        &["map", "--json", "--pretty"],
        &["map", "append", "--json"],
        &["map", "append"],
        &["contract", "src/journal/writer.rs"],
        &["contract", "src/journal/writer.rs", "--json"],
        &["history", "component.journal", "--json"],
    ] {
        assert_eq!(
            guard.ael(root).args(args).ok().stdout(),
            ael!(root).args(args).ok().stdout(),
            "{args:?}"
        );
    }

    let local_scan_md = ael!(
        root,
        "scan",
        "--symbols",
        "--tests",
        "--path",
        "src/journal",
        "--internal"
    )
    .ok()
    .into_stdout();
    let daemon_scan_md = guard
        .ael(root)
        .args([
            "scan",
            "--symbols",
            "--tests",
            "--path",
            "src/journal",
            "--internal",
        ])
        .ok()
        .into_stdout();
    assert_eq!(
        daemon_scan_md, local_scan_md,
        "daemon and local scoped `scan` Markdown must match byte-for-byte"
    );
    assert!(
        daemon_scan_md.contains("journal_inline_test"),
        "daemon scoped scan must retain inline tests with --tests:\n{daemon_scan_md}"
    );
    assert!(
        daemon_scan_md.contains("*(internal)*") && daemon_scan_md.contains("maintenance"),
        "daemon scoped scan must retain --internal symbols:\n{daemon_scan_md}"
    );

    let local_scan_json = ael!(
        root,
        "scan",
        "--symbols",
        "--path",
        "src/journal",
        "--internal",
        "--json"
    )
    .ok()
    .into_stdout();
    let daemon_scan_json = guard
        .ael(root)
        .args([
            "scan",
            "--symbols",
            "--path",
            "src/journal",
            "--internal",
            "--json",
        ])
        .ok()
        .into_stdout();
    assert_eq!(daemon_scan_json, local_scan_json);
}

#[tokio::test]
async fn watch_streams_barrel_violation_and_resolution() {
    use tokio::io::{AsyncBufReadExt as _, BufReader};

    async fn read_event(
        lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    ) -> Value {
        let line = lines.next_line().await.unwrap().expect("watch event");
        serde_json::from_str(&line).unwrap()
    }

    let mut repo = boundary_repo();
    repo.write_fixture(
        r#"
            //- src/gateway/index.ts
            export { legacy } from '../legacy';

            //- .ael/gateway.k
            ael.Component("gateway") { title = "Fixture", statement = "Legacy gateway.", binds = [impl.Bind {code = [impl.Glob("src/gateway/**")]}] }
        "#,
    );
    repo.commit("add a barrel owned by the gateway");

    let mut child = tokio::process::Command::new(ael_bin())
        .env_remove("AEL_BASE")
        .env("AEL_NO_DAEMON", "1")
        .arg("--root")
        .arg(repo.root())
        .args([
            "--no-daemon",
            "watch",
            "--ndjson",
            "--interval-ms",
            "50",
            "--max-events",
            "3",
        ])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let replace_caller = |source: &str| {
        let mut edit = tempfile::NamedTempFile::new_in(repo.root().join(".git")).unwrap();
        edit.write_all(source.as_bytes()).unwrap();
        edit.persist(repo.root().join("src/caller/index.ts"))
            .unwrap();
    };

    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let initial = read_event(&mut lines).await;
        assert_eq!(initial["event"], "initial");
        assert_eq!(initial["status"], "clean");
        assert_eq!(initial["error_count"], 0);

        replace_caller("import { legacy } from '../gateway';\nexport const caller = legacy;\n");
        let blocked = read_event(&mut lines).await;
        assert_eq!(blocked["event"], "change");
        assert_eq!(blocked["status"], "blocked");
        assert_eq!(blocked["error_count"], 1);
        assert_eq!(blocked["diagnostics"][0]["rule"], "arch/forbidden-dep");
        assert!(
            blocked["diagnostics"][0]["message"]
                .as_str()
                .unwrap()
                .contains("re-exported at `src/gateway/index.ts:1`")
        );

        replace_caller("export const caller = true;\n");
        let resolved = read_event(&mut lines).await;
        assert_eq!(resolved["event"], "change");
        assert_eq!(resolved["status"], "clean");
        assert_eq!(resolved["error_count"], 0);
        assert_eq!(resolved["resolved_rules"], json!(["arch/forbidden-dep"]));
        assert!(lines.next_line().await.unwrap().is_none());
        assert!(child.wait().await.unwrap().success());
    })
    .await
    .expect("watch must stream three events and exit");
}

#[test]
fn check_ndjson_emits_only_compact_diagnostic_lines() {
    let repo = portable_repo();
    let args = ["--no-daemon", "check", "--ndjson"];
    assert_eq!(ael!(&repo).args(args).ok().stdout(), "");

    repo.write("loose/one.rs", "pub fn one() {}\n")
        .write("loose/two.rs", "pub fn two() {}\n");
    let output = ael!(&repo).args(args).exits(1);
    let stdout = output.stdout();
    let mut files = Vec::new();
    for line in stdout.lines() {
        let diagnostic: Value = serde_json::from_str(line).unwrap();
        assert_eq!(diagnostic["rule"], "bind/unbound-file");
        assert!(!line.contains("\": "), "{line}");
        files.push(diagnostic["loc"]["file"].as_str().unwrap().to_owned());
    }
    files.sort();
    assert_eq!(files, ["loose/one.rs", "loose/two.rs"]);
}

#[test]
fn incremental_check_through_the_daemon_passes_with_known_errors() {
    let mut repo = portable_repo();
    repo.write("loose/old.rs", "pub fn old() {}\n");
    repo.commit("pre-existing unowned source");
    let root = repo.root();
    let guard = DaemonGuard::new(ael_bin(), root);

    let args = ["check", "--incremental"];
    let direct = ael!(root).args(args).ok();
    let printed = direct.stdout();
    assert!(
        printed.contains("0 new errors (1 pre-existing suppressed)"),
        "{printed}"
    );
    let daemon = guard.ael(root).args(args).run();
    assert_eq!(daemon.code(), direct.code(), "{daemon}");
    assert_eq!(daemon.stdout(), direct.stdout());
}

#[test]
fn inspect_through_the_daemon_prints_what_the_in_process_run_prints() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write_fixture(
            r#"
                //- src/engine.rs
                pub fn tick() {}

                //- .ael/system.k
                ael.Component("engine") { title = "Fixture", statement = "Core loop engine.", binds = [impl.Bind {code = [impl.Glob("src/engine.rs")]}] }
                ael.Operation("tick") {
                    owner = ref.Component("engine")
                    title = "Fixture"
                    statement = "One tick."
                    binds = [impl.Bind {code = [impl.Symbol("engine::tick")]}]
                }
                ael.Invariant("tick_bounded") {
                    category = "safety"
                    title = "Fixture", statement = "A tick ends in bounded time."
                    scope = [ref.Operation("tick")]
                }
                ael.Invariant("engine_single") {
                    category = "safety"
                    title = "Fixture", statement = "One engine runs per process."
                    scope = [ref.Component("engine")]
                }
                ael.Flow("main_loop") {
                    title = "Fixture", statement = "Runs ticks until shutdown."
                    steps = [ael.Step {run = ref.Operation("tick")}]
                }
            "#,
        );
    repo.commit("fixture");
    let root = repo.root();
    let guard = DaemonGuard::new(ael_bin(), root);

    let args = [
        "inspect",
        "component.engine",
        "operation.tick",
        "--scope",
        "essential",
    ];
    let printed = ael!(root).args(args).ok().into_stdout();
    // The flow is outside essential scope.
    assert!(!printed.contains("### Flows"), "{printed}");
    for expected in ["invariant.tick_bounded", "invariant.engine_single"] {
        assert!(printed.contains(expected), "{printed}");
    }
    assert_eq!(guard.ael(root).args(args).ok().stdout(), printed);
}

#[test]
fn check_incremental_filters_output_and_exit_status() {
    let mut repo = portable_repo();
    repo.write("loose/old.rs", "pub fn old() {}\n");
    repo.commit("pre-existing unowned source");

    let baseline_only = ael!(
        &repo,
        "--no-daemon",
        "check",
        "--incremental",
        "--base",
        "HEAD",
        "--json"
    )
    .ok();
    let report: Value = baseline_only.json();
    assert_eq!(report["diagnostics"], json!([]));

    repo.write("loose/new.rs", "pub fn new() {}\n");
    let args = ["check", "--incremental", "--base", "HEAD", "--ndjson"];
    let direct = ael!(&repo).args(args).exits(1);
    let report: Value = direct.json();
    assert_eq!(report["loc"]["file"], "loose/new.rs");

    let guard = DaemonGuard::new(ael_bin(), repo.root());
    let daemon = guard.ael(&repo).args(args).run();
    assert_eq!(daemon.code(), direct.code(), "{daemon}");
    assert_eq!(daemon.stdout(), direct.stdout());

    let earlier = ael!(
        &repo,
        "--no-daemon",
        "check",
        "--incremental",
        "--ndjson",
        "--base",
        "HEAD~1"
    )
    .exits(1);
    assert_eq!(earlier.stdout().lines().count(), 2);
}

#[test]
fn daemon_preserves_check_verdict_and_lookup_error_code() {
    let mut repo = portable_repo();
    ael!(&repo, "pin").ok();
    repo.commit("pin fixture");
    repo.write("src/lib.rs", "pub fn tick(_x: i32) {}\n");
    let root = repo.root();
    let guard = DaemonGuard::new(ael_bin(), root);

    let args = ["check", "--strict", "--json"];
    let direct = ael!(root).args(args).exits(1);
    let daemon = guard.ael(root).args(args).exits(1);
    assert_eq!(daemon.stdout(), direct.stdout());
    let status: Value = guard
        .ael(root)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    assert_eq!(status["running"], true);

    let args = ["inspect", "component.does_not_exist", "--json"];
    let direct = ael!(root).args(args).exits(2);
    let daemon = guard.ael(root).args(args).exits(2);
    assert_eq!(daemon.stderr(), direct.stderr());

    let args = ["check", "--base", "missing-ref"];
    let direct = ael!(root).args(args).exits(2);
    let daemon = guard.ael(root).args(args).exits(2);
    assert_eq!(daemon.stderr(), direct.stderr());
}

#[test]
fn check_internal_error_uses_software_exit_code() {
    let repo = portable_repo();
    repo.write(".git/HEAD", "not a reference\n");
    ael!(&repo, "--no-daemon", "check").exits(70);
}

#[test]
fn hook_usage_errors_exit_2() {
    let repo = portable_repo();
    let shared = tempfile::tempdir().unwrap();
    repo.git(&["config", "core.hooksPath", shared.path().to_str().unwrap()]);
    for operation in ["install", "uninstall"] {
        let out = ael!(&repo, "hook", operation, "git-pre-commit").exits(2);
        assert!(
            out.stderr().contains("outside the repository"),
            "{operation}: {out}"
        );
    }
    assert_eq!(fs::read_dir(shared.path()).unwrap().count(), 0);

    let file = repo.path("Cargo.toml");
    repo.git(&["config", "core.hooksPath", file.to_str().unwrap()]);
    ael!(&repo, "hook", "install", "git-pre-commit").exits(2);

    ael!(&repo, "hook", "install", "pi", "--base", "HEAD").exits(2);
    ael!(&repo, "hook", "install", "claude-code", "--bin", "").exits(2);
    ael!(&repo, "hook", "install", "claude-code", "--bin", "a\nb").exits(2);
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let non_utf8 = std::ffi::OsStr::from_bytes(b"/tmp/ael-\xff");
        ael!(&repo, "hook", "install", "claude-code", "--bin")
            .arg(non_utf8)
            .exits(2);
    }

    let non_git = TestRepo::non_git();
    ael!(&non_git, "hook", "install", "git-pre-commit").exits(2);
}

#[test]
fn root_that_is_missing_or_a_file_is_a_usage_error() {
    let repo = portable_repo();
    let file = repo.path("Cargo.toml");
    let out = ael!(
        &repo,
        "--no-daemon",
        "--root",
        file.to_str().unwrap(),
        "check"
    )
    .exits(2);
    assert!(out.stderr().contains("is not a directory"), "{out}");

    let missing = repo.path("missing");
    for command in ["check", "init"] {
        let out = ael!(
            &repo,
            "--no-daemon",
            "--root",
            missing.to_str().unwrap(),
            command
        )
        .exits(2);
        assert!(out.stderr().contains("--root"), "{command}: {out}");
        assert!(!missing.exists(), "{command}");
    }
}

#[test]
fn serve_bad_ui_dir_is_a_usage_error() {
    let repo = portable_repo();
    for bad in [repo.path("missing-ui"), repo.path("Cargo.toml")] {
        ael!(&repo, "serve", "--port", "0", "--ui-dir")
            .arg(&bad)
            .exits(2);
    }
}

fn path_with_only_git() -> tempfile::TempDir {
    use std::os::unix::fs::symlink;

    let bin = tempfile::tempdir().unwrap();
    let output = Command::new("sh")
        .args(["-c", "command -v \"$1\"", "sh", "git"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let git = String::from_utf8(output.stdout).unwrap();
    symlink(git.trim_end(), bin.path().join("git")).unwrap();
    bin
}

#[test]
fn doctor_reports_embedded_kcl_without_an_external_binary() {
    let repo = initialized_doctor_repo();
    ael!(&repo, "pin").ok();
    let bin = path_with_only_git();
    let out = ael!(&repo)
        .env("HOME", bin.path())
        .env("PATH", bin.path())
        .args(["doctor", "--json"])
        .ok();
    let report: Value = out.json();
    let kcl = doctor_check(&report, "kcl");
    assert_eq!(kcl["status"], "ok", "{kcl}");
    assert!(
        kcl["detail"]
            .as_str()
            .unwrap()
            .contains("embedded in ael (no external kcl binary required)"),
        "{kcl}"
    );
}

#[test]
fn hook_install_warns_when_bare_ael_is_not_on_path() {
    let repo = portable_repo();
    let bin = path_with_only_git();
    let install = |args: &[&str]| {
        let out = ael!(&repo)
            .env("HOME", bin.path())
            .env("PATH", bin.path())
            .args(args)
            .ok();
        out.stderr().to_owned()
    };

    for target in ["git-pre-commit", "pi"] {
        let stderr = install(&["hook", "install", target]);
        assert!(
            stderr.contains("warning: AEL hooks invoke `ael` from PATH"),
            "{stderr}"
        );
        assert!(
            stderr.contains("brew install 0xff-ai/tap/ael")
                && stderr.contains("https://ael.sh")
                && stderr.contains("cargo install --path crates/ael-cli"),
            "{stderr}"
        );

        // An explicit `--bin` pins an absolute path, so no PATH warning is warranted.
        let stderr = install(&["hook", "install", target, "--bin", ael_bin()]);
        assert!(!stderr.contains("warning:"), "{stderr}");
    }
}

#[test]
fn serve_refuses_a_named_workspace_without_a_spec_before_listening() {
    let repo = portable_repo();
    let bare = TestRepo::non_git();
    let state = TestRepo::non_git();
    let workspace = format!("bare={}", bare.root().display());
    let output = ael!(
        &repo,
        "serve",
        "--api-only",
        "--port",
        "0",
        "--workspace",
        &workspace
    )
    .env("XDG_STATE_HOME", state.root())
    .exits(2);
    let stderr = output.stderr();
    assert!(stderr.contains("workspace `bare`"), "{stderr}");
    assert!(stderr.contains("has no .ael/ directory"), "{stderr}");
    assert!(!stderr.contains("listening"), "{stderr}");

    ael!(&repo, "serve", "--workspace", "self=.").exits(2);
}

#[test]
fn gap_policy_preserves_verifier_protections() {
    let mut repo = portable_repo();
    let spec = PORTABLE_SYSTEM_K.replace(
        "Run fixture tick.\"",
        "Run fixture tick.\"\n    preserves = [ref.Invariant(\"safe\")]",
    );
    let with_binds = |fields: &[&str]| {
        let binds = match fields {
            [] => String::new(),
            _ => format!("impl.Bind {{{}}}", fields.join(", ")),
        };
        format!(
            r#"{spec}
ael.Invariant("safe") {{
    title = "Safe", statement = "Safe tick.", scope = [ref.Component("fixture")]
    binds = [{binds}]
}}
"#
        )
    };
    let gap = r#"gaps = [impl.Gap { reason = "Crash recovery" }]"#;
    let proof = r#"verifiers = [impl.File("proof.txt")]"#;
    repo.write("proof.txt", "ok")
        .spec("system.k", &with_binds(&[proof, gap]));
    let path = repo.root().to_owned();
    let root = path.as_path();
    ael!(root, "pin").ok();
    assert!(
        !std::fs::read_to_string(repo.path(".ael/ael.pins"))
            .unwrap()
            .contains("Crash recovery")
    );
    repo.commit("partial coverage");
    let reworded = proof.replace(
        "impl.File(\"proof.txt\")",
        "impl.File(\"proof.txt\") {purpose = \"Checks tick\"}",
    );
    repo.spec("system.k", &with_binds(&[&reworded, gap]));
    ael!(root, "diff", "--base", "HEAD", "--fail-on-breaking").ok();
    repo.spec("system.k", &with_binds(&[proof, gap]));
    assert!(
        ael!(root, "contract", "src/lib.rs")
            .ok()
            .stdout()
            .contains("Crash recovery")
    );
    repo.write("proof.txt", "changed")
        .write("src/lib.rs", "pub fn tick() { panic!() }\n");
    let check = |args: &[&str]| ael!(root).args(args).run().into_stdout();
    let drift = check(&[
        "check",
        "--base",
        "HEAD",
        "--incremental",
        "--allow-spec-edit",
    ]);
    assert!(drift.contains("drift/verifier-modified"), "{drift}");
    let review = check(&["diff", "--base", "HEAD", "--json"]);
    assert!(review.contains("verify/rerun-required"), "{review}");
    repo.write("proof.txt", "ok")
        .write("src/lib.rs", "pub fn tick() {}\n")
        .spec("system.k", &with_binds(&[proof]));
    repo.commit("fully verified");
    repo.spec("system.k", &with_binds(&[gap]));
    assert!(check(&["check", "--allow-spec-edit"]).contains("pin/needs-update"));
    ael!(root, "pin").ok();
    let diff = ael!(root, "diff", "--base", "HEAD", "--fail-on-breaking").exits(1);
    assert!(diff.stdout().contains("impl.verifiers"));
    ael!(root, "check", "--strict", "--allow-spec-edit").ok();
    repo.commit("gap only");
    repo.spec("system.k", &with_binds(&[]));
    ael!(root, "check").exits(3);
    assert!(
        ael!(root, "diff", "--base", "HEAD", "--fail-on-breaking")
            .ok()
            .stdout()
            .contains("impl.gaps")
    );
    assert!(
        check(&[
            "check",
            "--incremental",
            "--base",
            "HEAD",
            "--allow-spec-edit"
        ])
        .contains("lint/unverified-invariant")
    );
}

#[test]
fn vet_scopes_claims_before_grouping_and_handles_componentless_entities() {
    let repo = portable_repo();
    let report = |args: &[&str]| ael!(&repo).args(args).ok().json::<Value>();
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Requirement("r") {
                title = "R"
                statement = "R."
                binds = [
                    impl.Bind {
                        gaps = [impl.Gap { reason = " Missing " }, impl.Gap { reason = "Missing" }]
                    }
                ]
            }
            ael.Extern("ext") { title = "Ext", statement = "Ext." }
            ael.Invariant("i") { title = "I", statement = "I.", scope = [ref.Extern("ext")] }
        "#,
    );
    let draft = report(&["vet", "--json"]);
    assert_eq!(draft["empty_spec"], false);
    assert_eq!(draft["gaps"]["total"], 1);
    assert_eq!(draft["gaps"]["items"][0]["partial"], false);
    assert_eq!(draft["questions"]["total"], 1);
    let shared = r#"
ael.Component("other") { title = "Other", statement = "Other." }
ael.Invariant("a") {
    title = "A"
    statement = "A."
    scope = [ref.Component("fixture")]
    binds = [
        impl.Bind {
            verifiers = [impl.File("proof.txt"), impl.File("proof.txt") {purpose = "A"}]
        }
    ]
}
ael.Invariant("b") {
    title = "B"
    statement = "B."
    scope = [ref.Component("other")]
    binds = [impl.Bind {verifiers = [impl.File("proof.txt") {purpose = "B"}]}]
}
"#;
    repo.spec("system.k", &format!("{PORTABLE_SYSTEM_K}{shared}"));
    repo.write("proof.txt", "ok");
    let focused = report(&["vet", "--json", "--component", "fixture"]);
    assert_eq!(focused["questions"]["total"], 2);
    assert_eq!(
        focused["evidence"]["items"][0]["claims"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let other = report(&["vet", "--json", "--component", "other"]);
    assert_eq!(other["questions"]["total"], 0);
    assert_eq!(
        other["evidence"]["items"][0]["claims"][0]["purposes"],
        json!(["B"])
    );
}

#[test]
fn vet_asks_about_states_that_nothing_reads_writes_or_derives() {
    let repo = portable_repo();
    let extra = r#"
ael.Component("quiet") { title = "Quiet", statement = "No operations." }
ael.State("idle") { owner = ref.Component("quiet"), title = "Idle", statement = "Idle.", guarantees = { durability = "None. Lost when the process exits.", isolation = "Readers see only complete updates." } }
ael.State("free") { owner = ref.Component("fixture"), title = "Free", statement = "Free.", guarantees = { durability = "None. Lost when the process exits.", isolation = "Readers see only complete updates." } }
ael.State("source") { owner = ref.Component("fixture"), title = "Source", statement = "Source.", guarantees = { durability = "None. Lost when the process exits.", isolation = "Readers see only complete updates." } }
ael.State("derived") {
    owner = ref.Component("fixture")
    title = "Derived", statement = "Derived."
    derived_from = [ref.State("source")]
    guarantees = {
        durability = "None. Lost when the process exits."
        isolation = "Readers see only complete updates."
        freshness = "Includes every update to the source."
    }
}
"#;
    repo.spec("system.k", &format!("{PORTABLE_SYSTEM_K}{extra}"));
    let report: Value = ael!(&repo, "vet", "--section", "questions", "--json")
        .ok()
        .json();
    let subjects: Vec<_> = report["questions"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|q| q["entity"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, ["free"], "{report}");
}

#[test]
fn sqlite_fixture_shows_when_a_commit_is_durable() {
    let mut repo = TestRepo::new();
    repo.copy_dir(fixture_spec_dir("sqlite").parent().unwrap());
    repo.commit("base");

    let check: Value =
        serde_json::from_str(&ael_stdout(repo.root(), &["check", "--json"])).unwrap();
    assert_eq!(check["status"], "evaluated");
    assert_eq!(check["diagnostics"], json!([]));

    let durable = "invariant.wal_commit_durable";
    let context: Value =
        serde_json::from_str(&ael_stdout(repo.root(), &["inspect", durable, "--json"])).unwrap();
    let entity = |id: &str| {
        let entities = context["entities"].as_array().unwrap();
        entities.iter().find(|e| e["key"]["id"] == id).unwrap()
    };
    assert_eq!(
        entity("wal_commit_durable")["body"]["Invariant"]["holds_in"],
        json!([{ "journal_mode": ["WAL"], "synchronous": ["EXTRA", "FULL"] }])
    );
    assert!(
        entity("single_writer_serialization")["body"]["Invariant"]
            .get("holds_in")
            .is_none(),
        "a guarantee without regimes always holds"
    );

    let condition = "only when `journal_mode` is `WAL` and `synchronous` is `EXTRA` or `FULL`";
    for args in [
        &["inspect", durable][..],
        &["inspect", "component.wal"],
        &["inspect", "--kind", "invariant"],
        &["history", durable],
        &["map", "commit", "durable"],
    ] {
        assert!(
            ael_stdout(repo.root(), args).contains(condition),
            "{args:?}"
        );
    }

    // Dropping a value weakens the guarantee, so the diff is breaking and shows both conditions.
    let source = fs::read_to_string(repo.root().join(".ael/system.k")).unwrap();
    let narrowed = source.replace(
        r#"["WAL"], synchronous = ["FULL", "EXTRA"]"#,
        r#"["WAL"], synchronous = ["EXTRA"]"#,
    );
    assert_ne!(source, narrowed);
    repo.spec("system.k", &narrowed);
    let diff: Value = serde_json::from_str(&ael_stdout(repo.root(), &["diff", "--json"])).unwrap();
    assert_eq!(
        diff["breaking_changes"],
        json!([{
            "kind": "field_changed",
            "key": { "kind": "invariant", "id": "wal_commit_durable" },
            "field": "holds_in"
        }])
    );
    let review = ael_stdout(repo.root(), &["diff"]);
    assert!(review.contains("`EXTRA` or `FULL`"), "{review}");
}

#[test]
fn contract_keeps_inherited_and_satisfied_gaps_alongside_direct_tests() {
    let repo = portable_repo();
    let spec = PORTABLE_SYSTEM_K
        .replace(
            "Portable fixture.\"",
            r#"Portable fixture."
    parent = ref.Component("parent")
    satisfies = [ref.Requirement("durable")]"#,
        )
        .replace(
            "            code = [",
            "            verifiers = [impl.File(\"proof.txt\")]\n            code = [",
        );
    let extra = r#"
ael.Component("parent") { title = "Parent", statement = "Parent." }
ael.Requirement("durable") { title = "Durable", statement = "Durable.", binds = [impl.Bind {gaps = [impl.Gap { reason = "Recovery" }]}] }
ael.Invariant("safe") {
    title = "Safe"
    statement = "Safe."
    scope = [ref.Component("parent")]
    binds = [impl.Bind {gaps = [impl.Gap { reason = "Crash" }]}]
}
"#;
    repo.write("proof.txt", "ok")
        .spec("system.k", &format!("{spec}{extra}"));
    let contract: Value = ael!(&repo, "contract", "src/lib.rs", "--json").ok().json();
    let file = &contract["items"][0]["contract"];
    assert_eq!(file["verifiers"].as_array().unwrap().len(), 1);
    assert_eq!(file["unverified_gaps"].as_array().unwrap().len(), 2);
    let vet: Value = ael!(
        &repo,
        "vet",
        "--component",
        "fixture",
        "--section",
        "gaps",
        "--limit",
        "1",
        "--json"
    )
    .ok()
    .json();
    assert_eq!(vet["gaps"]["total"], 2);
    assert_eq!(
        vet["gaps"]["next_command"],
        "ael vet --section gaps --offset 1 --limit 1 --component fixture"
    );
}

#[test]
fn legacy_lock_fails_closed_across_check_pin_and_doctor() {
    let mut repo = portable_repo();
    repo.write("tests/proof.rs", "#[test]\nfn ok() { assert_eq!(1, 1); }\n")
        .spec("system.k", &with_tick_verifiers(r#"impl.Symbol("ok")"#));
    repo.commit("add verifier");
    ael!(&repo, "pin").ok();
    repo.commit("add pins");

    fs::rename(repo.path(".ael/ael.pins"), repo.path(".ael/ael.lock")).unwrap();
    repo.commit("legacy lock");
    repo.write(
        "tests/proof.rs",
        "#[test]\nfn ok() { debug_assert_eq!(1, 1); }\n",
    );

    let legacy_check = ael!(&repo, "check", "--json").exits(1);
    let legacy_json: Value = legacy_check.json();
    assert_eq!(legacy_json["diagnostics"][0]["rule"], "pin/invalid");
    assert_eq!(
        legacy_json["diagnostics"][0]["loc"]["file"],
        ".ael/ael.lock"
    );
    assert!(
        legacy_json["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains(".ael/ael.lock")
    );
    ael!(&repo, "pin").exits(2);
    let legacy_doctor = ael!(&repo, "doctor").exits(1);
    assert!(
        legacy_doctor
            .stdout()
            .contains("git mv .ael/ael.lock .ael/ael.pins")
    );
}

#[test]
fn removed_v02_flags_emit_migration_hints() {
    let repo = portable_repo();
    for (args, expected) in [
        (&["lock"][..], "ael pin"),
        (&["--root", ".", "lock"][..], "ael pin"),
        (&["--root=.", "--no-daemon", "lock"][..], "ael pin"),
        (&["schema"][..], "ael dev json-schema"),
        (&["reconcile"][..], "ael vet"),
        (&["check", "--only-new"][..], "--incremental"),
        (&["check", "--depth"][..], "ael vet"),
        (
            &["inspect", "component.fixture", "--max-tokens", "100"][..],
            "--full",
        ),
        (&["setup", "--yes"][..], "--non-interactive"),
    ] {
        let out = ael!(&repo).args(args).exits(2);
        let stderr = out.stderr();
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
    }

    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let not_utf8 = std::ffi::OsStr::from_bytes(b"loc\xff");
        ael!(&repo).arg(not_utf8).exits(2);
    }
}

#[test]
fn inspect_renders_gap_and_rejects_unknown_id() {
    let mut gap_repo = portable_repo();
    gap_repo.spec(
        "system.k",
        &format!(
            "{PORTABLE_SYSTEM_K}\nael.Invariant(\"safe\") {{\n    title = \"Safe\"\n    statement = \"Safe.\"\n    scope = [ref.Component(\"fixture\")]\n    binds = [impl.Bind {{gaps = [impl.Gap {{ reason = \"Needs fault injection\" }}]}}]\n}}\n"
        ),
    );
    gap_repo.commit("add gap");
    let inspect_gap = ael!(&gap_repo, "inspect", "invariant.safe")
        .ok()
        .into_stdout();
    assert!(
        inspect_gap.contains("Needs fault injection"),
        "{inspect_gap}"
    );
    let inspect_missing = ael!(&gap_repo, "inspect", "component.nope_xyz").exits(2);
    assert!(
        inspect_missing
            .stderr()
            .contains("no entity matched `component.nope_xyz`")
    );
}

#[test]
fn removed_setup_mode_exits_2_without_writing() {
    let mut non_empty = TestRepo::new();
    non_empty.write("src/lib.rs", "pub fn hi() {}\n");
    non_empty.commit("src");
    for mode in [
        &["--mode", "greenfield"][..],
        &["--mode", "agent"][..],
        &["--mode=skip"][..],
    ] {
        let args = [&["setup", "--non-interactive"][..], mode].concat();
        let out = ael!(&non_empty).args(&args).exits(2);
        let stderr = out.stderr();
        assert!(
            stderr.contains("hint: `ael setup --mode` was removed"),
            "{stderr}"
        );
        assert!(stderr.contains("ael skill install"), "{stderr}");
        assert!(!non_empty.path(".ael").exists(), "{args:?}");
        assert!(!non_empty.path(".agents").exists(), "{args:?}");
    }
}

#[test]
fn broken_or_non_git_diff_and_skill_uninstall_cleanup() {
    let mut broken = TestRepo::new();
    broken
        .with_kcl_mod("broken", &[])
        .spec("broken.k", "ael.Component(\"x\") { syntax error\n");
    broken.commit("broken");
    ael!(&broken, "diff").exits(1);
    let non_git = TestRepo::non_git();
    non_git
        .with_kcl_mod("ng", &[])
        .spec("system.k", PORTABLE_SYSTEM_K);
    ael!(&non_git, "diff").exits(2);

    let skill_repo = TestRepo::non_git();
    ael!(&skill_repo, "skill", "install").ok();
    assert!(
        skill_repo
            .path(".agents/skills/ael-init/SKILL.md")
            .is_file()
    );
    ael!(&skill_repo, "skill", "uninstall").ok();
    assert!(!skill_repo.path(".agents").exists());
}

#[test]
fn context_greenfield_mixed_hooks_and_doctor_e2e() {
    fn check_status(report: &Value, id: &str) -> Option<String> {
        report["checks"]
            .as_array()?
            .iter()
            .find(|c| c["id"] == id)
            .and_then(|c| c["status"].as_str())
            .map(str::to_owned)
    }

    // 1. Greenfield System-only workspace: check --strict, map, vet, doctor all succeed.
    let sys_repo = TestRepo::new();
    sys_repo.with_kcl_mod("gorilla_mux", &[]).write_fixture(
        r#"
            //- .ael/system.k
            ael.System {
                title = "Gorilla Mux"
                statement = "HTTP request router and URL matcher for Go net/http services."
            }
        "#,
    );
    let check_json: Value = ael!(&sys_repo, "check", "--strict", "--json").ok().json();
    assert_eq!(check_json["entities"], 0);
    assert_eq!(check_json["diagnostics"], json!([]));
    let map_md = ael!(&sys_repo, "map").ok().into_stdout();
    assert!(
        map_md.starts_with(
            "# System map: Gorilla Mux\n\nHTTP request router and URL matcher for Go net/http services.\n\n0 entities"
        ),
        "{map_md}"
    );
    ael!(&sys_repo, "vet").ok();
    let doc_json: Value = ael!(&sys_repo, "doctor", "--json").ok().json();
    assert_eq!(doc_json["ok"], true);
    assert_eq!(check_status(&doc_json, "corpus").as_deref(), Some("ok"));
    assert_eq!(
        check_status(&doc_json, "spec_changes").as_deref(),
        Some("warn")
    );

    // 2. Genuinely empty `.ael/` file still fails doctor corpus check.
    let empty_repo = TestRepo::new();
    empty_repo
        .with_kcl_mod("empty_doc", &[])
        .spec("empty.k", "# comment only\n");
    let empty_doc = ael!(&empty_repo, "doctor", "--json").exits(1);
    let empty_json: Value = empty_doc.json();
    assert_eq!(check_status(&empty_json, "corpus").as_deref(), Some("fail"));
    assert!(check_status(&empty_json, "spec_changes").is_none());

    // 3. Mixed workspace: System.title replaces root inference; legacy omits context; readonly exits 3.
    let mut mixed = TestRepo::new();
    mixed
        .with_kcl_mod("gorilla_mux", &[])
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("mux") { title = "Mux", statement = "Routes HTTP requests.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }

                //- src/mux.ts
                export function matchRoute() {}
            "#,
        );
    let legacy_map: Value = ael!(&mixed, "map", "--json").ok().json();
    assert_eq!(legacy_map["system"], "mux");
    assert!(legacy_map.get("context").is_none());

    mixed.write_fixture(
        r#"
            //- .ael/context.k
            ael.System { title = "Gorilla Mux", statement = "HTTP request router and URL matcher." }
            ael.Term {
                title = "Reverse routing"
                statement = "Building a concrete URL path from a named route."
                avoid = ["URL formatting"]
            }
        "#,
    );
    ael!(&mixed, "pin").ok();
    mixed.commit("commit mixed spec with context");
    ael!(&mixed, "check", "--strict").ok();
    let mixed_map = ael!(&mixed, "map").ok().into_stdout();
    assert!(
        mixed_map
            .starts_with("# System map: Gorilla Mux\n\nHTTP request router and URL matcher.\n"),
        "{mixed_map}"
    );
    assert!(
        mixed_map.contains("Top-level components: mux\nTerms: Reverse routing\n"),
        "{mixed_map}"
    );
    let by_synonym = ael!(&mixed, "map", "formatting").ok().into_stdout();
    assert!(
        by_synonym.contains("- **Reverse routing**: ")
            && by_synonym.contains("(avoid: URL formatting)"),
        "{by_synonym}"
    );

    // 4. Hooks deliver Context on compaction (Claude) and session-start (Pi) when opted in.
    let mut child = ael(mixed.root())
        .args(["hook", "claude-code", "session-start"])
        .env("AEL_HOOK_MAP", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let payload = json!({
        "session_id": "sess-compact",
        "cwd": mixed.root().to_string_lossy(),
        "source": "compact",
    })
    .to_string();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.as_bytes())
        .unwrap();
    let claude_out = child.wait_with_output().unwrap();
    assert!(claude_out.status.success());
    let claude_json: Value = serde_json::from_slice(&claude_out.stdout).unwrap();
    let claude_ctx = claude_json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert_eq!(claude_ctx.trim_end(), mixed_map.trim_end());

    let pi_json: Value = ael!(
        &mixed,
        "hook",
        "pi",
        "session-start",
        "--session-id",
        "pi-ctx-1",
        "--include-map"
    )
    .ok()
    .json();
    assert_eq!(pi_json["decision"], "context");
    assert_eq!(
        pi_json["message"].as_str().unwrap().trim_end(),
        mixed_map.trim_end()
    );

    // 5. Editing committed `.ael/context.k` trips `spec/readonly` (exit 3).
    mixed.write_fixture(
        r#"
            //- .ael/context.k
            ael.System { title = "Unaccepted", statement = "Should fail." }
        "#,
    );
    ael!(&mixed, "check").exits(3);

    // 6. Duplicate System fails `ael check` (exit 1) and yields partial `ael map`.
    let dup = TestRepo::new();
    dup.with_kcl_mod("dup_cli", &[]).write_fixture(
        r#"
            //- .ael/a.k
            ael.System { title = "Alpha", statement = "First." }

            //- .ael/b.k
            ael.System { title = "Beta", statement = "Duplicate." }
        "#,
    );
    ael!(&dup, "check", "--json").exits(1);
    let dup_map: Value = ael!(&dup, "map", "--json").ok().json();
    assert_eq!(dup_map["corpus_status"], "partial");
    assert_eq!(dup_map["system"], "Alpha");
}

#[test]
fn features_with_and_without_workspace() {
    let repo = TestRepo::new();
    let root = repo.root();
    let check_catalog = |security: bool| {
        let md = ael!(root, "features").ok().into_stdout();
        assert!(md.contains(&format!(
            "pack:security | pack | stable | false | {security}"
        )));
        let json = ael!(root, "features", "--json").ok().into_stdout();
        let rows: Vec<Value> = serde_json::from_str(&json).unwrap();
        for id in [
            "lang:c",
            "lang:go",
            "lang:python",
            "lang:rust",
            "lang:typescript",
        ] {
            let language = rows.iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(language["default_enabled"], true);
            assert_eq!(language["enabled"], true);
        }
        for id in [
            "lang:java",
            "lang:solidity",
            "lang:csharp",
            "lang:gdscript",
            "lang:luau",
            "lang:cuda",
            "lang:elixir",
        ] {
            let language = rows.iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(language["maturity"], "experimental");
            assert_eq!(language["default_enabled"], false);
        }
        assert_eq!(rows.last().unwrap()["id"], "pack:security");
        assert_eq!(rows.last().unwrap()["enabled"], security);
    };
    check_catalog(false);

    // Structured capabilities via `--lang` filter (bare, `lang:`-prefixed, and unknown).
    let rust_rows: Vec<Value> = ael!(root, "features", "--lang", "rust", "--json")
        .ok()
        .json();
    assert_eq!(rust_rows.len(), 1);
    assert_eq!(rust_rows[0]["id"], "lang:rust");
    assert_eq!(
        rust_rows[0]["capabilities"]["import_precision"],
        "symbol_reexport"
    );
    assert_eq!(rust_rows[0]["capabilities"]["reexport_forwarding"], true);
    assert_eq!(
        rust_rows[0]["capabilities"]["test_entry_detection"],
        "attribute"
    );
    assert!(
        rust_rows[0]["capabilities"]["known_limits"]
            .as_array()
            .is_some_and(|limits| !limits.is_empty())
    );
    let ts_rows: Vec<Value> = ael!(root, "features", "--lang", "lang:typescript", "--json")
        .ok()
        .json();
    assert_eq!(ts_rows.len(), 1);
    assert_eq!(ts_rows[0]["id"], "lang:typescript");
    let unknown = ael!(root, "features", "--lang", "bogus").exits(2);
    assert!(
        unknown.stderr().contains("unknown language `bogus`"),
        "{unknown}"
    );

    repo.with_kcl_mod("demo", &["security"]);
    let manifest = root.join(".ael/kcl.mod");
    let config = std::fs::read_to_string(&manifest).unwrap();
    let set_gates = |gates: &[&str]| {
        std::fs::write(&manifest, format!("{config}experimental = {gates:?}\n")).unwrap()
    };
    set_gates(&["lang:rust"]);
    check_catalog(true);
    repo.write(".ael/main.k", "x = 1\n");
    check_catalog(true);
    for gate in ["lang:unknown", "pack:unknown"] {
        set_gates(&[gate]);
        for command in ["features", "map", "check"] {
            let result = ael!(root, command).run();
            assert!(result.code() != 0);
            assert!(result.stderr().contains(gate), "{result}");
        }
    }
}

#[test]
fn fidelity_reports_three_way_parse_recovery_and_warns_only_when_partial() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("web", &[]).write(
        ".ael/kcl.mod",
        "[package]\nname = \"web\"\nversion = \"0.1.0\"\n\n[ael]\nignore = [\"**/*.js\", \"src/gen.ts\"]\n",
    );
    repo.write("package.json", "{\"name\":\"web\"}\n")
        .write("src/gen.ts", "export const g = 1;\n")
        .write(
            "src/app.ts",
            "import './styles.css';\nimport { g } from './gen';\nimport { nope } from './missing';\nexport const v = [g, nope];\n",
        )
        .write(
            "src/recovered.ts",
            "export function kept(): number { return 1; }\nexport function broken( { const x = ; }\n",
        )
        .write_bytes("src/lossy.ts", b"// caf\xe9\nexport const lossy = 1;\n");

    let args = ["scan", "--section", "fidelity", "--json"];
    let report: Value = ael!(&repo).args(args).ok().json();
    assert_eq!(report["fidelity"]["parse_failed_files"], 0);
    assert_eq!(report["fidelity"]["syntax_recovered_files"], 1);
    assert_eq!(report["fidelity"]["lowering_issue_files"], 1);
    assert_eq!(
        report["fidelity"]["import_resolution"]["unresolved_internal"],
        1
    );
    assert_eq!(report["fidelity"]["partial"], true);

    let scan_md = ael!(&repo, "scan").ok().into_stdout();
    assert!(scan_md.contains("! Partial index:"), "{scan_md}");
    let fidelity_md = ael!(&repo, "scan", "--section", "fidelity")
        .ok()
        .into_stdout();
    assert!(fidelity_md.contains("## Index fidelity"), "{fidelity_md}");
    assert!(
        fidelity_md.contains("### Syntax-recovered files"),
        "{fidelity_md}"
    );

    let clean = TestRepo::non_git();
    clean
        .write("package.json", "{\"name\":\"clean\"}\n")
        .write("src/ok.ts", "export function ok() { return 1; }\n");
    let clean_args = ["scan", "--section", "fidelity", "--json"];
    let clean_report: Value = ael!(&clean).args(clean_args).ok().json();
    assert_eq!(
        clean_report["fidelity"]["partial"], false,
        "{clean_report:#}"
    );
    let clean_md = ael!(&clean, "scan").ok().into_stdout();
    assert!(!clean_md.contains("! Partial index:"), "{clean_md}");
}

#[test]
fn scan_cli_flags_stdin_and_daemon_parity() {
    let mut repo = rust_package_repo("svc", "2021");
    repo.write("src/lib.rs", "pub mod config;\npub mod admin;\n")
        .write(
            "src/config/inner.rs",
            "pub fn reload() -> bool { true }\npub fn dup() {}\n",
        )
        .write("src/config/mod.rs", "mod inner;\npub use inner::reload;\n")
        .write(
            "src/admin.rs",
            "use crate::config::reload;\npub fn handle() -> bool { reload() }\npub fn dup() {}\n",
        )
        .write("src/skip.rs", "pub fn skip() {}\n")
        .write(
            "tests/check.rs",
            "use svc::config::reload;\n#[test] fn it_reload() { assert!(reload()); }\n",
        )
        .with_kcl_mod("svc", &[])
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("config") { title = "Config", statement = "Config.", binds = [impl.Bind {code = [impl.Glob("src/config/**")]}] }
                ael.Component("admin") {
                    title = "Admin"
                    statement = "Admin."
                    uses = [ref.Component("config")]
                    binds = [impl.Bind {code = [impl.File("src/admin.rs"), impl.File("src/lib.rs")]}]
                }
                ael.Operation("reload") {
                    owner = ref.Component("config")
                    title = "Reload"
                    statement = "Reload."
                    binds = [impl.Bind {code = [impl.Symbol("reload")]}]
                }
            "#,
        );
    let manifest = std::fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    repo.spec(
        "kcl.mod",
        &format!("{manifest}\n[ael]\nignore = [\"src/skip.rs\"]\n"),
    );
    repo.commit("init");

    let json = |args: &[&str]| -> Value { ael!(&repo).args(args).ok().json() };
    let piped = |args: &[&str], input: &str| -> String {
        ael!(&repo).args(args).stdin(input).ok().into_stdout()
    };

    // --refs --direction + exit 2 on ambiguous/missing target.
    let out = json(&[
        "scan",
        "--refs",
        "src/admin.rs#handle",
        "--direction",
        "out",
        "--json",
    ]);
    assert!(
        out["outgoing"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["file"] == "src/config/inner.rs")
    );
    for bad in ["dup", "missing"] {
        ael!(&repo, "scan", "--refs", bad).exits(2);
    }

    // --anchors --stdin opt-in, --compact recipes, and --compact --json exit 2.
    let target_args = [
        "scan",
        "--anchors",
        "--json",
        "--target",
        "src/config/inner.rs#reload",
    ];
    let no_stdin: Value =
        serde_json::from_str(&piped(&target_args, "src/admin.rs#handle\n")).unwrap();
    assert_eq!(no_stdin["targets"].as_array().unwrap().len(), 1);
    let with_stdin: Value = serde_json::from_str(&piped(
        &[&target_args[..], &["--stdin"]].concat(),
        "\nsrc/admin.rs#handle\nmissing\n",
    ))
    .unwrap();
    assert_eq!(with_stdin["targets"].as_array().unwrap().len(), 3);
    let compact = piped(
        &[
            "scan",
            "--anchors",
            "--compact",
            "--target",
            "src/config/inner.rs#reload",
            "--target",
            "tests/check.rs#it_reload",
        ],
        "",
    );
    let recipes: Vec<_> = compact.lines().filter(|l| l.starts_with("impl.")).collect();
    assert_eq!(
        recipes,
        [r#"impl.Symbol("reload")"#, r#"impl.Symbol("it_reload")"#]
    );
    ael!(&repo, "scan", "--anchors", "--compact", "--json").exits(2);

    // --section files, --symbols/--tests shortcuts, and removed --limit/--offset exit 2.
    let files = json(&["scan", "--section", "files", "--json"]);
    assert_eq!(files["files"]["total"], 4);
    assert!(
        files["files"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["file"] != "src/skip.rs")
    );
    for section in ["symbols", "tests"] {
        assert_eq!(
            json(&["scan", &format!("--{section}"), "--json"]),
            json(&["scan", "--section", section, "--json"]),
            "{section}"
        );
    }
    for removed in [
        vec!["scan", "--limit", "1"],
        vec!["scan", "--section", "files", "--offset", "1"],
    ] {
        ael!(&repo).args(removed).exits(2);
    }

    // Single UDS daemon lifecycle parity across refs, batched anchors, and files section.
    let guard = DaemonGuard::new(ael_bin(), repo.root());
    for args in [
        &["scan", "--refs", "src/config/inner.rs#reload", "--json"][..],
        &[
            "scan",
            "--anchors",
            "--json",
            "--target",
            "src/config/inner.rs#reload",
        ][..],
        &["scan", "--section", "files", "--json"][..],
    ] {
        assert_eq!(
            guard.ael(&repo).args(args).ok().stdout(),
            ael!(&repo).args(args).ok().stdout(),
            "{args:?}"
        );
    }
    let status: Value = guard
        .ael(&repo)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    assert_eq!(status["running"], true, "expected live daemon: {status}");
}

#[test]
fn contract_and_inspect_symbol_targets_batching_and_daemon_parity() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("contract_symbols", &[])
        .write_fixture(
            r#"
                //- src/lib.rs
                pin_project! {
                    pub struct Pin {}
                }
                pub fn alpha() {}
                pub fn beta() {}
                #[test] fn check_both() {}

                //- .ael/system.k
                ael.Component("core") { title = "Core", statement = "Runs core work.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
                ael.Requirement("valid") {
                    title = "Valid"
                    statement = "Inputs stay valid."
                    binds = [
                        impl.Bind {
                            verifiers = [impl.Symbol("check_both")]
                            gaps = [impl.Gap { reason = "Empty inputs are untested." }]
                        }
                    ]
                }
                ael.Invariant("safe") { title = "Safe", statement = "State stays safe.", scope = [ref.Component("core")] }
                ael.Decision("guard") { title = "Guard", statement = "Guard every entry.", rationale = "Safety.", affects = [ref.Component("core")] }
                ael.Operation("alpha") {
                    owner = ref.Component("core")
                    title = "Alpha", statement = "First operation."
                    satisfies = [ref.Requirement("valid")], preserves = [ref.Invariant("safe")]
                    binds = [impl.Bind {code = [impl.Symbol("alpha")]}]
                }
                ael.Operation("beta") {
                    owner = ref.Component("core")
                    title = "Beta", statement = "Second operation."
                    satisfies = [ref.Requirement("valid")], preserves = [ref.Invariant("safe")]
                    binds = [impl.Bind {code = [impl.Symbol("beta")]}]
                }
            "#,
        );
    let root = repo.root();

    // FILE#SYMBOL + --symbol JSON focus.
    let batch: Value = ael!(
        root,
        "contract",
        "--json",
        "src/lib.rs#alpha",
        "--symbol",
        "beta"
    )
    .ok()
    .json();
    let items = batch["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{batch}");
    for (item, name) in items.iter().zip(["alpha", "beta"]) {
        let c = &item["contract"];
        assert_eq!(c["canonical"], format!("src/lib.rs#crate::{name}"));
        assert_eq!(c["target_symbol"]["symbol"], format!("crate::{name}"));
        assert_eq!(c["operations"].as_object().unwrap().len(), 1);
        assert_eq!(c["requirements"][0]["entity"], "requirement.valid");
        assert_eq!(c["verifiers"][0]["target"], "check_both");
    }

    // Unindexed symbol fallback (exit 0) vs missing symbol/file (exit 2).
    let fallback = ael!(root, "contract", "src/lib.rs#pin_project!")
        .ok()
        .into_stdout();
    assert!(fallback.contains("pin_project!") && !fallback.contains("## Target symbol"));
    for bad in [
        vec!["contract", "--symbol", "MacroGenerated"],
        vec!["contract", "src/missing.rs#MacroGenerated"],
    ] {
        ael!(root).args(bad).exits(2);
    }

    // Batched contracts lift shared governing evidence once above the items.
    let batched = ael!(root, "contract", "src/lib.rs#alpha", "src/lib.rs#beta")
        .ok()
        .into_stdout();
    for fact in [
        "Inputs stay valid.",
        "State stays safe.",
        "Guard every entry.",
        "Empty inputs are untested.",
    ] {
        assert_eq!(batched.matches(fact).count(), 1, "{batched}");
    }
    assert!(batched.find("Inputs stay valid.").unwrap() < batched.find("# Edit contract").unwrap());

    // `inspect FILE#SYMBOL` uses Essential scope by default and expands under `--full`;
    // multi-target inspect promotes shared claims above the per-root sections.
    let compact = ael!(root, "inspect", "src/lib.rs#alpha").ok().into_stdout();
    assert!(compact.contains("First operation.") && compact.contains("operation.alpha"));
    assert!(
        !compact.contains("Inputs stay valid."),
        "single-root inspect should default to Essential scope:\n{compact}"
    );
    let full = ael!(root, "inspect", "--full", "src/lib.rs#alpha")
        .ok()
        .into_stdout();
    assert!(full.contains("Inputs stay valid."), "{full}");
    let bare = ael!(root, "inspect", "beta").ok().into_stdout();
    assert!(bare.contains("Second operation.") && bare.contains("operation.beta"));
    let multi = ael!(root, "inspect", "operation.alpha", "operation.beta")
        .ok()
        .into_stdout();
    for fact in ["Inputs stay valid.", "State stays safe."] {
        assert_eq!(multi.matches(fact).count(), 1, "{multi}");
        assert!(multi.find(fact).unwrap() < multi.find("First operation.").unwrap());
    }

    // Single UDS daemon parity pass for both `contract` and `inspect`.
    let guard = DaemonGuard::new(ael_bin(), root);
    for args in [
        &["contract", "--json", "src/lib.rs#alpha", "--symbol", "beta"][..],
        &["inspect", "src/lib.rs#alpha"][..],
    ] {
        assert_eq!(
            guard.ael(root).args(args).ok().stdout(),
            ael!(root).args(args).ok().stdout(),
            "{args:?}"
        );
    }
    let status: Value = guard
        .ael(root)
        .args(["serve", "--status", "--json"])
        .ok()
        .json();
    assert_eq!(status["running"], true, "expected live daemon: {status}");
}

fn diff_impact_json(root: &Path, args: &[&str]) -> Value {
    ael!(root).args(args).ok().json()
}

fn diff_impact_touched_ids(report: &Value) -> Vec<String> {
    report["changed_obligations"]["touched"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["entity"]["id"].as_str().unwrap().to_owned())
        .collect()
}

fn diff_impact_symbol_row<'a>(report: &'a Value, suffix: &str) -> &'a Value {
    report["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["symbol"].as_str().unwrap().ends_with(suffix))
        .unwrap_or_else(|| panic!("missing symbol `{suffix}` in {report:#}"))
}

fn diff_impact_repo() -> TestRepo {
    let mut repo = rust_package_repo("impact_demo", "2021");
    repo.write(
        "src/lib.rs",
        "pub mod app;\npub mod other;\npub mod storage;\npub mod util;\n",
    )
    .write("src/storage.rs", "pub fn read_secret() -> i32 { 1 }\n")
    .write("src/util.rs", "pub fn helper() -> i32 { 7 }\n")
    .write("src/app.rs", "pub fn handle() -> i32 { 2 }\n")
    .write("src/app/extra.rs", "pub fn extra() -> i32 { 5 }\n")
    .write("src/other.rs", "pub fn work() -> i32 { 9 }\n")
    .write(
        "tests/handle.rs",
        "use impact_demo::app::handle;\n#[test] fn test_handle() { assert_eq!(handle(), 2); }\n",
    )
    .with_kcl_mod("impact_demo", &[])
    .write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("app") {
                title = "App"
                statement = "App."
                uses = [ref.Component("util")]
                forbids = [ref.Component("storage")]
                binds = [impl.Bind {code = [impl.Glob("src/app*.rs"), impl.Glob("src/app/**")]}]
            }
            ael.Component("storage") { title = "Storage", statement = "Storage.", binds = [impl.Bind {code = [impl.File("src/storage.rs")]}] }
            ael.Component("util") { title = "Util", statement = "Util.", binds = [impl.Bind {code = [impl.File("src/util.rs")]}] }
            ael.Component("other") { title = "Other", statement = "Other.", binds = [impl.Bind {code = [impl.File("src/other.rs")]}] }
            ael.Requirement("req_handle") {
                title = "Handle"
                statement = "Handles requests."
                binds = [impl.Bind {verifiers = [impl.Symbol("test_handle")]}]
            }
            ael.Requirement("req_other") { title = "Other", statement = "Other work." }
            ael.Invariant("inv_app") { title = "App inv", statement = "Isolated.", scope = [ref.Component("app")] }
            ael.Operation("handle") {
                owner = ref.Component("app")
                title = "Handle", statement = "Handles one request."
                satisfies = [ref.Requirement("req_handle")]
                preserves = [ref.Invariant("inv_app")]
                binds = [impl.Bind {code = [impl.Symbol("handle")], verifiers = [impl.Symbol("test_handle")]}]
            }
            ael.Operation("work") {
                owner = ref.Component("other")
                title = "Work", statement = "Other work."
                satisfies = [ref.Requirement("req_other")]
                binds = [impl.Bind {code = [impl.Symbol("work")]}]
            }
        "#,
    );
    repo.commit("baseline");
    repo
}

#[test]
fn diff_impact_classifies_edits_edges_renames_and_daemon_parity() {
    let repo = diff_impact_repo();
    let impact = |root: &Path| diff_impact_json(root, &["diff", "--impact", "--json"]);

    // Body-only vs signature-only vs deleted vs verifier-only edits + daemon parity.
    repo.write("src/app.rs", "pub fn handle() -> i32 { 22 }\n");
    let body = {
        let guard = DaemonGuard::new(ael_bin(), repo.root());
        let args = &["diff", "--impact", "--json"];
        let via_daemon = guard.ael(&repo).args(args).ok().into_stdout();
        let direct = ael!(&repo).args(args).ok().into_stdout();
        assert_eq!(via_daemon, direct);
        serde_json::from_str::<Value>(&via_daemon).expect("valid diff --impact JSON")
    };
    assert_eq!(
        diff_impact_symbol_row(&body, "::handle")["change"],
        "body_changed"
    );

    let ids = diff_impact_touched_ids(&body);
    assert!(
        ids.iter().any(|id| id == "req_handle")
            && ids.iter().any(|id| id == "handle")
            && !ids.iter().any(|id| id == "req_other")
    );

    repo.write("src/app.rs", "pub fn handle(_x: i32) -> i32 { 2 }\n");
    let sig = impact(repo.root());
    assert_eq!(
        diff_impact_symbol_row(&sig, "::handle")["change"],
        "signature_changed"
    );
    assert_eq!(
        diff_impact_symbol_row(&sig, "::handle")["body_changed"],
        false
    );

    repo.write("src/app.rs", "");
    let deleted = impact(repo.root());
    assert_eq!(
        diff_impact_symbol_row(&deleted, "::handle")["change"],
        "deleted"
    );
    assert_eq!(deleted["has_broken_anchors"], true);

    repo.git(&["checkout", "--", "src/app.rs"]);
    repo.write(
        "tests/handle.rs",
        "use impact_demo::app::handle;\n#[test] fn test_handle() { assert_eq!(handle(), 2); assert!(true); }\n",
    );
    let verifier = impact(repo.root());
    assert!(
        diff_impact_symbol_row(&verifier, "::test_handle")["direct_obligations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["target"] == "requirement.req_handle")
    );

    // Added forbidden vs allowed import edges, `--fail-on-breaking`, and `--path` filter.
    repo.git(&["checkout", "--", "tests/handle.rs"]);
    repo.write(
        "src/app.rs",
        "use crate::storage::read_secret;\nuse crate::util::helper;\npub fn handle() -> i32 { read_secret() + helper() }\n",
    );
    repo.write("src/other.rs", "pub fn work() -> i32 { 99 }\n");
    let edges = impact(repo.root());
    assert_eq!(edges["has_forbidden_edge_additions"], true);
    assert_eq!(edges["has_breaking_changes"], true);
    ael!(&repo, "diff", "--impact", "--fail-on-breaking").exits(1);
    let scoped = diff_impact_json(
        repo.root(),
        &["diff", "--impact", "--path", "src/app.rs", "--json"],
    );
    assert_eq!(scoped["files"].as_array().unwrap().len(), 1);

    // Git rename detection & unmodeled changes remain advisory under `--fail-on-breaking`.
    repo.git(&["reset", "--hard", "HEAD"]);
    repo.git(&["mv", "src/app/extra.rs", "src/app/renamed.rs"]);
    repo.write("src/unowned.rs", "pub fn loose() -> i32 { 1 }\n");
    let renamed = impact(repo.root());
    assert!(
        renamed["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["status"] == "renamed")
    );
    ael!(&repo, "diff", "--impact", "--fail-on-breaking").ok();
}

#[test]
fn diff_impact_handles_all_four_spec_states_and_waived_barrel_edges() {
    let spec_state = |root: &Path| {
        diff_impact_json(root, &["diff", "--impact", "--json"])["honesty"]["spec_state"]["state"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // 1. Cold start (none) -> 2. Added -> 3. Removed.
    let mut cold = rust_package_repo("states", "2021");
    cold.write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
    cold.commit("base");
    cold.write("src/lib.rs", "pub fn alpha() -> i32 { 2 }\n");
    assert_eq!(spec_state(cold.root()), "none");
    cold.with_kcl_mod("states", &[]).write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("core") { title = "Core", statement = "Core.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
        "#,
    );
    assert_eq!(spec_state(cold.root()), "added");
    cold.commit("with spec");
    fs::remove_dir_all(cold.root().join(".ael")).unwrap();
    assert_eq!(spec_state(cold.root()), "removed");

    // 4. Partial compile error degrades gracefully.
    let partial = diff_impact_repo();
    partial.write_fixture(
        r#"
            //- src/app.rs
            pub fn handle() -> i32 { 22 }

            //- .ael/bad.k
            ael.Component("x") { bad_field = true }
        "#,
    );
    let p = diff_impact_json(partial.root(), &["diff", "--impact", "--json"]);
    assert_eq!(p["honesty"]["spec_state"]["state"], "partial_compile");
    assert!(
        !p["honesty"]["spec_state"]["head_errors"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Waived forbidden edge via TS barrel redirection stays non-breaking.
    let mut ts = TestRepo::new();
    ts.with_kcl_mod("barrel", &[])
        .write_fixture(
            r#"
                //- src/helper.ts
                export function value(): number { return 1; }

                //- src/storage/one.ts
                export function value(): number { return 2; }

                //- src/barrel.ts
                export { value } from './helper';

                //- src/app.ts
                import { value } from './barrel';
                export const v = value();

                //- .ael/system.k
                ael.Component("app") {
                    title = "App"
                    statement = "App."
                    uses = [ref.Component("util")]
                    forbids = [ref.Component("storage")]
                    binds = [impl.Bind {code = [impl.File("src/app.ts")]}]
                }
                ael.Component("util") {
                    title = "Util"
                    statement = "Util."
                    binds = [impl.Bind {code = [impl.File("src/barrel.ts"), impl.File("src/helper.ts")]}]
                }
                ael.Component("storage") { title = "Storage", statement = "Storage.", binds = [impl.Bind {code = [impl.File("src/storage/one.ts")]}] }
            "#,
        );
    ts.commit("base");
    ts.write_fixture(
        r#"
            //- src/barrel.ts
            export { value } from './storage/one';

            //- .ael/changes/waive.k
            change.Change("waive") { title = "Waive", statement = "Temp.", rationale = "Test.", base = "HEAD", waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("app")], reason = "Test" }] }
        "#,
    );
    let waived = diff_impact_json(ts.root(), &["diff", "--impact", "--json"]);
    assert!(
        waived["added_import_edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["from"] == "component.app"
                && e["to"] == "component.storage"
                && e["declared_status"] == "waived")
    );
    assert_eq!(waived["has_breaking_changes"], false);
}

#[test]
fn diff_impact_keeps_obligations_and_uncovered_paths_advisory() {
    let mut repo = diff_impact_repo();
    let impact = |root: &Path| diff_impact_json(root, &["diff", "--impact", "--json"]);

    // Pure rename pairs paths before intersecting symbol lines (no false obligation touches).
    repo.git(&["mv", "src/app.rs", "src/app_moved.rs"]);
    let moved = impact(repo.root());
    assert_eq!(moved["files"][0]["status"], "renamed");
    assert!(
        moved["changed_obligations"]["touched"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    repo.git(&["reset", "--hard", "HEAD"]);

    // Spec line-only shifts are ignored while semantic statement edits seed only the edited entity.
    let spec = fs::read_to_string(repo.root().join(".ael/system.k")).unwrap();
    repo.spec("system.k", &format!("# Shift source lines\n{spec}"));
    assert!(
        impact(repo.root())["changed_obligations"]["touched"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    repo.spec(
        "system.k",
        &format!(
            "# Shift source lines\n{}",
            spec.replace("Handles one request.", "Handles updated request.")
        ),
    );
    let spec_ids = diff_impact_touched_ids(&impact(repo.root()));
    assert!(spec_ids.iter().any(|id| id == "handle"), "{spec_ids:?}");
    assert!(!spec_ids.iter().any(|id| id == "work"), "{spec_ids:?}");
    repo.git(&["checkout", "--", ".ael/system.k"]);

    // Body edit + uncovered path, path filter, and committed revision parity.
    repo.write("src/app.rs", "pub fn handle() -> i32 { 9 }\n")
        .write("loose.rs", "pub fn loose() {}");
    let report = impact(repo.root());
    let summary = &report["changed_obligations"];
    let rows = summary["touched"].as_array().unwrap();
    assert!(rows.iter().any(|r| r["entity"]["id"] == "handle"));
    assert!(!rows.iter().any(|r| r["entity"]["id"] == "work"));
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
    let scoped = diff_impact_json(
        repo.root(),
        &["diff", "--impact", "--path", "src/app.rs", "--json"],
    );
    assert_eq!(
        scoped["changed_obligations"]["uncovered_paths"],
        serde_json::json!([])
    );
    let rev = repo.commit("body and loose file");
    repo.write("src/app.rs", "pub fn unrelated() {}");
    let committed = diff_impact_json(
        repo.root(),
        &["diff", "--impact", "--base", "HEAD~1", &rev, "--json"],
    );
    assert_eq!(committed["changed_obligations"], *summary);
}

const REVIEW_ALPHA_SOURCE: &str = "pub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { 2 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn test_alpha() { assert_eq!(super::alpha(), 1); }\n}\n";

fn review_repo(spec_body: &str, files: &[(&str, &str)], with_cargo: bool) -> TestRepo {
    let mut repo = TestRepo::new();
    if with_cargo {
        repo.write(
            "Cargo.toml",
            "[package]\nname = \"review_demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
    }
    for (path, content) in files {
        repo.write(path, content);
    }
    repo.with_kcl_mod("review_demo", &[]).spec(
        "system.k",
        &format!("import ael\nimport ael.impl\nimport ael.ref\n\n{spec_body}"),
    );
    ael!(&repo, "pin").ok();
    repo.commit("baseline");
    repo
}

fn review_alpha_repo() -> TestRepo {
    review_repo(
        r#"
ael.Component("core") {
    title = "Core"
    statement = "Core module."
    binds = [impl.Bind {code = [impl.Glob("src/**")]}]
}
ael.Requirement("req_alpha") {
    title = "Alpha works"
    statement = "Alpha returns one."
    binds = [impl.Bind {verifiers = [impl.Symbol("test_alpha")]}]
}
ael.Invariant("inv_core") {
    title = "Core invariant"
    statement = "Core stays safe."
    scope = [ref.Component("core")]
    binds = [impl.Bind {verifiers = [impl.Symbol("test_alpha")]}]
}
ael.Operation("alpha") {
    owner = ref.Component("core")
    title = "Alpha"
    statement = "Returns one."
    satisfies = [ref.Requirement("req_alpha")]
    preserves = [ref.Invariant("inv_core")]
    binds = [impl.Bind {code = [impl.Symbol("alpha")], verifiers = [impl.Symbol("test_alpha")]}]
}
"#,
        &[("src/lib.rs", REVIEW_ALPHA_SOURCE)],
        true,
    )
}

fn review_run(repo: &TestRepo, args: &[&str], code: i32) -> String {
    ael!(repo).args(args).exits(code).into_stdout()
}

#[test]
fn check_review_clean_lifecycle_and_json_schema() {
    let mut repo = review_alpha_repo();

    let zero = review_run(&repo, &["check", "--review"], 0);
    assert!(zero.len() <= 400, "review exceeded 400 bytes: {zero:?}");
    assert!(zero.starts_with("AEL clean · 0 changed files"), "{zero}");
    assert!(
        zero.contains("No new findings or protected changes."),
        "{zero}"
    );
    assert!(zero.contains("tests were not executed by AEL"), "{zero}");

    repo.write(
        "src/lib.rs",
        &REVIEW_ALPHA_SOURCE.replace("alpha() -> i32 { 1 }", "alpha() -> i32 { 2 }"),
    );
    let edited = review_run(&repo, &["check", "--review"], 0);
    assert!(edited.len() <= 400, "review exceeded 400 bytes: {edited:?}");
    assert!(edited.starts_with("AEL clean · 1 changed file"), "{edited}");
    assert!(edited.contains("operation.alpha"), "{edited}");
    assert!(
        edited.contains("tests were not executed by AEL"),
        "{edited}"
    );

    let report: Value =
        serde_json::from_str(&review_run(&repo, &["check", "--review", "--json"], 0)).unwrap();
    assert_eq!(report["review"]["changed_files"], 1, "{report:#}");
    assert_eq!(
        report["review"]["changed_paths"],
        json!(["src/lib.rs"]),
        "{report:#}"
    );
    assert_eq!(
        report["review"]["affected_operations"][0]["entity"], "operation.alpha",
        "{report:#}"
    );
    let schema = ael_engine::schema::schema_by_name("CheckReport").expect("CheckReport schema");
    assert!(
        ael_testkit::matches_schema(&schema, &schema, &report),
        "CheckReport JSON does not match schema:\n{report:#}"
    );

    let plain: Value = serde_json::from_str(&review_run(&repo, &["check", "--json"], 0)).unwrap();
    assert!(
        plain.get("review").is_none(),
        "plain JSON contains review: {plain:#}"
    );
    assert!(ael_testkit::matches_schema(&schema, &schema, &plain));

    let spec_path = repo.path(".ael/system.k");
    let with_gap = fs::read_to_string(&spec_path).unwrap().replace(
        "code = [impl.Symbol(\"alpha\")], ",
        "code = [impl.Symbol(\"alpha\")], gaps = [impl.Gap { reason = \"Timeout path untested.\" }], ",
    );
    fs::write(&spec_path, with_gap).unwrap();
    ael!(&repo, "pin").ok();
    repo.commit("add gap");
    repo.write(
        "src/lib.rs",
        &REVIEW_ALPHA_SOURCE.replace("alpha() -> i32 { 1 }", "alpha() -> i32 { 3 }"),
    );
    let gapped = review_run(&repo, &["check", "--review"], 0);
    assert!(
        gapped.len() <= 600,
        "gap review exceeded 600 bytes: {gapped:?}"
    );
    assert!(gapped.starts_with("AEL clean · 1 changed file"), "{gapped}");
    assert!(
        gapped.contains("Gap: `operation.alpha` — Timeout path untested."),
        "{gapped}"
    );
    assert!(
        gapped.contains("tests were not executed by AEL"),
        "{gapped}"
    );
}

#[test]
fn shared_whole_file_verifier_drift_reports_fanout() {
    let repo = review_repo(
        r#"
ael.Component("core") { title = "Core", statement = "Core module.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
ael.Requirement("r1") { title = "R1", statement = "Requirement one.", binds = [impl.Bind {verifiers = [impl.File("tests/suite.rs")]}] }
ael.Requirement("r2") { title = "R2", statement = "Requirement two.", binds = [impl.Bind {verifiers = [impl.File("tests/suite.rs")]}] }
ael.Requirement("r3") { title = "R3", statement = "Requirement three.", binds = [impl.Bind {verifiers = [impl.File("tests/suite.rs")]}] }
ael.Operation("alpha") {
    owner = ref.Component("core")
    title = "Alpha"
    statement = "Returns one."
    binds = [impl.Bind {code = [impl.Symbol("alpha")]}]
}
"#,
        &[
            ("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n"),
            ("tests/suite.rs", "// shared suite\n"),
        ],
        false,
    );
    repo.write("tests/suite.rs", "// changed suite\n");
    let text = review_run(&repo, &["check", "--review"], 1);
    assert!(text.contains("AEL check failed · 3 errors"), "{text}");
    assert!(text.contains("drift/verifier-modified"), "{text}");
    assert!(text.contains("Protected verifier fan-out:"), "{text}");
    assert!(
        text.contains("whole-file verifier shared by 3 claims"),
        "{text}"
    );
    for claim in ["requirement.r1", "requirement.r2", "requirement.r3"] {
        assert!(text.contains(claim), "missing {claim}: {text}");
    }
    assert!(
        text.contains("separate test file") && text.contains("ael-edit"),
        "{text}"
    );

    let report: Value =
        serde_json::from_str(&review_run(&repo, &["check", "--review", "--json"], 1)).unwrap();
    let fanout = report["review"]["verifier_fanout"].as_array().unwrap();
    assert_eq!(fanout.len(), 1, "{report:#}");
    assert_eq!(fanout[0]["file"], "tests/suite.rs");
    assert_eq!(fanout[0]["whole_file"], true);
    assert_eq!(fanout[0]["claim_count"], 3);
    assert_eq!(
        fanout[0]["claims"],
        json!(["requirement.r1", "requirement.r2", "requirement.r3"])
    );
}

#[test]
fn readonly_spec_edit_review_exits_3_and_surfaces_additional_diagnostics() {
    let repo = review_alpha_repo();
    let spec_path = repo.path(".ael/system.k");
    let orig = fs::read_to_string(&spec_path).unwrap();

    fs::write(
        &spec_path,
        orig.replace("title = \"Core\"", "title = \"Core edited\""),
    )
    .unwrap();
    let readonly = review_run(&repo, &["check", "--review"], 3);
    assert!(
        readonly.starts_with("Review required · protected .ael/ specification changed (exit 3)"),
        "{readonly}"
    );
    assert!(
        readonly.contains("spec/readonly") && readonly.contains(".ael/system.k:"),
        "{readonly}"
    );
    assert!(
        readonly.contains("Ask the user to review") && !readonly.contains("--allow-spec-edit"),
        "{readonly}"
    );

    fs::write(
        &spec_path,
        orig.replace(
            r#"code = [impl.Symbol("alpha")]"#,
            r#"code = [impl.Symbol("alpha"), impl.Symbol("beta")]"#,
        ),
    )
    .unwrap();
    let with_extra = review_run(&repo, &["check", "--strict", "--review"], 3);
    assert!(with_extra.contains("spec/readonly"), "{with_extra}");
    assert!(
        with_extra.contains("pin/needs-update") && with_extra.contains("Additional diagnostics"),
        "exit-3 review must not hide pin/needs-update: {with_extra}"
    );
}

#[test]
fn vet_defaults_to_actionable_bindings_and_omits_clean_sections() {
    let repo = portable_repo();
    let clean = ael!(&repo, "vet").ok().into_stdout();
    assert!(clean.contains("No findings"));
    repo.write("src/lib.rs", "fn tick() {}\n")
        .write("tests/check.rs", "#[test] fn runs() {}\n")
        .write("proof.txt", "ok")
        .spec(
            "system.k",
            &with_tick_verifiers(r#"impl.File("tests/check.rs"), impl.File("proof.txt")"#),
        );
    use ael_engine::{BindingAdvisory, VetReport};
    let report: VetReport = ael!(&repo, "vet", "--json").ok().json();
    assert!(matches!(report.binding_advisories.as_slice(), [
        BindingAdvisory::NonPublicCode { file, symbol, .. },
        BindingAdvisory::WholeFileTests { file: test, .. }
    ] if file == "src/lib.rs" && symbol == "tick" && test == "tests/check.rs"));
    let findings = ael!(&repo, "vet").ok().into_stdout();
    assert!(
        findings.contains("tick") && findings.contains("rename"),
        "{findings}"
    );
    assert!(
        findings.contains("tests/check.rs") && findings.contains("by name"),
        "{findings}"
    );
    assert!(findings.contains("vet/missing-file-purpose") && !findings.contains("cohesion"));
    let full = ael!(&repo, "vet", "--full").ok().into_stdout();
    assert!(
        full.contains("proof.txt") && full.contains("cohesion"),
        "{full}"
    );
}

#[test]
fn vet_distinguishes_declared_gaps_from_missing_and_broken_evidence_in_a_cycle() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("cyclic", &[])
        .write_fixture(
            r#"
                //- src/a/a.ts
                import { b } from '../b/b'; export function a() { b(); }

                //- src/b/b.ts
                import { a } from '../a/a'; export function b() { a(); }

                //- .ael/system.k
                ael.Component("a") { title = "A", statement = "A.", uses = [ref.Component("b")], binds = [impl.Bind {code = [impl.Glob("src/a/**")]}] }
                ael.Component("b") { title = "B", statement = "B.", uses = [ref.Component("a")], binds = [impl.Bind {code = [impl.Glob("src/b/**")]}] }
                ael.Operation("tick") {
                    owner = ref.Component("a")
                    title = "Tick"
                    statement = "Tick."
                    binds = [impl.Bind {gaps = [impl.Gap { reason = "Crash recovery" }]}]
                }
                ael.State("dead_state") {
                    owner = ref.Component("a")
                    title = "Dead", statement = "Dead.", phases = [ael.Phase("ready"), ael.Phase("done")]
                    guarantees = { durability = "None. Lost when the process exits.", isolation = "Readers see only complete updates." }
                }
                ael.Invariant("no_evidence") { title = "I", statement = "I.", scope = [ref.Component("a")] }
                ael.Invariant("broken_verifier") {
                    title = "B"
                    statement = "B."
                    scope = [ref.Component("b")]
                    binds = [impl.Bind {verifiers = [impl.Symbol("missing")]}]
                }
            "#,
        );
    let report: ael_engine::VetReport = ael!(&repo, "vet", "--json").ok().json();
    let [cycle] = report.cycles.as_slice() else {
        panic!("{:?}", report.cycles)
    };
    assert_eq!(cycle.components, ["a", "b"]);
    assert_eq!(cycle.crossing_edges, 2);
    let [gap] = report.gaps.items.as_slice() else {
        panic!("{:?}", report.gaps)
    };
    assert_eq!(gap.entity, "operation.tick");
    assert_eq!(gap.reason, "Crash recovery");
    use ael_engine::Question::*;
    let expected = [
        NoTransitions {
            entity: "state.dead_state".parse().unwrap(),
        },
        UnconnectedState {
            entity: "state.dead_state".parse().unwrap(),
        },
        InvariantWithoutEvidence {
            entity: "invariant.no_evidence".parse().unwrap(),
        },
        UnresolvedVerifier {
            entity: "invariant.broken_verifier".parse().unwrap(),
        },
    ];
    assert_eq!(report.questions.total, expected.len());
    for question in expected {
        assert!(report.questions.items.contains(&question), "{question:?}");
    }

    let findings = ael!(&repo, "vet").ok().into_stdout();
    for subject in [
        "dead_state",
        "no_evidence",
        "broken_verifier",
        "Crash recovery",
    ] {
        assert!(findings.contains(subject), "{findings}");
    }
}
