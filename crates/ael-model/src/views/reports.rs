//! Engine and Workbench check/show report DTOs shared across native and WASI targets.

use serde::{Deserialize, Serialize};

use super::{CheckPhases, CoverageSummary, ShowEntityDetail};
use crate::change::ChangeReport;
use crate::diagnostics::{AgentDiagnostic, Severity};
use crate::entity::{Entity, EntityKind};
use crate::rule::Rule;
use crate::workspace::Change;

/// Workspace evaluation with phase state independent of incremental filtering.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EvaluatedCheck {
    pub phases: CheckPhases,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incremental_base: Option<String>,
    pub entities: usize,
    pub active_changes: Vec<Change>,
    #[serde(flatten)]
    pub change_report: ChangeReport,
    pub diagnostics: Vec<AgentDiagnostic>,
    pub coverage: CoverageSummary,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub coverage_label: String,
    #[serde(default)]
    pub resolved_verifiers: usize,
    #[serde(default)]
    pub total_verifiers: usize,
}

/// Mutually exclusive outcome of `Engine::check`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CheckOutcome {
    /// Read-only `.ael/` check failed before/instead of full workspace evaluation.
    ReadonlySpecBlocked { diagnostics: Vec<AgentDiagnostic> },
    /// The workspace was evaluated, possibly with blocked source checks.
    // Embed the payload so a flattened report closes over both the payload and envelope fields.
    #[cfg_attr(feature = "schema", schemars(with = "EvaluatedCheck"))]
    Evaluated(Box<EvaluatedCheck>),
}

/// Compact review attached to a [`CheckReport`] when `--review` is requested.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CheckReview {
    pub changed_files: usize,
    pub changed_paths: Vec<String>,
    pub affected_operations: Vec<ReviewedOperation>,
    pub relevant_gaps: Vec<ReviewedGap>,
    pub verifier_fanout: Vec<VerifierFanout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact_note: Option<String>,
}

/// One operation directly affected by the changed worktree files.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReviewedOperation {
    pub entity: String,
    pub title: String,
}

/// One declared `impl.Gap` relevant to the touched operations or obligations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReviewedGap {
    pub entity: String,
    pub reason: String,
}

/// Protected verifier fan-out for one modified verifier file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VerifierFanout {
    pub file: String,
    pub whole_file: bool,
    pub claim_count: usize,
    pub claims: Vec<String>,
}

/// Complete verification report returned by `Engine::check`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CheckReport {
    pub strict: bool,
    #[serde(flatten)]
    pub outcome: CheckOutcome,
    /// Counts of the diagnostics the base already had, omitted by `--incremental`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<KnownFindings>,
    /// Compact post-edit review, present only when `--review` was requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<CheckReview>,
}

/// Diagnostics left out of a [`CheckReport`] because the base already had them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct KnownFindings {
    pub errors: usize,
    pub warnings: usize,
    /// Errors in `.ael/` itself. While `.ael/` has errors, the code checks do not run.
    pub spec_errors: usize,
}

impl CheckReport {
    /// True if this report reflects a read-only `.ael/` specification violation
    /// (`CheckOutcome::ReadonlySpecBlocked` or any `spec/readonly` diagnostic).
    #[must_use]
    pub fn is_readonly_spec_violation(&self) -> bool {
        matches!(self.outcome, CheckOutcome::ReadonlySpecBlocked { .. })
            || self
                .diagnostics()
                .iter()
                .any(|d| d.rule == Rule::SpecReadonly)
    }

    /// Borrow full evaluation details when the check evaluated the workspace.
    #[must_use]
    pub fn evaluated(&self) -> Option<&EvaluatedCheck> {
        match &self.outcome {
            CheckOutcome::Evaluated(eval) => Some(eval),
            CheckOutcome::ReadonlySpecBlocked { .. } => None,
        }
    }

    /// Borrow emitted diagnostics across any outcome variant.
    #[must_use]
    pub fn diagnostics(&self) -> &[AgentDiagnostic] {
        match &self.outcome {
            CheckOutcome::ReadonlySpecBlocked { diagnostics } => diagnostics,
            CheckOutcome::Evaluated(eval) => &eval.diagnostics,
        }
    }

    /// Consume the report and return its emitted diagnostics.
    #[must_use]
    pub fn into_diagnostics(self) -> Vec<AgentDiagnostic> {
        match self.outcome {
            CheckOutcome::ReadonlySpecBlocked { diagnostics } => diagnostics,
            CheckOutcome::Evaluated(eval) => eval.diagnostics,
        }
    }

    /// Earlier errors prevented verification, even if the baseline also had those errors.
    #[must_use]
    pub fn verification_blocked(&self) -> bool {
        self.evaluated().is_some_and(|eval| eval.phases.blocked())
    }

    /// Whether all required phases completed and the findings pass under the current strictness.
    #[must_use]
    pub fn passed(&self) -> bool {
        match &self.outcome {
            CheckOutcome::ReadonlySpecBlocked { .. } => false,
            CheckOutcome::Evaluated(eval) => {
                let has_errors = eval
                    .diagnostics
                    .iter()
                    .any(|d| d.severity == Severity::Error);
                !eval.phases.blocked()
                    && !has_errors
                    && (!self.strict || eval.diagnostics.is_empty())
            }
        }
    }

    /// Count of `Severity::Error` diagnostics.
    #[must_use]
    pub fn error_count(&self) -> usize {
        self.count_severity(Severity::Error)
    }

    /// Count of `Severity::Warning` diagnostics.
    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.count_severity(Severity::Warning)
    }

    fn count_severity(&self, severity: Severity) -> usize {
        self.diagnostics()
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    }
}

/// Structured output returned by `Engine::show`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "view", rename_all = "snake_case")]
pub enum ShowReport {
    ByKind {
        kind: EntityKind,
        entities: Vec<Entity>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        compile_errors: Vec<String>,
    },
    Query {
        query: String,
        matches: Vec<ShowEntityDetail>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        compile_errors: Vec<String>,
    },
}

impl ShowReport {
    /// Any `.ael/` compilation errors present when this view was generated.
    #[must_use]
    pub fn compile_errors(&self) -> &[String] {
        match self {
            Self::ByKind { compile_errors, .. } | Self::Query { compile_errors, .. } => {
                compile_errors
            }
        }
    }
}
