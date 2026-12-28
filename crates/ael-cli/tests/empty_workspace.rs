//! A `.ael/` that holds only `kcl.mod` (the state `ael init` leaves) behaves like no `.ael/`.

use ael_testkit::{AelCommand, CliOutput, TestRepo, ael};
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
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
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

    fn ael<S: AsRef<std::ffi::OsStr>>(&self, args: &[S]) -> AelCommand {
        ael!(&self.repo)
            .args(args)
            .env("XDG_STATE_HOME", self.state.path())
    }
}

/// Run `args` against both base models and return their outputs as `(absent, empty)`.
fn run_both(args: impl Fn(&Fixture) -> Vec<String>, with_spec: bool) -> (CliOutput, CliOutput) {
    let run = |model| {
        let mut fixture = Fixture::new(model);
        if with_spec {
            fixture.add_spec();
        }
        fixture.ael(&args(&fixture)).run()
    };
    (run(BaseModel::Absent), run(BaseModel::Empty))
}

#[rstest]
#[case::check(&["check"])]
#[case::check_strict(&["check", "--strict"])]
fn check_on_an_empty_model_exits_like_no_model(#[case] args: &[&str]) {
    let owned: Vec<String> = args.iter().map(ToString::to_string).collect();
    let (absent, empty) = run_both(|_| owned.clone(), false);

    assert_ne!(empty.code(), INTERNAL_ERROR_EXIT_CODE, "{empty}");
    assert_eq!(empty.code(), absent.code(), "{empty}\nvs\n{absent}");
}

#[test]
fn accepted_check_against_an_empty_base_exits_like_an_absent_base() {
    // `-y` accepts the new spec, so the run reaches the baseline evaluation of the base.
    let (absent, empty) = run_both(
        |fixture| {
            ["check", "-y", "--strict", "--base", fixture.base.as_str()]
                .map(ToString::to_string)
                .to_vec()
        },
        true,
    );

    assert_eq!(empty.code(), 0, "{empty}");
    assert_eq!(absent.code(), 0, "{absent}");
}

#[test]
fn diff_against_an_empty_base_matches_an_absent_base() {
    let [absent, empty] = [BaseModel::Absent, BaseModel::Empty].map(|model| {
        let mut fixture = Fixture::new(model);
        fixture.add_spec();
        let out = fixture
            .ael(&["diff", "--base", &fixture.base, "HEAD"])
            .run();
        // The two fixtures have different base OIDs.
        (out.code(), out.stdout().replace(&fixture.base, "<base>"))
    });

    assert_ne!(empty.0, INTERNAL_ERROR_EXIT_CODE, "{}", empty.1);
    assert_eq!(
        empty, absent,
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

    fixture
        .ael(&["hook", "claude-code", event])
        .stdin(input)
        .ok();
}

#[test]
fn check_guidance_depends_on_whether_init_has_run() {
    // `.ael/` without `kcl.mod` is not initialized.
    let partial = Fixture::new(BaseModel::Absent);
    partial.repo.spec(".gitignore", ".gen/\n");
    let partial = partial.ael(&["check"]).exits(1);
    let (absent, empty) = run_both(|_| vec!["check".into()], false);
    for uninitialized in [partial, absent] {
        assert!(
            uninitialized.stderr().contains("ael setup"),
            "{uninitialized}"
        );
    }
    let empty = empty.stderr();
    assert!(empty.contains("ael skill show init"), "{empty}");
    assert!(empty.contains(".ael/system.k"), "{empty}");
    assert!(!empty.contains("initialize `.ael/`"), "{empty}");
}

#[test]
fn first_spec_on_an_initialized_base_is_writable() {
    let fixture = Fixture::new(BaseModel::Empty);
    fixture.repo.spec("system.k", SPEC);
    fixture.ael(&["check", "--base", &fixture.base]).ok();
}

#[test]
fn diff_reports_removals_when_only_the_manifest_remains() {
    let mut fixture = Fixture::new(BaseModel::Empty);
    fixture.add_spec();
    fixture.repo.remove(".ael/system.k");
    let report: serde_json::Value = fixture
        .ael(&["diff", "--base", "HEAD", "--json"])
        .ok()
        .json();
    assert_eq!(report["changes"][0]["change"], "removed");
    assert_eq!(report["changes"][0]["key"]["id"], "fixture");
}

#[test]
fn diff_requires_a_spec_on_at_least_one_side() {
    let (absent, empty) = run_both(|_| vec!["diff".into()], false);
    for out in [absent, empty] {
        assert_eq!(out.code(), 1, "{out}");
    }
}
