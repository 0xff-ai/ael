use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use ael_testkit::TestRepo;
use serde_json::Value;

const SECRET: &str = "let body_marker = 41;";

fn fixture() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("fixture") { title = "Fixture", statement = "Fixture." }
ael.Operation(ref.component("fixture"), "tick") { title = "Tick", statement = "Tick." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("fixture").operation("tick")) { code = [impl.symbol("tick", file = "src/lib.rs")] }
"#,
        )
        .write("src/lib.rs", &format!("pub fn tick() {{\n    {SECRET}\n}}\n"));
    repo.commit("init");
    repo
}

fn export(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ael"))
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .arg("--root")
        .arg(root)
        .arg("export")
        .args(args)
        .output()
        .unwrap()
}

/// An exported file's records by name, once its header has been checked against them.
fn records(text: &str) -> BTreeMap<String, Value> {
    let mut lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
    let header: Value = lines.next().unwrap();
    assert_eq!(header["format"], "ael-workbench");
    assert_eq!(header["version"], 1);
    let records: BTreeMap<String, Value> = lines
        .map(|mut record: Value| {
            (
                record["path"].as_str().unwrap().to_owned(),
                record["data"].take(),
            )
        })
        .collect();
    assert_eq!(header["records"], records.len());
    records
}

#[test]
fn export_writes_every_chunk_and_project_text_only_on_request() {
    let repo = fixture();
    let out = tempfile::tempdir().unwrap();
    let spec_only = out.path().join("nested/spec.jsonl");
    let with_source = out.path().join("source.jsonl");
    let result = export(repo.root(), &[spec_only.to_str().unwrap(), "--data-only"]);
    assert!(result.status.success(), "{result:?}");
    let result = export(
        repo.root(),
        &[with_source.to_str().unwrap(), "--data-only", "--source"],
    );
    assert!(result.status.success(), "{result:?}");

    let text = std::fs::read_to_string(&spec_only).unwrap();
    assert!(!text.contains(SECRET));
    assert!(!text.contains(repo.root().to_str().unwrap()));
    let chunks = records(&text);
    for name in [
        "graph",
        "map",
        "check",
        "scan",
        "revisions",
        "git",
        "anchors",
        "index",
        "pool",
    ] {
        assert!(chunks.contains_key(&format!("w/self/{name}")), "{name}");
    }
    assert_eq!(
        chunks["workspaces"]["workspaces"],
        serde_json::json!(["self"])
    );

    let index = &chunks["w/self/index"];
    let entities = index["entities"].as_object().unwrap();
    assert!(entities.contains_key("operation.fixture::tick"));
    for position in entities.values() {
        assert!(chunks.contains_key(&format!("w/self/entity/{position}")));
    }
    let spec = &index["files"][".ael/system.k"];
    assert_eq!(spec["hasSource"], true);
    assert!(chunks.contains_key(&format!("w/self/source/{}", spec["index"])));
    let lib = &index["files"]["src/lib.rs"];
    assert_eq!(lib["hasSource"], false);
    assert!(chunks.contains_key(&format!("w/self/file/{}", lib["index"])));

    let text = std::fs::read_to_string(&with_source).unwrap();
    let chunks = records(&text);
    let lib = &chunks["w/self/index"]["files"]["src/lib.rs"];
    let lines = &chunks[&format!("w/self/source/{}", lib["index"])];
    assert_eq!(lines[1], format!("    {SECRET}"));
}

#[test]
fn export_site_reads_its_own_data_and_replaces_only_an_earlier_export() {
    let repo = fixture();
    let ui = tempfile::tempdir().unwrap();
    std::fs::create_dir(ui.path().join("assets")).unwrap();
    std::fs::write(
        ui.path().join("index.html"),
        "<html><head><script src=\"/assets/app.js\"></script></head></html>",
    )
    .unwrap();
    std::fs::write(ui.path().join("assets/app.js"), "app").unwrap();
    let out = tempfile::tempdir().unwrap();
    let site = out.path().join("site");
    let args = [
        site.to_str().unwrap(),
        "--ui-dir",
        ui.path().to_str().unwrap(),
    ];

    assert!(export(repo.root(), &args).status.success());
    let index = std::fs::read_to_string(site.join("index.html")).unwrap();
    assert!(index.contains(r#"<meta name="ael-snapshot" content="workbench.jsonl" />"#));
    assert!(index.contains(r#"src="./assets/app.js""#), "{index}");
    records(&std::fs::read_to_string(site.join("workbench.jsonl")).unwrap());

    std::fs::write(site.join("assets/stale.js"), "old").unwrap();
    assert!(export(repo.root(), &args).status.success());
    assert!(!site.join("assets/stale.js").exists());
    assert!(site.join("assets/app.js").exists());

    // `--data-only` can put a data file into a site that is not an export.
    let own = out.path().join("own");
    std::fs::create_dir_all(own.join("assets")).unwrap();
    std::fs::write(own.join("index.html"), "<html><head></head></html>").unwrap();
    std::fs::write(own.join("assets/logo.svg"), "logo").unwrap();
    let data = own.join("workbench.jsonl");
    assert!(
        export(repo.root(), &[data.to_str().unwrap(), "--data-only"])
            .status
            .success()
    );
    let refused = export(repo.root(), &[own.to_str().unwrap(), args[1], args[2]]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(own.join("assets/logo.svg").exists());

    std::fs::remove_file(site.join("workbench.jsonl")).unwrap();
    let refused = export(repo.root(), &args);
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("not empty"));
    assert!(site.join("assets/app.js").exists());
}

#[test]
fn export_takes_a_data_file_only_with_the_flag() {
    let repo = fixture();
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("out.jsonl");
    let result = export(repo.root(), &[file.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("--data-only"));
    assert!(!file.exists());
}

#[test]
fn export_refuses_a_spec_that_does_not_compile() {
    let repo = fixture();
    repo.spec(
        "broken.k",
        "import ael\nael.Component(\"x\") { nope = 1 }\n",
    );
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("out.jsonl");
    let result = export(repo.root(), &[file.to_str().unwrap(), "--data-only"]);
    assert_eq!(result.status.code(), Some(1));
    assert!(!file.exists());
}

#[test]
fn export_leaves_out_local_branch_names() {
    let repo = fixture();
    let branch = Command::new("git")
        .current_dir(repo.root())
        .args(["branch", "private-branch-name"])
        .status()
        .unwrap();
    assert!(branch.success());
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("out.jsonl");
    let result = export(repo.root(), &[file.to_str().unwrap(), "--data-only"]);
    assert!(result.status.success(), "{result:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("private-branch-name"));
}

#[test]
fn export_into_the_workspace_says_how_to_keep_check_clean() {
    let repo = fixture();
    let ui = tempfile::tempdir().unwrap();
    std::fs::create_dir(ui.path().join("assets")).unwrap();
    std::fs::write(ui.path().join("index.html"), "<html><head></head></html>").unwrap();
    std::fs::write(ui.path().join("assets/app.js"), "export const a = 1;").unwrap();
    let site = repo.root().join("site");
    let args = [
        site.to_str().unwrap(),
        "--ui-dir",
        ui.path().to_str().unwrap(),
    ];

    let noted = export(repo.root(), &args);
    assert!(noted.status.success(), "{noted:?}");
    assert!(String::from_utf8_lossy(&noted.stdout).contains(".gitignore"));

    repo.write(".gitignore", "/site/\n");
    let ignored = export(repo.root(), &args);
    assert!(ignored.status.success(), "{ignored:?}");
    assert!(!String::from_utf8_lossy(&ignored.stdout).contains(".gitignore"));
}
