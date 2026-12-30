//! Git-backed code drift and base-protected pin analysis across two revisions or against
//! the working tree.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub use ael_ast::signature_compat::{CompatClass, SignatureCompat as PinnedChangeCompat};
use ael_ast::{IgnoreFilter, IndexConfig, SymbolKind, SymbolSpan, symbols_touching_lines};
use ael_model::{
    CURRENT_PIN_SCHEME, Diagnostic, EdgeRel, EntityKey, Graph, Pinfile, PinnedFile, Rule, Severity,
    SourceLoc, SymbolRef, VerifierRef,
};
use anyhow::Result;
use itertools::Itertools as _;
use serde::{Deserialize, Serialize};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::drift::pin::{
    PinnedInFile, SignaturePinDiff, VerifierFilePinDiff, VerifierSymbolPinDiff, ast_pin_scheme,
    diff_pinned_file, diff_pinned_signature, diff_pinned_verifier_symbol, find_bound_pin, pin_file,
    pin_targets, symbol_pin_key,
};
use crate::drift::pipeline::{ChangeEvidence, SemanticChange, SemanticChanges, SignatureChange};
use crate::drift::workspace::{CodeDriftComparer, DriftMode, ForbiddenImports};
use crate::git::{DiffTarget, GitRepo, GitRev};
use crate::spec_fs::{PINS_REL_PATH, SpecDir};

/// Kind of pinned item (signature or verifier) tracked across revisions.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PinnedChangeKind {
    Signature,
    VerifierSymbol,
    VerifierFile,
}

impl PinnedChangeKind {
    pub(crate) const fn noun(self) -> &'static str {
        match self {
            Self::Signature => "signature of",
            Self::VerifierSymbol => "verifier symbol",
            Self::VerifierFile => "verifier file",
        }
    }
}

/// Classification of an advisory pinned change (`review required`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PinnedChangeStatus {
    /// The item changed and was repinned in `.ael/ael.pins` to match the live head source.
    Repinned,
    /// A base-pinned verifier binding was removed or repointed in `.ael/`.
    RemovedOrRepointed,
}

/// Advisory change to a pinned signature or verifier surfaced in `ael diff`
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
    /// How a repinned signature change affects callers, when its language can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compat: Option<PinnedChangeCompat>,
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
        let assets = after.tracked_asset_files(&config.track_assets, &config.exclude)?;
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

fn signature_key(span: &SymbolSpan) -> Option<(SymbolKey, &[u8; 32])> {
    if !span.is_production() {
        return None;
    }
    let scheme = ast_pin_scheme(CURRENT_PIN_SCHEME)?;
    let sig = span
        .signature_hashes()
        .and_then(|h| h.for_scheme(scheme))
        .map(blake3::Hash::as_bytes)?;
    let key = SymbolKey {
        kind: span.kind(),
        canonical: span.canonical_name().into_owned(),
    };
    Some((key, sig))
}

/// A span whose signature differs from the base, paired with the span it replaced when that is
/// unambiguous.
pub(crate) struct ChangedSignature<'a> {
    pub(crate) span: &'a SymbolSpan,
    /// The base span whose signature `span` replaced. `None` when the key gained or lost more
    /// than one signature, as with overloads, so no single predecessor can be named.
    pub(crate) before: Option<&'a SymbolSpan>,
    pub(crate) key: SymbolKey,
}

/// Return spans in `new_spans` whose own signature count increased relative to `old_spans`
/// for a `(SymbolKind, canonical_name)` key that also lost at least one prior signature.
pub(crate) fn changed_signature_spans<'a>(
    old_spans: &'a [SymbolSpan],
    new_spans: &'a [SymbolSpan],
) -> Vec<ChangedSignature<'a>> {
    let old = signatures(old_spans);
    let new = signatures(new_spans);
    let has_unmatched = |a: &SignatureCounts<'_>, b: &SignatureCounts<'_>| {
        a.iter()
            .any(|(signature, count)| *count > b.get(signature).copied().unwrap_or(0))
    };

    let mut out = Vec::new();
    for span in new_spans {
        let Some((key, sig)) = signature_key(span) else {
            continue;
        };
        if let Some(before) = old.get(&key)
            && let Some(after) = new.get(&key)
            && has_unmatched(before, after)
            && after.get(sig).copied().unwrap_or(0) > before.get(sig).copied().unwrap_or(0)
        {
            out.push(ChangedSignature {
                span,
                before: replaced_span(old_spans, &key, before, after),
                key,
            });
        }
    }
    out
}

/// The single base span whose signature the new spans no longer carry, when exactly one
/// signature was lost and exactly one gained.
fn replaced_span<'a>(
    old_spans: &'a [SymbolSpan],
    key: &SymbolKey,
    before: &SignatureCounts<'_>,
    after: &SignatureCounts<'_>,
) -> Option<&'a SymbolSpan> {
    let surplus = |a: &SignatureCounts<'_>, b: &SignatureCounts<'_>| {
        a.iter()
            .map(|(signature, count)| count.saturating_sub(b.get(signature).copied().unwrap_or(0)))
            .sum::<usize>()
    };
    if surplus(before, after) != 1 || surplus(after, before) != 1 {
        return None;
    }
    let (&lost, _) = before
        .iter()
        .find(|(signature, count)| **count > after.get(**signature).copied().unwrap_or(0))?;
    old_spans.iter().find(|span| {
        signature_key(span)
            .is_some_and(|(candidate, signature)| candidate == *key && signature == lost)
    })
}

fn signatures(spans: &[SymbolSpan]) -> Signatures<'_> {
    let mut signatures = Signatures::new();
    for span in spans {
        if let Some((key, signature)) = signature_key(span) {
            *signatures
                .entry(key)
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

enum PinBinding<'a> {
    Live {
        span: &'a SymbolSpan,
        replaced: bool,
    },
    Missing,
    Removed,
}

// Match both code and verifiers by identity before considering a retained short
// binding. A rename needs a fresh pin, not one borrowed from a surviving declaration.
fn match_bindings<'a, 'p, V: PinnedInFile>(
    base: &'p BTreeMap<String, V>,
    names: &'p BTreeMap<String, String>,
    head: Option<&BTreeMap<String, V>>,
    bindings: impl Iterator<Item = (&'a SymbolRef, Option<&'a SymbolSpan>)>,
    before: impl Fn(&SymbolRef) -> AnchorResolution<'a>,
    original_pin: impl Fn(&SymbolSpan) -> Option<&'p String>,
    was_bound: impl Fn(&SymbolRef) -> bool,
) -> impl Iterator<Item = (&'p String, &'p V, PinBinding<'a>)> {
    let bindings: Vec<_> = bindings.collect();
    let live: BTreeMap<_, _> = bindings
        .iter()
        .filter_map(|(_, span)| span.map(|s| (symbol_pin_key(s), s)))
        .collect();
    let mut replacements = BTreeSet::new();
    base.iter().map(move |(key, saved)| {
        let bound_pin = |span| find_bound_pin(base, span, live.values().copied());
        let matched = live.get(key.as_str()).copied().or_else(|| {
            live.values()
                .copied()
                .filter(|span| bound_pin(span).is_some_and(|(name, _)| name == key))
                .exactly_one()
                .ok()
        });
        if let Some(span) = matched {
            return (
                key,
                saved,
                PinBinding::Live {
                    span,
                    replaced: false,
                },
            );
        }
        let repinned = |span: &SymbolSpan| {
            head.is_some_and(|pins| {
                !pins.contains_key(key) && pins.contains_key(symbol_pin_key(span).as_ref())
            })
        };
        let mut retained = false;
        let replacement = bindings
            .iter()
            .filter_map(|(sym, resolution)| {
                // Even the base declaration can have moved or changed modules since its last pin.
                let previous = match before(sym) {
                    AnchorResolution::Unique(span) => original_pin(span),
                    _ => None,
                }
                .or_else(|| names.get(&sym.name));
                if !previous.map_or_else(
                    || saved.source_symbol(key).is_none() && sym.matches_canonical(key),
                    |p| p == key,
                ) {
                    return None;
                }
                // A shortened binding can now select a survivor that has its own pin.
                // Resolving a new spelling in the base doesn't make it a retained binding.
                if let Some(span) = resolution
                    && (bound_pin(span).is_some_and(|(other, _)| other != key)
                        || replacements.contains(&symbol_pin_key(span)))
                    && (previous.is_none() || repinned(span) || !was_bound(sym))
                {
                    return None;
                }
                retained = true;
                *resolution
            })
            .unique_by(|span| symbol_pin_key(span))
            .exactly_one()
            .ok();
        let binding = if !retained {
            PinBinding::Removed
        } else if let Some(span) = replacement
            && repinned(span)
            && bound_pin(span).is_none()
            && replacements.insert(symbol_pin_key(span))
        {
            PinBinding::Live {
                span,
                replaced: true,
            }
        } else {
            PinBinding::Missing
        };
        (key, saved, binding)
    })
}
struct BaseEntityReview<'a> {
    comparer: &'a CodeDriftComparer<'a>,
    before: &'a BoundWorkspace<'a>,
    head: &'a DiffTarget,
    git: GitRepo<'a>,
    base_key: &'a EntityKey,
    head_key: Option<&'a EntityKey>,
    display_key: EntityKey,
    base_entry: &'a ael_model::PinnedEntity,
    head_pinned_entry: Option<&'a ael_model::PinnedEntity>,
    base_scheme: u32,
    head_pin: Option<&'a Pinfile>,
    head_check_refs: &'a [VerifierRef],
}

impl<'a> BaseEntityReview<'a> {
    fn removed_detail(&self, item: &str) -> String {
        if self.head_key.is_none() {
            format!("entity `{}` removed; {item} no longer bound", self.base_key)
        } else {
            format!("{item} removed or repointed on `{}`", self.display_key)
        }
    }

    fn push_change(
        &self,
        out: &mut DiffDriftResult,
        kind: PinnedChangeKind,
        status: PinnedChangeStatus,
        target: &str,
        file: Option<String>,
        detail: String,
    ) {
        out.pinned_changes.push(PinnedChange {
            kind,
            status,
            entity: self.display_key.clone(),
            target: target.to_owned(),
            file,
            detail,
            compat: None,
        });
    }

    fn push_error(
        &self,
        out: &mut DiffDriftResult,
        rule: Rule,
        message: String,
        loc: Option<SourceLoc>,
    ) {
        out.findings.push(
            Diagnostic::with_severity(Severity::Error, rule, message)
                .with_entity(self.display_key.clone())
                .with_loc(loc),
        );
    }

    /// The base declaration a pinned signature was taken from, when exactly one matches.
    fn base_span(&self, name: &str, file: &str, after: &SymbolSpan) -> Option<&'a SymbolSpan> {
        self.before
            .index()
            .file(file)
            .iter()
            .filter(|span| span.kind() == after.kind() && symbol_pin_key(span) == name)
            .exactly_one()
            .ok()
    }

    fn check_signatures(&self, out: &mut DiffDriftResult) {
        let after_bound = self.comparer.after;
        for (name, saved, binding) in match_bindings(
            &self.base_entry.signatures,
            &self.base_entry.signature_bindings,
            self.head_pinned_entry.map(|e| &e.signatures),
            after_bound.signature_bindings(&self.display_key),
            |sym| self.before.resolve_symbol_for(self.base_key, sym).0,
            |span| {
                self.before
                    .pinned_signature(self.base_key, &self.base_entry.signatures, span)
                    .map(|(key, _)| key)
            },
            |sym| {
                self.before
                    .signature_bindings(self.base_key)
                    .any(|(old, _)| old.name == sym.name)
            },
        ) {
            let PinBinding::Live { span, replaced } = binding else {
                if matches!(binding, PinBinding::Missing) {
                    out.groups.signatures.record(
                        (
                            Diagnostic::new(
                                Rule::DriftSignatureChanged,
                                format!("anchored symbol {name} is missing or unresolved"),
                            )
                            .with_entity(self.display_key.clone())
                            .with_loc(Some(SourceLoc {
                                file: saved.file.clone().into(),
                                line: 1,
                            })),
                            name.clone(),
                        ),
                        &mut out.findings,
                    );
                } else {
                    self.push_change(
                        out,
                        PinnedChangeKind::Signature,
                        PinnedChangeStatus::RemovedOrRepointed,
                        name,
                        Some(saved.file.clone()),
                        format!("signature of {name} removed or repointed"),
                    );
                }
                continue;
            };
            if replaced
                || !matches!(
                    diff_pinned_signature(self.base_scheme, saved, span),
                    SignaturePinDiff::Match
                )
            {
                let before = saved.signature_text.as_deref().or_else(|| {
                    self.base_span(name, &saved.file, span)
                        .and_then(SymbolSpan::signature)
                });
                let compat = before
                    .and_then(|before| after_bound.index().classify_signature_from(before, span));
                let change = SemanticChange::Signature(SignatureChange::new(
                    span,
                    &self.display_key,
                    compat,
                ));
                SemanticChanges::single(change).apply_diff_policy(
                    self.comparer.base,
                    after_bound,
                    self.head_pin,
                    out,
                );
            }
        }
    }

    fn check_verifier_symbols(&self, out: &mut DiffDriftResult) {
        let bindings = self
            .comparer
            .after
            .verifier_bindings(&self.display_key)
            .filter_map(|(c, span)| match c {
                VerifierRef::Symbol(sym) => Some((sym, span)),
                _ => None,
            });
        for (base_canonical, base_sym, binding) in match_bindings(
            &self.base_entry.verifier_symbols,
            &self.base_entry.verifier_bindings,
            self.head_pinned_entry.map(|e| &e.verifier_symbols),
            bindings,
            |sym| self.before.resolve_verification_symbol(sym).0,
            |span| {
                self.before
                    .pinned_verifier(self.base_key, &self.base_entry.verifier_symbols, span)
                    .map(|(key, _)| key)
            },
            |sym| {
                self.before
                    .verifier_bindings(self.base_key)
                    .any(|(old, _)| matches!(old, VerifierRef::Symbol(old) if old.name == sym.name))
            },
        ) {
            if let PinBinding::Live { span, replaced } = binding {
                if !replaced
                    && matches!(
                        diff_pinned_verifier_symbol(self.base_scheme, base_sym, span),
                        VerifierSymbolPinDiff::Match | VerifierSymbolPinDiff::UnverifiableBody
                    )
                {
                    // Unchanged or clean restoration to the base pin fingerprint.
                    continue;
                }
                let live_canonical = span.canonical_name();
                let head_pinned_sym = self
                    .head_pinned_entry
                    .and_then(|e| e.verifier_symbols.get(symbol_pin_key(span).as_ref()));
                let verified_repin =
                    self.head_pin
                        .zip(head_pinned_sym)
                        .is_some_and(|(pin, saved)| {
                            (pin.scheme == CURRENT_PIN_SCHEME || pin.scheme == self.base_scheme)
                                && matches!(
                                    diff_pinned_verifier_symbol(pin.scheme, saved, span),
                                    VerifierSymbolPinDiff::Match
                                        | VerifierSymbolPinDiff::UnverifiableBody
                                )
                        });
                if verified_repin {
                    self.push_change(
                        out,
                        PinnedChangeKind::VerifierSymbol,
                        PinnedChangeStatus::Repinned,
                        live_canonical.as_ref(),
                        Some(span.file.as_str().to_owned()),
                        format!(
                            "bound verifier `{live_canonical}` modified and repinned in `{PINS_REL_PATH}`"
                        ),
                    );
                } else {
                    self.push_error(
                        out,
                        Rule::DriftVerifierModified,
                        format!(
                            "verifier `{base_canonical}` for {} modified in `{}` without a matching repin in `{PINS_REL_PATH}`",
                            self.display_key, span.file
                        ),
                        Some(SourceLoc {
                            file: PathBuf::from(span.file.as_str()),
                            line: span.start_line() as u64,
                        }),
                    );
                }
                continue;
            }

            if matches!(binding, PinBinding::Missing) {
                self.push_error(
                    out,
                    Rule::DriftVerifierModified,
                    format!(
                        "verifier `{base_canonical}` for {} is missing or unresolved vs base `{PINS_REL_PATH}` (was in `{}`)",
                        self.display_key, base_sym.file
                    ),
                    Some(SourceLoc {
                        file: PathBuf::from(&base_sym.file),
                        line: 1,
                    }),
                );
            } else {
                self.push_change(
                    out,
                    PinnedChangeKind::VerifierSymbol,
                    PinnedChangeStatus::RemovedOrRepointed,
                    base_canonical,
                    Some(base_sym.file.clone()),
                    self.removed_detail(&format!("base verifier `{base_canonical}`")),
                );
            }
        }
    }

    fn check_verifier_files(&self, out: &mut DiffDriftResult) -> Result<()> {
        for (rel_path, base_file) in &self.base_entry.verifier_files {
            let still_bound = self
                .head_check_refs
                .iter()
                .any(|c| matches!(c, VerifierRef::File(f) if f.path == *rel_path));
            if !still_bound {
                self.push_change(
                    out,
                    PinnedChangeKind::VerifierFile,
                    PinnedChangeStatus::RemovedOrRepointed,
                    rel_path,
                    Some(rel_path.clone()),
                    self.removed_detail(&format!("base verifier file `{rel_path}`")),
                );
                continue;
            }

            let live_hash = target_pin(self.comparer.after, self.git, self.head, rel_path)?
                .map(|file| file.content_hash);
            if diff_pinned_file(base_file, live_hash.as_deref()) == VerifierFilePinDiff::Match {
                continue;
            }
            let verified_repin = self
                .head_pinned_entry
                .and_then(|e| e.verifier_files.get(rel_path))
                .is_some_and(|hf| {
                    hf != base_file
                        && diff_pinned_file(hf, live_hash.as_deref()) == VerifierFilePinDiff::Match
                });
            if verified_repin {
                self.push_change(
                    out,
                    PinnedChangeKind::VerifierFile,
                    PinnedChangeStatus::Repinned,
                    rel_path,
                    Some(rel_path.clone()),
                    format!(
                        "bound verifier file `{rel_path}` modified and repinned in `{PINS_REL_PATH}`"
                    ),
                );
            } else {
                self.push_error(
                    out,
                    Rule::DriftVerifierModified,
                    format!(
                        "verifier file `{rel_path}` for {} modified without a matching repin in `{PINS_REL_PATH}`",
                        self.display_key
                    ),
                    Some(SourceLoc {
                        file: PathBuf::from(rel_path),
                        line: 1,
                    }),
                );
            }
        }
        Ok(())
    }
}

impl CodeDriftComparer<'_> {
    fn evaluate_base_pinned_items(
        &self,
        head: &DiffTarget,
        before: &BoundWorkspace<'_>,
        base_pin: &Pinfile,
        head_pin: Option<&Pinfile>,
        out: &mut DiffDriftResult,
    ) -> Result<()> {
        let after_graph = self.after.graph();
        let git = GitRepo::new(self.repo_root);
        let base_to_head = resolve_base_to_head_entities(before.graph(), after_graph);
        let legacy_base = base_pin.owner_qualified_keys(before.graph());

        for (base_key, base_entry) in &base_pin.entities {
            let canonical_base = legacy_base.get(base_key).unwrap_or(base_key);
            let head_key = base_to_head.get(canonical_base).or_else(|| {
                after_graph
                    .entities
                    .contains_key(canonical_base)
                    .then_some(canonical_base)
            });
            let review = BaseEntityReview {
                comparer: self,
                before,
                head,
                git,
                base_key: canonical_base,
                head_key,
                display_key: head_key.cloned().unwrap_or_else(|| canonical_base.clone()),
                base_entry,
                head_pinned_entry: head_key
                    .and_then(|hk| head_pin.and_then(|l| l.entry_for(hk, after_graph))),
                base_scheme: base_pin.scheme,
                head_pin,
                head_check_refs: head_key.map_or(&[], |hk| after_graph.verifier_refs(hk)),
            };
            review.check_signatures(out);
            review.check_verifier_symbols(out);
            review.check_verifier_files(out)?;
        }

        Ok(())
    }
}

pub(crate) struct RevisionPins {
    pub(crate) base: Option<Pinfile>,
    pub(crate) head: Option<Pinfile>,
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
        DiffTarget::Revision(rev) => {
            let repo = git.open_repo()?;
            let prefix = git.repo_prefix(&repo);
            let tree = crate::git::resolve_commit_tree(&repo, rev.as_str())?;
            let full = crate::git::join_repo_prefix(
                prefix.as_deref(),
                &ael_ast::normalize_repo_path(path),
            );
            crate::git::read_tree_blob_bytes(&tree, &full)?.map(|bytes| pin_file(&bytes))
        }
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
            }
        });
        changes.push(PinnedChange {
            kind,
            status: PinnedChangeStatus::Repinned,
            entity: entity.clone(),
            target: target.to_owned(),
            file,
            detail: format!("{} `{target}` added during pin migration", kind.noun()),
            compat: None,
        });
    }
}

impl CodeDriftComparer<'_> {
    /// Reconstruct the trusted tree with its original production role.
    fn migration_projection(
        &self,
        trusted: &BoundWorkspace<'_>,
        head: &DiffTarget,
        base: &Pinfile,
        next: &Pinfile,
    ) -> Result<Option<Pinfile>> {
        let git = GitRepo::new(self.repo_root);
        let revision = DiffTarget::Revision(self.base.clone());
        Ok((next.scheme == CURRENT_PIN_SCHEME
            && matches_projection(trusted, git, &revision, base)?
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
        let original = trusted_index.map(|index| BoundWorkspace::in_memory(before_graph, index));
        let trusted = original.as_ref().unwrap_or(before_bound);
        let head_pin = pins.head.as_ref();
        let projection = if let Some((base, next)) = pins.migration() {
            let projected = self.migration_projection(trusted, head, base, next)?;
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
        if let Some(base_pin) = base_pin {
            self.evaluate_base_pinned_items(head, trusted, base_pin, head_pin, &mut result)?;
        }

        let evidence =
            ChangeEvidence::for_revisions(git, self.base, before_bound, self.after, ignore, head)?;
        evidence.semantic_changes().apply_diff_policy(
            evidence.base,
            self.after,
            head_pin,
            &mut result,
        );
        // The base projection and changed lines can identify the same signature.
        let mut signatures = BTreeSet::new();
        result.pinned_changes.retain(|change| {
            change.kind != PinnedChangeKind::Signature
                || signatures.insert((
                    change.entity.clone(),
                    change.target.clone(),
                    change.file.clone(),
                ))
        });
        result.changed_files = evidence.changed_files.raw;
        Ok(result)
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
