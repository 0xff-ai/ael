//! Strongly typed AEL core domain entities, overlay bindings, kind-constrained references,
//! ontology enums, and raw JSON map conversion.

mod anchors;
mod vocab;

pub use anchors::*;
pub use vocab::*;

use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use serde_with::{DefaultOnNull, DeserializeFromStr, serde_as};
use smol_str::SmolStr;

use crate::diagnostics::SourceLoc;

/// Typed error returned when parsing or decoding AEL domain primitives and entities.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModelParseError {
    #[error("unknown {ty} value '{value}'")]
    UnknownEnumValue { ty: &'static str, value: String },
    #[error("entity id must be non-empty")]
    EmptyEntityId,
    #[error("invalid entity key '{input}': {reason}")]
    InvalidEntityKey { input: String, reason: &'static str },
    #[error("regime must set at least one field")]
    EmptyRegime,
    #[error("regime field `{0}` must list at least one value")]
    EmptyRegimeField(String),
    #[error("failed to decode {entity}: {detail}")]
    DecodeSpec { entity: String, detail: String },
}

/// Validated non-empty canonical entity ID (`Entity.id`).
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    DeserializeFromStr,
    derive_more::Deref,
    derive_more::AsRef,
    derive_more::Display,
)]
#[serde(transparent)]
#[deref(forward)]
#[as_ref(str)]
#[display("{_0}")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(with = "String"))]
pub struct EntityId(SmolStr);

impl EntityId {
    /// Construct a validated non-empty [`EntityId`].
    ///
    /// # Errors
    /// Returns [`ModelParseError::EmptyEntityId`] if `id` is empty.
    pub fn new(id: impl AsRef<str>) -> Result<Self, ModelParseError> {
        let id = id.as_ref();
        if id.is_empty() {
            return Err(ModelParseError::EmptyEntityId);
        }
        Ok(Self(SmolStr::new(id)))
    }

    /// Borrow the underlying string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl Borrow<str> for EntityId {
    fn borrow(&self) -> &str {
        self.0.as_str()
    }
}

impl FromStr for EntityId {
    type Err = ModelParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for EntityId {
    type Error = ModelParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl TryFrom<&str> for EntityId {
    type Error = ModelParseError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl PartialEq<str> for EntityId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for EntityId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for EntityId {
    fn eq(&self, other: &String) -> bool {
        self.0 == *other
    }
}

/// Top-level ontology layer owning an [`EntityKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum EntityLayer {
    Intent,
    Architecture,
    Behavior,
    Reasoning,
}

macro_rules! define_entities {
    (
        $(
            $variant:ident {
                name: $name:tt,
                schema: $schema:tt,
                ref_alias: $ref_alias:ident,
                tag: $tag:ident,
                spec: $spec:ident,
                accessor: $accessor:ident,
                layer: $layer:ident,
                fields: [$($field:literal),* $(,)?],
            }
        ),+ $(,)?
    ) => {
        /// The 11 canonical entity kinds in AEL.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        pub enum EntityKind {
            $(
                #[serde(rename = $name)]
                $variant,
            )+
        }

        impl EntityKind {
            /// All 11 canonical entity kinds in display order.
            pub const ALL: [Self; 11] = [$(Self::$variant),+];

            /// Obligations whose last verifier is protected by the semantic diff gate.
            pub const OBLIGATIONS: &'static [Self] = &[
                Self::Requirement, Self::Invariant, Self::Operation,
            ];

            /// Canonical lowercase entity kind name (e.g. `"requirement"`, `"component"`).
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }

            /// Name of the KCL schema that declares this kind, and of the `ael.ref` constructor that
            /// refers to it (e.g. `"Component"`, `"Extern"`).
            #[must_use]
            pub const fn schema_name(self) -> &'static str {
                match self {
                    $(Self::$variant => $schema,)+
                }
            }

            /// Resolve a core KCL schema name (e.g. `"Component"`, `"Extern"`) to an [`EntityKind`].
            #[must_use]
            pub fn from_schema_name(name: &str) -> Option<Self> {
                let leaf = name.rsplit('.').next().unwrap_or(name);
                match leaf {
                    $($schema => Some(Self::$variant),)+
                    _ => None,
                }
            }

            /// Canonical field names defined on this entity kind (excluding base `Entity` fields).
            #[must_use]
            pub const fn known_fields(self) -> &'static [&'static str] {
                match self {
                    $(Self::$variant => &[$($field),*],)+
                }
            }

            /// Ontology layer owning this entity kind.
            #[must_use]
            pub(crate) const fn layer(self) -> EntityLayer {
                match self {
                    $(Self::$variant => EntityLayer::$layer,)+
                }
            }

            /// True iff entities of this kind can declare code file/symbol grounding via `impl.Bind`.
            #[must_use]
            pub const fn is_anchorable(self) -> bool {
                self.is_structural()
            }

            /// True iff this kind belongs to the structural architecture/behavior layers.
            #[must_use]
            pub const fn is_structural(self) -> bool {
                matches!(self.layer(), EntityLayer::Architecture | EntityLayer::Behavior)
            }

            /// True iff this kind belongs to the intent or active-reasoning layers.
            #[must_use]
            pub const fn is_intent_or_reasoning(self) -> bool {
                matches!(self.layer(), EntityLayer::Intent | EntityLayer::Reasoning)
            }
        }

        /// Discriminated union of all 11 strongly typed core entity specifications.
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        pub enum EntityBody {
            $($variant($spec),)+
        }

        impl EntityBody {
            /// Return the [`EntityKind`] corresponding to this body variant.
            #[must_use]
            pub const fn kind(&self) -> EntityKind {
                match self {
                    $(Self::$variant(_) => EntityKind::$variant,)+
                }
            }

            fn from_spec_value(kind: EntityKind, val: Value) -> Result<Self, serde_json::Error> {
                match kind {
                    $(EntityKind::$variant => Ok(Self::$variant(serde_json::from_value(val)?)),)+
                }
            }

            fn to_spec_value(&self) -> Result<Value, serde_json::Error> {
                match self {
                    $(Self::$variant(s) => serde_json::to_value(s),)+
                }
            }
        }

        impl Entity {
            $(
                #[must_use]
                pub const fn $accessor(&self) -> Option<&$spec> {
                    match &self.body {
                        EntityBody::$variant(s) => Some(s),
                        _ => None,
                    }
                }
            )+
        }

        $(
            #[doc(hidden)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
            #[cfg_attr(feature = "schema", schemars(with = "<Self as RefKindSchema>::WireKind"))]
            pub struct $tag;

            impl RefKind for $tag {
                const KIND: EntityKind = EntityKind::$variant;
            }

            #[cfg(feature = "schema")]
            const _: () = {
                #[derive(schemars::JsonSchema)]
                #[schemars(rename = $schema, inline)]
                enum WireKind {
                    #[expect(dead_code, reason = "variant describes the serialized reference kind")]
                    #[schemars(rename = $name)]
                    Kind,
                }

                impl RefKindSchema for $tag {
                    type WireKind = WireKind;
                }
            };

            #[doc = concat!("Kind-constrained reference to an entity of kind [`EntityKind::", stringify!($variant), "`].")]
            pub type $ref_alias = TypedRef<$tag>;
        )+
    };
}

define_entities! {
    Requirement {
        name: "requirement",
        schema: "Requirement",
        ref_alias: RequirementRef,
        tag: RequirementTag,
        spec: RequirementSpec,
        accessor: as_requirement,
        layer: Intent,
        fields: [],
    },
    Invariant {
        name: "invariant",
        schema: "Invariant",
        ref_alias: InvariantRef,
        tag: InvariantTag,
        spec: InvariantSpec,
        accessor: as_invariant,
        layer: Intent,
        fields: ["category", "scope", "holds_in", "assumes"],
    },
    Component {
        name: "component",
        schema: "Component",
        ref_alias: ComponentRef,
        tag: ComponentTag,
        spec: ComponentSpec,
        accessor: as_component,
        layer: Architecture,
        fields: [
            "parent",
            "uses", "forbids", "implements", "satisfies", "preserves",
        ],
    },
    Extern {
        name: "extern",
        schema: "Extern",
        ref_alias: ExternRef,
        tag: ExternTag,
        spec: ExternSpec,
        accessor: as_extern,
        layer: Architecture,
        fields: ["implements"],
    },
    Interface {
        name: "interface",
        schema: "Interface",
        ref_alias: InterfaceRef,
        tag: InterfaceTag,
        spec: InterfaceSpec,
        accessor: as_interface,
        layer: Architecture,
        fields: ["mechanism", "compatibility", "preserves"],
    },
    State {
        name: "state",
        schema: "State",
        ref_alias: StateRef,
        tag: StateTag,
        spec: StateSpec,
        accessor: as_state,
        layer: Architecture,
        fields: [
            "owner", "access", "derived_from", "guarantees", "phases",
            "transitions", "preserves",
        ],
    },
    Operation {
        name: "operation",
        schema: "Operation",
        ref_alias: OperationRef,
        tag: OperationTag,
        spec: OperationSpec,
        accessor: as_operation,
        layer: Behavior,
        fields: [
            "owner", "exposed_on", "calls",
            "reads", "writes", "pre", "post", "errors",
            "satisfies", "preserves",
        ],
    },
    Flow {
        name: "flow",
        schema: "Flow",
        ref_alias: FlowRef,
        tag: FlowTag,
        spec: FlowSpec,
        accessor: as_flow,
        layer: Behavior,
        fields: [
            "triggered_by", "recovers", "steps",
            "satisfies", "preserves",
        ],
    },
    Decision {
        name: "decision",
        schema: "Decision",
        ref_alias: DecisionRef,
        tag: DecisionTag,
        spec: DecisionSpec,
        accessor: as_decision,
        layer: Reasoning,
        fields: ["rejected_alternatives", "motivated_by", "affects", "assumes"],
    },
    Tradeoff {
        name: "tradeoff",
        schema: "Tradeoff",
        ref_alias: TradeoffRef,
        tag: TradeoffTag,
        spec: TradeoffSpec,
        accessor: as_tradeoff,
        layer: Reasoning,
        fields: ["via", "sides", "assumes"],
    },
    Assumption {
        name: "assumption",
        schema: "Assumption",
        ref_alias: AssumptionRef,
        tag: AssumptionTag,
        spec: AssumptionSpec,
        accessor: as_assumption,
        layer: Reasoning,
        fields: ["if_broken"],
    },
}

impl fmt::Display for EntityKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EntityKind {
    type Err = ModelParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        for kind in Self::ALL {
            if s.eq_ignore_ascii_case(kind.as_str()) {
                return Ok(kind);
            }
        }
        Err(ModelParseError::UnknownEnumValue {
            ty: "EntityKind",
            value: s.to_string(),
        })
    }
}

/// Stable canonical identifier for an entity across renames and file moves.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, derive_more::Display,
)]
#[display("{kind}.{id}")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EntityKey {
    pub kind: EntityKind,
    pub id: EntityId,
}

impl EntityKey {
    /// Construct a new entity key (panics if `id` is empty; prefer [`Self::try_new`] on untrusted input).
    #[must_use]
    pub fn new(kind: EntityKind, id: impl AsRef<str>) -> Self {
        Self::try_new(kind, id).expect("EntityKey id must be non-empty")
    }

    /// Fallibly construct an entity key, rejecting empty IDs.
    ///
    /// # Errors
    /// Returns [`ModelParseError::EmptyEntityId`] if `id` is empty.
    pub fn try_new(kind: EntityKind, id: impl AsRef<str>) -> Result<Self, ModelParseError> {
        Ok(Self {
            kind,
            id: EntityId::new(id)?,
        })
    }

    /// Construct from a validated [`EntityId`].
    #[must_use]
    pub const fn from_id(kind: EntityKind, id: EntityId) -> Self {
        Self { kind, id }
    }
}

impl FromStr for EntityKey {
    type Err = ModelParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let dot_pos = s.find('.');
        let single_colon_pos = s.find(':').filter(|&i| !s[i + 1..].starts_with(':'));
        let split_idx = match (dot_pos, single_colon_pos) {
            (Some(d), Some(c)) => Some(d.min(c)),
            (Some(d), None) => Some(d),
            (None, Some(c)) => Some(c),
            (None, None) => None,
        };
        let Some(idx) = split_idx else {
            return Err(ModelParseError::InvalidEntityKey {
                input: s.to_string(),
                reason: "expected `<kind>.<id>`",
            });
        };
        let (prefix, id) = (&s[..idx], &s[idx + 1..]);
        let mut prefix_bytes = prefix.bytes();
        let valid_prefix = matches!(prefix_bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z'))
            && prefix_bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid_prefix {
            return Err(ModelParseError::InvalidEntityKey {
                input: s.to_string(),
                reason: "expected `<kind>.<id>`",
            });
        }
        if id.is_empty() {
            return Err(ModelParseError::InvalidEntityKey {
                input: s.to_string(),
                reason: "empty id",
            });
        }
        let kind = EntityKind::from_str(prefix)?;
        Ok(Self::new(kind, id))
    }
}

/// Serde helper for `BTreeMap<EntityKey, V>` using canonical `"<kind>.<id>"` JSON object keys.
pub mod entity_key_map {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_with::{As, DisplayFromStr, Same};

    use super::EntityKey;

    pub fn serialize<S, V>(map: &BTreeMap<EntityKey, V>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        V: Serialize,
    {
        As::<BTreeMap<DisplayFromStr, Same>>::serialize(map, serializer)
    }

    pub fn deserialize<'de, D, V>(deserializer: D) -> Result<BTreeMap<EntityKey, V>, D::Error>
    where
        D: Deserializer<'de>,
        V: Deserialize<'de>,
    {
        As::<BTreeMap<DisplayFromStr, Same>>::deserialize(deserializer)
    }
}

/// Marker trait binding a [`TypedRef`] phantom tag to its compile-time [`EntityKind`].
pub trait RefKind: Copy + Eq + Ord + Hash + fmt::Debug {
    const KIND: EntityKind;
}

#[cfg(feature = "schema")]
trait RefKindSchema {
    type WireKind: schemars::JsonSchema;
}

#[cfg(feature = "schema")]
#[derive(schemars::JsonSchema)]
#[expect(dead_code, reason = "fields describe the serialized entity reference")]
struct TypedRefWire<K> {
    kind: K,
    id: EntityId,
}

/// Kind-constrained reference to an entity whose [`EntityKind`] is enforced at compile time and
/// validated on deserialization.
#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(into = "EntityKey")]
#[cfg_attr(
    feature = "schema",
    schemars(rename = "{K}Ref", with = "TypedRefWire<K>")
)]
pub struct TypedRef<K: RefKind> {
    id: EntityId,
    _kind: PhantomData<fn() -> K>,
}

impl<K: RefKind> TypedRef<K> {
    /// Construct a validated typed reference.
    ///
    /// # Errors
    /// Returns [`ModelParseError::EmptyEntityId`] if `id` is empty.
    pub fn new(id: impl AsRef<str>) -> Result<Self, ModelParseError> {
        Ok(Self::from_id(EntityId::new(id)?))
    }

    /// Construct from an already-validated [`EntityId`].
    #[must_use]
    pub const fn from_id(id: EntityId) -> Self {
        Self {
            id,
            _kind: PhantomData,
        }
    }

    /// Convert to a dynamic [`EntityKey`] preserving `K::KIND`.
    #[must_use]
    pub fn key(&self) -> EntityKey {
        EntityKey::from_id(K::KIND, self.id.clone())
    }
}

impl<K: RefKind> Clone for TypedRef<K> {
    fn clone(&self) -> Self {
        Self::from_id(self.id.clone())
    }
}

impl<K: RefKind> PartialEq for TypedRef<K> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<K: RefKind> Eq for TypedRef<K> {}

impl<K: RefKind> PartialEq<EntityKey> for TypedRef<K> {
    fn eq(&self, other: &EntityKey) -> bool {
        other.kind == K::KIND && other.id == self.id
    }
}

impl<K: RefKind> PartialOrd for TypedRef<K> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<K: RefKind> Ord for TypedRef<K> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

impl<K: RefKind> Hash for TypedRef<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        K::KIND.hash(state);
        self.id.hash(state);
    }
}

impl<K: RefKind> fmt::Debug for TypedRef<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", K::KIND.as_str(), self.id)
    }
}

impl<K: RefKind> fmt::Display for TypedRef<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", K::KIND.as_str(), self.id)
    }
}

impl<K: RefKind> From<TypedRef<K>> for EntityKey {
    fn from(r: TypedRef<K>) -> Self {
        EntityKey::from_id(K::KIND, r.id)
    }
}

impl<K: RefKind> From<&TypedRef<K>> for EntityKey {
    fn from(r: &TypedRef<K>) -> Self {
        r.key()
    }
}

impl<'de, K: RefKind> Deserialize<'de> for TypedRef<K> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = EntityKey::deserialize(deserializer)?;
        if key.kind != K::KIND {
            return Err(de::Error::custom(format!(
                "expected `{}` Ref, got `{}`",
                K::KIND.as_str(),
                key.kind.as_str()
            )));
        }
        Ok(Self::from_id(key.id))
    }
}

/// Define a kind-constrained union of [`TypedRef`] variants with untagged JSON serialization
/// and strict [`EntityKind`] validation on deserialization.
macro_rules! define_ref_union {
    (
        $(#[$meta:meta])*
        pub enum $Name:ident ($expectation:literal) {
            $($Variant:ident($RefTy:ty)),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, derive_more::Display, Serialize,
        )]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(untagged)]
        pub enum $Name {
            $($Variant($RefTy),)+
        }

        impl $Name {
            /// Convert to a dynamic [`EntityKey`].
            #[must_use]
            pub fn key(&self) -> EntityKey {
                match self {
                    $(Self::$Variant(r) => r.key(),)+
                }
            }
        }

        impl PartialEq<EntityKey> for $Name {
            fn eq(&self, other: &EntityKey) -> bool {
                match self {
                    $(Self::$Variant(r) => r == other,)+
                }
            }
        }

        impl From<$Name> for EntityKey {
            fn from(reference: $Name) -> Self {
                match reference {
                    $($Name::$Variant(r) => r.into(),)+
                }
            }
        }

        impl<'de> Deserialize<'de> for $Name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let key = EntityKey::deserialize(deserializer)?;
                let expectation = $expectation;
                match key.kind {
                    $(EntityKind::$Variant => Ok(Self::$Variant(<$RefTy>::from_id(key.id))),)+
                    kind => Err(de::Error::custom(format!("{expectation}; got `{kind}`"))),
                }
            }
        }
    };
}

/// Set of conditions under which a guarantee holds: a repository's extension of `ael.Regime`
/// (`schema/ael/intent.k`).
///
/// Maps each field to its accepted values. A system is in the regime if, for every field, its
/// value is one of those listed. A field that is not in the map is unconstrained. Field names are
/// data because each repository declares its own.
///
/// Holds at least one field, and at least one value per field: an empty regime would match every
/// system and an empty field none. Both levels are sorted sets, so declaration order affects
/// neither equality nor output.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "BTreeMap<String, Option<BTreeSet<String>>>")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(
    feature = "schema",
    schemars(with = "BTreeMap<String, BTreeSet<String>>")
)]
pub struct Regime(BTreeMap<String, BTreeSet<String>>);

impl Regime {
    /// Accepted values by field, in field name order.
    #[must_use]
    pub const fn fields(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.0
    }

    /// True iff every system in `other` is also in `self`.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        self.0.iter().all(|(field, accepted)| {
            other
                .0
                .get(field)
                .is_some_and(|values| values.is_subset(accepted))
        })
    }
}

impl TryFrom<BTreeMap<String, Option<BTreeSet<String>>>> for Regime {
    type Error = ModelParseError;

    /// Drops `None` fields, which KCL emits for an optional attribute set to `None`.
    fn try_from(raw: BTreeMap<String, Option<BTreeSet<String>>>) -> Result<Self, Self::Error> {
        let fields: BTreeMap<_, _> = raw
            .into_iter()
            .filter_map(|(field, values)| Some((field, values?)))
            .collect();
        if fields.is_empty() {
            return Err(ModelParseError::EmptyRegime);
        }
        if let Some((field, _)) = fields.iter().find(|(_, values)| values.is_empty()) {
            return Err(ModelParseError::EmptyRegimeField(field.clone()));
        }
        Ok(Self(fields))
    }
}

/// Phase in the state machine of a `State`, declared in [`StateSpec::phases`].
///
/// A phase is not an entity: it has no [`EntityKey`], and its name is unique only within its state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Phase {
    pub name: String,
    /// What is allowed or guaranteed in this phase, when the name does not say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub statement: Option<String>,
}

/// Reference to a [`Phase`] of the enclosing `State`. It is not an entity reference, so it adds no
/// edge to the graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PhaseRef {
    pub name: String,
}

/// Typed state-machine transition triggered by one or more `Operation`s.
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Transition {
    pub from: PhaseRef,
    pub to: PhaseRef,
    #[serde(default)]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub via: Vec<OperationRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub condition: Option<String>,
}

define_ref_union! {
    /// What a [`Step`] runs (`OperationRef | FlowRef | ExternRef`).
    pub enum StepTarget ("Step.run must be operation, flow or extern") {
        Operation(OperationRef),
        Flow(FlowRef),
        Extern(ExternRef),
    }
}

define_ref_union! {
    /// Architecture or behavior entity that an `Invariant`, `Decision`, or `Tradeoff` applies to
    /// (`ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef`).
    pub enum SubjectRef ("must reference a component, extern, interface, state, operation or flow") {
        Component(ComponentRef),
        Extern(ExternRef),
        Interface(InterfaceRef),
        State(StateRef),
        Operation(OperationRef),
        Flow(FlowRef),
    }
}

define_ref_union! {
    /// Upstream source of a derived `State` (`StateRef | ExternRef`, matching `schema/ael/arch.k`).
    pub enum DerivedFromTarget ("State.derived_from must reference a state or extern") {
        State(StateRef),
        Extern(ExternRef),
    }
}

define_ref_union! {
    /// Entity restored by a recovery `Flow` (`StateRef | ComponentRef`, matching `schema/ael/behavior.k`).
    pub enum RecoveryTarget ("Flow.recovers must reference a state or component") {
        State(StateRef),
        Component(ComponentRef),
    }
}

define_ref_union! {
    /// Commitment or tension motivating a `Decision` (`RequirementRef | InvariantRef | TradeoffRef`).
    pub enum DecisionMotivation ("Decision.motivated_by must reference a requirement, invariant or tradeoff") {
        Requirement(RequirementRef),
        Invariant(InvariantRef),
        Tradeoff(TradeoffRef),
    }
}

define_ref_union! {
    /// Entity motivating an active `Change` (`RequirementRef | InvariantRef | DecisionRef | TradeoffRef | AssumptionRef`).
    pub enum ChangeMotivation ("Change.motivated_by must reference a requirement, invariant, decision, tradeoff or assumption") {
        Requirement(RequirementRef),
        Invariant(InvariantRef),
        Decision(DecisionRef),
        Tradeoff(TradeoffRef),
        Assumption(AssumptionRef),
    }
}

define_ref_union! {
    /// Entity phased out by an active `Change` (`ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef`).
    pub enum DeprecateTarget ("Change.deprecates must reference a component, extern, interface, state or operation") {
        Component(ComponentRef),
        Extern(ExternRef),
        Interface(InterfaceRef),
        State(StateRef),
        Operation(OperationRef),
    }
}

define_ref_union! {
    /// Typed `on_error` recovery target (`OperationRef | FlowRef`, matching `schema/ael/behavior.k`).
    pub enum OnErrorTarget ("Step.on_error must be operation or flow") {
        Operation(OperationRef),
        Flow(FlowRef),
    }
}

impl OnErrorTarget {
    /// Convert to a dynamic [`EntityKey`].
    #[must_use]
    pub fn entity_key(&self) -> EntityKey {
        self.key()
    }

    /// Convert to the corresponding [`StepTarget`].
    #[must_use]
    pub fn to_step_target(&self) -> StepTarget {
        match self {
            Self::Operation(r) => StepTarget::Operation(r.clone()),
            Self::Flow(r) => StepTarget::Flow(r.clone()),
        }
    }
}

define_ref_union! {
    /// What a [`FlowTrigger`] names (`OperationRef | StateRef | ExternRef`).
    pub enum TriggerSource ("Flow.triggered_by must reference an operation, state or extern") {
        Operation(OperationRef),
        State(StateRef),
        Extern(ExternRef),
    }
}

/// `Flow.triggered_by` entry: an operation that runs, a state that changes or an extern that acts,
/// with the condition under which it starts the flow (`schema/ael/base.k`).
///
/// An unset `condition` is absent from the wire form, so an entry without one serializes as a plain
/// reference. Decoding rejects a blank `condition`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(with = "FlowTriggerWire"))]
pub struct FlowTrigger {
    #[serde(flatten)]
    pub source: TriggerSource,
    #[serde(
        default,
        deserialize_with = "non_blank_condition",
        skip_serializing_if = "Option::is_none"
    )]
    pub condition: Option<String>,
}

/// JSON Schema of [`FlowTrigger`], with one alternative per source kind, as in
/// [`ComponentUseWire`].
#[cfg(feature = "schema")]
#[derive(schemars::JsonSchema)]
#[serde(untagged)]
#[expect(dead_code, reason = "only its JSON Schema is used")]
enum FlowTriggerWire {
    Operation {
        #[serde(flatten)]
        source: OperationRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        condition: Option<String>,
    },
    State {
        #[serde(flatten)]
        source: StateRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        condition: Option<String>,
    },
    Extern {
        #[serde(flatten)]
        source: ExternRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        condition: Option<String>,
    },
}

/// One entry of `Flow.steps`: something the flow runs, a description of what happens, or both.
///
/// Decoding rejects a step with neither `run` nor `action`, and one with a blank `action`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Step {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required, default))]
    pub run: Option<StepTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required, default))]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required, default))]
    pub on_error: Option<OnErrorTarget>,
}

impl<'de> Deserialize<'de> for Step {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RawStep {
            run: Option<StepTarget>,
            action: Option<String>,
            on_error: Option<OnErrorTarget>,
        }

        let RawStep {
            run,
            action,
            on_error,
        } = RawStep::deserialize(deserializer)?;
        if action.as_ref().is_some_and(|text| text.trim().is_empty()) {
            return Err(de::Error::custom("Step action must be non-empty when set"));
        }
        if run.is_none() && action.is_none() {
            return Err(de::Error::custom("Step must declare run or action"));
        }
        Ok(Self {
            run,
            action,
            on_error,
        })
    }
}

impl Step {
    pub(crate) fn flow_key(&self) -> Option<EntityKey> {
        match &self.run {
            Some(StepTarget::Flow(flow)) => Some(flow.key()),
            _ => None,
        }
    }
}

define_ref_union! {
    /// Commitment referenced by a [`TradeoffSide`] (`RequirementRef | InvariantRef`).
    pub enum TradeoffItem ("TradeoffSide.item must be requirement or invariant") {
        Requirement(RequirementRef),
        Invariant(InvariantRef),
    }
}

/// One commitment affected along a `Tradeoff`.
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TradeoffSide {
    pub item: TradeoffItem,
    pub direction: TradeoffDirection,
    pub explanation: String,
}

/// Typed body of a `Requirement` entity (`schema/ael/intent.k`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RequirementSpec {}

/// Typed body of an `Invariant` entity (`schema/ael/intent.k`).
#[serde_as]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InvariantSpec {
    #[serde(default)]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub category: InvariantCategory,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub scope: Vec<SubjectRef>,
    /// Regimes in which the guarantee holds; any one is enough. Empty means it always holds.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub holds_in: BTreeSet<Regime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub assumes: Vec<AssumptionRef>,
}

define_ref_union! {
    /// Target of a [`ComponentUse`] (`ComponentRef | ExternRef | InterfaceRef`, matching `schema/ael/arch.k`).
    pub enum UseTarget ("Component.uses must reference a component, extern or interface") {
        Component(ComponentRef),
        Extern(ExternRef),
        Interface(InterfaceRef),
    }
}

/// `Component.uses` entry: a `ComponentRef`, `ExternRef` or `InterfaceRef` with the argument that
/// describes the dependency (`schema/ael/base.k`).
///
/// Only a component or extern target permits calls and imports. An interface target records the
/// contract the component depends on and permits nothing into the component that implements it.
///
/// An unset `purpose` is absent from the wire form, so an entry without one serializes as a plain
/// reference. Decoding rejects a blank `purpose`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(with = "ComponentUseWire"))]
pub struct ComponentUse {
    #[serde(flatten)]
    pub target: UseTarget,
    #[serde(
        default,
        deserialize_with = "non_blank_purpose",
        skip_serializing_if = "Option::is_none"
    )]
    pub purpose: Option<String>,
}

/// JSON Schema of [`ComponentUse`], with one alternative per target kind.
///
/// Each alternative states its own `kind`, so a consumer can discriminate on it. Flattening the
/// [`UseTarget`] union would leave the alternatives untagged.
#[cfg(feature = "schema")]
#[derive(schemars::JsonSchema)]
#[serde(untagged)]
#[expect(dead_code, reason = "only its JSON Schema is used")]
enum ComponentUseWire {
    Component {
        #[serde(flatten)]
        target: ComponentRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        purpose: Option<String>,
    },
    Extern {
        #[serde(flatten)]
        target: ExternRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        purpose: Option<String>,
    },
    Interface {
        #[serde(flatten)]
        target: InterfaceRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        purpose: Option<String>,
    },
}

impl ComponentUse {
    /// Canonical [`EntityKey`] of the target component, extern or interface.
    #[must_use]
    pub fn key(&self) -> EntityKey {
        self.target.key()
    }

    /// True if this entry carries a `purpose`.
    #[must_use]
    pub const fn has_context(&self) -> bool {
        self.purpose.is_some()
    }
}

define_ref_union! {
    /// Recorded entity that a prohibition follows from ([`ComponentForbid::per`],
    /// `ComponentRef.per` in `schema/ael/base.k`).
    pub enum ForbidRule ("`per` must be a requirement, invariant or decision") {
        Requirement(RequirementRef),
        Invariant(InvariantRef),
        Decision(DecisionRef),
    }
}

define_ref_union! {
    /// Target of a [`ComponentForbid`] (`ComponentRef | ExternRef`, matching `schema/ael/arch.k`).
    pub enum ForbidTarget ("Component.forbids must reference a component or extern") {
        Component(ComponentRef),
        Extern(ExternRef),
    }
}

/// `Component.forbids` entry: a `ComponentRef` or `ExternRef` with the arguments that describe the
/// prohibition (`schema/ael/base.k`).
///
/// Unset arguments are absent from the wire form, so an entry without them serializes as a plain
/// reference. Decoding rejects a blank `reason`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(with = "ComponentForbidWire"))]
pub struct ComponentForbid {
    #[serde(flatten)]
    pub target: ForbidTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per: Option<ForbidRule>,
    #[serde(
        default,
        deserialize_with = "non_blank_reason",
        skip_serializing_if = "Option::is_none"
    )]
    pub reason: Option<String>,
}

/// JSON Schema of [`ComponentForbid`], with one alternative per target kind, as in
/// [`ComponentUseWire`].
#[cfg(feature = "schema")]
#[derive(schemars::JsonSchema)]
#[serde(untagged)]
#[expect(dead_code, reason = "only its JSON Schema is used")]
enum ComponentForbidWire {
    Component {
        #[serde(flatten)]
        target: ComponentRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        per: Option<ForbidRule>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        reason: Option<String>,
    },
    Extern {
        #[serde(flatten)]
        target: ExternRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        per: Option<ForbidRule>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(required)]
        reason: Option<String>,
    },
}

impl ComponentForbid {
    /// Canonical [`EntityKey`] of the forbidden target component or extern.
    #[must_use]
    pub fn key(&self) -> EntityKey {
        self.target.key()
    }

    /// True if this entry carries `per` or `reason`.
    #[must_use]
    pub const fn has_context(&self) -> bool {
        self.per.is_some() || self.reason.is_some()
    }
}

fn non_blank_reason<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    non_blank(deserializer, "reason")
}

fn non_blank_purpose<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    non_blank(deserializer, "purpose")
}

fn non_blank_condition<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    non_blank(deserializer, "condition")
}

fn non_blank<'de, D: Deserializer<'de>>(
    deserializer: D,
    argument: &str,
) -> Result<Option<String>, D::Error> {
    let value = Option::<String>::deserialize(deserializer)?;
    if value.as_deref().is_some_and(|text| text.trim().is_empty()) {
        return Err(de::Error::custom(format!(
            "`{argument}` must be non-empty when set"
        )));
    }
    Ok(value)
}

/// Typed body of a `Component` entity (`schema/ael/arch.k`).
#[serde_as]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ComponentSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub parent: Option<ComponentRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub uses: Vec<ComponentUse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub forbids: Vec<ComponentForbid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub implements: Vec<InterfaceRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub satisfies: Vec<RequirementRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub preserves: Vec<InvariantRef>,
}

/// Typed body of an `Extern` entity (`schema/ael/arch.k`).
#[serde_as]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ExternSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub implements: Vec<InterfaceRef>,
}

/// Typed body of an `Interface` entity (`schema/ael/arch.k`).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InterfaceSpec {
    pub mechanism: Mechanism,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub compatibility: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub preserves: Vec<InvariantRef>,
}

/// What a reader of a `State` can count on after each kind of event (`State.guarantees` in
/// `schema/ael/arch.k`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StateGuarantees {
    /// What survives when something fails.
    pub durability: String,
    /// What a reader can see while someone else accesses the data.
    pub isolation: String,
    /// How far the copy can be behind its source. Set exactly when `derived_from` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub freshness: Option<String>,
}

impl StateGuarantees {
    /// Each answered field with its name, in schema order.
    pub fn answers(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("durability", Some(self.durability.as_str())),
            ("isolation", Some(self.isolation.as_str())),
            ("freshness", self.freshness.as_deref()),
        ]
        .into_iter()
        .filter_map(|(field, answer)| Some((field, answer?)))
    }
}

/// Typed body of a `State` entity (`schema/ael/arch.k`).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StateSpec {
    pub owner: ComponentRef,
    #[serde(default)]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub access: StateAccess,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub derived_from: Vec<DerivedFromTarget>,
    pub guarantees: StateGuarantees,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub phases: Vec<Phase>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub transitions: Vec<Transition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub preserves: Vec<InvariantRef>,
}

/// Typed body of an `Operation` entity (`schema/ael/behavior.k`).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OperationSpec {
    pub owner: ComponentRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub exposed_on: Option<InterfaceRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub calls: Vec<OperationRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub reads: Vec<StateRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub writes: Vec<StateRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub pre: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub post: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub errors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub satisfies: Vec<RequirementRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub preserves: Vec<InvariantRef>,
}

/// Typed body of a `Flow` entity (`schema/ael/behavior.k`).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FlowSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub triggered_by: Vec<FlowTrigger>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub recovers: Vec<RecoveryTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub satisfies: Vec<RequirementRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub preserves: Vec<InvariantRef>,
}

/// Typed body of a `Decision` entity (`schema/ael/reasoning.k`).
#[serde_as]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DecisionSpec {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub rejected_alternatives: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub motivated_by: Vec<DecisionMotivation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub affects: Vec<SubjectRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub assumes: Vec<AssumptionRef>,
}

/// Typed body of a `Tradeoff` entity (`schema/ael/reasoning.k`).
#[serde_as]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TradeoffSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub via: Vec<SubjectRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub sides: Vec<TradeoffSide>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub assumes: Vec<AssumptionRef>,
}

/// Typed body of an `Assumption` entity (`schema/ael/reasoning.k`).
#[serde_as]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AssumptionSpec {
    #[serde(default)]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub if_broken: String,
}

/// A declared limit of the evidence for an obligation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Gap {
    pub reason: String,
}

/// `impl.Bind` of the entity `target`, split off its `binds` (`schema/ael/impl/bind.k`).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ImplBinding {
    pub target: EntityKey,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub code: Vec<CodeRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub verifiers: Vec<VerifierRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub gaps: Vec<Gap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loc: Option<SourceLoc>,
}

/// `impl.Bind` of one entity in [`crate::Graph`], with sorted and deduplicated entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MergedImplBinding {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<CodeRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verifiers: Vec<VerifierRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<Gap>,
    /// Location of the `impl.Bind`. Empty when it is unknown, and never more than one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locs: Vec<SourceLoc>,
}

impl MergedImplBinding {
    /// Zero-allocation semantic equality ignoring source locations.
    #[must_use]
    pub fn semantic_eq(&self, other: &Self) -> bool {
        self.code == other.code && self.verifiers == other.verifiers && self.gaps == other.gaps
    }

    /// True if at least one verifier (local or external) is attached via `impl.Bind.verifiers`.
    #[must_use]
    pub fn has_verifiers(&self) -> bool {
        !self.verifiers.is_empty()
    }

    /// All territory glob references inside `impl.Bind.code`.
    pub fn glob_refs(&self) -> impl Iterator<Item = &GlobRef> {
        self.code.iter().filter_map(|item| match item {
            CodeRef::Glob(glob) => Some(glob),
            _ => None,
        })
    }

    /// All external package references inside `impl.Bind.code`.
    pub fn package_refs(&self) -> impl Iterator<Item = &PackageRef> {
        self.code.iter().filter_map(|item| match item {
            CodeRef::Package(package) => Some(package),
            _ => None,
        })
    }

    /// All symbol references inside `impl.Bind.code`.
    pub fn symbol_refs(&self) -> impl Iterator<Item = &SymbolRef> {
        self.code.iter().filter_map(|item| match item {
            CodeRef::Symbol(sym) => Some(sym),
            _ => None,
        })
    }

    /// All file references inside `impl.Bind.code`.
    pub fn file_refs(&self) -> impl Iterator<Item = &FileRef> {
        self.code.iter().filter_map(|item| match item {
            CodeRef::File(file) => Some(file),
            _ => None,
        })
    }

    /// Flatten `impl.Bind.verifiers` into normalized [`VerifierAnchor`] descriptors for reporting,
    /// rendering, and verifier listings.
    #[must_use]
    pub fn verifier_anchors(&self) -> Vec<VerifierAnchor> {
        self.verifiers
            .iter()
            .map(VerifierRef::to_verifier_anchor)
            .collect()
    }
}

/// `security.Bind` of the entity `target`, split off its `binds` (`schema/packs/security/bind.k`).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SecurityBinding {
    pub target: EntityKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privilege: Option<Privilege>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<DataIntegrity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidentiality: Option<Confidentiality>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    pub sanitizes: Vec<InvariantRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loc: Option<SourceLoc>,
}

/// `security.Bind` of one entity in [`crate::Graph`], with sorted and deduplicated entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MergedSecurityBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub privilege: Option<Privilege>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub integrity: Option<DataIntegrity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required))]
    pub confidentiality: Option<Confidentiality>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sanitizes: Vec<InvariantRef>,
}

const BASE_ENTITY_FIELDS: &[&str] = &[
    "id",
    "kind",
    "subtype",
    "title",
    "statement",
    "description",
    "rationale",
];

#[serde_as]
#[derive(Deserialize)]
struct BaseEntityFields {
    kind: EntityKind,
    id: EntityId,
    #[serde(default)]
    subtype: Option<String>,
    title: String,
    #[serde(default)]
    #[serde_as(deserialize_as = "DefaultOnNull")]
    statement: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    rationale: Option<String>,
}

/// Materialized AEL entity preserving both strongly typed core fields and repo-local
/// `.ael/ext/*.k` extension fields.
///
/// `key.kind` is guaranteed to equal `body.kind()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Entity {
    pub key: EntityKey,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required, default))]
    pub subtype: Option<String>,
    pub title: String,
    pub statement: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required, default))]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required, default))]
    pub rationale: Option<String>,
    pub body: EntityBody,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schemars(required, default))]
    pub loc: Option<SourceLoc>,
}

impl Entity {
    /// Zero-allocation semantic equality ignoring source coordinates (`loc`).
    #[must_use]
    pub fn semantic_eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.subtype == other.subtype
            && self.title == other.title
            && self.statement == other.statement
            && self.description == other.description
            && self.rationale == other.rationale
            && self.body == other.body
            && self.extra == other.extra
    }
}

impl<'de> Deserialize<'de> for Entity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[serde_as]
        #[derive(Deserialize)]
        struct RawEntity {
            key: EntityKey,
            #[serde(default)]
            subtype: Option<String>,
            title: String,
            #[serde(default)]
            #[serde_as(deserialize_as = "DefaultOnNull")]
            statement: String,
            #[serde(default)]
            description: Option<String>,
            #[serde(default)]
            rationale: Option<String>,
            body: EntityBody,
            #[serde(default)]
            #[serde_as(deserialize_as = "DefaultOnNull")]
            extra: BTreeMap<String, Value>,
            #[serde(default)]
            loc: Option<SourceLoc>,
        }

        let raw = RawEntity::deserialize(deserializer)?;
        if raw.key.kind != raw.body.kind() {
            return Err(de::Error::custom(format!(
                "entity key kind `{}` does not match body kind `{}`",
                raw.key.kind,
                raw.body.kind()
            )));
        }
        Ok(Self {
            key: raw.key,
            subtype: raw.subtype,
            title: raw.title,
            statement: raw.statement,
            description: raw.description,
            rationale: raw.rationale,
            body: raw.body,
            extra: raw.extra,
            loc: raw.loc,
        })
    }
}

impl Entity {
    /// Deserialize a strongly typed [`Entity`] from a raw evaluated JSON object map, capturing
    /// unknown repo-local extension fields into [`Entity::extra`].
    ///
    /// # Errors
    /// Returns [`ModelParseError`] if `kind` or `id` is missing/invalid or if any typed core
    /// field fails to deserialize into its schema type.
    pub fn from_raw_map(raw: Map<String, Value>) -> Result<Self, ModelParseError> {
        let mut base_map = Map::new();
        let mut rest = Map::new();
        for (k, v) in raw {
            if BASE_ENTITY_FIELDS.contains(&k.as_str()) {
                base_map.insert(k, v);
            } else {
                rest.insert(k, v);
            }
        }

        let base: BaseEntityFields =
            serde_json::from_value(Value::Object(base_map)).map_err(|e| {
                ModelParseError::DecodeSpec {
                    entity: "entity base fields".to_string(),
                    detail: e.to_string(),
                }
            })?;

        let known_fields = base.kind.known_fields();
        let mut spec_map = Map::new();
        let mut extra = BTreeMap::new();

        for (k, v) in rest {
            if known_fields.contains(&k.as_str()) {
                if !v.is_null() {
                    spec_map.insert(k, v);
                }
            } else {
                extra.insert(k, v);
            }
        }

        let key = EntityKey::from_id(base.kind, base.id);
        let body =
            EntityBody::from_spec_value(base.kind, Value::Object(spec_map)).map_err(|e| {
                ModelParseError::DecodeSpec {
                    entity: key.to_string(),
                    detail: e.to_string(),
                }
            })?;

        Ok(Self {
            key,
            subtype: base.subtype,
            title: base.title,
            statement: base.statement,
            description: base.description,
            rationale: base.rationale,
            body,
            extra,
            loc: None,
        })
    }

    /// Reconstruct a flat JSON object map combining base metadata, typed core fields, and
    /// [`Entity::extra`] extension fields (useful for structural diffing and JSON compatibility).
    #[must_use]
    pub fn to_raw_map(&self) -> Map<String, Value> {
        let mut out = Map::new();

        // Insert extension fields first so canonical core fields always take precedence.
        for (k, v) in &self.extra {
            out.insert(k.clone(), v.clone());
        }

        if let Ok(Value::Object(spec_map)) = self.body.to_spec_value() {
            for (k, v) in spec_map {
                out.insert(k, v);
            }
        }

        out.insert("id".to_string(), Value::String(self.key.id.to_string()));
        out.insert(
            "kind".to_string(),
            Value::String(self.key.kind.as_str().to_string()),
        );
        if let Some(subtype) = &self.subtype {
            out.insert("subtype".to_string(), Value::String(subtype.clone()));
        }
        out.insert("title".to_string(), Value::String(self.title.clone()));
        if !self.statement.is_empty() {
            out.insert(
                "statement".to_string(),
                Value::String(self.statement.clone()),
            );
        }
        if let Some(description) = &self.description {
            out.insert(
                "description".to_string(),
                Value::String(description.clone()),
            );
        }
        if let Some(rationale) = &self.rationale {
            out.insert("rationale".to_string(), Value::String(rationale.clone()));
        }

        out
    }

    /// Human-readable one-line statement for summaries, diffs, and compact context listings.
    #[must_use]
    pub fn headline(&self) -> Option<&str> {
        (!self.statement.is_empty()).then_some(self.statement.as_str())
    }

    /// Component that owns this `Operation` or `State`. `None` for every other kind.
    #[must_use]
    pub const fn owner(&self) -> Option<&ComponentRef> {
        match &self.body {
            EntityBody::Operation(operation) => Some(&operation.owner),
            EntityBody::State(state) => Some(&state.owner),
            _ => None,
        }
    }

    /// Regimes in which this `Invariant` holds; any one is enough. Empty if it always holds, and
    /// for every other kind.
    #[must_use]
    pub const fn holds_in(&self) -> &BTreeSet<Regime> {
        static ALWAYS: BTreeSet<Regime> = BTreeSet::new();
        match &self.body {
            EntityBody::Invariant(i) => &i.holds_in,
            _ => &ALWAYS,
        }
    }

    /// Collect all outgoing `(relation, target_key)` references from both typed core
    /// fields and repo-local [`Entity::extra`] extension fields.
    #[must_use]
    pub fn outgoing_refs(&self) -> Vec<(crate::graph::EdgeRel, EntityKey)> {
        use crate::graph::EdgeRel;

        let mut refs = Vec::new();
        fn push_keys<T: Clone + Into<EntityKey>>(
            refs: &mut Vec<(EdgeRel, EntityKey)>,
            rel: EdgeRel,
            items: &[T],
        ) {
            for item in items {
                refs.push((rel.clone(), item.clone().into()));
            }
        }
        fn push_typed<K: RefKind>(
            refs: &mut Vec<(EdgeRel, EntityKey)>,
            rel: EdgeRel,
            items: &[TypedRef<K>],
        ) {
            for r in items {
                refs.push((rel.clone(), r.key()));
            }
        }
        match &self.body {
            EntityBody::Invariant(i) => {
                push_keys(&mut refs, EdgeRel::Scope, &i.scope);
                push_typed(&mut refs, EdgeRel::Assumes, &i.assumes);
            }
            EntityBody::Component(c) => {
                if let Some(parent) = &c.parent {
                    refs.push((EdgeRel::Parent, parent.key()));
                }
                for u in &c.uses {
                    refs.push((EdgeRel::Uses, u.key()));
                }
                for f in &c.forbids {
                    refs.push((EdgeRel::Forbids, f.target.key()));
                    if let Some(rule) = &f.per {
                        refs.push((EdgeRel::ForbidsPer, rule.key()));
                    }
                }
                push_typed(&mut refs, EdgeRel::Implements, &c.implements);
                push_typed(&mut refs, EdgeRel::Satisfies, &c.satisfies);
                push_typed(&mut refs, EdgeRel::Preserves, &c.preserves);
            }
            EntityBody::Extern(e) => {
                push_typed(&mut refs, EdgeRel::Implements, &e.implements);
            }
            EntityBody::Interface(i) => {
                push_typed(&mut refs, EdgeRel::Preserves, &i.preserves);
            }
            EntityBody::State(s) => {
                refs.push((EdgeRel::Owner, s.owner.key()));
                push_keys(&mut refs, EdgeRel::DerivedFrom, &s.derived_from);
                for t in &s.transitions {
                    push_typed(&mut refs, EdgeRel::Transitions, &t.via);
                }
                push_typed(&mut refs, EdgeRel::Preserves, &s.preserves);
            }
            EntityBody::Operation(o) => {
                refs.push((EdgeRel::Owner, o.owner.key()));
                if let Some(iface) = &o.exposed_on {
                    refs.push((EdgeRel::ExposedOn, iface.key()));
                }
                push_typed(&mut refs, EdgeRel::Calls, &o.calls);
                push_typed(&mut refs, EdgeRel::Reads, &o.reads);
                push_typed(&mut refs, EdgeRel::Writes, &o.writes);
                push_typed(&mut refs, EdgeRel::Satisfies, &o.satisfies);
                push_typed(&mut refs, EdgeRel::Preserves, &o.preserves);
            }
            EntityBody::Flow(f) => {
                for trigger in &f.triggered_by {
                    refs.push((EdgeRel::TriggeredBy, trigger.source.key()));
                }
                push_keys(&mut refs, EdgeRel::Recovers, &f.recovers);
                for step in &f.steps {
                    if let Some(target) = &step.run {
                        refs.push((EdgeRel::Steps, target.key()));
                    }
                    if let Some(err_target) = &step.on_error {
                        refs.push((EdgeRel::Steps, err_target.entity_key()));
                    }
                }
                push_typed(&mut refs, EdgeRel::Satisfies, &f.satisfies);
                push_typed(&mut refs, EdgeRel::Preserves, &f.preserves);
            }
            EntityBody::Decision(d) => {
                push_keys(&mut refs, EdgeRel::MotivatedBy, &d.motivated_by);
                push_keys(&mut refs, EdgeRel::Affects, &d.affects);
                push_typed(&mut refs, EdgeRel::Assumes, &d.assumes);
            }
            EntityBody::Tradeoff(t) => {
                push_keys(&mut refs, EdgeRel::Via, &t.via);
                for side in &t.sides {
                    refs.push((EdgeRel::Sides, side.item.key()));
                }
                push_typed(&mut refs, EdgeRel::Assumes, &t.assumes);
            }
            EntityBody::Requirement(_) | EntityBody::Assumption(_) => {}
        }

        for (field, value) in &self.extra {
            let mut extra_refs = Vec::new();
            collect_refs(value, &mut extra_refs);
            for target in extra_refs {
                refs.push((EdgeRel::Extra(field.clone()), target));
            }
        }

        let mut seen = BTreeSet::new();
        refs.retain(|entry| seen.insert(entry.clone()));
        refs
    }
}

fn parse_ref(value: &Value) -> Option<EntityKey> {
    let map = value.as_object()?;
    if !map.keys().all(|k| matches!(k.as_str(), "kind" | "id")) {
        return None;
    }
    serde_json::from_value(value.clone()).ok()
}

pub(crate) fn collect_refs(value: &Value, out: &mut Vec<EntityKey>) {
    match value {
        Value::Object(map) => {
            if let Some(key) = parse_ref(value) {
                out.push(key);
                return;
            }
            for v in map.values() {
                collect_refs(v, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_refs(item, out);
            }
        }
        _ => {}
    }
}
