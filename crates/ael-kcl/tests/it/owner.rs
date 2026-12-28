//! IDs of operations and states, their required `owner`, and the notation that preceded them.

use std::path::Path;

use ael_kcl::load_workspace;
use ael_model::{Diagnostic, EntityKey, Rule, Severity, Workspace};
use ael_testkit::TestRepo;

const KCL_MOD: &str =
    "[package]\nname = \"owner\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n";

const SYSTEM_K: &str = r#"import ael
import ael.ref

ael.Component("wal") { title = "WAL", statement = "Keeps the log." }
ael.Component("pager") { title = "Pager", statement = "Reads pages.", uses = [ref.Component("wal")] }
"#;

fn compile(files: &[(&str, &str)]) -> Workspace {
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", KCL_MOD).spec("system.k", SYSTEM_K);
    for (path, text) in files {
        repo.spec(path, text);
    }
    load_workspace(repo.root()).expect("workspace loads with diagnostics")
}

fn errors(workspace: &Workspace) -> Vec<&Diagnostic> {
    let is_error = |d: &&Diagnostic| d.severity == Severity::Error;
    workspace
        .graph
        .diagnostics
        .iter()
        .filter(is_error)
        .collect()
}

fn operation(name: &str, owner: &str) -> String {
    format!(
        "ael.Operation(\"{name}\") {{\n    owner = ref.Component(\"{owner}\")\n    title = \"Append\", statement = \"Appends a frame.\"\n}}\n"
    )
}

#[test]
fn the_id_is_the_name_and_the_owner_is_a_field() {
    let spec = format!(
        "import ael\nimport ael.ref\nimport ext\n\n{}{}",
        operation("append", "wal"),
        r#"ael.State("wal_file") {
    owner = ref.Component("wal")
    title = "WAL file", statement = "Holds the frames."
    access = "shared_read"
    guarantees = { durability = "Survives a crash.", isolation = "Whole frames." }
}
ext.Command("checkpoint") {
    owner = ref.Component("pager")
    title = "Checkpoint", statement = "Copies frames back.", arity = 1
    calls = [ref.Operation("append")]
    reads = [ref.State("wal_file")]
}
"#
    );
    let extension =
        "import ael\n\nschema Command[_id: str](ael.Operation):\n    id = _id\n    arity: int\n";
    let workspace = compile(&[("ops.k", &spec), ("ext/command.k", extension)]);
    assert!(
        errors(&workspace).is_empty(),
        "{:?}",
        workspace.graph.diagnostics
    );

    for (key, owner) in [
        ("operation.append", "component.wal"),
        ("state.wal_file", "component.wal"),
        ("operation.checkpoint", "component.pager"),
    ] {
        let key: EntityKey = key.parse().unwrap();
        let owner: EntityKey = owner.parse().unwrap();
        let entity = &workspace.graph.entities[&key];
        assert_eq!(entity.owner().unwrap().key(), owner, "{key}");
        assert_eq!(workspace.graph.owning_component(&key), Some(owner), "{key}");
    }
}

#[test]
fn the_old_notation_fails_at_the_authored_line() {
    let body = "title = \"Append\", statement = \"Appends a frame.\"";
    for (spec, message) in [
        (
            format!("ael.Operation(ref.Component(\"wal\"), \"append\") {{ {body} }}"),
            "expected str, got ComponentRef",
        ),
        (
            format!("ael.State(ref.Component(\"wal\"), \"wal_file\") {{ {body} }}"),
            "expected str, got ComponentRef",
        ),
        (
            format!("ael.Operation(\"append\") {{ component = ref.Component(\"wal\"), {body} }}"),
            "Cannot add member 'component' to schema 'Operation'",
        ),
        (
            "x = ref.Component(\"wal\").operation(\"append\")".into(),
            "attribute 'operation' not found in 'ComponentRef'",
        ),
        (
            "x = ref.Component(\"wal\").state(\"wal_file\")".into(),
            "attribute 'state' not found in 'ComponentRef'",
        ),
        (
            "x = ref.operation(\"append\")".into(),
            "attribute 'operation' not found in 'module 'ael.ref''",
        ),
    ] {
        let workspace = compile(&[("ops.k", &format!("import ael\nimport ael.ref\n\n{spec}\n"))]);
        let errors = errors(&workspace);
        let hit = errors
            .iter()
            .find(|d| d.message.contains(message))
            .unwrap_or_else(|| panic!("{spec}: {errors:#?}"));
        assert_eq!(hit.rule, Rule::SpecSchema);
        let loc = hit.loc.as_ref().unwrap();
        assert_eq!((loc.file.as_path(), loc.line), (Path::new(".ael/ops.k"), 4));
    }
}

#[test]
fn a_missing_or_mistyped_owner_fails_at_the_declaration() {
    for (owner, message) in [
        ("", "attribute 'owner' of Operation is required"),
        (
            "owner = ref.Interface(\"sql\")",
            "expected ComponentRef, got InterfaceRef",
        ),
    ] {
        let spec = format!(
            "import ael\nimport ael.ref\n\nael.Operation(\"append\") {{\n    {owner}\n    title = \"Append\", statement = \"Appends a frame.\"\n}}\n"
        );
        let workspace = compile(&[("ops.k", &spec)]);
        let errors = errors(&workspace);
        let [hit] = errors.as_slice() else {
            panic!("{errors:#?}")
        };
        assert!(hit.message.contains(message), "{}", hit.message);
        let loc = hit.loc.as_ref().unwrap();
        assert_eq!(loc.file.as_path(), Path::new(".ael/ops.k"));
        assert!((4..=6).contains(&loc.line), "{loc:?}");
    }
}

#[test]
fn a_duplicate_name_reports_both_declarations_whatever_their_owners() {
    let header = "import ael\nimport ael.ref\n\n";
    let first = format!("{header}{}", operation("append", "wal"));
    let second = format!("{header}\n{}", operation("append", "pager"));
    let workspace = compile(&[("a.k", &first), ("b.k", &second)]);
    let duplicate = workspace
        .graph
        .diagnostics
        .iter()
        .find(|d| d.rule == Rule::SpecDuplicateId)
        .unwrap_or_else(|| panic!("{:?}", workspace.graph.diagnostics));
    let loc = duplicate.loc.as_ref().unwrap();
    assert_eq!((loc.file.as_path(), loc.line), (Path::new(".ael/b.k"), 5));
    assert!(
        duplicate.message.contains(".ael/a.k:4"),
        "{}",
        duplicate.message
    );

    // IDs are unique within a kind, so a state may share the name of an operation.
    let state = format!(
        "{header}ael.State(\"append\") {{\n    owner = ref.Component(\"wal\")\n    title = \"Tail\", statement = \"Points past the last frame.\"\n    guarantees = {{ durability = \"None.\", isolation = \"Whole values.\" }}\n}}\n"
    );
    let workspace = compile(&[("a.k", &first), ("b.k", &state)]);
    assert!(
        errors(&workspace).is_empty(),
        "{:?}",
        workspace.graph.diagnostics
    );
}
