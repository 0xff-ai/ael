//! Pure graph-to-graph rename-aware semantic diff and breaking-change classification.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::diagnostics::{Diagnostic, Severity};
use crate::entity::{
    Bound, ComponentForbid, ComponentUse, Confidentiality, DataIntegrity, Entity, EntityBody,
    EntityKey, EntityKind, Privilege, Regime, Visibility,
};
use crate::graph::Graph;
use crate::rule::Rule;

/// Single field-level mutation between two versions of an entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FieldChange {
    pub field: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// Entity-level semantic change classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum EntityChange {
    Added {
        key: EntityKey,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(required))]
        subtype: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(required))]
        headline: Option<String>,
    },
    Removed {
        key: EntityKey,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(required))]
        subtype: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(required))]
        headline: Option<String>,
    },
    RenamedEntity {
        key: EntityKey,
        from_key: EntityKey,
        from_title: String,
        title: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fields: Vec<FieldChange>,
    },
    Amended {
        key: EntityKey,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(required))]
        subtype: Option<String>,
        fields: Vec<FieldChange>,
    },
}

impl EntityChange {
    /// Primary affected entity key for this change.
    #[must_use]
    pub const fn key(&self) -> &EntityKey {
        match self {
            Self::Added { key, .. }
            | Self::Removed { key, .. }
            | Self::RenamedEntity { key, .. }
            | Self::Amended { key, .. } => key,
        }
    }
}

/// Typed breaking semantic or code-drift change classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum BreakingChange {
    EntityRemoved {
        key: EntityKey,
    },
    FieldChanged {
        key: EntityKey,
        field: String,
    },
    /// An effective boundary now permits explicit types, possibly through inheritance
    /// or target reparenting rather than a directly amended local field.
    TypeOnlyBoundaryWeakened {
        key: EntityKey,
        target: EntityKey,
    },
    ConfigChanged {
        field: String,
        detail: String,
    },
    Drift {
        #[serde(default)]
        entity: Option<EntityKey>,
        #[serde(default)]
        loc: Option<crate::SourceLoc>,
        #[serde(default)]
        verifier_kind: Option<crate::VerifierKind>,
        severity: Severity,
        rule: Rule,
        message: String,
    },
}

impl fmt::Display for BreakingChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EntityRemoved { key } => write!(f, "removed `{key}`"),
            Self::FieldChanged { key, field } => write!(f, "breaking change on `{key}.{field}`"),
            Self::TypeOnlyBoundaryWeakened { key, target } => write!(
                f,
                "explicit type-only imports/exports of `{target}` now allowed by effective boundary on `{key}`"
            ),
            Self::ConfigChanged { field, detail } => {
                write!(f, "breaking config change on `{field}`: {detail}")
            }
            Self::Drift {
                severity,
                rule,
                message,
                ..
            } => write!(f, "[{severity}] {rule}: {message}"),
        }
    }
}

/// Statement wording edit on an intent/contract entity (`review required`, non-blocking).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ContractTextChange {
    pub key: EntityKey,
    pub title: String,
    pub before: String,
    pub after: String,
}

/// Gate tier a classified change falls in under `ael diff --fail-on=breaking`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiffTier {
    /// Structural spec change that weakens a contract; reported in [`GraphDiff::breaking_changes`].
    Breaking,
    /// Code drift that blocks the gate; reported in [`GraphDiff::breaking_changes`].
    DriftBlocker,
    /// Advisory change listed for review; reported in [`GraphDiff::contract_text_changes`].
    ReviewRequired,
}

impl DiffTier {
    /// Every tier in gate-severity order.
    pub const ALL: [Self; 3] = [Self::Breaking, Self::DriftBlocker, Self::ReviewRequired];

    /// Human-readable tier name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Breaking => "Breaking",
            Self::DriftBlocker => "Drift blocker",
            Self::ReviewRequired => "Review required",
        }
    }

    /// True if a change in this tier fails `--fail-on=breaking`.
    #[must_use]
    const fn fails_gate(self) -> bool {
        matches!(self, Self::Breaking | Self::DriftBlocker)
    }
}

/// Security lattice axis compared by [`FieldCondition::LevelChanged`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityAxis {
    Integrity,
    Confidentiality,
    Privilege,
}

/// Condition on a field's before and after values under which a [`ChangeRule`] applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldCondition {
    /// The value changed in any way.
    AnyChange,
    /// An array item present before is absent after.
    ItemsRemoved,
    /// An obligation loses all declared verifiers, regardless of its gap declarations.
    LastVerifierRemoved,
    /// A `Bound` present before has no equally tight or tighter bound after.
    BoundsLoosened,
    /// A regime covered before is not inside any single regime listed after (absent: always holds).
    RegimesNarrowed,
    /// Visibility after is narrower than before (unset counts as public).
    VisibilityNarrowed,
    /// An `impl.code` territory glob present before is dropped or narrowed.
    CodeGlobsNarrowed,
    /// The security level on this axis changed (unset counts as the axis default).
    LevelChanged(SecurityAxis),
}

impl FieldCondition {
    /// Short description of the condition for reference tables.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::AnyChange => "any change",
            Self::LastVerifierRemoved => "the last verifier is removed",
            Self::ItemsRemoved => "an item is removed",
            Self::BoundsLoosened => "a bound is loosened or dropped",
            Self::RegimesNarrowed => "a regime is narrowed or dropped",
            Self::VisibilityNarrowed => "visibility narrows",
            Self::CodeGlobsNarrowed => "a code territory glob is dropped or narrowed",
            Self::LevelChanged(SecurityAxis::Integrity) => "integrity level changes",
            Self::LevelChanged(SecurityAxis::Confidentiality) => "confidentiality level changes",
            Self::LevelChanged(SecurityAxis::Privilege) => "privilege level changes",
        }
    }

    fn holds(self, before: Option<&Value>, after: Option<&Value>) -> bool {
        match self {
            Self::AnyChange => true,
            Self::LastVerifierRemoved => {
                before
                    .and_then(Value::as_array)
                    .is_some_and(|v| !v.is_empty())
                    && after.and_then(Value::as_array).is_none_or(Vec::is_empty)
            }
            Self::ItemsRemoved => GraphDiffer::array_items_removed(before, after),
            Self::BoundsLoosened => GraphDiffer::bounds_loosened(before, after),
            Self::RegimesNarrowed => GraphDiffer::regimes_narrowed(before, after),
            Self::VisibilityNarrowed => GraphDiffer::visibility_narrowed(
                before.and_then(Value::as_str),
                after.and_then(Value::as_str),
            ),
            Self::CodeGlobsNarrowed => GraphDiffer::code_globs_narrowed(before, after),
            Self::LevelChanged(SecurityAxis::Integrity) => {
                GraphDiffer::security_axis_changed::<DataIntegrity>(before, after)
            }
            Self::LevelChanged(SecurityAxis::Confidentiality) => {
                GraphDiffer::security_axis_changed::<Confidentiality>(before, after)
            }
            Self::LevelChanged(SecurityAxis::Privilege) => {
                GraphDiffer::security_axis_changed::<Privilege>(before, after)
            }
        }
    }
}

/// Kind of change a [`ChangeRule`] matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeMatch {
    /// An entity present before is absent after (inferred renames are not removals).
    EntityRemoved,
    /// A named field on an entity of one of `kinds` changed and `when` holds.
    Field {
        kinds: &'static [EntityKind],
        fields: &'static [&'static str],
        when: FieldCondition,
    },
    /// A target-keyed `<list>[<target>]` entry on an entity of one of `kinds` was removed.
    EntryRemoved {
        kinds: &'static [EntityKind],
        list: &'static str,
    },
    /// A `.ael/kcl.mod` workspace configuration setting weakened enforcement.
    WorkspaceConfig {
        field: &'static str,
        condition: &'static str,
    },
    /// A code-drift finding at this severity, whatever its rule.
    DriftSeverity(Severity),
    /// A code-drift finding for this rule, at any severity.
    DriftRule(Rule),
}

/// One row of [`CHANGE_RULES`]: a kind of change, its gate tier, and what the rule says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeRule {
    pub tier: DiffTier,
    pub matches: ChangeMatch,
    pub statement: &'static str,
}

impl ChangeRule {
    /// First row matching the removal of an entity.
    #[must_use]
    fn for_removal() -> Option<&'static Self> {
        CHANGE_RULES
            .iter()
            .find(|row| matches!(row.matches, ChangeMatch::EntityRemoved))
    }

    /// First row matching a change to `field` on an entity of `kind`.
    ///
    /// `before` should already have references to renamed entities rewritten to their new
    /// ids, so a field that only follows a rename never matches.
    #[must_use]
    fn for_field(
        kind: EntityKind,
        field: &str,
        before: Option<&Value>,
        after: Option<&Value>,
    ) -> Option<&'static Self> {
        CHANGE_RULES.iter().find(|row| match row.matches {
            ChangeMatch::Field {
                kinds,
                fields,
                when,
            } => {
                kinds.contains(&kind)
                    && fields.iter().any(|pattern| {
                        *pattern == field
                            || pattern.split_once("[*]").is_some_and(|(head, tail)| {
                                field
                                    .strip_prefix(head)
                                    .and_then(|rest| rest.strip_prefix('['))
                                    .is_some_and(|rest| {
                                        rest.strip_suffix(tail)
                                            .is_some_and(|target| target.ends_with(']'))
                                    })
                            })
                    })
                    && when.holds(before, after)
            }
            ChangeMatch::EntryRemoved { kinds, list } => {
                kinds.contains(&kind)
                    && field
                        .strip_prefix(list)
                        .is_some_and(|rest| rest.starts_with('[') && rest.ends_with(']'))
                    && after.is_none()
            }
            ChangeMatch::EntityRemoved
            | ChangeMatch::WorkspaceConfig { .. }
            | ChangeMatch::DriftSeverity(_)
            | ChangeMatch::DriftRule(_) => false,
        })
    }

    /// First row matching a code-drift finding.
    #[must_use]
    fn for_drift(diag: &Diagnostic) -> Option<&'static Self> {
        CHANGE_RULES.iter().find(|row| match row.matches {
            ChangeMatch::DriftSeverity(severity) => diag.severity == severity,
            ChangeMatch::DriftRule(rule) => diag.rule == rule,
            ChangeMatch::EntityRemoved
            | ChangeMatch::Field { .. }
            | ChangeMatch::EntryRemoved { .. }
            | ChangeMatch::WorkspaceConfig { .. } => false,
        })
    }
}

const CONTRACTS: &[EntityKind] = &[
    EntityKind::Invariant,
    EntityKind::Constraint,
    EntityKind::Requirement,
];
const CONTRACTS_AND_MEASURES: &[EntityKind] = &[
    EntityKind::Invariant,
    EntityKind::Constraint,
    EntityKind::Requirement,
    EntityKind::Measure,
];
const INTERFACES_AND_STATES: &[EntityKind] = &[EntityKind::Interface, EntityKind::State];
const PRESERVING_KINDS: &[EntityKind] = &[
    EntityKind::Interface,
    EntityKind::Operation,
    EntityKind::Component,
    EntityKind::State,
];

/// What `ael diff` classifies, and in which tier. The classifier reads this table: a change is
/// classified by the first row it matches, and a change that matches no row
/// is still listed in the diff but falls in no tier and does not affect the gate.
pub static CHANGE_RULES: &[ChangeRule] = &[
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::EntityRemoved,
        statement: "Removing an entity of any kind is breaking; an inferred rename is not a removal.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Interface],
            fields: &["mechanism", "compatibility", "delivery"],
            when: FieldCondition::AnyChange,
        },
        statement: "Changing an interface's mechanism, compatibility promise or delivery semantics breaks its callers.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: INTERFACES_AND_STATES,
            fields: &["security.integrity"],
            when: FieldCondition::LevelChanged(SecurityAxis::Integrity),
        },
        statement: "Changing the data integrity level of an interface or state, in either direction, is breaking.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: INTERFACES_AND_STATES,
            fields: &["security.confidentiality"],
            when: FieldCondition::LevelChanged(SecurityAxis::Confidentiality),
        },
        statement: "Changing the confidentiality level of an interface or state, in either direction, is breaking.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: PRESERVING_KINDS,
            fields: &["preserves"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping an invariant from `preserves` withdraws a guarantee that dependents rely on.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Operation],
            fields: &["component", "interface", "errors", "pre", "post"],
            when: FieldCondition::AnyChange,
        },
        statement: "Moving an operation to another component or interface, or changing its errors, preconditions or postconditions, breaks its callers.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Operation],
            fields: &["satisfies"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping a requirement from an operation's `satisfies` withdraws a promised capability.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Operation],
            fields: &["security.sanitizes"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping an invariant from an operation's `security.sanitizes` stops it discharging taint for that invariant.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: CONTRACTS,
            fields: &["category"],
            when: FieldCondition::AnyChange,
        },
        statement: "Recategorizing an invariant, constraint or requirement changes what kind of promise it makes.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: CONTRACTS_AND_MEASURES,
            fields: &["scope"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping an entity from the `scope` of an invariant, constraint, requirement or measure narrows what it covers.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: CONTRACTS,
            fields: &["bounds"],
            when: FieldCondition::BoundsLoosened,
        },
        statement: "Loosening or dropping a bound of an invariant, constraint or requirement weakens it; adding bounds where none existed is not breaking.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Invariant, EntityKind::Constraint],
            fields: &["holds_in"],
            when: FieldCondition::RegimesNarrowed,
        },
        statement: "Narrowing `holds_in`, or adding it to an invariant or constraint that always held, weakens the guarantee; widening or removing it does not.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Measure],
            fields: &["unit"],
            when: FieldCondition::AnyChange,
        },
        statement: "Changing a measure's unit changes the meaning of every value and bound expressed in it.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Component],
            fields: &["security.privilege"],
            when: FieldCondition::LevelChanged(SecurityAxis::Privilege),
        },
        statement: "Changing a component's privilege level, in either direction, is breaking.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Component],
            fields: &["visibility"],
            when: FieldCondition::VisibilityNarrowed,
        },
        statement: "Narrowing a component's visibility, with unset counting as public, cuts off existing dependents.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Component],
            fields: &["forbids[*].allow_explicit_type_only_imports"],
            when: FieldCondition::AnyChange,
        },
        statement: "Changing a forbid's type-only import exemption changes the enforced component boundary.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::EntryRemoved {
            kinds: &[EntityKind::Component],
            list: "forbids",
        },
        statement: "Removing a component's `forbids` entry for a target lets it depend on that target again.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Component],
            fields: &["forbids", "implements"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping an item from a component's `forbids` or `implements` list weakens its boundary or withdraws an interface it provided.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Component],
            fields: &["impl.code"],
            when: FieldCondition::CodeGlobsNarrowed,
        },
        statement: "Dropping or narrowing a component's `impl.code` territory globs removes files from its boundary checks.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::WorkspaceConfig {
            field: "kcl.mod [ael].ignore",
            condition: "a pattern is added",
        },
        statement: "Adding a glob to `[ael] ignore` in `.ael/kcl.mod` excludes paths from production drift and boundary checks.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::WorkspaceConfig {
            field: "kcl.mod [ael].packs",
            condition: "a pack is removed",
        },
        statement: "Removing a pack from `[ael] packs` in `.ael/kcl.mod` disables its architectural rules.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::WorkspaceConfig {
            field: "kcl.mod [ael].experimental",
            condition: "a gate is removed",
        },
        statement: "Removing an experimental gate from `.ael/kcl.mod` can disable a language or reduce coverage.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::WorkspaceConfig {
            field: "kcl.mod [ael.source_roots]",
            condition: "a root is added, removed or reordered",
        },
        statement: "Changing the search roots or their order can redirect imports to a different provider.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::WorkspaceConfig {
            field: "kcl.mod [ael].track_assets",
            condition: "a pattern is removed",
        },
        statement: "Removing a tracked asset pattern can exclude files from ownership checks.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::State],
            fields: &["component", "form", "persistence", "concurrency", "access"],
            when: FieldCondition::AnyChange,
        },
        statement: "Changing a state's owning component, form, persistence, concurrency or access breaks code that reads or writes it.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::State],
            fields: &["phases"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping a phase from a state's `phases` breaks code and transitions that reach it.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: EntityKind::OBLIGATIONS,
            fields: &["impl.verifiers"],
            when: FieldCondition::LastVerifierRemoved,
        },
        statement: "Removing the last verifier breaks an obligation even if a gap is declared.",
    },
    ChangeRule {
        tier: DiffTier::DriftBlocker,
        matches: ChangeMatch::DriftSeverity(Severity::Error),
        statement: "Any error-severity finding from comparing the code at both revisions, such as a forbidden import, blocks the gate.",
    },
    ChangeRule {
        tier: DiffTier::DriftBlocker,
        matches: ChangeMatch::DriftRule(Rule::DriftSignatureChanged),
        statement: "A changed signature of an anchored symbol that is not repinned in `.ael/ael.pins` blocks the gate at any severity.",
    },
    ChangeRule {
        tier: DiffTier::DriftBlocker,
        matches: ChangeMatch::DriftRule(Rule::DriftLabelModified),
        statement: "An `@ael-label` section changed without a repin in `.ael/ael.pins` blocks the gate at any severity.",
    },
    ChangeRule {
        tier: DiffTier::DriftBlocker,
        matches: ChangeMatch::DriftRule(Rule::DriftVerifierModified),
        statement: "A verifier changed without a repin in `.ael/ael.pins` blocks the gate at any severity.",
    },
    ChangeRule {
        tier: DiffTier::ReviewRequired,
        matches: ChangeMatch::Field {
            kinds: CONTRACTS_AND_MEASURES,
            fields: &["statement"],
            when: FieldCondition::AnyChange,
        },
        statement: "Rewording the `statement` of an invariant, constraint, requirement or measure is listed for review and does not fail the gate.",
    },
];

/// Widest line [`render_change_rules_help`] emits.
const CHANGE_RULES_HELP_WIDTH: usize = 100;

impl ChangeMatch {
    /// Plain-text description of what this match covers, e.g.
    /// `component: visibility (visibility narrows)`.
    #[must_use]
    pub fn describe(self) -> String {
        let kinds = |kinds: &[EntityKind]| {
            kinds
                .iter()
                .map(|kind| kind.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self {
            Self::EntityRemoved => "entity of any kind removed".to_owned(),
            Self::Field {
                kinds: on,
                fields,
                when,
            } => format!("{}: {} ({})", kinds(on), fields.join(", "), when.describe()),
            Self::EntryRemoved { kinds: on, list } => {
                format!("{}: {list}[<target>] (the entry is removed)", kinds(on))
            }
            Self::WorkspaceConfig { field, condition } => {
                format!("{field} ({condition})")
            }
            Self::DriftSeverity(severity) => format!(
                "drift finding at {} severity",
                severity.to_string().to_ascii_lowercase()
            ),
            Self::DriftRule(rule) => format!("drift finding {rule} (any severity)"),
        }
    }
}

/// Render the tiers and [`CHANGE_RULES`] as plain terminal help text, no line wider than
/// `CHANGE_RULES_HELP_WIDTH`. `ael diff --help` prints it.
#[must_use]
pub fn render_change_rules_help() -> String {
    let mut out = String::from("Breaking-change rules (--fail-on=breaking):\n");
    push_wrapped(
        &mut out,
        "  ",
        "Each change takes the tier of the rule it matches. A change that matches no rule is \
         still listed but has no tier and does not affect the gate. Drift findings are \
         classified after waivers apply. A reference updated to follow a rename is not \
         counted as a change.",
    );
    for tier in DiffTier::ALL {
        let gate = if tier.fails_gate() {
            "fails the gate"
        } else {
            "passes the gate and is listed for review"
        };
        out.push('\n');
        out.push_str(&format!("{} ({gate}):\n", tier.label()));
        for row in CHANGE_RULES.iter().filter(|row| row.tier == tier) {
            push_wrapped(&mut out, "  ", &row.matches.describe());
            push_wrapped(&mut out, "      ", row.statement);
        }
    }
    out.truncate(out.trim_end().len());
    out
}

fn push_wrapped(out: &mut String, indent: &str, text: &str) {
    let mut line = String::from(indent);
    for word in text.split_whitespace() {
        if line.len() > indent.len() && line.len() + 1 + word.len() > CHANGE_RULES_HELP_WIDTH {
            out.push_str(&line);
            out.push('\n');
            line = String::from(indent);
        }
        if line.len() > indent.len() {
            line.push(' ');
        }
        line.push_str(word);
    }
    out.push_str(&line);
    out.push('\n');
}

/// Revision-agnostic semantic diff, impact, and breaking-change summary between two [`Graph`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GraphDiff {
    pub changes: Vec<EntityChange>,
    pub impacted_invariants: Vec<EntityKey>,
    pub impacted_decisions: Vec<EntityKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breaking_changes: Vec<BreakingChange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contract_text_changes: Vec<ContractTextChange>,
}

impl Graph {
    /// Infer same-kind renames only when the evidence identifies one pair in both directions.
    #[must_use]
    pub fn renames_to(&self, after: &Self) -> BTreeMap<EntityKey, EntityKey> {
        let added: Vec<_> = after
            .entities
            .values()
            .filter(|e| !self.entities.contains_key(&e.key))
            .collect();
        // Only one candidate per removed key can survive the uniqueness check.
        let mut pairs = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for old in self
            .entities
            .values()
            .filter(|e| !after.entities.contains_key(&e.key))
        {
            for new in &added {
                if old.key.kind != new.key.kind {
                    continue;
                }
                let same_statement =
                    !old.statement.trim().is_empty() && old.statement == new.statement;
                let same_binding = self
                    .impl_bindings
                    .get(&old.key)
                    .zip(after.impl_bindings.get(&new.key))
                    .is_some_and(|(a, b)| {
                        (!a.code.is_empty() && a.code == b.code)
                            || (!a.verifiers.is_empty() && a.verifiers == b.verifiers)
                    });
                if same_statement || same_binding {
                    *counts.entry(&old.key).or_insert(0) += 1;
                    *counts.entry(&new.key).or_insert(0) += 1;
                    pairs.insert(&old.key, &new.key);
                }
            }
        }
        pairs
            .into_iter()
            .filter(|(a, b)| counts[a] == 1 && counts[b] == 1)
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect()
    }

    /// Pure graph-to-graph semantic diff with automatic rename matching across revisions.
    ///
    /// Diffs entities using [`Entity::to_raw_map`] plus merged `impl`/`security` overlays so typed
    /// core fields, overlay bindings, and repo-local `.ael/ext/*.k` `extra` fields are compared cleanly.
    #[must_use]
    pub fn diff(&self, after: &Self, drift_findings: &[Diagnostic]) -> GraphDiff {
        GraphDiffer::new(self, after).diff(drift_findings)
    }
}

impl Entity {
    /// Compute field-level differences between `self` and `other` across base metadata,
    /// typed core fields, and extension `extra` fields (excluding graph-level overlays).
    #[must_use]
    pub fn diff_fields(&self, other: &Self) -> Vec<FieldChange> {
        GraphDiffer::diff_raw_maps(&self.to_raw_map(), &other.to_raw_map())
    }
}

struct GraphDiffer<'a> {
    before: &'a Graph,
    after: &'a Graph,
    rename_old_to_new: BTreeMap<EntityKey, EntityKey>,
}

impl<'a> GraphDiffer<'a> {
    fn new(before: &'a Graph, after: &'a Graph) -> Self {
        Self {
            before,
            after,
            rename_old_to_new: before.renames_to(after),
        }
    }

    fn diff(&self, drift_findings: &[Diagnostic]) -> GraphDiff {
        let rename_new_to_old: BTreeMap<_, _> = self
            .rename_old_to_new
            .iter()
            .map(|(old, new)| (new, old))
            .collect();
        let mut all_keys: BTreeSet<&EntityKey> = BTreeSet::new();
        all_keys.extend(self.before.entities.keys());
        all_keys.extend(self.after.entities.keys());

        let mut changes = Vec::new();
        let mut touched_before = BTreeSet::new();
        let mut touched_after = BTreeSet::new();

        for key in all_keys {
            if self.rename_old_to_new.contains_key(key) {
                // Emitted when visiting its matched `new_key` for deterministic key ordering.
                continue;
            }
            if let Some(&old_key) = rename_new_to_old.get(key) {
                let a = &self.before.entities[old_key];
                let b = &self.after.entities[key];
                touched_before.insert(old_key.clone());
                touched_after.insert(key.clone());
                let fields: Vec<FieldChange> = self
                    .diff_entity_with_overlays(old_key, a, key, b)
                    .into_iter()
                    .filter(|fc| fc.field != "id")
                    .collect();
                changes.push(EntityChange::RenamedEntity {
                    key: key.clone(),
                    from_key: old_key.clone(),
                    from_title: a.title.clone(),
                    title: b.title.clone(),
                    fields,
                });
                continue;
            }

            match (self.before.entities.get(key), self.after.entities.get(key)) {
                (None, Some(e)) => {
                    touched_after.insert(key.clone());
                    changes.push(EntityChange::Added {
                        key: key.clone(),
                        title: e.title.clone(),
                        subtype: e.subtype.clone(),
                        headline: e.headline().map(ToOwned::to_owned),
                    });
                }
                (Some(e), None) => {
                    touched_before.insert(key.clone());
                    changes.push(EntityChange::Removed {
                        key: key.clone(),
                        title: e.title.clone(),
                        subtype: e.subtype.clone(),
                        headline: e.headline().map(ToOwned::to_owned),
                    });
                }
                (Some(a), Some(b)) => {
                    let fields = self.diff_entity_with_overlays(key, a, key, b);
                    if fields.is_empty() {
                        continue;
                    }
                    touched_before.insert(key.clone());
                    touched_after.insert(key.clone());
                    changes.push(EntityChange::Amended {
                        key: key.clone(),
                        title: b.title.clone(),
                        subtype: b.subtype.clone(),
                        fields,
                    });
                }
                (None, None) => {}
            }
        }

        let mut impacted_invariants = BTreeSet::new();
        let mut impacted_decisions = BTreeSet::new();
        Self::collect_impacted(
            self.before,
            &touched_before,
            &mut impacted_invariants,
            &mut impacted_decisions,
        );
        Self::collect_impacted(
            self.after,
            &touched_after,
            &mut impacted_invariants,
            &mut impacted_decisions,
        );

        let (mut breaking_changes, contract_text_changes) =
            self.classify_changes(&changes, drift_findings);
        for (key, target) in self.type_only_boundary_weakenings(&changes) {
            let field = format!("forbids[{target}].allow_explicit_type_only_imports");
            if ChangeRule::for_field(key.kind, &field, Some(&Value::Bool(false)), Some(&Value::Bool(true)))
                .is_some_and(|rule| rule.tier.fails_gate())
                && !breaking_changes.iter().any(|change| matches!(change,
                    BreakingChange::FieldChanged { key: existing, field: name } if existing == &key && name == &field))
            {
                breaking_changes.push(BreakingChange::TypeOnlyBoundaryWeakened { key, target });
            }
        }

        GraphDiff {
            changes,
            impacted_invariants: impacted_invariants.into_iter().collect(),
            impacted_decisions: impacted_decisions.into_iter().collect(),
            breaking_changes,
            contract_text_changes,
        }
    }

    /// Check effective modes only where source policy or target ancestry changed.
    /// A newly overriding entry can weaken an inherited rule without flipping a local field.
    fn type_only_boundary_weakenings(
        &self,
        changes: &[EntityChange],
    ) -> BTreeSet<(EntityKey, EntityKey)> {
        let mut sources = BTreeSet::new();
        let mut targets = BTreeSet::new();
        for change in changes {
            let key = change.key();
            if key.kind != EntityKind::Component {
                continue;
            }
            let (policy, ancestry) = match change {
                EntityChange::Added { .. } | EntityChange::Removed { .. } => (true, true),
                EntityChange::Amended { fields, .. }
                | EntityChange::RenamedEntity { fields, .. } => (
                    fields
                        .iter()
                        .any(|field| field.field.starts_with("forbids")),
                    fields.iter().any(|field| field.field == "parent"),
                ),
            };
            if policy || ancestry {
                sources.extend(self.after.component_subtree(key));
            }
            if ancestry {
                targets.extend(self.after.component_subtree(key));
            }
        }
        if sources.is_empty() && targets.is_empty() {
            return BTreeSet::new();
        }
        let reverse: BTreeMap<_, _> = self
            .rename_old_to_new
            .iter()
            .map(|(before, after)| (after, before))
            .collect();
        // New descendants inherit their nearest pre-existing ancestor's baseline policy.
        let before_key = |key: &EntityKey| {
            self.after
                .component_ancestors(key)
                .into_iter()
                .find_map(|ancestor| {
                    let key = reverse.get(&ancestor).copied().unwrap_or(&ancestor);
                    self.before
                        .entities
                        .get(key)?
                        .as_component()
                        .map(|_| key.clone())
                })
        };
        let mut subtrees = BTreeMap::new();
        let mut weakened = BTreeSet::new();
        for (source, entity) in &self.after.entities {
            if entity.as_component().is_none() {
                continue;
            }
            let Some(old_source) = before_key(source) else {
                continue;
            };
            let after = self.after.component_forbids(source);
            if after.is_empty() {
                continue;
            }
            let before = self.before.component_forbids(&old_source);
            if before.is_empty() {
                continue;
            }
            let mut candidates = targets.clone();
            if sources.contains(source) {
                for ancestor in self.after.component_ancestors(source) {
                    let Some(spec) = self.after.entities[&ancestor].as_component() else {
                        continue;
                    };
                    for entry in spec
                        .forbids
                        .iter()
                        .filter(|entry| entry.allow_explicit_type_only_imports)
                    {
                        candidates.extend(
                            subtrees
                                .entry(entry.key())
                                .or_insert_with(|| self.after.component_subtree(&entry.key()))
                                .iter()
                                .cloned(),
                        );
                    }
                }
            }
            for target in candidates {
                if source == &target {
                    continue;
                }
                let Some((declared_by, entry)) = after
                    .origin(&target)
                    .filter(|(_, entry)| entry.allow_explicit_type_only_imports)
                else {
                    continue;
                };
                let Some(old_target) = before_key(&target) else {
                    continue;
                };
                if old_source != old_target
                    && before
                        .origin(&old_target)
                        .is_some_and(|(_, entry)| !entry.allow_explicit_type_only_imports)
                {
                    weakened.insert((declared_by.clone(), entry.key()));
                }
            }
        }
        weakened
    }

    fn diff_entity_with_overlays(
        &self,
        before_key: &EntityKey,
        a: &Entity,
        after_key: &EntityKey,
        b: &Entity,
    ) -> Vec<FieldChange> {
        let mut raw_a = a.to_raw_map();
        let mut raw_b = b.to_raw_map();
        Self::insert_overlay_fields(self.before, before_key, &mut raw_a);
        Self::insert_overlay_fields(self.after, after_key, &mut raw_b);

        let mut dep_changes = Vec::new();
        if let (EntityBody::Component(cmp_a), EntityBody::Component(cmp_b)) = (&a.body, &b.body) {
            raw_a.remove("uses");
            raw_b.remove("uses");
            self.diff_target_keyed_entries(
                "uses",
                &cmp_a.uses,
                &cmp_b.uses,
                ComponentUse::key,
                |target, ua, ub, out| {
                    self.diff_optional_field(
                        &format!("uses[{target}].purpose"),
                        ua.purpose.clone().map(Value::String),
                        ub.purpose.clone().map(Value::String),
                        out,
                    );
                    self.diff_optional_field(
                        &format!("uses[{target}].via"),
                        Self::opt_vec_json(&ua.via),
                        Self::opt_vec_json(&ub.via),
                        out,
                    );
                    self.diff_optional_field(
                        &format!("uses[{target}].parts"),
                        Self::opt_vec_json(&ua.parts),
                        Self::opt_vec_json(&ub.parts),
                        out,
                    );
                },
                &mut dep_changes,
            );

            raw_a.remove("forbids");
            raw_b.remove("forbids");
            self.diff_target_keyed_entries(
                "forbids",
                &cmp_a.forbids,
                &cmp_b.forbids,
                ComponentForbid::key,
                |target, fa, fb, out| {
                    self.diff_optional_field(
                        &format!("forbids[{target}].per"),
                        Self::opt_vec_json(&fa.per),
                        Self::opt_vec_json(&fb.per),
                        out,
                    );
                    self.diff_optional_field(
                        &format!("forbids[{target}].allow_explicit_type_only_imports"),
                        Some(Value::Bool(fa.allow_explicit_type_only_imports)),
                        Some(Value::Bool(fb.allow_explicit_type_only_imports)),
                        out,
                    );
                    self.diff_optional_field(
                        &format!("forbids[{target}].reason"),
                        fa.reason.clone().map(Value::String),
                        fb.reason.clone().map(Value::String),
                        out,
                    );
                },
                &mut dep_changes,
            );
        }

        let mut out = Self::diff_raw_maps(&raw_a, &raw_b);
        if !dep_changes.is_empty() {
            out.extend(dep_changes);
            out.sort_by(|lhs, rhs| lhs.field.cmp(&rhs.field));
        }
        out
    }

    fn opt_vec_json<T: Serialize>(items: &[T]) -> Option<Value> {
        (!items.is_empty())
            .then(|| serde_json::to_value(items).ok())
            .flatten()
    }

    fn diff_optional_field(
        &self,
        field: &str,
        before: Option<Value>,
        after: Option<Value>,
        out: &mut Vec<FieldChange>,
    ) {
        let norm_before = before.as_ref().map(|v| self.normalize_renamed_refs(v));
        if norm_before == after {
            return;
        }
        out.push(FieldChange {
            field: field.to_string(),
            before,
            after,
        });
    }

    fn diff_target_keyed_entries<T, K, F>(
        &self,
        field_prefix: &str,
        before: &[T],
        after: &[T],
        key_fn: K,
        mut diff_fields: F,
        out: &mut Vec<FieldChange>,
    ) where
        T: Serialize,
        K: Fn(&T) -> EntityKey,
        F: FnMut(&EntityKey, &T, &T, &mut Vec<FieldChange>),
    {
        let map_a: BTreeMap<EntityKey, &T> = before
            .iter()
            .map(|entry| {
                let raw_key = key_fn(entry);
                let canonical_key = self
                    .rename_old_to_new
                    .get(&raw_key)
                    .cloned()
                    .unwrap_or(raw_key);
                (canonical_key, entry)
            })
            .collect();
        let map_b: BTreeMap<EntityKey, &T> =
            after.iter().map(|entry| (key_fn(entry), entry)).collect();

        let mut targets: BTreeSet<&EntityKey> = BTreeSet::new();
        targets.extend(map_a.keys());
        targets.extend(map_b.keys());

        for target in targets {
            match (map_a.get(target), map_b.get(target)) {
                (None, Some(eb)) => {
                    out.push(FieldChange {
                        field: format!("{field_prefix}[{target}]"),
                        before: None,
                        after: serde_json::to_value(eb).ok(),
                    });
                }
                (Some(ea), None) => {
                    out.push(FieldChange {
                        field: format!("{field_prefix}[{target}]"),
                        before: serde_json::to_value(ea).ok(),
                        after: None,
                    });
                }
                (Some(ea), Some(eb)) => {
                    diff_fields(target, ea, eb, out);
                }
                (None, None) => {}
            }
        }
    }

    fn insert_overlay_fields(graph: &Graph, key: &EntityKey, out: &mut Map<String, Value>) {
        fn insert_list(out: &mut Map<String, Value>, field: &str, items: &[impl Serialize]) {
            if !items.is_empty()
                && let Ok(value) = serde_json::to_value(items)
            {
                out.insert(field.to_owned(), value);
            }
        }

        if let Some(bind) = graph.impl_bindings.get(key) {
            insert_list(out, "impl.code", &bind.code);
            insert_list(out, "impl.verifiers", &bind.verifiers);
            insert_list(out, "impl.gaps", &bind.gaps);
        }
        if let Some(sec) = graph.security_bindings.get(key) {
            if let Some(privilege) = sec.privilege
                && let Ok(val) = serde_json::to_value(privilege)
            {
                out.insert("security.privilege".to_string(), val);
            }
            if let Some(integrity) = sec.integrity
                && let Ok(val) = serde_json::to_value(integrity)
            {
                out.insert("security.integrity".to_string(), val);
            }
            if let Some(confidentiality) = sec.confidentiality
                && let Ok(val) = serde_json::to_value(confidentiality)
            {
                out.insert("security.confidentiality".to_string(), val);
            }
            insert_list(out, "security.sanitizes", &sec.sanitizes);
        }
    }

    fn diff_raw_maps(raw_a: &Map<String, Value>, raw_b: &Map<String, Value>) -> Vec<FieldChange> {
        let mut keys: BTreeSet<&str> = BTreeSet::new();
        keys.extend(raw_a.keys().map(String::as_str));
        keys.extend(raw_b.keys().map(String::as_str));

        let mut out = Vec::new();
        for field in keys {
            let va = raw_a.get(field);
            let vb = raw_b.get(field);
            if va != vb {
                out.push(FieldChange {
                    field: field.to_owned(),
                    before: va.cloned(),
                    after: vb.cloned(),
                });
            }
        }
        out
    }

    fn collect_impacted(
        graph: &Graph,
        touched_keys: &BTreeSet<EntityKey>,
        impacted_invariants: &mut BTreeSet<EntityKey>,
        impacted_decisions: &mut BTreeSet<EntityKey>,
    ) {
        for key in touched_keys {
            if key.kind == EntityKind::Invariant {
                impacted_invariants.insert(key.clone());
            }
            if key.kind == EntityKind::Decision {
                impacted_decisions.insert(key.clone());
            }
            for edge in graph.outgoing(key).iter().chain(graph.incoming(key).iter()) {
                for endpoint in [&edge.src, &edge.dst] {
                    if endpoint.kind == EntityKind::Invariant {
                        impacted_invariants.insert(endpoint.clone());
                    } else if endpoint.kind == EntityKind::Decision {
                        impacted_decisions.insert(endpoint.clone());
                    }
                }
            }
        }
    }

    fn verifier_kind(&self, diag: &Diagnostic) -> Option<crate::VerifierKind> {
        if diag.rule != Rule::DriftVerifierModified {
            return None;
        }
        let refs = self.after.verifier_refs(diag.entity.as_ref()?);
        if let Some(loc) = &diag.loc && refs.iter().any(|v| {
            matches!(v, crate::VerifierRef::File(f) if loc.file == std::path::Path::new(&f.path))
        }) {
            Some(crate::VerifierKind::File)
        } else {
            Some(crate::VerifierKind::Symbol)
        }
    }

    fn classify_changes(
        &self,
        changes: &[EntityChange],
        drift_findings: &[Diagnostic],
    ) -> (Vec<BreakingChange>, Vec<ContractTextChange>) {
        let mut breaking = Vec::new();
        let mut contract_text = Vec::new();

        for change in changes {
            match change {
                EntityChange::Removed { key, .. } => {
                    if ChangeRule::for_removal().is_some_and(|row| row.tier.fails_gate()) {
                        breaking.push(BreakingChange::EntityRemoved { key: key.clone() });
                    }
                }
                EntityChange::Amended { key, fields, .. }
                | EntityChange::RenamedEntity { key, fields, .. } => {
                    self.collect_breaking_field_changes(
                        &self.after.entities[key],
                        fields,
                        &mut breaking,
                        &mut contract_text,
                    );
                }
                EntityChange::Added { .. } => {}
            }
        }

        for diag in drift_findings {
            if ChangeRule::for_drift(diag).is_some_and(|row| row.tier.fails_gate()) {
                breaking.push(BreakingChange::Drift {
                    verifier_kind: self.verifier_kind(diag),
                    entity: diag.entity.clone(),
                    loc: diag.loc.clone(),
                    severity: diag.severity,
                    rule: diag.rule,
                    message: diag.message.clone(),
                });
            }
        }

        (breaking, contract_text)
    }

    fn collect_breaking_field_changes(
        &self,
        entity: &Entity,
        fields: &[FieldChange],
        out: &mut Vec<BreakingChange>,
        contract_text: &mut Vec<ContractTextChange>,
    ) {
        let key = &entity.key;
        for fc in fields {
            let norm_before = fc.before.as_ref().map(|v| self.normalize_renamed_refs(v));
            if norm_before.as_ref() == fc.after.as_ref() {
                // Field only changed to follow an inferred rename.
                continue;
            }
            let Some(row) =
                ChangeRule::for_field(key.kind, &fc.field, norm_before.as_ref(), fc.after.as_ref())
            else {
                continue;
            };
            if row.tier.fails_gate() {
                out.push(BreakingChange::FieldChanged {
                    key: key.clone(),
                    field: fc.field.clone(),
                });
            } else {
                let text =
                    |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or_default().to_string();
                contract_text.push(ContractTextChange {
                    key: key.clone(),
                    title: entity.title.clone(),
                    before: text(fc.before.as_ref()),
                    after: text(fc.after.as_ref()),
                });
            }
        }
    }

    fn security_axis_changed<T: Default + FromStr + PartialEq>(
        before: Option<&Value>,
        after: Option<&Value>,
    ) -> bool {
        let resolve = |v: Option<&Value>| -> Option<T> {
            match v {
                None => Some(T::default()),
                Some(val) => val.as_str().and_then(|s| s.parse::<T>().ok()),
            }
        };
        match (resolve(before), resolve(after)) {
            (Some(b), Some(a)) => b != a,
            _ => before != after,
        }
    }

    fn visibility_narrowed(before: Option<&str>, after: Option<&str>) -> bool {
        let parse_vis = |v: Option<&str>| {
            v.and_then(|s| s.parse::<Visibility>().ok())
                .unwrap_or(Visibility::Public)
        };
        parse_vis(after).is_narrower_than(parse_vis(before))
    }

    fn code_globs_narrowed(before: Option<&Value>, after: Option<&Value>) -> bool {
        fn globs(value: Option<&Value>) -> Vec<&str> {
            value
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|item| {
                    (item.get("kind").and_then(Value::as_str) == Some("glob"))
                        .then(|| item.get("pattern").and_then(Value::as_str))
                        .flatten()
                })
                .collect()
        }
        let before_globs = globs(before);
        if before_globs.is_empty() {
            return false;
        }
        let after_globs = globs(after);
        before_globs
            .iter()
            .any(|prev| !after_globs.iter().any(|next| glob_covers_glob(next, prev)))
    }

    fn bounds_loosened(before: Option<&Value>, after: Option<&Value>) -> bool {
        let Some(before_val) = before else {
            // Adding bounds where none existed is non-breaking.
            return false;
        };
        let Ok(before_bounds) = serde_json::from_value::<Vec<Bound>>(before_val.clone()) else {
            return true;
        };
        if before_bounds.is_empty() {
            return false;
        }
        let after_bounds: Vec<Bound> = match after {
            Some(after_val) => match serde_json::from_value::<Vec<Bound>>(after_val.clone()) {
                Ok(bounds) => bounds,
                Err(_) => return true,
            },
            None => Vec::new(),
        };
        before_bounds.iter().any(|prev| {
            !after_bounds
                .iter()
                .any(|next| next.is_at_least_as_tight_as(prev))
        })
    }

    /// Conservative: splitting one regime into several that cover it together counts as narrowing.
    fn regimes_narrowed(before: Option<&Value>, after: Option<&Value>) -> bool {
        let Some(after) = after else {
            return false;
        };
        let Some(before) = before else {
            return true;
        };
        let (Ok(before), Ok(after)) = (
            serde_json::from_value::<Vec<Regime>>(before.clone()),
            serde_json::from_value::<Vec<Regime>>(after.clone()),
        ) else {
            return true;
        };
        before
            .iter()
            .any(|prev| !after.iter().any(|next| next.covers(prev)))
    }

    fn array_items_removed(before: Option<&Value>, after: Option<&Value>) -> bool {
        let Some(Value::Array(before_items)) = before else {
            return false;
        };
        let after_items = match after {
            Some(Value::Array(items)) => items.as_slice(),
            _ => &[],
        };
        before_items.iter().any(|item| !after_items.contains(item))
    }

    fn normalize_renamed_refs(&self, value: &Value) -> Value {
        if self.rename_old_to_new.is_empty() {
            return value.clone();
        }
        match value {
            Value::Object(map) => {
                if let (Some(kind_str), Some(id)) = (
                    map.get("kind").and_then(Value::as_str),
                    map.get("id").and_then(Value::as_str),
                ) && map.keys().all(|k| matches!(k.as_str(), "kind" | "id"))
                    && let Ok(kind) = kind_str.parse::<EntityKind>()
                    && let Ok(key) = EntityKey::try_new(kind, id)
                    && let Some(new_key) = self.rename_old_to_new.get(&key)
                {
                    let mut cloned = map.clone();
                    cloned.insert(
                        "id".to_string(),
                        Value::String(new_key.id.as_str().to_string()),
                    );
                    return Value::Object(cloned);
                }
                let mut out = Map::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k.clone(), self.normalize_renamed_refs(v));
                }
                Value::Object(out)
            }
            Value::Array(items) => Value::Array(
                items
                    .iter()
                    .map(|v| self.normalize_renamed_refs(v))
                    .collect(),
            ),
            _ => value.clone(),
        }
    }
}

/// Conservative syntactic check for whether ownership glob `broader` covers every path matched by
/// `narrower`. Returns `true` only when `broader` is unambiguously equal to or broader than
/// `narrower` so glob widenings (e.g. `src/index.ts` → `src/**`) do not false-positive as breaking.
fn glob_covers_glob(broader: &str, narrower: &str) -> bool {
    let b = broader.trim_start_matches("./");
    let n = narrower.trim_start_matches("./");
    if b == n || b == "**" {
        return true;
    }
    if b == "*" {
        return !n.contains('/') && !n.contains("**");
    }
    if let Some(prefix) = b.strip_suffix("/**") {
        return n == prefix || n.starts_with(&format!("{prefix}/"));
    }
    if let Some(prefix) = b.strip_suffix("/*") {
        return n
            .strip_prefix(&format!("{prefix}/"))
            .is_some_and(|leaf| !leaf.contains('/') && !leaf.contains("**"));
    }
    let (b_dir, b_file) = b.rsplit_once('/').unwrap_or(("", b));
    let (n_dir, n_file) = n.rsplit_once('/').unwrap_or(("", n));
    if let Some(ext) = b_file.strip_prefix("*.")
        && !ext.contains(['*', '?', '[', '{', '/'])
    {
        return b_dir == n_dir
            && n_file.ends_with(&format!(".{ext}"))
            && !n_file.contains(['*', '?', '[', '{']);
    }
    false
}

#[cfg(test)]
mod change_rule_tests {
    use serde_json::json;

    use super::*;
    use crate::tests::make_entity as entity;
    use rstest::rstest;

    #[test]
    fn change_rule_table_is_unique_complete_and_rendered_within_width() {
        let mut statements = BTreeSet::new();
        let mut claimed = BTreeSet::new();
        for row in CHANGE_RULES {
            assert!(!row.statement.trim().is_empty(), "{row:?}");
            assert!(!row.statement.contains('|'), "{row:?}");
            assert!(
                statements.insert(row.statement),
                "duplicate statement: {row:?}"
            );
            if let ChangeMatch::Field { kinds, fields, .. } = row.matches {
                for kind in kinds {
                    for field in fields {
                        assert!(
                            claimed.insert((*kind, *field)),
                            "{kind:?}.{field} in two rows"
                        );
                    }
                }
            }
        }

        let help = render_change_rules_help();
        for line in help.lines() {
            assert!(
                line.chars().count() <= CHANGE_RULES_HELP_WIDTH,
                "line wider than {CHANGE_RULES_HELP_WIDTH}: {line}"
            );
            assert!(!line.contains('|'), "table syntax in help: {line}");
        }
        let flat = help.split_whitespace().collect::<Vec<_>>().join(" ");
        for tier in DiffTier::ALL {
            assert!(
                flat.contains(&format!("{} (", tier.label())),
                "{tier:?}:\n{help}"
            );
        }
        for row in CHANGE_RULES {
            assert!(flat.contains(row.statement), "{row:?}:\n{help}");
            assert!(flat.contains(&row.matches.describe()), "{row:?}:\n{help}");
        }
    }

    /// Field edits are classified only through the `CHANGE_RULES` table, and the resulting diff
    /// splits review-required rewording from gating structural damage.
    #[rstest]
    #[case::narrowed_visibility(
        EntityKind::Component, "visibility", json!("public"), json!("internal"), DiffTier::Breaking
    )]
    #[case::statement_edit(
        EntityKind::Invariant, "statement", json!("Old wording."), json!("New wording."),
        DiffTier::ReviewRequired
    )]
    fn field_edits_are_classified_through_the_table(
        #[case] kind: EntityKind,
        #[case] field: &str,
        #[case] before_value: serde_json::Value,
        #[case] after_value: serde_json::Value,
        #[case] tier: DiffTier,
    ) {
        let graph = |value: &serde_json::Value| {
            Graph::build(
                vec![entity(kind, "target", json!({ field: value }))],
                Vec::new(),
            )
        };
        let (before, after) = (graph(&before_value), graph(&after_value));
        let key = EntityKey::new(kind, "target");

        let row = ChangeRule::for_field(kind, field, Some(&before_value), Some(&after_value))
            .expect("table row");
        assert_eq!(row.tier, tier);
        assert_eq!(tier.fails_gate(), tier == DiffTier::Breaking);

        let diff = before.diff(&after, &[]);
        if tier.fails_gate() {
            assert_eq!(
                diff.breaking_changes,
                vec![BreakingChange::FieldChanged {
                    key,
                    field: field.to_owned(),
                }]
            );
            assert!(diff.contract_text_changes.is_empty());
        } else {
            assert!(diff.breaking_changes.is_empty(), "{diff:?}");
            assert_eq!(
                diff.contract_text_changes,
                vec![ContractTextChange {
                    key,
                    title: "Fixture".to_owned(),
                    before: before_value.as_str().unwrap().to_owned(),
                    after: after_value.as_str().unwrap().to_owned(),
                }]
            );
        }
    }

    #[test]
    fn warning_check_drift_is_a_drift_blocker_through_the_table() {
        let graph = Graph::build(Vec::new(), Vec::new());
        let finding = Diagnostic::with_severity(
            Severity::Warning,
            Rule::DriftVerifierModified,
            "verifier changed",
        );

        let row = ChangeRule::for_drift(&finding).expect("verifier drift row");
        assert_eq!(row.tier, DiffTier::DriftBlocker);
        assert_eq!(
            row.matches,
            ChangeMatch::DriftRule(Rule::DriftVerifierModified)
        );

        let diff = graph.diff(&graph, std::slice::from_ref(&finding));
        assert_eq!(
            diff.breaking_changes,
            vec![BreakingChange::Drift {
                verifier_kind: None,
                entity: None,
                loc: None,
                severity: Severity::Warning,
                rule: Rule::DriftVerifierModified,
                message: "verifier changed".to_owned(),
            }]
        );
    }
    #[test]
    fn narrowed_code_glob_is_breaking_while_widened_code_glob_is_not() {
        let row = ChangeRule::for_field(
            EntityKind::Component,
            "impl.code",
            Some(&json!([{"kind": "glob", "pattern": "packages/engine/src/**"}])),
            Some(&json!([{"kind": "glob", "pattern": "packages/engine/src/index.ts"}])),
        )
        .expect("narrowing impl.code glob must match breaking rule");
        assert_eq!(row.tier, DiffTier::Breaking);

        let widened = ChangeRule::for_field(
            EntityKind::Component,
            "impl.code",
            Some(&json!([{"kind": "glob", "pattern": "packages/engine/src/index.ts"}])),
            Some(&json!([{"kind": "glob", "pattern": "packages/engine/src/**"}])),
        );
        assert!(
            widened.is_none(),
            "widening impl.code glob should not be breaking"
        );

        let dropped = ChangeRule::for_field(
            EntityKind::Component,
            "impl.code",
            Some(&json!([
                {"kind": "glob", "pattern": "packages/a/**"},
                {"kind": "glob", "pattern": "packages/b/**"}
            ])),
            Some(&json!([{"kind": "glob", "pattern": "packages/a/**"}])),
        )
        .expect("dropping an impl.code glob must match breaking rule");
        assert_eq!(dropped.tier, DiffTier::Breaking);
    }
}
