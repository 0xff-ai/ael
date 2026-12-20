mod support;
use ael_testkit::TestRepo;
use serde_json::Value;
use std::process::Command;
fn command(repo: &TestRepo) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    cmd.current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    cmd
}

fn text(cmd: &mut Command, code: i32) -> String {
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn run(repo: &TestRepo, args: &[&str]) -> String {
    text(command(repo).args(args), 0)
}

fn check(repo: &TestRepo) -> Value {
    let output = command(repo).args(["check", "--json"]).output().unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

const PORTABLE_SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref
ael.Component("fixture") { title = "Fixture", statement = "Runs ticks." }
ael.Operation(ref.component("fixture"), "tick") { title = "Tick", statement = "Run a tick." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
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

fn assert_contains(text: &str, needles: &[&str]) {
    for needle in needles {
        assert!(text.contains(needle), "{needle}: {text}");
    }
}

fn doctor_checks(repo: &TestRepo, code: i32) -> Value {
    let mut cmd = command(repo);
    cmd.env("GIT_CONFIG_GLOBAL", repo.path("global"));
    let report: Value = serde_json::from_str(&text(cmd.args(["doctor", "--json"]), code)).unwrap();
    let checks = report["checks"].as_array().unwrap();
    let check = |id: &str| checks.iter().find(|c| c["id"] == id);
    let fix = |id| check(id).unwrap()["fix"].as_str().unwrap();
    assert_eq!(fix("skill"), "ael skill install --all");
    assert_eq!(
        fix("git_pre_commit"),
        "git config --local core.hooksPath .githooks"
    );
    if code == 0 {
        assert!(fix("spec_changes").starts_with("git add .ael"));
    } else {
        assert!(check("spec_changes").is_none());
        assert!(check("pin").unwrap().get("fix").is_none());
    }
    check("corpus").unwrap().clone()
}

#[test]
fn incremental_header_counts_suppressed_errors() {
    let mut repo = portable_repo();
    repo.write("loose/old.rs", "pub fn old() {}");
    repo.commit("unowned source");
    let text = run(&repo, &["check", "--incremental", "--base", "HEAD"]);
    assert!(text.contains("base: HEAD ("));
    assert!(text.contains("0 new errors (1 pre-existing suppressed)"));
}

#[test]
fn typescript_verifier_requires_registration_in_test_files() {
    let mut repo = portable_repo();
    let file = "tests/test-utils.ts";
    repo.write(
        file,
        "export function replacer() {}\nit('works', () => {});",
    );
    for (name, resolved) in [("replacer", 0), ("works", 1)] {
        let proof = format!(r#"verifiers = [impl.symbol("{name}", "{file}")]"#);
        let spec = PORTABLE_SYSTEM_K.replace(
            "    code = [impl.file(\"src/lib.rs\")]",
            &format!("    {proof}\n    code = [impl.file(\"src/lib.rs\")]"),
        );
        repo.spec("system.k", &spec);
        repo.commit(name);
        let report = check(&repo);
        assert_eq!(report["total_verifiers"], 1);
        assert_eq!(report["resolved_verifiers"], resolved);
    }
}

#[test]
fn go_module_version_is_not_a_package_name() {
    for (module, expected) in [("chi/v5", "chi"), ("api/vault", "vault")] {
        let repo = TestRepo::new();
        repo.write("go.mod", &format!("module github.com/acme/{module}\n"));
        run(&repo, &["init"]);
        let manifest = std::fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
        let name = format!(r#"name = "{expected}""#);
        assert!(manifest.lines().any(|line| line == name));
    }
}

#[test]
fn readonly_review_distinguishes_committed_changes() {
    let mut repo = portable_repo();
    repo.spec("extra.k", "# review\n");
    for (base, state) in [("HEAD", "uncommitted edit"), ("HEAD~1", "committed change")] {
        if base == "HEAD~1" {
            repo.commit("extra");
        }
        let output = text(command(&repo).args(["check", "--base", base]), 3);
        assert!(output.contains(state), "{output}");
        support::assert_human_review(&output);
    }
    for args in [&["check", "--help"][..], &["hook", "install", "--help"]] {
        support::assert_no_acceptance_hints(&run(&repo, args));
    }
}

#[test]
fn code_remedies_leave_binding_changes_for_review() {
    use ael_model::Rule;
    for (rule, remedy) in [
        (Rule::BindUnboundFile, "globs"),
        (Rule::BindBrokenAnchor, "code ="),
        (Rule::BindMissingVerifier, "verifiers"),
        (Rule::ArchInvariantCoverage, "preserves"),
    ] {
        let (fix, review) = rule.guidance();
        assert!(!fix.contains(remedy) && review.contains(remedy));
        assert_contains(review, &["first spec", "protected spec"]);
    }
    let (fix, review) = Rule::DriftSignatureChanged.guidance();
    assert!(!fix.contains("ael pin") && review.contains("ael pin"));
    for rule in [Rule::DriftLabelModified, Rule::DriftVerifierModified] {
        let (_, review) = rule.guidance();
        assert!(review.contains("ask the user") && !review.contains("ael pin"));
    }
    assert!(!Rule::PinNeedsUpdate.guidance().1.contains("maintainer"));
}

#[test]
fn routed_import_repairs_match_for_one_or_many_callers() {
    let repo = TestRepo::new();
    let spec = ael_testkit::kcl(
        r#"ael.Component("legacy") { title = "Legacy", statement = "Legacy services." }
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
    affects = [ref.constraint("standalone")]
}
impl.Bind(ref.component("caller")) { code = [impl.glob("caller/**")] }
impl.Bind(ref.component("legacy")) { code = [impl.glob("legacy/**")] }
"#,
    );
    repo.with_kcl_mod("fixture", &[])
        .spec("system.k", &spec)
        .write("caller/server.h", "#include \"../legacy/ae.h\"\n")
        .write("legacy/ae.h", "void ae(void);");
    for file in ["caller/a.c", "caller/b.c"] {
        repo.write(file, "#include \"server.h\"\n");
        let text = text(command(&repo).arg("check"), 1);
        assert_eq!(text.matches("why: decision.isolation").count(), 1);
        let remedy = "Narrow the imports or re-exports in `caller/server.h`";
        assert_eq!(text.matches(remedy).count(), 1);
    }
}

#[test]
fn readonly_summary_locates_changes_and_names_pin_entries() {
    let repo = portable_repo();
    let edited = PORTABLE_SYSTEM_K.replace("Runs ticks.", "Schedules ticks.");
    repo.spec("system.k", &edited);
    repo.spec("ael.pins", r#"{"entities":{"component.fixture":{"verifier_files":{"proof.txt":{"content_hash":"new"}}}}}"#);
    let output = text(command(&repo).args(["check", "--json"]), 3);
    let report: Value = serde_json::from_str(&output).unwrap();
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
    assert!(message(".ael/ael.pins", 1).contains("verifier file `proof.txt`"));
}

#[test]
fn doctor_guides_each_stage_before_commit() {
    let repo = TestRepo::new();
    let inspect = |code| doctor_checks(&repo, code);
    repo.write("global", "[core]\n hooksPath = /tmp/shared-hooks\n");
    assert_eq!(inspect(1)["fix"], "ael setup");
    repo.with_kcl_mod("fixture", &[]);
    let empty = inspect(1);
    assert_eq!(empty["fix"], "ael doc authoring");
    assert!(empty["detail"].as_str().unwrap().contains(".ael/system.k"));
    repo.spec("system.k", "x = {");
    assert_eq!(inspect(1)["fix"], "ael check");
    repo.spec("system.k", "x = 1");
    let empty = inspect(1);
    assert_eq!(empty["fix"], "ael doc authoring");
    assert!(empty["detail"].as_str().unwrap().contains("0 entities"));
    repo.spec("system.k", PORTABLE_SYSTEM_K);
    assert_eq!(inspect(0)["status"], "ok");
}

#[test]
fn listed_skills_open_by_either_name() {
    let repo = TestRepo::new();
    let list = run(&repo, &["skill", "list"]);
    assert_eq!(list.lines().count(), 4);
    for line in list.lines() {
        let name = line.split_whitespace().next().unwrap();
        let show = |name| run(&repo, &["skill", "show", name]);
        assert_eq!(show(name), show(name.strip_prefix("ael-").unwrap()));
    }
}

#[test]
fn setup_explains_empty_ignores() {
    let repo = TestRepo::new();
    run(&repo, &["setup", "--non-interactive"]);
    let manifest = std::fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    let section = manifest.split_once("[ael]").unwrap().1;
    assert!(section.lines().any(|line| line.starts_with('#')));
    assert!(section.lines().any(|line| line == "ignore = []"));
}

#[test]
fn inspect_follows_reverse_edges_without_expanding_neighbors() {
    let repo = portable_repo();
    let compact = run(&repo, &["inspect", "component.fixture"]);
    assert!(compact.contains("operation.fixture::tick") && compact.contains("- hosts: "));
    assert!(compact.contains("Fixture") && !compact.contains("Run a tick."));
    assert!(compact.contains("ael inspect component.fixture --full"));
    let full = run(&repo, &["inspect", "component.fixture", "--full"]);
    assert!(full.contains("Run a tick."));
    let scoped = run(&repo, &["inspect", "component.fixture", "--scope", "full"]);
    assert_eq!(full, scoped);
}

#[test]
fn contracts_warn_only_for_unowned_production_files() {
    let repo = portable_repo();
    let manifest = std::fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
    let ignore = r#"ignore = ["generated/**"]"#;
    repo.spec("kcl.mod", &format!("{manifest}\n[ael]\n{ignore}\n"));
    for (path, expected) in [
        ("new.rs", "unowned_will_fail"),
        ("src/new.rs", "owned"),
        ("tests/new.rs", "test"),
        ("generated/new.rs", "ignored"),
        ("notes.md", "non_source"),
    ] {
        let raw = run(&repo, &["contract", path, "--json"]);
        let report: Value = serde_json::from_str(&raw).unwrap();
        let contract = &report["items"][0]["contract"];
        assert_eq!(contract["ownership"], expected);
        let markdown = run(&repo, &["contract", path]);
        if matches!(expected, "ignored" | "test") {
            assert!(!markdown.contains("unowned"));
        }
        let warns = markdown.contains("bind/unbound-file");
        assert_eq!(warns, expected == "unowned_will_fail", "{path}");
    }
}

#[test]
fn check_distinguishes_a_spec_only_workspace_from_deleted_sources() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .spec("system.k", PORTABLE_SYSTEM_K);
    assert_eq!(check(&repo)["phases"]["code_boundaries"], "inapplicable");
    repo.write("src/lib.rs", "pub fn tick() {}");
    assert_eq!(check(&repo)["phases"]["code_boundaries"], "ran");
    repo.commit("source");
    repo.remove("src/lib.rs");
    assert_eq!(check(&repo)["phases"]["code_boundaries"], "ran");
}

#[test]
fn inspect_retains_whole_file_purposes_and_shared_test_claims() {
    let repo = portable_repo();
    let spec = PORTABLE_SYSTEM_K.replace(
        "impl.file(\"src/lib.rs\")",
        "impl.file(\"src/lib.rs\", purpose = \"Whole-file tick entrypoint.\")",
    );
    let proof = r#"ael.Invariant("once") {
    category = "safety", title = "Once", statement = "Never duplicate ticks."
    scope = [ref.component("fixture")]
}
impl.Bind(ref.component("fixture").operation("tick")) {
    verifiers = [impl.file("tests/tick.rs", purpose = "Exercises tick.")]
}
impl.Bind(ref.invariant("once")) {
    verifiers = [impl.file("tests/tick.rs", purpose = "Checks timing.")]
}"#;
    repo.write("tests/tick.rs", "#[test] fn tick_test() {}")
        .spec("system.k", &format!("{spec}\n{proof}"));
    let inspect = run(&repo, &["inspect", "operation.fixture::tick"]);
    assert!(inspect.contains("Whole-file tick entrypoint.") && inspect.contains("Exercises tick."));
    let contract = run(&repo, &["contract", "src/lib.rs"]);
    assert_eq!(contract.matches("tests/tick.rs").count(), 1);
    let test = contract
        .lines()
        .find(|line| line.contains("tests/tick.rs"))
        .unwrap();
    assert_contains(test, &["operation.fixture::tick", "invariant.once"]);
    assert_contains(test, &["Exercises tick.", "Checks timing."]);
}
