//! Diagnostic types, severities, source locations, and decision-backed agent diagnostics.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::entity::{Entity, EntityKey, VerifierAnchor};
use crate::rule::Rule;

/// Two-tier diagnostic severity classification (`error`, `warning`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "UPPERCASE")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Severity {
    Error,
    Warning,
}

/// Source file and 1-based line location of an entity declaration or diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SourceLoc {
    pub file: PathBuf,
    pub line: u64,
}

/// Summary of an active `Decision` governing an entity or its owning component hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GoverningDecision {
    pub key: EntityKey,
    pub title: String,
    pub statement: String,
    pub rationale: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rejected_alternatives: BTreeMap<String, String>,
}

impl GoverningDecision {
    /// Project an entity's decision details when it is a `Decision`.
    #[must_use]
    pub fn from_entity(entity: &Entity) -> Option<Self> {
        let decision = entity.as_decision()?;
        Some(Self {
            key: entity.key.clone(),
            title: entity.title.clone(),
            statement: entity.statement.clone(),
            rationale: entity.rationale.clone().unwrap_or_default(),
            rejected_alternatives: decision.rejected_alternatives.clone(),
        })
    }
}

/// Structured diagnostic metadata serialized alongside diagnostics that carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DiagnosticDetail {
    /// A modeled `arch/forbidden-dep` finding targeting a component.
    ForbiddenComponent { target: EntityKey },
    /// A live forbidden import with its target component, optional re-export hop, and precedent.
    ForbiddenImport {
        target: EntityKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reexport: Option<ReexportHop>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        precedent: Option<String>,
    },
    /// A `verify/rerun-required` finding with structured triggers and linked verifiers.
    InvariantTriggers {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        triggers: Vec<InvariantTrigger>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        verifiers: Vec<VerifierAnchor>,
    },
}

/// Provenance of a re-export hop that carried a forbidden import to its defining file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReexportHop {
    pub file: String,
    pub line: u64,
    pub origin: String,
}

/// Changed file and triggering concrete symbols for an invariant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InvariantTrigger {
    pub file: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<String>,
}

/// Validation, grounding, pin, or lint diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Diagnostic {
    pub severity: Severity,
    pub rule: Rule,
    pub message: String,
    pub entity: Option<EntityKey>,
    pub loc: Option<SourceLoc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<DiagnosticDetail>,
}

impl Diagnostic {
    pub(crate) fn compile_error_line(&self) -> String {
        match &self.loc {
            Some(loc) => format!(
                "{} ({}:{}): {}",
                self.rule,
                loc.file.display(),
                loc.line,
                self.message
            ),
            None => format!("{}: {}", self.rule, self.message),
        }
    }

    /// Create a diagnostic with `rule.default_severity()`.
    #[must_use]
    pub fn new(rule: Rule, message: impl Into<String>) -> Self {
        Self::with_severity(rule.default_severity(), rule, message)
    }

    /// Create a diagnostic with an explicit [`Severity`].
    #[must_use]
    pub fn with_severity(severity: Severity, rule: Rule, message: impl Into<String>) -> Self {
        Self {
            severity,
            rule,
            message: message.into(),
            entity: None,
            loc: None,
            detail: None,
        }
    }

    /// Attach the primary entity key associated with this diagnostic.
    #[must_use]
    pub fn with_entity(mut self, entity: EntityKey) -> Self {
        self.entity = Some(entity);
        self
    }

    /// Attach a source location to this diagnostic.
    #[must_use]
    pub fn with_loc(mut self, loc: Option<SourceLoc>) -> Self {
        self.loc = loc;
        self
    }

    /// Attach structured metadata to this diagnostic.
    #[must_use]
    pub fn with_detail(mut self, detail: DiagnosticDetail) -> Self {
        self.detail = Some(detail);
        self
    }

    /// Enrich this diagnostic with governing decisions and actionable agent guidance.
    #[must_use]
    pub fn enrich(&self, governing_decisions: Vec<GoverningDecision>) -> AgentDiagnostic {
        let (fix_in_code_str, escalate_hint_str) = self.rule.guidance();
        let fix_in_code = fix_in_code_str.to_string();
        let mut escalate_hint = escalate_hint_str.to_string();

        let rejected_alternatives: Vec<&str> = governing_decisions
            .iter()
            .flat_map(|dec| dec.rejected_alternatives.keys().map(String::as_str))
            .collect();
        if !rejected_alternatives.is_empty() {
            escalate_hint.push_str(&format!(
                " Do not re-propose already-rejected alternatives: {}.",
                rejected_alternatives.join(", ")
            ));
        }

        AgentDiagnostic {
            diagnostic: self.clone(),
            governing_decisions,
            fix_in_code,
            escalate_hint,
            doc: format!("ael doc {}", self.rule),
        }
    }

    /// Enrich a slice of diagnostics without graph-level governing decisions.
    #[must_use]
    pub fn enrich_standalone(diags: &[Self]) -> Vec<AgentDiagnostic> {
        diags.iter().map(|d| d.enrich(Vec::new())).collect()
    }
}

/// Decision-backed diagnostic with actionable fix and escalation guidance for agents.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, derive_more::Deref, derive_more::DerefMut,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AgentDiagnostic {
    #[serde(flatten)]
    #[deref]
    #[deref_mut]
    pub diagnostic: Diagnostic,
    /// Decisions behind this diagnostic, usually those that govern its entity or that entity's
    /// component. For `arch/forbidden-dep`, the decisions behind the `forbids` entry. For a
    /// changed or unpinned anchor, also the decisions behind the invariants the entity preserves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub governing_decisions: Vec<GoverningDecision>,
    pub fix_in_code: String,
    pub escalate_hint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doc: String,
}
