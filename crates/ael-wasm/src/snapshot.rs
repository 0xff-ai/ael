use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use ael_model::{
    AgentDiagnostic, AssumptionStatus, Change, ChangeReport, CodeRef, ComponentForbid,
    ComponentSpec, ComponentUse, ConfigGateSpec, Diagnostic, Edge, EdgeRel, Effect, EffectSpec,
    Entity, EntityBody, EntityKey, EntityKind, GoverningDecision, Graph, MergedImplBinding,
    MergedSecurityBinding, OpTransitiveClosure, ParsedBound, ParsedTradeoff, SourceLoc,
    VerifierRef, Workspace,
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
    pub mandatory: Vec<String>,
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
    compile_errors: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ShowEntityDetail {
    entity: Entity,
    #[serde(skip_serializing_if = "Option::is_none")]
    impl_binding: Option<MergedImplBinding>,
    #[serde(skip_serializing_if = "Option::is_none")]
    security_binding: Option<MergedSecurityBinding>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    bounds: Vec<ParsedBound>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tradeoffs: Vec<ParsedTradeoff>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    outgoing: Vec<Edge>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    incoming: Vec<Edge>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum CorpusStatus {
    Complete,
    Partial,
}

#[derive(Debug, Serialize)]
pub struct MapReport {
    system: String,
    corpus_status: CorpusStatus,
    total_entities: usize,
    lock_status: &'static str,
    components: Vec<MapComponent>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    external_components: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    constraints: Vec<MapRule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    invariants: Vec<MapRule>,
    local_invariants: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    forbidden_effects: Vec<MapEffectForbid>,
}

#[derive(Debug, Serialize)]
struct MapComponent {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    owns: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    forbids: Vec<String>,
    statement: String,
}

#[derive(Debug, Serialize)]
struct MapRule {
    entity: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    category: String,
    statement: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    scope: Vec<String>,
}

#[derive(Debug, Serialize)]
struct MapEffectForbid {
    entity: String,
    effects: Vec<String>,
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
struct CoverageSummary {
    modeled_public_symbols: usize,
    total_public_symbols: usize,
}

#[derive(Debug, Default, Serialize)]
struct EmptyPagedSection {
    total: usize,
    offset: usize,
    limit: usize,
    items: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Serialize)]
struct EmptyGitHistoryStatus {
    git_available: bool,
    disabled: bool,
    shallow: bool,
    commits_scanned: usize,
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
    git: EmptyGitHistoryStatus,
    manifests: EmptyManifestFacts,
    build_units: EmptyPagedSection,
    groups: EmptyPagedSection,
    one_way_edges: EmptyPagedSection,
    external_imports: EmptyPagedSection,
    hotspots: EmptyPagedSection,
    cochanges: EmptyPagedSection,
}

#[derive(Debug, Default, Serialize)]
pub struct GitRevisions {
    branches: Vec<serde_json::Value>,
    tags: Vec<serde_json::Value>,
    commits: Vec<serde_json::Value>,
}

#[derive(Debug, Serialize)]
pub struct GitState {
    branch: Option<String>,
    head: Option<String>,
    dirty: bool,
}

#[derive(Debug, Serialize)]
pub struct RenderedContext {
    envelope: ContextEnvelope,
    markdown: String,
}

#[derive(Debug, Serialize)]
struct TokenBudget {
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct OperationFootprint {
    operation: EntityKey,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    calls: BTreeSet<EntityKey>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    transitive_calls: BTreeSet<EntityKey>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    direct_reads: BTreeSet<EntityKey>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    transitive_reads: BTreeSet<EntityKey>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    direct_writes: BTreeSet<EntityKey>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    transitive_writes: BTreeSet<EntityKey>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    direct_effects: BTreeSet<Effect>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    transitive_effects: BTreeSet<Effect>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    config_gates: Vec<ConfigGateSpec>,
}

#[derive(Debug, Serialize)]
struct EntityConfigGate {
    entity: EntityKey,
    gates: Vec<ConfigGateSpec>,
}

#[derive(Debug, Default, Serialize)]
struct ComponentDeps {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    uses: Vec<ComponentUse>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    forbids: Vec<ComponentForbid>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct EffectiveForbid {
    target: EntityKey,
    #[serde(skip_serializing_if = "Option::is_none")]
    declared_by: Option<EntityKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Debug, Serialize)]
struct ContextEnvelope {
    roots: Vec<EntityKey>,
    entities: Vec<Entity>,
    resolved_anchors: Vec<serde_json::Value>,
    unresolved_anchors: Vec<serde_json::Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    operation_footprints: Vec<OperationFootprint>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    config_gates: Vec<EntityConfigGate>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    entity_bounds: BTreeMap<EntityKey, Vec<ParsedBound>>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    measure_bounds: BTreeMap<EntityKey, Vec<ParsedBound>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tradeoffs: Vec<ParsedTradeoff>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    component_deps: BTreeMap<EntityKey, ComponentDeps>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    effective_forbids: BTreeMap<EntityKey, Vec<EffectiveForbid>>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    impl_bindings: BTreeMap<EntityKey, MergedImplBinding>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        with = "ael_model::entity_key_map"
    )]
    security_bindings: BTreeMap<EntityKey, MergedSecurityBinding>,
    budget: TokenBudget,
    estimated_tokens: usize,
    truncated: bool,
    hard_clamped: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    compile_errors: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct HistoryReport {
    entity: EntityKey,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    subtype: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    aliases: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rationale: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rejected_alternatives: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    loc: Option<SourceLoc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owning_component: Option<EntityKey>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    governing_decisions: Vec<GoverningDecision>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    bounds: Vec<ParsedBound>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tradeoffs: Vec<ParsedTradeoff>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    assumptions: Vec<HistoryAssumption>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    active_changes: Vec<HistoryChange>,
    git: HistoryGitProvenance,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    compile_errors: Vec<String>,
}

#[derive(Debug, Serialize)]
struct HistoryAssumption {
    key: EntityKey,
    title: String,
    statement: String,
    if_broken: String,
    status: AssumptionStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum ChangeRelation {
    Deprecated,
    MotivatedBy,
    Waived,
}

#[derive(Debug, Serialize)]
struct HistoryChange {
    id: String,
    title: String,
    statement: String,
    rationale: String,
    base: String,
    relations: BTreeSet<ChangeRelation>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
enum HistoryGitProvenance {
    Unavailable(String),
}

#[derive(Debug, Serialize)]
pub struct EditContractBatch {
    corpus_status: CorpusStatus,
    items: Vec<EditContractItem>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum EditContractItem {
    Ok {
        file: String,
        contract: Box<EditContract>,
    },
}

#[derive(Debug, Serialize)]
struct EditContract {
    kind: &'static str,
    exists: bool,
    owners: Vec<OwnerRef>,
    boundaries_enforced: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    forbids: Vec<ForbidRuleDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    forbidden_effects: Vec<EffectForbidDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    uses: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    invariants: Vec<ScopedRuleDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    constraints: Vec<ScopedRuleDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    verifiers: Vec<BoundVerifierDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    component_verifiers: Vec<BoundVerifierDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    decisions: Vec<DecisionRefDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<ContractNoteDto>,
    #[serde(skip_serializing_if = "AlsoInScopeDto::is_empty")]
    also_in_scope: AlsoInScopeDto,
}

#[derive(Debug, Default, Serialize)]
struct AlsoInScopeDto {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    operations: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    invariants: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    constraints: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    decisions: Vec<String>,
}

impl AlsoInScopeDto {
    fn is_empty(&self) -> bool {
        self.operations.is_empty()
            && self.invariants.is_empty()
            && self.constraints.is_empty()
            && self.decisions.is_empty()
    }
}

#[derive(Debug, Serialize)]
struct OwnerRef {
    entity: String,
    glob: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    purpose: Option<String>,
    primary: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Serialize)]
struct ForbidRuleDto {
    target: String,
    declared_by: String,
    reason: Option<String>,
    per: Vec<String>,
}

#[derive(Debug, Serialize)]
struct EffectForbidDto {
    entity: String,
    title: String,
    effects: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ScopedRuleDto {
    entity: String,
    title: String,
    category: String,
    statement: String,
    scope: &'static str,
    via: String,
}

#[derive(Debug, Serialize)]
struct BoundVerifierDto {
    entity: String,
    kind: String,
    target: String,
    file: Option<String>,
    line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    purpose: Option<String>,
}

#[derive(Debug, Serialize)]
struct DecisionRefDto {
    entity: String,
    via: String,
}

#[derive(Debug, Serialize)]
struct ContractNoteDto {
    code: &'static str,
    message: String,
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

    let mut entity_index = BTreeMap::new();
    let mut entities = Vec::with_capacity(ws.graph.entities.len());
    let mut files = collect_spec_files(root);

    for (idx, entity) in ws.graph.entities.values().enumerate() {
        let key = entity.key.to_string();
        entity_index.insert(key, idx);

        let (context, mandatory) = build_entity_context(root, &ws.graph, entity, &compile_errors);
        let history = build_entity_history(root, ws, entity, &compile_errors);
        entities.push(EntitySnapshot {
            context,
            mandatory,
            history,
        });

        if let Some(binding) = ws.graph.impl_bindings.get(&entity.key) {
            for code in &binding.code {
                if let Some(file) = code_ref_file(code) {
                    files.insert(file.to_owned());
                }
            }
            for verifier in &binding.verified_by {
                if let Some(file) = verifier_ref_file(verifier) {
                    files.insert(file.to_owned());
                }
            }
        }
    }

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
        let contract = build_file_contract(&ws.graph, &compiled_globs, &file, has_source, corpus_status);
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
            git: EmptyGitHistoryStatus::default(),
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
    text.replace(&with_slash, "").replace(root_str.as_ref(), ".")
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
        })
        .collect();

    GraphReport {
        view: "query",
        query: String::new(),
        matches,
        compile_errors: compile_errors.to_vec(),
    }
}

fn build_map_report(ws: &Workspace, corpus_status: CorpusStatus) -> MapReport {
    let graph = &ws.graph;
    let roots = graph.root_components();
    let mut components = Vec::new();
    let mut external_components = Vec::new();
    let mut constraints = Vec::new();
    let mut invariants = Vec::new();
    let mut local_invariants = 0usize;
    let mut forbidden_effects = Vec::new();

    for (key, entity) in &graph.entities {
        match &entity.body {
            EntityBody::Component(spec) if spec.is_external() => {
                external_components.push(key.id.to_string());
            }
            EntityBody::Component(spec) => {
                components.push(map_component_from_spec(graph, entity, spec));
            }
            EntityBody::Constraint(spec) => {
                constraints.push(map_rule_from_entity(
                    entity,
                    spec.category.as_ref(),
                    compact_scope(&spec.scope, &roots),
                ));
            }
            EntityBody::Invariant(spec) => {
                if spec.scope.is_empty()
                    || roots.iter().any(|root| spec.scope.contains(&root.key))
                {
                    invariants.push(map_rule_from_entity(
                        entity,
                        spec.category.as_ref(),
                        compact_scope(&spec.scope, &roots),
                    ));
                } else {
                    local_invariants += 1;
                }
            }
            EntityBody::Operation(spec) => {
                record_forbidden_effects(&mut forbidden_effects, entity, &spec.effects);
            }
            EntityBody::Flow(spec) => {
                record_forbidden_effects(&mut forbidden_effects, entity, &spec.effects);
            }
            _ => {}
        }
    }

    order_components(&mut components);

    MapReport {
        system: match roots.as_slice() {
            [root] => root.key.id.to_string(),
            _ => "Repository".to_owned(),
        },
        corpus_status,
        total_entities: graph.entities.len(),
        lock_status: "missing",
        components,
        external_components,
        constraints,
        invariants,
        local_invariants,
        forbidden_effects,
    }
}

fn map_component_from_spec(graph: &Graph, entity: &Entity, spec: &ComponentSpec) -> MapComponent {
    MapComponent {
        id: entity.key.id.to_string(),
        parent: spec
            .parent
            .as_ref()
            .map(|parent| parent.key().id.to_string()),
        owns: graph.owned_globs(&entity.key).to_vec(),
        forbids: spec
            .forbids
            .iter()
            .map(|forbid| forbid.key().id.to_string())
            .collect(),
        statement: one_line(&entity.statement),
    }
}

fn map_rule_from_entity(entity: &Entity, category: &str, scope: &[EntityKey]) -> MapRule {
    MapRule {
        entity: entity.key.to_string(),
        category: category.to_owned(),
        statement: one_line(&entity.statement),
        scope: scope
            .iter()
            .map(|key| {
                if key.kind == EntityKind::Component {
                    key.id.to_string()
                } else {
                    key.to_string()
                }
            })
            .collect(),
    }
}

fn record_forbidden_effects(
    out: &mut Vec<MapEffectForbid>,
    entity: &Entity,
    spec: &EffectSpec,
) {
    if !spec.forbids.is_empty() {
        out.push(MapEffectForbid {
            entity: entity.key.to_string(),
            effects: spec.forbids.iter().map(ToString::to_string).collect(),
        });
    }
}

fn order_components(components: &mut [MapComponent]) {
    let parents: BTreeMap<_, _> = components
        .iter()
        .map(|component| (component.id.clone(), component.parent.clone()))
        .collect();
    components.sort_by_cached_key(|component| {
        let mut path = vec![component.id.clone()];
        while let Some(Some(parent)) = parents.get(path.last().expect("starts with component ID")) {
            if path.contains(parent) || !parents.contains_key(parent) {
                break;
            }
            path.push(parent.clone());
        }
        path.reverse();
        path
    });
}

fn compact_scope<'a>(scope: &'a [EntityKey], roots: &[&Entity]) -> &'a [EntityKey] {
    if scope.len() == roots.len() && roots.iter().all(|root| scope.contains(&root.key)) {
        &[]
    } else {
        scope
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
    seed: &Entity,
    compile_errors: &[String],
) -> (RenderedContext, Vec<String>) {
    let root_keys: BTreeSet<EntityKey> = BTreeSet::from([seed.key.clone()]);
    let mut direct_invariants: BTreeSet<EntityKey> = BTreeSet::new();
    if matches!(seed.key.kind, EntityKind::Invariant | EntityKind::Constraint) {
        direct_invariants.insert(seed.key.clone());
    }

    let mut included: BTreeSet<EntityKey> = root_keys.clone();
    let mut non_uses_first_hop: BTreeSet<EntityKey> = root_keys.clone();

    for edge in graph.outgoing(&seed.key) {
        if matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer) {
            continue;
        }
        included.insert(edge.dst.clone());
        if matches!(edge.dst.kind, EntityKind::Invariant | EntityKind::Constraint) {
            direct_invariants.insert(edge.dst.clone());
            non_uses_first_hop.insert(edge.dst.clone());
        } else if !matches!(edge.rel, EdgeRel::Uses | EdgeRel::UsesPart) {
            non_uses_first_hop.insert(edge.dst.clone());
        }
    }
    for edge in graph.incoming(&seed.key) {
        if matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer) {
            continue;
        }
        included.insert(edge.src.clone());
        if matches!(edge.src.kind, EntityKind::Invariant | EntityKind::Constraint) {
            direct_invariants.insert(edge.src.clone());
            non_uses_first_hop.insert(edge.src.clone());
        } else if !matches!(edge.rel, EdgeRel::Uses | EdgeRel::UsesPart) {
            non_uses_first_hop.insert(edge.src.clone());
        }
    }
    if seed.key.kind == EntityKind::Config {
        let dependents = graph.config_dependents_of(&seed.key);
        included.extend(dependents.iter().cloned());
        non_uses_first_hop.extend(dependents);
    }

    let uses_only_peers: BTreeSet<EntityKey> = included
        .iter()
        .filter(|k| !non_uses_first_hop.contains(*k))
        .cloned()
        .collect();
    let mut non_peer_entities = non_uses_first_hop;

    let first_hop: Vec<EntityKey> = included.iter().cloned().collect();
    for key in &first_hop {
        if uses_only_peers.contains(key) {
            continue;
        }
        if matches!(
            key.kind,
            EntityKind::Component | EntityKind::Operation | EntityKind::State | EntityKind::Flow
        ) {
            let is_locus = root_keys.contains(key)
                || graph
                    .owning_component(key)
                    .is_some_and(|owner| root_keys.contains(&owner));
            for edge in graph.outgoing(key) {
                if !matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer)
                    && matches!(
                        edge.dst.kind,
                        EntityKind::Invariant | EntityKind::Assumption | EntityKind::Constraint
                    )
                {
                    if is_locus
                        && matches!(edge.dst.kind, EntityKind::Invariant | EntityKind::Constraint)
                    {
                        direct_invariants.insert(edge.dst.clone());
                    }
                    non_peer_entities.insert(edge.dst.clone());
                    included.insert(edge.dst.clone());
                }
            }
            for edge in graph.incoming(key) {
                if !matches!(edge.rel, EdgeRel::Forbids | EdgeRel::ForbidsPer)
                    && matches!(
                        edge.src.kind,
                        EntityKind::Invariant | EntityKind::Decision | EntityKind::Flow
                    )
                {
                    if is_locus && edge.src.kind == EntityKind::Invariant {
                        direct_invariants.insert(edge.src.clone());
                    }
                    non_peer_entities.insert(edge.src.clone());
                    included.insert(edge.src.clone());
                }
            }
        }
        if matches!(
            key.kind,
            EntityKind::Requirement
                | EntityKind::Constraint
                | EntityKind::Invariant
                | EntityKind::Config
                | EntityKind::Component
        ) {
            for other in graph
                .incoming(key)
                .iter()
                .map(|e| &e.src)
                .chain(graph.outgoing(key).iter().map(|e| &e.dst))
            {
                if matches!(other.kind, EntityKind::Measure | EntityKind::Tradeoff) {
                    non_peer_entities.insert(other.clone());
                    included.insert(other.clone());
                }
            }
        }
    }

    let mut closure_cache: BTreeMap<EntityKey, OpTransitiveClosure> = BTreeMap::new();
    let op_snapshot: Vec<EntityKey> = included
        .iter()
        .filter(|k| k.kind == EntityKind::Operation && !uses_only_peers.contains(*k))
        .cloned()
        .collect();
    for op_key in &op_snapshot {
        let closure = closure_cache
            .entry(op_key.clone())
            .or_insert_with(|| graph.transitive_closure_for_op(op_key));
        for state_key in closure.reads.iter().chain(closure.writes.iter()) {
            let is_local_state = graph
                .owning_component(state_key)
                .is_some_and(|owner| root_keys.contains(&owner));
            included.insert(state_key.clone());
            non_peer_entities.insert(state_key.clone());
            for edge in graph.incoming(state_key) {
                if matches!(edge.src.kind, EntityKind::Invariant | EntityKind::Constraint) {
                    if is_local_state {
                        direct_invariants.insert(edge.src.clone());
                    }
                    included.insert(edge.src.clone());
                    non_peer_entities.insert(edge.src.clone());
                }
            }
        }
        for gate in &closure.config_gates {
            let cfg_key: EntityKey = gate.gate.config.clone().into();
            included.insert(cfg_key.clone());
            non_peer_entities.insert(cfg_key);
        }
        for callee in closure.called_ops.iter().chain(std::iter::once(op_key)) {
            let is_self_op = callee == op_key;
            for edge in graph.outgoing(callee) {
                if matches!(
                    edge.dst.kind,
                    EntityKind::Invariant | EntityKind::Constraint | EntityKind::Assumption
                ) {
                    if is_self_op
                        && matches!(edge.dst.kind, EntityKind::Invariant | EntityKind::Constraint)
                    {
                        direct_invariants.insert(edge.dst.clone());
                    }
                    included.insert(edge.dst.clone());
                    non_peer_entities.insert(edge.dst.clone());
                }
            }
            for edge in graph.incoming(callee) {
                if matches!(edge.src.kind, EntityKind::Invariant | EntityKind::Constraint) {
                    if is_self_op {
                        direct_invariants.insert(edge.src.clone());
                    }
                    included.insert(edge.src.clone());
                    non_peer_entities.insert(edge.src.clone());
                }
            }
            for dec in graph.decisions_for(callee) {
                included.insert(dec.key.clone());
                non_peer_entities.insert(dec.key);
            }
        }
    }

    let entity_snapshot: Vec<EntityKey> = included.iter().cloned().collect();
    for key in &entity_snapshot {
        if non_peer_entities.contains(key) {
            for dec in graph.decisions_for(key) {
                included.insert(dec.key);
            }
        }
        for gate in graph.entity_config_gates(key) {
            included.insert(gate.gate.config.into());
        }
        if key.kind == EntityKind::Invariant {
            for edge in graph.outgoing(key) {
                if edge.dst.kind == EntityKind::Assumption {
                    included.insert(edge.dst.clone());
                }
            }
        }
        if key.kind == EntityKind::Tradeoff
            && let Some(trd) = graph.tradeoff(key)
        {
            for v in trd.spec.via {
                included.insert(v);
            }
            for a in trd.spec.assumes {
                included.insert(a.into());
            }
            for side in trd.spec.sides {
                for m in side.measures {
                    included.insert(m.into());
                }
            }
        }
    }

    let entities: Vec<Entity> = included
        .iter()
        .filter_map(|k| graph.entities.get(k).map(|e| relativize_entity(e, root)))
        .collect();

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

    let all_forbidden_origins = graph.forbidden_component_origins();
    let mut entity_bounds = BTreeMap::new();
    let mut measure_bounds = BTreeMap::new();
    let mut tradeoffs = Vec::new();
    let mut component_deps = BTreeMap::new();
    let mut effective_forbids: BTreeMap<EntityKey, Vec<EffectiveForbid>> = BTreeMap::new();
    let mut impl_bindings = BTreeMap::new();
    let mut security_bindings = BTreeMap::new();

    for entity in &entities {
        if let Some(b) = graph.impl_bindings.get(&entity.key) {
            impl_bindings.insert(entity.key.clone(), b.clone());
        }
        if let Some(b) = graph.security_bindings.get(&entity.key) {
            security_bindings.insert(entity.key.clone(), b.clone());
        }
        match entity.key.kind {
            EntityKind::Requirement | EntityKind::Invariant | EntityKind::Constraint => {
                let bounds = graph.bounds_for_entity(&entity.key);
                if !bounds.is_empty() {
                    entity_bounds.insert(entity.key.clone(), bounds);
                }
            }
            EntityKind::Measure => {
                let bounds = graph.bounds_for_measure(&entity.key);
                if !bounds.is_empty() {
                    measure_bounds.insert(entity.key.clone(), bounds);
                }
            }
            EntityKind::Tradeoff => {
                if let Some(trd) = graph.tradeoff(&entity.key) {
                    tradeoffs.push(trd);
                }
            }
            EntityKind::Component => {
                let mut uses: Vec<ComponentUse> = entity
                    .as_component()
                    .map(|c| c.uses.clone())
                    .unwrap_or_default();
                uses.sort_by(|a, b| a.target.cmp(&b.target));
                let mut forbids: Vec<ComponentForbid> = entity
                    .as_component()
                    .map(|c| c.forbids.clone())
                    .unwrap_or_default();
                forbids.sort_by(|a, b| a.target.cmp(&b.target));
                if !uses.is_empty() || !forbids.is_empty() {
                    component_deps.insert(entity.key.clone(), ComponentDeps { uses, forbids });
                }
                if let Some(origin_map) = all_forbidden_origins.get(&entity.key) {
                    let mut seen_rules = BTreeSet::new();
                    let mut eff_list = Vec::new();
                    for origin in origin_map.values() {
                        let declared_target = origin.entry.target.key();
                        if seen_rules.insert((origin.declared_by.clone(), declared_target.clone()))
                        {
                            let declared_by = (origin.declared_by != entity.key)
                                .then(|| origin.declared_by.clone());
                            eff_list.push(EffectiveForbid {
                                target: declared_target,
                                declared_by,
                                reason: origin.entry.reason.clone(),
                            });
                        }
                    }
                    eff_list.sort();
                    if !eff_list.is_empty() {
                        effective_forbids.insert(entity.key.clone(), eff_list);
                    }
                }
            }
            _ => {}
        }
    }

    let markdown = render_context_markdown(seed, &entities, &effective_forbids, compile_errors);
    let estimated_tokens = markdown.chars().count().div_ceil(4);

    // Essential entities surviving tight token budgets: seed, direct invariants/constraints,
    // and root governing decisions.
    let mut mandatory_set: BTreeSet<EntityKey> = BTreeSet::new();
    mandatory_set.insert(seed.key.clone());
    mandatory_set.extend(direct_invariants);
    for dec in graph.decisions_for(&seed.key) {
        mandatory_set.insert(dec.key);
    }
    let mandatory = mandatory_set.into_iter().map(|k| k.to_string()).collect();

    let envelope = ContextEnvelope {
        roots: vec![seed.key.clone()],
        entities,
        resolved_anchors: Vec::new(),
        unresolved_anchors: Vec::new(),
        operation_footprints,
        config_gates,
        entity_bounds,
        measure_bounds,
        tradeoffs,
        component_deps,
        effective_forbids,
        impl_bindings,
        security_bindings,
        budget: TokenBudget { kind: "unlimited" },
        estimated_tokens,
        truncated: false,
        hard_clamped: false,
        compile_errors: compile_errors.to_vec(),
    };

    (RenderedContext { envelope, markdown }, mandatory)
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
    let graph = &ws.graph;
    let owning_component = graph
        .owning_component(&entity.key)
        .filter(|cmp| cmp != &entity.key);
    let governing_decisions =
        history_decisions_for(graph, &entity.key, owning_component.as_ref());
    let bounds = graph.bounds_for(&entity.key);
    let tradeoffs = graph.tradeoffs_for(&entity.key);
    let assumptions = collect_assumptions(graph, &entity.key, &governing_decisions);
    let active_changes =
        collect_active_changes(&ws.active_changes, &entity.key, owning_component.as_ref());
    let rejected_alternatives = entity
        .as_decision()
        .map(|d| d.rejected_alternatives.clone())
        .unwrap_or_default();

    HistoryReport {
        entity: entity.key.clone(),
        title: entity.title.clone(),
        subtype: entity.subtype.clone(),
        aliases: entity.aliases.clone(),
        headline: entity.headline().map(ToOwned::to_owned),
        description: entity.description.clone(),
        rationale: entity.rationale.clone(),
        rejected_alternatives,
        loc: relativize_loc(entity.loc.as_ref(), root),
        owning_component,
        governing_decisions,
        bounds,
        tradeoffs,
        assumptions,
        active_changes,
        git: HistoryGitProvenance::Unavailable(
            "Git provenance runs locally with the AEL CLI (`ael history`).".to_owned(),
        ),
        compile_errors: compile_errors.to_vec(),
    }
}

fn history_decisions_for(
    graph: &Graph,
    entity_key: &EntityKey,
    owning_component: Option<&EntityKey>,
) -> Vec<GoverningDecision> {
    let mut direct_targets = BTreeSet::new();
    direct_targets.insert(entity_key);
    if let Some(owner) = owning_component {
        direct_targets.insert(owner);
    }

    let mut preserved_invariants = BTreeSet::new();
    for target in &direct_targets {
        for edge in graph.outgoing(target) {
            if edge.rel == EdgeRel::Preserves && edge.dst.kind == EntityKind::Invariant {
                preserved_invariants.insert(&edge.dst);
            }
        }
    }

    let mut decision_keys = BTreeSet::new();
    for target in &direct_targets {
        for edge in graph.incoming(target) {
            if edge.src.kind != EntityKind::Decision {
                continue;
            }
            let matches_direct = edge.rel == EdgeRel::Governs
                || (edge.rel == EdgeRel::MotivatedBy
                    && matches!(
                        target.kind,
                        EntityKind::Invariant | EntityKind::Constraint | EntityKind::Requirement
                    ));
            if matches_direct {
                decision_keys.insert(&edge.src);
            }
        }
    }
    for inv in preserved_invariants {
        for edge in graph.incoming(inv) {
            if edge.src.kind == EntityKind::Decision
                && matches!(edge.rel, EdgeRel::Governs | EdgeRel::MotivatedBy)
            {
                decision_keys.insert(&edge.src);
            }
        }
    }

    decision_keys
        .into_iter()
        .filter_map(|key| GoverningDecision::from_entity(graph.entities.get(key)?))
        .collect()
}

fn collect_assumptions(
    graph: &Graph,
    entity_key: &EntityKey,
    decisions: &[GoverningDecision],
) -> Vec<HistoryAssumption> {
    let mut asm_keys = BTreeSet::new();
    for src in std::iter::once(entity_key).chain(decisions.iter().map(|d| &d.key)) {
        for edge in graph.outgoing(src) {
            if edge.rel == EdgeRel::Assumes && edge.dst.kind == EntityKind::Assumption {
                asm_keys.insert(edge.dst.clone());
            }
        }
    }

    asm_keys
        .into_iter()
        .filter_map(|key| {
            let entity = graph.entities.get(&key)?;
            let asm = entity.as_assumption()?;
            Some(HistoryAssumption {
                key,
                title: entity.title.clone(),
                statement: entity.statement.clone(),
                if_broken: asm.if_broken.clone(),
                status: asm.status,
            })
        })
        .collect()
}

fn collect_active_changes(
    active_changes: &[Change],
    entity_key: &EntityKey,
    owning_component: Option<&EntityKey>,
) -> Vec<HistoryChange> {
    let mut out = Vec::new();
    let targets: Vec<&EntityKey> = std::iter::once(entity_key)
        .chain(owning_component)
        .collect();

    for chg in active_changes {
        let mut relations = BTreeSet::new();
        if chg.deprecates.iter().any(|k| targets.contains(&k)) {
            relations.insert(ChangeRelation::Deprecated);
        }
        if chg.motivated_by.iter().any(|k| targets.contains(&k)) {
            relations.insert(ChangeRelation::MotivatedBy);
        }
        if chg
            .waivers
            .iter()
            .any(|w| w.scope.iter().any(|k| targets.contains(&k)))
        {
            relations.insert(ChangeRelation::Waived);
        }
        if !relations.is_empty() {
            out.push(HistoryChange {
                id: chg.id.clone(),
                title: chg.title.clone(),
                statement: chg.statement.clone(),
                rationale: chg.rationale.clone(),
                base: chg.base.clone(),
                relations,
            });
        }
    }
    out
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

fn code_ref_file(code: &CodeRef) -> Option<&str> {
    match code {
        CodeRef::File(file) => Some(&file.path),
        CodeRef::Symbol(sym) => sym.file.as_deref(),
        CodeRef::Label(_) => None,
    }
}

fn verifier_ref_file(verifier: &VerifierRef) -> Option<&str> {
    match verifier {
        VerifierRef::File(file) => Some(&file.path),
        VerifierRef::Symbol(sym) => sym.file.as_deref(),
        VerifierRef::Label(_) => None,
    }
}

struct CompiledOwnerGlob {
    component: EntityKey,
    pattern: String,
    matcher: globset::GlobMatcher,
    specificity: usize,
}

fn compile_component_globs(graph: &Graph) -> Vec<CompiledOwnerGlob> {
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
                    component: entity.key.clone(),
                    pattern: pattern.clone(),
                    matcher: glob.compile_matcher(),
                    specificity,
                });
            }
        }
    }
    out
}

fn build_file_contract(
    graph: &Graph,
    globs: &[CompiledOwnerGlob],
    file: &str,
    exists: bool,
    corpus_status: CorpusStatus,
) -> EditContractBatch {
    let normalized = file.trim_start_matches("./");
    let mut best_by_component: BTreeMap<EntityKey, (&str, usize)> = BTreeMap::new();
    for entry in globs {
        if entry.matcher.is_match(normalized) {
            best_by_component
                .entry(entry.component.clone())
                .and_modify(|existing| {
                    if entry.specificity > existing.1 {
                        *existing = (&entry.pattern, entry.specificity);
                    }
                })
                .or_insert((&entry.pattern, entry.specificity));
        }
    }

    let mut ranked: Vec<(EntityKey, &str, usize)> = best_by_component
        .into_iter()
        .map(|(k, (pat, spec))| (k, pat, spec))
        .collect();
    ranked.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

    let max_spec = ranked.first().map(|entry| entry.2).unwrap_or(0);
    let owners: Vec<OwnerRef> = ranked
        .iter()
        .map(|(comp_key, pattern, spec)| {
            let entity = graph.entities.get(comp_key);
            OwnerRef {
                entity: comp_key.to_string(),
                glob: (*pattern).to_owned(),
                purpose: graph
                    .owned_glob_purpose(comp_key, pattern)
                    .map(ToOwned::to_owned),
                primary: *spec == max_spec,
                parent: entity
                    .and_then(|e| e.as_component())
                    .and_then(|c| c.parent.as_ref())
                    .map(|p| p.key().to_string()),
                extra: entity.map(|e| e.extra.clone()).unwrap_or_default(),
            }
        })
        .collect();

    let owner_keys: Vec<EntityKey> = ranked.iter().map(|(k, _, _)| k.clone()).collect();
    let all_forbidden = graph.forbidden_component_origins();
    let mut forbids = Vec::new();
    let mut seen_forbids = BTreeSet::new();
    let mut uses_set = BTreeSet::new();
    let mut invariants = Vec::new();
    let mut constraints = Vec::new();
    let mut seen_rules = BTreeSet::new();
    let mut decisions = Vec::new();
    let mut seen_decisions = BTreeSet::new();
    let mut component_verifiers = Vec::new();
    let mut forbidden_effects = Vec::new();

    for owner_key in &owner_keys {
        if let Some(origin_map) = all_forbidden.get(owner_key) {
            for origin in origin_map.values() {
                let target = origin.entry.target.key().to_string();
                let declared_by = origin.declared_by.to_string();
                if seen_forbids.insert((target.clone(), declared_by.clone())) {
                    forbids.push(ForbidRuleDto {
                        target,
                        declared_by,
                        reason: origin.entry.reason.clone(),
                        per: origin.entry.per.iter().map(ToString::to_string).collect(),
                    });
                }
            }
        }
        if let Some(comp) = graph
            .entities
            .get(owner_key)
            .and_then(|e| e.as_component())
        {
            for u in &comp.uses {
                uses_set.insert(u.target.key().to_string());
            }
        }
        for dec in graph.decisions_for(owner_key) {
            if seen_decisions.insert(dec.key.clone()) {
                decisions.push(DecisionRefDto {
                    entity: dec.key.to_string(),
                    via: owner_key.to_string(),
                });
            }
        }
        for verifier in graph.verifier_refs(owner_key) {
            component_verifiers.push(verifier_to_dto(owner_key, verifier));
        }

        let scope_chain: Vec<(EntityKey, &'static str)> = std::iter::once((owner_key.clone(), "component"))
            .chain(
                graph
                    .component_ancestors(owner_key)
                    .into_iter()
                    .map(|anc| (anc, "ancestor")),
            )
            .collect();

        for (target_key, scope_level) in &scope_chain {
            for entity in graph.entities.values() {
                if !seen_rules.contains(&entity.key) {
                    match &entity.body {
                        EntityBody::Invariant(spec)
                            if spec.scope.contains(target_key) =>
                        {
                            seen_rules.insert(entity.key.clone());
                            invariants.push(ScopedRuleDto {
                                entity: entity.key.to_string(),
                                title: entity.title.clone(),
                                category: spec.category.as_ref().to_owned(),
                                statement: one_line(&entity.statement),
                                scope: scope_level,
                                via: target_key.to_string(),
                            });
                        }
                        EntityBody::Constraint(spec)
                            if spec.scope.contains(target_key) =>
                        {
                            seen_rules.insert(entity.key.clone());
                            constraints.push(ScopedRuleDto {
                                entity: entity.key.to_string(),
                                title: entity.title.clone(),
                                category: spec.category.as_ref().to_owned(),
                                statement: one_line(&entity.statement),
                                scope: scope_level,
                                via: target_key.to_string(),
                            });
                        }
                        _ => {}
                    }
                }
            }
        }

        for entity in graph.entities.values() {
            if let Some(op) = entity.as_operation()
                && graph.owning_component(&entity.key).as_ref() == Some(owner_key)
                && !op.effects.forbids.is_empty()
            {
                forbidden_effects.push(EffectForbidDto {
                    entity: entity.key.to_string(),
                    title: entity.title.clone(),
                    effects: op.effects.forbids.iter().map(ToString::to_string).collect(),
                });
            }
        }
    }

    let mut notes = Vec::new();
    if owners.is_empty() && !file.starts_with(".ael/") {
        notes.push(ContractNoteDto {
            code: "unowned",
            message: format!("No component owns `{file}` via `impl.Bind.owns`."),
        });
    }

    let kind = if file.starts_with(".ael/") {
        "other"
    } else {
        "source"
    };

    EditContractBatch {
        corpus_status,
        items: vec![EditContractItem::Ok {
            file: file.to_owned(),
            contract: Box::new(EditContract {
                kind,
                exists,
                owners,
                boundaries_enforced: !owner_keys.is_empty(),
                forbids,
                forbidden_effects,
                uses: uses_set.into_iter().collect(),
                invariants,
                constraints,
                verifiers: Vec::new(),
                component_verifiers,
                decisions,
                notes,
                also_in_scope: AlsoInScopeDto::default(),
            }),
        }],
    }
}

fn verifier_to_dto(owner: &EntityKey, verifier: &VerifierRef) -> BoundVerifierDto {
    let (kind, target, file) = match verifier {
        VerifierRef::Symbol(sym) => ("symbol", sym.name.clone(), sym.file.clone()),
        VerifierRef::File(f) => ("file", f.path.clone(), Some(f.path.clone())),
        VerifierRef::Label(lbl) => ("label", lbl.tag.clone(), None),
    };
    BoundVerifierDto {
        entity: owner.to_string(),
        kind: kind.to_owned(),
        target,
        file,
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
            return options.iter().any(|opt| matches_schema(document, opt, wire));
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

        assert_eq!(bundle.entities.len(), 4);
        for entity in &bundle.entities {
            assert_matches_registered_schema("RenderedContext", &entity.context);
            assert_matches_registered_schema("HistoryReport", &entity.history);
            assert!(!entity.mandatory.is_empty());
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
