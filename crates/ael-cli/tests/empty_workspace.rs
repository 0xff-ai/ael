//! A `.ael/` that holds only `kcl.mod` (the state `ael init` leaves) behaves like no `.ael/`.

use std::io::Write;
use std::process::{Command, Output, Stdio};

use ael_testkit::TestRepo;
use rstest::rstest;
use tempfile::TempDir;

/// `ael`'s exit code for an internal tool, I/O, or engine failure.
const INTERNAL_ERROR_EXIT_CODE: i32 = 70;

/// What `.ael/` holds at the base commit.
#[derive(Clone, Copy, Debug)]
enum BaseModel {
    /// No `.ael/` directory.
    Absent,
    /// `.ael/kcl.mod` and `.ael/.gitignore` with no `.k` file, as `ael init` writes.
    Empty,
}

const SPEC: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("fixture") { title = "Fixture", statement = "Owns the source." }
impl.Bind(ref.component("fixture")) { owns = [impl.glob("src/**")] }
"#;

struct Fixture {
    repo: TestRepo,
    state: TempDir,
    base: String,
}

impl Fixture {
    fn new(base_model: BaseModel) -> Self {
        let mut repo = TestRepo::new();
        repo.write("src/lib.rs", "pub fn ok() {}\n");
        if matches!(base_model, BaseModel::Empty) {
            repo.with_kcl_mod("demo", &[]);
        }
        let base = repo.commit("base");
        Self {
            repo,
            state: TempDir::new().expect("create hook state dir"),
            base,
        }
    }

    /// Commit a one-file spec on top of the base.
    fn add_spec(&mut self) {
        self.repo.with_kcl_mod("demo", &[]).spec("system.k", SPEC);
        self.repo.commit("spec");
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ael"));
        command
            .current_dir(self.repo.root())
            .env("AEL_NO_DAEMON", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("XDG_STATE_HOME", self.state.path())
            .env_remove("AEL_BASE")
            .env_remove("AEL_ARCHITECT")
            .args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("spawn ael")
    }

    fn run_with_stdin(&self, args: &[&str], input: &[u8]) -> Output {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn ael");
        child
            .stdin
            .take()
            .expect("piped stdin")
            .write_all(input)
            .expect("write hook input");
        child.wait_with_output().expect("wait for ael")
    }
}

fn exit_code(out: &Output) -> i32 {
    out.status
        .code()
        .expect("ael exits with a code, not a signal")
}

/// Run `args` against both base models and return their outputs as `(absent, empty)`.
///
/// Stdout shows the base commit as `<base>`, because the two fixtures have different base OIDs.
fn run_both(args: impl Fn(&Fixture) -> Vec<String>, with_spec: bool) -> (Output, Output) {
    let run = |model| {
        let mut fixture = Fixture::new(model);
        if with_spec {
            fixture.add_spec();
        }
        let args = args(&fixture);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut out = fixture.run(&args);
        let stdout = String::from_utf8(out.stdout).expect("ael prints UTF-8");
        out.stdout = stdout.replace(&fixture.base, "<base>").into_bytes();
        out
    };
    (run(BaseModel::Absent), run(BaseModel::Empty))
}

#[rstest]
#[case::check(&["check"])]
#[case::check_strict(&["check", "--strict"])]
fn check_on_an_empty_model_exits_like_no_model(#[case] args: &[&str]) {
    let owned: Vec<String> = args.iter().map(ToString::to_string).collect();
    let (absent, empty) = run_both(|_| owned.clone(), false);

    assert_ne!(
        exit_code(&empty),
        INTERNAL_ERROR_EXIT_CODE,
        "{args:?}: {empty:?}"
    );
    assert_eq!(
        exit_code(&empty),
        exit_code(&absent),
        "{args:?}: empty {empty:?} vs absent {absent:?}"
    );
}

#[test]
fn accepted_check_against_an_empty_base_exits_like_an_absent_base() {
    // `--yes` accepts the new spec, so the run reaches the baseline evaluation of the base.
    let (absent, empty) = run_both(
        |fixture| {
            [
                "check",
                "--yes",
                "--strict",
                "--base",
                fixture.base.as_str(),
            ]
            .map(ToString::to_string)
            .to_vec()
        },
        true,
    );

    assert_ne!(exit_code(&empty), INTERNAL_ERROR_EXIT_CODE, "{empty:?}");
    assert_eq!(
        exit_code(&empty),
        exit_code(&absent),
        "empty {empty:?} vs absent {absent:?}"
    );
}

#[test]
fn diff_against_an_empty_base_matches_an_absent_base() {
    let (absent, empty) = run_both(
        |fixture| {
            ["diff", "--base", fixture.base.as_str(), "HEAD"]
                .map(ToString::to_string)
                .to_vec()
        },
        true,
    );

    assert_ne!(exit_code(&empty), INTERNAL_ERROR_EXIT_CODE, "{empty:?}");
    assert_eq!(
        exit_code(&empty),
        exit_code(&absent),
        "empty {empty:?} vs absent {absent:?}"
    );
    assert_eq!(
        empty.stdout, absent.stdout,
        "an empty base reports the same changes as an absent base"
    );
}

#[rstest]
#[case::session_start("session-start")]
#[case::post_tool_use("post-tool-use")]
fn claude_hook_succeeds_on_an_empty_model(#[case] event: &str) {
    let fixture = Fixture::new(BaseModel::Empty);
    let input = serde_json::json!({"session_id": "empty-model", "cwd": fixture.repo.root()});
    let input = serde_json::to_vec(&input).expect("encode hook input");

    let out = fixture.run_with_stdin(&["hook", "claude-code", event], &input);

    assert!(out.status.success(), "{event}: {out:?}");
}

#[test]
fn check_guidance_depends_on_whether_init_has_run() {
    let (absent, empty) = run_both(|_| vec!["check".into()], false);
    let absent = String::from_utf8(absent.stderr).unwrap();
    let empty = String::from_utf8(empty.stderr).unwrap();
    assert!(absent.contains("ael setup"), "{absent}");
    assert!(empty.contains("ael skill show init"), "{empty}");
    assert!(empty.contains(".ael/system.k"), "{empty}");
    assert!(!empty.contains("initialize `.ael/`"), "{empty}");
}

#[test]
fn first_spec_on_an_initialized_base_is_writable() {
    let fixture = Fixture::new(BaseModel::Empty);
    fixture.repo.spec("system.k", SPEC);
    let out = fixture.run(&["check", "--base", &fixture.base]);
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn diff_reports_removals_when_only_the_manifest_remains() {
    let mut fixture = Fixture::new(BaseModel::Empty);
    fixture.add_spec();
    fixture.repo.remove(".ael/system.k");
    let out = fixture.run(&["diff", "--base", "HEAD", "--json"]);
    assert!(out.status.success(), "{out:?}");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["changes"][0]["change"], "removed");
    assert_eq!(report["changes"][0]["key"]["id"], "fixture");
}

#[test]
fn diff_requires_a_spec_on_at_least_one_side() {
    let (absent, empty) = run_both(|_| vec!["diff".into()], false);
    for out in [absent, empty] {
        assert_eq!(exit_code(&out), 1, "{out:?}");
    }
}

#[test]
fn an_uninitialized_directory_still_needs_setup() {
    let fixture = Fixture::new(BaseModel::Absent);
    fixture.repo.spec(".gitignore", ".gen/\n");
    let out = fixture.run(&["check"]);
    assert_eq!(exit_code(&out), 1);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("ael setup"),
        "{out:?}"
    );
}
