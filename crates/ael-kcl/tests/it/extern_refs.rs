//! `ref.Component` and `ref.Extern` agree with the schema that declares their target.

use ael_kcl::load_workspace;
use ael_model::{EntityKey, Graph, Rule, SourceLoc, Workspace};
use ael_testkit::TestRepo;

const PREAMBLE: &str = r#"import ael
import ael.impl
import ael.ref
import ext

ael.Extern("etcd") { title = "etcd", statement = "Stores objects.", binds = [impl.Bind {code = [impl.Package("go.etcd.io/etcd")]}] }
ext.Vendor("s3") { title = "S3", statement = "Stores blobs." }
ael.Component("wal") { title = "WAL", statement = "Appends entries." }
ael.Requirement("durable") { title = "Durable", statement = "Writes survive a crash." }
"#;

const VENDOR: &str = r#"import ael

schema Vendor[_id: str](ael.Extern):
    id = _id
    replaced_by?: ael.Ref
"#;

const KCL_MOD: &str =
    "[package]\nname = \"extern_refs\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n";

/// Compile `PREAMBLE` followed by `spec`, and `change` as an active change unless it is empty.
fn compile(spec: &str, change: &str) -> Workspace {
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", KCL_MOD);
    repo.write(".ael/ext/vendor.k", VENDOR);
    repo.write(".ael/system.k", &format!("{PREAMBLE}{spec}"));
    if !change.is_empty() {
        repo.write(".ael/changes/retire.k", change);
    }
    load_workspace(repo.root()).expect("workspace loads with diagnostics")
}

/// Diagnostics of `rule` in `.ael/system.k` as `(line within spec, message)`, in source order.
fn errors_of(workspace: &Workspace, rule: Rule) -> Vec<(u64, String)> {
    let offset = PREAMBLE.lines().count() as u64;
    let mut errors: Vec<_> = workspace
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == rule)
        .map(|d| {
            let SourceLoc { file, line } = d.loc.clone().expect("errors have a location");
            assert_eq!(file.to_str(), Some(".ael/system.k"), "{d:?}");
            (line - offset, d.message.clone())
        })
        .collect();
    errors.sort();
    errors
}

/// Schema errors as `(line within spec, message)`, in source order.
fn schema_errors(workspace: &Workspace) -> Vec<(u64, String)> {
    errors_of(workspace, Rule::SpecSchema)
}

fn unresolved_errors(workspace: &Workspace) -> Vec<(u64, String)> {
    errors_of(workspace, Rule::SpecUnresolvedRef)
}

fn write_extern(id: &str) -> String {
    format!("; `{id}` is declared with `ael.Extern`: write `ref.Extern(\"{id}\")`")
}

fn write_component(id: &str) -> String {
    format!("; `{id}` is declared with `ael.Component`: write `ref.Component(\"{id}\")`")
}

fn dependencies(graph: &Graph, id: &str) -> serde_json::Value {
    let key: EntityKey = format!("component.{id}").parse().unwrap();
    serde_json::to_value(graph.entities[&key].as_component().unwrap()).unwrap()
}

#[test]
fn extern_references_carry_edge_arguments_and_compile_to_extern_references() {
    let workspace = compile(
        r#"ael.Component("api") {
    title = "API", statement = "Serves requests."
    uses = [ref.Extern("etcd", purpose = "Stores cluster objects."), ref.Extern("s3")]
    forbids = [ref.Component("wal", reason = "Local."), ref.Extern(id = "kafka", per = ref.Requirement("durable"))]
}
ael.Extern("kafka") { title = "Kafka", statement = "Streams events." }
ext.Vendor("gcs") { title = "GCS", statement = "Stores blobs.", replaced_by = ref.Extern("s3") }
ael.Flow("sync") {
    title = "Sync", statement = "Copies objects."
    steps = [ael.Step {action = "Handles incoming sync."}, ael.Step {run = ref.Extern("etcd")}, ael.Step { run = ref.Extern("s3"), action = "Stores the copy." }]
}
ael.Invariant("stored") {
    title = "Stored", statement = "Objects reach etcd.", scope = [ref.Extern("etcd"), ref.Component("api")]
}
"#,
        "",
    );
    assert_eq!(schema_errors(&workspace), []);
    assert_eq!(unresolved_errors(&workspace), []);
    let api = dependencies(&workspace.graph, "api");
    assert_eq!(
        api["uses"],
        serde_json::json!([
            { "kind": "extern", "id": "etcd", "purpose": "Stores cluster objects." },
            { "kind": "extern", "id": "s3" },
        ])
    );
    assert_eq!(
        api["forbids"],
        serde_json::json!([
            { "kind": "component", "id": "wal", "reason": "Local." },
            { "kind": "extern", "id": "kafka", "per": { "kind": "requirement", "id": "durable" } },
        ])
    );
    let extern_count = workspace
        .graph
        .entities
        .values()
        .filter(|e| e.as_extern().is_some())
        .count();
    assert_eq!(extern_count, 4);
    let graph =
        serde_json::to_string(&workspace.graph.entities.values().collect::<Vec<_>>()).unwrap();
    assert!(!graph.contains("\"external\""), "{graph}");
}

#[test]
fn the_wrong_constructor_fails_with_hint_at_the_authored_line() {
    let workspace = compile(
        r#"_shared = [
    ref.Component("s3")
]
ael.Component("api") {
    title = "API", statement = "Serves requests."
    parent = ref.Component("etcd")
    uses = [
        ref.Component("etcd", purpose = "Stores cluster objects.")
        ref.Extern(
            "wal"
        )
    ] + _shared
    forbids = [ref.Component("unknown")]
}
ael.Operation("put") {
    owner = ref.Component("etcd"), title = "Put", statement = "Stores an object."
}
ael.Invariant("stored") {
    title = "Stored", statement = "Objects reach etcd.", scope = [ref.Component("etcd")]
}
ael.Flow("sync") {
    title = "Sync", statement = "Copies objects."
    steps = [ael.Step {run = ref.Operation("put")}]
}
"#,
        "",
    );
    assert_eq!(schema_errors(&workspace), []);
    let component_only = |field: &str| {
        format!(
            "; `etcd` is declared with `ael.Extern`, and `{field}` accepts only an `ael.Component`"
        )
    };
    let errors = unresolved_errors(&workspace);
    let expected: Vec<(u64, String)> = vec![
        (2, write_extern("s3")),
        (6, component_only("parent")),
        (8, write_extern("etcd")),
        (10, write_component("wal")),
        (
            13,
            "component.api references unresolved target component.unknown in `forbids`".to_owned(),
        ),
        (16, component_only("owner")),
        (19, write_extern("etcd")),
    ];
    assert_eq!(errors.len(), expected.len(), "{errors:?}");
    for ((line, msg), (exp_line, exp_needle)) in errors.iter().zip(&expected) {
        assert_eq!(line, exp_line, "{msg}");
        assert!(
            msg.contains(exp_needle),
            "expected `{exp_needle}` in `{msg}`"
        );
    }
    assert!(
        !errors[4].1.contains("ael.Extern"),
        "unknown component should not emit an extern hint: {}",
        errors[4].1
    );
}

#[test]
fn the_wrong_constructor_in_a_change_fails_with_hint_at_the_authored_line() {
    let workspace = compile(
        "",
        r#"import ael.change
import ael.ref as r

change.Change("retire") {
    title = "Retire etcd", statement = "Move off etcd.", rationale = "Unused."
    deprecates = [r.Component("etcd")]
    waivers = [change.Waiver {
        rule = "arch/forbidden-dep", reason = "Migrating.", scope = [r.Extern("etcd"), r.Component("wal")]
    }]
}
"#,
    );
    let errors: Vec<_> = workspace
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecUnresolvedRef)
        .map(|d| (d.loc.as_ref().unwrap().line, d.message.clone()))
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, 6);
    assert!(
        errors[0].1.contains(&write_extern("etcd")),
        "{}",
        errors[0].1
    );
    assert_eq!(workspace.active_changes.len(), 1);
}

#[test]
fn an_extern_does_not_fit_where_a_component_is_required() {
    for (body, message) in [
        (
            "ael.Component(\"api\") {\n    title = \"API\", statement = \"Serves.\"\n    parent = ref.Extern(\"etcd\")\n}\n",
            "expected ComponentRef, got ExternRef",
        ),
        (
            "ael.Operation(\"put\") {\n    title = \"Put\", statement = \"Stores.\"\n    owner = ref.Extern(\"etcd\")\n}\n",
            "expected ComponentRef, got ExternRef",
        ),
        (
            "ael.State(\"objects\") {\n    title = \"Objects\", statement = \"Stored.\", guarantees = {durability = \"Kept.\", isolation = \"Whole.\"}\n    owner = ref.Extern(\"etcd\")\n}\n",
            "expected ComponentRef, got ExternRef",
        ),
        (
            "ael.Flow(\"sync\") {\n    title = \"Sync\", statement = \"Copies.\"\n    triggered_by = [ref.Component(\"wal\")]\n    steps = [ael.Step {action = \"Copies.\"}]\n}\n",
            "expected [OperationRef | StateRef | ExternRef], got [ComponentRef]",
        ),
    ] {
        let errors = schema_errors(&compile(body, ""));
        assert!(
            matches!(errors.as_slice(), [(3, text)] if text.contains(message)),
            "{body}: {errors:?}"
        );
    }
}

#[test]
fn lowercase_constructors_are_gone() {
    for (constructor, replacement) in [
        ("requirement", "Requirement"),
        ("invariant", "Invariant"),
        ("component", "Component"),
        ("extern", "Extern"),
        ("interface", "Interface"),
        ("flow", "Flow"),
        ("decision", "Decision"),
        ("tradeoff", "Tradeoff"),
        ("assumption", "Assumption"),
        ("phase", "Phase"),
    ] {
        let errors = schema_errors(&compile(
            &format!("\ntarget = ref.{constructor}(\"wal\")\n"),
            "",
        ));
        assert_eq!(
            errors,
            [(
                2,
                format!(
                    "attribute '{constructor}' not found in 'module 'ael.ref''; use `ref.{replacement}(...)` instead"
                )
            )],
        );
    }
}

#[test]
fn a_component_in_triggered_by_names_the_accepted_schemas() {
    let workspace = compile(
        r#"ael.Flow("sync") {
    title = "Sync", statement = "Copies objects."
    triggered_by = [ref.Extern("wal")]
    steps = [ael.Step {action = "Copies objects."}]
}
"#,
        "",
    );
    let errors = unresolved_errors(&workspace);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, 3);
    assert!(
        errors[0].1.contains(
            "; `wal` is declared with `ael.Component`, and `triggered_by` accepts only an `ael.Operation`, `ael.State`, or `ael.Extern`"
        ),
        "{}",
        errors[0].1
    );
}

#[test]
fn dead_code_extern_ref_mismatches_do_not_emit_diagnostics() {
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", KCL_MOD);
    repo.write(".ael/ext/vendor.k", VENDOR);
    repo.write(
        ".ael/ext/unused.k",
        "import ael.ref\n_dead = ref.Component(\"etcd\")\n",
    );
    repo.write(
        ".ael/system.k",
        &format!(
            "{PREAMBLE}if False:\n    _branch = ref.Component(\"etcd\")\n_unused_fn = lambda _unused: str -> ael.ComponentRef {{ ref.Component(\"etcd\") }}\n"
        ),
    );
    let ws = load_workspace(repo.root()).expect("workspace loads");
    assert!(!ws.graph.has_errors(), "{:?}", ws.graph.diagnostics);
}
