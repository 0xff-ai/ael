//! Structural pinfile (`.ael/ael.pins`) computation and verification using BLAKE3 on
//! [`BoundWorkspace`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use ael_ast::SymbolSpan;
use ael_model::{
    Diagnostic, EdgeRel, Entity, EntityKey, EntityKind, GoverningDecision, Pinfile, PinnedEntity,
    PinnedFile, PinnedLabel, PinnedSignature, PinnedSymbol, Rule, SourceLoc, SymbolRef,
    VerifierRef,
};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::drift::anchors::{diff_label_scope_hashes, governing_decision};
use crate::drift::workspace::{append_other_bindings, primary_symbol_owner};
pub(crate) use crate::spec_fs::PINS_FILENAME;
pub use crate::spec_fs::PINS_REL_PATH;
use crate::spec_fs::SpecDir;

/// Coverage record returned by [`BoundWorkspace::verify_pins`] so `HEAD`-based drift checks do
/// not duplicate diagnostics for symbols or labels already governed by `.ael/ael.pins`.
#[derive(Debug, Default)]
pub(crate) struct PinnedCoverage {
    /// `(repo_relative_file, canonical_symbol_name)` pairs checked against `.ael/ael.pins`.
    pub symbols: BTreeSet<(String, String)>,
    /// `(entity_key, label_tag)` pairs checked against `.ael/ael.pins`.
    pub labels: BTreeSet<(EntityKey, String)>,
}

/// Full pin verification result.
#[derive(Debug, Default)]
pub(crate) struct PinVerifyOutcome {
    pub diagnostics: Vec<Diagnostic>,
    pub coverage: PinnedCoverage,
}

pub(crate) fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// A pinned symbol entry that records the file it was found in.
pub(crate) trait PinnedInFile {
    fn pinned_file(&self) -> &str;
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

/// Look up a pinned symbol by exact canonical name, falling back to a unique relocated entry
/// matching `span.qualified` in a different file so cross-file moves are reported as moves
/// rather than as missing pin entries.
pub(crate) fn find_pinned_symbol<'a, V: PinnedInFile>(
    pinned_map: &'a BTreeMap<String, V>,
    canonical: &str,
    span: &SymbolSpan,
) -> Option<(&'a String, &'a V)> {
    if let Some(exact) = pinned_map.get_key_value(canonical) {
        return Some(exact);
    }
    let matches: Vec<(&String, &V)> = pinned_map
        .iter()
        .filter(|(pinned_canonical, pinned_sym)| {
            is_relocation(pinned_canonical, pinned_sym.pinned_file(), span)
        })
        .collect();
    match matches.as_slice() {
        [single] => Some(*single),
        _ => None,
    }
}

/// Whether `span` is the symbol pinned as `pinned_canonical` in `pinned_file`, moved to another
/// file: its qualified name equals the pinned name or is a `::`-aligned suffix of it.
pub(crate) fn is_relocation(pinned_canonical: &str, pinned_file: &str, span: &SymbolSpan) -> bool {
    pinned_file != span.file.as_str()
        && (pinned_canonical == span.qualified
            || pinned_canonical
                .strip_suffix(span.qualified.as_str())
                .is_some_and(|prefix| prefix.ends_with("::")))
}

fn pin_file_entry(
    spec_dir: SpecDir<'_>,
    canon_root: Option<&Path>,
    rel_path: &str,
) -> Option<(String, PinnedFile)> {
    let canon_root = canon_root?;
    let canon = spec_dir
        .resolve_local_file_with_canon(canon_root, rel_path)
        .ok()?;
    let bytes = fs::read(&canon).ok()?;
    Some((
        rel_path.to_string(),
        PinnedFile {
            content_hash: blake3_hex(&bytes),
        },
    ))
}

/// Pin entry for a verifier symbol: its file, signature hash, and body hash.
pub(crate) fn pin_symbol_entry(span: &SymbolSpan) -> (String, PinnedSymbol) {
    let canonical = span.canonical_name().into_owned();
    let signature_hash = span.signature().map(|sig| blake3_hex(sig.as_bytes()));
    let body_hash = span.body_hash().map(str::to_owned);
    (
        canonical,
        PinnedSymbol {
            file: span.file.as_str().to_string(),
            signature_hash,
            body_hash,
        },
    )
}

/// Pin entry for an anchored `code` symbol: its file and signature hash, never its body.
pub(crate) fn pin_signature_entry(span: &SymbolSpan) -> (String, PinnedSignature) {
    let canonical = span.canonical_name().into_owned();
    (
        canonical,
        PinnedSignature {
            file: span.file.as_str().to_string(),
            signature_hash: span.signature().map(|sig| blake3_hex(sig.as_bytes())),
        },
    )
}

use crate::drift::PinnedChangeKind;

struct PinVerifier<'a> {
    bound: &'a BoundWorkspace<'a>,
    canon_root: Option<PathBuf>,
    coverage: PinnedCoverage,
    diagnostics: Vec<Diagnostic>,
    /// Pin entries the live bindings matched, so leftover entries can be reported.
    matched: BTreeSet<(EntityKey, PinnedChangeKind, String)>,
    /// Entities with a symbol anchor that did not resolve; their leftover signature and verifier
    /// symbol entries are not reported because `bind/broken-anchor` already is.
    unresolved: BTreeSet<EntityKey>,
    /// Bound signatures missing from the pin file, grouped by `(file, canonical_name)` so a symbol
    /// bound by several entities yields one `pin/needs-update` warning.
    unpinned_signatures: BTreeMap<(String, String), BTreeMap<EntityKey, (String, usize)>>,
}

impl<'a> PinVerifier<'a> {
    fn new(bound: &'a BoundWorkspace<'a>) -> Self {
        let canon_root = bound.repo_root().and_then(|r| r.canonicalize().ok());
        Self {
            bound,
            canon_root,
            coverage: PinnedCoverage::default(),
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

        for entity in graph.entities.values() {
            let entity_key = &entity.key;
            let pinned = pin.entities.get(entity_key);

            if entity_key.kind.is_anchorable() && has_source {
                for sym in graph.symbol_refs(entity_key) {
                    let (AnchorResolution::Unique(span), _) =
                        self.bound.resolve_symbol_for(entity_key, sym)
                    else {
                        self.unresolved.insert(entity_key.clone());
                        continue;
                    };
                    self.verify_signature(entity, sym, span, pinned.map(|e| &e.signatures));
                }
            }

            for check in graph.verifier_refs(entity_key) {
                match check {
                    VerifierRef::File(file_ref) => {
                        self.verify_verifier_file(
                            entity,
                            &file_ref.path,
                            pinned.map(|e| &e.verifier_files),
                        );
                    }
                    VerifierRef::Symbol(sym) => {
                        if !has_source {
                            continue;
                        }
                        let (AnchorResolution::Unique(span), _) =
                            self.bound.resolve_verification_symbol(sym)
                        else {
                            self.unresolved.insert(entity_key.clone());
                            continue;
                        };
                        self.verify_verifier_symbol(
                            entity,
                            sym,
                            span,
                            pinned.map(|e| &e.verifier_symbols),
                        );
                    }
                    VerifierRef::Label(_) => {}
                }
            }

            if has_source {
                self.verify_labels(entity, pinned);
            }
        }

        self.report_unpinned_signatures();
        self.report_leftover_entries(pin, has_source);

        PinVerifyOutcome {
            diagnostics: self.diagnostics,
            coverage: self.coverage,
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

    /// Report pin entries that no live binding matched, so a clean `ael check --strict` means
    /// `ael pin` would not change the pin file.
    fn report_leftover_entries(&mut self, pin: &Pinfile, has_source: bool) {
        let graph = self.bound.graph();
        for (entity_key, entry) in &pin.entities {
            let skip_symbols = !has_source || self.unresolved.contains(entity_key);
            let sections = [
                (
                    PinnedChangeKind::Signature,
                    entry.signatures.keys().collect::<Vec<_>>(),
                    skip_symbols,
                ),
                (
                    PinnedChangeKind::VerifierSymbol,
                    entry.verifier_symbols.keys().collect(),
                    skip_symbols,
                ),
                (
                    PinnedChangeKind::VerifierFile,
                    entry.verifier_files.keys().collect(),
                    false,
                ),
                (
                    PinnedChangeKind::Label,
                    entry.labels.keys().collect(),
                    !has_source,
                ),
            ];
            for (section, keys, skip) in sections {
                if skip {
                    continue;
                }
                for key in keys {
                    if self
                        .matched
                        .contains(&(entity_key.clone(), section, key.clone()))
                    {
                        continue;
                    }
                    let target = match section {
                        PinnedChangeKind::Label => format!("`@ael-label {key}`"),
                        _ => format!("`{key}`"),
                    };
                    let loc = graph.entities.get(entity_key).and_then(|e| e.loc.clone());
                    self.needs_pin(
                        entity_key,
                        format!(
                            "`{PINS_REL_PATH}` records the {} {target} for {entity_key}, but the spec no longer binds it. Run `ael pin`.",
                            section.noun()
                        ),
                        loc,
                    );
                }
            }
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
        let (Some(spec_dir), Some(canon_root)) =
            (self.bound.spec_dir(), self.canon_root.as_deref())
        else {
            return;
        };
        let Ok(canon) = spec_dir.resolve_local_file_with_canon(canon_root, rel_path) else {
            return;
        };
        let Ok(bytes) = fs::read(&canon) else {
            return;
        };
        match pinned_files.and_then(|files| files.get(rel_path)) {
            Some(pinned_file) => {
                if blake3_hex(&bytes) != pinned_file.content_hash {
                    self.mismatch(
                        Rule::DriftVerifierModified,
                        entity_key,
                        format!(
                            "verifier file `{rel_path}` for {entity_key} changed since `{PINS_REL_PATH}`"
                        ),
                        Self::loc_for(rel_path, 1),
                    );
                }
            }
            None => self.needs_pin(
                entity_key,
                format!(
                    "verifier file `{rel_path}` on {entity_key} is not in `{PINS_REL_PATH}`. Run `ael pin`."
                ),
                entity.loc.clone(),
            ),
        }
    }

    fn verify_signature(
        &mut self,
        entity: &Entity,
        sym: &SymbolRef,
        span: &SymbolSpan,
        pinned_signatures: Option<&BTreeMap<String, PinnedSignature>>,
    ) {
        let entity_key = &entity.key;
        let canonical = span.canonical_name().into_owned();
        let loc = Self::loc_for(span.file.as_str(), span.start_line() as u64);
        let Some((pinned_key, pinned)) =
            pinned_signatures.and_then(|sigs| find_pinned_symbol(sigs, &canonical, span))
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
        self.coverage
            .symbols
            .insert((span.file.as_str().to_string(), canonical));

        let (_, live) = pin_signature_entry(span);
        if live.signature_hash != pinned.signature_hash {
            self.mismatch(
                Rule::DriftSignatureChanged,
                entity_key,
                format!(
                    "signature of anchored symbol `{sym}` for {entity_key} changed since `{PINS_REL_PATH}` in `{}`",
                    span.file
                ),
                loc,
            );
        } else if live.file != pinned.file {
            self.needs_pin(
                entity_key,
                format!(
                    "anchored symbol `{sym}` for {entity_key} moved from `{}` to `{}` since `{PINS_REL_PATH}`. Its signature is unchanged. Run `ael pin`.",
                    pinned.file, span.file
                ),
                loc,
            );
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
        let canonical = span.canonical_name().into_owned();
        let Some((pinned_key, pinned_sym)) =
            pinned_symbols.and_then(|symbols| find_pinned_symbol(symbols, &canonical, span))
        else {
            self.needs_pin(
                entity_key,
                format!(
                    "verifier symbol `{sym}` on {entity_key} is not in `{PINS_REL_PATH}`. Run `ael pin`."
                ),
                entity.loc.clone(),
            );
            return;
        };
        self.matched.insert((
            entity_key.clone(),
            PinnedChangeKind::VerifierSymbol,
            pinned_key.clone(),
        ));
        self.coverage
            .symbols
            .insert((span.file.as_str().to_string(), canonical));

        let live_sig = span.signature().map(|sig| blake3_hex(sig.as_bytes()));
        let live_body = span.body_hash();
        let sig_changed =
            pinned_sym.signature_hash.is_some() && live_sig != pinned_sym.signature_hash;
        let file_moved = span.file.as_str() != pinned_sym.file;
        let body_changed =
            pinned_sym.body_hash.is_some() && live_body != pinned_sym.body_hash.as_deref();
        if sig_changed || file_moved || body_changed {
            let detail = if file_moved {
                format!("moved from `{}` to `{}`", pinned_sym.file, span.file)
            } else {
                format!("modified in `{}`", span.file)
            };
            self.mismatch(
                Rule::DriftVerifierModified,
                entity_key,
                format!("verifier `{sym}` for {entity_key} {detail} since `{PINS_REL_PATH}`"),
                Self::loc_for(span.file.as_str(), span.start_line() as u64),
            );
        }
    }

    fn verify_labels(&mut self, entity: &Entity, pinned: Option<&PinnedEntity>) {
        let entity_key = &entity.key;
        let local_labels = self.bound.graph().label_refs(entity_key);
        if local_labels.is_empty() {
            return;
        }
        let scoped_files = self.bound.verifier_scoped_files(entity_key);
        for label in local_labels {
            self.matched.insert((
                entity_key.clone(),
                PinnedChangeKind::Label,
                label.tag.clone(),
            ));
            let all_live = self
                .bound
                .index()
                .resolve_label(&scoped_files, label.as_str());
            let live_labels: Vec<_> = all_live
                .iter()
                .copied()
                .filter(|l| l.scope_hash.is_some())
                .collect();
            if live_labels.is_empty() {
                if let Some(first_unscoped) = all_live.first()
                    && let Some(pinned_label) = pinned.and_then(|e| e.labels.get(&label.tag))
                    && !pinned_label.scope_hashes.is_empty()
                {
                    self.coverage
                        .labels
                        .insert((entity_key.clone(), label.as_str().to_string()));
                    self.mismatch(
                        Rule::DriftLabelModified,
                        entity_key,
                        format!(
                            "labeled critical section `@ael-label {}` for {entity_key} lost its protected AST scope vs `{PINS_REL_PATH}` in `{}`",
                            first_unscoped.tag, first_unscoped.file
                        ),
                        Self::loc_for(first_unscoped.file.as_str(), first_unscoped.line as u64),
                    );
                }
                continue;
            }

            let Some(pinned_label) = pinned.and_then(|e| e.labels.get(&label.tag)) else {
                self.needs_pin(
                    entity_key,
                    format!(
                        "label `@ael-label {}` on {entity_key} is not in `{PINS_REL_PATH}`. Run `ael pin`.",
                        label.tag
                    ),
                    entity.loc.clone(),
                );
                continue;
            };

            if pinned_label.scope_hashes.is_empty() {
                continue;
            }

            self.coverage
                .labels
                .insert((entity_key.clone(), label.tag.clone()));

            let diff = diff_label_scope_hashes(
                pinned_label.scope_hashes.iter().map(String::as_str),
                &live_labels,
            );
            for live_label in &diff.modified {
                self.mismatch(
                    Rule::DriftLabelModified,
                    entity_key,
                    format!(
                        "labeled critical section `@ael-label {}` for {entity_key} modified since `{PINS_REL_PATH}` in `{}`",
                        live_label.tag, live_label.file
                    ),
                    Self::loc_for(live_label.file.as_str(), live_label.line as u64),
                );
            }
            if diff.modified.is_empty() && diff.has_missing_occurrences {
                let loc_label = live_labels[0];
                self.mismatch(
                    Rule::DriftLabelModified,
                    entity_key,
                    format!(
                        "labeled critical section `@ael-label {}` for {entity_key} has fewer occurrences than recorded in `{PINS_REL_PATH}`",
                        loc_label.tag
                    ),
                    Self::loc_for(loc_label.file.as_str(), loc_label.line as u64),
                );
            }
        }
    }
}

impl BoundWorkspace<'_> {
    /// Compute a deterministic [`Pinfile`] snapshot (BLAKE3 digests) for all currently bound
    /// local `code` symbol signatures, verifier files and symbols, and `@ael-label` anchors, reusing
    /// memoized component ownership tables.
    #[must_use]
    pub fn compute_pins(&self) -> Pinfile {
        let mut pin = Pinfile::new();
        let spec_dir = self.spec_dir();
        let canon_root = self.repo_root().and_then(|r| r.canonicalize().ok());
        let graph = self.graph();
        let index = self.index();

        for entity in graph.entities.values() {
            let mut entry = PinnedEntity::default();

            if entity.key.kind.is_anchorable() && index.has_source() {
                for sym in graph.symbol_refs(&entity.key) {
                    if let (AnchorResolution::Unique(span), _) =
                        self.resolve_symbol_for(&entity.key, sym)
                    {
                        let (canonical, pinned) = pin_signature_entry(span);
                        entry.signatures.insert(canonical, pinned);
                    }
                }
            }

            for check in graph.verifier_refs(&entity.key) {
                match check {
                    VerifierRef::File(file_ref) => {
                        if let Some(dir) = spec_dir
                            && let Some((path, pinned_file)) =
                                pin_file_entry(dir, canon_root.as_deref(), &file_ref.path)
                        {
                            entry.verifier_files.insert(path, pinned_file);
                        }
                    }
                    VerifierRef::Symbol(sym) => {
                        if index.has_source()
                            && let (AnchorResolution::Unique(span), _) =
                                self.resolve_verification_symbol(sym)
                        {
                            let (canonical, pinned_sym) = pin_symbol_entry(span);
                            entry.verifier_symbols.insert(canonical, pinned_sym);
                        }
                    }
                    VerifierRef::Label(_) => {}
                }
            }

            if index.has_source() {
                let local_labels = graph.label_refs(&entity.key);
                if !local_labels.is_empty() {
                    let scoped_files = self.verifier_scoped_files(&entity.key);
                    for label in local_labels {
                        let mut scope_hashes: Vec<String> = index
                            .resolve_label(&scoped_files, label.as_str())
                            .into_iter()
                            .filter_map(|l| l.scope_hash.clone())
                            .collect();
                        scope_hashes.sort();
                        if !scope_hashes.is_empty() {
                            entry
                                .labels
                                .insert(label.tag.clone(), PinnedLabel { scope_hashes });
                        }
                    }
                }
            }

            if !entry.is_empty() {
                pin.entities.insert(entity.key.clone(), entry);
            }
        }

        pin
    }

    /// Verify the live workspace against a loaded [`Pinfile`] (pass an empty one when
    /// `.ael/ael.pins` is missing).
    ///
    /// - `code` symbol `signature_hash` mismatch → [`Rule::DriftSignatureChanged`] (error).
    /// - verifier symbol (`file`, `signature_hash`, or `body_hash`) or verifier file
    ///   (`content_hash`) mismatch → [`Rule::DriftVerifierModified`] (error).
    /// - Label `scope_hashes` multiset mismatch → [`Rule::DriftLabelModified`] (error).
    /// - Bound signature, verifier, or label absent from the pin file, a `code` symbol that moved
    ///   files with an unchanged signature, or a pin entry the spec no longer binds →
    ///   [`Rule::PinNeedsUpdate`] (warning; fails `--strict`).
    pub(crate) fn verify_pins(&self, pin: &Pinfile) -> PinVerifyOutcome {
        PinVerifier::new(self).verify_all(pin)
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
                (edge.rel == EdgeRel::Governs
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
