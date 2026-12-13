//! Typed session configuration, query enums, and report ADTs for [`crate::Engine`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use ael_model::{
    AgentDiagnostic, Change, ChangeReport, ComponentForbid, ComponentUse, EdgeRel, Entity,
    EntityKey, EntityKind, Graph, Rule, RuleCategory, Severity,
};
use askama::Template;
use itertools::Itertools as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    DensityMetrics, FileClaim, ProseDensityReason, RedundantPurposeReason, SymbolConfidence,
};
use crate::diff::UnusedWaiverView;
use crate::drift::CoverageSummary;
use crate::git::GitRev;
use crate::render::{
    format_bound_inline, format_component_forbid_context, format_component_use_context,
    render_tradeoff_item, write_compile_warning_banner,
};

/// Configuration for constructing an [`crate::Engine`] session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub repo_root: PathBuf,
    /// Default base revision for checks and diffs. `None` means `HEAD`, and a repository
    /// without commits then has no base.
    pub base: Option<GitRev>,
}

impl EngineConfig {
    /// Create a new [`EngineConfig`] targeting `repo_root` with the default base (`HEAD`).
    #[must_use]
    pub fn new(repo_root: impl Into<PathBuf>) -> Self {
        Self {
            repo_root: repo_root.into(),
            base: None,
        }
    }

    /// Set the default base revision for checks and diffs.
    #[must_use]
    pub fn with_base(mut self, base: Option<GitRev>) -> Self {
        self.base = base;
        self
    }

    /// The default base revision for diffs.
    #[must_use]
    pub fn base_or_head(&self) -> GitRev {
        self.base.clone().unwrap_or_else(GitRev::head)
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckOptions {
    /// When true, any warning (in addition to errors) fails [`CheckReport::passed`].
    pub strict: bool,
    /// Base revision to compare against. `None` uses the engine's default base, or `HEAD`.
    /// `.ael/` is read-only when the base contains `.ael/`.
    pub base: Option<GitRev>,
    /// Accept a `.ael/` change against the base: skip `model/readonly-spec` and nothing else.
    pub yes: bool,
    /// Report only diagnostics the base does not have. The full check still decides
    /// [`CheckReport::passed`].
    pub only_new: bool,
    /// Also report the non-blocking `depth/*` advisories.
    pub depth: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DepthAdvisory {
    NoTransitions {
        entity: EntityKey,
    },
    IsolatedPhase {
        entity: EntityKey,
        phase: String,
    },
    CatchallComponent {
        entity: EntityKey,
        glob: String,
    },
    UnreferencedConfig {
        entity: EntityKey,
    },
    SymbolInProse {
        entity: EntityKey,
        field: String,
        symbols: Vec<String>,
        #[serde(default)]
        confidence: SymbolConfidence,
    },
    ChangeSymbolInProse {
        change: String,
        field: String,
        symbols: Vec<String>,
        #[serde(default)]
        confidence: SymbolConfidence,
    },
    ProseDensity {
        entity: EntityKey,
        reason: ProseDensityReason,
        words: usize,
        clauses: usize,
    },
    RedundantPurpose {
        entity: EntityKey,
        anchor: String,
        reason: RedundantPurposeReason,
    },
    DuplicateClaim {
        source: EntityKey,
        source_field: String,
        target: EntityKey,
        overlap_pct: usize,
    },
    UnqualifiedUniversal {
        entity: EntityKey,
        field: String,
        keyword: String,
    },
    OverGranularOps {
        component: EntityKey,
        operation_count: usize,
        bare_single_symbol_ops: usize,
    },
    FileVerifier {
        file: String,
        entities: usize,
        sole: usize,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sole_for: Vec<EntityKey>,
        missing_purpose: Vec<EntityKey>,
        /// The remaining targets have a purpose for this file and at least one other verifier.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        also_cited_by: Vec<EntityKey>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        claims: Vec<FileClaim>,
    },
    ConfigRange {
        config: EntityKey,
        value: String,
        locations: Vec<String>,
    },
}

fn catchall_root_prefix(glob: &str) -> Option<&str> {
    let trimmed = glob.trim_start_matches("./");
    if matches!(trimmed, "*" | "**") {
        return Some("");
    }
    for dir in ["src", "lib", "pkg", "crates", "packages", "app"] {
        if let Some(rest) = trimmed.strip_prefix(dir).and_then(|s| s.strip_prefix('/'))
            && matches!(rest, "*" | "**")
        {
            return Some(dir);
        }
    }
    None
}

impl DepthAdvisory {
    #[must_use]
    pub fn topic(&self) -> &'static str {
        match self {
            Self::SymbolInProse { .. } | Self::ChangeSymbolInProse { .. } => "prose",
            Self::FileVerifier { .. } => "evidence",
            Self::NoTransitions { .. } | Self::IsolatedPhase { .. } => "state",
            Self::UnreferencedConfig { .. } | Self::ConfigRange { .. } => "config",
            Self::CatchallComponent { .. } | Self::OverGranularOps { .. } => "architecture",
            Self::ProseDensity { .. }
            | Self::RedundantPurpose { .. }
            | Self::DuplicateClaim { .. }
            | Self::UnqualifiedUniversal { .. } => "density",
        }
    }

    #[must_use]
    pub fn finding_id(&self) -> String {
        let suffix = |confidence: &SymbolConfidence| {
            if *confidence == SymbolConfidence::Heuristic {
                ":heuristic"
            } else {
                ""
            }
        };
        match self {
            Self::SymbolInProse {
                entity,
                field,
                confidence,
                ..
            } => format!("prose:{entity}:{field}{}", suffix(confidence)),
            Self::ChangeSymbolInProse {
                change,
                field,
                confidence,
                ..
            } => format!(
                "prose:change.{}:{field}{}",
                change.trim_start_matches("change."),
                suffix(confidence)
            ),
            Self::FileVerifier { file, .. } => format!("evidence:{file}"),
            Self::ProseDensity { entity, reason, .. } => {
                format!("density:{entity}:{}", reason.as_str())
            }
            Self::RedundantPurpose { entity, anchor, .. } => {
                format!("density:purpose:{entity}:{anchor}")
            }
            Self::DuplicateClaim {
                source,
                source_field,
                target,
                ..
            } => format!("density:dup:{source}:{source_field}:{target}"),
            Self::UnqualifiedUniversal { entity, field, .. } => {
                format!("density:universal:{entity}:{field}")
            }
            Self::OverGranularOps { component, .. } => format!("density:granular:{component}"),
            Self::UnreferencedConfig { entity } => format!("config:unreferenced:{entity}"),
            Self::ConfigRange { config, value, .. } => format!("config:range:{config}:{value}"),
            Self::NoTransitions { entity } => format!("state:no_transitions:{entity}"),
            Self::IsolatedPhase { entity, phase } => {
                format!("state:isolated_phase:{entity}:{phase}")
            }
            Self::CatchallComponent { entity, glob } => format!("arch:catchall:{entity}:{glob}"),
        }
    }

    #[must_use]
    pub fn subjects(&self) -> Vec<&EntityKey> {
        match self {
            Self::FileVerifier {
                sole_for,
                missing_purpose,
                also_cited_by,
                ..
            } => sole_for
                .iter()
                .chain(missing_purpose)
                .chain(also_cited_by)
                .collect(),
            Self::ChangeSymbolInProse { .. } => Vec::new(),
            Self::SymbolInProse { entity, .. }
            | Self::ProseDensity { entity, .. }
            | Self::RedundantPurpose { entity, .. }
            | Self::UnqualifiedUniversal { entity, .. }
            | Self::UnreferencedConfig { entity }
            | Self::NoTransitions { entity }
            | Self::IsolatedPhase { entity, .. }
            | Self::CatchallComponent { entity, .. }
            | Self::OverGranularOps {
                component: entity, ..
            }
            | Self::DuplicateClaim { source: entity, .. }
            | Self::ConfigRange { config: entity, .. } => vec![entity],
        }
    }

    #[must_use]
    pub fn primary_entity(&self) -> Option<&EntityKey> {
        match self {
            Self::FileVerifier { .. } | Self::ChangeSymbolInProse { .. } => None,
            _ => self.subjects().into_iter().next(),
        }
    }

    #[must_use]
    pub const fn is_heuristic(&self) -> bool {
        matches!(
            self,
            Self::SymbolInProse {
                confidence: SymbolConfidence::Heuristic,
                ..
            } | Self::ChangeSymbolInProse {
                confidence: SymbolConfidence::Heuristic,
                ..
            }
        )
    }

    #[must_use]
    pub const fn is_indexed_symbol(&self) -> bool {
        matches!(
            self,
            Self::SymbolInProse {
                confidence: SymbolConfidence::Indexed,
                ..
            } | Self::ChangeSymbolInProse {
                confidence: SymbolConfidence::Indexed,
                ..
            }
        )
    }

    #[must_use]
    pub fn finding_fingerprint(&self, graph: &Graph) -> String {
        let payload = match self.primary_entity() {
            Some(k) => {
                serde_json::to_vec(&(self, graph.entities.get(k), graph.impl_bindings.get(k)))
            }
            None => serde_json::to_vec(self),
        }
        .expect("finding subjects serialize");
        blake3::hash(&payload).to_hex()[..16].to_owned()
    }

    /// Slug and one-sentence statement of every advisory, in report order. `ael doc rules`
    /// prints this table, and [`Self::slug`] reads it.
    pub const TABLE: [(&'static str, &'static str); 12] = [
        (
            "depth/no-transitions",
            "Reported when a `State` declares `phases` but no `transitions`.",
        ),
        (
            "depth/isolated-phase",
            "Reported when a `State` has `transitions` but one of its `phases` is neither the `from` nor the `to` of any of them.",
        ),
        (
            "depth/catchall-component",
            "Reported when a top-level internal component owns a catch-all glob such as `*`, `**` or `src/**` while another component owns narrower paths beneath it.",
        ),
        (
            "depth/unreferenced-config",
            "No entity refers to this setting. Check whether it limits a guarantee or changes a failure outcome.",
        ),
        (
            "depth/file-verifier",
            "Check missing purposes and shared test files. When a file is the only evidence for a rule or an operation with conditions or outcomes, compare each claim with the actual assertion.",
        ),
        (
            "depth/symbol-in-prose",
            "Check whether the name matters to a caller. Drop internal steps, bind the code or use an existing relation.",
        ),
        (
            "depth/config-range",
            "A setting or gate looks like an integer interval. Keep the string only if the program accepts it as one value.",
        ),
        (
            "depth/prose-density",
            "Shorten long statements and connect operation outcomes to typed facts.",
        ),
        (
            "depth/redundant-purpose",
            "Describe the role of this binding without repeating its claim.",
        ),
        (
            "depth/duplicate-claim",
            "Reference the linked claim instead of copying it.",
        ),
        (
            "depth/unqualified-universal",
            "Check whether this promise holds on every path.",
        ),
        (
            "depth/over-granular-ops",
            "Group implementation steps into caller-visible operations.",
        ),
    ];

    /// This advisory's slug, taken from [`Self::TABLE`].
    #[must_use]
    pub const fn slug(&self) -> &'static str {
        match self {
            Self::NoTransitions { .. } => Self::TABLE[0].0,
            Self::IsolatedPhase { .. } => Self::TABLE[1].0,
            Self::CatchallComponent { .. } => Self::TABLE[2].0,
            Self::UnreferencedConfig { .. } => Self::TABLE[3].0,
            Self::FileVerifier { .. } => Self::TABLE[4].0,
            Self::SymbolInProse { .. } | Self::ChangeSymbolInProse { .. } => Self::TABLE[5].0,
            Self::ConfigRange { .. } => Self::TABLE[6].0,
            Self::ProseDensity { .. } => Self::TABLE[7].0,
            Self::RedundantPurpose { .. } => Self::TABLE[8].0,
            Self::DuplicateClaim { .. } => Self::TABLE[9].0,
            Self::UnqualifiedUniversal { .. } => Self::TABLE[10].0,
            Self::OverGranularOps { .. } => Self::TABLE[11].0,
        }
    }

    pub(super) fn collect(graph: &Graph) -> Vec<Self> {
        let mut advisories = Vec::new();
        for entity in graph.entities.values() {
            if entity
                .as_component()
                .is_some_and(|comp| comp.parent.is_none() && !comp.external)
            {
                for glob in graph.owned_globs(&entity.key) {
                    let Some(root_prefix) = catchall_root_prefix(glob) else {
                        continue;
                    };
                    let has_narrower_other = graph.entities.values().any(|other| {
                        other.key != entity.key
                            && other.as_component().is_some_and(|c| !c.external)
                            && graph.owned_globs(&other.key).iter().any(|other_glob| {
                                let trimmed = other_glob.trim_start_matches("./");
                                if root_prefix.is_empty() {
                                    catchall_root_prefix(trimmed) != Some("")
                                } else {
                                    trimmed
                                        .strip_prefix(root_prefix)
                                        .is_some_and(|rest| rest.starts_with('/'))
                                        && catchall_root_prefix(trimmed) != Some(root_prefix)
                                }
                            })
                    });
                    if has_narrower_other {
                        advisories.push(Self::CatchallComponent {
                            entity: entity.key.clone(),
                            glob: glob.clone(),
                        });
                    }
                }
            }
            if entity.key.kind == EntityKind::Config && graph.incoming(&entity.key).is_empty() {
                advisories.push(Self::UnreferencedConfig {
                    entity: entity.key.clone(),
                });
            }
            let Some(state) = entity.as_state().filter(|state| !state.phases.is_empty()) else {
                continue;
            };
            if state.transitions.is_empty() {
                advisories.push(Self::NoTransitions {
                    entity: entity.key.clone(),
                });
                continue;
            }
            let connected: BTreeSet<_> = state
                .transitions
                .iter()
                .flat_map(|transition| [&transition.from, &transition.to])
                .collect();
            let phases: BTreeSet<_> = state.phases.iter().collect();
            advisories.extend(
                phases
                    .difference(&connected)
                    .map(|phase| Self::IsolatedPhase {
                        entity: entity.key.clone(),
                        phase: (*phase).clone(),
                    }),
            );
        }
        advisories.extend(super::evidence::collect(graph));
        advisories.extend(config_range_advisories(graph));
        advisories
    }
}

// A gate and its declaration can agree on the same literal and still describe
// a range the program never accepts as a single value. Show both ends together.
fn config_range_advisories(graph: &Graph) -> Vec<DepthAdvisory> {
    let mut ranges = BTreeMap::<_, Vec<String>>::new();
    for (key, entity) in &graph.entities {
        if let Some(config) = entity.as_config() {
            for (index, value) in config.values.iter().enumerate() {
                if looks_like_integer_range(value) {
                    ranges
                        .entry((key.clone(), value.clone()))
                        .or_default()
                        .push(format!("{key}.values[{index}]"));
                }
            }
        }
        for (index, gate) in entity.config_gates().iter().enumerate() {
            for (position, value) in gate.any_of.iter().enumerate() {
                if looks_like_integer_range(value) {
                    ranges
                        .entry((gate.config.key(), value.clone()))
                        .or_default()
                        .push(format!("{key}.when[{index}].any_of[{position}]"));
                }
            }
        }
    }
    ranges
        .into_iter()
        .map(|((config, value), locations)| DepthAdvisory::ConfigRange {
            config,
            value,
            locations,
        })
        .collect()
}

fn looks_like_integer_range(value: &str) -> bool {
    let Some((lower, upper)) = value
        .split_once("..=")
        .or_else(|| value.split_once(".."))
        .or_else(|| value.split_once(['-', '–']))
    else {
        return false;
    };
    matches!((lower.trim().parse::<i64>(), upper.trim().parse::<i64>()),
        (Ok(start), Ok(end)) if start < end)
}

impl std::fmt::Display for DepthAdvisory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let slug = self.slug();
        match self {
            Self::NoTransitions { entity } => {
                write!(f, "{slug}: {entity} declares phases but has no transitions")
            }
            Self::IsolatedPhase { entity, phase } => write!(
                f,
                "{slug}: {entity} phase {phase:?} has no incoming or outgoing transition"
            ),
            Self::UnreferencedConfig { entity } => {
                write!(f, "{slug}: {entity} has no incoming references")
            }
            Self::ConfigRange {
                config,
                value,
                locations,
            } => {
                write!(f, "{slug}: {config} {value:?} at {}", locations.join(", "))
            }
            Self::FileVerifier {
                file,
                entities,
                sole,
                sole_for,
                missing_purpose,
                also_cited_by,
                ..
            } => {
                let ids = sole_for
                    .iter()
                    .chain(missing_purpose)
                    .chain(also_cited_by)
                    .unique()
                    .format(", ");
                write!(
                    f,
                    "{slug}: {file} (cited={entities}, sole={sole}, missing_purpose={}) | {ids}",
                    missing_purpose.len()
                )
            }
            Self::ProseDensity {
                entity,
                reason,
                words,
                clauses,
            } => write!(
                f,
                "{slug}: {entity} {} ({words} words, {clauses} clauses)",
                reason.as_str()
            ),
            Self::RedundantPurpose {
                entity,
                anchor,
                reason,
            } => write!(f, "{slug}: {entity} {anchor} {}", reason.as_str()),
            Self::DuplicateClaim {
                source,
                source_field,
                target,
                overlap_pct,
            } => write!(
                f,
                "{slug}: {source}.{source_field} overlaps {target} by {overlap_pct}%"
            ),
            Self::UnqualifiedUniversal {
                entity,
                field,
                keyword,
            } => write!(f, "{slug}: {entity}.{field} uses {keyword}"),
            Self::OverGranularOps {
                component,
                operation_count,
                bare_single_symbol_ops,
            } => write!(
                f,
                "{slug}: {component} {bare_single_symbol_ops}/{operation_count} bare operations"
            ),
            Self::SymbolInProse {
                entity,
                field,
                symbols,
                ..
            } => {
                write!(f, "{slug}: {entity}.{field}: {}", symbols.join(", "))
            }
            Self::ChangeSymbolInProse {
                change,
                field,
                symbols,
                ..
            } => {
                write!(f, "{slug}: {change}.{field}: {}", symbols.join(", "))
            }
            Self::CatchallComponent { entity, glob } => write!(
                f,
                "{slug}: {entity} owns top-level catch-all glob {glob:?} while other components own narrower paths beneath it; split distinct concerns into separate components instead of wrapping a directory"
            ),
        }
    }
}

fn depth_topics(depth: &[&DepthAdvisory]) -> String {
    let mut counts = BTreeMap::<_, usize>::new();
    for advisory in depth {
        let subject = match advisory {
            DepthAdvisory::NoTransitions { .. } => "empty transition list",
            DepthAdvisory::IsolatedPhase { .. } => "isolated phase",
            DepthAdvisory::CatchallComponent { .. } => "catch-all component",
            DepthAdvisory::UnreferencedConfig { .. } => "unreferenced setting",
            DepthAdvisory::ConfigRange { .. } => "possible range",
            DepthAdvisory::FileVerifier { .. } => "test file",
            DepthAdvisory::ProseDensity { .. }
            | DepthAdvisory::RedundantPurpose { .. }
            | DepthAdvisory::DuplicateClaim { .. }
            | DepthAdvisory::UnqualifiedUniversal { .. }
            | DepthAdvisory::OverGranularOps { .. } => "density finding",
            DepthAdvisory::SymbolInProse { .. } | DepthAdvisory::ChangeSymbolInProse { .. } => {
                "prose field"
            }
        };
        *counts.entry(subject).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(subject, n)| format!("{n} {subject}{}", if n == 1 { "" } else { "s" }))
        .join(", ")
}

fn render_depth(depth: &[DepthAdvisory], all_prose: bool, evidence: bool) -> String {
    let depth = depth
        .iter()
        .filter(|a| all_prose || !a.is_heuristic())
        .collect_vec();
    let mut out = String::new();
    if depth.len() > 1 {
        let topics = depth_topics(&depth);
        let _ = writeln!(
            out,
            "  Draft review — {topics}. If the list cuts off, add --json and read .depth."
        );
    }
    let mut groups = BTreeMap::new();
    let mut configs = false;
    let mut ranges = false;
    for advisory in depth {
        match advisory {
            DepthAdvisory::SymbolInProse {
                entity,
                field,
                symbols,
                ..
            } => {
                groups
                    .entry(Some(entity.kind))
                    .or_insert_with(Vec::new)
                    .push((entity.id.as_str(), field, symbols));
                continue;
            }
            DepthAdvisory::ChangeSymbolInProse {
                change,
                field,
                symbols,
                ..
            } => {
                groups
                    .entry(None)
                    .or_insert_with(Vec::new)
                    .push((change.as_str(), field, symbols));
                continue;
            }
            DepthAdvisory::UnreferencedConfig { .. } => configs = true,
            DepthAdvisory::ConfigRange { .. } => ranges = true,
            _ => {}
        }
        if evidence
            && let DepthAdvisory::FileVerifier { file, claims, .. } = advisory
            && !claims.is_empty()
        {
            let _ = writeln!(out, "  [advisory] depth/file-verifier: {file}");
            for claim in claims {
                let _ = writeln!(out, "    {claim}");
            }
        } else {
            let _ = writeln!(out, "  [advisory] {advisory}");
        }
    }
    if configs {
        out.push_str(
            "  Check whether each setting enables a guarantee or changes an outcome. Keep useful settings even without a gate. Omitting set_at means boot. If the timing is unknown, describe the condition on the rule and leave the setting undeclared.\n",
        );
    }
    if ranges {
        out.push_str(
            "  Config.values and ConfigGate.any_of use exact strings. Keep a range only if the program accepts it as one value. Otherwise describe the interval on Config and state when the rule applies.\n",
        );
    }
    if !groups.is_empty() {
        out.push_str("  Drop internal steps. Keep names only when the reader needs them. Put source locations in impl.Bind on the relevant entity. Use purpose to distinguish roles.\n");
    }
    for (kind, rows) in groups {
        let label = kind.map_or("change", EntityKind::as_str);
        let _ = writeln!(
            out,
            "  [advisory] {} {label} ({})",
            DepthAdvisory::TABLE[5].0,
            rows.len()
        );
        for (id, field, symbols) in rows {
            let _ = writeln!(out, "    {id}.{field}: {}", symbols.join(", "));
        }
        let relations = kind.map_or_else(
            || "motivated_by, deprecates or the scope of an existing waiver".to_owned(),
            super::prose::relations,
        );
        if !relations.is_empty() {
            let _ = writeln!(out, "    Consider {relations}.");
        }
    }
    out
}

/// Full evaluation payload when a workspace was compiled and verified.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EvaluatedCheck {
    #[serde(default, skip_serializing_if = "DensityMetrics::is_empty")]
    pub density: DensityMetrics,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub finding_fingerprints: BTreeMap<String, String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<Vec<DepthAdvisory>>,
}

/// Mutually exclusive outcome of [`crate::Engine::check`].
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CheckOutcome {
    /// Read-only `.ael/` check failed before/instead of full workspace evaluation.
    ReadonlySpecBlocked { diagnostics: Vec<AgentDiagnostic> },
    /// Full workspace and code verification ran to completion.
    // Embed the payload so a flattened report closes over both the payload and envelope fields.
    #[schemars(with = "EvaluatedCheck")]
    Evaluated(Box<EvaluatedCheck>),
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
                Rule::ArchForbiddenDep => normalize_reexport_location(&diag.message),
                Rule::BindBrokenAnchor | Rule::BindMissingVerifier => {
                    binding_guidance(diag).0.to_owned()
                }
                _ => diag.message.clone(),
            },
        }
    }
}

/// Complete verification report returned by [`crate::Engine::check`].
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CheckReport {
    pub strict: bool,
    #[serde(flatten)]
    pub outcome: CheckOutcome,
    /// Counts of the diagnostics the base already had, which only-new left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<KnownFindings>,
}

/// Diagnostics left out of a [`CheckReport`] because the base already had them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct KnownFindings {
    pub errors: usize,
    pub warnings: usize,
    /// Errors in `.ael/` itself. While `.ael/` has errors, the code checks do not run.
    pub spec_errors: usize,
}

fn split_reexport_location(message: &str) -> Option<(&str, &str, &str, &str)> {
    const PREFIX: &str = ", re-exported at `";
    let (before, location) = message.split_once(PREFIX)?;
    let (file_and_line, after) = location.split_once("` from `")?;
    let (file, line) = file_and_line.rsplit_once(':')?;
    (!line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some((before, file, line, after))
}

fn normalize_reexport_location(message: &str) -> String {
    split_reexport_location(message).map_or_else(
        || message.to_owned(),
        |(before, file, _, after)| format!("{before}, re-exported at `{file}` from `{after}"),
    )
}

impl CheckReport {
    /// True if this report reflects a read-only `.ael/` specification violation
    /// (`CheckOutcome::ReadonlySpecBlocked` or any `model/readonly-spec` diagnostic).
    #[must_use]
    pub fn is_readonly_spec_violation(&self) -> bool {
        matches!(self.outcome, CheckOutcome::ReadonlySpecBlocked { .. })
            || self
                .diagnostics()
                .iter()
                .any(|d| d.rule == Rule::ModelReadonlySpec)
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

    pub(crate) fn into_diagnostics(self) -> Vec<AgentDiagnostic> {
        match self.outcome {
            CheckOutcome::ReadonlySpecBlocked { diagnostics } => diagnostics,
            CheckOutcome::Evaluated(eval) => eval.diagnostics,
        }
    }

    /// Leave out the diagnostics `baseline` also has, and count them in [`Self::known`].
    pub fn retain_new_diagnostics(&mut self, baseline: &[AgentDiagnostic]) {
        let diagnostics = match &mut self.outcome {
            CheckOutcome::ReadonlySpecBlocked { diagnostics } => diagnostics,
            CheckOutcome::Evaluated(eval) => &mut eval.diagnostics,
        };
        let known = self.known.get_or_insert_default();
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
                    && diag.rule.category() == RuleCategory::Model
                    && diag.rule != Rule::ModelReadonlySpec
                {
                    known.spec_errors += 1;
                }
                false
            }
            _ => true,
        });
    }

    /// True iff the full check succeeded under this report's `strict` setting, counting
    /// [`Self::known`] diagnostics too.
    #[must_use]
    pub fn passed(&self) -> bool {
        let known = self.known.unwrap_or_default();
        let known_fails = known.errors > 0 || (self.strict && known.warnings > 0);
        !known_fails && self.shown_passed()
    }

    fn shown_passed(&self) -> bool {
        match &self.outcome {
            CheckOutcome::ReadonlySpecBlocked { .. } => false,
            CheckOutcome::Evaluated(eval) => {
                let has_errors = eval
                    .diagnostics
                    .iter()
                    .any(|d| d.severity == Severity::Error);
                !has_errors && (!self.strict || eval.diagnostics.is_empty())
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

    /// Render a concise, human-readable text report for the CLI.
    #[must_use]
    pub fn render_text(&self) -> String {
        self.render_depth(false, false)
    }
    #[must_use]
    pub fn render_depth(&self, all_prose: bool, evidence: bool) -> String {
        let tpl = match &self.outcome {
            CheckOutcome::ReadonlySpecBlocked { diagnostics } => CheckTemplate {
                entities: 0,
                active_changes: 0,
                error_count: self.error_count(),
                warning_count: self.warning_count(),
                waived: Vec::new(),
                unused_waivers: Vec::new(),
                coverage_line: None,
                verifiers_line: None,
                density: None,
                depth: None,
                diagnostics: diagnostics
                    .iter()
                    .map(DiagnosticTextView::from_diag)
                    .collect(),
            },
            CheckOutcome::Evaluated(eval) => {
                let coverage_line = (!eval.coverage_label.is_empty())
                    .then(|| {
                        (eval.coverage.modeled_public_symbols * 100)
                            .checked_div(eval.coverage.total_public_symbols)
                            .map(|pct| {
                                format!(
                                    "{}/{} {} ({pct}%)",
                                    eval.coverage.modeled_public_symbols,
                                    eval.coverage.total_public_symbols,
                                    eval.coverage_label
                                )
                            })
                    })
                    .flatten();
                let verifiers_line = (eval.total_verifiers > 0).then(|| {
                    format!(
                        "{}/{} anchors resolved (not executed)",
                        eval.resolved_verifiers, eval.total_verifiers
                    )
                });
                let waived = eval
                    .change_report
                    .waived
                    .iter()
                    .map(|w| WaivedLineView {
                        change_id: &w.change_id,
                        rule: w.diagnostic.rule,
                        entity: w.diagnostic.entity.as_ref(),
                        reason: &w.reason,
                    })
                    .collect();
                let unused_waivers = eval
                    .change_report
                    .unused_waivers
                    .iter()
                    .map(UnusedWaiverView::new)
                    .collect();
                CheckTemplate {
                    entities: eval.entities,
                    active_changes: eval.active_changes.len(),
                    error_count: self.error_count(),
                    warning_count: self.warning_count(),
                    waived,
                    unused_waivers,
                    coverage_line,
                    verifiers_line,
                    density: eval.depth.as_ref().map(|_| &eval.density),
                    depth: eval
                        .depth
                        .as_deref()
                        .map(|d| render_depth(d, all_prose, evidence)),
                    diagnostics: diagnostic_text_views(&eval.diagnostics),
                }
            }
        };
        let mut rendered = tpl.render().expect("check.txt template rendering");
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        if !self.passed() && self.shown_passed() {
            rendered.push_str(
                "note: the full workspace check failed. Only new diagnostics are shown.\n",
            );
        }
        rendered
    }
}

#[derive(Template)]
#[template(path = "check.txt", escape = "none")]
struct CheckTemplate<'a> {
    entities: usize,
    active_changes: usize,
    error_count: usize,
    warning_count: usize,
    waived: Vec<WaivedLineView<'a>>,
    unused_waivers: Vec<UnusedWaiverView<'a>>,
    coverage_line: Option<String>,
    verifiers_line: Option<String>,
    density: Option<&'a DensityMetrics>,
    depth: Option<String>,
    diagnostics: Vec<DiagnosticTextView<'a>>,
}

struct WaivedLineView<'a> {
    change_id: &'a str,
    rule: Rule,
    entity: Option<&'a EntityKey>,
    reason: &'a str,
}

struct GoverningDecisionView<'a> {
    key: &'a EntityKey,
    statement: &'a str,
    rationale: &'a str,
    rejected: Option<String>,
}

struct DiagnosticTextView<'a> {
    severity: Severity,
    rule: Rule,
    message: Cow<'a, str>,
    loc: Option<String>,
    binding_guidance: Option<&'a str>,
    witness: Option<String>,
    hint: Option<String>,
    governing_decisions: Vec<GoverningDecisionView<'a>>,
    fix_in_code: &'a str,
    escalate_hint: &'a str,
    doc: &'a str,
}

impl<'a> DiagnosticTextView<'a> {
    fn from_diag(d: &'a AgentDiagnostic) -> Self {
        let (message, binding_guidance) = binding_guidance(d);
        let governing_decisions = if d.rule == Rule::DriftNeedsLock {
            Vec::new()
        } else {
            d.governing_decisions
                .iter()
                .map(|dec| GoverningDecisionView {
                    key: &dec.key,
                    statement: &dec.statement,
                    rationale: &dec.rationale,
                    rejected: (!dec.rejected_alternatives.is_empty()).then(|| {
                        dec.rejected_alternatives
                            .iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .join("; ")
                    }),
                })
                .collect()
        };
        Self {
            severity: d.severity,
            rule: d.rule,
            message: Cow::Borrowed(message),
            loc: d
                .loc
                .as_ref()
                .map(|l| format!("{}:{}", l.file.display(), l.line)),
            binding_guidance,
            witness: None,
            hint: None,
            governing_decisions,
            fix_in_code: &d.fix_in_code,
            escalate_hint: &d.escalate_hint,
            doc: &d.doc,
        }
    }
}

fn binding_guidance(diag: &AgentDiagnostic) -> (&str, Option<&str>) {
    if matches!(
        diag.rule,
        Rule::BindBrokenAnchor | Rule::BindMissingVerifier
    ) && let Some((message, guidance)) = diag.message.split_once("\n    ")
    {
        return (message, Some(guidance));
    }
    (&diag.message, None)
}

struct RoutedForbid<'a> {
    source: &'a EntityKey,
    target: &'a str,
    route: &'a str,
    line: &'a str,
    origin: &'a str,
    file: &'a str,
}

impl<'a> RoutedForbid<'a> {
    fn from_diag(diag: &'a AgentDiagnostic) -> Option<Self> {
        if diag.rule != Rule::ArchForbiddenDep {
            return None;
        }
        let source = diag.entity.as_ref()?;
        let file = diag.loc.as_ref()?.file.to_str()?;
        // The resolver emits this suffix only for a proven re-export hop. Its coordinates
        // survive daemon transport and waiver / baseline filtering with the diagnostic.
        let (import, _) = diag.message.split_once("), which is forbidden by `")?;
        let (before, route, line, after) = split_reexport_location(import)?;
        let (_, target) = before.rsplit_once("` (")?;
        let origin = after.strip_suffix('`')?;
        Some(Self {
            source,
            target,
            route,
            line,
            origin,
            file,
        })
    }

    fn key(&self) -> (&'a EntityKey, &'a str, &'a str) {
        (self.source, self.target, self.route)
    }
}

fn diagnostic_text_views(diagnostics: &[AgentDiagnostic]) -> Vec<DiagnosticTextView<'_>> {
    let routes: Vec<_> = diagnostics.iter().map(RoutedForbid::from_diag).collect();
    let mut files_by_route = BTreeMap::<_, BTreeSet<_>>::new();
    for route in routes.iter().flatten() {
        files_by_route
            .entry(route.key())
            .or_default()
            .insert(route.file);
    }
    let mut emitted = BTreeSet::new();
    let mut ownership_help = BTreeSet::new();
    diagnostics.iter().zip(routes).filter_map(|(diag, route)| {
        let mut view = DiagnosticTextView::from_diag(diag);
        let Some((route, count)) = route
            .map(|route| {
                let count = files_by_route[&route.key()].len();
                (route, count)
            })
            .filter(|(_, count)| *count > 1)
        else {
            if diag.rule == Rule::BindUnownedFile
                && !ownership_help.insert((view.fix_in_code, view.escalate_hint, view.doc))
            {
                view.fix_in_code = "";
                view.escalate_hint = "";
                view.doc = "";
            }
            return Some(view);
        };
        if !emitted.insert(route.key()) {
            return None;
        }
        view.message = format!(
            "{} -> {} ({count} files via {})",
            route.source, route.target, route.route,
        ).into();
        view.witness = Some(format!(
            "{} -> {}:{} -> {}", route.file, route.route, route.line, route.origin,
        ));
        view.hint = Some(format!(
            "Conflicts with shared header/barrel `{}`; narrow the include/re-export or remove this import forbid.",
            route.route,
        ));
        view.loc = None;
        view.fix_in_code = "";
        view.escalate_hint = "";
        Some(view)
    }).collect()
}

/// Mutually exclusive query modes for [`crate::Engine::show`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowQuery {
    ByKind(EntityKind),
    /// Every entity, with its bindings and edges.
    All,
}

pub use ael_model::views::ShowEntityDetail;

/// Structured output returned by [`crate::Engine::show`].
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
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

    /// Render this `show` view as Markdown.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let mut out = String::new();
        write_compile_warning_banner(&mut out, self.compile_errors());
        match self {
            Self::ByKind { kind, entities, .. } => {
                let _ = writeln!(out, "# {kind} ({})\n", entities.len());
                for entity in entities {
                    let _ = writeln!(
                        out,
                        "- `{}` — {}",
                        entity.key,
                        entity.headline().unwrap_or("")
                    );
                }
            }
            Self::Query { query, matches, .. } => {
                if matches.is_empty() {
                    let _ = writeln!(out, "no entities matching `{query}`");
                    return out;
                }
                for detail in matches {
                    let entity = &detail.entity;
                    let _ = writeln!(out, "## `{}`", entity.key);
                    if let Some(sub) = &entity.subtype {
                        let _ = writeln!(out, "subtype: {sub}");
                    }
                    if !entity.aliases.is_empty() {
                        let aliases: Vec<&str> =
                            entity.aliases.iter().map(|a| a.as_str()).collect();
                        let _ = writeln!(out, "aliases: {}", aliases.join(", "));
                    }
                    if let Some(loc) = &entity.loc {
                        let _ = writeln!(out, "source:  {}:{}", loc.file.display(), loc.line);
                    }
                    for (k, v) in entity.to_raw_map() {
                        if matches!(k.as_str(), "id" | "kind" | "subtype" | "aliases") {
                            continue;
                        }
                        if let Ok(encoded) = serde_json::to_string(&v) {
                            let _ = writeln!(out, "  {k}: {encoded}");
                        }
                    }
                    if let Some(bind) = &detail.impl_binding {
                        if !bind.owns.is_empty()
                            && let Ok(encoded) = serde_json::to_string(&bind.owns)
                        {
                            let _ = writeln!(out, "  impl.owns: {encoded}");
                        }
                        if !bind.packages.is_empty()
                            && let Ok(encoded) = serde_json::to_string(&bind.packages)
                        {
                            let _ = writeln!(out, "  impl.packages: {encoded}");
                        }
                        if !bind.code.is_empty()
                            && let Ok(encoded) = serde_json::to_string(&bind.code)
                        {
                            let _ = writeln!(out, "  impl.code: {encoded}");
                        }
                        if !bind.verified_by.is_empty()
                            && let Ok(encoded) = serde_json::to_string(&bind.verified_by)
                        {
                            let _ = writeln!(out, "  impl.verified_by: {encoded}");
                        }
                    }
                    if let Some(sec) = &detail.security_binding {
                        if let Some(privilege) = sec.privilege {
                            let _ = writeln!(out, "  security.privilege: \"{privilege}\"");
                        }
                        if let Some(integrity) = sec.integrity {
                            let _ = writeln!(out, "  security.integrity: \"{integrity}\"");
                        }
                        if let Some(confidentiality) = sec.confidentiality {
                            let _ =
                                writeln!(out, "  security.confidentiality: \"{confidentiality}\"");
                        }
                        if !sec.sanitizes.is_empty()
                            && let Ok(encoded) = serde_json::to_string(&sec.sanitizes)
                        {
                            let _ = writeln!(out, "  security.sanitizes: {encoded}");
                        }
                    }
                    if !detail.bounds.is_empty() {
                        let _ = writeln!(out, "  bounds_projection:");
                        for bound in &detail.bounds {
                            let _ = writeln!(out, "    - {}", format_bound_inline(bound, true));
                        }
                    }
                    if !detail.tradeoffs.is_empty() {
                        let _ = writeln!(out, "  tradeoffs:");
                        for trd in &detail.tradeoffs {
                            render_tradeoff_item(&mut out, trd, false);
                        }
                    }
                    if !detail.outgoing.is_empty() {
                        let uses_by_target: BTreeMap<EntityKey, &ComponentUse> = entity
                            .as_component()
                            .map(|cmp| cmp.uses.iter().map(|u| (u.target.key(), u)).collect())
                            .unwrap_or_default();
                        let forbids_by_target: BTreeMap<EntityKey, &ComponentForbid> = entity
                            .as_component()
                            .map(|cmp| cmp.forbids.iter().map(|f| (f.target.key(), f)).collect())
                            .unwrap_or_default();
                        let _ = writeln!(out, "  outgoing:");
                        for e in &detail.outgoing {
                            let suffix = match e.rel {
                                EdgeRel::Uses => uses_by_target
                                    .get(&e.dst)
                                    .map(|u| format_component_use_context(u, false))
                                    .unwrap_or_default(),
                                EdgeRel::Forbids => forbids_by_target
                                    .get(&e.dst)
                                    .map(|f| format_component_forbid_context(f, false))
                                    .unwrap_or_default(),
                                _ => String::new(),
                            };
                            let _ = writeln!(out, "    --{}--> {}{suffix}", e.rel, e.dst);
                        }
                    }
                    if !detail.incoming.is_empty() {
                        let _ = writeln!(out, "  incoming:");
                        for e in &detail.incoming {
                            let _ = writeln!(out, "    <--{}-- {}", e.rel, e.src);
                        }
                    }
                    out.push('\n');
                }
            }
        }
        out
    }
}

/// Bounded 1-based inclusive line slice of a workspace source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SourceSlice {
    pub file: String,
    pub start: usize,
    pub end: usize,
    pub total: usize,
    pub lines: Vec<String>,
}

/// Changes between the prior `.ael/ael.lock` and the newly written one: every added, removed,
/// or updated signature, verifier, and label, each of which needs review.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockDelta {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

/// Structured report returned by [`crate::Engine::lock`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockReport {
    pub path: String,
    pub entities: usize,
    pub signatures: usize,
    pub verifiers: usize,
    pub labels: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<LockDelta>,
}

#[derive(Template)]
#[template(path = "lock.txt", escape = "none")]
struct LockTemplate<'a> {
    path: &'a str,
    entities: usize,
    signatures: usize,
    verifiers: usize,
    labels: usize,
    delta_summary: Option<String>,
    items: &'a [String],
}

impl LockReport {
    /// Render a concise human-readable summary of the refreshed lockfile.
    #[must_use]
    pub fn render_text(&self) -> String {
        let delta_summary = self.delta.as_ref().map(|d| {
            if d.items.is_empty() {
                "no changes".to_string()
            } else {
                format!("{} changed (review each one)", d.items.len())
            }
        });
        let items: &[String] = self.delta.as_ref().map_or(&[], |d| d.items.as_slice());
        let tpl = LockTemplate {
            path: &self.path,
            entities: self.entities,
            signatures: self.signatures,
            verifiers: self.verifiers,
            labels: self.labels,
            delta_summary,
            items,
        };
        let mut rendered = tpl.render().expect("lock.txt template rendering");
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        rendered
    }
}
