use ael_kcl::{load_workspace, project};
use ael_model::{EntityChange, EntityKey, EntityKind};
use std::fs;

#[test]
fn composes_dependencies_without_mutating_the_live_spec() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join(".ael")).unwrap();
    fs::write(
        root.join(".ael/kcl.mod"),
        ael_kcl::render_manifest("demo", &[], &[]),
    )
    .unwrap();
    fs::write(
        root.join(".ael/main.k"),
        r#"import ael
import ael.ref
import ael.impl
ael.Component("keep") {title = "Keep service", statement = "Keeps data."}
impl.Bind(ref.component("keep")) {owns = [impl.glob("src/**", purpose = "Storage.")]}
ael.Component("old") {title = "Old service", statement = "Runs jobs."}
ael.Requirement("retention") {title = "Retention", statement = "Keep records."}
impl.Bind(ref.requirement("retention")) {unverified = [impl.Gap {reason = "Missing fixture."}]}
"#,
    )
    .unwrap();
    let proposal = |number: &str, deps: &str, edits: &str| {
        let path = root.join(format!("rfcs/{number}-demo"));
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("README.md"), "Full argument").unwrap();
        fs::write(
            path.join("rfc.k"),
            format!(
                r#"import packs.rfc
rfc.Proposal("demo_{number}") {{
    title = "Change service"
    abstract = "Move the job runner."
    depends_on = [{deps}]
}}"#
            ),
        )
        .unwrap();
        fs::write(
            path.join("overlay.k"),
            format!("import ael\nimport ael.ref\nimport overlay\n{edits}\n"),
        )
        .unwrap();
    };
    proposal(
        "0001",
        "",
        r#"overlay.Add {entity = ael.Component("jobs") {title = "Jobs", statement = "Runs jobs."}}"#,
    );
    proposal(
        "0002",
        r#""0001""#,
        r#"overlay.Patch(ref.component("jobs")) {title = "Worker"}
overlay.Remove(ref.component("old"))"#,
    );
    let view = project(root, &["0002".into()]).unwrap();
    let key = |id| EntityKey::new(EntityKind::Component, id);
    assert!(
        !view.workspace.graph.has_errors(),
        "{:?}",
        view.workspace.graph.diagnostics
    );
    assert_eq!(view.workspace.graph.owned_globs(&key("keep")), ["src/**"]);
    let retention = EntityKey::new(EntityKind::Requirement, "retention");
    assert!(view.workspace.graph.has_declared_gaps_for(&retention));
    assert_eq!(view.workspace.graph.entities[&key("jobs")].title, "Worker");
    assert!(!view.workspace.graph.entities.contains_key(&key("old")));
    assert!(matches!(
        view.diff.changes.as_slice(),
        [EntityChange::RenamedEntity { from_key, key: to_key, .. }]
            if *from_key == key("old") && *to_key == key("jobs")
    ));
    assert!(
        load_workspace(root)
            .unwrap()
            .graph
            .entities
            .contains_key(&key("old"))
    );
    proposal(
        "0003",
        r#""0001""#,
        r#"overlay.Patch(ref.component("jobs")) {title = "Queue"}"#,
    );
    assert!(project(root, &["0003".into(), "0002".into()]).is_err());
    proposal(
        "0004",
        "",
        r#"overlay.Patch(ref.component("keep")) {uses = [ref.component("missing")]}"#,
    );
    let dangling = project(root, &["0004".into()]).unwrap();
    assert!(
        dangling
            .workspace
            .graph
            .diagnostics
            .iter()
            .any(|d| d.rule == ael_model::Rule::SpecUnresolvedRef)
    );
    proposal(
        "0005",
        "",
        r#"overlay.Patch(ref.component("keep")) {title = ""}"#,
    );
    assert!(project(root, &["0005".into()]).is_err());
    fs::remove_file(root.join("rfcs/0003-demo/README.md")).unwrap();
    assert!(project(root, &["0003".into()]).is_err());
    proposal("0001", r#""0002""#, "");
    assert!(project(root, &["0002".into()]).is_err());
}
