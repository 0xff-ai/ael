//! Pure graph-to-graph rename-aware semantic diff and breaking-change classification.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::context::{SystemContext, Term, WorkspaceContext, normalize_context_key};
use crate::diagnostics::{Diagnostic, Severity};
use crate::entity::{
    ComponentForbid, ComponentRef, ComponentUse, Confidentiality, DataIntegrity, Entity,
    EntityBody, EntityKey, EntityKind, Privilege, Regime,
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

/// Context-level semantic change between two [`WorkspaceContext`]s (`ael.System` and `ael.Term`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ContextChange {
    SystemAdded {
        title: String,
        statement: String,
    },
    SystemRemoved {
        title: String,
        statement: String,
    },
    SystemAmended {
        title: String,
        fields: Vec<FieldChange>,
    },
    TermAdded {
        title: String,
        statement: String,
    },
    TermRemoved {
        title: String,
        statement: String,
    },
    TermAmended {
        title: String,
        fields: Vec<FieldChange>,
    },
}

fn push_string_change(fields: &mut Vec<FieldChange>, field: &str, before: &str, after: &str) {
    if before != after {
        fields.push(FieldChange {
            field: field.to_owned(),
            before: Some(Value::String(before.to_owned())),
            after: Some(Value::String(after.to_owned())),
        });
    }
}

fn push_opt_string_change(
    fields: &mut Vec<FieldChange>,
    field: &str,
    before: Option<&str>,
    after: Option<&str>,
) {
    if before != after {
        fields.push(FieldChange {
            field: field.to_owned(),
            before: before.map(|v| Value::String(v.to_owned())),
            after: after.map(|v| Value::String(v.to_owned())),
        });
    }
}

fn diff_system_fields(before: &SystemContext, after: &SystemContext) -> Vec<FieldChange> {
    let SystemContext {
        title: before_title,
        statement: before_statement,
        description: before_description,
        rationale: before_rationale,
        loc: _,
    } = before;
    let SystemContext {
        title: after_title,
        statement: after_statement,
        description: after_description,
        rationale: after_rationale,
        loc: _,
    } = after;
    let mut fields = Vec::new();
    push_string_change(&mut fields, "title", before_title, after_title);
    push_string_change(&mut fields, "statement", before_statement, after_statement);
    push_opt_string_change(
        &mut fields,
        "description",
        before_description.as_deref(),
        after_description.as_deref(),
    );
    push_opt_string_change(
        &mut fields,
        "rationale",
        before_rationale.as_deref(),
        after_rationale.as_deref(),
    );
    fields
}

fn diff_term_fields(before: &Term, after: &Term) -> Vec<FieldChange> {
    let Term {
        title: before_title,
        statement: before_statement,
        avoid: before_avoid,
        loc: _,
    } = before;
    let Term {
        title: after_title,
        statement: after_statement,
        avoid: after_avoid,
        loc: _,
    } = after;
    let mut fields = Vec::new();
    push_string_change(&mut fields, "title", before_title, after_title);
    push_string_change(&mut fields, "statement", before_statement, after_statement);
    if before_avoid != after_avoid {
        let to_val = |items: &[String]| {
            (!items.is_empty())
                .then(|| Value::Array(items.iter().cloned().map(Value::String).collect()))
        };
        fields.push(FieldChange {
            field: "avoid".to_owned(),
            before: to_val(before_avoid),
            after: to_val(after_avoid),
        });
    }
    fields
}

impl WorkspaceContext {
    /// Compute semantic changes in `ael.System` and `ael.Term` between `self` and `after`,
    /// ignoring source locations and matching terms by canonical normalized title.
    #[must_use]
    pub fn diff(&self, after: &Self) -> Vec<ContextChange> {
        let Self {
            system: before_system,
            terms: before_terms,
        } = self;
        let Self {
            system: after_system,
            terms: after_terms,
        } = after;

        let mut changes = Vec::new();
        match (before_system, after_system) {
            (None, None) => {}
            (None, Some(sys)) => changes.push(ContextChange::SystemAdded {
                title: sys.title.clone(),
                statement: sys.statement.clone(),
            }),
            (Some(sys), None) => changes.push(ContextChange::SystemRemoved {
                title: sys.title.clone(),
                statement: sys.statement.clone(),
            }),
            (Some(before), Some(after)) => {
                let fields = diff_system_fields(before, after);
                if !fields.is_empty() {
                    changes.push(ContextChange::SystemAmended {
                        title: after.title.clone(),
                        fields,
                    });
                }
            }
        }

        let before_by_key: BTreeMap<String, &Term> = before_terms
            .iter()
            .map(|t| (normalize_context_key(&t.title), t))
            .collect();
        let after_by_key: BTreeMap<String, &Term> = after_terms
            .iter()
            .map(|t| (normalize_context_key(&t.title), t))
            .collect();
        let mut all_keys: BTreeSet<&str> = BTreeSet::new();
        all_keys.extend(before_by_key.keys().map(String::as_str));
        all_keys.extend(after_by_key.keys().map(String::as_str));

        for key in all_keys {
            match (before_by_key.get(key), after_by_key.get(key)) {
                (None, Some(term)) => changes.push(ContextChange::TermAdded {
                    title: term.title.clone(),
                    statement: term.statement.clone(),
                }),
                (Some(term), None) => changes.push(ContextChange::TermRemoved {
                    title: term.title.clone(),
                    statement: term.statement.clone(),
                }),
                (Some(before), Some(after)) => {
                    let fields = diff_term_fields(before, after);
                    if !fields.is_empty() {
                        changes.push(ContextChange::TermAmended {
                            title: after.title.clone(),
                            fields,
                        });
                    }
                }
                (None, None) => {}
            }
        }

        changes
    }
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
        /// Component that owns the operation or state.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(required))]
        owner: Option<ComponentRef>,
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
        /// Component that owns the operation or state.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "schema", schemars(required))]
        owner: Option<ComponentRef>,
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

/// Wording edit in a prose field that states a contract (`review required`, non-blocking).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ContractTextChange {
    pub key: EntityKey,
    pub title: String,
    /// Dotted field path, such as `statement` or `guarantees.durability`.
    pub field: String,
    /// Empty when the field was absent.
    pub before: String,
    /// Empty when the field was removed.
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
    /// A regime covered before is not inside any single regime listed after (absent: always holds).
    RegimesNarrowed,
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
            Self::RegimesNarrowed => "a regime is narrowed or dropped",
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
            Self::RegimesNarrowed => GraphDiffer::regimes_narrowed(before, after),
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

const CONTRACTS: &[EntityKind] = &[EntityKind::Invariant, EntityKind::Requirement];
const COMPONENTS_AND_EXTERNS: &[EntityKind] = &[EntityKind::Component, EntityKind::Extern];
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
            fields: &["mechanism", "compatibility"],
            when: FieldCondition::AnyChange,
        },
        statement: "Changing an interface's mechanism or compatibility promise breaks its callers.",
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
            fields: &["owner", "exposed_on", "errors", "pre", "post"],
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
            kinds: &[EntityKind::Invariant],
            fields: &["scope"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping an entity from the `scope` of an invariant narrows what it covers.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Invariant],
            fields: &["holds_in"],
            when: FieldCondition::RegimesNarrowed,
        },
        statement: "Narrowing `holds_in`, or adding it to an invariant that always held, weakens the guarantee; widening or removing it does not.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: COMPONENTS_AND_EXTERNS,
            fields: &["security.privilege"],
            when: FieldCondition::LevelChanged(SecurityAxis::Privilege),
        },
        statement: "Changing a component or extern's privilege level, in either direction, is breaking.",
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
            fields: &["forbids"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping an item from a component's `forbids` list weakens its boundary.",
    },
    ChangeRule {
        tier: DiffTier::Breaking,
        matches: ChangeMatch::Field {
            kinds: COMPONENTS_AND_EXTERNS,
            fields: &["implements"],
            when: FieldCondition::ItemsRemoved,
        },
        statement: "Dropping an item from a component or extern's `implements` list withdraws an interface it provided.",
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
            fields: &["owner", "access"],
            when: FieldCondition::AnyChange,
        },
        statement: "Changing a state's owning component or access breaks code that reads or writes it.",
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
        matches: ChangeMatch::DriftRule(Rule::DriftVerifierModified),
        statement: "A verifier changed without a repin in `.ael/ael.pins` blocks the gate at any severity.",
    },
    ChangeRule {
        tier: DiffTier::ReviewRequired,
        matches: ChangeMatch::Field {
            kinds: CONTRACTS,
            fields: &["statement"],
            when: FieldCondition::AnyChange,
        },
        statement: "Rewording the `statement` of an invariant or requirement is listed for review and does not fail the gate.",
    },
    ChangeRule {
        tier: DiffTier::ReviewRequired,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::Extern, EntityKind::Interface],
            fields: &["statement"],
            when: FieldCondition::AnyChange,
        },
        statement: "Rewording the `statement` of an extern or interface is listed for review and does not fail the gate.",
    },
    ChangeRule {
        tier: DiffTier::ReviewRequired,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::State],
            fields: &[
                "guarantees.durability",
                "guarantees.isolation",
                "guarantees.freshness",
            ],
            when: FieldCondition::AnyChange,
        },
        statement: "Rewording a state's `guarantees` is listed for review and does not fail the gate. Read whether the new text promises less.",
    },
    ChangeRule {
        tier: DiffTier::ReviewRequired,
        matches: ChangeMatch::Field {
            kinds: &[EntityKind::State],
            fields: &["phases[*].statement"],
            when: FieldCondition::AnyChange,
        },
        statement: "Rewording the `statement` of a phase that both versions declare is listed for review and does not fail the gate.",
    },
];

/// Widest line [`render_change_rules_help`] emits.
const CHANGE_RULES_HELP_WIDTH: usize = 100;

impl ChangeMatch {
    /// Plain-text description of what this match covers, e.g.
    /// `invariant: holds_in (a regime is narrowed or dropped)`.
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
                        owner: e.owner().cloned(),
                    });
                }
                (Some(e), None) => {
                    touched_before.insert(key.clone());
                    changes.push(EntityChange::Removed {
                        key: key.clone(),
                        title: e.title.clone(),
                        subtype: e.subtype.clone(),
                        headline: e.headline().map(ToOwned::to_owned),
                        owner: e.owner().cloned(),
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

        let (breaking_changes, contract_text_changes) =
            self.classify_changes(&changes, drift_findings);

        GraphDiff {
            changes,
            impacted_invariants: impacted_invariants.into_iter().collect(),
            impacted_decisions: impacted_decisions.into_iter().collect(),
            breaking_changes,
            contract_text_changes,
        }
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
        Self::flatten_guarantees(a, &mut raw_a);
        Self::flatten_guarantees(b, &mut raw_b);
        Self::flatten_phases(a, &mut raw_a);
        Self::flatten_phases(b, &mut raw_b);

        let mut dep_changes = Vec::new();
        if let (EntityBody::State(state_a), EntityBody::State(state_b)) = (&a.body, &b.body) {
            for pa in &state_a.phases {
                let Some(pb) = state_b.phases.iter().find(|pb| pb.name == pa.name) else {
                    continue;
                };
                self.diff_optional_field(
                    &format!("phases[{}].statement", pa.name),
                    pa.statement.clone().map(Value::String),
                    pb.statement.clone().map(Value::String),
                    &mut dep_changes,
                );
            }
        }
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
                        fa.per
                            .as_ref()
                            .and_then(|rule| serde_json::to_value(rule).ok()),
                        fb.per
                            .as_ref()
                            .and_then(|rule| serde_json::to_value(rule).ok()),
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

    /// Replaces a state's `guarantees` object with one `guarantees.<field>` entry per answer, so each
    /// answer is compared and classified on its own.
    fn flatten_guarantees(entity: &Entity, out: &mut Map<String, Value>) {
        if let EntityBody::State(state) = &entity.body {
            out.remove("guarantees");
            for (field, answer) in state.guarantees.answers() {
                out.insert(format!("guarantees.{field}"), answer.into());
            }
        }
    }

    /// Replaces a state's `phases` with their names. A statement is compared on its own, and only
    /// for a phase that both versions declare, so that it never hides as an added or removed phase.
    fn flatten_phases(entity: &Entity, out: &mut Map<String, Value>) {
        if let EntityBody::State(state) = &entity.body
            && !state.phases.is_empty()
        {
            let names = state.phases.iter().map(|phase| phase.name.as_str());
            out.insert("phases".to_owned(), names.collect());
        }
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
                    field: fc.field.clone(),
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
                        if !field.contains('.') && *field != "statement" {
                            assert!(
                                kind.known_fields().contains(field),
                                "{kind:?} has no field `{field}`"
                            );
                        }
                    }
                }
            } else if let ChangeMatch::EntryRemoved { kinds, list } = row.matches {
                for kind in kinds {
                    assert!(
                        kind.known_fields().contains(&list),
                        "{kind:?} has no list field `{list}`"
                    );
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
    #[case::scope_narrowed(
        EntityKind::Invariant, "scope", json!([{"kind": "component", "id": "core"}]), json!([]),
        DiffTier::Breaking
    )]
    #[case::statement_edit(
        EntityKind::Invariant, "statement", json!("Old wording."), json!("New wording."),
        DiffTier::ReviewRequired
    )]
    #[case::extern_statement_edit(
        EntityKind::Extern, "statement", json!("Runs in single region."), json!("Runs across regions."),
        DiffTier::ReviewRequired
    )]
    #[case::interface_statement_edit(
        EntityKind::Interface, "statement", json!("Accepts JSON payloads."), json!("Accepts binary payloads."),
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
            let mut raw = json!({ field: value });
            if kind == EntityKind::Interface {
                raw["mechanism"] = json!("api");
            }
            Graph::build(vec![entity(kind, "target", raw)], Vec::new())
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
                    field: field.to_owned(),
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

    #[test]
    fn every_schema_field_is_classified_or_explicitly_unclassified() {
        use EntityKind as K;

        // Informational or non-gating schema fields that intentionally match no `CHANGE_RULES` row.
        // Adding a new entity kind or schema field forces either a `CHANGE_RULES` entry or an
        // explicit decision here.
        const UNCLASSIFIED_SCHEMA_FIELDS: &[(EntityKind, &str)] = &[
            (K::Invariant, "assumes"),
            (K::Component, "statement"),
            (K::Component, "parent"),
            (K::Component, "uses"),
            (K::Component, "satisfies"),
            (K::State, "statement"),
            (K::State, "derived_from"),
            (K::State, "transitions"),
            (K::Operation, "statement"),
            (K::Operation, "calls"),
            (K::Operation, "reads"),
            (K::Operation, "writes"),
            (K::Flow, "statement"),
            (K::Flow, "triggered_by"),
            (K::Flow, "recovers"),
            (K::Flow, "steps"),
            (K::Flow, "satisfies"),
            (K::Flow, "preserves"),
            (K::Decision, "statement"),
            (K::Decision, "rejected_alternatives"),
            (K::Decision, "motivated_by"),
            (K::Decision, "affects"),
            (K::Decision, "assumes"),
            (K::Tradeoff, "statement"),
            (K::Tradeoff, "through"),
            (K::Tradeoff, "sides"),
            (K::Tradeoff, "assumes"),
            (K::Assumption, "statement"),
            (K::Assumption, "if_broken"),
        ];

        // Shared non-contract prose fields on every `Documented` entity.
        const ALWAYS_UNCLASSIFIED_PROSE: &[&str] = &["title", "description", "rationale"];

        let is_classified = |kind: EntityKind, field: &str| {
            CHANGE_RULES.iter().any(|row| match row.matches {
                ChangeMatch::Field { kinds, fields, .. } => {
                    kinds.contains(&kind)
                        && fields.iter().any(|pattern| {
                            *pattern == field
                                || pattern.starts_with(&format!("{field}."))
                                || pattern.starts_with(&format!("{field}["))
                        })
                }
                ChangeMatch::EntryRemoved { kinds, list } => kinds.contains(&kind) && list == field,
                _ => false,
            })
        };

        let mut all_fields: BTreeSet<(EntityKind, &str)> = BTreeSet::new();
        for kind in EntityKind::ALL {
            all_fields.insert((kind, "statement"));
            for &field in kind.known_fields() {
                all_fields.insert((kind, field));
            }
        }

        let mut unclassified_set: BTreeSet<(EntityKind, &str)> = BTreeSet::new();
        for &(kind, field) in UNCLASSIFIED_SCHEMA_FIELDS {
            assert!(
                unclassified_set.insert((kind, field)),
                "duplicate UNCLASSIFIED_SCHEMA_FIELDS entry: ({kind:?}, {field})"
            );
            assert!(
                all_fields.contains(&(kind, field)),
                "stale UNCLASSIFIED_SCHEMA_FIELDS entry: ({kind:?}, {field}) does not exist"
            );
            assert!(
                !is_classified(kind, field),
                "({kind:?}, {field}) is already covered by CHANGE_RULES; remove from UNCLASSIFIED_SCHEMA_FIELDS"
            );
        }

        for (kind, field) in all_fields {
            assert!(
                is_classified(kind, field) || unclassified_set.contains(&(kind, field)),
                "schema field ({kind:?}, `{field}`) has neither a CHANGE_RULES row nor an explicit UNCLASSIFIED_SCHEMA_FIELDS entry"
            );
        }

        for kind in EntityKind::ALL {
            for &prose in ALWAYS_UNCLASSIFIED_PROSE {
                assert!(
                    !is_classified(kind, prose),
                    "unexpected CHANGE_RULES entry for prose field ({kind:?}, `{prose}`)"
                );
            }
        }
    }

    #[test]
    fn workspace_context_diff_tracks_system_and_term_changes_ignoring_locations() {
        let loc_a = Some(crate::SourceLoc {
            file: std::path::PathBuf::from(".ael/context.k"),
            line: 3,
        });
        let loc_b = Some(crate::SourceLoc {
            file: std::path::PathBuf::from(".ael/other.k"),
            line: 20,
        });
        let before = WorkspaceContext {
            system: Some(SystemContext {
                title: "Ledger".into(),
                statement: "Double-entry ledger.".into(),
                description: Some("Append-only journal.".into()),
                rationale: None,
                loc: loc_a.clone(),
            }),
            terms: vec![
                Term {
                    title: "Posting".into(),
                    statement: "Balanced debit/credit entry.".into(),
                    avoid: vec!["Transaction".into()],
                    loc: loc_a.clone(),
                },
                Term {
                    title: "Retired".into(),
                    statement: "Old term.".into(),
                    avoid: Vec::new(),
                    loc: loc_a,
                },
            ],
        };

        // Location-only changes produce an empty diff.
        let moved = WorkspaceContext {
            system: before.system.clone().map(|mut s| {
                s.loc = loc_b.clone();
                s
            }),
            terms: before
                .terms
                .iter()
                .cloned()
                .map(|mut t| {
                    t.loc = loc_b.clone();
                    t
                })
                .collect(),
        };
        assert!(before.diff(&moved).is_empty());

        let after = WorkspaceContext {
            system: Some(SystemContext {
                title: "Ledger".into(),
                statement: "Multi-currency double-entry ledger.".into(),
                description: Some("Append-only journal.".into()),
                rationale: Some("Auditability.".into()),
                loc: loc_b.clone(),
            }),
            terms: vec![
                Term {
                    title: "posting".into(),
                    statement: "Balanced debit/credit entry.".into(),
                    avoid: vec!["Transaction".into(), "Transfer".into()],
                    loc: loc_b.clone(),
                },
                Term {
                    title: "Settlement".into(),
                    statement: "Final clearing step.".into(),
                    avoid: Vec::new(),
                    loc: loc_b,
                },
            ],
        };

        let changes = before.diff(&after);
        assert_eq!(
            changes,
            vec![
                ContextChange::SystemAmended {
                    title: "Ledger".into(),
                    fields: vec![
                        FieldChange {
                            field: "statement".into(),
                            before: Some(json!("Double-entry ledger.")),
                            after: Some(json!("Multi-currency double-entry ledger.")),
                        },
                        FieldChange {
                            field: "rationale".into(),
                            before: None,
                            after: Some(json!("Auditability.")),
                        },
                    ],
                },
                ContextChange::TermAmended {
                    title: "posting".into(),
                    fields: vec![
                        FieldChange {
                            field: "title".into(),
                            before: Some(json!("Posting")),
                            after: Some(json!("posting")),
                        },
                        FieldChange {
                            field: "avoid".into(),
                            before: Some(json!(["Transaction"])),
                            after: Some(json!(["Transaction", "Transfer"])),
                        },
                    ],
                },
                ContextChange::TermRemoved {
                    title: "Retired".into(),
                    statement: "Old term.".into(),
                },
                ContextChange::TermAdded {
                    title: "Settlement".into(),
                    statement: "Final clearing step.".into(),
                },
            ]
        );

        let empty = WorkspaceContext::default();
        assert_eq!(
            empty.diff(&before)[0],
            ContextChange::SystemAdded {
                title: "Ledger".into(),
                statement: "Double-entry ledger.".into(),
            }
        );
        assert_eq!(
            before.diff(&empty)[0],
            ContextChange::SystemRemoved {
                title: "Ledger".into(),
                statement: "Double-entry ledger.".into(),
            }
        );
    }
}
