//! Schema-first pipeline tests: `schema/**/*.k` → JSON Schema → `ael-model`, and the effective
//! Draft 2020-12 pack schemas a compiled workspace exports to the engine and the Workbench.

use std::fs;
use std::path::PathBuf;

use ael_kcl::{JsonSchemaDialect, extract_ontology_json_schema, load_workspace_from_ael_dir};
use ael_model::{EntityKind, Severity};
use ael_testkit::TestRepo;
use serde_json::json;

fn ontology_schema_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ael-model/schema/ontology.schema.json")
}

/// The committed Draft-07 snapshot must be byte-identical to what `schema/**/*.k` produces today.
///
/// `ael-model/build.rs` feeds this file to `typify`, so a stale snapshot silently ships stale Rust
/// enums. Regenerate it with `UPDATE_ONTOLOGY_SCHEMA=1 cargo gc test -p ael-kcl ontology_schema`.
#[test]
fn ontology_json_schema_snapshot_matches_ontology_kcl_sources() {
    let generated = extract_ontology_json_schema(JsonSchemaDialect::Draft07)
        .expect("extract ontology JSON Schema");
    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&generated).expect("serialize ontology JSON Schema")
    );

    let path = ontology_schema_path();
    if std::env::var("UPDATE_ONTOLOGY_SCHEMA").as_deref() == Ok("1") {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create schema dir");
        }
        fs::write(&path, &rendered).expect("write ontology schema snapshot");
        return;
    }

    let on_disk = fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "missing {}: {error}\nregenerate with UPDATE_ONTOLOGY_SCHEMA=1",
            path.display()
        )
    });
    assert_eq!(
        on_disk,
        rendered,
        "{} is stale: regenerate with UPDATE_ONTOLOGY_SCHEMA=1 cargo gc test -p ael-kcl \
         ontology_schema",
        path.display()
    );
}

/// The Draft-07 snapshot must keep every ontology vocabulary closed so `typify` can generate the
/// Rust enums, and every core entity schema must stay addressable by name.
#[test]
fn ontology_json_schema_covers_every_core_schema_and_vocabulary() {
    let generated = extract_ontology_json_schema(JsonSchemaDialect::Draft07).expect("draft07");
    let defs = generated["definitions"]
        .as_object()
        .expect("draft-07 definitions");

    for kind in EntityKind::ALL {
        assert!(
            defs.contains_key(kind.kcl_schema()),
            "ontology JSON Schema must define schema `{}`",
            kind.kcl_schema()
        );
    }
    for vocabulary in [
        "EntityKind",
        "Visibility",
        "Privilege",
        "DataIntegrity",
        "Confidentiality",
        "Mechanism",
        "StateForm",
        "Persistence",
        "StateAccess",
        "ConcurrencyModel",
        "WorkPriority",
        "WorkStatus",
        "WorkItemKind",
        "Effect",
        "FlowMode",
        "ConfigTiming",
        "ConstraintCategory",
        "InvariantCategory",
        "BoundOp",
        "TradeoffDirection",
        "AssumptionStatus",
    ] {
        assert!(
            defs[vocabulary].get("enum").is_some(),
            "`{vocabulary}` must stay a closed JSON Schema enum, found {}",
            defs[vocabulary]
        );
    }
}

const EXT_WORK_KCL: &str = "\
import packs.work as work

# Repo-local additive extension of `work.WorkItemKind`.
type AelWorkKind = work.WorkItemKind | \"eval\"

# Subsystem tag for backlog items.
type AelWorkArea = \"model\" | \"kcl\" | \"engine\"

schema WorkItem[slug: str](work.Item):
    \"\"\"Repo-local `work.Item` subclass narrowing `kind`, `priority`, and `status`.\"\"\"
    id = slug
    kind: AelWorkKind
    priority: work.WorkPriority
    status: work.WorkStatus = \"proposed\"
    area?: AelWorkArea
";

/// A compiled workspace must export effective pack schemas that keep vocabulary variants no record
/// currently uses (narrowed unions are static, not derived from data).
#[test]
fn workspace_pack_schemas_narrow_ext_vocabularies_without_losing_variants() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("pack_schema_ext", &["work"])
        .spec("ext/work.k", EXT_WORK_KCL)
        .spec(
            "work/items.k",
            "import ael.ref\nimport ext\nimport packs.work as work\n\n\
             ext.WorkItem(\"ready_item\") {\n    \
                 title = \"Ready item\",\n    \
                 statement = \"Exercises the narrowed work item schema.\",\n    \
                 kind = \"eval\",\n    \
                 priority = \"p1\",\n    \
                 status = \"ready\",\n    \
                 area = \"kcl\",\n    \
                 targets = [ref.component(\"worker\")]\n\
             }\n",
        )
        .spec(
            "system.k",
            "import ael\nimport ael.impl\nimport ael.ref\nimport packs.work as work\n\n\
             ael.Component(\"worker\") {\n    \
                 title = \"Worker\",\n    \
                 statement = \"Runs background jobs for the fixture repository.\"\n\
             }\n\n\
             impl.Bind(ref.component(\"worker\")) { owns = [impl.glob(\"src/**\")] }\n\
             work.Milestone(\"horizon\") {\n    \
                 title = \"Horizon\",\n    \
                 statement = \"Groups the fixture work items.\"\n\
             }\n",
        );
    repo.write("src/lib.rs", "pub fn worker() {}\n");

    let workspace = load_workspace_from_ael_dir(&repo.path(".ael")).expect("compile workspace");
    assert!(
        !workspace
            .graph
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error),
        "unexpected compile errors: {:?}",
        workspace.graph.diagnostics
    );

    let schemas = &workspace.graph.pack_schemas;
    let item = schemas
        .get("ext.WorkItem")
        .expect("`ext.WorkItem` must be exported");
    assert_eq!(item["x-ael-base-schema"], json!("work.Item"));
    assert_eq!(item["x-ael-pack"], json!("work"));
    assert_eq!(item["x-ael-kcl-schema"], json!("ext.WorkItem"));
    assert_eq!(
        item["properties"]["status"]["enum"],
        json!([
            "proposed",
            "ready",
            "in_progress",
            "blocked",
            "deferred",
            "done"
        ]),
        "a status no record uses yet must still appear in the effective schema"
    );
    assert_eq!(
        item["properties"]["kind"]["enum"],
        json!(["bug", "feature", "chore", "research", "eval"])
    );
    assert_eq!(
        item["properties"]["priority"]["enum"],
        json!(["p0", "p1", "p2", "p3"])
    );
    assert_eq!(
        item["properties"]["area"]["enum"],
        json!(["model", "kcl", "engine"])
    );
    assert_eq!(
        item["x-ael-field-order"],
        json!([
            "id",
            "title",
            "statement",
            "kind",
            "priority",
            "status",
            "milestone",
            "targets",
            "motivated_by",
            "depends_on",
            "observed",
            "plan",
            "acceptance",
            "revisit_when",
            "blocked_reason",
            "links",
            "area"
        ])
    );
    assert!(
        item["properties"]["title"]["description"].is_string(),
        "field comments must become descriptions"
    );
    let defs = item["$defs"].as_object().expect("$defs");
    assert!(defs.contains_key("Ref"), "typed refs must stay resolvable");
    assert_eq!(
        defs["ItemRef"]["x-ael-ref-kind"],
        json!("item"),
        "`work.ItemRef` must be marked as a link target"
    );

    // The base pack schema stays addressable so the Workbench can fall back to it.
    assert!(schemas.contains_key("work.Item"));
    assert!(schemas.contains_key("work.Milestone"));
    assert_eq!(
        schemas["work.Item"]["properties"]["kind"]["type"],
        json!("string"),
        "the base pack keeps `kind` open so repositories can replace it"
    );
}

/// Pack schemas must describe exactly the records the compiler produced.
#[test]
fn pack_schemas_track_enabled_packs_only() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("pack_schema_work_only", &["work"]);
    repo.spec(
        "system.k",
        "import ael\n\n\
         ael.Requirement(\"present\") {\n    \
             title = \"Present\",\n    \
             statement = \"Keeps the fixture workspace non-empty.\"\n\
         }\n",
    );

    let workspace = load_workspace_from_ael_dir(&repo.path(".ael")).expect("compile workspace");
    let keys: Vec<&str> = workspace
        .graph
        .pack_schemas
        .keys()
        .map(String::as_str)
        .collect();
    assert!(
        keys.iter().any(|key| key.starts_with("work.")),
        "enabled work pack must be exported, found {keys:?}"
    );
    assert!(
        !keys.iter().any(|key| key.starts_with("security.")),
        "disabled security pack must not be exported, found {keys:?}"
    );
    assert!(
        workspace.graph.pack_records.is_empty(),
        "no pack records were declared"
    );
}

/// A broken `.ael/ext/*.k` must stay a located diagnostic, never a hard compilation failure.
#[test]
fn broken_ext_file_keeps_compiling_and_still_exports_pack_schemas() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("pack_schema_broken_ext", &["work"])
        .spec(
            "ext/work.k",
            "import packs.work as work\n\nschema WorkItem[slug: str](work.Item):\n    id = slug\n",
        )
        .spec(
            "ext/broken.k",
            "import packs.work as work\n\nschema Narrow[slug: str](work.Item) {\n",
        )
        .spec(
            "system.k",
            "import ael\nimport ext\nimport packs.work as work\n\n\
             ext.WorkItem(\"item\") {\n    \
                 title = \"Item\",\n    \
                 statement = \"Exercises the narrowed work item schema.\",\n    \
                 kind = \"bug\",\n    \
                 priority = \"p0\"\n\
             }\n\n\
             work.Milestone(\"horizon\") {\n    \
                 title = \"Horizon\",\n    \
                 statement = \"Groups the fixture work items.\"\n\
             }\n",
        );

    let workspace = load_workspace_from_ael_dir(&repo.path(".ael")).expect("compile workspace");
    assert!(
        workspace
            .graph
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error),
        "the broken extension must be reported as an error diagnostic"
    );
    assert!(
        workspace.graph.pack_schemas.contains_key("ext.WorkItem"),
        "healthy extensions must still export their schemas, found {:?}",
        workspace.graph.pack_schemas.keys().collect::<Vec<_>>()
    );
}
