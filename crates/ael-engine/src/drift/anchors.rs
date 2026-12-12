//! Component ownership glob, scoped code anchor, and `impl.Bind.verified_by` verification on
//! [`BoundWorkspace`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ael_ast::{LabelSpan, LanguageId, glob_matches};
use ael_model::{
    CodeRef, Diagnostic, EdgeRel, EntityKey, EntityKind, GoverningDecision, Graph,
    MergedImplBinding, Rule, SymbolRef, VerifierRef,
};

use crate::anchor_recipe::{AnchorScope, file_recipe, near_labels, recipe_guidance};
use crate::bound::{AnchorResolution, BoundWorkspace};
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
            .filter(|edge| edge.rel == EdgeRel::Governs && edge.src.kind == EntityKind::Decision)
            .map(|edge| &edge.src)
            .collect();
        keys.into_iter()
            .filter_map(|key| governing_decision(graph, key))
            .collect()
    }

    /// Verify component ownership globs, scoped code anchors, and typed `impl.Bind.verified_by`
    /// anchors against this bound workspace (including source-free `impl.file(...)` verifiers when
    /// constructed with a `repo_root`).
    #[must_use]
    pub fn verify_anchors(&self) -> Vec<Diagnostic> {
        self.verify_anchors_expecting_source(self.index().has_source())
    }

    /// Like [`Self::verify_anchors`], allowing callers to pass `expect_source = true` whenever
    /// either the live index, a comparison baseline index, or `.ael/ael.lock` indicates the
    /// repository has anchored source code (so deleting the last source file still triggers
    /// broken-anchor and missing-verifier diagnostics).
    pub(crate) fn verify_anchors_expecting_source(&self, expect_source: bool) -> Vec<Diagnostic> {
        let repo_root = self.repo_root();
        // A source-free architecture example without repo_root skips source symbol/anchor checks.
        if !expect_source && repo_root.is_none() {
            return Vec::new();
        }

        let canon_root = repo_root.map(|root| {
            root.canonicalize()
                .map_err(|e| format!("failed to canonicalize repo root: {e}"))
        });
        let graph = self.graph();
        let index = self.index();
        // Ownership globs are checked against every repository file, not only the parsed files, so
        // an asset-only match (`.lean`, `.cu`, `.yml`) is accepted. The gate stays on `expect_source`:
        // a staged snapshot with no source is partial, and its globs may name unstaged files.

        let mut findings = Vec::new();
        for entity in graph.entities.values() {
            if expect_source && entity.key.kind == EntityKind::Component {
                for pat in graph.owned_globs(&entity.key) {
                    if !self
                        .repo_files()
                        .paths()
                        .any(|file| glob_matches(pat, file))
                    {
                        findings.push(
                            Diagnostic::new(
                                Rule::BindBrokenAnchor,
                                format!(
                                    "{} ownership glob `{pat}` matches no repository file",
                                    entity.key
                                ),
                            )
                            .with_entity(entity.key.clone())
                            .with_loc(entity.loc.clone()),
                        );
                    }
                }
            }
            if entity.key.kind.is_anchorable() {
                let code_refs = graph.code_refs(&entity.key);
                if !code_refs.is_empty() {
                    let owned_files = self.owned_files_for_entity(&entity.key);
                    for item in code_refs {
                        match item {
                            CodeRef::Symbol(sym) => {
                                if !expect_source {
                                    continue;
                                }
                                let (resolution, matches) =
                                    self.resolve_scoped_symbol_ref(owned_files, sym);
                                let detail = match resolution {
                                    AnchorResolution::Unique(_) => continue,
                                    AnchorResolution::Missing => {
                                        "matches no declaration".to_string()
                                    }
                                    AnchorResolution::Ambiguous => {
                                        AnchorResolution::format_ambiguity(&matches)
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
                            CodeRef::File(file_ref) => {
                                if let Err(detail) =
                                    self.check_local_file(canon_root.as_ref(), &file_ref.path)
                                {
                                    let guidance = recipe_guidance(
                                        &AnchorScope::Code(owned_files)
                                            .near_files(index, &file_ref.path),
                                    );
                                    findings.push(
                                        Diagnostic::new(
                                            Rule::BindBrokenAnchor,
                                            format!(
                                                "{} file anchor `{}`: {detail}{guidance}",
                                                entity.key, file_ref.path
                                            ),
                                        )
                                        .with_entity(entity.key.clone())
                                        .with_loc(entity.loc.clone()),
                                    );
                                }
                            }
                            CodeRef::Label(label_ref) => {
                                if !expect_source {
                                    continue;
                                }
                                if index
                                    .resolve_label(owned_files, label_ref.as_str())
                                    .is_empty()
                                {
                                    let guidance = recipe_guidance(&near_labels(
                                        index,
                                        owned_files,
                                        label_ref.as_str(),
                                    ));
                                    findings.push(
                                        Diagnostic::new(
                                            Rule::BindBrokenAnchor,
                                            format!(
                                                "{} label anchor `{label_ref}` matches no `@ael-label` comment{guidance}",
                                                entity.key
                                            ),
                                        )
                                        .with_entity(entity.key.clone())
                                        .with_loc(entity.loc.clone()),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            if let Some(bind) = graph.impl_bindings.get(&entity.key)
                && bind.has_verifiers()
            {
                let scoped_files = self.verifier_scoped_files(&entity.key);
                for detail in self.evaluate_binding_checks(
                    canon_root.as_ref(),
                    &scoped_files,
                    bind,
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

    /// Count `(resolved_verifiers, total_verifiers)` across all `impl.Bind.verified_by` targets in the graph.
    #[must_use]
    pub fn verifier_counts(&self) -> (usize, usize) {
        let canon_root = self.repo_root().map(|root| {
            root.canonicalize()
                .map_err(|e| format!("failed to canonicalize repo root: {e}"))
        });
        let graph = self.graph();
        let index = self.index();
        let mut resolved = 0usize;
        let mut total = 0usize;

        for entity in graph.entities.values() {
            let Some(bind) = graph.impl_bindings.get(&entity.key) else {
                continue;
            };
            if !bind.has_verifiers() {
                continue;
            }
            let scoped_files = self.verifier_scoped_files(&entity.key);
            for item in &bind.verified_by {
                total += 1;
                let ok = match item {
                    VerifierRef::Symbol(sym) => {
                        matches!(
                            self.resolve_verification_symbol(sym).0,
                            AnchorResolution::Unique(_)
                        )
                    }
                    VerifierRef::Label(label) => !index
                        .resolve_label(&scoped_files, label.as_str())
                        .is_empty(),
                    VerifierRef::File(file) => self
                        .check_local_file(canon_root.as_ref(), &file.path)
                        .is_ok(),
                };
                if ok {
                    resolved += 1;
                }
            }
        }

        (resolved, total)
    }

    /// Resolve all indexed production files within the verification/label check scope of `key`,
    /// reusing this workspace's memoized `component_files`.
    #[must_use]
    pub fn verifier_scoped_files(&self, key: &EntityKey) -> BTreeSet<String> {
        let mut components = BTreeSet::new();
        let mut visited = BTreeSet::new();
        collect_check_components(self.graph(), key, &mut visited, &mut components);

        let mut files = BTreeSet::new();
        for cmp in components {
            files.extend(self.owned_files_for_component(cmp).iter().cloned());
        }
        files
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
        } else if SpecDir::is_safe_relative_path(target) && Path::new(target).is_file() {
            Ok(())
        } else {
            Err("local file missing".to_string())
        }
    }

    fn evaluate_binding_checks(
        &self,
        canon_root: Option<&Result<PathBuf, String>>,
        scoped_files: &BTreeSet<String>,
        bind: &MergedImplBinding,
        expect_source: bool,
    ) -> Vec<String> {
        let mut missing = Vec::new();

        for item in &bind.verified_by {
            match item {
                VerifierRef::Symbol(sym) => {
                    if !expect_source {
                        continue;
                    }
                    let (resolution, matches) = self.resolve_verification_symbol(sym);
                    let detail = match resolution {
                        AnchorResolution::Unique(_) => continue,
                        AnchorResolution::Missing => {
                            format!("missing `verified_by` symbol `{sym}`")
                        }
                        AnchorResolution::Ambiguous => format!(
                            "ambiguous `verified_by` symbol `{sym}` ({})",
                            AnchorResolution::format_ambiguity(&matches)
                        ),
                    };
                    let guidance = self.symbol_guidance(AnchorScope::Verification, sym, canon_root);
                    missing.push(format!("{detail}{guidance}"));
                }
                VerifierRef::Label(label) => {
                    if expect_source
                        && self
                            .index()
                            .resolve_label(scoped_files, label.as_str())
                            .is_empty()
                    {
                        let guidance = recipe_guidance(&near_labels(
                            self.index(),
                            scoped_files,
                            label.as_str(),
                        ));
                        missing.push(format!("missing `verified_by` label `{label}`{guidance}"));
                    }
                }
                VerifierRef::File(file) => {
                    if let Err(detail) = self.check_local_file(canon_root, &file.path) {
                        let guidance = recipe_guidance(
                            &AnchorScope::Verification.near_files(self.index(), &file.path),
                        );
                        missing.push(format!(
                            "`verified_by` file `{}`: {detail}{guidance}",
                            file.path
                        ));
                    }
                }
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
            && LanguageId::from_path(Path::new(file)).is_none()
            && self.check_local_file(canon_root, file).is_ok()
        {
            return format!("\n    fix: {}", file_recipe(file));
        }
        recipe_guidance(&scope.near_symbols(self.index(), symbol))
    }
}

/// Collect the components behind `key`, following a Flow through its trigger, steps, watches and
/// recovery.
fn collect_components<'a>(
    graph: &'a Graph,
    key: &'a EntityKey,
    visited_flows: &mut BTreeSet<&'a EntityKey>,
    components: &mut BTreeSet<&'a EntityKey>,
) {
    if key.kind != EntityKind::Flow {
        collect_entity_components(graph, key, components);
        return;
    }
    if !visited_flows.insert(key) {
        return;
    }
    for edge in graph.outgoing(key) {
        if matches!(
            edge.rel,
            EdgeRel::Trigger | EdgeRel::Steps | EdgeRel::Watches | EdgeRel::Recovers
        ) {
            collect_components(graph, &edge.dst, visited_flows, components);
        }
    }
}

fn collect_check_components<'a>(
    graph: &'a Graph,
    key: &'a EntityKey,
    visited: &mut BTreeSet<&'a EntityKey>,
    components: &mut BTreeSet<&'a EntityKey>,
) {
    if !visited.insert(key) {
        return;
    }
    collect_components(graph, key, &mut BTreeSet::new(), components);
    for edge in graph.outgoing(key) {
        if edge.rel == EdgeRel::Scope {
            collect_components(graph, &edge.dst, &mut BTreeSet::new(), components);
        }
    }
    for edge in graph.incoming(key) {
        match edge.rel {
            EdgeRel::Preserves | EdgeRel::Sanitizes | EdgeRel::Satisfies => {
                collect_components(graph, &edge.src, &mut BTreeSet::new(), components);
            }
            EdgeRel::Assumes => {
                if edge.src.kind == EntityKind::Decision {
                    collect_decision_governed_components(graph, &edge.src, visited, components);
                } else if matches!(
                    edge.src.kind,
                    EntityKind::Invariant | EntityKind::Constraint | EntityKind::Requirement
                ) {
                    collect_check_components(graph, &edge.src, visited, components);
                }
            }
            EdgeRel::Governs if edge.src.kind == EntityKind::Decision => {
                collect_decision_governed_components(graph, &edge.src, visited, components);
            }
            _ => {}
        }
    }
}

fn collect_decision_governed_components<'a>(
    graph: &'a Graph,
    dec_key: &'a EntityKey,
    visited: &mut BTreeSet<&'a EntityKey>,
    components: &mut BTreeSet<&'a EntityKey>,
) {
    if !visited.insert(dec_key) {
        return;
    }
    for edge in graph.outgoing(dec_key) {
        if edge.rel != EdgeRel::Governs {
            continue;
        }
        if matches!(
            edge.dst.kind,
            EntityKind::Invariant | EntityKind::Constraint | EntityKind::Requirement
        ) {
            collect_check_components(graph, &edge.dst, visited, components);
        } else {
            collect_components(graph, &edge.dst, &mut BTreeSet::new(), components);
        }
    }
}

fn collect_entity_components<'a>(
    graph: &'a Graph,
    key: &'a EntityKey,
    components: &mut BTreeSet<&'a EntityKey>,
) {
    if let Some(cmp) = graph.owning_component(key)
        && let Some((cmp_ref, _)) = graph.entities.get_key_value(&cmp)
    {
        components.insert(cmp_ref);
    } else if key.kind == EntityKind::Interface {
        for edge in graph.incoming(key) {
            if edge.rel == EdgeRel::Implements && edge.src.kind == EntityKind::Component {
                components.insert(&edge.src);
            }
        }
    }
}
