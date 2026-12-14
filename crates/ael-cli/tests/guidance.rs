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
    assert!(
        text.contains("0 new errors (1 pre-existing suppressed)"),
        "{text}"
    );
}
