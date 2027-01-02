//! In-memory AEL semantic graph, typed relations, index builders, transitive queries,
//! and diagnostic enrichment.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_with::{DeserializeFromStr, DisplayFromStr, SerializeDisplay, serde_as};

use crate::diagnostics::{AgentDiagnostic, Diagnostic, GoverningDecision, Severity, SourceLoc};
use crate::entity::{
    AnchorLocs, CodeRef, ComponentForbid, Confidentiality, DataIntegrity, Entity, EntityBody,
    EntityKey, EntityKind, FileRef, Gap, GlobRef, ImplBinding, InvariantCategory, InvariantRef,
    MergedImplBinding, MergedSecurityBinding, PackId, PackageRef, Privilege, SecurityBinding,
    SymbolRef, TradeoffSpec, VerifierAnchor, VerifierRef,
};
use crate::paths::{OwnerGlob, OwnerGlobSet};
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
    Scope,
    Assumes,
    Parent,
    Uses,
    Forbids,
    ForbidsPer,
    Implements,
    Satisfies,
    Preserves,
    DerivedFrom,
    Transitions,
    Owner,
    ExposedOn,
    Calls,
    Reads,
    Writes,
    Sanitizes,
    TriggeredBy,
    Recovers,
    Steps,
    MotivatedBy,
    Affects,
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

    /// Human-readable phrase for this relation read from the target's side (e.g. `"parent of"`, `"read by"`).
    ///
    /// Mirrors the Workbench reference headings in `ui/src/document/references.ts`. Returns `None`
    /// for repo-local extension relations (`EdgeRel::Extra`).
    #[must_use]
    pub const fn inverse_label(&self) -> Option<&'static str> {
        match self {
            Self::Scope => Some("in scope of"),
            Self::Assumes => Some("assumed by"),
            Self::Parent => Some("parent of"),
            Self::Uses => Some("used by"),
            Self::Forbids => Some("forbidden to"),
            Self::ForbidsPer => Some("forbid basis for"),
            Self::Implements => Some("implemented by"),
            Self::Satisfies => Some("satisfied by"),
            Self::Preserves => Some("preserved by"),
            Self::DerivedFrom => Some("derived into"),
            Self::Transitions => Some("drives"),
            Self::Owner => Some("owns"),
            Self::ExposedOn => Some("exposes"),
            Self::Calls => Some("called by"),
            Self::Reads => Some("read by"),
            Self::Writes => Some("written by"),
            Self::Sanitizes => Some("sanitized by"),
            Self::TriggeredBy => Some("triggers"),
            Self::Recovers => Some("recovered by"),
            Self::Steps => Some("step of"),
            Self::MotivatedBy => Some("motivates"),
            Self::Affects => Some("affected by"),
            Self::Via => Some("mediates"),
            Self::Sides => Some("traded off in"),
            Self::Extra(_) => None,
        }
    }
}

/// True iff a `code` entry variant is legal for the target kind.
fn code_entry_allowed(kind: EntityKind, item: &CodeRef) -> bool {
    match kind {
        EntityKind::Extern => matches!(item, CodeRef::Package(_)),
        EntityKind::Component => matches!(
            item,
            CodeRef::Glob(_) | CodeRef::File(_) | CodeRef::Symbol(_)
        ),
        EntityKind::Operation | EntityKind::Interface | EntityKind::State | EntityKind::Flow => {
            matches!(item, CodeRef::Symbol(_) | CodeRef::File(_))
        }
        _ => false,
    }
}

fn code_entry_kind(item: &CodeRef) -> &'static str {
    match item {
        CodeRef::Symbol(_) => "symbol",
        CodeRef::File(_) => "file",
        CodeRef::Glob(_) => "glob",
        CodeRef::Package(_) => "package",
    }
}

fn repeated_bind(schema: &str, target: &EntityKey, loc: Option<SourceLoc>) -> Diagnostic {
    Diagnostic::new(
        Rule::SpecInvalidBind,
        format!("{target} has more than one `{schema}`. Write one, with every entry in it."),
    )
    .with_entity(target.clone())
    .with_loc(loc)
}

/// Sort and deduplicate the entries of one `impl.Bind`. Globs with the same pattern collapse into
/// one that keeps the first purpose.
fn normalize_impl_binding(
    entries: Vec<CodeRef>,
    mut verifiers: Vec<VerifierRef>,
    mut gaps: Vec<Gap>,
    loc: Option<SourceLoc>,
) -> MergedImplBinding {
    let mut glob_purposes: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut code = Vec::with_capacity(entries.len());
    for item in entries {
        match item {
            CodeRef::Glob(glob) => {
                let purpose = glob_purposes.entry(glob.pattern).or_default();
                *purpose = purpose.take().or(glob.purpose);
            }
            other => code.push(other),
        }
    }
    code.extend(
        glob_purposes
            .into_iter()
            .map(|(pattern, purpose)| CodeRef::Glob(GlobRef { pattern, purpose })),
    );
    code.sort();
    code.dedup();
    verifiers.sort();
    verifiers.dedup();
    for gap in &mut gaps {
        gap.reason = gap.reason.trim().to_owned();
    }
    gaps.sort();
    gaps.dedup();
    MergedImplBinding {
        code,
        verifiers,
        gaps,
        locs: loc.into_iter().collect(),
    }
}

fn describe_bind_target(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Component => "a component",
        EntityKind::Extern => "an extern",
        EntityKind::Operation => "an operation",
        EntityKind::Interface => "an interface",
        EntityKind::State => "a state",
        EntityKind::Flow => "a flow",
        _ => "this target",
    }
}

/// Hint appended to a `spec/unresolved-ref` diagnostic when a `ref.Component` misses while an
/// `ael.Extern` with the same ID exists (or vice versa).
pub(crate) fn component_extern_ref_hint(
    entities: &BTreeMap<EntityKey, Entity>,
    dst_key: &EntityKey,
    field: &str,
) -> String {
    match dst_key.kind {
        EntityKind::Component => {
            let alt = EntityKey::from_id(EntityKind::Extern, dst_key.id.clone());
            if !entities.contains_key(&alt) {
                return String::new();
            }
            if matches!(field, "parent" | "owner") {
                format!(
                    "; `{}` is declared with `ael.Extern`, and `{field}` accepts only an `ael.Component`",
                    dst_key.id
                )
            } else {
                format!(
                    "; `{}` is declared with `ael.Extern`: write `ref.Extern(\"{}\")`",
                    dst_key.id, dst_key.id
                )
            }
        }
        EntityKind::Extern => {
            let alt = EntityKey::from_id(EntityKind::Component, dst_key.id.clone());
            if !entities.contains_key(&alt) {
                return String::new();
            }
            if field == "triggered_by" {
                format!(
                    "; `{}` is declared with `ael.Component`, and `triggered_by` accepts only an `ael.Operation`, `ael.State`, or `ael.Extern`",
                    dst_key.id
                )
            } else {
                format!(
                    "; `{}` is declared with `ael.Component`: write `ref.Component(\"{}\")`",
                    dst_key.id, dst_key.id
                )
            }
        }
        _ => String::new(),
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
    /// Declared `forbids` entry carrying `target`, optional `per` rule, and optional `reason`.
    pub entry: ComponentForbid,
}

impl From<(&EntityKey, &ComponentForbid)> for ForbiddenOrigin {
    fn from((declared_by, entry): (&EntityKey, &ComponentForbid)) -> Self {
        Self {
            declared_by: declared_by.clone(),
            entry: entry.clone(),
        }
    }
}

impl ForbiddenOrigin {
    /// Format a concise diagnostic detail suffix citing inherited provenance, the `per` rule,
    /// and/or `reason`. Returns an empty string for a direct bare `forbids` edge.
    #[must_use]
    pub fn format_detail(&self, source_cmp: &EntityKey) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        if self.declared_by != *source_cmp {
            let _ = write!(out, " (inherited from `{}`)", self.declared_by);
        }
        if let Some(rule) = &self.entry.per {
            let _ = write!(out, " [per: {rule}]");
        }
        if let Some(reason) = self.entry.reason.as_deref()
            && !reason.is_empty()
        {
            let _ = write!(out, " — {reason}");
        }
        out
    }
}

/// `forbids` declarations inherited by one source component, nearest source first.
/// Reuse this view when checking several imports from the same owner.
pub struct ComponentForbids<'g> {
    graph: &'g Graph,
    layers: Vec<(&'g EntityKey, &'g [ComponentForbid])>,
}

impl<'g> ComponentForbids<'g> {
    /// Whether no resolved component target is forbidden.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.layers.iter().any(|(_, entries)| {
            entries
                .iter()
                .any(|entry| self.graph.entities.contains_key(&entry.key()))
        })
    }

    /// Declaring component and winning entry for one target, in source then target depth order.
    /// Each depth identifies a unique ancestor. The first duplicate at that depth wins.
    #[must_use]
    pub fn origin(&self, target: &EntityKey) -> Option<(&'g EntityKey, &'g ComponentForbid)> {
        if self.layers.is_empty() {
            return None;
        }
        let targets = self.graph.component_ancestors(target);
        for &(declared_by, entries) in &self.layers {
            for ancestor in &targets {
                if let Some(entry) = entries.iter().find(|entry| entry.target == *ancestor) {
                    return Some((declared_by, entry));
                }
            }
        }
        None
    }

    /// Expand only subtrees forbidden by this source, retaining the winning declaration per target.
    pub fn expanded(
        &self,
    ) -> impl Iterator<Item = (EntityKey, (&'g EntityKey, &'g ComponentForbid))> {
        let mut best = BTreeMap::new();
        for (source_depth, &(declared_by, entries)) in self.layers.iter().enumerate() {
            for entry in entries {
                for target in self.graph.component_subtree(&entry.key()) {
                    let target_depth = self
                        .graph
                        .component_ancestors(&target)
                        .iter()
                        .position(|ancestor| entry.target == *ancestor)
                        .expect("subtree member descends from its root");
                    let rank = (source_depth, target_depth);
                    if best
                        .get(&target)
                        .is_none_or(|(previous, _)| rank < *previous)
                    {
                        best.insert(target, (rank, (declared_by, entry)));
                    }
                }
            }
        }
        best.into_iter().map(|(key, (_, origin))| (key, origin))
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

/// Transitive call and state read/write closure for an `Operation`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpTransitiveClosure {
    pub called_ops: BTreeSet<EntityKey>,
    pub direct_reads: BTreeSet<EntityKey>,
    pub reads: BTreeSet<EntityKey>,
    pub direct_writes: BTreeSet<EntityKey>,
    pub writes: BTreeSet<EntityKey>,
    pub has_cycle: bool,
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

/// Lazy cache for compiled component ownership globs. `Debug` ignores cache population so
/// deserialized and freshly built graphs format identically.
#[derive(Clone, Default)]
struct CachedOwnerGlobs(OnceLock<OwnerGlobSet>);

impl fmt::Debug for CachedOwnerGlobs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CachedOwnerGlobs")
    }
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
    /// Authored lines of the anchors in [`Self::impl_bindings`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub anchor_locs: BTreeMap<EntityKey, AnchorLocs>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub security_bindings: BTreeMap<EntityKey, MergedSecurityBinding>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub enabled_packs: BTreeSet<PackId>,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(skip)]
    owner_globs: CachedOwnerGlobs,
}

/// Authored lines that are finer than the one of a declaration, for diagnostics.
///
/// Whatever has no entry is reported at its declaration.
#[derive(Debug, Clone, Default)]
pub struct AuthoredLocs {
    /// Anchors of the `impl.Bind` of each entity.
    pub anchors: BTreeMap<EntityKey, AnchorLocs>,
    /// References whose target is not declared.
    pub references: BTreeMap<Edge, SourceLoc>,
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

    /// Build a validated graph from evaluated entities, the `impl.Bind` and `security.Bind` split
    /// off each entity, enabled packs, and pre-existing diagnostics.
    ///
    /// An entity has at most one binding of each pack: a second one is reported as
    /// [`Rule::SpecInvalidBind`] and ignored.
    #[must_use]
    pub fn build_with_overlays(
        entities: Vec<Entity>,
        impl_binds: Vec<ImplBinding>,
        security_binds: Vec<SecurityBinding>,
        enabled_packs: BTreeSet<PackId>,
        diagnostics: Vec<Diagnostic>,
    ) -> Self {
        Self::build_with_locs(
            entities,
            impl_binds,
            security_binds,
            AuthoredLocs::default(),
            enabled_packs,
            diagnostics,
        )
    }

    /// Like [`Self::build_with_overlays`], with the authored lines of anchors and references, so
    /// that a diagnostic about one points to it.
    #[must_use]
    pub fn build_with_locs(
        entities: Vec<Entity>,
        impl_binds: Vec<ImplBinding>,
        security_binds: Vec<SecurityBinding>,
        locs: AuthoredLocs,
        enabled_packs: BTreeSet<PackId>,
        mut diagnostics: Vec<Diagnostic>,
    ) -> Self {
        let AuthoredLocs {
            anchors: anchor_locs,
            references: reference_locs,
        } = locs;
        let mut entity_map: BTreeMap<EntityKey, Entity> = BTreeMap::new();
        for entity in entities {
            if let Some(first) = entity_map.get(&entity.key) {
                let first_loc = first.loc.as_ref().map_or_else(String::new, |loc| {
                    format!(", first declared at {}:{}", loc.file.display(), loc.line)
                });
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecDuplicateId,
                        format!("duplicate entity {}{first_loc}", entity.key),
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
                let edge = Edge {
                    src: src_key.clone(),
                    rel,
                    dst: dst_key.clone(),
                };
                if !entity_map.contains_key(&dst_key) {
                    let loc = reference_locs.get(&edge).or(entity.loc.as_ref()).cloned();
                    let hint = component_extern_ref_hint(&entity_map, &dst_key, edge.rel.as_str());
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecUnresolvedRef,
                            format!(
                                "{src_key} references unresolved target {dst_key} in `{}`{hint}",
                                edge.rel
                            ),
                        )
                        .with_entity(src_key.clone())
                        .with_loc(loc),
                    );
                }
                forward
                    .entry(src_key.clone())
                    .or_default()
                    .push(edge.clone());
                reverse.entry(dst_key).or_default().push(edge);
            }
        }

        // Validate and normalize every `impl.Bind`.
        let mut impl_bindings: BTreeMap<EntityKey, MergedImplBinding> = BTreeMap::new();
        // Compile each accepted component ownership glob once with its anchor source location.
        let mut compiled_globs: BTreeMap<EntityKey, BTreeMap<String, Option<OwnerGlob>>> =
            BTreeMap::new();
        let mut bound = BTreeSet::new();
        for bind in impl_binds {
            if !bound.insert(bind.target.clone()) {
                diagnostics.push(repeated_bind("impl.Bind", &bind.target, bind.loc.clone()));
                continue;
            }
            if !entity_map.contains_key(&bind.target) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecUnresolvedRef,
                        format!("impl.Bind references unresolved target {}", bind.target),
                    )
                    .with_entity(bind.target.clone())
                    .with_loc(bind.loc.clone()),
                );
                continue;
            }

            // Per-instance variant constraints (`code` variants by target kind) are validated here
            // so direct model construction and KCL lowering agree.
            let locs = anchor_locs.get(&bind.target);
            let mut valid_code = Vec::new();
            for item in bind.code {
                let item_loc = || {
                    locs.and_then(|locs| locs.code(&item))
                        .or(bind.loc.as_ref())
                        .cloned()
                };
                if !code_entry_allowed(bind.target.kind, &item) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecInvalidBind,
                            format!(
                                "`impl.Bind.code` entry `{}` is not valid for {}",
                                code_entry_kind(&item),
                                describe_bind_target(bind.target.kind)
                            ),
                        )
                        .with_entity(bind.target.clone())
                        .with_loc(item_loc()),
                    );
                    continue;
                }
                if let CodeRef::Glob(glob) = &item
                    && bind.target.kind == EntityKind::Component
                {
                    let slot = compiled_globs.entry(bind.target.clone()).or_default();
                    if let Some(existing) = slot.get(&glob.pattern) {
                        if existing.is_some() {
                            valid_code.push(item);
                        }
                        continue;
                    }
                    match OwnerGlob::compile(&glob.pattern) {
                        Ok(compiled) => {
                            slot.insert(glob.pattern.clone(), Some(compiled));
                            valid_code.push(item);
                        }
                        Err(error) => {
                            slot.insert(glob.pattern.clone(), None);
                            diagnostics.push(
                                Diagnostic::new(
                                    Rule::SpecInvalidBind,
                                    format!(
                                        "Invalid ownership glob `{}` for {}: {error}",
                                        glob.pattern, bind.target
                                    ),
                                )
                                .with_entity(bind.target.clone())
                                .with_loc(item_loc()),
                            );
                        }
                    }
                    continue;
                }
                valid_code.push(item);
            }

            if !valid_code.is_empty() || !bind.verifiers.is_empty() || !bind.gaps.is_empty() {
                let binding =
                    normalize_impl_binding(valid_code, bind.verifiers, bind.gaps, bind.loc);
                impl_bindings.insert(bind.target, binding);
            }
        }

        // `compiled_globs` is already sorted by `(EntityKey, pattern)`, matching `owned_globs`.
        let mut owner_globs = OwnerGlobSet::default();
        for (key, patterns) in compiled_globs {
            for compiled in patterns.into_values().flatten() {
                owner_globs.insert(key.clone(), compiled);
            }
        }

        // Validate every `security.Bind`, and index `sanitizes` edges.
        let mut security_bindings: BTreeMap<EntityKey, MergedSecurityBinding> = BTreeMap::new();
        let mut classified = BTreeSet::new();
        for bind in security_binds {
            if !classified.insert(bind.target.clone()) {
                diagnostics.push(repeated_bind(
                    "security.Bind",
                    &bind.target,
                    bind.loc.clone(),
                ));
                continue;
            }
            if !entity_map.contains_key(&bind.target) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecUnresolvedRef,
                        format!("security.Bind references unresolved target {}", bind.target),
                    )
                    .with_entity(bind.target.clone())
                    .with_loc(bind.loc.clone()),
                );
                continue;
            }

            // The compiler reports a field that does not fit the kind of its entity. Direct model
            // construction drops it here.
            match bind.target.kind {
                EntityKind::Component | EntityKind::Extern if bind.privilege.is_some() => {
                    security_bindings.insert(
                        bind.target,
                        MergedSecurityBinding {
                            privilege: bind.privilege,
                            ..Default::default()
                        },
                    );
                    continue;
                }
                EntityKind::Interface | EntityKind::State
                    if bind.integrity.is_some() || bind.confidentiality.is_some() =>
                {
                    security_bindings.insert(
                        bind.target,
                        MergedSecurityBinding {
                            integrity: bind.integrity,
                            confidentiality: bind.confidentiality,
                            ..Default::default()
                        },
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
                let edge = Edge {
                    src: bind.target.clone(),
                    rel: EdgeRel::Sanitizes,
                    dst: dst_key.clone(),
                };
                let Some(target_entity) = entity_map.get(&dst_key) else {
                    let mut diagnostic = finding(
                        Rule::SpecUnresolvedRef,
                        format!(
                            "security.Bind on {} references unresolved target {dst_key} in `sanitizes`",
                            bind.target
                        ),
                    );
                    if let Some(loc) = reference_locs.get(&edge) {
                        diagnostic = diagnostic.with_loc(Some(loc.clone()));
                    }
                    diagnostics.push(diagnostic);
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
                            "security.Bind on {} declares `sanitizes` targeting {dst_key} with category `{cat_desc}`; only `security` or `safety` invariants may be sanitized",
                            bind.target
                        ),
                    ));
                    continue;
                }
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

        let mut graph = Self {
            entities: entity_map,
            forward,
            reverse,
            impl_bindings,
            anchor_locs,
            security_bindings,
            enabled_packs,
            diagnostics: Vec::new(),
            owner_globs: CachedOwnerGlobs(OnceLock::from(owner_globs)),
        };

        RuleRunner::new(&graph, &mut diagnostics).run_all();
        graph.diagnostics = diagnostics;
        graph
    }

    /// Compiled ownership globs for every component `impl.Bind.code` glob entry.
    #[must_use]
    pub fn owner_globs(&self) -> &OwnerGlobSet {
        self.owner_globs.0.get_or_init(|| {
            let mut set = OwnerGlobSet::default();
            for (key, merged) in &self.impl_bindings {
                if key.kind == EntityKind::Component {
                    for glob in merged.glob_refs() {
                        if let Ok(compiled) = OwnerGlob::compile(&glob.pattern) {
                            set.insert(key.clone(), compiled);
                        }
                    }
                }
            }
            set
        })
    }

    /// Location of a `code` entry of `key`: its own line, else its `impl.Bind`, else the entity.
    #[must_use]
    pub fn code_loc(&self, key: &EntityKey, anchor: &CodeRef) -> Option<SourceLoc> {
        self.anchor_locs
            .get(key)
            .and_then(|locs| locs.code(anchor))
            .cloned()
            .or_else(|| self.impl_bind_loc(key))
    }

    /// Location of a `verifiers` entry of `key`: its own line, else its `impl.Bind`, else the
    /// entity.
    #[must_use]
    pub fn verifier_loc(&self, key: &EntityKey, anchor: &VerifierRef) -> Option<SourceLoc> {
        self.anchor_locs
            .get(key)
            .and_then(|locs| locs.verifier(anchor))
            .cloned()
            .or_else(|| self.impl_bind_loc(key))
    }

    /// Location of the `impl.Bind` of `key`, else of the entity.
    #[must_use]
    pub fn impl_bind_loc(&self, key: &EntityKey) -> Option<SourceLoc> {
        self.impl_bindings
            .get(key)
            .and_then(|binding| binding.locs.first())
            .or_else(|| self.entities.get(key)?.loc.as_ref())
            .cloned()
    }

    /// Repo-relative territory glob patterns attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn owned_globs(&self, key: &EntityKey) -> Vec<&str> {
        self.impl_bindings
            .get(key)
            .map(|binding| {
                binding
                    .glob_refs()
                    .map(|glob| glob.pattern.as_str())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Optional purpose attached to a specific territory glob on `key`.
    #[must_use]
    pub fn owned_glob_purpose(&self, key: &EntityKey, pattern: &str) -> Option<&str> {
        self.impl_bindings.get(key).and_then(|binding| {
            binding
                .glob_refs()
                .find(|glob| glob.pattern == pattern)
                .and_then(|glob| glob.purpose.as_deref())
        })
    }

    /// External package references attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn packages(&self, key: &EntityKey) -> Vec<&PackageRef> {
        self.impl_bindings
            .get(key)
            .map(|binding| binding.package_refs().collect())
            .unwrap_or_default()
    }

    /// Optional purpose attached to a specific external package on `key`.
    #[must_use]
    pub fn package_purpose(&self, key: &EntityKey, name: &str) -> Option<&str> {
        self.impl_bindings.get(key).and_then(|binding| {
            binding
                .package_refs()
                .find(|package| package.name == name)
                .and_then(|package| package.purpose.as_deref())
        })
    }

    /// Typed code entries attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn code_refs(&self, key: &EntityKey) -> &[CodeRef] {
        self.impl_bindings
            .get(key)
            .map_or(&[], |binding| binding.code.as_slice())
    }

    /// Repo-relative file references attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn file_refs(&self, key: &EntityKey) -> Vec<&FileRef> {
        self.impl_bindings
            .get(key)
            .map(|binding| binding.file_refs().collect())
            .unwrap_or_default()
    }

    /// Code symbol references attached to `key` via `impl.Bind.code`.
    #[must_use]
    pub fn symbol_refs(&self, key: &EntityKey) -> Vec<&SymbolRef> {
        self.impl_bindings
            .get(key)
            .map(|binding| binding.symbol_refs().collect())
            .unwrap_or_default()
    }

    /// Typed verification targets attached to `key` via `impl.Bind.verifiers`.
    #[must_use]
    pub fn verifier_refs(&self, key: &EntityKey) -> &[VerifierRef] {
        self.impl_bindings
            .get(key)
            .map_or(&[], |binding| binding.verifiers.as_slice())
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
                        EdgeRel::Steps | EdgeRel::TriggeredBy | EdgeRel::Recovers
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
            .is_some_and(|b| !b.gaps.is_empty())
    }

    /// True if any verifier is populated for `key` via `impl.Bind.verifiers`.
    #[must_use]
    pub fn has_verifiers_for(&self, key: &EntityKey) -> bool {
        self.impl_bindings
            .get(key)
            .is_some_and(MergedImplBinding::has_verifiers)
    }

    /// Normalized verifier descriptors flattened from `impl.Bind.verifiers`.
    #[must_use]
    pub fn verifiers_for(&self, key: &EntityKey) -> Vec<VerifierAnchor> {
        self.impl_bindings
            .get(key)
            .map(MergedImplBinding::verifier_anchors)
            .unwrap_or_default()
    }

    /// Execution privilege level attached to a `Component` via `security.Bind.privilege` (defaults to `internal`).
    #[must_use]
    pub fn component_privilege(&self, key: &EntityKey) -> Privilege {
        self.security_bindings
            .get(key)
            .and_then(|b| b.privilege)
            .unwrap_or_default()
    }

    /// Data integrity classification attached to an `Interface` or `State` via `security.Bind.integrity`
    /// (defaults to `trusted`).
    #[must_use]
    pub fn data_integrity(&self, key: &EntityKey) -> DataIntegrity {
        self.security_bindings
            .get(key)
            .and_then(|b| b.integrity)
            .unwrap_or_default()
    }

    /// Data confidentiality classification attached to an `Interface` or `State` via `security.Bind.confidentiality`
    /// (defaults to `internal`).
    #[must_use]
    pub fn data_confidentiality(&self, key: &EntityKey) -> Confidentiality {
        self.security_bindings
            .get(key)
            .and_then(|b| b.confidentiality)
            .unwrap_or_default()
    }

    /// Sanitized invariants attached to an `Operation` via `security.Bind.sanitizes`.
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

    /// Return the owning `Component` key for a `Component`, `Operation`, or `State` entity
    /// in O(1) directly from its typed specification, returning `None` if the owning component does
    /// not exist in `self.entities`.
    #[must_use]
    pub fn owning_component(&self, key: &EntityKey) -> Option<EntityKey> {
        let entity = self.entities.get(key)?;
        let owner = match &entity.body {
            EntityBody::Component(_) => return Some(key.clone()),
            _ => entity.owner()?.key(),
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
                .map(super::entity::TypedRef::key);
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

    /// Collect the source's own and inherited prohibitions without expanding their targets.
    #[must_use]
    pub fn component_forbids(&self, source: &EntityKey) -> ComponentForbids<'_> {
        let layers = self
            .component_ancestors(source)
            .into_iter()
            .filter_map(|ancestor| {
                let entity = &self.entities[&ancestor];
                let entries = &entity.as_component()?.forbids;
                (!entries.is_empty()).then_some((&entity.key, entries.as_slice()))
            })
            .collect();
        ComponentForbids {
            graph: self,
            layers,
        }
    }

    /// Find the highest-precedence forbidden origin for one component-to-component pair.
    #[must_use]
    pub fn forbidden_component_origin(
        &self,
        source: &EntityKey,
        target: &EntityKey,
    ) -> Option<ForbiddenOrigin> {
        self.component_forbids(source)
            .origin(target)
            .map(ForbiddenOrigin::from)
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
        self.entities
            .keys()
            .filter(|key| key.kind == EntityKind::Component)
            .map(|source| {
                let origins = self
                    .component_forbids(source)
                    .expanded()
                    .map(|(target, origin)| (target, ForbiddenOrigin::from(origin)))
                    .collect();
                (source.clone(), origins)
            })
            .collect()
    }

    /// True iff `entity_key` lies within `scope` directly, via its owning component ancestor chain,
    /// or (for an `Invariant`) via overlapping declared `scope` targets.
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
                _ => &[],
            };
            if declared_scope
                .iter()
                .any(|target| scope.iter().any(|key| target == key))
            {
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

    /// Top-level components (no `parent`) for System Map zoom.
    #[must_use]
    pub fn root_components(&self) -> Vec<&Entity> {
        self.entities
            .values()
            .filter(|e| e.as_component().is_some_and(|cmp| cmp.parent.is_none()))
            .collect()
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

    /// Return all [`ParsedTradeoff`]s where `target` appears in `via` or any `side.item`.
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
                if let crate::entity::DecisionMotivation::Tradeoff(trd_ref) = target {
                    let trd_key = trd_ref.key();
                    if !tradeoffs.iter().any(|t| t.key == trd_key)
                        && let Some(trd) = self.tradeoff(&trd_key)
                    {
                        tradeoffs.push(trd);
                    }
                }
            }
        }
        tradeoffs
    }

    /// Compute the cycle-safe transitive call and state read/write closure
    /// for an `Operation`.
    #[must_use]
    pub fn transitive_closure_for_op(&self, op_key: &EntityKey) -> OpTransitiveClosure {
        let Some(op) = self.entities.get(op_key).and_then(Entity::as_operation) else {
            return OpTransitiveClosure::default();
        };

        let direct_reads: BTreeSet<EntityKey> =
            op.reads.iter().map(super::entity::TypedRef::key).collect();
        let direct_writes: BTreeSet<EntityKey> =
            op.writes.iter().map(super::entity::TypedRef::key).collect();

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

        for callee in &dfs.called_ops {
            if let Some(callee_op) = self.entities.get(callee).and_then(Entity::as_operation) {
                reads.extend(callee_op.reads.iter().map(super::entity::TypedRef::key));
                writes.extend(callee_op.writes.iter().map(super::entity::TypedRef::key));
            }
        }

        OpTransitiveClosure {
            called_ops: dfs.called_ops,
            direct_reads,
            reads,
            direct_writes,
            writes,
            has_cycle: dfs.has_cycle,
        }
    }

    /// Return deduplicated governing `Decision`s for `key`, its owning component hierarchy, and
    /// (for `Invariant`s and `Requirement`s) decisions `motivated_by` `key`.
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
                if edge.rel == EdgeRel::Affects && edge.src.kind == EntityKind::Decision {
                    decision_keys.insert(edge.src.clone());
                }
            }
        }

        if matches!(key.kind, EntityKind::Invariant | EntityKind::Requirement) {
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
