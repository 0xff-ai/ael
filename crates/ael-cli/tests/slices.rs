//! What `inspect`, `contract`, `map` and `diff` say about an `ael.Slice`.

use ael_testkit::{TestRepo, ael};
use serde_json::{Value, json};

const SLICE: &str = r#"
//- .ael/slices.k
ael.Slice("commit") {
    title = "Commit", statement = "Makes a transaction durable."
    members = [ref.Operation("write_page"), ref.Flow("commit")]
}
"#;

/// Two components, and a slice added by the last commit. `flow.commit` runs `write_page`, which is a member of the slice, and
/// `append_frame`, which is not. `read_page` shares only the owner with a member.
fn repo_with_slice() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.write_fixture(
        r#"
            //- src/wal.rs
            pub fn append_frame() {}

            //- src/pager.rs
            pub fn write_page() {}
            pub fn read_page() {}

            //- .ael/system.k
            ael.Component("wal") {**_doc, binds = [impl.Bind {code = [impl.File("src/wal.rs")]}]}
            ael.Component("pager") {
                **_doc
                uses = [ref.Component("wal")]
                binds = [impl.Bind {code = [impl.File("src/pager.rs")]}]
            }
            ael.Operation("append_frame") {
                owner = ref.Component("wal")
                title = "Append", statement = "Appends one frame."
                binds = [impl.Bind {code = [impl.Symbol("append_frame")]}]
            }
            ael.Operation("write_page") {
                **_doc
                owner = ref.Component("pager")
                calls = [ref.Operation("append_frame")]
                binds = [impl.Bind {code = [impl.Symbol("write_page")]}]
            }
            ael.Operation("read_page") {
                **_doc
                owner = ref.Component("pager")
                binds = [impl.Bind {code = [impl.Symbol("read_page")]}]
            }
            ael.Flow("commit") {
                **_doc
                steps = [
                    ael.Step {run = ref.Operation("write_page")}
                    ael.Step {run = ref.Operation("append_frame")}
                ]
            }
        "#,
    );
    repo.commit("without a slice");
    repo.write_fixture(SLICE);
    repo.commit("with a slice");
    repo
}

fn json(repo: &TestRepo, args: &[&str]) -> Value {
    ael!(repo).args(args).arg("--json").ok().json()
}

#[test]
fn inspect_reports_members_components_and_what_the_slice_leaves_out() {
    let repo = repo_with_slice();
    let slices = json(&repo, &["inspect", "slice.commit"])["slices"].take();
    let [slice] = slices.as_array().unwrap().as_slice() else {
        panic!("one slice: {slices}");
    };
    let keys = |field: &str, key: &str| -> Vec<Value> {
        let items = slice[field].as_array().unwrap().iter();
        items.map(|item| item[key].clone()).collect()
    };
    let key = |kind: &str, id: &str| json!({"kind": kind, "id": id});
    assert_eq!(
        keys("members", "entity"),
        [key("operation", "write_page"), key("flow", "commit")]
    );
    assert_eq!(keys("components", "component"), [key("component", "pager")]);
    assert_eq!(
        keys("connected", "entity"),
        [key("operation", "append_frame")]
    );
    assert_eq!(slice["connected"][0]["edges"].as_array().unwrap().len(), 2);

    let text = ael!(&repo, "inspect", "slice.commit").ok().into_stdout();
    let sections: Vec<_> = text.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(
        sections,
        [
            "## Members",
            "## Components crossed",
            "## Connected but not listed"
        ]
    );
    assert!(
        text.contains("`operation.append_frame` — Appends one frame."),
        "{text}"
    );
}

#[test]
fn map_lists_slices_and_contract_names_those_that_the_file_implements() {
    let repo = repo_with_slice();
    let map = json(&repo, &["map"]);
    assert_eq!(map["facets"]["slices"]["ids"], json!(["commit"]));
    let contract = |file: &str| ael!(&repo, "contract", file).ok().into_stdout();
    assert!(contract("src/pager.rs").contains("- Slices: `slice.commit`\n"));
    assert!(!contract("src/wal.rs").contains("Slices"));
}

#[test]
fn adding_or_removing_a_slice_breaks_nothing_and_touches_no_other_entity() {
    let repo = repo_with_slice();
    for (base, head) in [("HEAD~1", "HEAD"), ("HEAD", "HEAD~1")] {
        let text = ael!(&repo, "diff", "--base", base, head, "--fail-on=breaking")
            .ok()
            .into_stdout();
        let changed: Vec<_> = text.lines().filter(|l| l.starts_with("- **")).collect();
        assert_eq!(changed.len(), 1, "{text}");
        assert!(changed[0].contains("`slice.commit`"), "{text}");
    }
}
