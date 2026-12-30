//! Structural pinfile (`.ael/ael.pins`) computation and verification using BLAKE3 on
//! [`BoundWorkspace`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ael_ast::{SignatureMode, SymbolIndex, SymbolSpan};
use ael_model::{
    CURRENT_PIN_SCHEME, CodeRef, Diagnostic, EdgeRel, Entity, EntityKey, EntityKind, FileRef,
    GoverningDecision, Pinfile, PinnedEntity, PinnedFile, PinnedSignature, PinnedSymbol, Rule,
    SourceLoc, SymbolRef, VerifierRef,
};
use itertools::Itertools;
use serde::{Deserialize, Serialize};

use crate::bound::{AnchorLoc, BoundWorkspace, ResolvedCodeAnchor, ResolvedVerifier};
use crate::drift::PinnedChangeKind;
use crate::drift::anchors::governing_decision;
use crate::drift::workspace::{append_other_bindings, primary_symbol_owner};
use crate::spec_fs::PINS_REL_PATH;

/// Pin state for an anchored symbol.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AnchorPinStatus {
    Unavailable,
    Match,
    Unpinned,
    Drifted,
}

impl AnchorPinStatus {
    pub(crate) const fn into_pin_state(self) -> ael_model::views::PinState {
        match self {
            Self::Unavailable => ael_model::views::PinState::Unavailable,
            Self::Unpinned => ael_model::views::PinState::Unpinned,
            Self::Match => ael_model::views::PinState::Match,
            Self::Drifted => ael_model::views::PinState::SignatureChanged,
        }
    }
}

pub(crate) fn ast_pin_scheme(scheme: u32) -> Option<ael_ast::PinScheme> {
    match ael_model::PinScheme::try_from(scheme).ok()? {
        ael_model::PinScheme::V1 => Some(ael_ast::PinScheme::Legacy),
        ael_model::PinScheme::V2 => Some(ael_ast::PinScheme::Contract),
    }
}

pub(crate) fn signature_hash(span: &SymbolSpan, scheme: u32) -> Option<String> {
    ast_pin_scheme(scheme).and_then(|s| span.signature_hash_for_scheme(s))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct DiagnosticKey {
    entity: Option<EntityKey>,
    loc: Option<SourceLoc>,
    message: String,
}

impl DiagnosticKey {
    fn from_diagnostic(d: &Diagnostic) -> Self {
        Self {
            entity: d.entity.clone(),
            loc: d.loc.clone(),
            message: d.message.clone(),
        }
    }
}

/// Full pin verification result.
#[derive(Debug, Default)]
pub(crate) struct PinVerifyOutcome {
    pub diagnostics: Vec<Diagnostic>,
    pub groups: SignatureGroups,
}

/// A member can stand in for its container only while both diagnostics survive waivers.
#[derive(Debug, Default)]
pub(crate) struct SignatureGroups {
    containers: Vec<(Diagnostic, Diagnostic)>,
    names: BTreeMap<DiagnosticKey, String>,
}

impl SignatureGroups {
    /// Each entity has its own waiver scope, even for symbols in the same file.
    fn record_entity(&mut self, changes: &[(&SymbolSpan, bool, Diagnostic)]) {
        let mut ordered: Vec<_> = changes.iter().collect();
        ordered.sort_unstable_by_key(|(span, _, _)| (&span.file, span.start_line()));
        for (i, (outer, unchanged_header, container)) in ordered.iter().enumerate() {
            if !unchanged_header {
                continue;
            }
            for (inner, _, member) in &ordered[i + 1..] {
                if inner.file != outer.file || inner.start_line() >= outer.end_line() {
                    break;
                }
                if outer.contains_member(inner) {
                    self.containers.push((container.clone(), member.clone()));
                }
            }
        }
    }

    /// Keep the canonical symbol alongside its diagnostic across waiver filtering.
    pub(super) fn record(
        &mut self,
        (diag, name): (Diagnostic, String),
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if self
            .names
            .insert(DiagnosticKey::from_diagnostic(&diag), name)
            .is_none()
        {
            diagnostics.push(diag);
        }
    }

    pub(crate) fn dedup(&self, diagnostics: &mut Vec<Diagnostic>) {
        self.suppress_containers(diagnostics);
        let mut signatures = BTreeMap::<_, (usize, Vec<&Diagnostic>)>::new();
        for (idx, diag) in diagnostics.iter().enumerate() {
            if diag.rule == Rule::DriftSignatureChanged {
                let key = DiagnosticKey::from_diagnostic(diag);
                let name = &self.names[&key];
                signatures
                    .entry((&diag.loc, name))
                    .or_insert_with(|| (idx, Vec::new()))
                    .1
                    .push(diag);
            }
        }
        let mut replacements = BTreeMap::new();
        for (idx, group) in signatures.into_values() {
            let owners: BTreeSet<_> = group.iter().filter_map(|d| d.entity.as_ref()).collect();
            let primary = primary_symbol_owner(&owners);
            let mut diagnostic = (*group
                .into_iter()
                .find(|d| d.entity.as_ref() == Some(primary))
                .unwrap())
            .clone();
            append_other_bindings(&mut diagnostic, owners);
            replacements.insert(idx, diagnostic);
        }
        let mut idx = 0;
        diagnostics.retain_mut(|diag| {
            let position = idx;
            idx += 1;
            if diag.rule != Rule::DriftSignatureChanged {
                return true;
            }
            if let Some(merged) = replacements.remove(&position) {
                *diag = merged;
                return true;
            }
            false
        });
    }

    fn suppress_containers(&self, diagnostics: &mut Vec<Diagnostic>) {
        if self.containers.is_empty() {
            return;
        }
        let present: BTreeSet<_> = diagnostics
            .iter()
            .map(DiagnosticKey::from_diagnostic)
            .collect();
        let covered: BTreeSet<_> = self
            .containers
            .iter()
            .filter(|(_, member)| present.contains(&DiagnosticKey::from_diagnostic(member)))
            .map(|(container, _)| DiagnosticKey::from_diagnostic(container))
            .collect();
        diagnostics.retain(|d| !covered.contains(&DiagnosticKey::from_diagnostic(d)));
    }
}

pub(crate) fn pin_file(bytes: &[u8]) -> PinnedFile {
    PinnedFile {
        content_hash: blake3::hash(&crate::git::normalized_text_bytes(bytes))
            .to_hex()
            .to_string(),
    }
}

/// A pinned symbol entry that records the file it was found in.
pub(crate) trait PinnedInFile {
    fn pinned_file(&self) -> &str;

    fn source_symbol<'k>(&self, key: &'k str) -> Option<&'k str> {
        key.strip_prefix(self.pinned_file())?.strip_prefix('#')
    }
}

impl PinnedInFile for PinnedSymbol {
    fn pinned_file(&self) -> &str {
        &self.file
    }
}

impl PinnedInFile for PinnedSignature {
    fn pinned_file(&self) -> &str {
        &self.file
    }
}

// A module suffix is a lookup alias, not an identity: net.blood#http::run and
// net/http.blood#run have the same flattened spelling.
pub(super) fn symbol_pin_key(span: &SymbolSpan) -> std::borrow::Cow<'_, str> {
    if span.uses_canonical_names() {
        format!("{}#{}", span.file, span.canonical_name()).into()
    } else {
        span.canonical_name()
    }
}

impl<'a> BoundWorkspace<'a> {
    fn unique_span(&self, loc: &AnchorLoc) -> Option<&'a SymbolSpan> {
        match loc {
            AnchorLoc::Unique(loc) => Some(self.span_at(loc)),
            _ => None,
        }
    }

    pub(super) fn signature_bindings(
        &self,
        key: &EntityKey,
    ) -> impl Iterator<Item = (&'a SymbolRef, Option<&'a SymbolSpan>)> {
        let resolved = self
            .resolved_bindings()
            .per_entity
            .get(key)
            .map_or(&[][..], |b| &b.code);
        self.graph()
            .code_refs(key)
            .iter()
            .zip(resolved)
            .filter_map(|(raw, item)| match (raw, item) {
                (CodeRef::Symbol(sym), ResolvedCodeAnchor::Symbol { resolution, .. }) => {
                    Some((sym, self.unique_span(resolution)))
                }
                _ => None,
            })
    }

    pub(super) fn verifier_bindings(
        &self,
        key: &EntityKey,
    ) -> impl Iterator<Item = (&'a VerifierRef, Option<&'a SymbolSpan>)> {
        self.graph()
            .verifier_refs(key)
            .iter()
            .zip(self.entity_resolved_verifiers(key))
            .map(|(raw, item)| {
                (
                    raw,
                    match item {
                        ResolvedVerifier::Symbol { resolution, .. } => self.unique_span(resolution),
                        ResolvedVerifier::File { .. } => None,
                    },
                )
            })
    }

    pub(crate) fn pinned_signature<'p>(
        &self,
        entity: &EntityKey,
        pins: &'p BTreeMap<String, PinnedSignature>,
        span: &SymbolSpan,
    ) -> Option<(&'p String, &'p PinnedSignature)> {
        find_bound_pin(
            pins,
            span,
            self.signature_bindings(entity).filter_map(|(_, s)| s),
        )
    }

    pub(crate) fn pinned_verifier<'p>(
        &self,
        entity: &EntityKey,
        pins: &'p BTreeMap<String, PinnedSymbol>,
        span: &SymbolSpan,
    ) -> Option<(&'p String, &'p PinnedSymbol)> {
        find_bound_pin(
            pins,
            span,
            self.verifier_bindings(entity).filter_map(|(_, s)| s),
        )
    }
}

/// Prefer identity. Infer a source-qualified move only when exactly one file
/// on each side lacks an exact counterpart.
pub(super) fn find_bound_pin<'p, 's, V: PinnedInFile>(
    pins: &'p BTreeMap<String, V>,
    span: &SymbolSpan,
    live: impl Iterator<Item = &'s SymbolSpan>,
) -> Option<(&'p String, &'p V)> {
    if let Some(exact) = pins.get_key_value(symbol_pin_key(span).as_ref()) {
        return Some(exact);
    }
    if !span.uses_canonical_names() {
        return pins
            .iter()
            .filter(|(key, pin)| {
                pin.source_symbol(key).is_none() && span.is_relocated_from(key, pin.pinned_file())
            })
            .exactly_one()
            .ok();
    }
    let canonical = span.canonical_name();
    let live: BTreeSet<_> = live
        .filter(|s| s.uses_canonical_names() && s.canonical_name_eq(&canonical))
        .map(|s| s.file.as_str())
        .collect();
    let saved: BTreeSet<_> = pins
        .iter()
        .filter(|(key, pin)| pin.source_symbol(key) == Some(canonical.as_ref()))
        .map(|(_, pin)| pin.pinned_file())
        .collect();
    if *live.difference(&saved).exactly_one().ok()? != span.file.as_str() {
        return None;
    }
    let from = saved.difference(&live).exactly_one().ok()?;
    pins.get_key_value(&format!("{from}#{canonical}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignaturePinDiff<'a> {
    Match,
    Moved { from_file: &'a str },
    Changed { unchanged_header: bool },
}

pub(crate) fn diff_pinned_signature<'a>(
    scheme: u32,
    pinned: &'a PinnedSignature,
    span: &SymbolSpan,
) -> SignaturePinDiff<'a> {
    let (_, live) = pin_signature(span, scheme);
    if live.signature_hash != pinned.signature_hash {
        let unchanged_header = scheme == CURRENT_PIN_SCHEME
            && span.signature_mode() == Some(SignatureMode::Contract)
            && pinned.header_hash.is_some()
            && pinned.header_hash == live.header_hash;
        SignaturePinDiff::Changed { unchanged_header }
    } else if pinned.file != span.file.as_str() {
        SignaturePinDiff::Moved {
            from_file: &pinned.file,
        }
    } else {
        SignaturePinDiff::Match
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerifierSymbolPinDiff<'a> {
    Match,
    UnverifiableBody,
    Moved { from_file: &'a str },
    Modified,
}

pub(crate) fn diff_pinned_verifier_symbol<'a>(
    scheme: u32,
    pinned: &'a PinnedSymbol,
    span: &SymbolSpan,
) -> VerifierSymbolPinDiff<'a> {
    let live_sig = signature_hash(span, scheme);
    let live_body = span.body_hash();
    if span.file.as_str() != pinned.file {
        VerifierSymbolPinDiff::Moved {
            from_file: &pinned.file,
        }
    } else if live_sig != pinned.signature_hash || live_body != pinned.body_hash.as_deref() {
        VerifierSymbolPinDiff::Modified
    } else if pinned.body_hash.is_none() {
        VerifierSymbolPinDiff::UnverifiableBody
    } else {
        VerifierSymbolPinDiff::Match
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerifierFilePinDiff {
    Match,
    Modified,
    Unreadable,
}

pub(crate) fn diff_pinned_file(
    pinned: &PinnedFile,
    live_hash: Option<&str>,
) -> VerifierFilePinDiff {
    match live_hash {
        Some(hash) if hash == pinned.content_hash => VerifierFilePinDiff::Match,
        Some(_) => VerifierFilePinDiff::Modified,
        None => VerifierFilePinDiff::Unreadable,
    }
}

/// Use the same canonical name and unique relocation rules as signature verification.
pub(crate) fn compare_code_symbol_pin(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    span: &SymbolSpan,
) -> Option<AnchorPinStatus> {
    if entity.kind == EntityKind::Component {
        return None;
    }
    let Some(pin) = pin else {
        return Some(AnchorPinStatus::Unavailable);
    };
    let Some(entry) = pin.entry_for(entity, bound.graph()) else {
        return Some(AnchorPinStatus::Unpinned);
    };
    let Some((_, pinned)) = bound.pinned_signature(entity, &entry.signatures, span) else {
        return Some(AnchorPinStatus::Unpinned);
    };
    Some(match diff_pinned_signature(pin.scheme, pinned, span) {
        SignaturePinDiff::Match => AnchorPinStatus::Match,
        SignaturePinDiff::Moved { .. } => AnchorPinStatus::Unpinned,
        SignaturePinDiff::Changed { .. } => AnchorPinStatus::Drifted,
    })
}

/// Shared pin-state comparison for a verifier symbol binding (canonical name, relocation,
/// signature and AST body token hashes).
pub(crate) fn compare_verifier_symbol_pin(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    span: &SymbolSpan,
) -> Option<AnchorPinStatus> {
    let Some(pin) = pin else {
        return Some(AnchorPinStatus::Unavailable);
    };
    let Some(entry) = pin.entry_for(entity, bound.graph()) else {
        return Some(AnchorPinStatus::Unpinned);
    };
    let Some((_, pinned)) = bound.pinned_verifier(entity, &entry.verifier_symbols, span) else {
        return Some(AnchorPinStatus::Unpinned);
    };
    Some(
        match diff_pinned_verifier_symbol(pin.scheme, pinned, span) {
            VerifierSymbolPinDiff::Match => AnchorPinStatus::Match,
            VerifierSymbolPinDiff::UnverifiableBody
            | VerifierSymbolPinDiff::Moved { .. }
            | VerifierSymbolPinDiff::Modified => AnchorPinStatus::Drifted,
        },
    )
}

/// Shared pin-state comparison for an `impl.File(...)` verifier.
pub(crate) fn compare_verifier_file_pin(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    rel_path: &str,
) -> Option<AnchorPinStatus> {
    let Some(pin) = pin else {
        return Some(AnchorPinStatus::Unavailable);
    };
    let Some(entry) = pin
        .entry_for(entity, bound.graph())
        .and_then(|e| e.verifier_files.get(rel_path))
    else {
        return Some(AnchorPinStatus::Unpinned);
    };
    Some(
        match diff_pinned_file(entry, bound.file_content_hash(rel_path).as_deref()) {
            VerifierFilePinDiff::Match => AnchorPinStatus::Match,
            VerifierFilePinDiff::Modified => AnchorPinStatus::Drifted,
            VerifierFilePinDiff::Unreadable => AnchorPinStatus::Unpinned,
        },
    )
}

pub(crate) fn pin_symbol(span: &SymbolSpan, scheme: u32) -> (String, PinnedSymbol) {
    let signature_hash = signature_hash(span, scheme);
    let body_hash = span.body_hash().map(str::to_owned);
    (
        symbol_pin_key(span).into_owned(),
        PinnedSymbol {
            file: span.file.as_str().to_string(),
            signature_hash,
            body_hash,
        },
    )
}

pub(crate) fn pin_signature(span: &SymbolSpan, scheme: u32) -> (String, PinnedSignature) {
    let header_hash =
        if scheme == CURRENT_PIN_SCHEME && span.signature_mode() == Some(SignatureMode::Contract) {
            span.signature_hash_for_scheme(ael_ast::PinScheme::Legacy)
        } else {
            None
        };
    (
        symbol_pin_key(span).into_owned(),
        PinnedSignature {
            header_hash,
            file: span.file.as_str().to_string(),
            signature_hash: signature_hash(span, scheme),
            signature_text: None,
        },
    )
}

/// The header text to store beside a signature hash, only when the declaring language can read
/// it into a call contract so pins do not grow for text nothing can explain.
pub(crate) fn readable_signature_text(index: &SymbolIndex, span: &SymbolSpan) -> Option<String> {
    let text = span.signature()?;
    index.classify_signature_from(text, span)?;
    Some(text.to_owned())
}

pub(super) fn pin_targets(
    pin: &Pinfile,
) -> impl Iterator<Item = (&EntityKey, PinnedChangeKind, &str)> {
    use PinnedChangeKind::{Signature, VerifierFile, VerifierSymbol};
    pin.entities.iter().flat_map(|(entity, entry)| {
        entry
            .signatures
            .keys()
            .map(move |k| (entity, Signature, k.as_str()))
            .chain(
                entry
                    .verifier_symbols
                    .keys()
                    .map(move |k| (entity, VerifierSymbol, k.as_str())),
            )
            .chain(
                entry
                    .verifier_files
                    .keys()
                    .map(move |k| (entity, VerifierFile, k.as_str())),
            )
    })
}

struct PinVerifier<'a> {
    scheme: u32,
    changed: Vec<(&'a SymbolSpan, bool, Diagnostic)>,
    bound: &'a BoundWorkspace<'a>,
    diagnostics: Vec<Diagnostic>,
    /// Pin entries the live bindings matched, so leftover entries can be reported.
    matched: BTreeSet<(EntityKey, PinnedChangeKind, String)>,
    /// Entities with a symbol anchor that did not resolve; their leftover signature and verifier
    /// symbol entries are not reported because `bind/broken-anchor` already is.
    unresolved: BTreeSet<EntityKey>,
    /// Bound signatures missing from the pin file, grouped by `(file, canonical_name)` so a symbol
    /// bound by several entities yields one `pin/needs-update` warning.
    unpinned_signatures: BTreeMap<(String, String), BTreeMap<EntityKey, (String, usize)>>,
    /// Pin entries under a previous key of a live entity, as old key to live key. One
    /// `pin/needs-update` warning covers them instead of one per binding and side.
    renamed: BTreeMap<EntityKey, EntityKey>,
}

impl<'a> PinVerifier<'a> {
    fn new(bound: &'a BoundWorkspace<'a>, pin: &Pinfile) -> Self {
        Self {
            bound,
            scheme: pin.scheme,
            renamed: pin.owner_qualified_keys(bound.graph()),
            changed: Vec::new(),
            diagnostics: Vec::new(),
            matched: BTreeSet::new(),
            unresolved: BTreeSet::new(),
            unpinned_signatures: BTreeMap::new(),
        }
    }

    fn loc_for(rel_path: &str, line: u64) -> Option<SourceLoc> {
        Some(SourceLoc {
            file: PathBuf::from(rel_path),
            line,
        })
    }

    fn mismatch(
        &mut self,
        rule: Rule,
        entity: &EntityKey,
        message: String,
        loc: Option<SourceLoc>,
    ) {
        self.diagnostics.push(
            Diagnostic::new(rule, message)
                .with_entity(entity.clone())
                .with_loc(loc),
        );
    }

    fn needs_pin(&mut self, entity: &EntityKey, message: String, loc: Option<SourceLoc>) {
        self.mismatch(Rule::PinNeedsUpdate, entity, message, loc);
    }

    fn verify_all(mut self, pin: &Pinfile) -> PinVerifyOutcome {
        let graph = self.bound.graph();
        let has_source = self.bound.index().has_source();
        let mut groups = SignatureGroups::default();

        self.report_legacy_entries(pin);
        for entity in graph.entities.values() {
            let entity_key = &entity.key;
            if !graph.impl_bindings.contains_key(entity_key) {
                continue;
            }
            let pinned = pin.entry_for(entity_key, graph);
            let mut signature_bindings = BTreeMap::new();
            let mut verifier_bindings = BTreeMap::new();

            if entity_key.kind.is_anchorable()
                && entity_key.kind != EntityKind::Component
                && has_source
            {
                for (sym, span) in self.bound.signature_bindings(entity_key) {
                    let Some(span) = span else {
                        self.unresolved.insert(entity_key.clone());
                        continue;
                    };
                    if span.uses_canonical_names() {
                        signature_bindings
                            .insert(sym.name.clone(), symbol_pin_key(span).into_owned());
                    }
                    self.verify_signature(entity, sym, span, pinned.map(|e| &e.signatures));
                }
                groups.record_entity(&self.changed);
                for (span, _, diag) in self.changed.drain(..) {
                    groups.record(
                        (diag, span.canonical_name().into_owned()),
                        &mut self.diagnostics,
                    );
                }
            }

            for (check, span) in self.bound.verifier_bindings(entity_key) {
                match check {
                    VerifierRef::File(file_ref) => {
                        self.verify_verifier_file(
                            entity,
                            &file_ref.path,
                            pinned.map(|e| &e.verifier_files),
                        );
                    }
                    VerifierRef::Symbol(sym) if has_source => {
                        let Some(span) = span else {
                            self.unresolved.insert(entity_key.clone());
                            continue;
                        };
                        if span.uses_canonical_names() {
                            verifier_bindings
                                .insert(sym.name.clone(), symbol_pin_key(span).into_owned());
                        }
                        self.verify_verifier_symbol(
                            entity,
                            sym,
                            span,
                            pinned.map(|e| &e.verifier_symbols),
                        );
                    }
                    _ => {}
                }
            }
            // Ownership can change which alias selects a pin without changing any target.
            if has_source
                && let Some(saved) = pinned
                && !self.unresolved.contains(entity_key)
                && (signature_bindings != saved.signature_bindings
                    || verifier_bindings != saved.verifier_bindings)
                && signature_bindings
                    .values()
                    .all(|k| saved.signatures.contains_key(k))
                && verifier_bindings
                    .values()
                    .all(|k| saved.verifier_symbols.contains_key(k))
            {
                self.needs_pin(
                    entity_key,
                    format!("symbol bindings for {entity_key} changed since `{PINS_REL_PATH}`. Run `ael pin`."),
                    graph.impl_bind_loc(entity_key),
                );
            }
        }

        self.report_unpinned_signatures();
        self.report_leftover_entries(pin, has_source);

        PinVerifyOutcome {
            diagnostics: self.diagnostics,
            groups,
        }
    }

    fn report_pin_entries(&mut self, count: usize, detail: impl std::fmt::Display) {
        let entries = if count == 1 { "entry" } else { "entries" };
        self.diagnostics.push(Diagnostic::new(
            Rule::PinNeedsUpdate,
            format!("`{PINS_REL_PATH}` has {count} {entries} {detail}"),
        ));
    }

    fn report_legacy_entries(&mut self, pin: &Pinfile) {
        if let Some((old, new)) = self.renamed.first_key_value() {
            let (old, new) = (old.clone(), new.clone());
            self.report_pin_entries(
                self.renamed.len(),
                format_args!(
                    "under the old ID of an operation or state, such as `{old}` for `{new}`. Run `ael pin` to rename them, and review any hashes it lists as updated."
                ),
            );
        }
        if let Some((example, _)) = pin.unknown_entities.first_key_value() {
            self.report_pin_entries(
                pin.unknown_entities.len(),
                format_args!(
                    "for a kind of entity that this version of AEL does not have, such as `{example}`. AEL does not compare them with the code. Run `ael pin` to remove them."
                ),
            );
        }
        if let Some(example) = pin.removed_labels.first() {
            self.report_pin_entries(
                pin.removed_labels.len(),
                format_args!(
                    "with removed `impl.Label` bindings, such as `{example}`. Run `ael pin` to remove them."
                ),
            );
        }
    }

    fn report_unpinned_signatures(&mut self) {
        for ((file, _), bindings) in std::mem::take(&mut self.unpinned_signatures) {
            let owners: BTreeSet<&EntityKey> = bindings.keys().collect();
            let primary = primary_symbol_owner(&owners);
            let (sym, line) = &bindings[primary];
            let mut diag = Diagnostic::new(
                Rule::PinNeedsUpdate,
                format!(
                    "signature of `{sym}` on {primary} is not in `{PINS_REL_PATH}`. Run `ael pin`."
                ),
            )
            .with_entity(primary.clone())
            .with_loc(Self::loc_for(&file, *line as u64));
            append_other_bindings(&mut diag, owners);
            self.diagnostics.push(diag);
        }
    }

    /// Report pin entries that no live binding matched.
    fn report_leftover_entries(&mut self, pin: &Pinfile, has_source: bool) {
        for (entity, kind, key) in pin_targets(pin) {
            let live_entity = self.renamed.get(entity).unwrap_or(entity);
            let skip = match kind {
                PinnedChangeKind::Signature | PinnedChangeKind::VerifierSymbol => {
                    !has_source || self.unresolved.contains(live_entity)
                }
                PinnedChangeKind::VerifierFile => false,
            };
            if skip
                || self
                    .matched
                    .contains(&(live_entity.clone(), kind, key.to_owned()))
            {
                continue;
            }
            let target = format!("`{key}`");
            let loc = self.bound.graph().impl_bind_loc(live_entity);
            let live_entity = live_entity.clone();
            self.needs_pin(
                &live_entity,
                format!(
                    "`{PINS_REL_PATH}` records the {} {target} for {live_entity}, but the spec no longer binds it. Run `ael pin`.",
                    kind.noun()
                ),
                loc,
            );
        }
    }

    fn verify_verifier_file(
        &mut self,
        entity: &Entity,
        rel_path: &str,
        pinned_files: Option<&BTreeMap<String, PinnedFile>>,
    ) {
        let entity_key = &entity.key;
        self.matched.insert((
            entity_key.clone(),
            PinnedChangeKind::VerifierFile,
            rel_path.to_string(),
        ));
        let live_hash = self.bound.file_content_hash(rel_path);
        let Some(pinned_file) = pinned_files.and_then(|files| files.get(rel_path)) else {
            if live_hash.is_some() {
                self.needs_pin(
                    entity_key,
                    format!(
                        "verifier file `{rel_path}` on {entity_key} is not in `{PINS_REL_PATH}`. Run `ael pin`."
                    ),
                    self.bound
                        .graph()
                        .verifier_loc(entity_key, &VerifierRef::File(FileRef::new(rel_path))),
                );
            }
            return;
        };
        match diff_pinned_file(pinned_file, live_hash.as_deref()) {
            VerifierFilePinDiff::Match => {}
            VerifierFilePinDiff::Modified => {
                self.mismatch(
                    Rule::DriftVerifierModified,
                    entity_key,
                    format!(
                        "verifier file `{rel_path}` for {entity_key} changed since `{PINS_REL_PATH}`"
                    ),
                    Self::loc_for(rel_path, 1),
                );
            }
            VerifierFilePinDiff::Unreadable => {
                if !self.bound.snapshot.missing_verifiers.contains(rel_path) {
                    self.mismatch(
                        Rule::DriftVerifierModified,
                        entity_key,
                        format!("cannot read pinned verifier file `{rel_path}` for {entity_key}"),
                        Self::loc_for(rel_path, 1),
                    );
                }
            }
        }
    }

    fn verify_signature(
        &mut self,
        entity: &Entity,
        sym: &SymbolRef,
        span: &'a SymbolSpan,
        pinned_signatures: Option<&BTreeMap<String, PinnedSignature>>,
    ) {
        let entity_key = &entity.key;
        let canonical = span.canonical_name().into_owned();
        let loc = Self::loc_for(span.file.as_str(), span.start_line() as u64);
        let Some((pinned_key, pinned)) =
            pinned_signatures.and_then(|sigs| self.bound.pinned_signature(entity_key, sigs, span))
        else {
            self.unpinned_signatures
                .entry((span.file.as_str().to_string(), canonical))
                .or_default()
                .insert(entity_key.clone(), (sym.to_string(), span.start_line()));
            return;
        };
        self.matched.insert((
            entity_key.clone(),
            PinnedChangeKind::Signature,
            pinned_key.clone(),
        ));

        match diff_pinned_signature(self.scheme, pinned, span) {
            SignaturePinDiff::Match => {}
            SignaturePinDiff::Changed { unchanged_header } => {
                let classification = pinned
                    .signature_text
                    .as_deref()
                    .and_then(|text| self.bound.index().classify_signature_from(text, span))
                    .map_or_else(String::new, |compat| format!("\n    {compat}"));
                let diagnostic = Diagnostic::new(
                    Rule::DriftSignatureChanged,
                    format!(
                        "signature of anchored symbol `{sym}` for {entity_key} changed since `{PINS_REL_PATH}` in `{}`{classification}",
                        span.file
                    ),
                )
                .with_entity(entity_key.clone())
                .with_loc(loc);
                self.changed.push((span, unchanged_header, diagnostic));
            }
            SignaturePinDiff::Moved { from_file } => {
                self.needs_pin(
                    entity_key,
                    format!(
                        "anchored symbol `{sym}` for {entity_key} moved from `{from_file}` to `{}` since `{PINS_REL_PATH}`. Its signature is unchanged. Run `ael pin`.",
                        span.file
                    ),
                    loc,
                );
            }
        }
    }

    fn verify_verifier_symbol(
        &mut self,
        entity: &Entity,
        sym: &SymbolRef,
        span: &SymbolSpan,
        pinned_symbols: Option<&BTreeMap<String, PinnedSymbol>>,
    ) {
        let entity_key = &entity.key;
        let Some((pinned_key, pinned_sym)) = pinned_symbols
            .and_then(|symbols| self.bound.pinned_verifier(entity_key, symbols, span))
        else {
            self.needs_pin(
                entity_key,
                format!(
                    "verifier symbol `{sym}` on {entity_key} is not in `{PINS_REL_PATH}`. Run `ael pin`."
                ),
                self.bound
                    .graph()
                    .verifier_loc(entity_key, &VerifierRef::Symbol(sym.clone())),
            );
            return;
        };
        self.matched.insert((
            entity_key.clone(),
            PinnedChangeKind::VerifierSymbol,
            pinned_key.clone(),
        ));

        let detail = match diff_pinned_verifier_symbol(self.scheme, pinned_sym, span) {
            VerifierSymbolPinDiff::Match => return,
            VerifierSymbolPinDiff::Moved { from_file } => {
                format!("moved from `{from_file}` to `{}`", span.file)
            }
            VerifierSymbolPinDiff::Modified | VerifierSymbolPinDiff::UnverifiableBody => {
                format!("modified in `{}`", span.file)
            }
        };
        self.mismatch(
            Rule::DriftVerifierModified,
            entity_key,
            format!("verifier `{sym}` for {entity_key} {detail} since `{PINS_REL_PATH}`"),
            Self::loc_for(span.file.as_str(), span.start_line() as u64),
        );
    }
}

/// Incomplete evidence must never compare equal to a stored snapshot or be written to disk.
pub(crate) struct PinProjection {
    pub pin: Pinfile,
    pub errors: Vec<String>,
}

impl PinProjection {
    fn insert<V: PinnedInFile>(
        &mut self,
        entity: &EntityKey,
        map: &mut BTreeMap<String, V>,
        (name, value): (String, V),
    ) {
        use std::collections::btree_map::Entry;
        match map.entry(name) {
            Entry::Vacant(slot) => {
                slot.insert(value);
            }
            Entry::Occupied(slot) => {
                let prior = slot.get().pinned_file();
                if prior != value.pinned_file() {
                    self.errors.push(format!(
                        "  - {entity} pin key `{}` collides across `{prior}` and `{}`",
                        slot.key(),
                        value.pinned_file()
                    ));
                }
            }
        }
    }

    pub(crate) fn matches(&self, pin: &Pinfile) -> bool {
        self.errors.is_empty() && self.pin == *pin
    }
}

impl BoundWorkspace<'_> {
    /// Compute a deterministic [`Pinfile`] snapshot (BLAKE3 digests) for all currently bound
    /// local `code` symbol signatures, verifier files and symbols, reusing memoized component
    /// ownership tables. Use [`crate::Engine::pin`] to validate that every binding has complete,
    /// unambiguous evidence before writing.
    #[must_use]
    #[cfg(any(test, feature = "test-support"))]
    pub fn compute_pins(&self) -> Pinfile {
        self.live_pins(CURRENT_PIN_SCHEME).pin
    }

    pub(super) fn pin_file_entry(&self, rel_path: &str) -> Option<PinnedFile> {
        self.file_content_hash(rel_path)
            .map(|content_hash| PinnedFile { content_hash })
    }

    pub(crate) fn live_pins(&self, scheme: u32) -> PinProjection {
        self.project_pins(scheme, |_, path| {
            Ok::<_, std::convert::Infallible>(self.pin_file_entry(path))
        })
        .unwrap()
    }

    /// Change the signature projection while keeping file evidence from the
    /// same snapshot. The binding graph and index must be unchanged.
    pub(crate) fn reproject_pins(&self, snapshot: &Pinfile, scheme: u32) -> Pinfile {
        self.project_pins(scheme, |key, path| {
            Ok::<_, std::convert::Infallible>(
                snapshot
                    .entities
                    .get(key)
                    .and_then(|entry| entry.verifier_files.get(path))
                    .cloned(),
            )
        })
        .unwrap()
        .pin
    }

    pub(super) fn project_pins<E>(
        &self,
        scheme: u32,
        read_file: impl Fn(&EntityKey, &str) -> Result<Option<PinnedFile>, E>,
    ) -> Result<PinProjection, E> {
        let mut projection = PinProjection {
            pin: Pinfile::with_scheme(scheme),
            errors: Vec::new(),
        };
        let graph = self.graph();
        let index = self.index();

        for entity in graph.entities.values() {
            if !graph.impl_bindings.contains_key(&entity.key) {
                continue;
            }
            let mut entry = PinnedEntity::default();

            if entity.key.kind.is_anchorable()
                && entity.key.kind != EntityKind::Component
                && index.has_source()
            {
                for (sym, span) in self.signature_bindings(&entity.key) {
                    if let Some(span) = span {
                        let (canonical, mut pinned) = pin_signature(span, scheme);
                        if span.uses_canonical_names() {
                            entry
                                .signature_bindings
                                .insert(sym.name.clone(), canonical.clone());
                        }
                        pinned.signature_text = readable_signature_text(index, span);
                        projection.insert(&entity.key, &mut entry.signatures, (canonical, pinned));
                    } else {
                        projection
                            .errors
                            .push(format!("  - {} unresolved symbol {sym}", entity.key));
                    }
                }
            }

            for (check, span) in self.verifier_bindings(&entity.key) {
                match check {
                    VerifierRef::File(file_ref) => {
                        if let Some(pinned_file) = read_file(&entity.key, &file_ref.path)? {
                            entry
                                .verifier_files
                                .insert(file_ref.path.clone(), pinned_file);
                        } else {
                            projection.errors.push(format!(
                                "  - {} missing verifier file {}",
                                entity.key, file_ref.path
                            ));
                        }
                    }
                    VerifierRef::Symbol(sym) if index.has_source() => {
                        if let Some(span) = span {
                            let pin = pin_symbol(span, scheme);
                            if span.uses_canonical_names() {
                                entry
                                    .verifier_bindings
                                    .insert(sym.name.clone(), pin.0.clone());
                            }
                            projection.insert(&entity.key, &mut entry.verifier_symbols, pin);
                        } else {
                            projection
                                .errors
                                .push(format!("  - {} unresolved verifier {sym}", entity.key));
                        }
                    }
                    _ => {}
                }
            }

            if !entry.is_empty() {
                projection.pin.entities.insert(entity.key.clone(), entry);
            }
        }

        Ok(projection)
    }

    /// Verify the live workspace against a loaded [`Pinfile`] (pass an empty one when
    /// `.ael/ael.pins` is missing).
    ///
    /// - `code` symbol `signature_hash` mismatch → [`Rule::DriftSignatureChanged`] (error).
    /// - verifier symbol (`file`, `signature_hash`, or `body_hash`) or verifier file
    ///   (`content_hash`) mismatch → [`Rule::DriftVerifierModified`] (error).
    /// - Bound signature or verifier absent from the pin file, a `code` symbol that moved files
    ///   with an unchanged signature, or a pin entry the spec no longer binds →
    ///   [`Rule::PinNeedsUpdate`] (warning; fails `--strict`).
    pub(crate) fn verify_pins(&self, pin: &Pinfile) -> PinVerifyOutcome {
        PinVerifier::new(self, pin).verify_all(pin)
    }

    pub(crate) fn anchor_governing_decisions(&self, entity: &EntityKey) -> Vec<GoverningDecision> {
        let graph = self.graph();
        let invariants = graph.outgoing(entity).iter().filter_map(|edge| {
            (edge.rel == EdgeRel::Preserves && edge.dst.kind == EntityKind::Invariant)
                .then_some(&edge.dst)
        });
        let keys: BTreeSet<_> = std::iter::once(entity)
            .chain(invariants)
            .flat_map(|key| graph.incoming(key))
            .filter(|edge| {
                (edge.rel == EdgeRel::Affects
                    || (edge.rel == EdgeRel::MotivatedBy && edge.dst.kind == EntityKind::Invariant))
                    && edge.src.kind == EntityKind::Decision
            })
            .map(|edge| &edge.src)
            .collect();
        keys.into_iter()
            .filter_map(|key| governing_decision(graph, key))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ael_testkit::TestRepo;

    fn verifier_repo() -> TestRepo {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("repo", &[])
            .write_fixture(
                r#"
                    //- .ael/system.k
                    ael.Component("api") { title = "API", statement = "Serves requests." }
                    ael.Invariant("safe") {
                        category = "safety", title = "Safe", statement = "Safe.", scope = [ref.Component("api")]
                        binds = [impl.Bind {verifiers = [impl.File("proof.txt")]}]
                    }

                    //- proof.txt
                    original
                "#,
            );
        repo
    }

    #[test]
    fn verifier_pins_use_captured_non_source_bytes() {
        let repo = verifier_repo();
        let graph = ael_kcl::load_workspace(repo.root()).unwrap().graph;
        let index = ael_langs::builtins().build_index(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &graph, &index);
        let pin = bound.compute_pins();
        assert!(
            pin.entities
                .values()
                .any(|entry| entry.verifier_files.contains_key("proof.txt"))
        );
        repo.write("proof.txt", "changed");
        assert_eq!(bound.compute_pins(), pin);
        assert!(bound.verify_pins(&pin).diagnostics.is_empty());
        let next = BoundWorkspace::new(repo.root(), &graph, &index);
        assert!(!next.verify_pins(&pin).diagnostics.is_empty());
        repo.remove("proof.txt");
        assert_eq!(next.verifier_counts(), (1, 1));
        let missing = BoundWorkspace::new(repo.root(), &graph, &index);
        assert_eq!(missing.verifier_counts(), (0, 1));
        assert!(missing.verify_pins(&pin).diagnostics.is_empty());
        assert!(
            missing
                .verify_anchors()
                .iter()
                .any(|d| d.rule == Rule::BindMissingVerifier)
        );
    }

    #[cfg(unix)]
    #[test]
    fn verifier_capture_rejects_an_escaping_file() {
        let repo = verifier_repo();
        let graph = ael_kcl::load_workspace(repo.root()).unwrap().graph;
        let index = ael_langs::builtins().build_index(repo.root(), &[]);
        let outside = TestRepo::non_git();
        outside.write("other", "original");
        repo.remove("proof.txt");
        std::os::unix::fs::symlink(outside.path("other"), repo.path("proof.txt")).unwrap();
        assert!(BoundWorkspace::try_new(repo.root(), &graph, &index).is_err());
    }
}
