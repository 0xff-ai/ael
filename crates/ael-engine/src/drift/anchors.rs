//! Component ownership glob, scoped code anchor, and `impl.Bind.verifiers` verification on
//! [`BoundWorkspace`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ael_ast::{LabelSpan, normalize_repo_path};
use ael_model::{
    CodeRef, Diagnostic, EdgeRel, EntityKey, EntityKind, GoverningDecision, Graph, Rule, SymbolRef,
    VerifierRef,
};

use crate::anchor_recipe::{AnchorScope, file_recipe, near_labels, recipe_guidance};
use crate::bound::{
    AnchorLoc, AnchorResolution, BoundWorkspace, ResolvedCodeAnchor, ResolvedVerifier,
};
use crate::spec_fs::SpecDir;

/// Result of comparing live `@ael-label` scope hashes against a baseline multiset.
pub(crate) struct LabelHashDiff<'a> {
    /// Live labels whose `scope_hash` did not match an available occurrence in the baseline.
    pub modified: Vec<&'a LabelSpan>,
    /// True when baseline occurrences remained unmatched (reduced/deleted occurrences).
    pub has_missing_occurrences: bool,
}

/// Compare `live_labels` against a baseline multiset of `expected_hashes`.
pub(crate) fn diff_label_scope_hashes<'a, 'b>(
    expected_hashes: impl IntoIterator<Item = &'b str>,
    live_labels: &[&'a LabelSpan],
) -> LabelHashDiff<'a> {
    let mut remaining: BTreeMap<&'b str, usize> = BTreeMap::new();
    for hash in expected_hashes {
        *remaining.entry(hash).or_default() += 1;
    }

    let mut modified = Vec::new();
    for &live in live_labels {
        let matched = live.scope_hash.as_deref().is_some_and(|h| {
            if let Some(count) = remaining.get_mut(h)
                && *count > 0
            {
                *count -= 1;
                return true;
            }
            false
        });
        if !matched {
            modified.push(live);
        }
    }

    let has_missing_occurrences = remaining.values().any(|&c| c > 0);
    LabelHashDiff {
        modified,
        has_missing_occurrences,
    }
}

pub(crate) fn is_missing_repo_file(bound: &BoundWorkspace<'_>, path: &str) -> bool {
    let norm = normalize_repo_path(path);
    !SpecDir::is_safe_relative_path(norm.as_ref()) || !bound.repo_files().contains(norm.as_ref())
}

pub(crate) fn governing_decision(graph: &Graph, key: &EntityKey) -> Option<GoverningDecision> {
    GoverningDecision::from_entity(graph.entities.get(key)?)
}

impl BoundWorkspace<'_> {
    /// Decisions governing an entity or its immediate owning component.
    #[must_use]
    pub fn scoped_governing_decisions(&self, entity: &EntityKey) -> Vec<GoverningDecision> {
        let graph = self.graph();
        let Some(owner) = self.component(entity) else {
            return graph.decisions_for(entity);
        };
        let keys: BTreeSet<_> = [entity, owner]
            .into_iter()
            .flat_map(|key| graph.incoming(key))
            .filter(|edge| edge.rel == EdgeRel::Affects && edge.src.kind == EntityKind::Decision)
            .map(|edge| &edge.src)
            .collect();
        keys.into_iter()
            .filter_map(|key| governing_decision(graph, key))
            .collect()
    }

    /// Verify component ownership globs, scoped code anchors, and typed `impl.Bind.verifiers`
    /// anchors against this bound workspace (including source-free `impl.file(...)` verifiers when
    /// constructed with a `repo_root`).
    #[must_use]
    pub fn verify_anchors(&self) -> Vec<Diagnostic> {
        self.verify_anchors_expecting_source(self.index().has_source())
    }

    /// Like [`Self::verify_anchors`], allowing callers to pass `expect_source = true` whenever
    /// either the live index, a comparison baseline index, or `.ael/ael.pins` indicates the
    /// repository has anchored source code (so deleting the last source file still triggers
    /// broken-anchor and missing-verifier diagnostics).
    pub(crate) fn verify_anchors_expecting_source(&self, expect_source: bool) -> Vec<Diagnostic> {
        let repo_root = self.repo_root();
        // A source-free architecture example without a repository inventory skips anchor checks.
        if !expect_source && !self.has_inventory() {
            return Vec::new();
        }

        let canon_root = repo_root.map(|root| {
            root.canonicalize()
                .map_err(|e| format!("failed to canonicalize repo root: {e}"))
        });
        let graph = self.graph();
        let index = self.index();
        let resolved_bindings = self.resolved_bindings();
        // Ownership globs are checked against every repository file, not only the parsed files, so
        // an asset-only match (`.lean`, `.cu`, `.yml`) is accepted. The gate stays on `expect_source`:
        // a staged snapshot with no source is partial, and its globs may name unstaged files.

        let mut findings = Vec::new();
        for entity in graph.entities.values() {
            let (Some(bind), Some(entity_bindings)) = (
                graph.impl_bindings.get(&entity.key),
                resolved_bindings.per_entity.get(&entity.key),
            ) else {
                continue;
            };
            if entity.key.kind == EntityKind::Component {
                let owned_files = self.owned_files_for_entity(&entity.key);
                for (raw, item) in bind.code.iter().zip(&entity_bindings.code) {
                    match (raw, item) {
                        (
                            CodeRef::Glob(glob),
                            ResolvedCodeAnchor::Glob {
                                matches_repo: false,
                            },
                        ) if expect_source => {
                            findings.push(
                                Diagnostic::new(
                                    Rule::BindBrokenAnchor,
                                    format!(
                                        "{} ownership glob `{}` matches no repository file",
                                        entity.key, glob.pattern
                                    ),
                                )
                                .with_entity(entity.key.clone())
                                .with_loc(entity.loc.clone()),
                            );
                        }
                        (
                            CodeRef::File(file),
                            ResolvedCodeAnchor::File {
                                exists_in_repo: false,
                            },
                        ) => {
                            findings.push(
                                Diagnostic::new(
                                    Rule::BindBrokenAnchor,
                                    format!(
                                        "{} file anchor `{}` matches no repository file",
                                        entity.key, file.path
                                    ),
                                )
                                .with_entity(entity.key.clone())
                                .with_loc(entity.loc.clone()),
                            );
                        }
                        (
                            CodeRef::Symbol(sym),
                            ResolvedCodeAnchor::Symbol {
                                resolution,
                                matches,
                            },
                        ) if expect_source => {
                            let detail = match resolution {
                                AnchorLoc::Unique(_) => continue,
                                AnchorLoc::Missing => {
                                    "matches no production declaration".to_string()
                                }
                                AnchorLoc::Ambiguous => {
                                    AnchorResolution::format_ambiguity(&self.spans_at(matches))
                                }
                            };
                            let guidance = self.symbol_guidance(
                                AnchorScope::Code(owned_files),
                                sym,
                                canon_root.as_ref(),
                            );
                            findings.push(
                                Diagnostic::new(
                                    Rule::BindBrokenAnchor,
                                    format!(
                                        "{} symbol anchor `{sym}` {detail}{guidance}",
                                        entity.key
                                    ),
                                )
                                .with_entity(entity.key.clone())
                                .with_loc(entity.loc.clone()),
                            );
                        }
                        _ => {}
                    }
                }
            } else if entity.key.kind.is_anchorable() && !entity_bindings.code.is_empty() {
                let owned_files = self.owned_files_for_entity(&entity.key);
                for (raw, item) in bind.code.iter().zip(&entity_bindings.code) {
                    match (raw, item) {
                        (
                            CodeRef::Symbol(sym),
                            ResolvedCodeAnchor::Symbol {
                                resolution,
                                matches,
                            },
                        ) => {
                            if !expect_source {
                                continue;
                            }
                            let detail = match resolution {
                                AnchorLoc::Unique(_) => continue,
                                AnchorLoc::Missing => "matches no declaration".to_string(),
                                AnchorLoc::Ambiguous => {
                                    AnchorResolution::format_ambiguity(&self.spans_at(matches))
                                }
                            };
                            let guidance = self.symbol_guidance(
                                AnchorScope::Code(owned_files),
                                sym,
                                canon_root.as_ref(),
                            );
                            findings.push(
                                Diagnostic::new(
                                    Rule::BindBrokenAnchor,
                                    format!(
                                        "{} symbol anchor `{sym}` {detail}{guidance}",
                                        entity.key
                                    ),
                                )
                                .with_entity(entity.key.clone())
                                .with_loc(entity.loc.clone()),
                            );
                        }
                        (CodeRef::File(file), ResolvedCodeAnchor::File { .. }) => {
                            if let Err(detail) =
                                self.check_local_file(canon_root.as_ref(), &file.path)
                            {
                                let guidance = recipe_guidance(
                                    &AnchorScope::Code(owned_files).near_files(index, &file.path),
                                );
                                findings.push(
                                    Diagnostic::new(
                                        Rule::BindBrokenAnchor,
                                        format!(
                                            "{} file anchor `{}`: {detail}{guidance}",
                                            entity.key, file.path
                                        ),
                                    )
                                    .with_entity(entity.key.clone())
                                    .with_loc(entity.loc.clone()),
                                );
                            }
                        }
                        (CodeRef::Label(label), ResolvedCodeAnchor::Label { matches })
                            if expect_source && matches.is_empty() =>
                        {
                            let fallback_scope;
                            let scope = if owned_files.is_empty() {
                                fallback_scope = self.verifier_scoped_files(&entity.key);
                                &fallback_scope
                            } else {
                                owned_files
                            };
                            let guidance =
                                recipe_guidance(&near_labels(index, scope, label.as_str()));
                            findings.push(
                                Diagnostic::new(
                                    Rule::BindBrokenAnchor,
                                    format!(
                                        "{} label anchor `{label}` matches no `@ael-label` comment{guidance}",
                                        entity.key
                                    ),
                                )
                                .with_entity(entity.key.clone())
                                .with_loc(entity.loc.clone()),
                            );
                        }
                        _ => {}
                    }
                }
            }

            if !entity_bindings.verifiers.is_empty() {
                let scoped_files = self.verifier_scoped_files(&entity.key);
                for detail in self.evaluate_binding_checks(
                    canon_root.as_ref(),
                    &scoped_files,
                    &bind.verifiers,
                    &entity_bindings.verifiers,
                    expect_source,
                ) {
                    findings.push(
                        Diagnostic::new(
                            Rule::BindMissingVerifier,
                            format!("{} references {detail}", entity.key),
                        )
                        .with_entity(entity.key.clone())
                        .with_loc(entity.loc.clone()),
                    );
                }
            }
        }
        findings
    }

    /// Count `(resolved_verifiers, total_verifiers)` across all `impl.Bind.verifiers` targets in the graph.
    #[must_use]
    pub fn verifier_counts(&self) -> (usize, usize) {
        let rb = self.resolved_bindings();
        (rb.resolved_verifiers, rb.total_verifiers)
    }

    /// Resolve all indexed production files within the verification/label check scope of `key`,
    /// reusing this workspace's memoized `component_files`.
    #[must_use]
    pub fn verifier_scoped_files(&self, key: &EntityKey) -> BTreeSet<String> {
        let mut scope = VerifierScope {
            graph: self.graph(),
            visited: BTreeSet::new(),
            components: BTreeSet::new(),
        };
        scope.check(key);

        let mut files = BTreeSet::new();
        for cmp in scope.components {
            files.extend(self.owned_files_for_component(cmp).iter().cloned());
        }
        files
    }

    pub(crate) fn check_verifier_file(&self, path: &str) -> Result<(), String> {
        if self.snapshot.missing_verifiers.contains(path) {
            return Err("local file missing".to_owned());
        }
        if self.repo_root().is_none() {
            return self.check_local_file(None, path);
        }
        Ok(())
    }

    fn check_local_file(
        &self,
        canon_root: Option<&Result<PathBuf, String>>,
        target: &str,
    ) -> Result<(), String> {
        if let Some(spec_dir) = self.spec_dir() {
            let canon = match canon_root {
                Some(Ok(path)) => path.as_path(),
                Some(Err(err)) => return Err(err.clone()),
                None => return Err("failed to canonicalize repo root".to_string()),
            };
            spec_dir
                .resolve_local_file_with_canon(canon, target)
                .map(|_| ())
        } else {
            if !SpecDir::is_safe_relative_path(target) {
                return Err(format!(
                    "invalid non-repo-relative path `{target}` (must stay inside repository root)"
                ));
            }
            let norm = normalize_repo_path(target);
            if let Some(err) = self.snapshot.local_file_errors.get(norm.as_ref()) {
                return Err(err.clone());
            }
            if self.snapshot.bytes.contains_key(norm.as_ref())
                || self.repo_files().contains(norm.as_ref())
            {
                Ok(())
            } else {
                Err("local file missing".to_string())
            }
        }
    }

    fn evaluate_binding_checks(
        &self,
        canon_root: Option<&Result<PathBuf, String>>,
        scoped_files: &BTreeSet<String>,
        raw_verifiers: &[VerifierRef],
        verifiers: &[ResolvedVerifier],
        expect_source: bool,
    ) -> Vec<String> {
        let mut missing = Vec::new();

        for (raw, item) in raw_verifiers.iter().zip(verifiers) {
            match (raw, item) {
                (
                    VerifierRef::Symbol(sym),
                    ResolvedVerifier::Symbol {
                        resolution,
                        matches,
                    },
                ) => {
                    if !expect_source {
                        continue;
                    }
                    let detail = match resolution {
                        AnchorLoc::Unique(_) => continue,
                        AnchorLoc::Missing => {
                            format!("missing `verifiers` symbol `{sym}`")
                        }
                        AnchorLoc::Ambiguous => format!(
                            "ambiguous `verifiers` symbol `{sym}` ({})",
                            AnchorResolution::format_ambiguity(&self.spans_at(matches))
                        ),
                    };
                    let guidance = self.symbol_guidance(AnchorScope::Verification, sym, canon_root);
                    missing.push(format!("{detail}{guidance}"));
                }
                (VerifierRef::Label(label), ResolvedVerifier::Label { matches })
                    if expect_source && matches.is_empty() =>
                {
                    let guidance =
                        recipe_guidance(&near_labels(self.index(), scoped_files, label.as_str()));
                    missing.push(format!("missing `verifiers` label `{label}`{guidance}"));
                }
                (VerifierRef::File(file), ResolvedVerifier::File { .. }) => {
                    if let Err(detail) = self.check_verifier_file(&file.path) {
                        let guidance = recipe_guidance(
                            &AnchorScope::Verification.near_files(self.index(), &file.path),
                        );
                        missing.push(format!(
                            "`verifiers` file `{}`: {detail}{guidance}",
                            file.path
                        ));
                    }
                }
                _ => {}
            }
        }

        missing
    }

    fn symbol_guidance(
        &self,
        scope: AnchorScope<'_>,
        symbol: &SymbolRef,
        canon_root: Option<&Result<PathBuf, String>>,
    ) -> String {
        if let Some(file) = &symbol.file
            && ael_langs::builtins()
                .language_for_path(Path::new(file))
                .is_none()
            && self.check_local_file(canon_root, file).is_ok()
        {
            return format!("\n    fix: {}", file_recipe(file));
        }
        recipe_guidance(&scope.near_symbols(self.index(), symbol))
    }
}

struct VerifierScope<'a> {
    graph: &'a Graph,
    visited: BTreeSet<&'a EntityKey>,
    components: BTreeSet<&'a EntityKey>,
}

impl<'a> VerifierScope<'a> {
    fn collect(&mut self, key: &'a EntityKey) {
        self.flow(key, &mut BTreeSet::new());
    }

    /// Collect the components behind `key`, following a Flow through its trigger, steps, watches and
    /// recovery.
    fn flow(&mut self, key: &'a EntityKey, visited_flows: &mut BTreeSet<&'a EntityKey>) {
        if key.kind != EntityKind::Flow {
            self.entity(key);
            return;
        }
        if !visited_flows.insert(key) {
            return;
        }
        for edge in self.graph.outgoing(key) {
            if matches!(
                edge.rel,
                EdgeRel::Trigger | EdgeRel::Steps | EdgeRel::Watches | EdgeRel::Recovers
            ) {
                self.flow(&edge.dst, visited_flows);
            }
        }
    }

    fn check(&mut self, key: &'a EntityKey) {
        if !self.visited.insert(key) {
            return;
        }
        self.collect(key);
        for edge in self.graph.outgoing(key) {
            if edge.rel == EdgeRel::Scope {
                self.collect(&edge.dst);
            }
        }
        for edge in self.graph.incoming(key) {
            match edge.rel {
                EdgeRel::Preserves | EdgeRel::Sanitizes | EdgeRel::Satisfies => {
                    self.collect(&edge.src);
                }
                EdgeRel::Assumes => {
                    if edge.src.kind == EntityKind::Decision {
                        self.decision(&edge.src);
                    } else if matches!(
                        edge.src.kind,
                        EntityKind::Invariant | EntityKind::Constraint | EntityKind::Requirement
                    ) {
                        self.check(&edge.src);
                    }
                }
                EdgeRel::Affects if edge.src.kind == EntityKind::Decision => {
                    self.decision(&edge.src);
                }
                _ => {}
            }
        }
    }

    fn decision(&mut self, dec_key: &'a EntityKey) {
        if !self.visited.insert(dec_key) {
            return;
        }
        for edge in self.graph.outgoing(dec_key) {
            if edge.rel != EdgeRel::Affects {
                continue;
            }
            if matches!(
                edge.dst.kind,
                EntityKind::Invariant | EntityKind::Constraint | EntityKind::Requirement
            ) {
                self.check(&edge.dst);
            } else {
                self.collect(&edge.dst);
            }
        }
    }

    fn entity(&mut self, key: &'a EntityKey) {
        if let Some(cmp) = self.graph.owning_component(key)
            && let Some((cmp_ref, _)) = self.graph.entities.get_key_value(&cmp)
        {
            self.components.insert(cmp_ref);
        } else if key.kind == EntityKind::Interface {
            for edge in self.graph.incoming(key) {
                if edge.rel == EdgeRel::Implements && edge.src.kind == EntityKind::Component {
                    self.components.insert(&edge.src);
                }
            }
        }
    }
}
