mod support;

use ael_testkit::TestRepo;
use std::path::Path;
use std::process::{Command, Output};

fn run_ael(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(root)
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args(args)
        .output()
        .unwrap()
}

const PORTABLE_SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref
ael.Component("fixture") { title = "Fixture", statement = "Runs ticks." }
ael.Operation(ref.component("fixture"), "tick") { title = "Tick", statement = "Run a tick." }
impl.Bind(ref.component("fixture")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("fixture").operation("tick")) {
    code = [impl.file("src/lib.rs")]
}
"#;

fn portable_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn tick() {}")
        .with_kcl_mod("fixture", &[])
        .spec("system.k", PORTABLE_SYSTEM_K);
    repo.commit("fixture");
    repo
}

fn ael_stdout(root: &Path, args: &[&str]) -> String {
    let output = run_ael(root, args);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn incremental_header_counts_suppressed_errors() {
    let mut repo = portable_repo();
    repo.write("loose/old.rs", "pub fn old() {}");
    repo.commit("unowned source");
    let text = ael_stdout(repo.root(), &["check", "--incremental", "--base", "HEAD"]);
    assert!(text.contains("base: HEAD ("), "{text}");
    assert!(
        text.contains("0 new errors (1 pre-existing suppressed)"),
        "{text}"
    );
}

#[test]
fn typescript_verifier_requires_registration_in_test_files() {
    let mut repo = portable_repo();
    repo.write(
        "tests/test-utils.ts",
        "export function replacer() {}\nit('works', () => {});",
    );
    for (name, resolved) in [("replacer", 0), ("works", 1)] {
        let spec = PORTABLE_SYSTEM_K.replace(
            "code = [",
            &format!(
                "verified_by = [impl.symbol(\"{name}\", \"tests/test-utils.ts\")]\n    code = ["
            ),
        );
        repo.spec("system.k", &spec);
        repo.commit(name);
        let result = run_ael(repo.root(), &["check", "--json"]);
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["total_verifiers"], 1);
        assert_eq!(report["resolved_verifiers"], resolved);
    }
}

#[test]
fn go_module_version_is_not_a_package_name() {
    for (module, expected) in [("chi/v5", "chi"), ("api/vault", "vault")] {
        let repo = TestRepo::new();
        repo.write("go.mod", &format!("module github.com/acme/{module}\n"));
        ael_stdout(repo.root(), &["init"]);
        let manifest = std::fs::read_to_string(repo.root().join(".ael/kcl.mod")).unwrap();
        assert!(
            manifest
                .lines()
                .any(|line| line == format!("name = \"{expected}\"")),
            "{manifest}"
        );
    }
}

#[test]
fn readonly_review_distinguishes_committed_changes() {
    let mut repo = portable_repo();
    repo.spec("extra.k", "# review\n");
    let check = |repo: &TestRepo, base: &str, state: &str| {
        let output = run_ael(repo.root(), &["check", "--base", base]);
        assert_eq!(output.status.code(), Some(3));
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(state), "{text}");
        support::assert_human_review(&text);
    };
    check(&repo, "HEAD", "uncommitted edit");
    repo.commit("extra");
    check(&repo, "HEAD~1", "committed change");
    for args in [&["check", "--help"][..], &["hook", "install", "--help"]] {
        support::assert_no_acceptance_hints(&ael_stdout(repo.root(), args));
    }
}

#[test]
fn code_remedies_leave_binding_changes_for_review() {
    use ael_model::Rule;
    for (rule, remedy) in [
        (Rule::BindUnownedFile, "owns"),
        (Rule::BindBrokenAnchor, "code ="),
        (Rule::BindMissingVerifier, "verified_by"),
        (Rule::ArchInvariantCoverage, "preserves"),
    ] {
        let (fix, review) = rule.guidance();
        assert!(!fix.contains(remedy) && review.contains(remedy), "{rule}");
        assert!(
            review.contains("first spec") && review.contains("protected spec"),
            "{rule}"
        );
    }
    let (fix, review) = Rule::DriftSignatureChanged.guidance();
    assert!(!fix.contains("ael lock") && review.contains("ael lock"));
    for rule in [Rule::DriftLabelModified, Rule::DriftVerifierModified] {
        let (_, review) = rule.guidance();
        assert!(
            review.contains("ask the user") && !review.contains("ael lock"),
            "{rule}"
        );
    }
    assert!(!Rule::LockNeedsUpdate.guidance().1.contains("maintainer"));
}

#[test]
fn routed_import_repairs_match_for_one_or_many_callers() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref
ael.Component("legacy") { title = "Legacy", statement = "Legacy services." }
ael.Component("caller") {
    title = "Caller", statement = "Independent caller."
    forbids = [ael.Forbid(ref.component("legacy")) {
        per = [ref.constraint("standalone")]
        reason = "Keep the caller independent."
    }]
}
ael.Constraint("standalone") {
    category = "platform", title = "Standalone", statement = "Use standalone services."
    scope = [ref.component("caller")]
}
ael.Decision("isolation") {
    title = "Isolation", statement = "Keep services separate."
    rationale = "Avoid coupling."
    governs = [ref.constraint("standalone")]
}
impl.Bind(ref.component("caller")) { owns = [impl.glob("caller/**")] }
impl.Bind(ref.component("legacy")) { owns = [impl.glob("legacy/**")] }
"#,
        )
        .write("caller/server.h", "#include \"../legacy/ae.h\"\n")
        .write("legacy/ae.h", "void ae(void);");
    for file in ["caller/a.c", "caller/b.c"] {
        repo.write(file, "#include \"server.h\"\n");
        let output = run_ael(repo.root(), &["check"]);
        assert_eq!(output.status.code(), Some(1));
        let text = String::from_utf8(output.stdout).unwrap();
        assert_eq!(text.matches("why: decision.isolation").count(), 1, "{text}");
        assert_eq!(
            text.matches("Narrow the imports or re-exports in `caller/server.h`")
                .count(),
            1,
            "{text}"
        );
    }
}

#[test]
fn readonly_summary_locates_changes_and_names_lock_entries() {
    let repo = portable_repo();
    repo.spec(
        "system.k",
        &PORTABLE_SYSTEM_K.replace("Runs ticks.", "Schedules ticks."),
    );
    repo.spec("ael.lock", r#"{"entities":{"component.fixture":{"verifier_files":{"proof.txt":{"content_hash":"new"}}}}}"#);
    let output = run_ael(repo.root(), &["check", "--json"]);
    assert_eq!(output.status.code(), Some(3));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let message = |path: &str, line: u64| {
        let diag = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["rule"] == "spec/readonly" && d["loc"]["file"] == path)
            .unwrap();
        assert_eq!(diag["loc"]["line"], line);
        diag["message"].as_str().unwrap()
    };
    let spec = message(".ael/system.k", 4);
    assert!(spec.contains("Runs ticks.") && spec.contains("Schedules ticks."));
    assert!(message(".ael/ael.lock", 1).contains("verifier file `proof.txt`"));
}

#[test]
fn doctor_guides_each_stage_before_commit() {
    let repo = TestRepo::new();
    let config = repo.path("global");
    repo.write("global", "[core]\n hooksPath = /tmp/shared-hooks\n");
    let inspect = |code| {
        let output = Command::new(env!("CARGO_BIN_EXE_ael"))
            .current_dir(repo.root())
            .env("AEL_NO_DAEMON", "1")
            .env("GIT_CONFIG_GLOBAL", &config)
            .args(["doctor", "--json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let checks = report["checks"].as_array().unwrap();
        let check = |id: &str| checks.iter().find(|c| c["id"] == id);
        assert_eq!(check("skill").unwrap()["fix"], "ael skill install --all");
        assert_eq!(
            check("git_pre_commit").unwrap()["fix"],
            "git config --local core.hooksPath .githooks"
        );
        if code == 0 {
            assert!(
                check("spec_changes").unwrap()["fix"]
                    .as_str()
                    .unwrap()
                    .starts_with("git add .ael")
            );
        } else {
            assert!(check("spec_changes").is_none());
            assert!(check("lock").unwrap().get("fix").is_none());
        }
        check("corpus").unwrap().clone()
    };
    assert_eq!(inspect(1)["fix"], "ael setup");
    repo.with_kcl_mod("fixture", &[]);
    let empty = inspect(1);
    assert_eq!(empty["fix"], "ael doc authoring");
    assert!(empty["detail"].as_str().unwrap().contains(".ael/system.k"));
    repo.spec("system.k", "x = {");
    assert_eq!(inspect(1)["fix"], "ael check");
    repo.spec("system.k", "x = 1");
    let no_entities = inspect(1);
    assert_eq!(no_entities["fix"], "ael doc authoring");
    assert!(
        no_entities["detail"]
            .as_str()
            .unwrap()
            .contains("0 entities")
    );
    repo.spec("system.k", PORTABLE_SYSTEM_K);
    assert_eq!(inspect(0)["status"], "ok");
}

#[test]
fn listed_skills_open_by_either_name() {
    let repo = TestRepo::new();
    let list = ael_stdout(repo.root(), &["skill", "list"]);
    assert_eq!(list.lines().count(), 4);
    for line in list.lines() {
        let name = line.split_whitespace().next().unwrap();
        let short = name.strip_prefix("ael-").unwrap();
        assert_eq!(
            ael_stdout(repo.root(), &["skill", "show", name]),
            ael_stdout(repo.root(), &["skill", "show", short])
        );
    }
}

#[test]
fn setup_explains_empty_ignores() {
    let repo = TestRepo::new();
    ael_stdout(repo.root(), &["setup", "--non-interactive"]);
    let manifest = std::fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    let section = manifest.split_once("[ael]").unwrap().1;
    assert!(section.lines().any(|line| line.starts_with('#')));
    assert!(section.lines().any(|line| line == "ignore = []"));
}

#[test]
fn inspect_follows_reverse_edges_without_expanding_neighbors() {
    let repo = portable_repo();
    let compact = ael_stdout(repo.root(), &["inspect", "component.fixture"]);
    assert!(
        compact.contains("operation.fixture::tick") && compact.contains("component_of"),
        "{compact}"
    );
    assert!(compact.contains("Fixture"), "{compact}");
    assert!(!compact.contains("Run a tick."));
    assert!(compact.contains("ael inspect component.fixture --full"));
    let full = ael_stdout(repo.root(), &["inspect", "component.fixture", "--full"]);
    assert!(full.contains("Run a tick."));
    assert_eq!(
        full,
        ael_stdout(
            repo.root(),
            &["inspect", "component.fixture", "--scope", "full"]
        )
    );
}

#[test]
fn contracts_warn_only_for_unowned_production_files() {
    let repo = portable_repo();
    let manifest = std::fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    repo.spec(
        "kcl.mod",
        &format!("{manifest}\n[ael]\nignore = [\"generated/**\"]\n"),
    );
    for (path, expected) in [
        ("new.rs", "unowned_will_fail"),
        ("src/new.rs", "owned"),
        ("tests/new.rs", "test"),
        ("generated/new.rs", "ignored"),
        ("notes.md", "non_source"),
    ] {
        let wire: serde_json::Value =
            serde_json::from_str(&ael_stdout(repo.root(), &["contract", path, "--json"])).unwrap();
        let contract = &wire["items"][0]["contract"];
        assert_eq!(contract["ownership"], expected, "{path}");
        let markdown = ael_stdout(repo.root(), &["contract", path]);
        if matches!(expected, "ignored" | "test") {
            assert!(!markdown.contains("unowned"), "{markdown}");
        }
        assert_eq!(
            markdown.contains("bind/unowned-file"),
            expected == "unowned_will_fail",
            "{markdown}"
        );
    }
}

#[test]
fn check_distinguishes_a_spec_only_workspace_from_deleted_sources() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .spec("system.k", PORTABLE_SYSTEM_K);
    let phases = || {
        let out = run_ael(repo.root(), &["check", "--json"]);
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()["phases"].clone()
    };
    assert_eq!(phases()["code_boundaries"], "inapplicable");
    repo.write("src/lib.rs", "pub fn tick() {}");
    assert_eq!(phases()["code_boundaries"], "ran");
    repo.commit("source");
    repo.remove("src/lib.rs");
    let out = run_ael(repo.root(), &["check", "--json"]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["phases"]["code_boundaries"], "ran");
}

#[test]
fn inspect_retains_whole_file_purposes_and_shared_test_claims() {
    let repo = portable_repo();
    let spec = PORTABLE_SYSTEM_K.replace(
        "impl.file(\"src/lib.rs\")",
        "impl.file(\"src/lib.rs\", purpose = \"Whole-file tick entrypoint.\")",
    );
    repo.write("tests/tick.rs", "#[test] fn tick_test() {}")
        .spec(
            "system.k",
            &format!(
                r#"{spec}
ael.Invariant("once") {{
    category = "safety", title = "Once", statement = "Never duplicate ticks."
    scope = [ref.component("fixture")]
}}
impl.Bind(ref.component("fixture").operation("tick")) {{
    verified_by = [impl.file("tests/tick.rs", purpose = "Exercises tick.")]
}}
impl.Bind(ref.invariant("once")) {{
    verified_by = [impl.file("tests/tick.rs", purpose = "Checks timing.")]
}}
"#
            ),
        );
    let inspect = ael_stdout(repo.root(), &["inspect", "operation.fixture::tick"]);
    assert!(inspect.contains("Whole-file tick entrypoint."), "{inspect}");
    assert!(inspect.contains("Exercises tick."), "{inspect}");
    let contract = ael_stdout(repo.root(), &["contract", "src/lib.rs"]);
    assert_eq!(contract.matches("tests/tick.rs").count(), 1);
    let test = contract
        .lines()
        .find(|line| line.contains("tests/tick.rs"))
        .unwrap();
    for detail in [
        "operation.fixture::tick",
        "invariant.once",
        "Exercises tick.",
        "Checks timing.",
    ] {
        assert!(test.contains(detail), "{test}");
    }
}
