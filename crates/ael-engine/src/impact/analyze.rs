//! Dual-snapshot symbol, import-edge, and touched-entity analysis for `ael diff --impact`.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use ael_ast::{DirSource, RepoPath, Role, SymbolIndex, SymbolSpan, normalize_repo_path};
use ael_model::{
    CURRENT_PIN_SCHEME, EdgeRel, EntityKey, EntityKind, Graph, PinState, Pinfile, Rule, SourceLoc,
    Workspace,
};
use itertools::Itertools;

use super::obligations::SnapshotBindings;
use super::{
    DiffImpactInputs, DiffImpactReport, ImpactChangeStatus, ImpactEdgeOrigin, ImpactEvidenceChain,
    ImpactEvidenceEdge, ImpactFileClass, ImpactFileRow, ImpactHonesty, ImpactSide, ImpactSpecState,
    ImpactSymbolChange, ImpactSymbolChangeKind, ImportEdgeChangeKind, ImportEdgeDeclaredStatus,
    ImportEdgeDelta, RawFileChange, UnmodeledChangeKind, UnmodeledChangeRow,
};
use crate::bound::BoundWorkspace;
use crate::error::{EngineError, EngineResult};
use crate::git::{
    ChangedLines, DiffTarget, GitRepo, GitRev, SourceSnapshot, change_is_pure_tree,
    is_safe_relative_path, join_repo_prefix, read_tree_blob_bytes,
};
use crate::refs::ImporterIndex;
use crate::target::file_declarations;

/// Target side for [`raw_file_changes`], sharing an already-opened repository handle.
pub(crate) enum RawChangeTarget<'a> {
    Revision(&'a gix::Tree<'a>),
    Worktree {
        base: &'a GitRev,
        before_index: Option<&'a SymbolIndex>,
        after_bound: &'a BoundWorkspace<'a>,
    },
}

/// Pair identical text files in lexical path order when several share the same bytes.
fn pair_renames(
    added: &mut [RawFileChange],
    deleted: &mut BTreeMap<String, Vec<u8>>,
    snapshot: &SourceSnapshot,
) {
    added.sort_by(|a, b| a.path.cmp(&b.path));
    let mut destinations: HashMap<&[u8], Vec<&mut RawFileChange>> = HashMap::new();
    for file in added.iter_mut().rev() {
        if let Some(bytes) = snapshot.bytes.get(&file.path)
            && !bytes.contains(&0)
        {
            destinations.entry(bytes.as_ref()).or_default().push(file);
        }
    }
    deleted.retain(|path, bytes| {
        let Some(file) = destinations.get_mut(bytes.as_slice()).and_then(Vec::pop) else {
            return true;
        };
        file.old_path = Some(path.clone());
        file.status = ImpactChangeStatus::Renamed;
        false
    });
}

fn is_excluded_dir_path(rel: &str) -> bool {
    rel.split('/')
        .any(|seg| ael_ast::EXCLUDED_DIRS.contains(&seg))
}

fn excluded_worktree_file_exists(repo_root: Option<&Path>, rel: &str) -> bool {
    let Some(root) = repo_root else {
        return false;
    };
    if !is_safe_relative_path(Path::new(rel)) {
        return false;
    }
    let Ok(path) = RepoPath::parse(rel) else {
        return false;
    };
    DirSource::new(root).is_regular_file(&path).unwrap_or(false)
}

/// Enumerate raw Git changes between `base_root_tree` and `target`, with rename detection and
/// captured-snapshot working-tree reads (never raw `std::fs::read`).
pub(crate) fn raw_file_changes(
    git: &GitRepo<'_>,
    repo: &gix::Repository,
    base_root_tree: &gix::Tree<'_>,
    target: RawChangeTarget<'_>,
) -> EngineResult<Vec<RawFileChange>> {
    let prefix = git.repo_prefix(repo);
    let mut out = match target {
        RawChangeTarget::Revision(head_root_tree) => {
            let changes = git
                .diff_trees(
                    repo,
                    base_root_tree,
                    head_root_tree,
                    Some(gix::diff::Rewrites {
                        percentage: None,
                        ..Default::default()
                    }),
                )
                .map_err(EngineError::Git)?;
            let mut out = Vec::new();
            let mut push_change = |loc: &[u8], old: Option<&[u8]>, status: ImpactChangeStatus| {
                let Ok(path) = std::str::from_utf8(loc) else {
                    return;
                };
                let old_path = match old {
                    Some(bytes) => {
                        let Ok(s) = std::str::from_utf8(bytes) else {
                            return;
                        };
                        Some(normalize_repo_path(s).into_owned())
                    }
                    None => None,
                };
                out.push(RawFileChange {
                    path: normalize_repo_path(path).into_owned(),
                    old_path,
                    status,
                });
            };
            for change in changes {
                if change_is_pure_tree(&change) {
                    continue;
                }
                use gix::object::tree::diff::ChangeDetached;
                match change {
                    ChangeDetached::Addition { location, .. } => {
                        push_change(location.as_ref(), None, ImpactChangeStatus::Added);
                    }
                    ChangeDetached::Deletion { location, .. } => {
                        push_change(location.as_ref(), None, ImpactChangeStatus::Deleted);
                    }
                    ChangeDetached::Modification { location, .. } => {
                        push_change(location.as_ref(), None, ImpactChangeStatus::Modified);
                    }
                    ChangeDetached::Rewrite {
                        source_location,
                        location,
                        copy,
                        ..
                    } => {
                        if copy {
                            push_change(location.as_ref(), None, ImpactChangeStatus::Added);
                        } else {
                            push_change(
                                location.as_ref(),
                                Some(source_location.as_ref()),
                                ImpactChangeStatus::Renamed,
                            );
                        }
                    }
                }
            }
            out
        }
        RawChangeTarget::Worktree {
            base,
            before_index,
            after_bound,
        } => {
            let generation = before_index.map(|index| (index, after_bound));
            let changed = git
                .changed_files_in(base, &DiffTarget::Worktree, generation)
                .map_err(EngineError::Git)?;
            let mut modified = Vec::new();
            let mut deleted = BTreeMap::new();
            let mut added = Vec::new();
            for path in changed {
                let norm = normalize_repo_path(&path).into_owned();
                let repo_path = join_repo_prefix(prefix.as_deref(), &norm);
                let old =
                    read_tree_blob_bytes(base_root_tree, &repo_path).map_err(EngineError::Git)?;
                let new_exists = after_bound.repo_files().contains(norm.as_str())
                    || (is_excluded_dir_path(&norm)
                        && excluded_worktree_file_exists(after_bound.repo_root(), &norm));
                match (old, new_exists) {
                    (Some(_), true) => {
                        modified.push(RawFileChange::new(norm, ImpactChangeStatus::Modified))
                    }
                    (Some(old), false) => {
                        deleted.insert(norm, old);
                    }
                    (None, true) => added.push(RawFileChange::new(norm, ImpactChangeStatus::Added)),
                    (None, false) => {}
                }
            }
            pair_renames(&mut added, &mut deleted, &after_bound.snapshot);
            modified.extend(added);
            modified.extend(
                deleted
                    .into_keys()
                    .map(|path| RawFileChange::new(path, ImpactChangeStatus::Deleted)),
            );
            modified
        }
    };
    out.sort_by(|a, b| (&a.path, &a.old_path, a.status).cmp(&(&b.path, &b.old_path, b.status)));
    out.dedup();
    Ok(out)
}

fn signature_changed(before: &SymbolSpan, after: &SymbolSpan) -> bool {
    let before_sig = crate::drift::signature_hash(before, CURRENT_PIN_SCHEME);
    let after_sig = crate::drift::signature_hash(after, CURRENT_PIN_SCHEME);
    match (before_sig, after_sig) {
        (Some(a), Some(b)) => a != b,
        (None, None) => before.signature() != after.signature(),
        _ => true,
    }
}

fn declaration_body_bytes<'a>(span: &SymbolSpan, bytes: &'a [u8]) -> Option<&'a [u8]> {
    let body = span.as_decl()?.body?;
    bytes.get(body.start..body.end)
}

fn compare_declaration_bodies(
    before: &SymbolSpan,
    after: &SymbolSpan,
    before_bytes: Option<&[u8]>,
    after_bytes: Option<&[u8]>,
    sig_changed: bool,
) -> bool {
    let before_body = before_bytes.and_then(|bytes| declaration_body_bytes(before, bytes));
    let after_body = after_bytes.and_then(|bytes| declaration_body_bytes(after, bytes));
    if let (Some(before_body), Some(after_body)) = (before_body, after_body) {
        return before_body != after_body;
    }
    if !sig_changed {
        // Bodyless declarations have no implementation bytes. Layout in their displayed
        // headers isn't a body change when both token fingerprints are available.
        if before.as_decl().is_some_and(|d| d.body.is_none())
            && after.as_decl().is_some_and(|d| d.body.is_none())
            && let (Some(a), Some(b)) = (before.body_hash(), after.body_hash())
        {
            return a != b;
        }
        return before.body_hash() != after.body_hash()
            || before.signature() != after.signature()
            || before.end_line().saturating_sub(before.start_line())
                != after.end_line().saturating_sub(after.start_line());
    }
    false
}

impl ImpactSide<'_, '_, '_> {
    fn preload_bytes(&self, paths: &BTreeSet<String>) -> Cow<'_, BTreeMap<String, Arc<[u8]>>> {
        let Some(tree) = self.revision_tree else {
            return Cow::Borrowed(&self.bound.snapshot.bytes);
        };
        let mut out = BTreeMap::new();
        for path in paths {
            let repo_path = join_repo_prefix(self.repo_prefix, path);
            if let Ok(Some(bytes)) = read_tree_blob_bytes(tree, &repo_path) {
                out.insert(path.clone(), Arc::<[u8]>::from(bytes));
            }
        }
        Cow::Owned(out)
    }
}

impl RawFileChange {
    fn classify(
        &self,
        before: &ImpactSide<'_, '_, '_>,
        after: &ImpactSide<'_, '_, '_>,
    ) -> (ImpactFileClass, Vec<String>, Vec<String>) {
        let old_path = self.old_path.as_deref();
        let primary = if self.status == ImpactChangeStatus::Deleted {
            old_path.unwrap_or(&self.path)
        } else {
            &self.path
        };
        if self.is_spec() {
            return (ImpactFileClass::Spec, Vec::new(), Vec::new());
        }
        let current = if self.status == ImpactChangeStatus::Deleted {
            before
        } else {
            after
        };
        // A workspace manifest can replace a source module at the same path.
        let previous_owners = if before.has_spec
            && let Some(path) = self.paths().0
            && before.index.contains_file(path)
        {
            before
                .bound
                .file_components(path)
                .into_iter()
                .map(ToString::to_string)
                .collect()
        } else {
            Vec::new()
        };
        if current.index.is_manifest(primary) {
            return (ImpactFileClass::NonSource, Vec::new(), previous_owners);
        }
        if ael_langs::builtins()
            .language_for_path(Path::new(primary))
            .is_none()
            && old_path
                .and_then(|path| ael_langs::builtins().language_for_path(Path::new(path)))
                .is_none()
        {
            return (ImpactFileClass::NonSource, Vec::new(), Vec::new());
        }
        let role = current
            .index
            .role(primary)
            .unwrap_or_else(|| current.index.classify_path(primary));
        if current.config.exclude.is_ignored(primary) || role == Role::Irrelevant {
            return (ImpactFileClass::Ignored, Vec::new(), Vec::new());
        }
        if role == Role::Test {
            return (ImpactFileClass::Test, Vec::new(), Vec::new());
        }
        let owners: Vec<String> = if after.has_spec {
            after
                .bound
                .file_components(primary)
                .into_iter()
                .map(ToString::to_string)
                .collect()
        } else {
            Vec::new()
        };
        let class = if after.has_spec && !owners.is_empty() {
            ImpactFileClass::Owned
        } else {
            ImpactFileClass::Unmodeled
        };
        (class, owners, previous_owners)
    }
}

fn pin_edge_state(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    entity: &EntityKey,
    span: &SymbolSpan,
    verifier: bool,
) -> PinState {
    let status = if verifier {
        crate::drift::pin::compare_verifier_symbol_pin(bound, pin, entity, span)
    } else {
        crate::drift::pin::compare_code_symbol_pin(bound, pin, entity, span)
    };
    status.map_or(
        PinState::Unavailable,
        crate::anchor_recipe::AnchorPinStatus::into_pin_state,
    )
}

impl ImpactEvidenceChain {
    /// Keep the binding that led here first, followed by declared facts and pin evidence.
    fn for_entity(
        graph: &Graph,
        entity: &EntityKey,
        mut edges: Vec<ImpactEvidenceEdge>,
        pin: Option<PinState>,
    ) -> Self {
        use ImpactEdgeOrigin::*;
        let mut decisions = BTreeSet::new();
        for edge in graph.outgoing(entity) {
            let origin = match edge.rel {
                EdgeRel::Preserves => DeclaredPreserves,
                EdgeRel::Satisfies => DeclaredSatisfies,
                _ => continue,
            };
            edges.push(ImpactEvidenceEdge::new(
                origin,
                &edge.dst,
                graph.entities.get(&edge.dst).map(|e| e.title.clone()),
            ));
            for decision in graph.incoming(&edge.dst) {
                if decision.rel == EdgeRel::MotivatedBy && decision.src.kind == EntityKind::Decision
                {
                    decisions.insert(&decision.src);
                }
            }
        }
        for verifier in graph.verifier_refs(entity) {
            edges.push(ImpactEvidenceEdge::new(
                DeclaredVerifier,
                verifier.display_target(),
                verifier.purpose().map(str::to_owned),
            ));
        }
        if let Some(binding) = graph.impl_bindings.get(entity) {
            for gap in &binding.gaps {
                edges.push(ImpactEvidenceEdge::new(
                    DeclaredGap,
                    entity,
                    Some(gap.reason.clone()),
                ));
            }
        }
        for edge in graph.incoming(entity) {
            if edge.rel == EdgeRel::Affects && edge.src.kind == EntityKind::Decision {
                decisions.insert(&edge.src);
            }
        }
        for decision in decisions {
            edges.push(ImpactEvidenceEdge::new(
                DeclaredDecision,
                decision,
                graph.entities.get(decision).map(|e| e.title.clone()),
            ));
        }
        if let Some(state) = pin {
            edges.push(ImpactEvidenceEdge::new(
                Pin,
                entity,
                Some(state.to_string()),
            ));
        }
        let meta = graph.entities.get(entity);
        Self {
            target: entity.to_string(),
            title: meta.map(|e| e.title.clone()),
            statement: meta.map(|e| e.statement.clone()),
            edges: edges.into_iter().unique().collect(),
        }
    }

    fn scoped(graph: &Graph, entity: &EntityKey, detail: Option<String>) -> Self {
        let scope = ImpactEvidenceEdge::new(ImpactEdgeOrigin::ComponentScope, entity, detail);
        Self::for_entity(graph, entity, vec![scope], None)
    }
}

/// Source bytes, unified bindings, and reverse importer lookups for one side of a diff.
struct ImpactSnapshot<'a> {
    side: &'a ImpactSide<'a, 'a, 'a>,
    bytes: Cow<'a, BTreeMap<String, Arc<[u8]>>>,
    bindings: SnapshotBindings,
    importers: ImporterIndex<'a>,
}

impl<'a> ImpactSnapshot<'a> {
    fn new(side: &'a ImpactSide<'a, 'a, 'a>, paths: &BTreeSet<String>) -> Self {
        Self {
            side,
            bytes: side.preload_bytes(paths),
            bindings: SnapshotBindings::build(side.bound, side.pin, side.has_spec),
            importers: ImporterIndex::build(side.index),
        }
    }

    fn symbol_change(
        &self,
        change: &RawFileChange,
        file: &str,
        span: &SymbolSpan,
        change_kind: ImpactSymbolChangeKind,
        body_changed: bool,
        old_lines: Option<[usize; 2]>,
    ) -> ImpactSymbolChange {
        let side = self.side;
        let bound = side.bound;
        let graph = bound.graph();
        let is_test = span.is_test() || side.index.role(file) == Some(Role::Test);
        let code_entities: BTreeSet<_> = bound.concrete_owners(span).collect();
        let empty = BTreeSet::new();
        let symbol_verifiers = side
            .has_spec
            .then(|| bound.verifier_entities_for_span_exact(span))
            .flatten()
            .unwrap_or(&empty);
        let file_verifiers = side
            .has_spec
            .then(|| bound.verifier_entities_for_file_or_label(file, None))
            .flatten()
            .unwrap_or(&empty);
        let direct_entities: BTreeSet<_> = code_entities
            .iter()
            .copied()
            .chain(symbol_verifiers)
            .chain(file_verifiers)
            .collect();
        let mut direct_chains = Vec::new();
        for &entity in &direct_entities {
            let mut edges = Vec::new();
            let code = code_entities.contains(entity);
            let verifier = symbol_verifiers.contains(entity);
            if code {
                edges.push(ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredCode,
                    entity,
                    Some(format!("code anchor `{file}#{}`", span.reference_name())),
                ));
            }
            if verifier {
                edges.push(ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredVerifier,
                    entity,
                    Some(format!("verified by `{file}#{}`", span.reference_name())),
                ));
            }
            if file_verifiers.contains(entity) {
                edges.push(ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredVerifier,
                    entity,
                    Some(format!("whole-file verifier (kind: file) `{file}`")),
                ));
            }
            let pin = (code || verifier)
                .then(|| pin_edge_state(side.bound, side.pin, entity, span, !code));
            direct_chains.push(ImpactEvidenceChain::for_entity(graph, entity, edges, pin));
        }

        let mut components = BTreeSet::new();
        if !is_test {
            components.extend(bound.file_components(file).into_iter().cloned());
        }
        for entity in &direct_entities {
            if let Some(component) = graph.owning_component(entity) {
                components.insert(component);
            }
        }
        let mut component_chains = Vec::new();
        for component in &components {
            component_chains.push(ImpactEvidenceChain::scoped(graph, component, None));
            for rule in graph.incoming(component) {
                if rule.rel != EdgeRel::Scope
                    || !matches!(
                        rule.src.kind,
                        EntityKind::Invariant | EntityKind::Constraint
                    )
                {
                    continue;
                }
                component_chains.push(ImpactEvidenceChain::scoped(
                    graph,
                    &rule.src,
                    Some(format!("scoped to `{component}`")),
                ));
            }
        }
        let observed_importers = self.importers.summary(side.index, file, Some(span));
        let observed_detail = if observed_importers.samples.is_empty() {
            observed_importers.note.clone()
        } else {
            format!(
                "{}; samples: {}",
                observed_importers.note,
                observed_importers.samples.join(", ")
            )
        };
        let observed = ImpactEvidenceEdge::new(
            ImpactEdgeOrigin::ObservedImporters,
            format!(
                "{} production, {} test",
                observed_importers.production_count, observed_importers.test_count
            ),
            Some(observed_detail),
        );
        let evidence = std::iter::once(&observed)
            .chain(
                direct_chains
                    .iter()
                    .chain(&component_chains)
                    .flat_map(|chain| &chain.edges),
            )
            .unique()
            .cloned()
            .collect();
        for chains in [&mut direct_chains, &mut component_chains] {
            chains.sort_by(|a, b| (&a.target, &a.edges).cmp(&(&b.target, &b.edges)));
            chains.dedup();
        }
        ImpactSymbolChange {
            file: change.path.clone(),
            old_path: change.old_path.clone(),
            symbol: span.canonical_name().into_owned(),
            kind: span.kind().as_str().to_owned(),
            change: change_kind,
            signature_changed: change_kind == ImpactSymbolChangeKind::SignatureChanged,
            body_changed,
            lines: [span.start_line(), span.end_line()],
            old_lines,
            direct_obligations: direct_chains,
            component_scope_obligations: component_chains,
            evidence,
            observed_importers: Some(observed_importers),
        }
    }

    fn import_edges(&self, file: Option<&str>) -> ImportEdges {
        let mut edges = ImportEdges::new();
        let Some(file) = file.filter(|path| self.side.index.contains_file(path)) else {
            return edges;
        };
        let source_bytes = self.bytes.get(file).map(AsRef::as_ref);
        let all_owners = if self.side.has_spec {
            self.side.bound.primary_file_components(file)
        } else {
            BTreeSet::new()
        };
        let is_mixed_file = self.side.has_spec
            && all_owners.len() > 1
            && !self.side.bound.file_all_symbol_owners(file).is_empty();
        let mut mixed_cache = crate::drift::MixedFileCache::default();
        for imp in self.side.index.file_imports(file) {
            let sample = SourceLoc {
                file: file.into(),
                line: imp.start_line() as u64,
            };
            if self.side.has_spec {
                let sources = if is_mixed_file {
                    self.side
                        .bound
                        .attribute_mixed_import_with_bytes(
                            file,
                            imp,
                            &all_owners,
                            source_bytes,
                            &mut mixed_cache,
                        )
                        .0
                } else {
                    all_owners.clone()
                };
                let targets = self.side.bound.import_components(imp);
                for source in sources {
                    for target in targets.keys() {
                        if source == *target {
                            continue;
                        }
                        edges
                            .entry((source.to_string(), target.to_string()))
                            .or_default()
                            .insert(sample.clone());
                    }
                }
            } else {
                let outcome = self.side.index.resolve_import_for_scan_outcome(imp);
                for (dest, _route) in outcome.resolution.reachable_files(imp) {
                    let dest_file = normalize_repo_path(&dest.file).into_owned();
                    if dest_file == file && imp.uses_canonical_names() {
                        continue;
                    }
                    edges
                        .entry((file.to_owned(), dest_file))
                        .or_default()
                        .insert(sample.clone());
                }
            }
        }
        edges
    }
}

impl RawFileChange {
    fn changed_symbols(
        &self,
        class: ImpactFileClass,
        before: &ImpactSnapshot<'_>,
        after: &ImpactSnapshot<'_>,
    ) -> Vec<ImpactSymbolChange> {
        if matches!(class, ImpactFileClass::Spec | ImpactFileClass::Ignored) {
            return Vec::new();
        }
        let (old_file, new_file) = self.paths();
        let mut groups: BTreeMap<_, [Vec<&SymbolSpan>; 2]> = BTreeMap::new();
        for (side, (index, file)) in [(before.side.index, old_file), (after.side.index, new_file)]
            .into_iter()
            .enumerate()
        {
            let Some(file) = file else { continue };
            for span in file_declarations(index, file, true) {
                groups.entry(span.canonical_name()).or_default()[side].push(span);
            }
        }
        let old_path = old_file.unwrap_or(&self.path);
        let new_path = new_file.unwrap_or(&self.path);
        let old_bytes = old_file
            .and_then(|file| before.bytes.get(file))
            .map(AsRef::as_ref);
        let new_bytes = new_file
            .and_then(|file| after.bytes.get(file))
            .map(AsRef::as_ref);
        let signature = |span: &SymbolSpan| {
            crate::drift::signature_hash(span, CURRENT_PIN_SCHEME)
                .unwrap_or_else(|| span.signature().unwrap_or_default().to_owned())
        };
        let mut rows = Vec::new();
        for [mut before_list, mut after_list] in groups.into_values() {
            for spans in [&mut before_list, &mut after_list] {
                spans.sort_by_key(|span| (span.start_line(), span.end_line()));
            }
            let mut pairs = Vec::new();
            let mut before_rem = Vec::new();
            let mut after_used = vec![false; after_list.len()];
            let mut after_by_sig: BTreeMap<_, Vec<usize>> = BTreeMap::new();
            for (idx, span) in after_list.iter().enumerate().rev() {
                after_by_sig.entry(signature(span)).or_default().push(idx);
            }
            for old in before_list {
                if let Some(idx) = after_by_sig.get_mut(&signature(old)).and_then(Vec::pop) {
                    after_used[idx] = true;
                    pairs.push((old, after_list[idx]));
                } else {
                    before_rem.push(old);
                }
            }
            let mut after_rem: Vec<_> = after_list
                .into_iter()
                .zip(after_used)
                .filter_map(|(span, used)| (!used).then_some(span))
                .collect();
            if before_rem.len() == 1 && after_rem.len() == 1 {
                pairs.push((before_rem.pop().unwrap(), after_rem.pop().unwrap()));
            }
            let ambiguous = !before_rem.is_empty() && !after_rem.is_empty();
            for (old, new) in pairs {
                let sig_changed = signature_changed(old, new);
                let body_changed =
                    compare_declaration_bodies(old, new, old_bytes, new_bytes, sig_changed);
                if !sig_changed && !body_changed {
                    continue;
                }
                let change_kind = if sig_changed {
                    ImpactSymbolChangeKind::SignatureChanged
                } else {
                    ImpactSymbolChangeKind::BodyChanged
                };
                rows.push(after.symbol_change(
                    self,
                    new_path,
                    new,
                    change_kind,
                    body_changed,
                    Some([old.start_line(), old.end_line()]),
                ));
            }
            for old in before_rem {
                rows.push(before.symbol_change(
                    self,
                    old_path,
                    old,
                    if ambiguous {
                        ImpactSymbolChangeKind::Ambiguous
                    } else {
                        ImpactSymbolChangeKind::Deleted
                    },
                    false,
                    Some([old.start_line(), old.end_line()]),
                ));
            }
            for new in after_rem {
                rows.push(after.symbol_change(
                    self,
                    new_path,
                    new,
                    if ambiguous {
                        ImpactSymbolChangeKind::Ambiguous
                    } else {
                        ImpactSymbolChangeKind::Added
                    },
                    false,
                    None,
                ));
            }
        }
        rows
    }

    // Labels and whole-file proofs can change without a declaration hash changing.
    fn verifier_change(
        &self,
        before: &ImpactSnapshot<'_>,
        after: &ImpactSnapshot<'_>,
        tag: Option<&str>,
    ) -> Option<ImpactSymbolChange> {
        let (old, new) = self.paths();
        let mut entities: BTreeSet<&EntityKey> = BTreeSet::new();
        for (snapshot, path) in [(before, old), (after, new)] {
            if snapshot.side.has_spec
                && let Some(found) = path.and_then(|file| {
                    snapshot
                        .side
                        .bound
                        .verifier_entities_for_file_or_label(file, tag)
                })
            {
                entities.extend(found);
            }
        }
        if entities.is_empty() {
            return None;
        }
        let side = if new.is_some() {
            after.side
        } else {
            before.side
        };
        let graph = side.bound.graph();
        let file = &self.path;
        let (kind, symbol, detail) = match tag {
            Some(tag) => (
                "label",
                format!("@ael-label {tag}"),
                format!("verifier label `@ael-label {tag}`"),
            ),
            None => (
                "file",
                file.clone(),
                format!("whole-file verifier (kind: file) `{file}`"),
            ),
        };
        let change_kind = match self.status {
            ImpactChangeStatus::Added => ImpactSymbolChangeKind::Added,
            ImpactChangeStatus::Deleted => ImpactSymbolChangeKind::Deleted,
            _ => ImpactSymbolChangeKind::BodyChanged,
        };
        let direct: Vec<_> = entities
            .into_iter()
            .map(|entity| {
                let edge = ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredVerifier,
                    entity,
                    Some(detail.clone()),
                );
                ImpactEvidenceChain::for_entity(graph, entity, vec![edge], None)
            })
            .collect();
        let evidence = direct
            .iter()
            .flat_map(|chain| &chain.edges)
            .unique()
            .cloned()
            .collect();
        Some(ImpactSymbolChange {
            file: file.to_owned(),
            old_path: None,
            symbol,
            kind: kind.to_owned(),
            change: change_kind,
            signature_changed: false,
            body_changed: false,
            lines: [1, 1],
            old_lines: None,
            direct_obligations: direct,
            component_scope_obligations: Vec::new(),
            evidence,
            observed_importers: None,
        })
    }
}

fn label_hashes<'a>(
    index: &'a SymbolIndex,
    file: Option<&str>,
) -> BTreeMap<&'a str, Vec<Option<&'a str>>> {
    let mut out: BTreeMap<&'a str, Vec<Option<&'a str>>> = BTreeMap::new();
    for label in file.into_iter().flat_map(|f| index.file_labels(f)) {
        out.entry(label.tag.as_str())
            .or_default()
            .push(label.scope_hash.as_deref());
    }
    for hashes in out.values_mut() {
        hashes.sort_unstable();
    }
    out
}

fn changed_label_tags(
    before_index: &SymbolIndex,
    old_file: Option<&str>,
    after_index: &SymbolIndex,
    new_file: Option<&str>,
) -> BTreeSet<String> {
    let before = label_hashes(before_index, old_file);
    let after = label_hashes(after_index, new_file);
    before
        .keys()
        .chain(after.keys())
        .filter(|&tag| before.get(tag) != after.get(tag))
        .map(|&tag| tag.to_owned())
        .collect()
}

type ImportEdges = BTreeMap<(String, String), BTreeSet<SourceLoc>>;
type ImportPair = (Option<String>, Option<String>);

fn declared_status(
    samples: &BTreeSet<SourceLoc>,
    workspace: Option<&Workspace>,
    from: &str,
    to: &str,
) -> ImportEdgeDeclaredStatus {
    let Some(workspace) = workspace else {
        return ImportEdgeDeclaredStatus::NoSpec;
    };
    let graph = &workspace.graph;
    let (Ok(from_key), Ok(to_key)) = (from.parse::<EntityKey>(), to.parse::<EntityKey>()) else {
        return ImportEdgeDeclaredStatus::NoSpec;
    };
    if from_key.kind != EntityKind::Component || to_key.kind != EntityKind::Component {
        return ImportEdgeDeclaredStatus::NoSpec;
    }
    if graph.component_forbids(&from_key).origin(&to_key).is_some() {
        return if workspace.is_waived(Rule::ArchForbiddenDep, &from_key, samples.first()) {
            ImportEdgeDeclaredStatus::Waived
        } else {
            ImportEdgeDeclaredStatus::Forbidden
        };
    }
    let ancestors = graph.component_ancestors(&to_key);
    if graph.outgoing(&from_key).iter().any(|edge| {
        edge.rel == EdgeRel::Uses && (edge.dst == to_key || ancestors.contains(&edge.dst))
    }) {
        ImportEdgeDeclaredStatus::AllowedUses
    } else {
        ImportEdgeDeclaredStatus::Undeclared
    }
}

/// Include unchanged importers whose routing or ownership may have changed.
fn import_pairs(
    changes: &[RawFileChange],
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    raw_paths: &[String],
    in_scope: impl Fn(&str) -> bool,
) -> BTreeSet<ImportPair> {
    let mut edge_pairs = BTreeSet::new();
    let mut changed_paths = BTreeSet::new();
    for change in changes {
        // A batch edit can move a changed file into or out of production.
        let (old, new) = change.paths();
        let old = old.filter(|path| before.index.contains_file(path));
        let new = new.filter(|path| after.index.contains_file(path));
        if old.is_none() && new.is_none() {
            continue;
        }
        changed_paths.extend(old);
        changed_paths.extend(new);
        edge_pairs.insert((old.map(str::to_owned), new.map(str::to_owned)));
    }
    // The new index cannot nominate callers that a manifest removed from production.
    for file in before.index.parsed_files() {
        if !changed_paths.contains(file)
            && (matches!(after.index.role(file), Some(Role::Test | Role::Irrelevant))
                || after.index.is_manifest(file))
            && in_scope(file)
        {
            edge_pairs.insert((Some(file.to_owned()), None));
        }
    }
    for file in after.bound.routing_and_owner_affected_files(
        (before.has_spec && after.has_spec).then_some(before.bound),
        before.index,
        raw_paths,
        &changed_paths,
    ) {
        if in_scope(file) {
            edge_pairs.insert((Some(file.to_owned()), Some(file.to_owned())));
        }
    }
    edge_pairs
}

fn analyze_import_edges(
    edge_pairs: BTreeSet<ImportPair>,
    before: &ImpactSnapshot<'_>,
    after: &ImpactSnapshot<'_>,
) -> (Vec<ImportEdgeDelta>, Vec<ImportEdgeDelta>) {
    let mut added = ImportEdges::new();
    let mut removed = ImportEdges::new();
    let workspace = if after.side.has_spec {
        Some(after.side.workspace)
    } else if before.side.has_spec {
        Some(before.side.workspace)
    } else {
        None
    };

    for (old_path, new_path) in edge_pairs {
        let old = before.import_edges(old_path.as_deref());
        let new = after.import_edges(new_path.as_deref());
        for (out, present, other) in [(&mut added, &new, &old), (&mut removed, &old, &new)] {
            for (key, samples) in present {
                if !other.contains_key(key) {
                    out.entry(key.clone())
                        .or_default()
                        .extend(samples.iter().cloned());
                }
            }
        }
    }
    let to_rows = |map: ImportEdges, change| {
        map.into_iter()
            .map(|((from, to), samples)| ImportEdgeDelta {
                declared_status: declared_status(&samples, workspace, &from, &to),
                from,
                to,
                change,
                samples: samples
                    .into_iter()
                    .map(|loc| format!("{}:{}", loc.file.display(), loc.line))
                    .collect(),
            })
            .collect()
    };
    (
        to_rows(added, ImportEdgeChangeKind::Added),
        to_rows(removed, ImportEdgeChangeKind::Removed),
    )
}

fn spec_state(before: &ImpactSide<'_, '_, '_>, after: &ImpactSide<'_, '_, '_>) -> ImpactSpecState {
    if before.compile_errors.is_empty() && after.compile_errors.is_empty() {
        match (before.has_spec, after.has_spec) {
            (true, true) => ImpactSpecState::BothCompiled,
            (false, true) => ImpactSpecState::Added,
            (true, false) => ImpactSpecState::Removed,
            (false, false) => ImpactSpecState::None,
        }
    } else {
        ImpactSpecState::PartialCompile {
            base_errors: before.compile_errors.clone(),
            head_errors: after.compile_errors.clone(),
        }
    }
}

/// Assemble a complete [`DiffImpactReport`] from raw changes and both snapshots.
pub(crate) fn build_diff_impact_report(inputs: DiffImpactInputs<'_>) -> DiffImpactReport {
    let DiffImpactInputs {
        base,
        head,
        paths,
        raw_changes,
        before,
        after,
        fidelity,
        degraded_notes,
    } = inputs;
    let state = spec_state(before, after);
    let partial = matches!(state, ImpactSpecState::PartialCompile { .. });
    let raw_paths: Vec<String> = raw_changes
        .iter()
        .flat_map(|change| std::iter::once(change.path.clone()).chain(change.old_path.clone()))
        .collect();
    let filters: Vec<_> = paths
        .iter()
        .map(|path| normalize_repo_path(path.trim().trim_end_matches('/')))
        .collect();
    let in_scope = |file: &str| {
        filters.is_empty()
            || filters.iter().any(|prefix| {
                matches!(prefix.as_ref(), "" | ".")
                    || ael_ast::paths::slash_prefix_matches(file, prefix)
            })
    };
    let changes: Vec<RawFileChange> = raw_changes
        .into_iter()
        .filter(|change| in_scope(&change.path) || change.old_path.as_deref().is_some_and(in_scope))
        .collect();
    let mut file_rows = Vec::new();
    let mut file_classes = BTreeMap::new();
    for change in &changes {
        let (class, owners, previous_owners) = change.classify(before, after);
        file_classes.insert(change.path.clone(), class);
        file_rows.push(ImpactFileRow {
            path: change.path.clone(),
            old_path: change.old_path.clone(),
            status: change.status,
            class,
            owners,
            previous_owners,
        });
    }
    let mut before_paths = BTreeSet::new();
    let mut after_paths = BTreeSet::new();
    for change in &changes {
        let (old, new) = change.paths();
        before_paths.extend(old.map(str::to_owned));
        after_paths.extend(new.map(str::to_owned));
    }
    let pairs = import_pairs(&changes, before, after, &raw_paths, in_scope);
    for (old, new) in &pairs {
        before_paths.extend(old.iter().cloned());
        after_paths.extend(new.iter().cloned());
    }
    let base_snapshot = ImpactSnapshot::new(before, &before_paths);
    let head_snapshot = ImpactSnapshot::new(after, &after_paths);

    let mut symbols = Vec::new();
    let mut changed_labels = Vec::with_capacity(changes.len());
    for change in &changes {
        let class = file_classes[&change.path];
        let mut rows = change.changed_symbols(class, &base_snapshot, &head_snapshot);
        let (old_file, new_file) = change.paths();
        let tags = changed_label_tags(before.index, old_file, after.index, new_file);
        for tag in &tags {
            rows.extend(change.verifier_change(&base_snapshot, &head_snapshot, Some(tag)));
        }
        if rows.is_empty() {
            rows.extend(change.verifier_change(&base_snapshot, &head_snapshot, None));
        }
        symbols.extend(rows);
        changed_labels.push(tags);
    }
    symbols.sort_by(|a, b| {
        (&a.file, &a.symbol, a.lines, a.change).cmp(&(&b.file, &b.symbol, b.lines, b.change))
    });
    symbols.dedup();
    let (added_import_edges, removed_import_edges) =
        analyze_import_edges(pairs, &base_snapshot, &head_snapshot);
    let has_forbidden_edge_additions = added_import_edges
        .iter()
        .any(|edge| edge.declared_status == ImportEdgeDeclaredStatus::Forbidden);
    let has_broken_anchors = !head_snapshot
        .bindings
        .broken_anchors()
        .is_subset(base_snapshot.bindings.broken_anchors());
    let has_breaking_changes = has_forbidden_edge_additions || has_broken_anchors;

    let unmodeled = collect_unmodeled_changes(&file_rows, &file_classes, &symbols, after, partial);

    let changed_obligations = if after.has_spec && !partial {
        let touched =
            collect_touched_entities(&changes, &changed_labels, before, after, |change| {
                change.changed_lines(&base_snapshot.bytes, &head_snapshot.bytes)
            });
        Some(head_snapshot.bindings.summarize_obligations(
            after.bound.graph(),
            &touched,
            &unmodeled,
        ))
    } else {
        None
    };

    DiffImpactReport {
        changed_obligations,
        base: base.clone(),
        head: head.clone(),
        paths: paths.to_vec(),
        files: file_rows,
        symbols,
        added_import_edges,
        removed_import_edges,
        unmodeled_changes: unmodeled,
        has_forbidden_edge_additions,
        has_broken_anchors,
        has_breaking_changes,
        honesty: ImpactHonesty {
            spec_state: state,
            signature_method: "AST-normalized signature comparison (same normalization as pins); macro-generated signatures may be missed".to_owned(),
            importers_note: "import-level only; does not prove runtime invocation".to_owned(),
            fidelity,
            degraded_notes,
        },
    }
}

fn collect_unmodeled_changes(
    file_rows: &[ImpactFileRow],
    file_classes: &BTreeMap<String, ImpactFileClass>,
    symbols: &[ImpactSymbolChange],
    after: &ImpactSide<'_, '_, '_>,
    partial: bool,
) -> Vec<UnmodeledChangeRow> {
    let mut unmodeled = Vec::new();
    let mut keys = BTreeSet::new();
    let mut push = |row: UnmodeledChangeRow| {
        if keys.insert((row.file.clone(), row.symbol.clone(), row.kind)) {
            unmodeled.push(row);
        }
    };
    let head_model_available = after.has_spec && (!partial || after.compile_errors.is_empty());
    for row in file_rows {
        if matches!(
            row.class,
            ImpactFileClass::Spec | ImpactFileClass::NonSource | ImpactFileClass::Ignored
        ) {
            continue;
        }
        if !partial && !after.has_spec {
            push(UnmodeledChangeRow {
                file: row.path.clone(),
                symbol: None,
                kind: UnmodeledChangeKind::NoSpec,
                reason: "no compiled spec on head; source/import/test impact only".to_owned(),
            });
        } else if partial && (!head_model_available || row.status == ImpactChangeStatus::Deleted) {
            push(UnmodeledChangeRow {
                file: row.path.clone(),
                symbol: None,
                kind: UnmodeledChangeKind::ModelUnavailable,
                reason: "partial spec compilation; ownership and obligation evidence is incomplete"
                    .to_owned(),
            });
        } else if row.class == ImpactFileClass::Unmodeled {
            push(UnmodeledChangeRow {
                file: row.path.clone(),
                symbol: None,
                kind: UnmodeledChangeKind::UnownedFile,
                reason: "production source has no owning component on head".to_owned(),
            });
        }
    }
    if head_model_available {
        for symbol in symbols {
            if partial && symbol.change == ImpactSymbolChangeKind::Deleted {
                continue;
            }
            let class = file_classes
                .get(&symbol.file)
                .copied()
                .unwrap_or(ImpactFileClass::Unmodeled);
            if matches!(class, ImpactFileClass::Owned | ImpactFileClass::Test)
                && symbol.direct_obligations.is_empty()
            {
                push(UnmodeledChangeRow {
                    file: symbol.file.clone(),
                    symbol: Some(symbol.symbol.clone()),
                    kind: UnmodeledChangeKind::UnanchoredSymbol,
                    reason: "changed symbol has no direct spec anchor; file/component obligations may still apply".to_owned(),
                });
            }
        }
    }
    unmodeled
}

fn span_intersects_lines(span: &SymbolSpan, lines: &BTreeSet<usize>) -> bool {
    if lines.is_empty() {
        return false;
    }
    let start = span.start_line();
    let end = span.end_line();
    lines.iter().any(|&line| line >= start && line <= end)
}

fn collect_touched_entities(
    raw_changes: &[RawFileChange],
    changed_labels: &[BTreeSet<String>],
    before: &ImpactSide<'_, '_, '_>,
    after: &ImpactSide<'_, '_, '_>,
    mut changed_lines: impl FnMut(&RawFileChange) -> ChangedLines,
) -> BTreeSet<EntityKey> {
    let mut seeds: BTreeSet<EntityKey> = BTreeSet::new();
    if raw_changes.iter().any(RawFileChange::is_spec) {
        let before_graph = &before.workspace.graph;
        let after_graph = &after.workspace.graph;
        let keys: BTreeSet<&EntityKey> = before_graph
            .entities
            .keys()
            .chain(after_graph.entities.keys())
            .collect();
        for key in keys {
            let entity_changed = match (
                before_graph.entities.get(key),
                after_graph.entities.get(key),
            ) {
                (Some(old), Some(new)) => !old.semantic_eq(new),
                (None, None) => false,
                _ => true,
            };
            let binding_changed = match (
                before_graph.impl_bindings.get(key),
                after_graph.impl_bindings.get(key),
            ) {
                (Some(old), Some(new)) => !old.semantic_eq(new),
                (None, None) => false,
                _ => true,
            };
            let edges_changed = (before_graph.outgoing(key), before_graph.incoming(key))
                != (after_graph.outgoing(key), after_graph.incoming(key));
            if entity_changed || binding_changed || edges_changed {
                seeds.insert(key.clone());
            }
        }
    }

    for (change, tags) in raw_changes.iter().zip(changed_labels) {
        if change.is_spec() {
            continue;
        }
        let (before_file, after_file) = change.paths();
        let lines = changed_lines(change);
        for (side, file, edited) in [
            (before, before_file, &lines.old),
            (after, after_file, &lines.new),
        ] {
            let Some(file) = file else { continue };
            for span in file_declarations(side.index, file, true) {
                if !span_intersects_lines(span, edited) {
                    continue;
                }
                seeds.extend(side.bound.concrete_owners(span).cloned());
                seeds.extend(side.bound.symbol_owners(span).into_iter().cloned());
                if side.has_spec
                    && let Some(found) = side.bound.verifier_entities_for_span_exact(span)
                {
                    seeds.extend(found.iter().cloned());
                }
            }
            // Resolved sites constrain repeated label names to the binding's ownership scope.
            if let Some(file_bindings) = side.bound.file_bindings(file) {
                for site in &file_bindings.sites {
                    if site.label.as_ref().is_none_or(|label| {
                        edited.contains(&label.line) || tags.contains(&label.tag)
                    }) {
                        seeds.insert(site.entity.parse().expect("binding site has an entity key"));
                    }
                }
            }
            if side.has_spec {
                if let Some(found) = side.bound.verifier_entities_for_file_or_label(file, None) {
                    seeds.extend(found.iter().cloned());
                }
                for tag in tags {
                    if let Some(found) = side
                        .bound
                        .verifier_entities_for_file_or_label(file, Some(tag))
                    {
                        seeds.extend(found.iter().cloned());
                    }
                }
            }
        }
    }

    // Expand anchored seeds through applicable obligations (satisfies/preserves/scope).
    let mut touched = BTreeSet::new();
    let mut queue: Vec<EntityKey> = seeds.into_iter().collect();
    while let Some(key) = queue.pop() {
        if !touched.insert(key.clone()) {
            continue;
        }
        let graph = if after.workspace.graph.entities.contains_key(&key) {
            &after.workspace.graph
        } else {
            &before.workspace.graph
        };
        if !graph.entities.contains_key(&key) {
            continue;
        }
        for edge in graph.outgoing(&key) {
            if matches!(
                edge.rel,
                EdgeRel::Parent
                    | EdgeRel::Satisfies
                    | EdgeRel::Preserves
                    | EdgeRel::Sanitizes
                    | EdgeRel::Component
            ) {
                queue.push(edge.dst.clone());
            }
        }
        for edge in graph.incoming(&key) {
            if edge.rel == EdgeRel::Scope {
                queue.push(edge.src.clone());
            }
        }
    }
    touched
}

#[cfg(test)]
mod tests {
    use crate::{DiffTarget, Engine, EngineConfig, GitRev};
    use ael_testkit::TestRepo;

    fn diff_impact(repo: &TestRepo) -> crate::DiffImpactReport {
        Engine::new(EngineConfig::new(repo.root()))
            .unwrap()
            .diff_impact(&GitRev::head(), &DiffTarget::Worktree, &[])
            .unwrap()
    }

    #[test]
    fn distinguishes_annotations_bodies_and_merged_property_setters() {
        let mut repo = TestRepo::new();
        let prop = "class Foo:\n    @property\n    def val(self):\n        return self._v\n\n    @val.setter\n    def val(self, v):\n        self._v = v\n";
        repo.write(
            "price.py",
            "def price(x: int,   count: int) -> int:\n    return count\n",
        )
        .write("foo.py", prop);
        repo.commit("baseline");

        for (body, changed) in [("count", false), ("count + 1", true)] {
            repo.write(
                "price.py",
                &format!("def price(x: str,   count: int) -> int:\n    return {body}\n"),
            );
            let report = diff_impact(&repo);
            let price = report
                .symbols
                .iter()
                .find(|s| s.symbol.ends_with("::price"))
                .expect("price symbol");
            assert!(price.signature_changed);
            assert_eq!(price.body_changed, changed);
        }

        repo.write("foo.py", &prop.replace(" = v", " = v + 1"));
        let report = diff_impact(&repo);
        let val = report
            .symbols
            .iter()
            .find(|s| s.symbol.ends_with("::Foo::val"))
            .expect("merged property symbol");
        assert!(val.body_changed);
    }

    #[test]
    fn pairs_exact_moves_but_not_shared_boilerplate() {
        let mut repo = TestRepo::new();
        let source =
            "// Copyright Sample\n// SPDX-License-Identifier: MIT\n\npub fn charge_card() {}\n";
        repo.write(
            "Cargo.toml",
            "[package]\nname = \"moves\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("src/billing.rs", source)
        .write("src/stable.rs", "pub fn stable() {}\n");
        let base = repo.commit("baseline");
        repo.remove("src/billing.rs")
            .write("src/chart.rs", &source.replace("charge_card", "draw_chart"));
        std::fs::rename(
            repo.root().join("src/stable.rs"),
            repo.root().join("src/moved.rs"),
        )
        .unwrap();

        let worktree = diff_impact(&repo);
        let head = repo.commit("move stable and replace billing with chart");
        let committed = Engine::new(EngineConfig::new(repo.root()))
            .unwrap()
            .diff_impact(
                &GitRev::parse(&base).unwrap(),
                &DiffTarget::Revision(GitRev::parse(&head).unwrap()),
                &[],
            )
            .unwrap();
        for report in [worktree, committed] {
            let file = |path: &str| report.files.iter().find(|f| f.path == path).unwrap();
            assert_eq!(
                file("src/moved.rs").status,
                super::ImpactChangeStatus::Renamed
            );
            assert_eq!(
                file("src/moved.rs").old_path.as_deref(),
                Some("src/stable.rs")
            );
            assert_eq!(
                file("src/chart.rs").status,
                super::ImpactChangeStatus::Added
            );
            assert_eq!(
                file("src/billing.rs").status,
                super::ImpactChangeStatus::Deleted
            );
        }
    }

    #[test]
    fn seeds_only_the_edited_label_body_in_a_shared_file() {
        let mut repo = TestRepo::new();
        repo.write(
            "Cargo.toml",
            "[package]\nname = \"labels\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .with_kcl_mod("labels", &[])
        .spec(
            "system.k",
            &ael_testkit::kcl(
                r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "alpha") { title = "Alpha", statement = "Alpha." }
ael.Operation(ref.component("core"), "beta") { title = "Beta", statement = "Beta." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("alpha")) { code = [impl.label("alpha")] }
impl.Bind(ref.component("core").operation("beta")) { code = [impl.label("beta")] }
"#,
            ),
        );
        let source = "pub fn first() -> i32 {\n    // @ael-label alpha\n    1\n}\npub fn second() -> i32 {\n    // @ael-label beta\n    2\n}\n";
        repo.write("src/lib.rs", source);
        repo.commit("two labeled bodies");
        repo.write("src/lib.rs", &source.replace("    1", "    3"));

        let report = diff_impact(&repo);
        let ids: Vec<_> = report
            .changed_obligations
            .unwrap()
            .touched
            .into_iter()
            .map(|r| r.entity.id.to_string())
            .collect();
        assert!(ids.iter().any(|id| id == "core::alpha"), "{ids:?}");
        assert!(!ids.iter().any(|id| id == "core::beta"), "{ids:?}");
    }

    #[test]
    fn propagates_symbol_claimed_ownership_shifts_to_unchanged_importers_without_spec_edits() {
        let mut repo = TestRepo::new();
        repo.write(
            "Cargo.toml",
            "[package]\nname = \"owner_shift\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .with_kcl_mod("owner_shift", &[])
        .spec(
            "system.k",
            &ael_testkit::kcl(
                r#"
ael.Component("caller") { title = "Caller", statement = "Caller.", uses = [ref.component("providers")] }
ael.Component("providers") { title = "Providers", statement = "Providers." }
ael.Component("special") { title = "Special", statement = "Symbol-claimed component." }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller.rs")] }
impl.Bind(ref.component("providers")) { code = [impl.glob("src/providers/**")] }
impl.Bind(ref.component("special")) { code = [impl.symbol("special_hook")] }
"#,
            ),
        )
        .write("src/lib.rs", "pub mod caller;\npub mod providers;\n")
        .write("src/providers/mod.rs", "pub mod a;\npub mod b;\n")
        .write(
            "src/providers/a.rs",
            "pub fn helper_a() {}\npub fn special_hook() {}\n",
        )
        .write("src/providers/b.rs", "pub fn helper_b() {}\n")
        .write(
            "src/caller.rs",
            "use crate::providers::b::*;\npub fn call() { helper_b(); }\n",
        );
        repo.commit("baseline");

        // Move `special_hook` from `a.rs` into `b.rs` with zero `.ael/` edits and zero edits to
        // `src/caller.rs`. `src/caller.rs`'s wildcard import of `providers::b` now pulls in
        // `component.special`, which `diff_impact` must report on the unchanged importer.
        repo.write("src/providers/a.rs", "pub fn helper_a() {}\n")
            .write(
                "src/providers/b.rs",
                "pub fn helper_b() {}\npub fn special_hook() {}\n",
            );

        let report = diff_impact(&repo);
        assert!(
            report
                .added_import_edges
                .iter()
                .any(|edge| edge.from == "component.caller" && edge.to == "component.special"),
            "expected added component.caller -> component.special import delta: {:?}",
            report.added_import_edges
        );
    }
}
