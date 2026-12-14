//! Pack-agnostic in-memory query engine over compiled [`Graph`] entities and [`PackRecord`]s.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::diagnostics::SourceLoc;
use crate::entity::{Entity, EntityKey, EntityKind};
use crate::graph::Graph;
use crate::pack::{PackRecord, RecordFields};

/// Comparison operator for `--where` predicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FilterOp {
    /// Exact scalar or ref-id equality (`field=value`).
    Eq,
    /// Inequality (`field!=value`); also matches when `field` is absent.
    Ne,
    /// List membership or substring containment (`field~=value`).
    Contains,
}

/// One parsed `--where <field><op><value>` predicate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WhereFilter {
    pub field: String,
    pub op: FilterOp,
    pub value: String,
}

/// Error returned when parsing a `--where` expression.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseWhereFilterError {
    #[error(
        "invalid filter `{0}`: expected `<field>=<val>`, `<field>!=<val>`, or `<field>~=<val>`"
    )]
    MissingOperator(String),
    #[error("invalid filter `{0}`: field name must be non-empty")]
    EmptyField(String),
}

impl FromStr for WhereFilter {
    type Err = ParseWhereFilterError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let parsed = if let Some((f, v)) = raw.split_once("~=") {
            Some((f, FilterOp::Contains, v))
        } else if let Some((f, v)) = raw.split_once("!=") {
            Some((f, FilterOp::Ne, v))
        } else {
            raw.split_once('=').map(|(f, v)| (f, FilterOp::Eq, v))
        };
        let Some((field, op, value)) = parsed else {
            return Err(ParseWhereFilterError::MissingOperator(raw.to_owned()));
        };
        let field = field.trim();
        if field.is_empty() {
            return Err(ParseWhereFilterError::EmptyField(raw.to_owned()));
        }
        Ok(Self {
            field: field.to_owned(),
            op,
            value: value.to_owned(),
        })
    }
}

/// Structured query specification evaluated in-memory against a compiled [`Graph`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QuerySpec {
    pub schema: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<WhereFilter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<EntityKey>,
}

/// Uniform query output record shared across core entities, built-in packs, and `.ael/ext/*.k`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QueryRecord {
    pub schema: String,
    pub base_schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refs: BTreeMap<String, Vec<EntityKey>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loc: Option<SourceLoc>,
}

impl QueryRecord {
    /// Convert a compiled [`PackRecord`] into a uniform [`QueryRecord`].
    #[must_use]
    pub fn from_pack_record(record: &PackRecord) -> Self {
        Self {
            schema: record.schema.clone(),
            base_schema: record.base_schema.clone(),
            id: record.id.clone(),
            refs: record.refs.clone(),
            fields: record.fields.clone(),
            loc: record.loc.clone(),
        }
    }

    /// Convert a compiled core [`Entity`] into a uniform [`QueryRecord`].
    #[must_use]
    pub fn from_entity(entity: &Entity) -> Self {
        let base_schema = entity.key.kind.kcl_schema().to_owned();
        let schema = entity
            .subtype
            .clone()
            .unwrap_or_else(|| base_schema.clone());
        let mut refs: BTreeMap<String, Vec<EntityKey>> = BTreeMap::new();
        for (rel, target) in entity.outgoing_refs() {
            let entry = refs.entry(rel.as_ref().to_owned()).or_default();
            if !entry.contains(&target) {
                entry.push(target);
            }
        }
        let fields: BTreeMap<String, Value> = entity
            .to_raw_map()
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .collect();
        Self {
            schema,
            base_schema,
            id: Some(entity.key.id.to_string()),
            refs,
            fields,
            loc: entity.loc.clone(),
        }
    }

    /// Construct a [`QueryRecord`] from an arbitrary JSON object returned by a compile-cached KCL
    /// `ael.View`, automatically extracting `ael.Ref` fields for `--target` filtering.
    #[must_use]
    pub fn from_view_value(view_name: &str, raw: serde_json::Map<String, Value>) -> Self {
        let RecordFields { id, refs, fields } = RecordFields::from_raw(raw);
        let base_schema = fields
            .get("kind")
            .and_then(Value::as_str)
            .and_then(|k| EntityKind::from_str(k).ok())
            .map_or_else(
                || format!("view:{view_name}"),
                |k| k.kcl_schema().to_owned(),
            );
        let schema = fields
            .get("subtype")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map_or_else(|| base_schema.clone(), ToOwned::to_owned);
        Self {
            schema,
            base_schema,
            id,
            refs,
            fields,
            loc: None,
        }
    }

    /// Return true iff this record satisfies `filter`.
    #[must_use]
    pub fn matches_filter(&self, filter: &WhereFilter) -> bool {
        filter.matches(&self.fields)
    }
}

impl WhereFilter {
    fn matches(&self, fields: &BTreeMap<String, Value>) -> bool {
        let resolved = resolve_field_path(fields, &self.field);
        match self.op {
            FilterOp::Eq => resolved.is_some_and(|v| scalar_matches(v, &self.value)),
            FilterOp::Ne => resolved.is_none_or(|v| !scalar_matches(v, &self.value)),
            FilterOp::Contains => resolved.is_some_and(|v| contains_matches(v, &self.value)),
        }
    }
}

/// Summary of an available queryable schema and its record count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QuerySchemaSummary {
    pub schema: String,
    pub count: usize,
}

/// Compile-cached named KCL view stored on [`Graph`] and queried via `ael query --view <name>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CompiledView {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<QueryRecord>,
}

/// Summary of an available compile-cached view and its record count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QueryViewSummary {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub count: usize,
}

/// Result returned by [`Graph::query`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QueryReport {
    pub schema: String,
    pub total: usize,
    pub records: Vec<QueryRecord>,
}

impl Graph {
    /// List every core entity kind, pack base schema, and `.ael/ext/` concrete schema present in
    /// this compiled graph alongside its record count.
    #[must_use]
    pub fn available_query_schemas(&self) -> Vec<QuerySchemaSummary> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for entity in self.entities.values() {
            *counts.entry(entity.key.kind.kcl_schema()).or_default() += 1;
        }
        for record in &self.pack_records {
            *counts.entry(&record.base_schema).or_default() += 1;
            if record.schema != record.base_schema {
                *counts.entry(&record.schema).or_default() += 1;
            }
        }
        counts
            .into_iter()
            .map(|(schema, count)| QuerySchemaSummary {
                schema: schema.to_owned(),
                count,
            })
            .collect()
    }

    /// List every compile-cached named KCL view present in this graph alongside its record count.
    #[must_use]
    pub fn available_query_views(&self) -> Vec<QueryViewSummary> {
        self.views
            .values()
            .map(|view| QueryViewSummary {
                name: view.name.clone(),
                description: view.description.clone(),
                count: view.records.len(),
            })
            .collect()
    }

    /// Execute `--where` and `--target` filters over a compile-cached named KCL view.
    #[must_use]
    pub fn query_view(
        &self,
        view_name: &str,
        filters: &[WhereFilter],
        targets: &[EntityKey],
    ) -> Option<QueryReport> {
        let view = self.views.get(view_name)?;
        let records: Vec<QueryRecord> = view
            .records
            .iter()
            .filter(|record| {
                targets.iter().all(|target| {
                    record.refs.values().any(|keys| keys.contains(target))
                        || record.id.as_deref() == Some(target.id.as_str())
                })
            })
            .filter(|record| filters.iter().all(|f| record.matches_filter(f)))
            .cloned()
            .collect();
        Some(QueryReport {
            schema: format!("view:{view_name}"),
            total: records.len(),
            records,
        })
    }

    /// Execute a pack-agnostic in-memory query over compiled core entities or pack records.
    #[must_use]
    pub fn query(&self, spec: &QuerySpec) -> QueryReport {
        let mut records: Vec<QueryRecord> = Vec::new();
        let kind = EntityKind::from_str(&spec.schema).ok();
        if kind.is_none() {
            records.extend(
                self.pack_records_by_schema(&spec.schema)
                    .filter(|record| {
                        spec.targets
                            .iter()
                            .all(|target| record.refs.values().any(|keys| keys.contains(target)))
                    })
                    .filter(|record| spec.filters.iter().all(|f| f.matches(&record.fields)))
                    .map(QueryRecord::from_pack_record),
            );
        }

        // A repo-local subtype can also name core entities when no pack rows match.
        if records.is_empty() {
            records.extend(
                self.entities
                    .values()
                    .filter(|entity| match kind {
                        Some(kind) => entity.key.kind == kind,
                        None => entity.subtype.as_ref() == Some(&spec.schema),
                    })
                    .filter(|entity| entity_matches_targets(self, &entity.key, &spec.targets))
                    .map(QueryRecord::from_entity)
                    .filter(|record| spec.filters.iter().all(|f| record.matches_filter(f))),
            );
        }

        records.sort_by(|a, b| {
            a.base_schema
                .cmp(&b.base_schema)
                .then_with(|| a.id.cmp(&b.id))
                .then_with(|| a.schema.cmp(&b.schema))
        });

        QueryReport {
            schema: spec.schema.clone(),
            total: records.len(),
            records,
        }
    }
}

fn entity_matches_targets(graph: &Graph, key: &EntityKey, targets: &[EntityKey]) -> bool {
    if targets.is_empty() {
        return true;
    }
    let connected: BTreeSet<&EntityKey> = std::iter::once(key)
        .chain(graph.outgoing(key).iter().map(|edge| &edge.dst))
        .chain(graph.incoming(key).iter().map(|edge| &edge.src))
        .collect();
    targets.iter().all(|target| connected.contains(target))
}

fn resolve_field_path<'a>(fields: &'a BTreeMap<String, Value>, path: &str) -> Option<&'a Value> {
    let mut segments = path.split('.');
    let first = segments.next()?;
    let mut current = fields.get(first)?;
    for segment in segments {
        current = current.as_object()?.get(segment)?;
    }
    Some(current)
}

fn scalar_matches(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(s) => s == needle,
        Value::Bool(b) => (*b && needle == "true") || (!*b && needle == "false"),
        Value::Number(n) => n.to_string() == needle,
        Value::Object(map) => {
            // Matches single-id pack refs like `work.MilestoneRef` (`{"id": "p0_trust"}`)
            // and `ael.Ref` (`{"kind": "Component", "id": "ael_engine"}`).
            if map.len() == 1
                && let Some(id) = map.get("id").and_then(Value::as_str)
            {
                return id == needle;
            }
            if map.len() == 2
                && let (Some(kind), Some(id)) = (
                    map.get("kind").and_then(Value::as_str),
                    map.get("id").and_then(Value::as_str),
                )
            {
                return id == needle || format!("{kind}.{id}").eq_ignore_ascii_case(needle);
            }
            false
        }
        Value::Null | Value::Array(_) => false,
    }
}

fn contains_matches(value: &Value, needle: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|item| scalar_matches(item, needle)),
        Value::String(s) => s.contains(needle),
        other => scalar_matches(other, needle),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::entity::{ComponentSpec, EntityBody, PackId};

    fn component(id: &str) -> Entity {
        Entity {
            key: EntityKey::new(EntityKind::Component, id),
            title: id.to_owned(),
            statement: format!("{id} component."),
            description: None,
            subtype: None,
            rationale: None,
            body: EntityBody::Component(ComponentSpec::default()),
            extra: BTreeMap::new(),
            loc: None,
        }
    }

    #[test]
    fn where_filter_parsing_preserves_operator_precedence_and_rejects_malformed() {
        let contains: WhereFilter = "depends_on~=a=b".parse().unwrap();
        assert_eq!(contains.field, "depends_on");
        assert_eq!(contains.op, FilterOp::Contains);
        assert_eq!(contains.value, "a=b");

        let ne: WhereFilter = "status!=done".parse().unwrap();
        assert_eq!(ne.op, FilterOp::Ne);
        assert_eq!(ne.value, "done");

        assert!("=foo".parse::<WhereFilter>().is_err());
        assert!("no_operator".parse::<WhereFilter>().is_err());
    }

    #[test]
    fn query_filters_pack_records_by_where_nested_refs_absent_ne_and_target() {
        let rec_p0 = PackRecord::from_raw(
            PackId::Work,
            "ext.WorkItem",
            "work.Item",
            json!({
                "id": "fix_diff",
                "priority": "p0",
                "status": "ready",
                "milestone": { "id": "p0_trust" },
                "depends_on": [{ "id": "prereq" }],
                "targets": [{ "kind": "Component", "id": "ael_engine" }],
                "area": "engine"
            })
            .as_object()
            .cloned()
            .unwrap(),
            None,
        );
        let rec_done = PackRecord::from_raw(
            PackId::Work,
            "work.Item",
            "work.Item",
            json!({
                "id": "done_task",
                "priority": "p0",
                "status": "done",
                "targets": [{ "kind": "Component", "id": "ael_engine" }]
            })
            .as_object()
            .cloned()
            .unwrap(),
            None,
        );

        let graph = Graph::build_with_pack_records(
            vec![component("ael_engine")],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![rec_p0, rec_done],
            BTreeSet::from([PackId::Work]),
            Vec::new(),
        );

        // Matches base_schema + milestone ref shorthand + list ref membership + != + --target.
        let report = graph.query(&QuerySpec {
            schema: "work.Item".into(),
            filters: vec![
                "priority=p0".parse().unwrap(),
                "status!=done".parse().unwrap(),
                "milestone=p0_trust".parse().unwrap(),
                "depends_on~=prereq".parse().unwrap(),
            ],
            targets: vec![EntityKey::new(EntityKind::Component, "ael_engine")],
        });
        assert_eq!(report.total, 1);
        assert_eq!(report.records[0].id.as_deref(), Some("fix_diff"));

        // `!=` matches records where an optional field (`area`) is absent.
        let missing_area = graph.query(&QuerySpec {
            schema: "work.Item".into(),
            filters: vec!["area!=engine".parse().unwrap()],
            targets: Vec::new(),
        });
        assert_eq!(
            missing_area
                .records
                .iter()
                .filter_map(|r| r.id.as_deref())
                .collect::<Vec<_>>(),
            vec!["done_task"]
        );

        // Concrete `.ael/ext/` subclass query excludes plain base `work.Item`.
        let ext_only = graph.query(&QuerySpec {
            schema: "ext.WorkItem".into(),
            filters: Vec::new(),
            targets: Vec::new(),
        });
        assert_eq!(ext_only.total, 1);
        assert_eq!(ext_only.records[0].id.as_deref(), Some("fix_diff"));
    }
}
