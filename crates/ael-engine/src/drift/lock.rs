//! Structural lockfile (`.ael/ael.lock`) computation and verification using BLAKE3 on
//! [`BoundWorkspace`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use ael_ast::SymbolSpan;
use ael_model::{
    Diagnostic, EdgeRel, Entity, EntityKey, EntityKind, GoverningDecision, LockedEntity,
    LockedFile, LockedLabel, LockedSignature, LockedSymbol, Lockfile, Rule, SourceLoc, SymbolRef,
    VerifierRef,
};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::drift::anchors::{diff_label_scope_hashes, governing_decision};
use crate::drift::workspace::{append_other_bindings, primary_symbol_owner};
pub(crate) use crate::spec_fs::LOCK_FILENAME;
pub use crate::spec_fs::LOCK_REL_PATH;
use crate::spec_fs::SpecDir;

/// Coverage record returned by [`BoundWorkspace::verify_lock`] so `HEAD`-based drift checks do
/// not duplicate diagnostics for symbols or labels already governed by `.ael/ael.lock`.
#[derive(Debug, Default)]
pub(crate) struct LockedCoverage {
    /// `(repo_relative_file, canonical_symbol_name)` pairs checked against `.ael/ael.lock`.
    pub symbols: BTreeSet<(String, String)>,
    /// `(entity_key, label_tag)` pairs checked against `.ael/ael.lock`.
    pub labels: BTreeSet<(EntityKey, String)>,
}

/// Full lock verification result.
#[derive(Debug, Default)]
pub(crate) struct LockVerifyOutcome {
    pub diagnostics: Vec<Diagnostic>,
    pub coverage: LockedCoverage,
}

pub(crate) fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// A locked symbol entry that records the file it was found in.
pub(crate) trait LockedInFile {
    fn locked_file(&self) -> &str;
}

impl LockedInFile for LockedSymbol {
    fn locked_file(&self) -> &str {
        &self.file
    }
}

impl LockedInFile for LockedSignature {
    fn locked_file(&self) -> &str {
        &self.file
    }
}

/// Look up a locked symbol by exact canonical name, falling back to a unique relocated entry
/// matching `span.qualified` in a different file so cross-file moves are reported as moves
/// rather than as missing lock entries.
pub(crate) fn find_locked_symbol<'a, V: LockedInFile>(
    locked_map: &'a BTreeMap<String, V>,
    canonical: &str,
    span: &SymbolSpan,
) -> Option<(&'a String, &'a V)> {
    if let Some(exact) = locked_map.get_key_value(canonical) {
        return Some(exact);
    }
    let matches: Vec<(&String, &V)> = locked_map
        .iter()
        .filter(|(locked_canonical, locked_sym)| {
            is_relocation(locked_canonical, locked_sym.locked_file(), span)
        })
        .collect();
    match matches.as_slice() {
        [single] => Some(*single),
        _ => None,
    }
}

/// Whether `span` is the symbol locked as `locked_canonical` in `locked_file`, moved to another
/// file: its qualified name equals the locked name or is a `::`-aligned suffix of it.
pub(crate) fn is_relocation(locked_canonical: &str, locked_file: &str, span: &SymbolSpan) -> bool {
    locked_file != span.file.as_str()
        && (locked_canonical == span.qualified
            || locked_canonical
                .strip_suffix(span.qualified.as_str())
                .is_some_and(|prefix| prefix.ends_with("::")))
}

fn lock_file_entry(
    spec_dir: SpecDir<'_>,
    canon_root: Option<&Path>,
    rel_path: &str,
) -> Option<(String, LockedFile)> {
    let canon_root = canon_root?;
    let canon = spec_dir
        .resolve_local_file_with_canon(canon_root, rel_path)
        .ok()?;
    let bytes = fs::read(&canon).ok()?;
    Some((
        rel_path.to_string(),
        LockedFile {
            content_hash: blake3_hex(&bytes),
        },
    ))
}

/// Lock entry for a verifier symbol: its file, signature hash, and body hash.
pub(crate) fn lock_symbol_entry(span: &SymbolSpan) -> (String, LockedSymbol) {
    let canonical = span.canonical_name().into_owned();
    let signature_hash = span.signature().map(|sig| blake3_hex(sig.as_bytes()));
    let body_hash = span.body_hash().map(str::to_owned);
    (
        canonical,
        LockedSymbol {
            file: span.file.as_str().to_string(),
            signature_hash,
            body_hash,
        },
    )
}

/// Lock entry for an anchored `code` symbol: its file and signature hash, never its body.
pub(crate) fn lock_signature_entry(span: &SymbolSpan) -> (String, LockedSignature) {
    let canonical = span.canonical_name().into_owned();
    (
        canonical,
        LockedSignature {
            file: span.file.as_str().to_string(),
            signature_hash: span.signature().map(|sig| blake3_hex(sig.as_bytes())),
        },
    )
}

/// Section of a [`LockedEntity`] a lock entry lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LockSection {
    Signature,
    VerifierSymbol,
    VerifierFile,
    Label,
}

impl LockSection {
    const fn noun(self) -> &'static str {
        match self {
            Self::Signature => "signature of",
            Self::VerifierSymbol => "verifier symbol",
            Self::VerifierFile => "verifier file",
            Self::Label => "label",
        }
    }
}

struct LockVerifier<'a> {
    bound: &'a BoundWorkspace<'a>,
    canon_root: Option<PathBuf>,
    coverage: LockedCoverage,
    diagnostics: Vec<Diagnostic>,
    /// Lock entries the live bindings matched, so leftover entries can be reported.
    matched: BTreeSet<(EntityKey, LockSection, String)>,
    /// Entities with a symbol anchor that did not resolve; their leftover signature and verifier
    /// symbol entries are not reported because `bind/broken-anchor` already is.
    unresolved: BTreeSet<EntityKey>,
    /// Bound signatures missing from the lock, grouped by `(file, canonical_name)` so a symbol
    /// bound by several entities yields one `drift/needs-lock` warning.
    unlocked_signatures: BTreeMap<(String, String), BTreeMap<EntityKey, (String, usize)>>,
}

impl<'a> LockVerifier<'a> {
    fn new(bound: &'a BoundWorkspace<'a>) -> Self {
        let canon_root = bound.repo_root().and_then(|r| r.canonicalize().ok());
        Self {
            bound,
            canon_root,
            coverage: LockedCoverage::default(),
            diagnostics: Vec::new(),
            matched: BTreeSet::new(),
            unresolved: BTreeSet::new(),
            unlocked_signatures: BTreeMap::new(),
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

    fn needs_lock(&mut self, entity: &EntityKey, message: String, loc: Option<SourceLoc>) {
        self.mismatch(Rule::DriftNeedsLock, entity, message, loc);
    }

    fn verify_all(mut self, lock: &Lockfile) -> LockVerifyOutcome {
        let graph = self.bound.graph();
        let has_source = self.bound.index().has_source();

        for entity in graph.entities.values() {
            let entity_key = &entity.key;
            let locked = lock.entities.get(entity_key);

            if entity_key.kind.is_anchorable() && has_source {
                for sym in graph.symbol_refs(entity_key) {
                    let (AnchorResolution::Unique(span), _) =
                        self.bound.resolve_symbol_for(entity_key, sym)
                    else {
                        self.unresolved.insert(entity_key.clone());
                        continue;
                    };
                    self.verify_signature(entity, sym, span, locked.map(|e| &e.signatures));
                }
            }

            for check in graph.verifier_refs(entity_key) {
                match check {
                    VerifierRef::File(file_ref) => {
                        self.verify_verifier_file(
                            entity,
                            &file_ref.path,
                            locked.map(|e| &e.verifier_files),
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
                            locked.map(|e| &e.verifier_symbols),
                        );
                    }
                    VerifierRef::Label(_) => {}
                }
            }

            if has_source {
                self.verify_labels(entity, locked);
            }
        }

        self.report_unlocked_signatures();
        self.report_leftover_entries(lock, has_source);

        LockVerifyOutcome {
            diagnostics: self.diagnostics,
            coverage: self.coverage,
        }
    }

    fn report_unlocked_signatures(&mut self) {
        for ((file, _), bindings) in std::mem::take(&mut self.unlocked_signatures) {
            let owners: BTreeSet<&EntityKey> = bindings.keys().collect();
            let primary = primary_symbol_owner(&owners);
            let (sym, line) = &bindings[primary];
            let mut diag = Diagnostic::new(
                Rule::DriftNeedsLock,
                format!(
                    "signature of `{sym}` on {primary} is not in `{LOCK_REL_PATH}`. Run `ael lock`."
                ),
            )
            .with_entity(primary.clone())
            .with_loc(Self::loc_for(&file, *line as u64));
            append_other_bindings(&mut diag, owners);
            self.diagnostics.push(diag);
        }
    }

    /// Report lock entries that no live binding matched, so a clean `ael check --strict` means
    /// `ael lock` would not change the lock.
    fn report_leftover_entries(&mut self, lock: &Lockfile, has_source: bool) {
        let graph = self.bound.graph();
        for (entity_key, entry) in &lock.entities {
            let skip_symbols = !has_source || self.unresolved.contains(entity_key);
            let sections = [
                (
                    LockSection::Signature,
                    entry.signatures.keys().collect::<Vec<_>>(),
                    skip_symbols,
                ),
                (
                    LockSection::VerifierSymbol,
                    entry.verifier_symbols.keys().collect(),
                    skip_symbols,
                ),
                (
                    LockSection::VerifierFile,
                    entry.verifier_files.keys().collect(),
                    false,
                ),
                (
                    LockSection::Label,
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
                        LockSection::Label => format!("`@ael-label {key}`"),
                        _ => format!("`{key}`"),
                    };
                    let loc = graph.entities.get(entity_key).and_then(|e| e.loc.clone());
                    self.needs_lock(
                        entity_key,
                        format!(
                            "`{LOCK_REL_PATH}` records the {} {target} for {entity_key}, but the spec no longer binds it. Run `ael lock`.",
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
        locked_files: Option<&BTreeMap<String, LockedFile>>,
    ) {
        let entity_key = &entity.key;
        self.matched.insert((
            entity_key.clone(),
            LockSection::VerifierFile,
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
        match locked_files.and_then(|files| files.get(rel_path)) {
            Some(locked_file) => {
                if blake3_hex(&bytes) != locked_file.content_hash {
                    self.mismatch(
                        Rule::DriftVerifierModified,
                        entity_key,
                        format!(
                            "verifier file `{rel_path}` for {entity_key} changed since `{LOCK_REL_PATH}`"
                        ),
                        Self::loc_for(rel_path, 1),
                    );
                }
            }
            None => self.needs_lock(
                entity_key,
                format!(
                    "verifier file `{rel_path}` on {entity_key} is not in `{LOCK_REL_PATH}`. Run `ael lock`."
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
        locked_signatures: Option<&BTreeMap<String, LockedSignature>>,
    ) {
        let entity_key = &entity.key;
        let canonical = span.canonical_name().into_owned();
        let loc = Self::loc_for(span.file.as_str(), span.start_line() as u64);
        let Some((locked_key, locked)) =
            locked_signatures.and_then(|sigs| find_locked_symbol(sigs, &canonical, span))
        else {
            self.unlocked_signatures
                .entry((span.file.as_str().to_string(), canonical))
                .or_default()
                .insert(entity_key.clone(), (sym.to_string(), span.start_line()));
            return;
        };
        self.matched.insert((
            entity_key.clone(),
            LockSection::Signature,
            locked_key.clone(),
        ));
        self.coverage
            .symbols
            .insert((span.file.as_str().to_string(), canonical));

        let (_, live) = lock_signature_entry(span);
        if live.signature_hash != locked.signature_hash {
            self.mismatch(
                Rule::DriftSignatureChanged,
                entity_key,
                format!(
                    "signature of anchored symbol `{sym}` for {entity_key} changed since `{LOCK_REL_PATH}` in `{}`",
                    span.file
                ),
                loc,
            );
        } else if live.file != locked.file {
            self.needs_lock(
                entity_key,
                format!(
                    "anchored symbol `{sym}` for {entity_key} moved from `{}` to `{}` since `{LOCK_REL_PATH}`. Its signature is unchanged. Run `ael lock`.",
                    locked.file, span.file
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
        locked_symbols: Option<&BTreeMap<String, LockedSymbol>>,
    ) {
        let entity_key = &entity.key;
        let canonical = span.canonical_name().into_owned();
        let Some((locked_key, locked_sym)) =
            locked_symbols.and_then(|symbols| find_locked_symbol(symbols, &canonical, span))
        else {
            self.needs_lock(
                entity_key,
                format!(
                    "verifier symbol `{sym}` on {entity_key} is not in `{LOCK_REL_PATH}`. Run `ael lock`."
                ),
                entity.loc.clone(),
            );
            return;
        };
        self.matched.insert((
            entity_key.clone(),
            LockSection::VerifierSymbol,
            locked_key.clone(),
        ));
        self.coverage
            .symbols
            .insert((span.file.as_str().to_string(), canonical));

        let live_sig = span.signature().map(|sig| blake3_hex(sig.as_bytes()));
        let live_body = span.body_hash();
        let sig_changed =
            locked_sym.signature_hash.is_some() && live_sig != locked_sym.signature_hash;
        let file_moved = span.file.as_str() != locked_sym.file;
        let body_changed =
            locked_sym.body_hash.is_some() && live_body != locked_sym.body_hash.as_deref();
        if sig_changed || file_moved || body_changed {
            let detail = if file_moved {
                format!("moved from `{}` to `{}`", locked_sym.file, span.file)
            } else {
                format!("modified in `{}`", span.file)
            };
            self.mismatch(
                Rule::DriftVerifierModified,
                entity_key,
                format!("verifier `{sym}` for {entity_key} {detail} since `{LOCK_REL_PATH}`"),
                Self::loc_for(span.file.as_str(), span.start_line() as u64),
            );
        }
    }

    fn verify_labels(&mut self, entity: &Entity, locked: Option<&LockedEntity>) {
        let entity_key = &entity.key;
        let local_labels = self.bound.graph().label_refs(entity_key);
        if local_labels.is_empty() {
            return;
        }
        let scoped_files = self.bound.verifier_scoped_files(entity_key);
        for label in local_labels {
            self.matched
                .insert((entity_key.clone(), LockSection::Label, label.tag.clone()));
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
                    && let Some(locked_label) = locked.and_then(|e| e.labels.get(&label.tag))
                    && !locked_label.scope_hashes.is_empty()
                {
                    self.coverage
                        .labels
                        .insert((entity_key.clone(), label.as_str().to_string()));
                    self.mismatch(
                        Rule::DriftLabelModified,
                        entity_key,
                        format!(
                            "labeled critical section `@ael-label {}` for {entity_key} lost its protected AST scope vs `{LOCK_REL_PATH}` in `{}`",
                            first_unscoped.tag, first_unscoped.file
                        ),
                        Self::loc_for(first_unscoped.file.as_str(), first_unscoped.line as u64),
                    );
                }
                continue;
            }

            let Some(locked_label) = locked.and_then(|e| e.labels.get(&label.tag)) else {
                self.needs_lock(
                    entity_key,
                    format!(
                        "label `@ael-label {}` on {entity_key} is not in `{LOCK_REL_PATH}`. Run `ael lock`.",
                        label.tag
                    ),
                    entity.loc.clone(),
                );
                continue;
            };

            if locked_label.scope_hashes.is_empty() {
                continue;
            }

            self.coverage
                .labels
                .insert((entity_key.clone(), label.tag.clone()));

            let diff = diff_label_scope_hashes(
                locked_label.scope_hashes.iter().map(String::as_str),
                &live_labels,
            );
            for live_label in &diff.modified {
                self.mismatch(
                    Rule::DriftLabelModified,
                    entity_key,
                    format!(
                        "labeled critical section `@ael-label {}` for {entity_key} modified since `{LOCK_REL_PATH}` in `{}`",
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
                        "labeled critical section `@ael-label {}` for {entity_key} has fewer occurrences than recorded in `{LOCK_REL_PATH}`",
                        loc_label.tag
                    ),
                    Self::loc_for(loc_label.file.as_str(), loc_label.line as u64),
                );
            }
        }
    }
}

impl BoundWorkspace<'_> {
    /// Compute a deterministic [`Lockfile`] snapshot (BLAKE3 digests) for all currently bound
    /// local `code` symbol signatures, verifier files and symbols, and `@ael-label` anchors, reusing
    /// memoized component ownership tables.
    #[must_use]
    pub fn compute_lock(&self) -> Lockfile {
        let mut lock = Lockfile::new();
        let spec_dir = self.spec_dir();
        let canon_root = self.repo_root().and_then(|r| r.canonicalize().ok());
        let graph = self.graph();
        let index = self.index();

        for entity in graph.entities.values() {
            let mut entry = LockedEntity::default();

            if entity.key.kind.is_anchorable() && index.has_source() {
                for sym in graph.symbol_refs(&entity.key) {
                    if let (AnchorResolution::Unique(span), _) =
                        self.resolve_symbol_for(&entity.key, sym)
                    {
                        let (canonical, locked) = lock_signature_entry(span);
                        entry.signatures.insert(canonical, locked);
                    }
                }
            }

            for check in graph.verifier_refs(&entity.key) {
                match check {
                    VerifierRef::File(file_ref) => {
                        if let Some(dir) = spec_dir
                            && let Some((path, locked_file)) =
                                lock_file_entry(dir, canon_root.as_deref(), &file_ref.path)
                        {
                            entry.verifier_files.insert(path, locked_file);
                        }
                    }
                    VerifierRef::Symbol(sym) => {
                        if index.has_source()
                            && let (AnchorResolution::Unique(span), _) =
                                self.resolve_verification_symbol(sym)
                        {
                            let (canonical, locked_sym) = lock_symbol_entry(span);
                            entry.verifier_symbols.insert(canonical, locked_sym);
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
                                .insert(label.tag.clone(), LockedLabel { scope_hashes });
                        }
                    }
                }
            }

            if !entry.is_empty() {
                lock.entities.insert(entity.key.clone(), entry);
            }
        }

        lock
    }

    /// Verify the live workspace against a loaded [`Lockfile`] (pass an empty one when
    /// `.ael/ael.lock` is missing).
    ///
    /// - `code` symbol `signature_hash` mismatch → [`Rule::DriftSignatureChanged`] (error).
    /// - verifier symbol (`file`, `signature_hash`, or `body_hash`) or verifier file
    ///   (`content_hash`) mismatch → [`Rule::DriftVerifierModified`] (error).
    /// - Label `scope_hashes` multiset mismatch → [`Rule::DriftLabelModified`] (error).
    /// - Bound signature, verifier, or label absent from the lock, a `code` symbol that moved
    ///   files with an unchanged signature, or a lock entry the spec no longer binds →
    ///   [`Rule::DriftNeedsLock`] (warning; fails `--strict`).
    pub(crate) fn verify_lock(&self, lock: &Lockfile) -> LockVerifyOutcome {
        LockVerifier::new(self).verify_all(lock)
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
