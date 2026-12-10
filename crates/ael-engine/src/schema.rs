//! Derived JSON Schemas for agent-facing DTOs.
//!
//! Every schema in this module comes from `#[derive(schemars::JsonSchema)]` on the DTO we
//! actually serialize. There are no hand-written schema definitions: a type that needs a
//! restricted wire shape gets a dedicated wrapper DTO instead. The guardrail test at the bottom
//! of this module enforces that invariant across the workspace.

use serde::{Deserialize, Serialize};

/// JSON Schema dialect emitted by every schema in the [`schema_registry`].
pub const SCHEMA_DIALECT: &str = schemars::consts::meta_schemas::DRAFT2020_12;

/// Self-describing index of every schema available from [`schema_registry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SchemaIndex {
    /// JSON Schema dialect the listed schemas conform to.
    pub dialect: String,
    /// One entry per registered schema, in registry order.
    pub schemas: Vec<SchemaSummary>,
}

/// One registered schema: its DTO name and the CLI command that prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SchemaSummary {
    /// DTO type name, as accepted by [`schema_by_name`].
    pub name: String,
    /// CLI invocation that prints this schema.
    pub cli_command: String,
}

impl SchemaIndex {
    /// Build the index describing every entry currently in the registry.
    #[must_use]
    pub fn from_registry() -> Self {
        Self {
            dialect: SCHEMA_DIALECT.to_string(),
            schemas: schema_registry()
                .iter()
                .map(|entry| SchemaSummary {
                    name: entry.name.to_string(),
                    cli_command: entry.cli_command.to_string(),
                })
                .collect(),
        }
    }
}

/// One derivable agent-facing schema in the AEL registry.
pub struct SchemaEntry {
    /// DTO type name, e.g. `"SchemaIndex"`.
    pub name: &'static str,
    /// CLI invocation that prints the schema, e.g. `"ael doc schema SchemaIndex"`.
    pub cli_command: &'static str,
    /// Generates the schema document for this DTO.
    pub generate: fn() -> serde_json::Value,
}

/// Workspace IDs available through the Workbench API, with `self` first when present.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct WorkspacesReport {
    pub workspaces: Vec<String>,
}

/// An entity context paired with the Markdown `ael inspect` prints for it.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderedContext {
    pub envelope: crate::ContextEnvelope,
    pub markdown: String,
}

/// A revision diff paired with the Markdown `ael diff` prints for it.
#[derive(Debug, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderedDiff {
    pub report: crate::DiffReport,
    pub markdown: String,
}

/// Every schema AEL exposes to agents, in stable name order.
const ENTRIES: &[SchemaEntry] = &[
    SchemaEntry {
        name: "AgentDiagnostic",
        cli_command: "ael check --ndjson",
        generate: || json_schema_for::<ael_model::AgentDiagnostic>(),
    },
    SchemaEntry {
        name: "CheckReport",
        cli_command: "ael check --json",
        generate: || json_schema_for::<crate::CheckReport>(),
    },
    SchemaEntry {
        name: "ContextEnvelope",
        cli_command: "ael inspect ENTITY --json",
        generate: || json_schema_for::<crate::ContextEnvelope>(),
    },
    SchemaEntry {
        name: "DiffReport",
        cli_command: "ael diff --json",
        generate: || json_schema_for::<crate::DiffReport>(),
    },
    SchemaEntry {
        name: "DocReport",
        cli_command: "ael doc --json",
        generate: || json_schema_for::<crate::DocReport>(),
    },
    SchemaEntry {
        name: "EditContractBatch",
        cli_command: "ael contract FILE --json",
        generate: || json_schema_for::<crate::contract::EditContractBatch>(),
    },
    SchemaEntry {
        name: "GitRevisions",
        cli_command: "GET /api/w/WORKSPACE/revisions",
        generate: || json_schema_for::<crate::git::GitRevisions>(),
    },
    SchemaEntry {
        name: "GitState",
        cli_command: "GET /api/w/WORKSPACE/git",
        generate: || json_schema_for::<crate::GitState>(),
    },
    SchemaEntry {
        name: "HistoryBatch",
        cli_command: "ael history ENTITY --json",
        generate: || json_schema_for::<crate::history::HistoryBatch>(),
    },
    SchemaEntry {
        name: "HistoryReport",
        cli_command: "GET /api/w/WORKSPACE/history/ENTITY",
        generate: || json_schema_for::<crate::HistoryReport>(),
    },
    SchemaEntry {
        name: "MapReport",
        cli_command: "ael map --json",
        generate: || json_schema_for::<crate::MapReport>(),
    },
    SchemaEntry {
        name: "ReconcileReport",
        cli_command: "ael reconcile --json",
        generate: || json_schema_for::<crate::ReconcileReport>(),
    },
    SchemaEntry {
        name: "RenderedContext",
        cli_command: "GET /api/w/WORKSPACE/context/ENTITY?format=markdown",
        generate: || json_schema_for::<RenderedContext>(),
    },
    SchemaEntry {
        name: "RenderedDiff",
        cli_command: "GET /api/w/WORKSPACE/diff?format=markdown",
        generate: || json_schema_for::<RenderedDiff>(),
    },
    SchemaEntry {
        name: "RepoScan",
        cli_command: "ael scan --json",
        generate: || json_schema_for::<crate::scan::RepoScan>(),
    },
    SchemaEntry {
        name: "SchemaIndex",
        cli_command: "ael schema --list --json",
        generate: || json_schema_for::<SchemaIndex>(),
    },
    SchemaEntry {
        name: "ShowReport",
        cli_command: "ael inspect --all --json",
        generate: || json_schema_for::<crate::ShowReport>(),
    },
    SchemaEntry {
        name: "SourceSlice",
        cli_command: "GET /api/w/WORKSPACE/source?file=FILE&start=START&end=END",
        generate: || json_schema_for::<crate::SourceSlice>(),
    },
    SchemaEntry {
        name: "SpecMutationOutcome",
        cli_command: "MCP ael_write_spec, ael_delete_spec",
        generate: || json_schema_for::<crate::SpecMutationOutcome>(),
    },
    SchemaEntry {
        name: "WorkspacesReport",
        cli_command: "GET /api/workspaces",
        generate: || json_schema_for::<WorkspacesReport>(),
    },
];

/// All registered schemas.
#[must_use]
pub fn schema_registry() -> &'static [SchemaEntry] {
    ENTRIES
}

/// Generate the schema registered under `name`, if any.
#[must_use]
pub fn schema_by_name(name: &str) -> Option<serde_json::Value> {
    schema_registry()
        .iter()
        .find(|entry| entry.name == name)
        .map(|entry| (entry.generate)())
}

/// Generate the Draft 2020-12 schema describing how `T` serializes.
///
/// Object schemas reject extra properties unless the derived schema supplies a property map.
/// Composite objects close after their branches have evaluated all shared properties.
/// Integer formats carry explicit bounds for validators that treat formats as annotations.
#[must_use]
pub fn json_schema_for<T: schemars::JsonSchema>() -> serde_json::Value {
    let mut schema = schemars::generate::SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    constrain_wire_schemas(&mut schema, true);
    schema
}

fn constrain_wire_schemas(value: &mut serde_json::Value, close_here: bool) {
    match value {
        serde_json::Value::Object(map) => {
            bound_integer_schema(map);
            if close_here && declares_type(map, "object") {
                let composite = map.keys().any(|key| is_composition(key));
                if composite
                    && map
                        .get("additionalProperties")
                        .is_none_or(|value| value == false)
                {
                    map.remove("additionalProperties");
                    map.entry("unevaluatedProperties")
                        .or_insert(serde_json::Value::Bool(false));
                } else if !map.contains_key("unevaluatedProperties") {
                    map.entry("additionalProperties")
                        .or_insert(serde_json::Value::Bool(false));
                }
            }

            // Composed branches describe the same instance and may see its other properties.
            let close_branches = close_here && !map.contains_key("unevaluatedProperties");
            for (key, nested) in map {
                constrain_wire_schemas(nested, !is_composition(key) || close_branches);
            }
        }
        serde_json::Value::Array(items) => {
            for nested in items {
                constrain_wire_schemas(nested, close_here);
            }
        }
        _ => {}
    }
}

fn bound_integer_schema(map: &mut serde_json::Map<String, serde_json::Value>) {
    if !declares_type(map, "integer") {
        return;
    }

    let maximum = match map.get("format").and_then(serde_json::Value::as_str) {
        Some("uint") => serde_json::Value::from(usize::MAX),
        Some("uint64") => serde_json::Value::from(u64::MAX),
        Some("uint32") => serde_json::Value::from(u32::MAX),
        Some("int64") => {
            map.entry("minimum").or_insert_with(|| i64::MIN.into());
            serde_json::Value::from(i64::MAX)
        }
        _ => return,
    };
    map.entry("maximum").or_insert(maximum);
}

fn is_composition(keyword: &str) -> bool {
    matches!(keyword, "oneOf" | "anyOf" | "allOf")
}

fn declares_type(map: &serde_json::Map<String, serde_json::Value>, expected: &str) -> bool {
    match map.get("type") {
        Some(serde_json::Value::String(ty)) => ty == expected,
        Some(serde_json::Value::Array(tys)) => tys.iter().any(|ty| ty.as_str() == Some(expected)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Collect JSON pointers to object schemas that are still open.
    fn open_object_schemas(
        value: &serde_json::Value,
        pointer: &str,
        must_close: bool,
        open: &mut Vec<String>,
    ) {
        match value {
            serde_json::Value::Object(map) => {
                let closed_here = map.contains_key("additionalProperties")
                    || map.contains_key("unevaluatedProperties");
                if must_close && declares_type(map, "object") && !closed_here {
                    open.push(pointer.to_owned());
                }
                let close_branches = must_close && !map.contains_key("unevaluatedProperties");
                for (key, nested) in map {
                    open_object_schemas(
                        nested,
                        &format!("{pointer}/{key}"),
                        !is_composition(key) || close_branches,
                        open,
                    );
                }
            }
            serde_json::Value::Array(items) => {
                for (idx, nested) in items.iter().enumerate() {
                    open_object_schemas(nested, &format!("{pointer}/{idx}"), must_close, open);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn schema_index_is_a_closed_draft_2020_12_schema() {
        let schema = json_schema_for::<SchemaIndex>();

        assert_eq!(
            schema.get("$schema").and_then(|v| v.as_str()),
            Some(SCHEMA_DIALECT),
            "root schema must declare the Draft 2020-12 dialect: {schema}"
        );
        assert_eq!(
            schema.get("type").and_then(|v| v.as_str()),
            Some("object"),
            "root schema must be an object schema: {schema}"
        );

        let mut open = Vec::new();
        open_object_schemas(&schema, "#", true, &mut open);
        assert!(
            open.is_empty(),
            "object schemas left open (missing additionalProperties: false): {open:?}"
        );
    }

    #[test]
    fn registry_exposes_all_registered_schemas_as_closed_objects() {
        let entry = schema_registry()
            .iter()
            .find(|entry| entry.name == "SchemaIndex")
            .expect("SchemaIndex is registered");
        assert_eq!(entry.cli_command, "ael schema --list --json");

        let by_name = schema_by_name("SchemaIndex").expect("SchemaIndex resolves");
        assert_eq!(by_name, json_schema_for::<SchemaIndex>());
        assert!(schema_by_name("NoSuchDto").is_none());

        for entry in schema_registry() {
            let schema = (entry.generate)();
            assert_eq!(
                schema.get("$schema").and_then(|v| v.as_str()),
                Some(SCHEMA_DIALECT),
                "schema {} must declare Draft 2020-12",
                entry.name
            );
            let mut open = Vec::new();
            open_object_schemas(&schema, "#", true, &mut open);
            assert!(
                open.is_empty(),
                "schema {} has open objects: {open:?}",
                entry.name
            );
        }

        let index = SchemaIndex::from_registry();
        assert_eq!(index.dialect, SCHEMA_DIALECT);
        assert_eq!(
            index
                .schemas
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            [
                "AgentDiagnostic",
                "CheckReport",
                "ContextEnvelope",
                "DiffReport",
                "DocReport",
                "EditContractBatch",
                "GitRevisions",
                "GitState",
                "HistoryBatch",
                "HistoryReport",
                "MapReport",
                "ReconcileReport",
                "RenderedContext",
                "RenderedDiff",
                "RepoScan",
                "SchemaIndex",
                "ShowReport",
                "SourceSlice",
                "SpecMutationOutcome",
                "WorkspacesReport",
            ]
        );
    }

    // Check the structural keywords used by the Workbench reports, including tagged variants.
    fn matches_report_shape(
        document: &serde_json::Value,
        schema: &serde_json::Value,
        wire: &serde_json::Value,
    ) -> bool {
        if let Some(accept) = schema.as_bool() {
            return accept;
        }
        let matches = |subschema| matches_report_shape(document, subschema, wire);
        if let Some(reference) = schema["$ref"].as_str() {
            return matches(
                document
                    .pointer(reference.strip_prefix('#').unwrap())
                    .unwrap(),
            );
        }
        if let Some(options) = schema["anyOf"].as_array() {
            return options.iter().any(matches);
        }
        if let Some(options) = schema["oneOf"].as_array() {
            return options.iter().filter(|option| matches(option)).count() == 1;
        }
        if let Some(constant) = schema.get("const") {
            return constant == wire;
        }
        if let Some(values) = schema["enum"].as_array() {
            return values.contains(wire);
        }
        let type_matches = |kind: &serde_json::Value| match kind.as_str().unwrap() {
            "object" => wire.as_object().is_some_and(|object| {
                schema["required"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .all(|field| object.contains_key(field.as_str().unwrap()))
                    && object.iter().all(|(field, value)| {
                        let property_schema = schema["properties"]
                            .get(field)
                            .unwrap_or(&schema["additionalProperties"]);
                        matches_report_shape(document, property_schema, value)
                    })
            }),
            "array" => wire.as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|item| matches_report_shape(document, &schema["items"], item))
            }),
            "string" => wire.is_string(),
            "boolean" => wire.is_boolean(),
            "null" => wire.is_null(),
            "integer" => wire.is_i64() || wire.is_u64(),
            "number" => wire.is_number(),
            other => panic!("unexpected schema type {other}"),
        };
        match &schema["type"] {
            serde_json::Value::Array(types) => types.iter().any(type_matches),
            kind => type_matches(kind),
        }
    }

    fn assert_report_schema(name: &str, report: impl Serialize) {
        let schema = schema_by_name(name).unwrap();
        let mut wire = serde_json::to_value(report).unwrap();
        assert!(
            matches_report_shape(&schema, &schema, &wire),
            "{name}: {wire}"
        );
        wire["extra_key"] = true.into();
        assert!(
            !matches_report_shape(&schema, &schema, &wire),
            "{name}: {wire}"
        );
    }

    #[test]
    fn schemas_match_live_workbench_reports() {
        use ael_model::EntityKind;
        use ael_testkit::TestRepo;

        use crate::{ContextOptions, DiffTarget, Engine, EngineConfig, GitRev, ShowQuery};

        let mut repo = TestRepo::new();
        repo.with_kcl_mod("repo", &[])
            .spec(
                "system.k",
                r#"import ael
import ael.impl
import ael.ref

ael.Component("store") {
    title = "Fixture", statement = "Stores records."
}

impl.Bind(ref.component("store")) {
    owns = [impl.glob("src/lib.rs")]
    code = [impl.symbol("store", file = "src/lib.rs")]
}
"#,
            )
            .write(
                "src/lib.rs",
                "pub fn store() {}
",
            );
        let base = GitRev::parse(repo.commit("add store")).unwrap();
        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

        for query in [ShowQuery::All, ShowQuery::ByKind(EntityKind::Component)] {
            assert_report_schema("ShowReport", engine.show(&query).unwrap());
        }
        assert_report_schema("MapReport", engine.map().unwrap());
        let target = "component.store";
        assert_report_schema("HistoryReport", engine.history(target, 1).unwrap());
        assert_report_schema(
            "HistoryBatch",
            engine
                .history_batch(&[target.to_owned(), "nope".to_owned()], 1)
                .unwrap(),
        );
        assert_report_schema(
            "EditContractBatch",
            engine.edit_contracts(&["src/lib.rs".to_owned()]).unwrap(),
        );
        let context = engine
            .context(&[target.to_owned()], &ContextOptions::default())
            .unwrap();
        assert_eq!(context.impl_bindings.values().next().unwrap().code.len(), 1);
        assert_report_schema("ContextEnvelope", context);
        assert_report_schema(
            "DiffReport",
            engine
                .diff(&base, &DiffTarget::Revision(base.clone()))
                .unwrap(),
        );
        assert_report_schema("GitState", engine.git_state());
        assert_report_schema(
            "SourceSlice",
            engine.read_source_slice("src/lib.rs", 1, 1).unwrap(),
        );
        assert_report_schema(
            "WorkspacesReport",
            WorkspacesReport {
                workspaces: vec!["self".to_owned()],
            },
        );
    }

    #[test]
    fn doc_report_schema_matches_ael_doc_json() {
        for topics in [
            vec!["rules".to_owned()],
            vec!["impl.Bind".to_owned()],
            vec![],
        ] {
            assert_report_schema(
                "DocReport",
                crate::doc_reference(&topics, true).expect("doc report"),
            );
        }
    }

    #[test]
    fn spec_mutation_outcome_schema_matches_every_status() {
        use crate::SpecMutationOutcome;

        let path = "storage/journal.k".to_owned();
        for outcome in [
            SpecMutationOutcome::Written {
                path: path.clone(),
                bytes: 12,
            },
            SpecMutationOutcome::Deleted { path },
        ] {
            assert_report_schema("SpecMutationOutcome", outcome);
        }
    }

    #[test]
    fn agent_diagnostic_schema_says_which_decisions_govern() {
        let schema = schema_by_name("AgentDiagnostic").expect("AgentDiagnostic");
        let description = schema["properties"]["governing_decisions"]["description"]
            .as_str()
            .expect("governing_decisions description");
        assert!(
            description.contains("usually those that govern its entity"),
            "{description}"
        );
    }

    #[test]
    fn schema_registry_exposes_repo_scan() {
        let entry = schema_registry()
            .iter()
            .find(|entry| entry.name == "RepoScan")
            .unwrap();
        assert_eq!(entry.cli_command, "ael scan --json");
        let schema = schema_by_name("RepoScan").unwrap();
        let mut index = ael_ast::SymbolIndex::default();
        index.insert("src/caller.ts", "export function caller() {}");
        let scan = crate::scan::RepoScan::from_index(&index);
        let wire = serde_json::to_value(scan).unwrap();
        let properties = schema["properties"].as_object().unwrap();
        assert_eq!(schema["additionalProperties"], false);
        assert!(
            wire.as_object()
                .unwrap()
                .keys()
                .all(|key| properties.contains_key(key))
        );
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .all(|field| wire.get(field.as_str().unwrap()).is_some())
        );
        assert_eq!(wire["groups"]["items"][0]["group"], "src");
    }

    #[test]
    fn schema_closes_flattened_enum_at_the_composite_object() {
        #[derive(Serialize, schemars::JsonSchema)]
        #[serde(tag = "status", rename_all = "snake_case")]
        enum Outcome {
            Success { result: String },
            Skipped,
        }

        #[derive(Serialize, schemars::JsonSchema)]
        struct Report {
            strict: bool,
            #[serde(flatten)]
            outcome: Outcome,
        }

        let schema = json_schema_for::<Report>();
        assert_eq!(schema["unevaluatedProperties"], false);
        assert!(schema.get("additionalProperties").is_none());
        let outcomes = [
            Outcome::Success {
                result: "ok".to_owned(),
            },
            Outcome::Skipped,
        ];
        for (branch, outcome) in schema["oneOf"].as_array().unwrap().iter().zip(outcomes) {
            assert!(branch.get("additionalProperties").is_none());
            let wire = serde_json::to_value(Report {
                strict: true,
                outcome,
            })
            .unwrap();
            let shared = schema["properties"].as_object().unwrap();
            let fields = branch["properties"].as_object().unwrap();
            assert!(
                wire.as_object()
                    .unwrap()
                    .keys()
                    .all(|key| shared.contains_key(key) || fields.contains_key(key))
            );
        }
    }

    #[test]
    fn schema_guard_rejects_multiline_generic_impls() {
        assert!(has_manual_schema_impl(
            "impl<T>\n schemars::JsonSchema for Foo<T> {}"
        ));
        assert!(has_manual_schema_impl(
            "impl JsonSchema /* trait */ for Foo {}"
        ));
        assert!(!has_manual_schema_impl(
            r##"
            // impl JsonSchema for Foo {}
            /* impl schemars::JsonSchema for Foo {} */
            const SAMPLE: &str = r#"impl JsonSchema for Foo {}"#;
            #[derive(schemars::JsonSchema)]
            struct Foo;
        "##
        ));
    }

    fn has_manual_schema_impl(source: &str) -> bool {
        use ael_ast::langs::{LanguageSpec, RustLang};
        use std::path::Path;

        let language = RustLang.ts_language(Path::new("source.rs"));
        let tree = ael_ast::query::parse_tree(&language, source).expect("Rust parser");
        let mut pending = vec![tree.root_node()];
        while let Some(node) = pending.pop() {
            if node.kind() == "impl_item"
                && let Some(trait_node) = node.child_by_field_name("trait")
            {
                let path = trait_node.child_by_field_name("type").unwrap_or(trait_node);
                let name = path.child_by_field_name("name").unwrap_or(path);
                if &source[name.byte_range()] == "JsonSchema" {
                    return true;
                }
            }
            let mut cursor = node.walk();
            pending.extend(node.named_children(&mut cursor));
        }
        false
    }

    #[test]
    fn workspace_sources_contain_no_hand_written_schema_impls() {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(std::path::Path::parent)
            .expect("crate manifest lives in <workspace>/crates/<crate>")
            .to_path_buf();
        let crates_dir = workspace.join("crates");
        let mut offenders = Vec::new();
        for entry in walkdir::WalkDir::new(&crates_dir) {
            let entry = entry.expect("workspace crates tree is readable");
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(std::ffi::OsStr::to_str) != Some("rs") {
                continue;
            }
            let Ok(rel) = path.strip_prefix(&crates_dir) else {
                continue;
            };
            let mut components = rel.components();
            let _crate = components.next();
            if components.next().map(std::path::Component::as_os_str) != Some("src".as_ref()) {
                continue;
            }
            let source = std::fs::read_to_string(path).expect("rust source is utf-8");
            if has_manual_schema_impl(&source) {
                offenders.push(rel.display().to_string());
            }
        }

        assert!(
            offenders.is_empty(),
            "hand-written JSON Schema impls are forbidden; derive schemars::JsonSchema instead: {offenders:?}"
        );
    }
}
