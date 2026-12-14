//! In-memory AEL semantic graph, typed relations, index builders, transitive queries,
//! and diagnostic enrichment.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_with::{DeserializeFromStr, DisplayFromStr, SerializeDisplay, serde_as};

use crate::diagnostics::{AgentDiagnostic, Diagnostic, GoverningDecision, Severity};
use crate::entity::{
    Bound, CodeRef, ComponentForbid, Confidentiality, ConfigGate, ConfigTiming, DataIntegrity,
    Effect, Entity, EntityBody, EntityKey, EntityKind, FileRef, ImplBinding, InvariantCategory,
    InvariantRef, LabelRef, MergedImplBinding, MergedSecurityBinding, PackId, Privilege,
    SecurityBinding, SymbolRef, TradeoffSpec, VerifierAnchor, VerifierRef, WorkItem, WorkMilestone,
};
use crate::pack::PackRecord;
use crate::query::CompiledView;
use crate::rule::Rule;
use crate::rules::RuleRunner;

/// Directed relation label between two entities in the semantic graph.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    strum::AsRefStr,
    strum::Display,
    strum::EnumString,
    strum::VariantNames,
    SerializeDisplay,
    DeserializeFromStr,
)]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(schema_with = "edge_rel_schema"))]
pub enum EdgeRel {
    Bounds,
    Scope,
    When,
    Assumes,
    Parent,
    Uses,
    UsesPart,
    Forbids,
    ForbidsPer,
    Implements,
    Consumes,
    Satisfies,
    Preserves,
    DerivedFrom,
    Transitions,
    Component,
    Interface,
    Calls,
    Reads,
    Writes,
    Sanitizes,
    Trigger,
    Watches,
    Recovers,
    Steps,
    MotivatedBy,
    Governs,
    Via,
    Sides,
    /// Repo-local `.ael/ext/*.k` extension relation field.
    #[strum(default, transparent)]
    Extra(String),
}

impl EdgeRel {
    /// Canonical string representation matching the KCL field name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.as_ref()
    }
}

/// One of the core relations, or any other string for an extension relation.
#[cfg(feature = "schema")]
fn edge_rel_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let core: Vec<&str> = <EdgeRel as strum::VariantNames>::VARIANTS
        .iter()
        .copied()
        .filter(|name| !matches!(name.parse(), Ok(EdgeRel::Extra(_))))
        .collect();
    schemars::json_schema!({
        "anyOf": [{ "type": "string", "enum": core }, { "type": "string" }]
    })
}

/// Provenance of an inherited, subtree-expanded `Component.forbids` rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForbiddenOrigin {
    /// Component that declared the `forbids` entry (`self` or nearest ancestor).
    pub declared_by: EntityKey,
    /// Declared `forbids` entry carrying `target`, optional `per` rules, and optional `reason`.
    pub entry: ComponentForbid,
}

impl ForbiddenOrigin {
    /// Format a concise diagnostic detail suffix citing inherited provenance, `per` rules,
    /// and/or `reason`. Returns an empty string for a direct bare `forbids` edge.
    #[must_use]
    pub fn format_detail(&self, source_cmp: &EntityKey) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        if self.declared_by != *source_cmp {
            let _ = write!(out, " (inherited from `{}`)", self.declared_by);
        }
        if !self.entry.per.is_empty() {
            let rules: Vec<String> = self.entry.per.iter().map(ToString::to_string).collect();
            let _ = write!(out, " [per: {}]", rules.join(", "));
        }
        if let Some(reason) = self.entry.reason.as_deref()
            && !reason.is_empty()
        {
            let _ = write!(out, " — {reason}");
        }
        out
    }
}

/// Directed typed relationship between two entities.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Edge {
    pub src: EntityKey,
    pub rel: EdgeRel,
    pub dst: EntityKey,
}

/// Resolved `when` configuration gate attached to an entity or transitive operation footprint.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ConfigGateSpec {
    #[serde(flatten)]
    pub gate: ConfigGate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub default_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub set_at: Option<ConfigTiming>,
}

/// Transitive call, state read/write, effect, and config-gate closure for an `Operation`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpTransitiveClosure {
    pub called_ops: BTreeSet<EntityKey>,
    pub direct_reads: BTreeSet<EntityKey>,
    pub reads: BTreeSet<EntityKey>,
    pub direct_writes: BTreeSet<EntityKey>,
    pub writes: BTreeSet<EntityKey>,
    pub direct_effects: BTreeSet<Effect>,
    pub effects: BTreeSet<Effect>,
    pub config_gates: BTreeSet<ConfigGateSpec>,
    pub has_cycle: bool,
}

/// Quantitative threshold bound declared on a `Requirement`, `Constraint`, or `Invariant`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ParsedBound {
    pub owner: EntityKey,
    /// Unit of the referenced measure, when it resolves in this graph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(flatten)]
    pub bound: Bound,
}

/// Structured projection of a timeless `Tradeoff` preserving grouped side bindings and citing decisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ParsedTradeoff {
    pub key: EntityKey,
    pub title: String,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub rationale: Option<String>,
    #[serde(flatten)]
    pub spec: TradeoffSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citing_decisions: Vec<EntityKey>,
}

fn format_candidates(candidates: &[EntityKey]) -> String {
    candidates
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Error returned by [`Graph::resolve_unique`] when a query matches zero or multiple entities.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveEntityError {
    #[error("no entity matching `{0}`")]
    NotFound(String),
    #[error("ambiguous entity `{query}`; matches: {}", format_candidates(.candidates))]
    Ambiguous {
        query: String,
        candidates: Vec<EntityKey>,
    },
}

/// Compiled in-memory semantic graph rebuilt deterministically per run.
#[serde_as]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Graph {
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub entities: BTreeMap<EntityKey, Entity>,
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub forward: BTreeMap<EntityKey, Vec<Edge>>,
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub reverse: BTreeMap<EntityKey, Vec<Edge>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub impl_bindings: BTreeMap<EntityKey, MergedImplBinding>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub security_bindings: BTreeMap<EntityKey, MergedSecurityBinding>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub work_milestones: BTreeMap<String, WorkMilestone>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub work_items: BTreeMap<String, WorkItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pack_records: Vec<PackRecord>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub reverse_pack_refs: BTreeMap<EntityKey, Vec<usize>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub views: BTreeMap<String, CompiledView>,
    /// Effective Draft 2020-12 JSON Schemas extracted from KCL for all enabled packs and
    /// repo-local `.ael/ext/*.k` pack subclasses (keyed by KCL-qualified schema name, e.g.
    /// `"work.Item"` or `"ext.WorkItem"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pack_schemas: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub enabled_packs: BTreeSet<PackId>,
    pub diagnostics: Vec<Diagnostic>,
}

impl SecurityBinding {
    fn merge_scalar<T: Copy + Eq + std::fmt::Display>(
        &self,
        field: &str,
        value: Option<T>,
        merged: &mut Option<T>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let Some(value) = value else { return };
        let prev = merged.get_or_insert(value);
        if *prev != value {
            diagnostics.push(
                Diagnostic::new(
                    Rule::SpecInvalidBind,
                    format!(
                        "conflicting `security.Label.{field}` on {}: `{prev}` vs `{value}`",
                        self.target
                    ),
                )
                .with_entity(self.target.clone())
                .with_loc(self.loc.clone()),
            );
        }
    }
}

impl Graph {
    /// Build a validated graph from evaluated entities and pre-existing diagnostics.
    #[must_use]
    pub fn build(entities: Vec<Entity>, diagnostics: Vec<Diagnostic>) -> Self {
        Self::build_with_overlays(
            entities,
            Vec::new(),
            Vec::new(),
            BTreeSet::new(),
            diagnostics,
        )
    }

    /// Build a validated graph from evaluated entities, `impl.Bind` overlays, `security.Label`
    /// overlays, enabled packs, and pre-existing diagnostics.
    #[must_use]
    pub fn build_with_overlays(
        entities: Vec<Entity>,
        impl_binds: Vec<ImplBinding>,
        security_binds: Vec<SecurityBinding>,
        enabled_packs: BTreeSet<PackId>,
        diagnostics: Vec<Diagnostic>,
    ) -> Self {
        Self::build_with_packs(
            entities,
            impl_binds,
            security_binds,
            Vec::new(),
            Vec::new(),
            enabled_packs,
            diagnostics,
        )
    }

    /// Build a validated graph from evaluated entities, `impl.Bind` overlays, `security.Label`
    /// overlays, `packs.work` milestones/items, enabled packs, and pre-existing diagnostics.
    #[must_use]
    pub fn build_with_packs(
        entities: Vec<Entity>,
        impl_binds: Vec<ImplBinding>,
        security_binds: Vec<SecurityBinding>,
        work_milestones_raw: Vec<WorkMilestone>,
        work_items_raw: Vec<WorkItem>,
        enabled_packs: BTreeSet<PackId>,
        diagnostics: Vec<Diagnostic>,
    ) -> Self {
        let mut pack_records = Vec::with_capacity(
            security_binds.len() + work_milestones_raw.len() + work_items_raw.len(),
        );
        for bind in &security_binds {
            pack_records.push(PackRecord::from_security_binding(bind));
        }
        for milestone in &work_milestones_raw {
            pack_records.push(PackRecord::from_work_milestone(milestone));
        }
        for item in &work_items_raw {
            pack_records.push(PackRecord::from_work_item(item));
        }
        Self::build_with_pack_records(
            entities,
            impl_binds,
            security_binds,
            work_milestones_raw,
            work_items_raw,
            pack_records,
            enabled_packs,
            diagnostics,
        )
    }

    /// Build a validated graph from evaluated entities, typed pack overlays, uniform
    /// [`PackRecord`] entries, enabled packs, and pre-existing diagnostics.
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "typed pack overlays remain alongside uniform PackRecord until specialized rules migrate"
    )]
    pub fn build_with_pack_records(
        entities: Vec<Entity>,
        impl_binds: Vec<ImplBinding>,
        security_binds: Vec<SecurityBinding>,
        work_milestones_raw: Vec<WorkMilestone>,
        work_items_raw: Vec<WorkItem>,
        mut pack_records: Vec<PackRecord>,
        enabled_packs: BTreeSet<PackId>,
        mut diagnostics: Vec<Diagnostic>,
    ) -> Self {
        let mut entity_map = BTreeMap::new();
        for entity in entities {
            if entity_map.contains_key(&entity.key) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecDuplicateId,
                        format!("duplicate entity {}", entity.key),
                    )
                    .with_entity(entity.key.clone())
                    .with_loc(entity.loc.clone()),
                );
            } else {
                entity_map.insert(entity.key.clone(), entity);
            }
        }

        let mut forward: BTreeMap<EntityKey, Vec<Edge>> = BTreeMap::new();
        let mut reverse: BTreeMap<EntityKey, Vec<Edge>> = BTreeMap::new();

        for (src_key, entity) in &entity_map {
            for (rel, dst_key) in entity.outgoing_refs() {
                if !entity_map.contains_key(&dst_key) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecUnresolvedRef,
                            format!("{src_key} references unresolved target {dst_key} in `{rel}`"),
                        )
                        .with_entity(src_key.clone())
                        .with_loc(entity.loc.clone()),
                    );
                }
                let edge = Edge {
                    src: src_key.clone(),
                    rel,
                    dst: dst_key.clone(),
                };
                forward
                    .entry(src_key.clone())
                    .or_default()
                    .push(edge.clone());
                reverse.entry(dst_key).or_default().push(edge);
            }
        }

        // Merge and validate `impl.Bind` overlays deterministically.
        let mut impl_bindings: BTreeMap<EntityKey, MergedImplBinding> = BTreeMap::new();
        for bind in impl_binds {
            let Some(target_entity) = entity_map.get(&bind.target) else {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecUnresolvedRef,
                        format!("impl.Bind references unresolved target {}", bind.target),
                    )
                    .with_entity(bind.target.clone())
                    .with_loc(bind.loc.clone()),
                );
                continue;
            };

            // Per-instance target-kind constraints (`owns` on Component, `code` on anchorable
            // kinds) are enforced by KCL `impl.Bind` checks under `spec/schema`; here we check
            // the cross-entity constraint that external components cannot own repo files.
            let mut owns_valid = bind.target.kind == EntityKind::Component;
            if !bind.owns.is_empty()
                && target_entity
                    .as_component()
                    .is_some_and(crate::entity::ComponentSpec::is_external)
            {
                owns_valid = false;
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecInvalidBind,
                        format!(
                            "external component {} cannot claim repo file ownership via `impl.Bind.owns`",
                            bind.target
                        ),
                    )
                    .with_entity(bind.target.clone())
                    .with_loc(bind.loc.clone()),
                );
            }

            let apply_owns = owns_valid && !bind.owns.is_empty();
            let packages = bind.packages.filter(|_| {
                if target_entity
                    .as_component()
                    .is_some_and(crate::entity::ComponentSpec::is_external)
                {
                    return true;
                }
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecInvalidBind,
                        format!(
                            "`impl.Bind.packages` requires an external component, found {}",
                            bind.target
                        ),
                    )
                    .with_entity(bind.target.clone())
                    .with_loc(bind.loc.clone()),
                );
                false
            });
            let apply_code = bind.target.kind.is_anchorable() && !bind.code.is_empty();
            if apply_owns
                || packages.as_ref().is_some_and(|p| !p.is_empty())
                || apply_code
                || !bind.verified_by.is_empty()
                || !bind.unverified.is_empty()
            {
                let merged = impl_bindings.entry(bind.target).or_default();
                if apply_owns {
                    for glob in bind.owns {
                        if let Some(purpose) = glob.purpose {
                            merged
                                .own_purposes
                                .entry(glob.pattern.clone())
                                .or_insert(purpose);
                        }
                        merged.owns.push(glob.pattern);
                    }
                }
                merged.packages.extend(packages.into_iter().flatten());
                if apply_code {
                    merged.code.extend(bind.code);
                }
                merged
                    .unverified
                    .extend(bind.unverified.into_iter().map(|mut gap| {
                        gap.reason = gap.reason.trim().to_owned();
                        gap
                    }));
                merged.verified_by.extend(bind.verified_by);
            }
        }
        for merged in impl_bindings.values_mut() {
            merged.owns.sort();
            merged.owns.dedup();
            merged.packages.sort();
            merged.packages.dedup();
            merged.code.sort();
            merged.code.dedup();
            merged.unverified.sort();
            merged.unverified.dedup();
            merged.verified_by.sort();
            merged.verified_by.dedup();
        }

        // Merge and validate `security.Label` overlays deterministically, and index `sanitizes` edges.
        let mut security_bindings: BTreeMap<EntityKey, MergedSecurityBinding> = BTreeMap::new();
        for bind in security_binds {
            if !entity_map.contains_key(&bind.target) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecUnresolvedRef,
                        format!(
                            "security.Label references unresolved target {}",
                            bind.target
                        ),
                    )
                    .with_entity(bind.target.clone())
                    .with_loc(bind.loc.clone()),
                );
                continue;
            }

            // Per-instance target-kind constraints (`privilege` on Component, `integrity`/
            // `confidentiality` on Interface|State, `sanitizes` on Operation) are enforced by KCL
            // `security.Label` checks under `spec/schema`; here we validate cross-entity refs,
            // invariant categories, and conflicting scalar bindings.
            match bind.target.kind {
                EntityKind::Component if bind.privilege.is_some() => {
                    let merged = security_bindings.entry(bind.target.clone()).or_default();
                    bind.merge_scalar(
                        "privilege",
                        bind.privilege,
                        &mut merged.privilege,
                        &mut diagnostics,
                    );
                    continue;
                }
                EntityKind::Interface | EntityKind::State
                    if bind.integrity.is_some() || bind.confidentiality.is_some() =>
                {
                    let merged = security_bindings.entry(bind.target.clone()).or_default();
                    bind.merge_scalar(
                        "integrity",
                        bind.integrity,
                        &mut merged.integrity,
                        &mut diagnostics,
                    );
                    bind.merge_scalar(
                        "confidentiality",
                        bind.confidentiality,
                        &mut merged.confidentiality,
                        &mut diagnostics,
                    );
                    continue;
                }
                EntityKind::Operation => {}
                _ => continue,
            }

            let finding = |rule, message| {
                Diagnostic::new(rule, message)
                    .with_entity(bind.target.clone())
                    .with_loc(bind.loc.clone())
            };
            for inv_ref in bind.sanitizes {
                let dst_key = inv_ref.key();
                let Some(target_entity) = entity_map.get(&dst_key) else {
                    diagnostics.push(finding(
                        Rule::SpecUnresolvedRef,
                        format!(
                            "security.Label on {} references unresolved target {dst_key} in `sanitizes`",
                            bind.target
                        ),
                    ));
                    continue;
                };
                let category = target_entity.as_invariant().map(|inv| &inv.category);
                if !matches!(
                    category,
                    Some(InvariantCategory::Security | InvariantCategory::Safety)
                ) {
                    let cat_desc = category.map_or("unknown", AsRef::as_ref);
                    diagnostics.push(finding(
                        Rule::SpecInvalidBind,
                        format!(
                            "security.Label on {} declares `sanitizes` targeting {dst_key} with category `{cat_desc}`; only `security` or `safety` invariants may be sanitized",
                            bind.target
                        ),
                    ));
                    continue;
                }
                let edge = Edge {
                    src: bind.target.clone(),
                    rel: EdgeRel::Sanitizes,
                    dst: dst_key.clone(),
                };
                forward
                    .entry(bind.target.clone())
                    .or_default()
                    .push(edge.clone());
                reverse.entry(dst_key).or_default().push(edge);
                security_bindings
                    .entry(bind.target.clone())
                    .or_default()
                    .sanitizes
                    .push(inv_ref);
            }
        }
        for merged in security_bindings.values_mut() {
            merged.sanitizes.sort();
            merged.sanitizes.dedup();
        }

        for edges in forward.values_mut() {
            edges.sort();
            edges.dedup();
        }
        for edges in reverse.values_mut() {
            edges.sort();
            edges.dedup();
        }

        let mut work_milestones: BTreeMap<String, WorkMilestone> = BTreeMap::new();
        for milestone in work_milestones_raw {
            if work_milestones.contains_key(&milestone.id) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::WorkDuplicateId,
                        format!("duplicate work.Milestone `{}`", milestone.id),
                    )
                    .with_loc(milestone.loc.clone()),
                );
            } else {
                work_milestones.insert(milestone.id.clone(), milestone);
            }
        }

        let mut work_items: BTreeMap<String, WorkItem> = BTreeMap::new();
        for item in work_items_raw {
            if work_items.contains_key(&item.id) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::WorkDuplicateId,
                        format!("duplicate work.Item `{}`", item.id),
                    )
                    .with_loc(item.loc.clone()),
                );
            } else {
                work_items.insert(item.id.clone(), item);
            }
        }

        // Sort uniform pack records deterministically and build the automatic `ael.Ref` reverse index.
        pack_records.sort_by(|a, b| {
            a.pack
                .cmp(&b.pack)
                .then_with(|| a.base_schema.cmp(&b.base_schema))
                .then_with(|| a.id.cmp(&b.id))
                .then_with(|| a.schema.cmp(&b.schema))
                .then_with(|| {
                    a.refs
                        .values()
                        .next()
                        .and_then(|v| v.first())
                        .cmp(&b.refs.values().next().and_then(|v| v.first()))
                })
                .then_with(|| {
                    a.loc
                        .as_ref()
                        .map(|l| (&l.file, l.line))
                        .cmp(&b.loc.as_ref().map(|l| (&l.file, l.line)))
                })
        });
        let mut reverse_pack_refs: BTreeMap<EntityKey, Vec<usize>> = BTreeMap::new();
        for (idx, record) in pack_records.iter().enumerate() {
            let mut seen = BTreeSet::new();
            for keys in record.refs.values() {
                for key in keys {
                    if entity_map.contains_key(key) && seen.insert(key) {
                        reverse_pack_refs.entry(key.clone()).or_default().push(idx);
                    }
                }
            }
        }

        let mut graph = Self {
            entities: entity_map,
            forward,
            reverse,
            impl_bindings,
            security_bindings,
            work_milestones,
            work_items,
            pack_records,
            reverse_pack_refs,
            views: BTreeMap::new(),
            pack_schemas: BTreeMap::new(),
            enabled_packs,
            diagnostics: Vec::new(),
        };

        RuleRunner::new(&graph, &mut diagnostics).run_all();
        graph.diagnostics = diagnostics;
        graph
    }

    /// Iterate over all uniform [`PackRecord`]s that reference `key` in any `ael.Ref` field.
    pub fn pack_records_for(&self, key: &EntityKey) -> impl Iterator<Item = &PackRecord> {
        self.reverse_pack_refs
            .get(key)
            .into_iter()
            .flatten()
            .filter_map(|&idx| self.pack_records.get(idx))
    }

    /// Iterate over all [`PackRecord`]s matching `schema` (either `base_schema` or concrete `schema`).
    pub fn pack_records_by_schema<'a>(
        &'a self,
        schema: &'a str,
    ) -> impl Iterator<Item = &'a PackRecord> {
        self.pack_records
            .iter()
            .filter(move |record| record.matches_schema(schema))
    }

    /// Repo-relative ownership globs attached to `key` via `impl.Bind.owns`.
    #[must_use]
    pub fn owned_globs(&self, key: &EntityKey) -> &[String] {
        self.impl_bindings
            .get(key)
            .map_or(&[], |b| b.owns.as_slice())
    }

    /// Optional purpose attached to a specific ownership glob on `key`.
    #[must_use]
    pub fn owned_glob_purpose(&self, key: &EntityKey, glob: &str) -> Option<&str> {
        self.impl_bindings
            .get(key)
            .and_then(|b| b.own_purposes.get(glob))
            .map(String::as_str)
    }

    /// Typed code anchors attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn code_refs(&self, key: &EntityKey) -> &[CodeRef] {
        self.impl_bindings
            .get(key)
            .map_or(&[], |b| b.code.as_slice())
    }

    /// Repo-relative file references attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn file_refs(&self, key: &EntityKey) -> Vec<&FileRef> {
        self.impl_bindings
            .get(key)
            .map(|b| b.file_refs().collect())
            .unwrap_or_default()
    }

    /// Code symbol references attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn symbol_refs(&self, key: &EntityKey) -> Vec<&SymbolRef> {
        self.impl_bindings
            .get(key)
            .map(|b| b.symbol_refs().collect())
            .unwrap_or_default()
    }

    /// All `@ael-label` references attached to `key` via `impl.Bind.code` or `impl.Bind.verified_by`.
    #[must_use]
    pub fn label_refs(&self, key: &EntityKey) -> Vec<&LabelRef> {
        self.impl_bindings
            .get(key)
            .map(MergedImplBinding::all_label_refs)
            .unwrap_or_default()
    }

    /// Typed verification targets attached to `key` via `impl.Bind.verified_by`.
    #[must_use]
    pub fn verifier_refs(&self, key: &EntityKey) -> &[VerifierRef] {
        self.impl_bindings
            .get(key)
            .map_or(&[], |b| b.verified_by.as_slice())
    }

    /// Follow obligations from local subjects, including inherited rules and requirements
    /// satisfied through flows. Flow references may form cycles.
    #[must_use]
    pub fn applicable_subjects<'a>(
        &'a self,
        seeds: impl IntoIterator<Item = &'a EntityKey>,
    ) -> BTreeSet<&'a EntityKey> {
        let mut pending: Vec<_> = seeds.into_iter().collect();
        let mut subjects = BTreeSet::new();
        while let Some(key) = pending.pop() {
            if !subjects.insert(key) {
                continue;
            }
            for edge in self.outgoing(key) {
                if matches!(
                    edge.rel,
                    EdgeRel::Parent | EdgeRel::Satisfies | EdgeRel::Preserves | EdgeRel::Sanitizes
                ) {
                    pending.push(&edge.dst);
                }
            }
            for edge in self.incoming(key) {
                let flow = edge.src.kind == EntityKind::Flow
                    && matches!(
                        edge.rel,
                        EdgeRel::Steps | EdgeRel::Trigger | EdgeRel::Watches | EdgeRel::Recovers
                    );
                if edge.rel == EdgeRel::Scope || flow {
                    pending.push(&edge.src);
                }
            }
        }
        subjects
    }

    #[must_use]
    pub fn has_declared_gaps_for(&self, key: &EntityKey) -> bool {
        self.impl_bindings
            .get(key)
            .is_some_and(|b| !b.unverified.is_empty())
    }

    /// True if any verifier is populated for `key` via `impl.Bind.verified_by`.
    #[must_use]
    pub fn has_verifiers_for(&self, key: &EntityKey) -> bool {
        self.impl_bindings
            .get(key)
            .is_some_and(MergedImplBinding::has_verifiers)
    }

    /// Normalized verifier descriptors flattened from `impl.Bind.verified_by`.
    #[must_use]
    pub fn verifiers_for(&self, key: &EntityKey) -> Vec<VerifierAnchor> {
        self.impl_bindings
            .get(key)
            .map(MergedImplBinding::verifier_anchors)
            .unwrap_or_default()
    }

    /// Execution privilege level attached to a `Component` via `security.Label.privilege` (defaults to `internal`).
    #[must_use]
    pub fn component_privilege(&self, key: &EntityKey) -> Privilege {
        self.security_bindings
            .get(key)
            .and_then(|b| b.privilege)
            .unwrap_or_default()
    }

    /// Data integrity classification attached to an `Interface` or `State` via `security.Label.integrity`
    /// (defaults to `trusted`).
    #[must_use]
    pub fn data_integrity(&self, key: &EntityKey) -> DataIntegrity {
        self.security_bindings
            .get(key)
            .and_then(|b| b.integrity)
            .unwrap_or_default()
    }

    /// Data confidentiality classification attached to an `Interface` or `State` via `security.Label.confidentiality`
    /// (defaults to `internal`).
    #[must_use]
    pub fn data_confidentiality(&self, key: &EntityKey) -> Confidentiality {
        self.security_bindings
            .get(key)
            .and_then(|b| b.confidentiality)
            .unwrap_or_default()
    }

    /// Sanitized invariants attached to an `Operation` via `security.Label.sanitizes`.
    #[must_use]
    pub fn sanitizes(&self, key: &EntityKey) -> &[InvariantRef] {
        self.security_bindings
            .get(key)
            .map_or(&[], |b| b.sanitizes.as_slice())
    }

    /// True if any [`Severity::Error`] diagnostic is present.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }

    /// Return outgoing edges from `key`.
    #[must_use]
    pub fn outgoing(&self, key: &EntityKey) -> &[Edge] {
        self.forward.get(key).map_or(&[], Vec::as_slice)
    }

    /// Return incoming edges pointing to `key`.
    #[must_use]
    pub fn incoming(&self, key: &EntityKey) -> &[Edge] {
        self.reverse.get(key).map_or(&[], Vec::as_slice)
    }

    /// Return the owning `Component` key for a `Component`, `Operation`, `State`, or `Config` entity
    /// in O(1) directly from its typed specification, returning `None` if the owning component does
    /// not exist in `self.entities`.
    #[must_use]
    pub fn owning_component(&self, key: &EntityKey) -> Option<EntityKey> {
        let entity = self.entities.get(key)?;
        let owner = match &entity.body {
            EntityBody::Component(_) => return Some(key.clone()),
            EntityBody::Operation(op) => op.component.key(),
            EntityBody::State(st) => st.component.key(),
            EntityBody::Config(cfg) => cfg.component.key(),
            _ => return None,
        };
        self.entities.contains_key(&owner).then_some(owner)
    }

    /// Return the cycle-safe ancestor chain starting at `cmp_key` and walking `Component.parent`,
    /// stopping before any unresolved component key absent from `self.entities`.
    #[must_use]
    pub fn component_ancestors(&self, cmp_key: &EntityKey) -> Vec<EntityKey> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        let mut cur = Some(cmp_key.clone());
        while let Some(key) = cur {
            let Some(entity) = self.entities.get(&key) else {
                break;
            };
            if !seen.insert(key.clone()) {
                break;
            }
            out.push(key);
            cur = entity
                .as_component()
                .and_then(|c| c.parent.as_ref())
                .map(|p| p.key());
        }
        out
    }

    /// Return `root` and every transitive child component declaring `parent` within its subtree.
    /// Returns an empty set when `root` is absent from `self.entities`.
    #[must_use]
    pub fn component_subtree(&self, root: &EntityKey) -> BTreeSet<EntityKey> {
        let mut visited = BTreeSet::new();
        if !self.entities.contains_key(root) {
            return visited;
        }
        let mut stack = vec![root.clone()];
        while let Some(cur) = stack.pop() {
            if !visited.insert(cur.clone()) {
                continue;
            }
            for edge in self.incoming(&cur) {
                if edge.rel == EdgeRel::Parent
                    && edge.src.kind == EntityKind::Component
                    && self.entities.contains_key(&edge.src)
                {
                    stack.push(edge.src.clone());
                }
            }
        }
        visited
    }

    /// Compute the inherited, subtree-expanded forbidden component map with declaring provenance
    /// for every `Component`.
    ///
    /// When multiple inherited or subtree-expanded `forbids` entries cover the same forbidden
    /// target, precedence resolves deterministically by:
    /// 1. nearest declaring ancestor of the source component (`0` = declared directly on `source`),
    /// 2. most specific declared target ancestor of the forbidden component (`0` = exact match),
    /// 3. canonical key order of `(declared_by, declared_target)`.
    #[must_use]
    pub fn forbidden_component_origins(
        &self,
    ) -> BTreeMap<EntityKey, BTreeMap<EntityKey, ForbiddenOrigin>> {
        type OriginRank = (usize, usize, EntityKey, EntityKey);

        let mut out = BTreeMap::new();
        for key in self
            .entities
            .keys()
            .filter(|k| k.kind == EntityKind::Component)
        {
            let mut best: BTreeMap<EntityKey, (OriginRank, ForbiddenOrigin)> = BTreeMap::new();
            for (anc_depth, anc) in self.component_ancestors(key).into_iter().enumerate() {
                let Some(cmp) = self.entities.get(&anc).and_then(Entity::as_component) else {
                    continue;
                };
                for entry in &cmp.forbids {
                    let declared_target = entry.target.key();
                    for desc in self.component_subtree(&declared_target) {
                        let target_depth = self
                            .component_ancestors(&desc)
                            .iter()
                            .position(|a| a == &declared_target)
                            .unwrap_or(usize::MAX);
                        let rank = (
                            anc_depth,
                            target_depth,
                            anc.clone(),
                            declared_target.clone(),
                        );
                        let replace = best
                            .get(&desc)
                            .is_none_or(|(prev_rank, _)| rank < *prev_rank);
                        if replace {
                            best.insert(
                                desc,
                                (
                                    rank,
                                    ForbiddenOrigin {
                                        declared_by: anc.clone(),
                                        entry: entry.clone(),
                                    },
                                ),
                            );
                        }
                    }
                }
            }
            let origins = best
                .into_iter()
                .map(|(target, (_, origin))| (target, origin))
                .collect();
            out.insert(key.clone(), origins);
        }
        out
    }

    /// Compute the inherited, subtree-expanded forbidden component set for every `Component`.
    #[must_use]
    pub fn forbidden_components(&self) -> BTreeMap<EntityKey, BTreeSet<EntityKey>> {
        self.forbidden_component_origins()
            .into_iter()
            .map(|(src, origins)| (src, origins.into_keys().collect()))
            .collect()
    }

    /// True iff `entity_key` lies within `scope` directly, via its owning component ancestor chain,
    /// or (for `Invariant`/`Constraint`) via overlapping declared `scope` targets.
    #[must_use]
    pub fn entity_in_scope(&self, entity_key: &EntityKey, scope: &[EntityKey]) -> bool {
        if scope.contains(entity_key) {
            return true;
        }
        if let Some(owner) = self.owning_component(entity_key)
            && self
                .component_ancestors(&owner)
                .iter()
                .any(|cmp| scope.contains(cmp))
        {
            return true;
        }
        if let Some(entity) = self.entities.get(entity_key) {
            let declared_scope = match &entity.body {
                EntityBody::Invariant(inv) => inv.scope.as_slice(),
                EntityBody::Constraint(con) => con.scope.as_slice(),
                _ => &[],
            };
            if declared_scope.iter().any(|target| scope.contains(target)) {
                return true;
            }
        }
        false
    }

    /// Look up entities matching an exact key (`component.aof`, `component:aof`, `aof`) or substring.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<&Entity> {
        if let Some(exact) = self.resolve_exact(query) {
            return vec![exact];
        }
        let needle = query.to_ascii_lowercase();
        self.entities
            .values()
            .filter(|e| {
                e.key.id.as_str().to_ascii_lowercase().contains(&needle)
                    || e.key.to_string().to_ascii_lowercase().contains(&needle)
                    || e.title.to_ascii_lowercase().contains(&needle)
                    || e.headline()
                        .is_some_and(|h| h.to_ascii_lowercase().contains(&needle))
            })
            .collect()
    }

    /// Resolve an exact entity reference like `component.aof`, `component:aof`, or unambiguous
    /// bare ID (`aof`).
    #[must_use]
    pub fn resolve_exact(&self, query: &str) -> Option<&Entity> {
        if let Ok(key) = EntityKey::from_str(query)
            && let Some(entity) = self.entities.get(&key)
        {
            return Some(entity);
        }
        let mut matches = self.entities.values().filter(|e| e.key.id == query);
        let entity = matches.next()?;
        matches.next().is_none().then_some(entity)
    }

    /// Resolve `query` to a single unique [`Entity`], falling back from exact match to substring search.
    ///
    /// # Errors
    /// Returns [`ResolveEntityError::NotFound`] or [`ResolveEntityError::Ambiguous`].
    pub fn resolve_unique(&self, query: &str) -> Result<&Entity, ResolveEntityError> {
        if let Some(exact) = self.resolve_exact(query) {
            return Ok(exact);
        }
        let matches = self.search(query);
        match matches.as_slice() {
            [] => Err(ResolveEntityError::NotFound(query.to_string())),
            [single] => Ok(single),
            many => Err(ResolveEntityError::Ambiguous {
                query: query.to_string(),
                candidates: many.iter().map(|e| e.key.clone()).collect(),
            }),
        }
    }

    /// Top-level components (no `parent` and not `external`) for System Map zoom.
    #[must_use]
    pub fn root_components(&self) -> Vec<&Entity> {
        self.entities
            .values()
            .filter(|e| {
                e.as_component()
                    .is_some_and(|cmp| cmp.parent.is_none() && !cmp.is_external())
            })
            .collect()
    }

    /// Return sorted, deduplicated entity keys gated on `key` via `when` config gates.
    #[must_use]
    pub fn config_dependents_of(&self, key: &EntityKey) -> Vec<EntityKey> {
        let mut out: Vec<EntityKey> = self
            .incoming(key)
            .iter()
            .filter(|e| e.rel == EdgeRel::When)
            .map(|e| e.src.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Return resolved `when` configuration gates declared directly on `key`.
    #[must_use]
    pub fn entity_config_gates(&self, key: &EntityKey) -> Vec<ConfigGateSpec> {
        let Some(entity) = self.entities.get(key) else {
            return Vec::new();
        };
        let mut gates: Vec<ConfigGateSpec> = entity
            .config_gates()
            .iter()
            .map(|gate| {
                let cfg = self
                    .entities
                    .get(&gate.config.key())
                    .and_then(Entity::as_config);
                ConfigGateSpec {
                    gate: gate.clone(),
                    default_value: cfg.and_then(|c| c.default.clone()),
                    set_at: cfg.map(|c| c.set_at),
                }
            })
            .collect();
        gates.sort();
        gates.dedup();
        gates
    }

    /// Return quantitative [`ParsedBound`] thresholds declared directly on `key`.
    #[must_use]
    pub fn bounds_for_entity(&self, key: &EntityKey) -> Vec<ParsedBound> {
        let Some(entity) = self.entities.get(key) else {
            return Vec::new();
        };
        entity
            .bounds()
            .iter()
            .map(|b| ParsedBound {
                owner: key.clone(),
                unit: self
                    .entities
                    .get(&b.measure.key())
                    .and_then(Entity::as_measure)
                    .map(|measure| measure.unit.clone()),
                bound: b.clone(),
            })
            .collect()
    }

    /// Return all [`ParsedBound`] thresholds across the graph that reference `msr_key`.
    #[must_use]
    pub fn bounds_for_measure(&self, msr_key: &EntityKey) -> Vec<ParsedBound> {
        let mut out = Vec::new();
        for edge in self.incoming(msr_key) {
            if edge.rel != EdgeRel::Bounds {
                continue;
            }
            for bound in self.bounds_for_entity(&edge.src) {
                if bound.bound.measure == *msr_key {
                    out.push(bound);
                }
            }
        }
        out
    }

    /// Return relevant [`ParsedBound`]s for `key` (inbound bounds for `Measure`, direct bounds otherwise).
    #[must_use]
    pub fn bounds_for(&self, key: &EntityKey) -> Vec<ParsedBound> {
        if key.kind == EntityKind::Measure {
            self.bounds_for_measure(key)
        } else {
            self.bounds_for_entity(key)
        }
    }

    /// Return the grouped [`ParsedTradeoff`] projection for a `Tradeoff` entity.
    #[must_use]
    pub fn tradeoff(&self, trd_key: &EntityKey) -> Option<ParsedTradeoff> {
        let entity = self.entities.get(trd_key)?;
        let trd = entity.as_tradeoff()?;
        let mut citing_decisions: Vec<EntityKey> = self
            .incoming(trd_key)
            .iter()
            .filter(|e| e.rel == EdgeRel::MotivatedBy && e.src.kind == EntityKind::Decision)
            .map(|e| e.src.clone())
            .collect();
        citing_decisions.sort();
        citing_decisions.dedup();

        Some(ParsedTradeoff {
            key: trd_key.clone(),
            title: entity.title.clone(),
            statement: entity.statement.clone(),
            rationale: entity.rationale.clone(),
            spec: trd.clone(),
            citing_decisions,
        })
    }

    /// Return all [`ParsedTradeoff`]s where `target` appears in `via`, any `side.item`,
    /// or any `side.measures`.
    #[must_use]
    pub fn tradeoffs_involving(&self, target: &EntityKey) -> Vec<ParsedTradeoff> {
        let trd_keys: BTreeSet<&EntityKey> = self
            .incoming(target)
            .iter()
            .filter(|e| {
                e.src.kind == EntityKind::Tradeoff && matches!(e.rel, EdgeRel::Via | EdgeRel::Sides)
            })
            .map(|e| &e.src)
            .collect();
        trd_keys
            .into_iter()
            .filter_map(|k| self.tradeoff(k))
            .collect()
    }

    /// Return relevant [`ParsedTradeoff`]s for `key`, prepending `key` itself when `key` is a
    /// `Tradeoff` and including motivated tradeoffs when `key` is a `Decision`.
    #[must_use]
    pub fn tradeoffs_for(&self, key: &EntityKey) -> Vec<ParsedTradeoff> {
        let mut tradeoffs = self.tradeoffs_involving(key);
        if key.kind == EntityKind::Tradeoff
            && let Some(self_trd) = self.tradeoff(key)
            && !tradeoffs.iter().any(|t| t.key == self_trd.key)
        {
            tradeoffs.insert(0, self_trd);
        }
        if let Some(dec) = self.entities.get(key).and_then(Entity::as_decision) {
            for target in &dec.motivated_by {
                if target.kind == EntityKind::Tradeoff
                    && !tradeoffs.iter().any(|t| t.key == *target)
                    && let Some(trd) = self.tradeoff(target)
                {
                    tradeoffs.push(trd);
                }
            }
        }
        tradeoffs
    }

    /// Compute the cycle-safe transitive call, state read/write, effect, and config-gate closure
    /// for an `Operation`.
    #[must_use]
    pub fn transitive_closure_for_op(&self, op_key: &EntityKey) -> OpTransitiveClosure {
        let Some(op) = self.entities.get(op_key).and_then(Entity::as_operation) else {
            return OpTransitiveClosure::default();
        };

        let direct_reads: BTreeSet<EntityKey> = op.reads.iter().map(|s| s.key()).collect();
        let direct_writes: BTreeSet<EntityKey> = op.writes.iter().map(|s| s.key()).collect();
        let direct_effects = op.effects.has.clone();

        struct CallDfs<'a> {
            graph: &'a Graph,
            visited: BTreeSet<EntityKey>,
            on_stack: BTreeSet<EntityKey>,
            called_ops: BTreeSet<EntityKey>,
            has_cycle: bool,
        }

        impl CallDfs<'_> {
            fn visit(&mut self, cur: &EntityKey) {
                self.visited.insert(cur.clone());
                self.on_stack.insert(cur.clone());
                if let Some(op) = self.graph.entities.get(cur).and_then(Entity::as_operation) {
                    for callee_ref in &op.calls {
                        let callee = callee_ref.key();
                        self.called_ops.insert(callee.clone());
                        if self.on_stack.contains(&callee) {
                            self.has_cycle = true;
                        } else if !self.visited.contains(&callee)
                            && self.graph.entities.contains_key(&callee)
                        {
                            self.visit(&callee);
                        }
                    }
                }
                self.on_stack.remove(cur);
            }
        }

        let mut dfs = CallDfs {
            graph: self,
            visited: BTreeSet::new(),
            on_stack: BTreeSet::new(),
            called_ops: BTreeSet::new(),
            has_cycle: false,
        };
        dfs.visit(op_key);

        let mut reads = direct_reads.clone();
        let mut writes = direct_writes.clone();
        let mut effects = direct_effects.clone();
        let mut config_gates: BTreeSet<ConfigGateSpec> =
            self.entity_config_gates(op_key).into_iter().collect();

        for callee in &dfs.called_ops {
            if let Some(callee_op) = self.entities.get(callee).and_then(Entity::as_operation) {
                reads.extend(callee_op.reads.iter().map(|s| s.key()));
                writes.extend(callee_op.writes.iter().map(|s| s.key()));
                effects.extend(callee_op.effects.has.iter().copied());
                config_gates.extend(self.entity_config_gates(callee));
            }
        }

        OpTransitiveClosure {
            called_ops: dfs.called_ops,
            direct_reads,
            reads,
            direct_writes,
            writes,
            direct_effects,
            effects,
            config_gates,
            has_cycle: dfs.has_cycle,
        }
    }

    /// Return deduplicated governing `Decision`s for `key`, its owning component hierarchy, and
    /// (for `Invariant`s, `Requirement`s, and `Constraint`s) decisions `motivated_by` `key`.
    #[must_use]
    pub fn decisions_for(&self, key: &EntityKey) -> Vec<GoverningDecision> {
        let mut scope_targets = BTreeSet::new();
        scope_targets.insert(key.clone());

        if let Some(owner) = self.owning_component(key) {
            scope_targets.extend(self.component_ancestors(&owner));
        }

        let mut decision_keys = BTreeSet::new();
        for target in scope_targets {
            for edge in self.incoming(&target) {
                if edge.rel == EdgeRel::Governs && edge.src.kind == EntityKind::Decision {
                    decision_keys.insert(edge.src.clone());
                }
            }
        }

        if matches!(
            key.kind,
            EntityKind::Invariant | EntityKind::Requirement | EntityKind::Constraint
        ) {
            for edge in self.incoming(key) {
                if edge.rel == EdgeRel::MotivatedBy && edge.src.kind == EntityKind::Decision {
                    decision_keys.insert(edge.src.clone());
                }
            }
        }

        decision_keys
            .into_iter()
            .filter_map(|key| GoverningDecision::from_entity(self.entities.get(&key)?))
            .collect()
    }

    /// Enrich a single [`Diagnostic`] with governing decisions and agent guidance.
    #[must_use]
    pub fn enrich_diagnostic(&self, diag: &Diagnostic) -> AgentDiagnostic {
        let governing_decisions = diag
            .entity
            .as_ref()
            .map(|k| self.decisions_for(k))
            .unwrap_or_default();
        diag.enrich(governing_decisions)
    }

    /// Enrich a slice of [`Diagnostic`]s into [`AgentDiagnostic`]s.
    #[must_use]
    pub fn enrich_diagnostics(&self, diags: &[Diagnostic]) -> Vec<AgentDiagnostic> {
        diags.iter().map(|d| self.enrich_diagnostic(d)).collect()
    }
}
