//! Git-backed code drift and base-protected pin analysis across two revisions or against
//! the working tree.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ael_ast::{
    IgnoreFilter, IndexConfig, LoweringCache, SourceSet, SymbolIndex, SymbolKind, SymbolSpan,
    symbols_touching_lines,
};
use ael_model::{
    CURRENT_PIN_SCHEME, Diagnostic, EdgeRel, EntityKey, Graph, Pinfile, PinnedFile, Rule, Severity,
    SourceLoc, SymbolRef, VerifierRef,
};
use anyhow::{Context, Result};
use itertools::Itertools as _;
use serde::{Deserialize, Serialize};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::drift::anchors::diff_label_scope_hashes;
use crate::drift::effective_ignore_filter;
use crate::drift::pin::{
    LabelKey, PINS_REL_PATH, PinEntry, ast_pin_scheme, blake3_hex, find_pinned_symbol, pin_targets,
};
use crate::drift::pipeline::{ChangeEvidence, SemanticChange, SemanticChanges, SignatureChange};
use crate::drift::workspace::{CodeDriftComparer, DriftMode, ForbiddenImports};
use crate::git::{DiffTarget, GitRepo, GitRev};
use crate::spec_fs::SpecDir;

/// Kind of pinned item (signature, verifier or label) tracked across revisions.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PinnedChangeKind {
    Signature,
    VerifierSymbol,
    VerifierFile,
    Label,
}

impl PinnedChangeKind {
    pub(crate) const fn noun(self) -> &'static str {
        match self {
            Self::Signature => "signature of",
            Self::VerifierSymbol => "verifier symbol",
            Self::VerifierFile => "verifier file",
            Self::Label => "label",
        }
    }
}

/// Classification of an advisory pinned change (`review required`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinnedChangeStatus {
    /// The item changed and was repinned in `.ael/ael.pins` to match the live head source.
    Repinned,
    /// A base-pinned verifier or label binding was removed or repointed in `.ael/`.
    RemovedOrRepointed,
}

/// Advisory change to a pinned signature, verifier or label surfaced in `ael diff`
/// (`review required`, non-blocking).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct PinnedChange {
    pub kind: PinnedChangeKind,
    pub status: PinnedChangeStatus,
    pub entity: EntityKey,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(required)]
    pub file: Option<String>,
    pub detail: String,
}

/// Combined code-drift diagnostics and advisory pinned changes returned by revision comparison.
#[derive(Debug, Default)]
pub(crate) struct DiffDriftResult {
    pub findings: Vec<Diagnostic>,
    pub groups: FindingGroups,
    pub changed_files: Vec<String>,
    pub pinned_changes: Vec<PinnedChange>,
}

impl DiffDriftResult {
    pub(crate) fn finish(
        mut self,
        before: &BoundWorkspace<'_>,
        after: &BoundWorkspace<'_>,
        config: &IndexConfig,
    ) -> crate::EngineResult<Self> {
        let assets = after.tracked_asset_files(&config.track_assets, &config.ignore)?;
        if !assets.is_empty() {
            let changed = self.changed_files.iter().map(String::as_str).collect();
            self.findings
                .extend(after.changed_unowned_assets(before, assets, &changed));
        }
        Ok(self)
    }
}

#[derive(Debug, Default)]
pub(crate) struct FindingGroups {
    pub(super) signatures: super::pin::SignatureGroups,
    pub(super) imports: ForbiddenImports,
}

impl FindingGroups {
    /// Waivers must run before merging diagnostics from different owners.
    pub(crate) fn dedup(&self, graph: &Graph, diagnostics: &mut Vec<Diagnostic>) {
        self.signatures.dedup(diagnostics);
        self.imports.dedup(graph, diagnostics);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SymbolKey {
    kind: SymbolKind,
    canonical: String,
}

type SignatureCounts<'a> = BTreeMap<&'a [u8; 32], usize>;
type Signatures<'a> = BTreeMap<SymbolKey, SignatureCounts<'a>>;

/// Return spans in `new_spans` whose own signature count increased relative to `old_spans`
/// for a `(SymbolKind, canonical_name)` key that also lost at least one prior signature.
pub(crate) fn changed_signature_spans<'a>(
    old_spans: &[SymbolSpan],
    new_spans: &'a [SymbolSpan],
) -> Vec<(&'a SymbolSpan, SymbolKey)> {
    let old = signatures(old_spans);
    let new = signatures(new_spans);
    let has_unmatched = |a: &SignatureCounts<'_>, b: &SignatureCounts<'_>| {
        a.iter()
            .any(|(signature, count)| *count > b.get(signature).copied().unwrap_or(0))
    };

    let mut out = Vec::new();
    for span in new_spans {
        let Some(sig) = span
            .signature_hashes()
            .and_then(|h| ast_pin_scheme(CURRENT_PIN_SCHEME).and_then(|s| h.for_scheme(s)))
            .map(blake3::Hash::as_bytes)
        else {
            continue;
        };
        let key = SymbolKey {
            kind: span.kind(),
            canonical: span.canonical_name().into_owned(),
        };
        if let Some(before) = old.get(&key)
            && let Some(after) = new.get(&key)
            && has_unmatched(before, after)
            && after.get(sig).copied().unwrap_or(0) > before.get(sig).copied().unwrap_or(0)
        {
            out.push((span, key));
        }
    }
    out
}

fn signatures(spans: &[SymbolSpan]) -> Signatures<'_> {
    let mut signatures = Signatures::new();
    for span in spans {
        if let Some(signature) = span
            .signature_hashes()
            .and_then(|h| ast_pin_scheme(CURRENT_PIN_SCHEME).and_then(|s| h.for_scheme(s)))
            .map(blake3::Hash::as_bytes)
        {
            *signatures
                .entry(SymbolKey {
                    kind: span.kind(),
                    canonical: span.canonical_name().into_owned(),
                })
                .or_default()
                .entry(signature)
                .or_default() += 1;
        }
    }
    signatures
}

pub(crate) struct TriggerLoc {
    pub(super) is_decl: bool,
    pub(super) loc: SourceLoc,
}

#[derive(Default)]
pub(crate) struct InvariantProvenance {
    /// Changed source file -> triggering concrete symbol canonical names (empty for module-only).
    files: BTreeMap<String, BTreeSet<String>>,
    /// First triggering location in a changed source file, preferring concrete declarations over
    /// file-level module spans.
    pub(super) loc: Option<TriggerLoc>,
}

impl InvariantProvenance {
    fn record(&mut self, file: &str, symbol: Option<String>, is_decl: bool, loc: SourceLoc) {
        let entry = self.files.entry(file.to_string()).or_default();
        if let Some(sym) = symbol {
            entry.insert(sym);
        }
        match &self.loc {
            None => self.loc = Some(TriggerLoc { is_decl, loc }),
            Some(prev) if !prev.is_decl && is_decl => {
                self.loc = Some(TriggerLoc { is_decl: true, loc });
            }
            Some(_) => {}
        }
    }

    pub(super) fn format_triggers(&self) -> String {
        self.files
            .iter()
            .map(|(file, symbols)| {
                if symbols.is_empty() {
                    file.clone()
                } else {
                    format!("{file} ({})", symbols.iter().join(", "))
                }
            })
            .join(", ")
    }
}

fn resolve_base_to_head_entities(
    before_graph: &Graph,
    after_graph: &Graph,
) -> BTreeMap<EntityKey, EntityKey> {
    let mut map = before_graph.renames_to(after_graph);
    for key in before_graph
        .entities
        .keys()
        .filter(|key| after_graph.entities.contains_key(*key))
    {
        map.insert(key.clone(), key.clone());
    }
    map
}

fn symbol_ref_matches_canonical(sym: &SymbolRef, canonical: &str, pinned_file: &str) -> bool {
    if let Some(file) = sym.file.as_deref()
        && file != pinned_file
    {
        return false;
    }
    let normalized = sym.name.replace('.', "::");
    canonical == normalized
        || canonical
            .strip_suffix(normalized.as_str())
            .is_some_and(|prefix| prefix.ends_with("::"))
}

fn matched_symbol<'a>(spans: &[&'a SymbolSpan], name: &str, file: &str) -> Option<&'a SymbolSpan> {
    spans
        .iter()
        .copied()
        .find(|span| span.canonical_name() == name)
        .or_else(|| {
            spans
                .iter()
                .copied()
                .filter(|span| span.is_relocated_from(name, file))
                .exactly_one()
                .ok()
        })
}

impl CodeDriftComparer<'_> {
    fn evaluate_base_pinned_items(
        &self,
        head: &DiffTarget,
        before_graph: &Graph,
        base_pin: &Pinfile,
        head_pin: Option<&Pinfile>,
        out: &mut DiffDriftResult,
    ) -> Result<BTreeSet<LabelKey>> {
        let after_bound = self.after;
        let git = GitRepo::new(self.repo_root);
        let after_graph = after_bound.graph();
        let base_to_head = resolve_base_to_head_entities(before_graph, after_graph);
        let mut covered_head_labels: BTreeSet<LabelKey> = BTreeSet::new();

        for (base_key, base_entry) in &base_pin.entities {
            let head_key = base_to_head.get(base_key).or_else(|| {
                after_graph
                    .entities
                    .contains_key(base_key)
                    .then_some(base_key)
            });
            let display_key = head_key.cloned().unwrap_or_else(|| base_key.clone());
            let head_pinned_entry =
                head_key.and_then(|hk| head_pin.and_then(|l| l.entities.get(hk)));

            let head_check_refs: &[VerifierRef] =
                head_key.map_or(&[], |hk| after_graph.verifier_refs(hk));
            let head_resolved_check_syms: Vec<_> = head_check_refs
                .iter()
                .filter_map(|c| match c {
                    VerifierRef::Symbol(sym) => {
                        match after_bound.resolve_verification_symbol(sym).0 {
                            AnchorResolution::Unique(span) => Some(span),
                            _ => None,
                        }
                    }
                    _ => None,
                })
                .collect();

            let anchors: Vec<_> = after_graph
                .symbol_refs(&display_key)
                .into_iter()
                .filter_map(
                    |sym| match after_bound.resolve_symbol_for(&display_key, sym).0 {
                        AnchorResolution::Unique(span) => Some(span),
                        _ => None,
                    },
                )
                .collect();
            for (name, saved) in &base_entry.signatures {
                let Some(span) = matched_symbol(&anchors, name, &saved.file) else {
                    if after_graph
                        .symbol_refs(&display_key)
                        .into_iter()
                        .any(|sym| symbol_ref_matches_canonical(sym, name, &saved.file))
                    {
                        out.groups.signatures.record(
                            (
                                Diagnostic::new(
                                    Rule::DriftSignatureChanged,
                                    format!("anchored symbol {name} is missing or unresolved"),
                                )
                                .with_entity(display_key.clone())
                                .with_loc(Some(SourceLoc {
                                    file: saved.file.clone().into(),
                                    line: 1,
                                })),
                                name.clone(),
                            ),
                            &mut out.findings,
                        );
                    } else {
                        out.pinned_changes.push(PinnedChange {
                            kind: PinnedChangeKind::Signature,
                            status: PinnedChangeStatus::RemovedOrRepointed,
                            entity: display_key.clone(),
                            target: name.clone(),
                            file: Some(saved.file.clone()),
                            detail: format!("signature of {name} removed or repointed"),
                        });
                    }
                    continue;
                };
                if PinEntry::signature_for_scheme(span, base_pin.scheme).1 != *saved {
                    let change =
                        SemanticChange::Signature(SignatureChange::new(span, &display_key));
                    SemanticChanges::single(change).apply_diff_policy(
                        self.base,
                        after_graph,
                        head_pin,
                        out,
                    );
                }
            }

            // Base-pinned verifier symbols.
            for (base_canonical, base_sym) in &base_entry.verifier_symbols {
                let matched_span =
                    matched_symbol(&head_resolved_check_syms, base_canonical, &base_sym.file);

                if let Some(span) = matched_span {
                    let (live_canonical, live_pinned) =
                        PinEntry::symbol_for_scheme(span, base_pin.scheme);
                    if live_pinned == *base_sym {
                        // Unchanged or clean restoration to the base pin fingerprint.
                        continue;
                    }
                    let head_pinned_sym = head_pinned_entry.and_then(|e| {
                        find_pinned_symbol(&e.verifier_symbols, &live_canonical, span)
                            .map(|(_, sym)| sym)
                            .or_else(|| e.verifier_symbols.get(base_canonical))
                    });
                    let verified_repin =
                        head_pin.zip(head_pinned_sym).is_some_and(|(pin, saved)| {
                            if pin.scheme == CURRENT_PIN_SCHEME {
                                *saved == PinEntry::symbol(span).1
                            } else {
                                pin.scheme == base_pin.scheme && *saved == live_pinned
                            }
                        });
                    if verified_repin {
                        out.pinned_changes.push(PinnedChange {
                        kind: PinnedChangeKind::VerifierSymbol,
                        status: PinnedChangeStatus::Repinned,
                        entity: display_key.clone(),
                        target: live_canonical.clone(),
                        file: Some(live_pinned.file.clone()),
                        detail: format!(
                            "bound verifier `{live_canonical}` modified and repinned in `{PINS_REL_PATH}`"
                        ),
                    });
                    } else {
                        out.findings.push(
                        Diagnostic::with_severity(
                            Severity::Error,
                            Rule::DriftVerifierModified,
                            format!(
                                "verifier `{base_canonical}` for {display_key} modified in `{}` without a matching repin in `{PINS_REL_PATH}`",
                                span.file
                            ),
                        )
                        .with_entity(display_key.clone())
                        .with_loc(Some(SourceLoc {
                            file: PathBuf::from(span.file.as_str()),
                            line: span.start_line() as u64,
                        })),
                    );
                    }
                    continue;
                }

                let still_bound_in_head = head_check_refs.iter().any(|c| {
                    matches!(
                        c,
                        VerifierRef::Symbol(sym)
                            if symbol_ref_matches_canonical(sym, base_canonical, &base_sym.file)
                    )
                });
                if still_bound_in_head {
                    out.findings.push(
                    Diagnostic::with_severity(
                        Severity::Error,
                        Rule::DriftVerifierModified,
                        format!(
                            "verifier `{base_canonical}` for {display_key} is missing or unresolved vs base `{PINS_REL_PATH}` (was in `{}`)",
                            base_sym.file
                        ),
                    )
                    .with_entity(display_key.clone())
                    .with_loc(Some(SourceLoc {
                        file: PathBuf::from(&base_sym.file),
                        line: 1,
                    })),
                );
                } else {
                    let reason = if head_key.is_none() {
                        format!(
                            "entity `{base_key}` removed; base verifier `{base_canonical}` no longer bound"
                        )
                    } else {
                        format!(
                            "base verifier `{base_canonical}` removed or repointed on `{display_key}`"
                        )
                    };
                    out.pinned_changes.push(PinnedChange {
                        kind: PinnedChangeKind::VerifierSymbol,
                        status: PinnedChangeStatus::RemovedOrRepointed,
                        entity: display_key.clone(),
                        target: base_canonical.clone(),
                        file: Some(base_sym.file.clone()),
                        detail: reason,
                    });
                }
            }

            // 2. Base-pinned verifier files.
            for (rel_path, base_file) in &base_entry.verifier_files {
                let still_bound = head_check_refs
                    .iter()
                    .any(|c| matches!(c, VerifierRef::File(f) if f.path == *rel_path));
                if !still_bound {
                    let reason = if head_key.is_none() {
                        format!(
                            "entity `{base_key}` removed; base verifier file `{rel_path}` no longer bound"
                        )
                    } else {
                        format!(
                            "base verifier file `{rel_path}` removed or repointed on `{display_key}`"
                        )
                    };
                    out.pinned_changes.push(PinnedChange {
                        kind: PinnedChangeKind::VerifierFile,
                        status: PinnedChangeStatus::RemovedOrRepointed,
                        entity: display_key.clone(),
                        target: rel_path.clone(),
                        file: Some(rel_path.clone()),
                        detail: reason,
                    });
                    continue;
                }

                let live_hash =
                    target_pin(after_bound, git, head, rel_path)?.map(|file| file.content_hash);
                if live_hash.as_deref() == Some(base_file.content_hash.as_str()) {
                    continue;
                }
                let head_pinned_file =
                    head_pinned_entry.and_then(|e| e.verifier_files.get(rel_path));
                let verified_repin = live_hash.as_deref().is_some_and(|lh| {
                    head_pinned_file
                        .is_some_and(|hf| hf != base_file && hf.content_hash.as_str() == lh)
                });
                if verified_repin {
                    out.pinned_changes.push(PinnedChange {
                    kind: PinnedChangeKind::VerifierFile,
                    status: PinnedChangeStatus::Repinned,
                    entity: display_key.clone(),
                    target: rel_path.clone(),
                    file: Some(rel_path.clone()),
                    detail: format!(
                        "bound verifier file `{rel_path}` modified and repinned in `{PINS_REL_PATH}`"
                    ),
                });
                } else {
                    out.findings.push(
                    Diagnostic::with_severity(
                        Severity::Error,
                        Rule::DriftVerifierModified,
                        format!(
                            "verifier file `{rel_path}` for {display_key} modified without a matching repin in `{PINS_REL_PATH}`"
                        ),
                    )
                    .with_entity(display_key.clone())
                    .with_loc(Some(SourceLoc {
                        file: PathBuf::from(rel_path),
                        line: 1,
                    })),
                );
                }
            }

            // 3. Base-pinned `@ael-label` sections.
            for (tag, base_label) in &base_entry.labels {
                let head_has_label = head_key
                    .is_some_and(|hk| after_graph.label_refs(hk).iter().any(|lr| lr.tag == *tag));
                if !head_has_label {
                    let reason = if head_key.is_none() {
                        format!(
                            "entity `{base_key}` removed; base label `@ael-label {tag}` no longer bound"
                        )
                    } else {
                        format!(
                            "base label `@ael-label {tag}` removed or repointed on `{display_key}`"
                        )
                    };
                    out.pinned_changes.push(PinnedChange {
                        kind: PinnedChangeKind::Label,
                        status: PinnedChangeStatus::RemovedOrRepointed,
                        entity: display_key.clone(),
                        target: tag.clone(),
                        file: None,
                        detail: reason,
                    });
                    continue;
                }

                let hk = head_key.expect("head_has_label implies head_key is Some");
                covered_head_labels.insert(LabelKey::new(hk.clone(), tag.clone()));

                let scoped = after_bound.verifier_scoped_files(hk);
                let all_live = after_bound.index().resolve_label(&scoped, tag);
                let matches_live = |label: &ael_model::PinnedLabel| {
                    if label.scope_hashes.is_empty()
                        && all_live.iter().any(|l| l.scope_hash.is_some())
                    {
                        return false;
                    }
                    let diff = diff_label_scope_hashes(
                        label.scope_hashes.iter().map(String::as_str),
                        &all_live,
                    );
                    diff.modified.is_empty() && !diff.has_missing_occurrences
                };
                if matches_live(base_label) {
                    continue;
                }

                let verified_repin = !all_live.is_empty()
                    && head_pinned_entry
                        .and_then(|e| e.labels.get(tag))
                        .is_some_and(matches_live);

                if verified_repin {
                    out.pinned_changes.push(PinnedChange {
                        kind: PinnedChangeKind::Label,
                        status: PinnedChangeStatus::Repinned,
                        entity: display_key.clone(),
                        target: tag.clone(),
                        file: all_live.first().map(|l| l.file.as_str().to_string()),
                        detail: format!(
                            "label `@ael-label {tag}` modified and repinned in `{PINS_REL_PATH}`"
                        ),
                    });
                } else {
                    let loc = all_live
                        .iter()
                        .find(|l| l.scope_hash.is_none())
                        .or_else(|| all_live.first())
                        .map(|l| SourceLoc {
                            file: PathBuf::from(l.file.as_str()),
                            line: l.line as u64,
                        })
                        .or_else(|| after_graph.entities.get(hk).and_then(|e| e.loc.clone()));
                    out.findings.push(
                    Diagnostic::with_severity(
                        Severity::Error,
                        Rule::DriftLabelModified,
                        format!(
                            "labeled critical section `@ael-label {tag}` for {display_key} modified vs base `{PINS_REL_PATH}` without a matching repin"
                        ),
                    )
                    .with_entity(display_key.clone())
                    .with_loc(loc),
                );
                }
            }
        }

        Ok(covered_head_labels)
    }
}

pub(crate) struct RevisionPins {
    base: Option<Pinfile>,
    head: Option<Pinfile>,
}

impl RevisionPins {
    pub(crate) fn migration(&self) -> Option<(&Pinfile, &Pinfile)> {
        self.base
            .as_ref()
            .zip(self.head.as_ref())
            .filter(|(base, head)| base.scheme != head.scheme)
    }
}

impl GitRepo<'_> {
    pub(crate) fn read_diff_pins(&self, base: &GitRev, head: &DiffTarget) -> Result<RevisionPins> {
        // Only malformed historical JSON is absent evidence. An unreadable object or
        // unsupported schema must abort the comparison even if no source changed.
        let base = match self.read_revision_pins(base) {
            Err(err) if crate::spec_fs::is_corrupt_json(&err) => None,
            result => result?,
        };
        let head = match head {
            DiffTarget::Revision(rev) => self.read_revision_pins(rev),
            DiffTarget::Worktree => SpecDir::new(self.root()).read_pins(),
        }?;
        Ok(RevisionPins { base, head })
    }
}

fn target_pin(
    bound: &BoundWorkspace<'_>,
    git: GitRepo<'_>,
    target: &DiffTarget,
    path: &str,
) -> Result<Option<PinnedFile>> {
    Ok(match target {
        DiffTarget::Revision(rev) => git.read_revision_file(rev, path)?.map(|bytes| PinnedFile {
            content_hash: blake3_hex(&bytes),
        }),
        DiffTarget::Worktree => bound.pin_file_entry(path),
    })
}

fn matches_projection(
    bound: &BoundWorkspace<'_>,
    git: GitRepo<'_>,
    target: &DiffTarget,
    pin: &Pinfile,
) -> Result<bool> {
    Ok(bound
        .project_pins(pin.scheme, |_, path| target_pin(bound, git, target, path))?
        .matches(pin))
}

/// Base protection covers every pre-existing target. Migration also reviews newly bound evidence.
fn review_migration(base: &Pinfile, head: &Pinfile, changes: &mut Vec<PinnedChange>) {
    let old: BTreeSet<_> = pin_targets(base).collect();
    for (entity, kind, target) in pin_targets(head).filter(|key| !old.contains(key)) {
        let file = [head, base].into_iter().find_map(|pin| {
            let entry = pin.entities.get(entity)?;
            match kind {
                PinnedChangeKind::Signature => Some(entry.signatures.get(target)?.file.clone()),
                PinnedChangeKind::VerifierSymbol => {
                    Some(entry.verifier_symbols.get(target)?.file.clone())
                }
                PinnedChangeKind::VerifierFile => Some(target.to_owned()),
                PinnedChangeKind::Label => None,
            }
        });
        changes.push(PinnedChange {
            kind,
            status: PinnedChangeStatus::Repinned,
            entity: entity.clone(),
            target: target.to_owned(),
            file,
            detail: format!("{} `{target}` added during pin migration", kind.noun()),
        });
    }
}

impl CodeDriftComparer<'_> {
    /// Inspect changed source and symbol ownership between Git revisions or against the working
    /// tree, building `before` and `after` [`SymbolIndex`] snapshots automatically.
    ///
    /// # Errors
    /// Returns an error if Git cannot read the requested comparison.
    pub fn check_drift(
        repo_root: &Path,
        graph: &Graph,
        custom_ignore: &[String],
        requested_base: &GitRev,
        requested_head: &DiffTarget,
    ) -> Result<Vec<Diagnostic>> {
        let config =
            ael_langs::builtins().config_from_ignore_filter(effective_ignore_filter(custom_ignore));
        Self::check_drift_with_config(repo_root, graph, &config, requested_base, requested_head)
    }

    /// Check drift under one graph and index configuration for both snapshots.
    /// Use [`crate::Engine::diff`] for distinct revision manifests and repin review.
    ///
    /// # Errors
    /// Returns an error if Git or pin evidence cannot be read.
    pub fn check_drift_with_config(
        repo_root: &Path,
        graph: &Graph,
        config: &IndexConfig,
        requested_base: &GitRev,
        requested_head: &DiffTarget,
    ) -> Result<Vec<Diagnostic>> {
        let checkout = repo_root
            .canonicalize()
            .context("resolving checkout root")?;
        let repo_root = checkout.as_path();
        let git = GitRepo::new(repo_root);
        let base = GitRev::from_resolved_oid(git.resolve_rev(requested_base)?);
        let head = match requested_head {
            DiffTarget::Revision(rev) => {
                DiffTarget::Revision(GitRev::from_resolved_oid(git.resolve_rev(rev)?))
            }
            DiffTarget::Worktree => DiffTarget::Worktree,
        };
        let cache = LoweringCache::default();
        let before = git.index_revision_with_cache(config, base.as_str(), &cache)?;
        let before_bound = git.bind_revision(graph, &before, &base)?;
        let after;
        let after_bound = match &head {
            DiffTarget::Revision(rev) => {
                after = git.index_revision_with_cache(config, rev.as_str(), &cache)?;
                git.bind_revision(graph, &after, rev)?
            }
            DiffTarget::Worktree => {
                let snapshot;
                (after, snapshot) =
                    crate::git::retry_worktree(|| git.index_snapshot(config, &cache, Some(graph)))?;
                BoundWorkspace::for_worktree(repo_root, graph, &after, snapshot)
            }
        };
        let mut result = CodeDriftComparer::for_revisions(
            repo_root,
            &base,
            &before_bound,
            &after_bound,
            git.read_diff_pins(&base, &head)?,
            &before,
        )
        .diff_revisions_detailed(graph, &config.ignore, &head)?
        .finish(&before_bound, &after_bound, config)?;
        result.groups.dedup(graph, &mut result.findings);
        Ok(result.findings)
    }

    /// Reconstruct the trusted tree with its original production tier.
    fn migration_projection(
        &self,
        before_graph: &Graph,
        trusted_index: &SymbolIndex,
        head: &DiffTarget,
        base: &Pinfile,
        next: &Pinfile,
    ) -> Result<Option<Pinfile>> {
        let git = GitRepo::new(self.repo_root);
        let trusted = BoundWorkspace::in_memory(before_graph, trusted_index);
        let revision = DiffTarget::Revision(self.base.clone());
        Ok((next.scheme == CURRENT_PIN_SCHEME
            && matches_projection(&trusted, git, &revision, base)?
            && matches_projection(self.after, git, head, next)?)
        .then(|| trusted.reproject_pins(base, CURRENT_PIN_SCHEME)))
    }

    /// Compare two pre-bound revisions (`self.before_bound` at `self.base` vs `self.after` at
    /// `head`) and return all code-drift diagnostics plus base-protected pinned changes.
    pub(crate) fn diff_revisions_detailed(
        &self,
        before_graph: &Graph,
        ignore: &IgnoreFilter,
        head: &DiffTarget,
    ) -> Result<DiffDriftResult> {
        let git = GitRepo::new(self.repo_root);
        let mut result = DiffDriftResult::default();

        // Bindings can move or disappear without changing a production source file.
        let DriftMode::Revisions {
            before: before_bound,
            pins,
            trusted_index,
        } = &self.mode
        else {
            unreachable!("revision diff requires two bound revisions")
        };
        let head_pin = pins.head.as_ref();
        let projection = if let Some((base, next)) = pins.migration() {
            let projected =
                self.migration_projection(before_graph, trusted_index, head, base, next)?;
            match &projected {
                Some(pin) if pin != next => review_migration(pin, next, &mut result.pinned_changes),
                Some(_) => {}
                None => result.findings.push(Diagnostic::new(
                    Rule::PinInvalid,
                    "cannot verify pin migration against the trusted base and live head; review the pinfile",
                )),
            }
            projected
        } else {
            None
        };
        let base_pin = projection.as_ref().or(pins.base.as_ref());
        let covered_head_labels = if let Some(base_pin) = base_pin {
            self.evaluate_base_pinned_items(head, before_graph, base_pin, head_pin, &mut result)?
        } else {
            BTreeSet::new()
        };

        let evidence =
            ChangeEvidence::for_revisions(git, self.base, before_bound, self.after, ignore, head)?;
        evidence
            .semantic_changes(&covered_head_labels)
            .apply_diff_policy(evidence.base, self.after.graph(), head_pin, &mut result);
        // The base projection and changed lines can identify the same signature.
        let mut signatures = BTreeSet::new();
        result.pinned_changes.retain(|change| {
            change.kind != PinnedChangeKind::Signature
                || signatures.insert((change.entity.clone(), change.target.clone()))
        });
        result.changed_files = evidence.changed_files.raw;
        Ok(result)
    }
}

impl GitRepo<'_> {
    pub(crate) fn bind_revision<'a>(
        &self,
        graph: &'a Graph,
        index: &'a SymbolIndex,
        rev: &GitRev,
    ) -> Result<BoundWorkspace<'a>> {
        let files = self.revision_source(rev)?.repo_files()?;
        Ok(BoundWorkspace::for_revision_snapshot(graph, index, files))
    }
}

impl<'a> BoundWorkspace<'a> {
    pub(crate) fn touched_invariants_for_lines(
        &self,
        file: &str,
        lines: &BTreeSet<usize>,
        out: &mut BTreeMap<&'a EntityKey, InvariantProvenance>,
    ) {
        let graph = self.graph();
        let spans = self.index().file(file);
        for span in symbols_touching_lines(spans, lines) {
            let is_decl = span.as_decl().is_some();
            let symbol = is_decl.then(|| span.canonical_name().into_owned());
            let line = if is_decl {
                span.start_line()
            } else {
                lines.iter().next().copied().unwrap_or(span.start_line())
            };
            let loc = SourceLoc {
                file: PathBuf::from(file),
                line: line as u64,
            };
            for owner in self.owners(span) {
                let component_without_owns = self
                    .component(owner)
                    .filter(|key| *key != owner && graph.owned_globs(key).is_empty());
                let entities = std::iter::once(owner).chain(component_without_owns);
                for dst in entities
                    .flat_map(|key| graph.outgoing(key))
                    .filter(|edge| matches!(edge.rel, EdgeRel::Preserves | EdgeRel::Sanitizes))
                    .map(|edge| &edge.dst)
                {
                    out.entry(dst)
                        .or_default()
                        .record(file, symbol.clone(), is_decl, loc.clone());
                }
            }
        }
    }
}
