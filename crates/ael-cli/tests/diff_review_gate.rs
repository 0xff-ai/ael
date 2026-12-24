//! `ael diff --fail-on-review`, kept apart from `cli_e2e` so it also builds off Unix.

use std::path::Path;
use std::process::{Command, Output};

use ael_testkit::TestRepo;
use serde_json::{Value, json};

const PORTABLE_SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "Portable fixture."
}

ael.Operation(ref.component("fixture"), "tick") {
    title = "Fixture", statement = "Run fixture tick."
}

impl.Bind(ref.component("fixture")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("fixture").operation("tick")) {
    code = [
        impl.file("src/lib.rs")
        impl.symbol("tick", file = "src/lib.rs")
    ]
}
"#;

fn run_ael(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(root)
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .args(args)
        .output()
        .expect("spawn ael")
}

fn ael_stdout(root: &Path, args: &[&str]) -> String {
    let output = run_ael(root, args);
    assert!(output.status.success(), "{args:?} failed: {output:?}");
    String::from_utf8(output.stdout).expect("utf8 stdout")
}

const GATED_LIB: &str = r"pub fn tick() {
    // @ael-label tick_barrier
    let _ = 1;
}
";

/// `PORTABLE_SYSTEM_K` plus one invariant with two file verifiers and a label verifier.
fn gated_spec() -> String {
    let spec = PORTABLE_SYSTEM_K.replace(
        "Run fixture tick.\"",
        "Run fixture tick.\"\n    preserves = [ref.invariant(\"safe\")]",
    );
    format!(
        r#"{spec}
ael.Invariant("safe") {{ title = "Safe", statement = "Safe tick.", scope = [ref.component("fixture")] }}
impl.Bind(ref.invariant("safe")) {{ verifiers = [impl.file("proof.txt"), impl.file("other.txt"), impl.label("tick_barrier")] }}
"#
    )
}

fn waiver_change(reason: &str) -> String {
    format!(
        r#"import ael.change
import ael.ref

change.Change("migration") {{
    title = "Migration", statement = "Temporary waiver."
    rationale = "Migration in flight."
    base = "HEAD"
    waivers = [
        change.Waiver {{ rule = "arch/forbidden-dep", scope = [ref.component("fixture")], reason = "{reason}" }}
    ]
}}
"#
    )
}

fn gated_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]
name = \"portable_fixture\"
version = \"0.1.0\"
edition = \"2024\"
",
    )
    .with_kcl_mod("portable_fixture", &[])
    .write("src/lib.rs", GATED_LIB)
    .write("proof.txt", "ok")
    .write("other.txt", "ok")
    .spec("system.k", &gated_spec());
    ael_stdout(repo.root(), &["pin"]);
    repo.commit("gated fixture");
    repo
}

fn repin_verifier(repo: &mut TestRepo) {
    repo.write("proof.txt", "changed");
    ael_stdout(repo.root(), &["pin"]);
}

fn remove_verifier(repo: &mut TestRepo) {
    repo.spec(
        "system.k",
        &gated_spec().replace(", impl.file(\"other.txt\")", ""),
    );
    ael_stdout(repo.root(), &["pin"]);
}

fn repin_signature(repo: &mut TestRepo) {
    repo.write("src/lib.rs", &GATED_LIB.replace("tick()", "tick() -> ()"));
    ael_stdout(repo.root(), &["pin"]);
}

fn repin_label(repo: &mut TestRepo) {
    repo.write("src/lib.rs", &GATED_LIB.replace("= 1", "= 2"));
    ael_stdout(repo.root(), &["pin"]);
}

fn edit_contract_text(repo: &mut TestRepo) {
    repo.spec(
        "system.k",
        &gated_spec().replace("Safe tick.", "Tick stays safe."),
    );
}

fn add_gap(repo: &mut TestRepo) {
    let gap =
        r#"impl.Bind(ref.invariant("safe")) { gaps = [impl.Gap { reason = "Crash recovery" }] }"#;
    repo.spec("system.k", &format!("{}{gap}\n", gated_spec()));
}

fn add_waiver(repo: &mut TestRepo) {
    repo.spec("changes/migration.k", &waiver_change("Split in progress."));
}

fn widen_waiver(repo: &mut TestRepo) {
    add_waiver(repo);
    repo.commit("waiver");
    repo.spec("changes/migration.k", &waiver_change("Split and rewrite."));
}

fn remove_operation(repo: &mut TestRepo) {
    let spec = gated_spec();
    let start = spec.find("ael.Operation(").unwrap();
    let end = spec.find("impl.Bind(").unwrap();
    let operation_bind = spec
        .find("impl.Bind(ref.component(\"fixture\").operation")
        .unwrap();
    let invariant = spec.find("ael.Invariant(").unwrap();
    repo.spec(
        "system.k",
        &format!(
            "{}{}{}",
            &spec[..start],
            &spec[end..operation_bind],
            &spec[invariant..]
        ),
    );
}

fn add_assumption(repo: &mut TestRepo) {
    repo.spec(
        "extra.k",
        "import ael\nael.Assumption(\"a\") {\n    title = \"A\", statement = \"s\"\n    if_broken = \"b\"\n}\n",
    );
}

fn gate_exit(root: &Path, flags: &[&str]) -> Option<i32> {
    run_ael(root, &[&["diff"][..], flags].concat())
        .status
        .code()
}

type Edit = fn(&mut TestRepo);

/// Each case is `(name, edit, --fail-on-breaking exit, --fail-on-review exit)`.
fn assert_gate_exits(cases: &[(&str, Edit, i32, i32)]) {
    for &(case, edit, breaking, review) in cases {
        let mut repo = gated_repo();
        edit(&mut repo);
        let root = repo.root();
        assert_eq!(
            gate_exit(root, &["--fail-on-breaking"]),
            Some(breaking),
            "{case}"
        );
        for flags in [&["--fail-on-review"][..], &["--fail-on-review", "--json"]] {
            assert_eq!(gate_exit(root, flags), Some(review), "{case} {flags:?}");
        }
    }
}

#[test]
fn diff_fail_on_review_fails_repinned_and_removed_pins() {
    assert_gate_exits(&[
        ("repinned verifier", repin_verifier, 0, 1),
        ("removed verifier", remove_verifier, 0, 1),
        ("repinned signature", repin_signature, 0, 1),
        ("repinned label", repin_label, 0, 1),
    ]);
}

#[test]
fn diff_fail_on_review_fails_spec_changes_that_need_review() {
    assert_gate_exits(&[
        ("contract text", edit_contract_text, 0, 1),
        ("added gap", add_gap, 0, 1),
        ("added waiver", add_waiver, 0, 1),
        ("widened waiver", widen_waiver, 0, 1),
    ]);
}

#[test]
fn diff_fail_on_review_follows_breaking_and_passes_harmless_changes() {
    assert_gate_exits(&[
        ("breaking change", remove_operation, 1, 1),
        ("clean", |_| {}, 0, 0),
        ("additive change", add_assumption, 0, 0),
    ]);
}

#[test]
fn diff_fail_on_review_markdown_lists_every_item_that_failed_the_gate() {
    let mut repo = gated_repo();
    add_gap(&mut repo);
    add_waiver(&mut repo);
    let root = repo.root();

    let json: Value = serde_json::from_str(&ael_stdout(root, &["diff", "--json"])).unwrap();
    assert_eq!(json["breaking_changes"], Value::Null, "{json}");
    assert_eq!(json["pinned_changes"], Value::Null, "{json}");
    assert_eq!(json["gap_changes"][0]["after"], json!(["Crash recovery"]));
    assert_eq!(json["waiver_changes"][0]["change_id"], "change.migration");

    let unflagged = ael_stdout(root, &["diff"]);
    assert!(unflagged.contains("review required"), "{unflagged}");
    assert!(!unflagged.contains("no breaking changes"), "{unflagged}");

    let failed = run_ael(root, &["diff", "--fail-on-review"]);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let markdown = String::from_utf8_lossy(&failed.stdout);
    for item in [
        "**Gate:** FAIL",
        "invariant.safe",
        "Crash recovery",
        "migration",
        "arch/forbidden-dep",
        "Split in progress.",
    ] {
        assert!(markdown.contains(item), "missing {item}: {markdown}");
    }
    assert!(!markdown.contains("PASS"), "{markdown}");
}

#[test]
fn diff_fail_on_review_rejects_impact_instead_of_passing_ungated() {
    let repo = gated_repo();
    assert_eq!(
        gate_exit(repo.root(), &["--impact", "--fail-on-review"]),
        Some(2)
    );
}
