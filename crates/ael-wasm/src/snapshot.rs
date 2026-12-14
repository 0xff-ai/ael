use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use ael_model::views::DependencyDto;
use ael_model::views::context::{ContextNeighborhood, ForbiddenOrigins};
use ael_model::views::contract::{FileBindings, OwnerScope, ScopedRules, SymbolBindings};
use ael_model::views::one_line;
use ael_model::{
    AgentDiagnostic, AlsoInScopeDto, BoundVerifierDto, Change, ChangeReport, CompiledView,
    ConfigGateSpec, ContextEnvelope, ContextScope, ContractNoteCode, ContractNoteDto, CorpusStatus,
    CoverageSummary, Diagnostic, EditContract, EditContractBatch, EditContractItem, Effect,
    EffectForbidDto, EffectiveForbid, Entity, EntityConfigGate, EntityKey, EntityKind, FileKind,
    ForbidRuleDto, GitHistoryStatus, GitRevisions, GitState, Graph, HistoryGitProvenance,
    HistoryReport, MapLockStatus, MapReport, OperationContractDto, OperationFootprint, PackRecord,
    RenderedContext, ShowEntityDetail, SourceLoc, VerifierRef, Workspace,
};
use globset::Glob;
use serde::Serialize;
use walkdir::WalkDir;

/// Git metadata supplied by the caller (for example, resolved GitHub branch and commit SHA).
#[derive(Debug, Clone, Default)]
pub struct GitMetadata {
    pub branch: Option<String>,
    pub head: Option<String>,
}

/// Complete schema-compliant Workbench bundle emitted by `ael-wasm`.
#[derive(Debug, Serialize)]
pub struct WorkbenchBundle {
    pub graph: GraphReport,
    pub map: MapReport,
    pub check: CheckReport,
    pub scan: RepoScan,
    pub revisions: GitRevisions,
    pub git: GitState,
    pub anchors: Vec<serde_json::Value>,
    pub index: SnapshotIndex,
    pub entities: Vec<EntitySnapshot>,
    pub files: Vec<FileSnapshot>,
    pub sources: BTreeMap<usize, Vec<String>>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotIndex {
    pub entities: BTreeMap<String, usize>,
    pub files: BTreeMap<String, FileIndexEntry>,
}

#[derive(Debug, Serialize)]
pub struct FileIndexEntry {
    pub index: usize,
    #[serde(rename = "hasSource")]
    pub has_source: bool,
}

#[derive(Debug, Serialize)]
pub struct EntitySnapshot {
    pub context: RenderedContext,
    pub essential: Vec<String>,
    pub history: HistoryReport,
}

#[derive(Debug, Serialize)]
pub struct FileSnapshot {
    pub contract: EditContractBatch,
}

// ---------------------------------------------------------------------------
// Wire DTOs matching ael-engine::schema Draft 2020-12 strict JSON Schemas
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct GraphReport {
    view: &'static str,
    query: String,
    matches: Vec<ShowEntityDetail>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pack_records: Vec<PackRecord>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    reverse_pack_refs: BTreeMap<String, Vec<usize>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    views: Vec<CompiledView>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pack_schemas: BTreeMap<String, serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    compile_errors: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CheckReport {
    strict: bool,
    status: &'static str,
    entities: usize,
    active_changes: Vec<Change>,
    #[serde(flatten)]
    change_report: ChangeReport,
    diagnostics: Vec<AgentDiagnostic>,
    coverage: CoverageSummary,
    #[serde(skip_serializing_if = "String::is_empty")]
    coverage_label: String,
    resolved_verifiers: usize,
    total_verifiers: usize,
}

#[derive(Debug, Default, Serialize)]
struct EmptyPagedSection {
    total: usize,
    offset: usize,
    limit: usize,
    items: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Serialize)]
struct EmptyManifestFacts {}

#[derive(Debug, Serialize)]
pub struct RepoScan {
    group_by: &'static str,
    languages: Vec<String>,
    file_count: usize,
    total_lines: usize,
    public_type_count: usize,
    public_fn_count: usize,
    has_c_files: bool,
    git: GitHistoryStatus,
    manifests: EmptyManifestFacts,
    build_units: EmptyPagedSection,
    groups: EmptyPagedSection,
    one_way_edges: EmptyPagedSection,
    external_imports: EmptyPagedSection,
    hotspots: EmptyPagedSection,
    cochanges: EmptyPagedSection,
}

// ---------------------------------------------------------------------------
// Bundle builder
// ---------------------------------------------------------------------------

pub(crate) fn build_bundle(root: &Path, ws: &Workspace, git: GitMetadata) -> WorkbenchBundle {
    let corpus_status = if ws.compile_errors().is_empty() {
        CorpusStatus::Complete
    } else {
        CorpusStatus::Partial
    };
    let compile_errors: Vec<String> = ws
        .compile_error_messages()
        .into_iter()
        .map(|msg| relativize_text(&msg, root))
        .collect();

    let graph = build_graph_report(root, ws, &compile_errors);
    let map = build_map_report(ws, corpus_status);
    let check = build_check_report(root, ws);
    let forbidden_origins: ForbiddenOrigins = ws.graph.forbidden_component_origins();

    let mut entity_index = BTreeMap::new();
    let mut entities = Vec::with_capacity(ws.graph.entities.len());
    let mut files = collect_spec_files(root);
    let mut bindings_by_file = BTreeMap::<&str, DeclaredBindings>::new();

    for (idx, entity) in ws.graph.entities.values().enumerate() {
        let key = entity.key.to_string();
        entity_index.insert(key, idx);

        let (context, essential) =
            build_entity_context(root, &ws.graph, &forbidden_origins, entity, &compile_errors);
        let history = build_entity_history(root, ws, entity, &compile_errors);
        entities.push(EntitySnapshot {
            context,
            essential,
            history,
        });

        if let Some(binding) = ws.graph.impl_bindings.get(&entity.key) {
            // Without a source index, only code anchors naming their file have a location.
            for file in binding.file_refs() {
                bindings_by_file.entry(&file.path).or_default().whole.bind(
                    &entity.key,
                    None,
                    file.purpose.as_deref(),
                );
            }
            for sym in binding.symbol_refs() {
                if let Some(file) = sym.file.as_deref() {
                    bindings_by_file
                        .entry(file)
                        .or_default()
                        .symbols
                        .entry(&sym.name)
                        .or_default()
                        .bind(&entity.key, sym.purpose.as_deref());
                }
            }
            for verifier in &binding.verified_by {
                if let Some(file) = verifier.file_path() {
                    bindings_by_file
                        .entry(file)
                        .or_default()
                        .verifiers
                        .push((&entity.key, verifier));
                }
            }
        }
    }

    files.extend(bindings_by_file.keys().map(|file| (*file).to_owned()));
    let mut file_index = BTreeMap::new();
    let mut file_bundles = Vec::with_capacity(files.len());
    let mut sources = BTreeMap::new();
    let compiled_globs = compile_component_globs(&ws.graph);

    for file in files {
        let idx = file_bundles.len();
        let disk_path = root.join(&file);
        let source_lines = read_spec_source_lines(&file, &disk_path);
        let has_source = source_lines.is_some();
        if let Some(lines) = source_lines {
            sources.insert(idx, lines);
        }
        let contract = build_file_contract(
            &ws.graph,
            &forbidden_origins,
            &compiled_globs,
            &file,
            bindings_by_file.remove(file.as_str()).unwrap_or_default(),
            has_source,
            corpus_status,
        );
        file_index.insert(
            file,
            FileIndexEntry {
                index: idx,
                has_source,
            },
        );
        file_bundles.push(FileSnapshot { contract });
    }

    WorkbenchBundle {
        graph,
        map,
        check,
        scan: RepoScan {
            group_by: "dir",
            languages: Vec::new(),
            file_count: 0,
            total_lines: 0,
            public_type_count: 0,
            public_fn_count: 0,
            has_c_files: false,
            git: GitHistoryStatus::default(),
            manifests: EmptyManifestFacts::default(),
            build_units: EmptyPagedSection::default(),
            groups: EmptyPagedSection::default(),
            one_way_edges: EmptyPagedSection::default(),
            external_imports: EmptyPagedSection::default(),
            hotspots: EmptyPagedSection::default(),
            cochanges: EmptyPagedSection::default(),
        },
        revisions: GitRevisions::default(),
        git: GitState {
            branch: git.branch,
            head: git.head,
            dirty: false,
        },
        anchors: Vec::new(),
        index: SnapshotIndex {
            entities: entity_index,
            files: file_index,
        },
        entities,
        files: file_bundles,
        sources,
    }
}

fn relativize_path(path: &Path, root: &Path) -> PathBuf {
    path.strip_prefix(root).unwrap_or(path).to_path_buf()
}

fn relativize_loc(loc: Option<&SourceLoc>, root: &Path) -> Option<SourceLoc> {
    loc.map(|l| SourceLoc {
        file: relativize_path(&l.file, root),
        line: l.line,
    })
}

fn relativize_entity(entity: &Entity, root: &Path) -> Entity {
    let mut cloned = entity.clone();
    cloned.loc = relativize_loc(entity.loc.as_ref(), root);
    cloned
}

fn relativize_text(text: &str, root: &Path) -> String {
    let root_str = root.to_string_lossy();
    let with_slash = format!("{root_str}/");
    text.replace(&with_slash, "")
        .replace(root_str.as_ref(), ".")
}

fn build_graph_report(root: &Path, ws: &Workspace, compile_errors: &[String]) -> GraphReport {
    let graph = &ws.graph;
    let matches = graph
        .entities
        .values()
        .map(|entity| ShowEntityDetail {
            entity: relativize_entity(entity, root),
            impl_binding: graph.impl_bindings.get(&entity.key).cloned(),
            security_binding: graph.security_bindings.get(&entity.key).cloned(),
            bounds: graph.bounds_for(&entity.key),
            tradeoffs: graph.tradeoffs_for(&entity.key),
            outgoing: graph.outgoing(&entity.key).to_vec(),
            incoming: graph.incoming(&entity.key).to_vec(),
            linked_pack_records: graph.pack_records_for(&entity.key).cloned().collect(),
        })
        .collect();

    GraphReport {
        view: "query",
        query: String::new(),
        matches,
        pack_records: graph.pack_records.clone(),
        reverse_pack_refs: graph
            .reverse_pack_refs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
        views: graph.views.values().cloned().collect(),
        pack_schemas: graph.pack_schemas.clone(),
        compile_errors: compile_errors.to_vec(),
    }
}

fn build_map_report(ws: &Workspace, _corpus_status: CorpusStatus) -> MapReport {
    MapReport::from_workspace(ws, MapLockStatus::Missing)
}

fn build_check_report(root: &Path, ws: &Workspace) -> CheckReport {
    let mut raw: Vec<Diagnostic> = ws.graph.diagnostics.clone();
    raw.extend(ws.validate_changes());
    raw.extend(ws.evaluate_challenged_assumptions());
    for diag in &mut raw {
        diag.loc = relativize_loc(diag.loc.as_ref(), root);
        diag.message = relativize_text(&diag.message, root);
    }
    let change_report = ws.apply_waivers(&mut raw);
    let diagnostics = ws.graph.enrich_diagnostics(&raw);
    let total_verifiers = ws
        .graph
        .impl_bindings
        .values()
        .map(|b| b.verified_by.len())
        .sum();

    CheckReport {
        strict: false,
        status: "evaluated",
        entities: ws.graph.entities.len(),
        active_changes: ws.active_changes.clone(),
        change_report,
        diagnostics,
        coverage: CoverageSummary::default(),
        coverage_label: String::new(),
        resolved_verifiers: 0,
        total_verifiers,
    }
}

fn build_entity_context(
    root: &Path,
    graph: &Graph,
    forbidden_origins: &ForbiddenOrigins,
    seed: &Entity,
    compile_errors: &[String],
) -> (RenderedContext, Vec<String>) {
    let root_keys: BTreeSet<EntityKey> = BTreeSet::from([seed.key.clone()]);
    let neighborhood = ContextNeighborhood::new(graph, root_keys);
    let essential = neighborhood
        .keys(ContextScope::Essential)
        .map(ToString::to_string)
        .collect();
    let entities: Vec<Entity> = neighborhood
        .keys(ContextScope::Full)
        .filter_map(|k| graph.entities.get(k).map(|e| relativize_entity(e, root)))
        .collect();
    let mut closure_cache = neighborhood.closures;
    let mut operation_footprints = Vec::new();
    let mut config_gates = Vec::new();
    for entity in &entities {
        let gates = graph.entity_config_gates(&entity.key);
        if !gates.is_empty() {
            config_gates.push(EntityConfigGate {
                entity: entity.key.clone(),
                gates,
            });
        }
        if let Some(op) = entity.as_operation() {
            let closure = closure_cache
                .entry(entity.key.clone())
                .or_insert_with(|| graph.transitive_closure_for_op(&entity.key));
            let direct_calls: BTreeSet<EntityKey> =
                op.calls.iter().cloned().map(Into::into).collect();
            let direct_reads: BTreeSet<EntityKey> =
                op.reads.iter().cloned().map(Into::into).collect();
            let direct_writes: BTreeSet<EntityKey> =
                op.writes.iter().cloned().map(Into::into).collect();
            let direct_effects: BTreeSet<Effect> = op.effects.has.iter().cloned().collect();
            let transitive_calls: BTreeSet<EntityKey> = closure
                .called_ops
                .difference(&direct_calls)
                .cloned()
                .collect();
            let transitive_reads: BTreeSet<EntityKey> =
                closure.reads.difference(&direct_reads).cloned().collect();
            let transitive_writes: BTreeSet<EntityKey> =
                closure.writes.difference(&direct_writes).cloned().collect();
            let transitive_effects: BTreeSet<Effect> = closure
                .effects
                .difference(&direct_effects)
                .cloned()
                .collect();
            let op_gates: Vec<ConfigGateSpec> = closure.config_gates.iter().cloned().collect();

            if !direct_calls.is_empty()
                || !transitive_calls.is_empty()
                || !direct_reads.is_empty()
                || !transitive_reads.is_empty()
                || !direct_writes.is_empty()
                || !transitive_writes.is_empty()
                || !direct_effects.is_empty()
                || !transitive_effects.is_empty()
                || !op_gates.is_empty()
            {
                operation_footprints.push(OperationFootprint {
                    operation: entity.key.clone(),
                    calls: direct_calls,
                    transitive_calls,
                    direct_reads,
                    transitive_reads,
                    direct_writes,
                    transitive_writes,
                    direct_effects,
                    transitive_effects,
                    config_gates: op_gates,
                });
            }
        }
    }

    let mut envelope = ContextEnvelope::from_entities(
        graph,
        forbidden_origins,
        vec![seed.key.clone()],
        entities,
        ContextScope::Full,
    );
    envelope.operation_footprints = operation_footprints;
    envelope.config_gates = config_gates;
    envelope.compile_errors = compile_errors.to_vec();
    let markdown = render_context_markdown(
        seed,
        &envelope.entities,
        &envelope.effective_forbids,
        compile_errors,
    );

    (RenderedContext { envelope, markdown }, essential)
}

fn render_context_markdown(
    seed: &Entity,
    entities: &[Entity],
    effective_forbids: &BTreeMap<EntityKey, Vec<EffectiveForbid>>,
    compile_errors: &[String],
) -> String {
    let mut out = String::new();
    if !compile_errors.is_empty() {
        let _ = writeln!(
            out,
            "> Warning: {} compile error(s) in `.ael/`; context is partial.\n",
            compile_errors.len()
        );
    }
    let _ = writeln!(out, "# Context: `{}`\n", seed.key);
    let _ = writeln!(out, "**{}** — {}\n", seed.title, one_line(&seed.statement));

    if let Some(forbids) = effective_forbids.get(&seed.key)
        && !forbids.is_empty()
    {
        out.push_str("## Must not violate\n\n");
        for forbid in forbids {
            let _ = write!(out, "- Forbids `{}`", forbid.target);
            if let Some(reason) = &forbid.reason {
                let _ = write!(out, " — {reason}");
            }
            out.push('\n');
        }
        out.push('\n');
    }

    let rules: Vec<&Entity> = entities
        .iter()
        .filter(|e| matches!(e.key.kind, EntityKind::Invariant | EntityKind::Constraint))
        .collect();
    if !rules.is_empty() {
        out.push_str("## Rules in scope\n\n");
        for rule in rules {
            let _ = writeln!(
                out,
                "- `{}` ({}): {}",
                rule.key,
                rule.title,
                one_line(&rule.statement)
            );
        }
        out.push('\n');
    }

    let decisions: Vec<&Entity> = entities
        .iter()
        .filter(|e| e.key.kind == EntityKind::Decision)
        .collect();
    if !decisions.is_empty() {
        out.push_str("## Governing decisions\n\n");
        for dec in decisions {
            let _ = writeln!(
                out,
                "- `{}` ({}): {}",
                dec.key,
                dec.title,
                one_line(&dec.statement)
            );
        }
        out.push('\n');
    }

    out
}

fn build_entity_history(
    root: &Path,
    ws: &Workspace,
    entity: &Entity,
    compile_errors: &[String],
) -> HistoryReport {
    HistoryReport::from_entity(
        ws,
        entity,
        relativize_loc(entity.loc.as_ref(), root),
        HistoryGitProvenance::Unavailable(
            "Git provenance runs locally with the AEL CLI (`ael history`).".to_owned(),
        ),
        compile_errors.to_vec(),
    )
}

// ---------------------------------------------------------------------------
// File discovery and glob-based spec-level edit contracts
// ---------------------------------------------------------------------------

fn collect_spec_files(root: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let ael_dir = root.join(".ael");
    if !ael_dir.is_dir() {
        return files;
    }
    for entry in WalkDir::new(&ael_dir)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !e
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with('.'))
        })
    {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        if entry.path().extension().and_then(|s| s.to_str()) != Some("k") {
            continue;
        }
        if let Ok(rel) = entry.path().strip_prefix(root) {
            files.insert(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    files
}

fn read_spec_source_lines(rel_path: &str, disk_path: &Path) -> Option<Vec<String>> {
    if !rel_path.starts_with(".ael/") {
        return None;
    }
    let text = fs::read_to_string(disk_path).ok()?;
    Some(text.lines().map(ToOwned::to_owned).collect())
}

struct CompiledOwnerGlob<'a> {
    component: &'a EntityKey,
    pattern: &'a str,
    matcher: globset::GlobMatcher,
    specificity: usize,
}

fn compile_component_globs(graph: &Graph) -> Vec<CompiledOwnerGlob<'_>> {
    let mut out = Vec::new();
    for entity in graph.entities.values() {
        if entity.key.kind != EntityKind::Component {
            continue;
        }
        for pattern in graph.owned_globs(&entity.key) {
            let trimmed = pattern.trim_start_matches("./");
            if let Ok(glob) = Glob::new(trimmed) {
                let specificity = trimmed
                    .split('/')
                    .filter(|seg| !seg.contains('*') && !seg.contains('?'))
                    .count()
                    * 100
                    + trimmed.len();
                out.push(CompiledOwnerGlob {
                    component: &entity.key,
                    pattern,
                    matcher: glob.compile_matcher(),
                    specificity,
                });
            }
        }
    }
    // Rank once for all files. Stable ties keep the first declared glob per component.
    out.sort_by_key(|entry| (std::cmp::Reverse(entry.specificity), entry.component));
    out
}

#[derive(Default)]
struct DeclaredBindings<'a> {
    symbols: BTreeMap<&'a str, SymbolBindings<'a>>,
    whole: FileBindings<'a>,
    verifiers: Vec<(&'a EntityKey, &'a VerifierRef)>,
}

fn build_file_contract(
    graph: &Graph,
    forbidden_origins: &ForbiddenOrigins,
    globs: &[CompiledOwnerGlob<'_>],
    file: &str,
    bindings: DeclaredBindings<'_>,
    exists: bool,
    corpus_status: CorpusStatus,
) -> EditContractBatch {
    let DeclaredBindings {
        symbols,
        whole,
        verifiers,
    } = bindings;
    let mut local = whole.entities;
    local.extend(symbols.values().flat_map(SymbolBindings::owners));
    let operations = OperationContractDto::for_entities(graph, local.iter().copied());
    let anchors = symbols
        .into_iter()
        .map(|(name, bindings)| bindings.anchor(name.to_owned()))
        .collect();
    let normalized = file.trim_start_matches("./");
    let mut owner_keys = BTreeSet::new();
    let matches: Vec<_> = globs
        .iter()
        .filter(|entry| entry.matcher.is_match(normalized) && owner_keys.insert(entry.component))
        .collect();
    let scope = OwnerScope::for_file(graph, &owner_keys);
    let owners: Vec<_> = matches
        .into_iter()
        .map(|entry| scope.owner(graph, entry.component, Some(entry.pattern)))
        .collect();
    let OwnerScope { primary, ancestors } = scope;

    let rules = ScopedRules::for_file(graph, &local, &whole.sites, &primary, &ancestors);
    let mut forbids = Vec::new();
    let mut seen_forbids = BTreeSet::new();
    let (uses, dependencies) = DependencyDto::for_file(graph, primary.iter().copied(), &local);
    let unverified_gaps = rules.unverified_gaps(
        graph,
        &local,
        &primary,
        verifiers.iter().map(|&(key, _)| key),
    );
    let mut verifiers: Vec<_> = verifiers
        .into_iter()
        .map(|(key, verifier)| verifier_to_dto(key, verifier))
        .collect();
    // Explicit verifier paths are already included, even on files with no code anchors.
    verifiers.extend(
        declared_verifiers(graph, rules.direct_verifier_owners(graph, &local))
            .into_iter()
            .filter(|v| v.file.as_deref() != Some(file)),
    );
    let component_verifiers = if verifiers.is_empty() {
        declared_verifiers(graph, rules.component_verifier_owners(graph, &primary))
    } else {
        Vec::new()
    };

    for owner_key in owner_keys {
        if let Some(origin_map) = forbidden_origins.get(owner_key) {
            for origin in origin_map.values() {
                if seen_forbids.insert((origin.entry.key(), &origin.declared_by)) {
                    forbids.push(ForbidRuleDto {
                        target: origin.entry.target.key().to_string(),
                        declared_by: origin.declared_by.to_string(),
                        reason: origin.entry.reason.clone(),
                        per: origin.entry.per.iter().map(ToString::to_string).collect(),
                    });
                }
            }
        }
    }

    let mut notes = Vec::new();
    if !exists {
        notes.push(ContractNoteDto {
            code: ContractNoteCode::SourceUnavailable,
            message: "This snapshot has no source for the declared path.".to_owned(),
        });
    }
    if owners.is_empty() && !file.starts_with(".ael/") {
        notes.push(ContractNoteDto {
            code: ContractNoteCode::Unowned,
            message: format!("No component owns `{file}` via `impl.Bind.owns`."),
        });
    }

    let kind = if file.starts_with(".ael/") {
        FileKind::Other
    } else {
        FileKind::Source
    };

    let mut contract = EditContract {
        linked_records: ael_model::views::contract::relevant_linked_pack_records(
            graph,
            &primary,
            &local,
            rules.invariants.keys().copied(),
        ),
        kind,
        exists,
        owners,
        // This compiler has the spec and its declared paths, but no production import index.
        boundaries_enforced: false,
        forbids,
        forbidden_effects: EffectForbidDto::for_file(graph, &local),
        uses,
        dependencies,
        anchors,
        code_bindings: whole.sites,
        operations,
        decisions: rules.decisions(graph, &primary),
        invariants: rules.invariants.into_values().collect(),
        constraints: rules.constraints.into_values().collect(),
        assumptions: rules.assumptions,
        verifiers,
        component_verifiers,
        unverified_gaps,
        tests: Vec::new(),
        under_test: Vec::new(),
        notes,
        also_in_scope: AlsoInScopeDto::default(),
    };
    contract.also_in_scope = contract.related_entities(graph, &primary, &ancestors, &local);
    EditContractBatch {
        corpus_status,
        items: vec![EditContractItem::Ok {
            file: file.to_owned(),
            contract: Box::new(contract),
        }],
    }
}

fn declared_verifiers<'a>(
    graph: &Graph,
    owners: impl Iterator<Item = &'a EntityKey>,
) -> Vec<BoundVerifierDto> {
    owners
        .flat_map(|owner| {
            graph
                .verifier_refs(owner)
                .iter()
                .map(move |v| verifier_to_dto(owner, v))
        })
        .collect()
}

fn verifier_to_dto(owner: &EntityKey, verifier: &VerifierRef) -> BoundVerifierDto {
    BoundVerifierDto {
        entity: owner.to_string(),
        kind: verifier.kind().to_string(),
        target: match verifier {
            VerifierRef::Symbol(symbol) => symbol.name.clone(),
            _ => verifier.display_target(),
        },
        file: verifier.file_path().map(str::to_owned),
        line: None,
        purpose: verifier.purpose().map(ToOwned::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ael_engine::schema::schema_by_name;
    use ael_testkit::TestRepo;
    use serde_json::Value;

    fn matches_schema(document: &Value, schema: &Value, wire: &Value) -> bool {
        if let Some(accept) = schema.as_bool() {
            return accept;
        }
        if let Some(reference) = schema["$ref"].as_str() {
            let target = document
                .pointer(reference.strip_prefix('#').expect("local ref"))
                .expect("resolved ref");
            return matches_schema(document, target, wire);
        }
        if let Some(options) = schema["anyOf"].as_array() {
            return options
                .iter()
                .any(|opt| matches_schema(document, opt, wire));
        }
        if let Some(options) = schema["oneOf"].as_array() {
            return options
                .iter()
                .filter(|opt| matches_schema(document, opt, wire))
                .count()
                == 1;
        }
        if let Some(constant) = schema.get("const") {
            return constant == wire;
        }
        if let Some(values) = schema["enum"].as_array() {
            return values.contains(wire);
        }
        let type_matches = |kind: &Value| match kind.as_str().expect("type string") {
            "object" => wire.as_object().is_some_and(|object| {
                let required_ok = schema["required"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .all(|field| object.contains_key(field.as_str().expect("field name")));
                if !required_ok {
                    return false;
                }
                object.iter().all(|(field, value)| {
                    if let Some(prop) = schema["properties"].get(field) {
                        return matches_schema(document, prop, value);
                    }
                    if let Some(additional) = schema.get("additionalProperties") {
                        return matches_schema(document, additional, value);
                    }
                    true
                })
            }),
            "array" => wire.as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|item| matches_schema(document, &schema["items"], item))
            }),
            "string" => wire.is_string(),
            "boolean" => wire.is_boolean(),
            "null" => wire.is_null(),
            "integer" => wire.is_i64() || wire.is_u64(),
            "number" => wire.is_number(),
            other => panic!("unexpected schema type {other}"),
        };
        match &schema["type"] {
            Value::Array(types) => types.iter().any(type_matches),
            kind => type_matches(kind),
        }
    }

    fn assert_matches_registered_schema(name: &str, value: impl Serialize) {
        let schema = schema_by_name(name).unwrap_or_else(|| panic!("missing schema {name}"));
        let wire = serde_json::to_value(value).expect("serialize wire");
        assert!(
            matches_schema(&schema, &schema, &wire),
            "{name} failed schema validation:\n{wire:#}"
        );
    }

    #[test]
    fn wasm_bundle_matches_every_registered_workbench_schema() {
        let repo = TestRepo::new();
        repo.with_kcl_mod("demo", &[]).spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core domain logic."
    forbids = [ref.component("web")]
}

ael.Component("web") {
    title = "Web"
    statement = "HTTP surface."
    uses = [ref.component("core")]
}

ael.Invariant("no_cycles") {
    title = "No cycles"
    category = "safety"
    statement = "Core never depends on Web."
    scope = [ref.component("core")]
}

ael.Decision("dec_split") {
    title = "Split core and web"
    statement = "Keep core independent of HTTP."
    rationale = "Enables browser WASM compilation."
    governs = [ref.component("core")]
    rejected_alternatives = {"monolith": "Pulls HTTP into WASM."}
}

impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/core/**")]
    code = [impl.file("src/core/lib.rs")]
}
"#,
        );

        let bundle = crate::build_workbench_bundle(
            repo.root(),
            GitMetadata {
                branch: Some("main".to_owned()),
                head: Some("a".repeat(40)),
            },
        )
        .expect("build bundle");

        assert_matches_registered_schema("ShowReport", &bundle.graph);
        assert_matches_registered_schema("MapReport", &bundle.map);
        assert_matches_registered_schema("CheckReport", &bundle.check);
        assert_matches_registered_schema("RepoScan", &bundle.scan);
        assert_matches_registered_schema("GitRevisions", &bundle.revisions);
        assert_matches_registered_schema("GitState", &bundle.git);

        let core = &bundle.entities[bundle.index.entities["component.core"]];
        assert_eq!(core.essential[0], "component.core");
        assert!(
            core.essential
                .iter()
                .any(|key| key == "invariant.no_cycles")
        );
        assert!(core.essential.iter().any(|key| key == "decision.dec_split"));
        assert!(!core.essential.iter().any(|key| key == "component.web"));

        assert_eq!(bundle.entities.len(), 4);
        for entity in &bundle.entities {
            assert_matches_registered_schema("RenderedContext", &entity.context);
            assert_matches_registered_schema("HistoryReport", &entity.history);
            assert!(!entity.essential.is_empty());
        }

        assert!(bundle.index.files.contains_key(".ael/system.k"));
        assert!(bundle.index.files.contains_key("src/core/lib.rs"));
        assert!(bundle.index.files[".ael/system.k"].has_source);
        assert!(!bundle.index.files["src/core/lib.rs"].has_source);
        for file in &bundle.files {
            assert_matches_registered_schema("EditContractBatch", &file.contract);
        }
    }

    #[test]
    fn file_contract_keeps_explicit_symbol_bindings_without_claiming_source_resolution() {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("shared", &[]).spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("queue") { title = "Queue", statement = "Accepts jobs.", uses = [ref.component("store")] }
ael.Component("store") { title = "Store", statement = "Store jobs." }
ael.Operation(ref.component("store"), "put") {
    title = "Put", statement = "Save a job.", effects = ["io"]
}
ael.Requirement("receipt") { title = "Receipt", statement = "Every submission gets a ticket." }
impl.Bind(ref.requirement("receipt")) { unverified = [impl.Gap { reason = "Duplicate submissions" }] }
impl.Bind(ref.component("queue")) { owns = [impl.glob("src/**")] }
ael.Config(ref.component("queue"), "mode") {
    title = "Mode", statement = "Select the confirmation policy."
}
ael.Assumption("storage") {
    title = "Barriers", statement = "Syncs survive a power loss."
    if_broken = "The queue can lose confirmed jobs."
}
ael.Invariant("durable") {
    title = "Durable", statement = "Wait for sync."
    scope = [ref.component("queue").operation("enqueue")]
    assumes = [ref.assumption("storage")]
    when = [ael.ConfigGate { config = ref.component("queue").config("mode"), any_of = ["stable"] }]
}
impl.Bind(ref.invariant("durable")) {
    verified_by = [impl.file("tests/sync.rs", purpose = "A receipt survives a restart.")]
}
ael.Decision("confirm_after_sync") {
    title = "Confirmation order", statement = "Sync before sending the receipt."
    rationale = "Clients rely on the receipt after a crash."
    governs = [ref.component("store")]
    motivated_by = [ref.invariant("durable")]
}
ael.Decision("memory_only") {
    title = "Counters", statement = "Read counters from memory."
    rationale = "Polling must work when the disk is unavailable."
    governs = [ref.component("queue").operation("unrelated")]
}
ael.Operation(ref.component("queue"), "enqueue") {
    title = "Enqueue", statement = "Queue a job."
    preserves = [ref.invariant("durable")]
    satisfies = [ref.requirement("receipt")]
    effects = ["blocking"]
    calls = [ref.component("store").operation("put")]
}
ael.Flow("submit") {
    title = "Submit", statement = "Submit a job.", mode = "pipeline"
    steps = [ref.component("queue").operation("enqueue")]
    effects = { forbids = ["unsafe"] }
}
ael.Operation(ref.component("queue"), "unrelated") {
    title = "Poll", statement = "Check an in-memory counter."
    effects = { forbids = ["io"] }
}
impl.Bind(ref.component("queue").operation("unrelated")) {
    code = [impl.file("src/poll.rs", purpose = "Reads job counters."), impl.label("counter")]
    verified_by = [impl.file("tests/poll.rs")]
}
ael.Operation(ref.component("queue"), "inspect") { title = "Inspect", statement = "Look up a job." }
impl.Bind(ref.component("queue").operation("enqueue")) {
    code = [impl.symbol("route", "src/queue.rs", purpose = "Read the job."), impl.symbol("store")]
}
impl.Bind(ref.component("queue").operation("inspect")) {
    code = [impl.symbol("route", "src/queue.rs", purpose = "Read the ticket.")]
}
"#,
        );
        let bundle = crate::build_workbench_bundle(repo.root(), GitMetadata::default()).unwrap();
        let poll = &bundle.files[bundle.index.files["src/poll.rs"].index].contract;
        assert_matches_registered_schema("EditContractBatch", poll);
        let [EditContractItem::Ok { contract, .. }] = poll.items.as_slice() else {
            panic!("expected the declared file binding");
        };
        assert!(contract.anchors.is_empty());
        assert_eq!(contract.operations.len(), 1);
        let poll_wire = serde_json::to_value(contract).unwrap();
        assert!(!contract.boundaries_enforced);
        assert!(
            poll_wire["notes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|note| { note["code"] == "source_unavailable" })
        );
        let sites = poll_wire["code_bindings"].as_array().unwrap();
        assert_eq!(sites.len(), 1, "a label needs an index");
        assert_eq!(sites[0]["purpose"], "Reads job counters.");
        assert_eq!(sites[0]["entity"], "operation.queue::unrelated");
        assert_eq!(contract.verifiers[0].target, "tests/poll.rs");
        let test = &bundle.files[bundle.index.files["tests/poll.rs"].index].contract;
        let [EditContractItem::Ok { contract, .. }] = test.items.as_slice() else {
            panic!("expected the verifier file");
        };
        assert!(contract.operations.is_empty());
        assert_eq!(contract.verifiers.len(), 1);
        assert_eq!(contract.verifiers[0].target, "tests/poll.rs");
        assert!(contract.component_verifiers.is_empty());
        let entry = &bundle.index.files["src/queue.rs"];
        assert!(!entry.has_source);
        assert!(bundle.anchors.is_empty());
        let batch = &bundle.files[entry.index].contract;
        assert_matches_registered_schema("EditContractBatch", batch);
        let [EditContractItem::Ok { contract, .. }] = batch.items.as_slice() else {
            panic!("expected a file contract");
        };
        let [anchor] = contract.anchors.as_slice() else {
            panic!("only the explicit file binding applies");
        };
        assert_eq!(contract.unverified_gaps.len(), 1);
        assert_eq!(contract.unverified_gaps[0].entity, "requirement.receipt");
        assert_eq!(anchor.symbol, "route");
        assert_eq!(anchor.lines, [0, 0]);
        assert!(anchor.signature.is_none());
        assert_eq!(
            anchor.entities,
            ["operation.queue::enqueue", "operation.queue::inspect"]
        );
        let wire = serde_json::to_value(contract).unwrap();
        let [forbid] = contract.forbidden_effects.as_slice() else {
            panic!("only the calling flow restricts this file");
        };
        assert_eq!(forbid.entity, "flow.submit");
        assert_eq!(forbid.effects, [Effect::Unsafe]);
        let enqueue = &wire["operations"]["operation.queue::enqueue"];
        assert_eq!(enqueue["direct_effects"], serde_json::json!(["blocking"]));
        assert_eq!(enqueue["satisfies"][0], "requirement.receipt");
        let store = &wire["dependencies"][0];
        assert_eq!(store["to"], "component.store");
        assert_eq!(
            store["parts"]["operation.store::put"]["declared_callers"][0],
            "operation.queue::enqueue"
        );
        assert!(store.get("observed_import_lines").is_none());
        assert!(store.get("via").is_none());
        assert_eq!(wire["invariants"][0]["when"][0]["any_of"][0], "stable");
        assert_eq!(wire["invariants"][0]["scope"], "symbol");
        assert_eq!(wire["assumptions"][0]["key"]["id"], "storage");
        let [decision] = contract.decisions.as_slice() else {
            panic!("expected the choice motivated by the local rule");
        };
        assert_eq!(decision.entity, "decision.confirm_after_sync");
        assert_eq!(decision.via, "invariant.durable");
        let related = &contract.also_in_scope;
        assert_eq!(related.decisions, ["decision.memory_only"]);
        assert_eq!(related.operations, ["operation.queue::unrelated"]);
        assert!(related.invariants.is_empty());
        let [verifier] = contract.verifiers.as_slice() else {
            panic!("expected a declared verifier");
        };
        assert_eq!(verifier.entity, "invariant.durable");
        assert_eq!(verifier.target, "tests/sync.rs");
        assert_eq!(
            verifier.purpose.as_deref(),
            Some("A receipt survives a restart.")
        );
        assert!(verifier.line.is_none());
        assert_eq!(bundle.check.resolved_verifiers, 0);
        assert_eq!(
            wire["operations"]["operation.queue::enqueue"]["preserves"][0],
            "invariant.durable"
        );
        assert_eq!(
            wire["operations"]["operation.queue::inspect"]["title"],
            "Inspect"
        );
        assert_eq!(
            wire["anchors"][0]["purposes"]["operation.queue::enqueue"][0],
            "Read the job."
        );
    }

    #[test]
    fn wasm_bundle_compiles_repo_self_model_cleanly() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root");
        let bundle = crate::build_workbench_bundle(workspace, GitMetadata::default())
            .expect("compile AEL self-model");
        assert!(bundle.graph.matches.len() >= 40);
        assert_matches_registered_schema("ShowReport", &bundle.graph);
        assert_matches_registered_schema("MapReport", &bundle.map);
        assert_matches_registered_schema("CheckReport", &bundle.check);
    }
}
