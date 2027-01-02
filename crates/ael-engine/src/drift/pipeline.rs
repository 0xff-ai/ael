//! Snapshot evidence, semantic changes, and command-specific drift policy.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ael_ast::{IgnoreFilter, Role, SymbolIndex, SymbolSpan};
use ael_model::{
    CURRENT_PIN_SCHEME, Diagnostic, DiagnosticDetail, EdgeRel, EntityKey, EntityKind, Graph,
    Pinfile, PinnedSignature, Rule, Severity, SourceLoc,
};
use anyhow::{Context, Result};

use crate::bound::BoundWorkspace;
use crate::drift::git_drift::{
    ChangedSignature, DiffDriftResult, InvariantProvenance, PinnedChange, PinnedChangeKind,
    PinnedChangeStatus, changed_signature_spans,
};
use crate::drift::pin::{find_pinned_symbol, pin_signature};
use crate::drift::signature::SignatureDiff;
use crate::drift::workspace::{ForbiddenBoundary, unavailable_probe};
use crate::git::{ChangedLines, DiffTarget, GitRepo, GitRev};
use crate::spec_fs::PINS_REL_PATH;

pub(super) struct ChangedFiles {
    /// Unfiltered Git paths for revision asset checks. Workspace checks supply only scoped paths.
    pub(super) raw: Vec<String>,
    scoped: Vec<String>,
}

pub(crate) struct ChangeEvidence<'a> {
    pub(super) base: &'a GitRev,
    before_index: &'a SymbolIndex,
    before_bound: Option<&'a BoundWorkspace<'a>>,
    after: &'a BoundWorkspace<'a>,
    pub(super) changed_files: ChangedFiles,
    changed_lines: BTreeMap<String, ChangedLines>,
    routing_affected: BTreeSet<&'a str>,
}

impl<'a> ChangeEvidence<'a> {
    /// Check supplies already scoped paths, including candidates for the clean-source cache.
    pub(super) fn for_workspace(
        base: &'a GitRev,
        before_index: &'a SymbolIndex,
        after: &'a BoundWorkspace<'a>,
        scoped: Vec<String>,
    ) -> Self {
        Self {
            base,
            before_index,
            before_bound: None,
            after,
            changed_files: ChangedFiles {
                raw: Vec::new(),
                scoped,
            },
            changed_lines: BTreeMap::new(),
            routing_affected: BTreeSet::new(),
        }
    }

    pub(super) fn for_revisions(
        git: GitRepo<'_>,
        base: &'a GitRev,
        before_bound: &'a BoundWorkspace<'a>,
        after_bound: &'a BoundWorkspace<'a>,
        ignore: &IgnoreFilter,
        head: &DiffTarget,
    ) -> Result<Self> {
        let raw = git
            .changed_files_in(base, head, Some((before_bound.index(), after_bound)))
            .context("listing changed files")?;
        let before = before_bound.index();
        let after = after_bound.index();
        let in_scope = |file: &str| {
            after.is_enabled_source(file)
                && after.classify_path(file) == Role::Production
                && !ignore.is_ignored(file)
        };
        let scoped: Vec<_> = raw.iter().filter(|file| in_scope(file)).cloned().collect();
        let changed_lines = git
            .changed_lines_in(base, head, &scoped, &after_bound.snapshot)
            .context("reading changed line ranges")?;
        let files = ChangedFiles { scoped, raw };
        let changed_set: BTreeSet<_> = files.scoped.iter().map(String::as_str).collect();
        let routing_affected = after_bound
            .routing_and_owner_affected_files(Some(before_bound), before, &files.raw, &changed_set)
            .into_iter()
            .filter(|file| in_scope(file))
            .collect();

        Ok(Self {
            base,
            before_index: before,
            before_bound: Some(before_bound),
            after: after_bound,
            changed_files: files,
            changed_lines,
            routing_affected,
        })
    }
}

pub(crate) enum SemanticChange<'a> {
    Signature(SignatureChange<'a>),
    UnownedFile(Box<Diagnostic>),
    Dependency(Box<DependencyChange>),
    UnavailableProbe(String),
    UndeclaredCall {
        span: &'a SymbolSpan,
        source: &'a EntityKey,
        target: &'a EntityKey,
    },
    InvariantTouched(InvariantTouchedChange<'a>),
}

pub(crate) struct SignatureChange<'a> {
    file: &'a str,
    span: &'a SymbolSpan,
    canonical: String,
    owner: &'a EntityKey,
    /// `None` when no single base declaration can be named as the predecessor.
    diff: Option<SignatureDiff>,
}

pub(crate) struct DependencyChange {
    diagnostic: Diagnostic,
    boundary: ForbiddenBoundary,
    origin: DependencyOrigin,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DependencyOrigin {
    ChangedFile,
    RoutingAffected,
}

pub(crate) struct InvariantTouchedChange<'a> {
    key: &'a EntityKey,
    provenance: InvariantProvenance,
}

impl<'a> ChangeEvidence<'a> {
    pub(crate) fn semantic_changes(&self) -> SemanticChanges<'a> {
        let mut changes = Vec::new();
        if self.changed_files.scoped.is_empty() && self.routing_affected.is_empty() {
            return SemanticChanges(changes);
        }
        let mut touched = BTreeMap::new();
        let mut unavailable = BTreeSet::new();
        let after = self.after;
        let before = self.before_bound;
        for file in &self.changed_files.scoped {
            let imports = before.map(|before| {
                let owners = after.file_components(file);
                let ChangedLines { old, new } = &self.changed_lines[file];
                if owners.is_empty() && before.file_components(file).is_empty() {
                    changes.push(SemanticChange::UnownedFile(Box::new(
                        after.unowned_source(file, "changed "),
                    )));
                }

                before.touched_invariants_for_lines(file, old, &mut touched);
                after.touched_invariants_for_lines(file, new, &mut touched);
                (owners, new)
            });
            if after.index().file(file).is_empty() {
                continue;
            }
            self.changed_signature_owners(file, &mut changes);
            if let Some((owners, new)) = imports {
                after.dependencies(file, None, &mut unavailable, &mut changes);
                after.undeclared_calls(file, &owners, new, &mut changes);
            }
        }
        if let Some(before) = before {
            for file in &self.routing_affected {
                after.dependencies(file, Some(before), &mut unavailable, &mut changes);
            }
        }
        changes.extend(
            unavailable
                .into_iter()
                .map(SemanticChange::UnavailableProbe),
        );
        changes.extend(touched.into_iter().map(|(key, provenance)| {
            SemanticChange::InvariantTouched(InvariantTouchedChange { key, provenance })
        }));
        SemanticChanges(changes)
    }

    fn changed_signature_owners(&self, file: &str, changes: &mut Vec<SemanticChange<'a>>) {
        let mut reported = BTreeSet::new();
        for ChangedSignature { span, before, key } in
            changed_signature_spans(self.before_index.file(file), self.after.index().file(file))
        {
            if !self.after.has_concrete_owner(span) || !reported.insert(key.clone()) {
                continue;
            }
            let diff = before.and_then(|before| {
                SignatureDiff::between((self.before_index, before), (self.after.index(), span))
            });
            for owner in self
                .after
                .concrete_owners(span)
                .filter(|owner| owner.kind != ael_model::EntityKind::Component)
            {
                changes.push(SemanticChange::Signature(SignatureChange::new(
                    span,
                    owner,
                    diff.clone(),
                )));
            }
        }
    }
}

pub(crate) struct SemanticChanges<'a>(Vec<SemanticChange<'a>>);

impl<'a> BoundWorkspace<'a> {
    fn dependencies(
        &self,
        file: &str,
        before: Option<&BoundWorkspace<'_>>,
        unavailable: &mut BTreeSet<String>,
        changes: &mut Vec<SemanticChange<'_>>,
    ) {
        let current = self.file_forbidden_imports(file, Some(unavailable), None);
        if current.is_empty() {
            return;
        }
        // Only newly introduced violations count for a caller whose source did not change.
        let previous = before
            .map(|bound| bound.file_forbidden_imports(file, None, None))
            .unwrap_or_default();
        let known: BTreeSet<_> = previous.iter().map(|(d, b)| b.violation_key(d)).collect();
        for (diagnostic, boundary) in current {
            let change = DependencyChange {
                diagnostic,
                boundary,
                origin: if before.is_some() {
                    DependencyOrigin::RoutingAffected
                } else {
                    DependencyOrigin::ChangedFile
                },
            };
            if change.origin == DependencyOrigin::ChangedFile
                || !known.contains(&change.boundary.violation_key(&change.diagnostic))
            {
                changes.push(SemanticChange::Dependency(Box::new(change)));
            }
        }
    }

    fn undeclared_calls(
        &self,
        file: &str,
        owners: &BTreeSet<&'a EntityKey>,
        lines: &BTreeSet<usize>,
        changes: &mut Vec<SemanticChange<'a>>,
    ) {
        let spans = self.index().file(file);
        let graph = self.graph();
        for &source in owners {
            let uses: BTreeSet<_> = graph
                .outgoing(source)
                .iter()
                .filter(|edge| {
                    edge.rel == EdgeRel::Uses
                        && matches!(edge.dst.kind, EntityKind::Component | EntityKind::Extern)
                })
                .map(|edge| &edge.dst)
                .collect();
            if uses.is_empty() {
                continue;
            }
            let forbids = graph.component_forbids(source);
            let mut reported = BTreeSet::new();
            for span in spans.iter().filter(|span| {
                span.is_import() && span.is_production() && span.span.intersects(lines)
            }) {
                for (target, precedence) in self.import_components(span) {
                    if target == source
                        || forbids.origin(target).is_some()
                        || !precedence.is_primary()
                        || uses.contains(target)
                    {
                        continue;
                    }
                    if reported.insert(target) {
                        changes.push(SemanticChange::UndeclaredCall {
                            span,
                            source,
                            target,
                        });
                    }
                }
            }
        }
    }
}

impl<'a> SignatureChange<'a> {
    pub(super) fn new(
        span: &'a SymbolSpan,
        owner: &'a EntityKey,
        diff: Option<SignatureDiff>,
    ) -> Self {
        Self {
            file: span.file.as_str(),
            span,
            canonical: span.canonical_name().into_owned(),
            owner,
            diff,
        }
    }

    fn saved<'p>(&self, pin: &'p Pinfile, graph: &Graph) -> Option<&'p PinnedSignature> {
        let entry = pin.entry_for(self.owner, graph)?;
        find_pinned_symbol(&entry.signatures, &self.canonical, self.span).map(|(_, saved)| saved)
    }

    fn repinned(&self, pin: &Pinfile, graph: &Graph) -> bool {
        let Some(saved) = self.saved(pin, graph) else {
            return false;
        };
        let span = self.span;
        // A legacy header cannot attest to a changed contract.
        (pin.scheme == CURRENT_PIN_SCHEME
            || span.signature_mode() == Some(ael_ast::SignatureMode::Header))
            && *saved == pin_signature(span, pin.scheme).1
    }

    fn diagnostic(&self, base: &GitRev) -> Diagnostic {
        let Self {
            file,
            span,
            ref canonical,
            owner,
            ref diff,
        } = *self;
        let evidence = diff.as_ref().map(ToString::to_string).unwrap_or_default();
        Diagnostic::new(
            Rule::DriftSignatureChanged,
            format!(
                "signature of concretely anchored symbol `{canonical}` changed vs {} in `{file}` ({owner}){evidence}",
                base
            ),
        )
        .with_entity(owner.clone())
        .with_loc(Some(SourceLoc {
            file: PathBuf::from(file),
            line: span.start_line() as u64,
        }))
    }
}

impl<'a> SemanticChanges<'a> {
    pub(crate) fn single(change: SemanticChange<'a>) -> Self {
        Self(vec![change])
    }

    pub(crate) fn apply_check_policy(
        &self,
        base: &GitRev,
        graph: &Graph,
        pin: Option<&Pinfile>,
        diagnostics: &mut Vec<Diagnostic>,
        groups: &mut super::pin::SignatureGroups,
    ) {
        for change in &self.0 {
            match change {
                SemanticChange::Signature(s)
                    if pin.and_then(|pin| s.saved(pin, graph)).is_none() =>
                {
                    groups.record((s.diagnostic(base), s.canonical.clone()), diagnostics)
                }
                _ => {}
            }
        }
    }

    pub(crate) fn apply_diff_policy(
        &self,
        base: &GitRev,
        graph: &Graph,
        head_pin: Option<&Pinfile>,
        result: &mut DiffDriftResult,
    ) {
        let findings = &mut result.findings;
        for change in &self.0 {
            match change {
                SemanticChange::Signature(s)
                    if head_pin.is_some_and(|pin| s.repinned(pin, graph)) =>
                {
                    let SignatureChange {
                        owner,
                        file,
                        ref canonical,
                        ref diff,
                        ..
                    } = *s;
                    result.pinned_changes.push(PinnedChange {
                        kind: PinnedChangeKind::Signature,
                        status: PinnedChangeStatus::Repinned,
                        entity: owner.clone(),
                        target: canonical.clone(),
                        file: Some(file.to_string()),
                        detail: format!(
                            "signature of `{canonical}` changed and is repinned in `{PINS_REL_PATH}`"
                        ),
                        signature: diff.clone(),
                    });
                }
                SemanticChange::Signature(s) => result
                    .groups
                    .signatures
                    .record((s.diagnostic(base), s.canonical.clone()), findings),
                SemanticChange::UnavailableProbe(path) => findings.push(unavailable_probe(path)),
                SemanticChange::Dependency(dep) => {
                    result
                        .groups
                        .imports
                        .insert(&dep.diagnostic, dep.boundary.clone());
                    findings.push(dep.diagnostic.clone());
                }
                SemanticChange::UndeclaredCall {
                    span,
                    source,
                    target,
                } => {
                    let file = span.file.as_str();
                    let diagnostic = Diagnostic::with_severity(
                        Severity::Warning,
                        Rule::ArchUndeclaredCall,
                        format!(
                            "`{file}` ({source}) imports `{}` ({target}), which is missing from `{source}.uses`",
                            span.imported_module()
                        ),
                    )
                    .with_entity((*source).clone())
                    .with_loc(Some(SourceLoc {
                        file: PathBuf::from(file),
                        line: span.start_line() as u64,
                    }));
                    findings.push(diagnostic);
                }
                SemanticChange::UnownedFile(diag) => findings.push((**diag).clone()),
                SemanticChange::InvariantTouched(change) => {
                    findings.extend(change.diagnostic(graph))
                }
            }
        }
    }
}

impl InvariantTouchedChange<'_> {
    fn diagnostic(&self, graph: &Graph) -> Option<Diagnostic> {
        let Self { key, provenance } = self;
        let invariant = graph.entities.get(*key)?;
        let verifiers = graph.verifiers_for(&invariant.key);
        let hint = if verifiers.is_empty() {
            "no `impl.Bind` verifier linked".to_string()
        } else {
            let formatted: Vec<_> = verifiers
                .iter()
                .map(|c| format!("{}:{}", c.kind, c.target))
                .collect();
            format!("verified by: {}", formatted.join(", "))
        };
        let triggers = provenance.format_triggers();
        let message = if triggers.is_empty() {
            format!("code anchored to {key} changed ({hint})")
        } else {
            format!("code anchored to {key} changed in {triggers} ({hint})")
        };
        let loc = provenance
            .loc
            .as_ref()
            .map(|trigger| trigger.loc.clone())
            .or_else(|| invariant.loc.clone());
        let structured_triggers = provenance.trigger_entries();
        Some(
            Diagnostic::new(Rule::VerifyRerunRequired, message)
                .with_entity(invariant.key.clone())
                .with_loc(loc)
                .with_detail(DiagnosticDetail::InvariantTriggers {
                    triggers: structured_triggers,
                    verifiers,
                }),
        )
    }
}
