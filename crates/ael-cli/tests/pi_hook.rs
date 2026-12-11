//! `ael hook pi`: the agent hooks the pi extension runs, and the managed extension that
//! `ael hook install pi` writes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ael_model::Rule;
use ael_testkit::TestRepo;
use rstest::rstest;
use serde::Deserialize;
use tempfile::TempDir;

const AEL: &str = env!("CARGO_BIN_EXE_ael");
const EXTENSION: &str = include_str!("../../../npm/ael/pi/ael.ts");
const INSTALLED: &str = ".pi/extensions/ael.ts";
const PI_SKILL: &str = ".pi/skills/ael/SKILL.md";
const AGENT_SKILL: &str = ".agents/skills/ael/SKILL.md";
const CLAUDE_SKILL: &str = ".claude/skills/ael/SKILL.md";
const INSTALL_LINE: &str = "const INSTALLED: Install = { bin: \"ael\", base: null };";
const CALLER: &str = "src/caller/index.ts";
const CLEAN: &str = "export const caller = true;\n";
const FORBIDDEN: &str =
    "import { legacy } from '../legacy/index';\nexport const caller = legacy;\n";
/// `ael hook` exits with the internal error code when it refuses a change.
const REFUSED: Option<i32> = Some(70);

/// One line of `ael hook pi` output.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PiResponse {
    decision: Decision,
    message: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Block,
    Context,
    Notice,
}

/// `ael hook status --json`.
#[derive(Debug, Deserialize)]
struct Statuses {
    claude_code: IntegrationStatus,
    skill: IntegrationStatus,
    git_pre_commit: IntegrationStatus,
    pi: IntegrationStatus,
    pi_skill: IntegrationStatus,
}

#[derive(Debug, Deserialize)]
struct IntegrationStatus {
    path: Option<PathBuf>,
    state: State,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum State {
    Installed,
    Partial,
    Missing,
    Stale,
}

/// `ael hook install|uninstall --json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ManageReport {
    operation: Operation,
    dry_run: bool,
    changes: Vec<Change>,
    #[serde(default)]
    skipped: Vec<String>,
}

impl ManageReport {
    /// The action on `path`, or `None` when the report does not name it.
    fn action(&self, path: &Path) -> Option<&Action> {
        self.changes
            .iter()
            .find(|change| change.path == path)
            .map(|change| &change.action)
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Install,
    Uninstall,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Change {
    path: PathBuf,
    action: Action,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Action {
    Created,
    Updated,
    Removed,
    Unchanged,
}

/// `ael doctor --json`.
#[derive(Debug, Deserialize)]
struct DoctorReport {
    checks: Vec<DoctorCheck>,
}

#[derive(Debug, Deserialize)]
struct DoctorCheck {
    id: String,
    status: DoctorStatus,
    detail: String,
    fix: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum DoctorStatus {
    Ok,
    Warn,
    Fail,
}

fn boundary_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write(CALLER, CLEAN)
        .write("src/legacy/index.ts", "export const legacy = true;\n")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Independent caller."
    forbids = [ael.Forbid(ref.component("legacy")) {
        per = [ref.constraint("standalone")]
        reason = "Keep the caller independent."
    }]
}
ael.Component("legacy") { title = "Fixture", statement = "Legacy services." }
ael.Constraint("standalone") {
    category = "platform"
    title = "Fixture", statement = "Use standalone services."
    scope = [ref.component("caller")]
}
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("legacy")) { owns = [impl.glob("src/legacy/**")] }
"#,
        );
    repo.commit("fixture");
    repo
}

/// `ael` in `root` with a private HOME and state folder, and no inherited AEL or pi settings.
struct Ael {
    root: PathBuf,
    home: TempDir,
}

impl Ael {
    fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            home: TempDir::new().unwrap(),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(AEL);
        command
            .current_dir(&self.root)
            .env("AEL_NO_DAEMON", "1")
            .env("HOME", self.home.path())
            .env("XDG_STATE_HOME", self.home.path().join("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("AEL_BASE")
            .env_remove("AEL_ARCHITECT")
            .env_remove("PI_CODING_AGENT_DIR")
            .args(args);
        command
    }

    fn output(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("spawn ael")
    }

    fn stdout(&self, args: &[&str]) -> Vec<u8> {
        succeeded(self.output(args), args)
    }

    /// The hook response, or `None` when the hook printed nothing.
    fn hook(&self, event: &str, flags: &[&str]) -> Option<PiResponse> {
        let mut args = vec!["hook", "pi", event, "--session-id", "pi-session"];
        args.extend_from_slice(flags);
        let out = self.stdout(&args);
        if out.is_empty() {
            return None;
        }
        assert_eq!(
            out.iter().filter(|byte| **byte == b'\n').count(),
            1,
            "one JSON line"
        );
        Some(serde_json::from_slice(&out).unwrap())
    }

    /// `ael hook <args> --json`, which must succeed.
    fn manage(&self, args: &[&str]) -> ManageReport {
        let args = [&["hook"], args, &["--json"]].concat();
        serde_json::from_slice(&self.stdout(&args)).unwrap()
    }

    fn status(&self, flags: &[&str]) -> Statuses {
        let args = [&["hook", "status", "--json"], flags].concat();
        serde_json::from_slice(&self.stdout(&args)).unwrap()
    }

    fn doctor_pi(&self) -> Option<DoctorCheck> {
        pi_row(&self.output(&["doctor", "--json"]))
    }

    fn doctor_pi_skill(&self) -> Option<DoctorCheck> {
        let out = self.output(&["doctor", "--json"]);
        let report: DoctorReport =
            serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"));
        report
            .checks
            .into_iter()
            .find(|check| check.id == "pi_skill")
    }
}

fn succeeded(out: Output, args: &[&str]) -> Vec<u8> {
    assert!(out.status.success(), "{args:?}: {out:?}");
    out.stdout
}

/// The pi row of an `ael doctor --json` output.
fn pi_row(out: &Output) -> Option<DoctorCheck> {
    let report: DoctorReport =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"));
    report.checks.into_iter().find(|check| check.id == "pi")
}

/// `body` with the digest line an `ael` release writes under it. The digest has no key.
fn managed(body: &str) -> String {
    let hex = blake3::Hasher::new()
        .update(b"pi-extension")
        .update(body.as_bytes())
        .finalize()
        .to_hex();
    format!("{body}\n// ael-managed-extension: {}\n", &hex[..16])
}

fn change(path: PathBuf, action: Action) -> Change {
    Change { path, action }
}

#[test]
fn pi_hooks_block_a_forbidden_import_until_it_is_resolved() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let forbidden = Rule::ArchForbiddenDep.as_str();

    let start = ael.hook("session-start", &[]).unwrap();
    assert_eq!(start.decision, Decision::Context);
    assert!(start.message.contains("caller"), "the map names the spec");
    assert!(ael.hook("post-tool-use", &[]).is_none());

    repo.write(CALLER, FORBIDDEN);
    let blocked = ael.hook("post-tool-use", &[]).unwrap();
    assert_eq!(blocked.decision, Decision::Block);
    assert!(blocked.message.contains(forbidden), "{blocked:?}");
    assert!(
        ael.hook("post-tool-use", &[]).is_none(),
        "a known error is not new"
    );

    let stop = ael.hook("stop", &[]).unwrap();
    assert_eq!(stop.decision, Decision::Block);
    let again = ael.hook("stop", &["--stop-hook-active"]).unwrap();
    assert_eq!(again.decision, Decision::Notice, "a stop blocks only once");

    repo.write(CALLER, CLEAN);
    let resolved = ael.hook("post-tool-use", &[]).unwrap();
    assert_eq!(resolved.decision, Decision::Context);
    assert!(resolved.message.contains(forbidden), "{resolved:?}");
    assert!(ael.hook("stop", &[]).is_none());
}

#[rstest]
#[case::session_start("session-start")]
#[case::post_tool_use("post-tool-use")]
#[case::stop("stop")]
fn pi_hooks_print_nothing_without_a_committed_spec(#[case] event: &str) {
    let repo = TestRepo::new();
    repo.write(CALLER, FORBIDDEN);
    let ael = Ael::new(repo.root());
    assert!(ael.hook(event, &[]).is_none());
}

#[test]
fn pi_install_writes_the_managed_extension_and_uninstall_removes_it() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let path = repo.root().join(INSTALLED);
    let skill = repo.root().join(PI_SKILL);
    assert_eq!(ael.status(&[]).pi.state, State::Missing);

    let dry = ael.manage(&["install", "pi", "--dry-run"]);
    assert_eq!(dry.operation, Operation::Install);
    assert!(dry.dry_run);
    assert_eq!(
        dry.changes,
        [
            change(path.clone(), Action::Created),
            change(skill.clone(), Action::Created)
        ]
    );
    assert!(!repo.root().join(".pi").exists());

    let install = ael.manage(&["install", "pi"]);
    assert_eq!(install.changes, dry.changes);
    let installed = fs::read_to_string(&path).unwrap();
    let (body, marker) = installed.split_at(EXTENSION.len());
    assert_eq!(body, EXTENSION, "the default install changes no line");
    assert!(marker.starts_with("\n// ael-managed-extension: "));
    let status = ael.status(&[]).pi;
    assert_eq!(status.state, State::Installed, "{status:?}");
    assert_eq!(status.path.as_ref(), Some(&path));
    assert_eq!(
        ael.manage(&["install", "pi"]).changes,
        [
            change(path.clone(), Action::Unchanged),
            change(skill.clone(), Action::Unchanged)
        ]
    );

    let uninstall = ael.manage(&["uninstall", "pi"]);
    assert_eq!(uninstall.operation, Operation::Uninstall);
    assert_eq!(
        uninstall.changes,
        [
            change(path, Action::Removed),
            change(skill, Action::Removed)
        ]
    );
    assert!(
        !repo.root().join(".pi").exists(),
        "the folders install created go too"
    );
    assert_eq!(ael.status(&[]).pi.state, State::Missing);
    assert!(
        ael.doctor_pi().is_none(),
        "the repository does not look like a pi repository"
    );
}

#[test]
fn pi_uninstall_keeps_a_pi_folder_with_other_files() {
    let repo = boundary_repo();
    repo.write(".pi/settings.json", "{}\n");
    let ael = Ael::new(repo.root());
    ael.manage(&["install", "pi"]);
    ael.manage(&["uninstall", "pi"]);
    assert!(!repo.root().join(".pi/extensions").exists());
    assert_eq!(
        fs::read_to_string(repo.root().join(".pi/settings.json")).unwrap(),
        "{}\n"
    );
}

#[test]
fn pi_install_leaves_ael_check_clean() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    ael.stdout(&["check", "--strict"]);
    ael.manage(&["install", "pi"]);
    let out = ael.output(&["check", "--strict"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "the managed extension is not project source: {out:?}"
    );
}

#[test]
fn pi_install_writes_bin_and_base_into_the_extension() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let bin = repo.root().join("tools/My \"ael\"");
    let bin = bin.to_str().unwrap();
    ael.manage(&["install", "pi", "--bin", bin, "--base", "origin/main"]);

    let installed = fs::read_to_string(repo.root().join(INSTALLED)).unwrap();
    let line = format!(
        "const INSTALLED: Install = {{ bin: {}, base: \"origin/main\" }};",
        serde_json::to_string(bin).unwrap()
    );
    assert_eq!(installed.matches(&line).count(), 1, "{installed}");
    assert_eq!(installed.matches(INSTALL_LINE).count(), 0);
    assert_eq!(ael.status(&[]).pi.state, State::Installed);

    // A later install without the options puts the defaults back.
    let path = repo.root().join(INSTALLED);
    assert_eq!(
        ael.manage(&["install", "pi"]).action(&path),
        Some(&Action::Updated)
    );
    assert!(fs::read_to_string(path).unwrap().starts_with(EXTENSION));
}

#[test]
fn pi_install_and_uninstall_leave_an_edited_extension_intact() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    ael.manage(&["install", "pi"]);
    let path = repo.root().join(INSTALLED);
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace("HOOK_TIMEOUT_MS = 60_000", "HOOK_TIMEOUT_MS = 5_000");
    fs::write(&path, &edited).unwrap();

    for operation in ["install", "uninstall"] {
        let out = ael.output(&["hook", operation, "pi"]);
        assert_eq!(out.status.code(), REFUSED, "{operation}: {out:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    }
    let status = ael.status(&[]).pi;
    assert_eq!(status.state, State::Stale, "{status:?}");
    assert!(status.error.is_some(), "{status:?}");
}

#[test]
fn pi_install_replaces_an_extension_an_older_ael_wrote() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    ael.manage(&["install", "pi"]);
    let path = repo.root().join(INSTALLED);
    // An older release: a different body under a valid digest, as that release wrote it.
    let current = fs::read_to_string(&path).unwrap();
    fs::write(&path, managed(&EXTENSION.replace("60_000", "120_000"))).unwrap();
    assert_eq!(ael.status(&[]).pi.state, State::Stale);

    assert_eq!(
        ael.manage(&["install", "pi"]).action(&path),
        Some(&Action::Updated)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), current);
}

/// A copy with code on its install line under a recomputed digest: the digest has no key, so
/// only a byte-for-byte match with what this `ael` writes counts as installed.
#[rstest]
#[case::trailing_code(
    "const INSTALLED: Install = { bin: \"ael\", base: null }; import(\"node:child_process\");"
)]
#[case::computed_bin("const INSTALLED: Install = { bin: \"ael\" + run(), base: null };")]
#[case::template_literal("const INSTALLED: Install = { bin: `ael`, base: null };")]
fn a_crafted_install_line_under_a_valid_digest_is_not_installed(#[case] crafted: &str) {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let body = EXTENSION.replacen(INSTALL_LINE, crafted, 1);
    assert_ne!(body, EXTENSION);
    let path = repo.root().join(INSTALLED);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, managed(&body)).unwrap();

    assert_eq!(ael.status(&[]).pi.state, State::Stale);
    assert_eq!(ael.doctor_pi().unwrap().status, DoctorStatus::Warn);
    assert_eq!(
        ael.manage(&["install", "pi"]).action(&path),
        Some(&Action::Updated)
    );
    assert!(fs::read_to_string(&path).unwrap().starts_with(EXTENSION));
}

#[test]
fn global_pi_install_uses_the_pi_agent_directory() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let home_extension = ael.home.path().join(".pi/agent/extensions/ael.ts");
    ael.manage(&["install", "pi", "--global"]);
    assert!(home_extension.is_file());
    assert!(!repo.root().join(".pi").exists());
    assert_eq!(ael.status(&["--global"]).pi.state, State::Installed);
    ael.manage(&["uninstall", "pi", "--global"]);
    assert!(!home_extension.exists());

    let agent_dir = TempDir::new().unwrap();
    let out = ael
        .command(&["hook", "install", "pi", "--global"])
        .env("PI_CODING_AGENT_DIR", agent_dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(agent_dir.path().join("extensions/ael.ts").is_file());

    let relative = ael
        .command(&["hook", "install", "pi", "--global"])
        .env("PI_CODING_AGENT_DIR", "relative/agent")
        .output()
        .unwrap();
    assert_eq!(relative.status.code(), REFUSED, "{relative:?}");
    assert!(!repo.root().join("relative").exists());
}

#[test]
fn pi_agent_dir_with_a_tilde_resolves_under_home_as_pi_does() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let run = |args: &[&str]| {
        let out = ael
            .command(args)
            .env("PI_CODING_AGENT_DIR", "~/agent-profile")
            .output()
            .unwrap();
        succeeded(out.clone(), args);
        out
    };
    let extension = ael.home.path().join("agent-profile/extensions/ael.ts");
    run(&["hook", "install", "pi", "--global"]);
    assert!(extension.is_file());
    let status: Statuses =
        serde_json::from_slice(&run(&["hook", "status", "--global", "--json"]).stdout).unwrap();
    assert_eq!(status.pi.state, State::Installed, "{status:?}");
    assert_eq!(status.pi.path.as_ref(), Some(&extension));
    let row = pi_row(&run(&["doctor", "--json"])).expect("a global extension shows in doctor");
    assert_eq!(row.status, DoctorStatus::Ok, "{row:?}");
    assert!(row.detail.ends_with("(global)"), "{row:?}");

    run(&["hook", "uninstall", "pi", "--global"]);
    assert!(
        !extension.parent().unwrap().exists(),
        "the extensions folder goes too"
    );
    assert!(
        ael.home.path().join("agent-profile").is_dir(),
        "pi's agent folder stays"
    );
}

#[test]
fn doctor_ignores_a_pi_agent_dir_it_cannot_resolve() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let out = ael
        .command(&["doctor", "--json"])
        .env("PI_CODING_AGENT_DIR", "relative/agent")
        .output()
        .unwrap();
    assert!(
        pi_row(&out).is_none(),
        "a repository without pi gets no pi row"
    );
}

#[test]
fn hook_install_all_includes_pi() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let install = ael.manage(&["install", "all"]);
    let last: Vec<_> = install.changes.iter().rev().take(2).rev().collect();
    assert_eq!(
        last,
        [
            &change(repo.root().join(INSTALLED), Action::Created),
            &change(repo.root().join(PI_SKILL), Action::Created)
        ],
        "pi comes last"
    );
    assert!(install.skipped.is_empty());
    let status = ael.status(&[]);
    for (target, state) in [
        ("claude_code", status.claude_code.state),
        ("git_pre_commit", status.git_pre_commit.state),
        ("pi", status.pi.state),
    ] {
        assert_eq!(state, State::Installed, "{target}: {status:?}");
    }
    ael.manage(&["uninstall", "all"]);
    assert_eq!(ael.status(&[]).pi.state, State::Missing);
    assert!(!repo.root().join(".pi").exists());
}

#[test]
fn hook_install_all_skips_a_pi_extension_ael_did_not_write() {
    let repo = boundary_repo();
    let own = "export default () => {};\n";
    repo.write(INSTALLED, own);
    let ael = Ael::new(repo.root());

    let install = ael.manage(&["install", "all"]);
    assert_eq!(install.skipped.len(), 1, "{install:?}");
    let pi = repo.root().join(INSTALLED);
    assert_eq!(install.action(&pi), None);
    assert_eq!(install.action(&repo.root().join(PI_SKILL)), None);
    let status = ael.status(&[]);
    assert_eq!(status.claude_code.state, State::Installed, "{status:?}");
    assert_eq!(status.git_pre_commit.state, State::Installed, "{status:?}");
    assert_eq!(fs::read_to_string(&pi).unwrap(), own);

    let uninstall = ael.manage(&["uninstall", "all"]);
    assert_eq!(uninstall.skipped.len(), 1, "{uninstall:?}");
    assert_eq!(ael.status(&[]).claude_code.state, State::Missing);
    assert_eq!(fs::read_to_string(&pi).unwrap(), own);
}

#[test]
fn doctor_reports_pi_only_in_repositories_that_use_pi() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    assert!(ael.doctor_pi().is_none());

    fs::create_dir(repo.root().join(".pi")).unwrap();
    let missing = ael.doctor_pi().unwrap();
    assert_eq!(missing.status, DoctorStatus::Warn, "{missing:?}");
    assert_eq!(
        missing.fix.as_deref(),
        Some("ael hook install pi"),
        "{missing:?}"
    );

    ael.manage(&["install", "pi"]);
    let installed = ael.doctor_pi().unwrap();
    assert_eq!(installed.status, DoctorStatus::Ok, "{installed:?}");
    assert!(installed.detail.ends_with("(project)"), "{installed:?}");
    assert_eq!(installed.fix, None);
}

#[test]
fn setup_suggests_the_pi_integration_where_pi_is_used() {
    let repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn tick() {}\n");
    fs::create_dir(repo.root().join(".pi")).unwrap();
    let ael = Ael::new(repo.root());
    let shown = String::from_utf8(ael.stdout(&["setup", "--yes", "--mode", "agent"])).unwrap();
    assert!(shown.contains("ael hook install pi"), "{shown}");
    assert!(
        !repo.root().join(INSTALLED).exists(),
        "setup installs no hooks"
    );
}

#[test]
fn status_refuses_integration_folders_that_lead_outside_the_repository() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    ael.manage(&["install", "pi"]);
    ael.manage(&["install", "claude-code"]);
    // Move each managed folder out of the repository and link to it from where it was.
    let outside = TempDir::new().unwrap();
    for folder in [".pi", ".claude"] {
        fs::rename(repo.root().join(folder), outside.path().join(folder)).unwrap();
        std::os::unix::fs::symlink(outside.path().join(folder), repo.root().join(folder)).unwrap();
    }

    let status = ael.status(&[]);
    for (target, integration) in [
        ("pi", &status.pi),
        ("pi_skill", &status.pi_skill),
        ("skill", &status.skill),
        ("claude_code", &status.claude_code),
    ] {
        assert_eq!(integration.state, State::Stale, "{target}: {status:?}");
        assert!(integration.error.is_some(), "{target}: {status:?}");
    }
    let out = ael.output(&["hook", "uninstall", "pi"]);
    assert_eq!(out.status.code(), REFUSED, "{out:?}");
    assert!(
        outside.path().join(".pi/extensions/ael.ts").is_file(),
        "nothing outside changes"
    );
}

#[rstest]
#[case::bare_ael(&[], true)]
#[case::pinned_bin(&["--bin", AEL], false)]
fn doctor_warns_when_a_pi_extension_runs_ael_from_a_path_without_it(
    #[case] flags: &[&str],
    #[case] warns: bool,
) {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    ael.manage(&[&["install", "pi"], flags].concat());
    // A PATH with Git and without `ael`.
    let path = TempDir::new().unwrap();
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("git"))
        .find(|git| git.is_file())
        .expect("git on PATH");
    std::os::unix::fs::symlink(git, path.path().join("git")).unwrap();
    let out = ael
        .command(&["doctor", "--json"])
        .env("PATH", path.path())
        .output()
        .unwrap();
    let report: DoctorReport = serde_json::from_slice(&out.stdout).unwrap();
    let hook_path = report.checks.iter().find(|check| check.id == "hook_path");
    assert_eq!(hook_path.is_some(), warns, "{report:?}");
}

/// The skill as `ael hook install claude-code` writes it.
fn claude_skill() -> Vec<u8> {
    let repo = TestRepo::new();
    let ael = Ael::new(repo.root());
    ael.manage(&["install", "claude-code"]);
    fs::read(repo.root().join(CLAUDE_SKILL)).unwrap()
}

#[test]
fn pi_install_writes_the_ael_skill_and_uninstall_prunes_its_folders() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let skill = repo.root().join(PI_SKILL);
    assert_eq!(ael.status(&[]).pi_skill.state, State::Missing);

    ael.manage(&["install", "pi"]);
    assert_eq!(fs::read(&skill).unwrap(), claude_skill());
    let status = ael.status(&[]).pi_skill;
    assert_eq!(status.state, State::Installed, "{status:?}");
    assert_eq!(status.path.as_ref(), Some(&skill));
    assert!(
        !repo.root().join(AGENT_SKILL).exists(),
        "pi needs one copy only"
    );

    // Another skill keeps `skills/` and `.pi/`; uninstall removes only the `ael/` folder.
    repo.write(".pi/skills/other/SKILL.md", "Another skill\n");
    let uninstall = ael.manage(&["uninstall", "pi"]);
    assert_eq!(uninstall.action(&skill), Some(&Action::Removed));
    assert!(!repo.root().join(".pi/skills/ael").exists());
    assert!(repo.root().join(".pi/skills/other/SKILL.md").is_file());
    assert_eq!(ael.status(&[]).pi_skill.state, State::Missing);

    fs::remove_dir_all(repo.root().join(".pi/skills/other")).unwrap();
    ael.manage(&["install", "pi"]);
    ael.manage(&["uninstall", "pi"]);
    assert!(
        !repo.root().join(".pi").exists(),
        "`ael/`, `skills/` and `.pi/` go once they are empty"
    );
}

#[test]
fn pi_install_and_uninstall_leave_an_edited_skill_intact() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    ael.manage(&["install", "pi"]);
    let skill = repo.root().join(PI_SKILL);
    let extension = repo.root().join(INSTALLED);
    let edited = "My edited skill\n";
    fs::write(&skill, edited).unwrap();
    let installed = fs::read(&extension).unwrap();

    for operation in ["install", "uninstall"] {
        let out = ael.output(&["hook", operation, "pi"]);
        assert_eq!(out.status.code(), REFUSED, "{operation}: {out:?}");
        assert_eq!(fs::read_to_string(&skill).unwrap(), edited);
        assert_eq!(fs::read(&extension).unwrap(), installed);
    }
    let status = ael.status(&[]).pi_skill;
    assert_eq!(status.state, State::Stale, "{status:?}");
    assert!(status.error.is_some(), "{status:?}");
    let row = ael
        .doctor_pi_skill()
        .expect("a pi repository gets a skill row");
    assert_eq!(row.status, DoctorStatus::Warn, "{row:?}");
    assert_eq!(row.fix, None, "install would refuse: {row:?}");

    // `all` skips pi and still applies the other integrations.
    for operation in ["install", "uninstall"] {
        let report = ael.manage(&[operation, "all"]);
        assert_eq!(report.skipped.len(), 1, "{operation}: {report:?}");
        assert_eq!(report.action(&skill), None);
        assert_eq!(fs::read_to_string(&skill).unwrap(), edited);
    }
}

#[test]
fn global_pi_install_writes_no_skill() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    let install = ael.manage(&["install", "pi", "--global"]);
    let agent_dir = ael.home.path().join(".pi/agent");
    assert_eq!(
        install.changes,
        [change(agent_dir.join("extensions/ael.ts"), Action::Created)]
    );
    assert!(!agent_dir.join("skills").exists());
    assert!(!repo.root().join(".pi").exists());
    let status = ael.status(&["--global"]).pi_skill;
    assert_eq!(status.path, None, "{status:?}");
    assert_eq!(status.state, State::Missing);
}

#[test]
fn doctor_reports_the_pi_skill_beside_a_project_extension() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    assert!(ael.doctor_pi_skill().is_none(), "no pi, no row");

    fs::create_dir(repo.root().join(".pi")).unwrap();
    let missing = ael.doctor_pi_skill().unwrap();
    assert_eq!(missing.status, DoctorStatus::Warn, "{missing:?}");
    assert_eq!(missing.fix.as_deref(), Some("ael hook install pi"));

    ael.manage(&["install", "pi"]);
    let installed = ael.doctor_pi_skill().unwrap();
    assert_eq!(installed.status, DoctorStatus::Ok, "{installed:?}");
    assert_eq!(installed.fix, None);
}

#[test]
fn doctor_shows_no_pi_skill_for_a_global_extension() {
    let repo = boundary_repo();
    let ael = Ael::new(repo.root());
    ael.manage(&["install", "pi", "--global"]);
    let pi = ael.doctor_pi().expect("a global extension shows in doctor");
    assert!(pi.detail.ends_with("(global)"), "{pi:?}");
    assert!(ael.doctor_pi_skill().is_none());
}

#[test]
fn setup_writes_the_pi_skill_in_place_of_the_universal_skill() {
    let repo = TestRepo::non_git();
    fs::create_dir(repo.root().join(".pi")).unwrap();
    let ael = Ael::new(repo.root());
    ael.stdout(&["setup", "--yes", "--mode", "skip"]);
    assert_eq!(
        fs::read(repo.root().join(PI_SKILL)).unwrap(),
        claude_skill()
    );
    assert!(
        !repo.root().join(AGENT_SKILL).exists(),
        "pi loads both copies and reports a name collision"
    );
    assert!(
        !repo.root().join(INSTALLED).exists(),
        "setup installs no extension"
    );
}

#[test]
fn setup_skills_all_writes_every_skill_location() {
    let repo = TestRepo::non_git();
    let ael = Ael::new(repo.root());
    ael.stdout(&["setup", "--yes", "--mode", "skip", "--skills", "all"]);
    let skill = claude_skill();
    for path in [AGENT_SKILL, CLAUDE_SKILL, PI_SKILL] {
        assert_eq!(fs::read(repo.root().join(path)).unwrap(), skill, "{path}");
    }
}

#[test]
fn setup_without_pi_writes_the_universal_skill() {
    let repo = TestRepo::non_git();
    let ael = Ael::new(repo.root());
    ael.stdout(&["setup", "--yes", "--mode", "skip"]);
    assert!(repo.root().join(AGENT_SKILL).is_file());
    assert!(!repo.root().join(".pi").exists());
}
