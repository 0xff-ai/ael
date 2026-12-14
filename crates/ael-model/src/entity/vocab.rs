//! Closed domain vocabulary enums matching `schema/ael/*.k`.

use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize, de};
use serde_with::{DefaultOnNull, serde_as};
use strum::{AsRefStr, Display, EnumString, IntoStaticStr, VariantArray};

/// Component encapsulation visibility matching `schema/ael/arch.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Visibility {
    #[default]
    Public,
    Internal,
}

impl Visibility {
    /// True iff `self` exposes strictly less than `other`.
    #[must_use]
    pub const fn is_narrower_than(self, other: Self) -> bool {
        matches!((self, other), (Self::Internal, Self::Public))
    }
}

/// Component execution privilege level matching `schema/packs/security/label.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Privilege {
    Privileged,
    #[default]
    Internal,
    Untrusted,
}

/// Data integrity classification for interfaces and state matching `schema/packs/security/label.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DataIntegrity {
    #[default]
    Trusted,
    Validated,
    Untrusted,
}

/// Data confidentiality classification for interfaces and state matching `schema/packs/security/label.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Confidentiality {
    Public,
    #[default]
    Internal,
    Secret,
}

/// Interface communication mechanism matching `schema/ael/arch.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Mechanism {
    Api,
    Wire,
    Format,
    Plugin,
    Stream,
}

/// Structural form of a `State` entity matching `schema/ael/arch.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum StateForm {
    Store,
    Log,
    Stream,
    Cache,
    Model,
    Ir,
    Pool,
}

/// Durability tier of a `State` entity matching `schema/ael/arch.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Persistence {
    #[default]
    Memory,
    Disk,
    Replicated,
    Kernel,
}

/// Cross-component access policy for a `State` entity matching `schema/ael/arch.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum StateAccess {
    #[default]
    OwnerOnly,
    SharedRead,
    SharedWrite,
}

/// Concurrency discipline for a `State` entity matching `schema/ael/arch.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ConcurrencyModel {
    Immutable,
    SingleOwner,
    AppendOnly,
    Mutex,
    Rwlock,
    Atomic,
    Mvcc,
}

/// Built-in opt-in AEL pack identifiers enabled via `[ael] packs = [...]`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum PackId {
    Data,
    Security,
    Work,
}

/// Priority tier for a `work.Item` matching `schema/packs/work/work.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum WorkPriority {
    P0,
    P1,
    P2,
    P3,
}

/// Lifecycle state for a `work.Item` matching `schema/packs/work/work.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum WorkStatus {
    #[default]
    Proposed,
    Ready,
    InProgress,
    Blocked,
    Deferred,
    Done,
}

/// Classification of a `work.Item` matching `schema/packs/work/work.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum WorkItemKind {
    Bug,
    Feature,
    Chore,
    Research,
}

/// Runtime hazard classification for `Operation.effects` and `Flow.effects`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Effect {
    Blocking,
    Allocates,
    Io,
    Unsafe,
}

/// Structured runtime effect declaration specifying asserted (`has`) and forbidden (`forbids`) hazards.
///
/// Deserializes from either a bare `[Effect]` list (interpreted as `has`) or `{ has?, forbids? }`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EffectSpec {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub has: BTreeSet<Effect>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub forbids: BTreeSet<Effect>,
}

impl EffectSpec {
    /// True if neither `has` nor `forbids` declares any effects.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.has.is_empty() && self.forbids.is_empty()
    }
}

impl<'de> Deserialize<'de> for EffectSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[serde_as]
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawEffectSpec {
            List(BTreeSet<Effect>),
            Struct {
                #[serde(default)]
                #[serde_as(deserialize_as = "DefaultOnNull")]
                has: BTreeSet<Effect>,
                #[serde(default)]
                #[serde_as(deserialize_as = "DefaultOnNull")]
                forbids: BTreeSet<Effect>,
            },
        }
        let spec = match RawEffectSpec::deserialize(deserializer)? {
            RawEffectSpec::List(has) => Self {
                has,
                forbids: BTreeSet::new(),
            },
            RawEffectSpec::Struct { has, forbids } => Self { has, forbids },
        };
        if !spec.has.is_disjoint(&spec.forbids) {
            return Err(de::Error::custom(
                "EffectSpec cannot both declare and forbid the same effect",
            ));
        }
        Ok(spec)
    }
}

/// Execution mode for a `Flow` entity matching `schema/ael/behavior.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FlowMode {
    Pipeline,
    Reconcile,
    Loop,
    Recovery,
}

/// Lifecycle timing for a `Config` entity matching `schema/ael/behavior.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ConfigTiming {
    Compile,
    #[default]
    Boot,
    Dynamic,
}

/// Classification of a `Constraint` entity matching `schema/ael/intent.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ConstraintCategory {
    Platform,
    Resource,
    Security,
    Compatibility,
    Policy,
}

/// Classification of an `Invariant` entity matching `schema/ael/intent.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum InvariantCategory {
    #[default]
    Safety,
    Security,
    Consistency,
    Liveness,
    Budget,
}

/// Typed verifier kind matching `schema/ael/impl/bind.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum VerifierKind {
    Symbol,
    Label,
    File,
}

/// Comparison operator for a quantitative [`Bound`] matching `schema/ael/base.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum BoundOp {
    #[serde(rename = "<=")]
    #[strum(serialize = "<=")]
    Le,
    #[serde(rename = "<")]
    #[strum(serialize = "<")]
    Lt,
    #[serde(rename = ">=")]
    #[strum(serialize = ">=")]
    Ge,
    #[serde(rename = ">")]
    #[strum(serialize = ">")]
    Gt,
    #[serde(rename = "==")]
    #[strum(serialize = "==")]
    Eq,
}

/// Direction of impact for a [`TradeoffSide`] matching `schema/ael/reasoning.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum TradeoffDirection {
    Improves,
    Degrades,
}

/// Lifecycle status of an `Assumption` matching `schema/ael/reasoning.k`.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    AsRefStr,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum AssumptionStatus {
    #[default]
    Active,
    Challenged,
}

/// Concrete encoding of a data representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Display, EnumString, VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum DataFormat {
    Json,
    Yaml,
    Protobuf,
    Sql,
    Toml,
    Binary,
    InMemory,
    Xml,
    Csv,
}

/// Architectural role of a data representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Display, EnumString, VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum DataLayer {
    Wire,
    Domain,
    Orm,
    Storage,
    Event,
}

/// Multiplicity in the direction of a logical relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Display, EnumString, VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum DataCardinality {
    OneToOne,
    OneToMany,
    ManyToOne,
    ManyToMany,
}
