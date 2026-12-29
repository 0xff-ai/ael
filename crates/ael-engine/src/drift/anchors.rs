//! Component ownership glob, scoped code anchor, and `impl.Bind.verifiers` verification on
//! [`BoundWorkspace`].

use std::collections::BTreeSet;
use std::path::PathBuf;

use ael_ast::normalize_repo_path;
use ael_model::{
    CodeRef, Diagnostic, EdgeRel, EntityKey, EntityKind, GoverningDecision, Graph, Rule,
    VerifierRef,
};

use crate::anchor_recipe::AnchorScope;
use crate::bound::{AnchorLoc, BoundWorkspace, ResolvedCodeAnchor, ResolvedVerifier};
use crate::spec_fs::SpecDir;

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
    /// anchors against this bound workspace (including source-free `impl.File(...)` verifiers when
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
                                .with_loc(graph.code_loc(&entity.key, raw)),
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
                                .with_loc(graph.code_loc(&entity.key, raw)),
                            );
                        }
                        (
                            CodeRef::Symbol(sym),
                            ResolvedCodeAnchor::Symbol {
                                resolution,
                                matches,
                            },
                        ) if expect_source => {
                            let scope = AnchorScope::Code(owned_files);
                            let detail = match resolution {
                                AnchorLoc::Unique(_) => continue,
                                AnchorLoc::Missing => format!(
                                    "matches no production declaration{}",
                                    scope.near_symbols(index, sym).guidance()
                                ),
                                AnchorLoc::Ambiguous => {
                                    scope.format_ambiguity(index, &self.spans_at(matches))
                                }
                            };
                            findings.push(
                                Diagnostic::new(
                                    Rule::BindBrokenAnchor,
                                    format!("{} symbol anchor `{sym}` {detail}", entity.key),
                                )
                                .with_entity(entity.key.clone())
                                .with_loc(graph.code_loc(&entity.key, raw)),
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
                            let scope = AnchorScope::Code(owned_files);
                            let detail = match resolution {
                                AnchorLoc::Unique(_) => continue,
                                AnchorLoc::Missing => format!(
                                    "matches no declaration{}",
                                    scope.near_symbols(index, sym).guidance()
                                ),
                                AnchorLoc::Ambiguous => {
                                    scope.format_ambiguity(index, &self.spans_at(matches))
                                }
                            };
                            findings.push(
                                Diagnostic::new(
                                    Rule::BindBrokenAnchor,
                                    format!("{} symbol anchor `{sym}` {detail}", entity.key),
                                )
                                .with_entity(entity.key.clone())
                                .with_loc(graph.code_loc(&entity.key, raw)),
                            );
                        }
                        (CodeRef::File(file), ResolvedCodeAnchor::File { .. }) => {
                            if let Err(detail) =
                                self.check_local_file(canon_root.as_ref(), &file.path)
                            {
                                let guidance = AnchorScope::Code(owned_files)
                                    .near_files(index, &file.path)
                                    .guidance();
                                findings.push(
                                    Diagnostic::new(
                                        Rule::BindBrokenAnchor,
                                        format!(
                                            "{} file anchor `{}`: {detail}{guidance}",
                                            entity.key, file.path
                                        ),
                                    )
                                    .with_entity(entity.key.clone())
                                    .with_loc(graph.code_loc(&entity.key, raw)),
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }

            if !entity_bindings.verifiers.is_empty() {
                for (raw, detail) in self.evaluate_binding_checks(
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
                        .with_loc(graph.verifier_loc(&entity.key, raw)),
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

    /// Every verifier that does not resolve, with what is wrong with it.
    fn evaluate_binding_checks<'v>(
        &self,
        raw_verifiers: &'v [VerifierRef],
        verifiers: &[ResolvedVerifier],
        expect_source: bool,
    ) -> Vec<(&'v VerifierRef, String)> {
        let index = self.index();
        let mut missing = Vec::new();

        for (raw, item) in raw_verifiers.iter().zip(verifiers) {
            let detail = match (raw, item) {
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
                    let scope = AnchorScope::Verification;
                    match resolution {
                        AnchorLoc::Unique(_) => continue,
                        AnchorLoc::Missing => format!(
                            "missing `verifiers` symbol `{sym}`{}",
                            scope.near_symbols(index, sym).guidance()
                        ),
                        AnchorLoc::Ambiguous => format!(
                            "ambiguous `verifiers` symbol `{sym}` ({})",
                            scope.format_ambiguity(index, &self.spans_at(matches))
                        ),
                    }
                }
                (VerifierRef::File(file), ResolvedVerifier::File { .. }) => {
                    let Err(detail) = self.check_verifier_file(&file.path) else {
                        continue;
                    };
                    let guidance = AnchorScope::Verification
                        .near_files(index, &file.path)
                        .guidance();
                    format!("`verifiers` file `{}`: {detail}{guidance}", file.path)
                }
                _ => continue,
            };
            missing.push((raw, detail));
        }

        missing
    }
}
