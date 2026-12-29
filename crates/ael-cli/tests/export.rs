use std::collections::BTreeMap;
use std::path::Path;

use ael_testkit::{AelCommand, TestRepo, ael};
use serde_json::Value;

const SECRET: &str = "let body_marker = 41;";

fn fixture() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("fixture") { **_doc, binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
                ael.Operation("tick") {
                    owner = ref.Component("fixture")
                    title = "Tick"
                    statement = "Tick."
                    binds = [impl.Bind {code = [impl.Symbol("tick")]}]
                }
            "#,
        )
        .write(
            "src/lib.rs",
            &format!("pub fn tick() {{\n    {SECRET}\n}}\n"),
        );
    repo.commit("init");
    repo
}

/// `ael export` run from the package directory, so it must resolve `--root`.
fn export(root: &Path, args: &[&str]) -> AelCommand {
    ael!(env!("CARGO_MANIFEST_DIR"), "--root", root, "export").args(args)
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
    repo.branch("private-branch-name");
    let out = tempfile::tempdir().unwrap();
    let spec_only = out.path().join("nested/spec.jsonl");
    let with_source = out.path().join("source.jsonl");
    export(repo.root(), &[spec_only.to_str().unwrap(), "--data-only"]).ok();
    export(
        repo.root(),
        &[with_source.to_str().unwrap(), "--data-only", "--source"],
    )
    .ok();

    let text = std::fs::read_to_string(&spec_only).unwrap();
    assert!(!text.contains(SECRET));
    assert!(!text.contains("private-branch-name"));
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
    assert!(entities.contains_key("operation.tick"));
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

    export(repo.root(), &args).ok();
    let index = std::fs::read_to_string(site.join("index.html")).unwrap();
    assert!(index.contains(r#"<meta name="ael-snapshot" content="workbench.jsonl" />"#));
    assert!(index.contains(r#"src="./assets/app.js""#), "{index}");
    records(&std::fs::read_to_string(site.join("workbench.jsonl")).unwrap());

    std::fs::write(site.join("assets/stale.js"), "old").unwrap();
    export(repo.root(), &args).ok();
    assert!(!site.join("assets/stale.js").exists());
    assert!(site.join("assets/app.js").exists());

    // `--data-only` can put a data file into a site that is not an export.
    let own = out.path().join("own");
    std::fs::create_dir_all(own.join("assets")).unwrap();
    std::fs::write(own.join("index.html"), "<html><head></head></html>").unwrap();
    std::fs::write(own.join("assets/logo.svg"), "logo").unwrap();
    let data = own.join("workbench.jsonl");
    export(repo.root(), &[data.to_str().unwrap(), "--data-only"]).ok();
    export(repo.root(), &[own.to_str().unwrap(), args[1], args[2]]).exits(2);
    assert!(own.join("assets/logo.svg").exists());

    std::fs::remove_file(site.join("workbench.jsonl")).unwrap();
    let refused = export(repo.root(), &args).exits(2);
    assert!(refused.stderr().contains("not empty"), "{refused}");
    assert!(site.join("assets/app.js").exists());
}

#[test]
fn refused_export_writes_nothing() {
    let repo = fixture();
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("out.jsonl");
    let path = file.to_str().unwrap();

    let without_flag = export(repo.root(), &[path]).exits(2);
    assert!(
        without_flag.stderr().contains("--data-only"),
        "{without_flag}"
    );
    assert!(!file.exists());

    let invalid = "import ael\nael.Component(\"x\") { nope = 1 }\n";
    repo.spec("broken.k", invalid);
    export(repo.root(), &[path, "--data-only"]).exits(1);
    assert!(!file.exists());
}

#[test]
fn export_onto_a_file_is_a_usage_error_and_keeps_the_file() {
    let repo = fixture();
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("notes");
    std::fs::write(&file, "keep").unwrap();
    let refused = export(repo.root(), &[file.to_str().unwrap()]).exits(2);
    assert!(refused.stderr().contains("is a file"), "{refused}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep");

    let dir = out.path().join("existing-dir");
    std::fs::create_dir(&dir).unwrap();
    let refused = export(repo.root(), &[dir.to_str().unwrap(), "--data-only"]).exits(2);
    assert!(refused.stderr().contains("is a directory"), "{refused}");
}

#[test]
fn export_without_a_workbench_or_bad_ui_dir_is_a_usage_error() {
    let repo = fixture();
    let out = tempfile::tempdir().unwrap();
    let ui = tempfile::tempdir().unwrap();
    let site = out.path().join("site");
    let args = [
        site.to_str().unwrap(),
        "--ui-dir",
        ui.path().to_str().unwrap(),
    ];
    let refused = export(repo.root(), &args).exits(2);
    assert!(refused.stderr().contains("no index.html"), "{refused}");
    assert!(!site.exists());

    let missing = out.path().join("no-such-ui");
    let refused = export(
        repo.root(),
        &[
            site.to_str().unwrap(),
            "--ui-dir",
            missing.to_str().unwrap(),
        ],
    )
    .exits(2);
    assert!(refused.stderr().contains("--ui-dir"), "{refused}");

    let file = out.path().join("ui-file");
    std::fs::write(&file, "x").unwrap();
    let refused = export(
        repo.root(),
        &[site.to_str().unwrap(), "--ui-dir", file.to_str().unwrap()],
    )
    .exits(2);
    assert!(refused.stderr().contains("is not a directory"), "{refused}");

    if cfg!(not(ael_embedded_ui)) {
        let refused = export(repo.root(), &args[..1]).exits(2);
        assert!(refused.stderr().contains("--ui-dir"), "{refused}");
        assert!(!site.exists());
    }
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

    let noted = export(repo.root(), &args).ok();
    assert!(noted.stdout().contains(".gitignore"), "{noted}");

    repo.write(".gitignore", "/site/\n");
    let ignored = export(repo.root(), &args).ok();
    assert!(!ignored.stdout().contains(".gitignore"), "{ignored}");
}
