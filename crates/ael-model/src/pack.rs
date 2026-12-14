//! Pack-agnostic compiled records (`PackRecord`) and automatic `ael.Ref` extraction.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::diagnostics::SourceLoc;
use crate::entity::{
    EntityId, EntityKey, EntityKind, PackId, SecurityBinding, WorkItem, WorkMilestone,
};

/// Uniform compiled record emitted by any enabled opt-in pack or `.ael/ext/*.k` subclass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PackRecord {
    /// Owning built-in pack (`security`, `work`, ...).
    pub pack: PackId,
    /// Concrete schema name as authored (e.g., `"ext.WorkItem"`, `"work.Item"`, `"security.Label"`).
    pub schema: String,
    /// Base pack schema collected by `_collect.k` (e.g., `"work.Item"`, `"work.Milestone"`, `"security.Label"`).
    pub base_schema: String,
    /// Record slug/identifier when the schema declares a non-empty `id: str` field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// All `ael.Ref` (and `[ael.Ref]`) values extracted automatically from `fields`, keyed by field name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refs: BTreeMap<String, Vec<EntityKey>>,
    /// All non-null scalar, list, map, and repo-local custom fields as deterministic JSON values.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, Value>,
    /// Repo-relative source location when statically discovered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loc: Option<SourceLoc>,
}

pub(crate) struct RecordFields {
    pub id: Option<String>,
    pub refs: BTreeMap<String, Vec<EntityKey>>,
    pub fields: BTreeMap<String, Value>,
}

impl RecordFields {
    pub fn from_raw(raw: Map<String, Value>) -> Self {
        let mut fields = BTreeMap::new();
        let mut refs = BTreeMap::new();
        for (key, value) in raw {
            if value.is_null() {
                continue;
            }
            let extracted = extract_entity_refs(&value);
            if !extracted.is_empty() {
                refs.insert(key.clone(), extracted);
            }
            fields.insert(key, value);
        }

        let id = fields
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        Self { id, refs, fields }
    }
}

impl PackRecord {
    /// Construct a [`PackRecord`] directly from a raw evaluated KCL JSON object.
    #[must_use]
    pub fn from_raw(
        pack: PackId,
        schema: impl Into<String>,
        base_schema: impl Into<String>,
        raw: Map<String, Value>,
        loc: Option<SourceLoc>,
    ) -> Self {
        let RecordFields { id, refs, fields } = RecordFields::from_raw(raw);
        Self {
            pack,
            schema: schema.into(),
            base_schema: base_schema.into(),
            id,
            refs,
            fields,
            loc,
        }
    }

    /// Synthesize a [`PackRecord`] from a typed [`SecurityBinding`].
    #[must_use]
    pub fn from_security_binding(bind: &SecurityBinding) -> Self {
        Self::from_typed(PackId::Security, "security.Label", bind, bind.loc.clone())
    }

    /// Synthesize a [`PackRecord`] from a typed [`WorkMilestone`].
    #[must_use]
    pub fn from_work_milestone(milestone: &WorkMilestone) -> Self {
        Self::from_typed(
            PackId::Work,
            "work.Milestone",
            milestone,
            milestone.loc.clone(),
        )
    }

    /// Synthesize a [`PackRecord`] from a typed [`WorkItem`].
    #[must_use]
    pub fn from_work_item(item: &WorkItem) -> Self {
        Self::from_typed(PackId::Work, "work.Item", item, item.loc.clone())
    }

    fn from_typed(
        pack: PackId,
        schema: &str,
        value: &impl Serialize,
        loc: Option<SourceLoc>,
    ) -> Self {
        let raw = match serde_json::to_value(value) {
            Ok(Value::Object(fields)) => fields,
            _ => Map::new(),
        };
        Self::from_raw(pack, schema, schema, raw, loc)
    }

    /// True if `query` matches either this record's `base_schema` or concrete `schema`.
    #[must_use]
    pub fn matches_schema(&self, query: &str) -> bool {
        self.base_schema == query || self.schema == query
    }

    /// Iterate over all distinct [`EntityKey`] targets referenced by any field of this record.
    pub fn referenced_entities(&self) -> Vec<EntityKey> {
        let mut seen = BTreeSet::new();
        self.refs
            .values()
            .flatten()
            .filter(|&key| seen.insert(key))
            .cloned()
            .collect()
    }
}

/// Extract all valid `ael.Ref` objects (`{"kind": "<EntityKind>", "id": "<non-empty>"}`) from an
/// arbitrary JSON value, preserving first-seen order and deduplicating.
#[must_use]
pub fn extract_entity_refs(value: &Value) -> Vec<EntityKey> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    collect_entity_refs(value, &mut seen, &mut out);
    out
}

fn collect_entity_refs(value: &Value, seen: &mut BTreeSet<EntityKey>, out: &mut Vec<EntityKey>) {
    match value {
        Value::Object(map) => {
            if let Some(key) = parse_entity_ref_object(map) {
                if seen.insert(key.clone()) {
                    out.push(key);
                }
                return;
            }
            for child in map.values() {
                collect_entity_refs(child, seen, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_entity_refs(child, seen, out);
            }
        }
        _ => {}
    }
}

fn parse_entity_ref_object(map: &Map<String, Value>) -> Option<EntityKey> {
    if map.len() != 2 {
        return None;
    }
    let kind_str = map.get("kind")?.as_str()?;
    let id_str = map.get("id")?.as_str()?;
    let kind = EntityKind::from_str(kind_str).ok()?;
    let id = EntityId::new(id_str).ok()?;
    Some(EntityKey::from_id(kind, id))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn extract_entity_refs_finds_single_list_and_nested_refs_without_false_positives() {
        let raw = json!({
            "id": "fix_bug",
            "kind": "bug",
            "target": { "kind": "Component", "id": "ael_engine" },
            "targets": [
                { "kind": "Component", "id": "ael_model" },
                { "kind": "Component", "id": "ael_model" },
                { "kind": "Invariant", "id": "readonly_spec" }
            ],
            "depends_on": [
                { "id": "other_item" }
            ],
            "nested": {
                "extra_ref": { "kind": "Operation", "id": "ael_engine::check" },
                "not_a_ref": { "kind": "NotAnEntityKind", "id": "foo" },
                "too_many_keys": { "kind": "Component", "id": "ael_cli", "extra": true }
            },
            "empty": null
        });

        let record = PackRecord::from_raw(
            PackId::Work,
            "ext.WorkItem",
            "work.Item",
            raw.as_object().cloned().expect("object"),
            None,
        );

        assert_eq!(record.id.as_deref(), Some("fix_bug"));
        assert!(!record.fields.contains_key("empty"));
        assert_eq!(
            record.refs.get("target"),
            Some(&vec![EntityKey::new(EntityKind::Component, "ael_engine")])
        );
        assert_eq!(
            record.refs.get("targets"),
            Some(&vec![
                EntityKey::new(EntityKind::Component, "ael_model"),
                EntityKey::new(EntityKind::Invariant, "readonly_spec"),
            ])
        );
        assert_eq!(
            record.refs.get("nested"),
            Some(&vec![EntityKey::new(
                EntityKind::Operation,
                "ael_engine::check"
            )])
        );
        assert!(!record.refs.contains_key("depends_on"));
        assert!(record.matches_schema("work.Item"));
        assert!(record.matches_schema("ext.WorkItem"));
        assert!(!record.matches_schema("work.Milestone"));
    }

    #[test]
    fn reverse_pack_refs_deduplicates_across_fields_ignores_unresolved_and_is_order_independent() {
        use std::collections::BTreeSet;

        use crate::entity::{ComponentSpec, Entity, EntityBody};
        use crate::graph::Graph;

        let comp_a = Entity {
            key: EntityKey::new(EntityKind::Component, "alpha"),
            title: "Alpha".into(),
            statement: "Alpha component.".into(),
            description: None,
            subtype: None,
            rationale: None,
            body: EntityBody::Component(ComponentSpec::default()),
            extra: BTreeMap::new(),
            loc: None,
        };
        let comp_b = Entity {
            key: EntityKey::new(EntityKind::Component, "beta"),
            title: "Beta".into(),
            statement: "Beta component.".into(),
            description: None,
            subtype: None,
            rationale: None,
            body: EntityBody::Component(ComponentSpec::default()),
            extra: BTreeMap::new(),
            loc: None,
        };

        // Record references `alpha` in BOTH `targets` and `motivated_by`, plus a dangling `ghost`.
        let rec_one = PackRecord::from_raw(
            PackId::Work,
            "ext.WorkItem",
            "work.Item",
            json!({
                "id": "item_one",
                "targets": [
                    { "kind": "Component", "id": "alpha" },
                    { "kind": "Component", "id": "ghost" }
                ],
                "motivated_by": [{ "kind": "Component", "id": "alpha" }]
            })
            .as_object()
            .cloned()
            .expect("obj"),
            None,
        );
        let rec_two = PackRecord::from_raw(
            PackId::Security,
            "security.Label",
            "security.Label",
            json!({
                "target": { "kind": "Component", "id": "alpha" },
                "privilege": "internal"
            })
            .as_object()
            .cloned()
            .expect("obj"),
            None,
        );

        let g1 = Graph::build_with_pack_records(
            vec![comp_a.clone(), comp_b.clone()],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![rec_one.clone(), rec_two.clone()],
            BTreeSet::from([PackId::Security, PackId::Work]),
            Vec::new(),
        );
        let g2 = Graph::build_with_pack_records(
            vec![comp_b, comp_a],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![rec_two, rec_one],
            BTreeSet::from([PackId::Security, PackId::Work]),
            Vec::new(),
        );

        assert_eq!(g1.pack_records, g2.pack_records);
        assert_eq!(g1.reverse_pack_refs, g2.reverse_pack_refs);

        let alpha = EntityKey::new(EntityKind::Component, "alpha");
        let ghost = EntityKey::new(EntityKind::Component, "ghost");
        let linked: Vec<&str> = g1
            .pack_records_for(&alpha)
            .map(|r| r.schema.as_str())
            .collect();
        assert_eq!(linked, vec!["security.Label", "ext.WorkItem"]);
        assert!(!g1.reverse_pack_refs.contains_key(&ghost));
    }
}
