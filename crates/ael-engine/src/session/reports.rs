//! Typed session configuration, query enums, and report ADTs for [`crate::Engine`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use ael_model::{
    AgentDiagnostic, DiagnosticDetail, EntityKey, EntityKind, Rule, RuleCategory, Severity,
};
use serde::{Deserialize, Serialize};

use crate::git::GitRev;

pub use ael_model::views::{CheckOutcome, CheckReport, EvaluatedCheck, KnownFindings, ShowReport};

/// Configuration for constructing an [`crate::Engine`] session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub repo_root: PathBuf,
    /// Default base revision for checks and diffs. `None` means `HEAD`, and a repository
    /// without commits then has no base.
    pub base: Option<GitRev>,
    /// Whether compiled `.ael/` workspaces may be read from and written to the on-disk cache.
    pub compile_cache: bool,
}

impl EngineConfig {
    /// Create a new [`EngineConfig`] targeting `repo_root` with the default base (`HEAD`).
    #[must_use]
    pub fn new(repo_root: impl Into<PathBuf>) -> Self {
        Self {
            repo_root: repo_root.into(),
            base: None,
            compile_cache: true,
        }
    }

    /// Set the default base revision for checks and diffs.
    #[must_use]
    pub fn with_base(mut self, base: Option<GitRev>) -> Self {
        self.base = base;
        self
    }

    /// Compile `.ael/` workspaces without reading or writing the on-disk compile cache.
    #[must_use]
    pub const fn without_compile_cache(mut self) -> Self {
        self.compile_cache = false;
        self
    }
}

/// Cache invalidation result returned by [`crate::Engine::refresh_if_stale`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshStatus {
    pub spec_reloaded: bool,
    pub source_reloaded: bool,
}

impl RefreshStatus {
    /// True if any cache layer was reloaded.
    #[must_use]
    pub const fn any_reloaded(self) -> bool {
        self.spec_reloaded || self.source_reloaded
    }
}

/// Options controlling [`crate::Engine::check`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckOptions {
    /// When true, any warning (in addition to errors) fails [`CheckReport::passed`].
    pub strict: bool,
    /// Base revision to compare against. `None` uses the engine's default base, or `HEAD`.
    /// `.ael/` is read-only when the base contains `.ael/`.
    pub base: Option<GitRev>,
    /// Accept a `.ael/` change against the base: skip `spec/readonly` and nothing else.
    #[serde(default)]
    pub allow_spec_edit: bool,
    /// Report and evaluate only diagnostics absent from the base.
    #[serde(default)]
    pub incremental: bool,
    /// Emit a compact post-edit verification and change review.
    #[serde(default)]
    pub review: bool,
}

/// What makes two diagnostics the same finding. Line numbers and fix guidance can change while
/// the finding stays the same.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FindingId {
    pub rule: Rule,
    pub severity: Severity,
    pub entity: Option<EntityKey>,
    pub file: Option<PathBuf>,
    pub message: String,
}

impl FindingId {
    /// The identity of `diag`.
    #[must_use]
    pub fn of(diag: &AgentDiagnostic) -> Self {
        Self {
            rule: diag.rule,
            severity: diag.severity,
            entity: diag.entity.clone(),
            file: diag.loc.as_ref().map(|loc| loc.file.clone()),
            message: match diag.rule {
                Rule::ArchForbiddenDep => match &diag.detail {
                    Some(DiagnosticDetail::ForbiddenImport {
                        reexport: Some(hop),
                        ..
                    }) => diag.message.replacen(
                        &format!("`{}:{}`", hop.file, hop.line),
                        &format!("`{}`", hop.file),
                        1,
                    ),
                    _ => diag.message.clone(),
                },
                Rule::BindBrokenAnchor | Rule::BindMissingVerifier => {
                    binding_guidance(diag).0.to_owned()
                }
                // Later lines quote the live signature, which changes with every edit.
                Rule::DriftSignatureChanged => {
                    diag.message.lines().next().unwrap_or_default().to_owned()
                }
                _ => diag.message.clone(),
            },
        }
    }
}

/// Separate an anchor diagnostic from its optional repair suggestions.
#[must_use]
pub fn binding_guidance(diag: &AgentDiagnostic) -> (&str, Option<&str>) {
    if matches!(
        diag.rule,
        Rule::BindBrokenAnchor | Rule::BindMissingVerifier
    ) && let Some((message, guidance)) = diag.message.split_once("\n    ")
    {
        return (message, Some(guidance));
    }
    (&diag.message, None)
}

/// Leave out the diagnostics `baseline` also has, and count them in `report.known`.
pub fn retain_new_diagnostics(report: &mut CheckReport, baseline: &[AgentDiagnostic]) {
    let diagnostics = match &mut report.outcome {
        CheckOutcome::ReadonlySpecBlocked { diagnostics } => diagnostics,
        CheckOutcome::Evaluated(eval) => &mut eval.diagnostics,
    };
    let known = report.known.get_or_insert_default();
    let mut remaining = BTreeMap::new();
    for diag in baseline {
        *remaining.entry(FindingId::of(diag)).or_insert(0usize) += 1;
    }
    diagnostics.retain(|diag| match remaining.get_mut(&FindingId::of(diag)) {
        Some(count) if *count > 0 => {
            *count -= 1;
            match diag.severity {
                Severity::Error => known.errors += 1,
                Severity::Warning => known.warnings += 1,
            }
            if diag.severity == Severity::Error
                && diag.rule.category() == RuleCategory::Spec
                && diag.rule != Rule::SpecReadonly
            {
                known.spec_errors += 1;
            }
            false
        }
        _ => true,
    });
}

/// Mutually exclusive query modes for [`crate::Engine::show`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowQuery {
    ByKind(EntityKind),
    /// Every entity, with its bindings and edges.
    All,
}

pub use ael_model::views::ShowEntityDetail;

/// Bounded 1-based inclusive line slice of a workspace source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SourceSlice {
    pub file: String,
    pub start: usize,
    pub end: usize,
    pub total: usize,
    pub lines: Vec<String>,
}

/// Changes between the prior `.ael/ael.pins` and the newly written one: every added, removed,
/// or updated signature or verifier, each of which needs review.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinDelta {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

/// Structured report returned by [`crate::Engine::pin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinReport {
    pub path: String,
    pub entities: usize,
    pub signatures: usize,
    pub verifiers: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<PinDelta>,
}
