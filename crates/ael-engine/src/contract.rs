//! File-local edit obligations projected from the live workspace bindings.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ael_ast::{
    IgnoreFilter, LanguageId, SymbolSpan, dir_of, extract_symbols, glob_matches, glob_specificity,
    normalize_rel_path, normalize_repo_path, supported_source,
};
use ael_model::{EdgeRel, EntityKey, EntityKind, ForbiddenOrigin, Graph, Lockfile, VerifierRef};
use askama::Template;
use serde::{Deserialize, Serialize};

use crate::bound::{AnchorResolution, BoundWorkspace};
use crate::drift::effective_ignore_filter;
use crate::git::GitRepo;
use crate::map::CorpusStatus;

/// Edit contracts and per-file errors in request order.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EditContractBatch {
    pub corpus_status: CorpusStatus,
    pub items: Vec<EditContractItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EditContractItem {
    Ok {
        file: String,
        contract: Box<EditContract>,
    },
    Error {
        file: String,
        error: ItemError,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ItemError {
    pub code: ItemErrorCode,
    pub message: String,
}

impl ItemError {
    fn new(code: ItemErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn workspace(error: impl std::fmt::Display) -> Self {
        Self::new(ItemErrorCode::WorkspaceError, error.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemErrorCode {
    OutsideRepo,
    InvalidPath,
    UnknownTarget,
    WorkspaceError,
}

/// Local obligations for a repository file or directory.
#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EditContract {
    pub kind: FileKind,
    pub exists: bool,
    pub owners: Vec<OwnerRef>,
    pub boundaries_enforced: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbids: Vec<ForbidRuleDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden_effects: Vec<EffectForbidDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anchors: Vec<AnchoredSymbolDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<ScopedRuleDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<ScopedRuleDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verifiers: Vec<BoundVerifierDto>,
    /// Verifiers of the owning components and of the rules scoped to them. Filled only when no
    /// verifier covers this file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub component_verifiers: Vec<BoundVerifierDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub under_test: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DecisionRefDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<ContractNoteDto>,
    /// Other entities in scope that the contract does not list, for `ael inspect`.
    #[serde(default, skip_serializing_if = "AlsoInScopeDto::is_empty")]
    pub also_in_scope: AlsoInScopeDto,
}

/// IDs of entities in scope beyond the contract's own sections, by kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AlsoInScopeDto {
    /// Operations of the owning components, and operations that local operations call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<String>,
    /// Invariants that scope, or are preserved by, anything in scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invariants: Vec<String>,
    /// Constraints that scope, or are preserved by, anything in scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<String>,
    /// Decisions that govern anything in scope or are motivated by its rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<String>,
}

impl AlsoInScopeDto {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.groups().iter().all(|(_, ids)| ids.is_empty())
    }

    fn groups(&self) -> [(&'static str, &[String]); 4] {
        [
            ("Operations", &self.operations),
            ("Invariants", &self.invariants),
            ("Constraints", &self.constraints),
            ("Decisions", &self.decisions),
        ]
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum FileKind {
    Directory,
    Source,
    Test,
    Other,
}

impl FileKind {
    // Language extractors can tag test symbols in files that still enter the production index.
    fn for_path(file: &str, excluded_from_production: bool) -> Self {
        let path = Path::new(file);
        if LanguageId::from_path(path).is_none() {
            Self::Other
        } else if excluded_from_production
            && (ael_ast::query::path_is_test_or_bench(path)
                || path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| stem.ends_with(".test") || stem.ends_with(".spec")))
        {
            Self::Test
        } else {
            Self::Source
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OwnerRef {
    pub entity: String,
    /// The most specific matching glob. Empty for anchor-only ownership.
    pub glob: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub primary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ForbidRuleDto {
    pub target: String,
    pub declared_by: String,
    pub reason: Option<String>,
    pub per: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EffectForbidDto {
    pub entity: String,
    pub title: String,
    pub effects: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AnchoredSymbolDto {
    pub symbol: String,
    pub lines: [usize; 2],
    pub entities: Vec<String>,
    pub signature: Option<String>,
    pub lock_state: LockState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub operation: Option<OperationContractDto>,
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum LockState {
    Unavailable,
    Match,
    Unlocked,
    SignatureChanged,
}

impl LockState {
    /// How the contract names this state next to a locked symbol.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unavailable => "no lock file",
            Self::Match => "signature locked",
            Self::Unlocked => "not in the lock yet",
            Self::SignatureChanged => "signature differs from the lock",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct OperationContractDto {
    pub title: String,
    pub statement: String,
    pub pre: Vec<String>,
    pub post: Vec<String>,
    pub errors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ScopedRuleDto {
    pub entity: String,
    pub title: String,
    pub category: String,
    pub statement: String,
    pub scope: ScopeLevel,
    pub via: String,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ScopeLevel {
    Symbol,
    Component,
    Ancestor,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BoundVerifierDto {
    pub entity: String,
    pub kind: String,
    pub target: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DecisionRefDto {
    pub entity: String,
    pub via: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ContractNoteDto {
    pub code: ContractNoteCode,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContractNoteCode {
    Unowned,
    TestsNotBoundaryChecked,
    SiblingComponentNotMatched,
    IgnoredFile,
}

/// Join rendered batch items with `---` rules, ending in one newline.
pub(crate) fn join_items(items: impl Iterator<Item = String>) -> String {
    let mut body = items
        .map(|mut markdown| {
            markdown.truncate(markdown.trim_end_matches('\n').len());
            markdown
        })
        .collect::<Vec<_>>()
        .join("\n\n---\n\n");
    body.push('\n');
    body
}

impl EditContract {
    /// Every entity a section of this contract already names.
    fn listed_entities(&self) -> BTreeSet<&str> {
        let mut listed: BTreeSet<&str> = BTreeSet::new();
        listed.extend(self.owners.iter().map(|owner| owner.entity.as_str()));
        listed.extend(
            self.anchors
                .iter()
                .flat_map(|anchor| &anchor.entities)
                .map(String::as_str),
        );
        listed.extend(self.invariants.iter().map(|rule| rule.entity.as_str()));
        listed.extend(self.constraints.iter().map(|rule| rule.entity.as_str()));
        listed.extend(
            self.decisions
                .iter()
                .map(|decision| decision.entity.as_str()),
        );
        listed.extend(
            self.forbidden_effects
                .iter()
                .map(|rule| rule.entity.as_str()),
        );
        listed.extend(
            self.verifiers
                .iter()
                .chain(&self.component_verifiers)
                .map(|verifier| verifier.entity.as_str()),
        );
        listed
    }

    /// Resolve local editing obligations, including glob ownership for directories and future files.
    ///
    /// # Errors
    /// The path must identify a file or directory location within the workspace.
    pub fn for_path(
        bound: &BoundWorkspace<'_>,
        lock: Option<&Lockfile>,
        path: &str,
    ) -> Result<Self, ItemError> {
        let workspace = ContractWorkspace::new(bound, lock)?;
        let (file, state) = workspace.resolve_path(path)?;
        Ok(workspace.project(&file, state))
    }

    #[must_use]
    pub fn render_markdown(&self, file: &str) -> String {
        let owners = self
            .owners
            .iter()
            .filter(|owner| owner.primary)
            .map(|owner| {
                let location = if owner.glob.is_empty() {
                    "anchor binding".to_owned()
                } else {
                    format!("`{}`", owner.glob)
                };
                let mut description = format!("owner `{}` ({location})", owner.entity);
                if let Some(parent) = &owner.parent {
                    description.push_str(&format!(", child of `{parent}`"));
                }
                description
            })
            .collect::<Vec<_>>()
            .join(" | ");
        let history = self
            .anchors
            .iter()
            .find(|anchor| anchor.operation.is_some())
            .and_then(|anchor| {
                anchor
                    .entities
                    .iter()
                    .find(|key| key.starts_with("operation."))
            })
            .or_else(|| {
                self.owners
                    .iter()
                    .find(|owner| owner.primary)
                    .map(|owner| &owner.entity)
            })
            .or_else(|| {
                self.anchors
                    .first()
                    .and_then(|anchor| anchor.entities.first())
            });
        ContractTemplate {
            file,
            contract: self,
            owners: if owners.is_empty() {
                "unowned"
            } else {
                &owners
            },
            history: history.map(String::as_str),
            also_in_scope: self.also_in_scope.groups(),
            has_operations: self.anchors.iter().any(|anchor| anchor.operation.is_some()),
        }
        .render()
        .expect("rendering edit contract to String is infallible")
    }
}

impl EditContractBatch {
    /// Resolve distinct paths in first-seen order, keeping errors alongside successful items.
    #[must_use]
    pub fn for_paths(
        bound: &BoundWorkspace<'_>,
        lock: Option<&Lockfile>,
        paths: &[String],
    ) -> Self {
        Self::for_paths_with_status(bound, lock, paths, CorpusStatus::Complete)
    }

    /// Resolve distinct paths in first-seen order with the caller's spec compilation status.
    #[must_use]
    pub fn for_paths_with_status(
        bound: &BoundWorkspace<'_>,
        lock: Option<&Lockfile>,
        paths: &[String],
        corpus_status: CorpusStatus,
    ) -> Self {
        let workspace = ContractWorkspace::new(bound, lock);
        let mut seen = BTreeSet::new();
        let items = paths
            .iter()
            .filter_map(|path| {
                let resolved = workspace
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|workspace| workspace.resolve_path(path));
                match resolved {
                    Ok((file, state)) => {
                        if !seen.insert(file.clone()) {
                            return None;
                        }
                        let workspace = workspace.as_ref().expect("path resolved in workspace");
                        Some(EditContractItem::Ok {
                            contract: Box::new(workspace.project(&file, state)),
                            file,
                        })
                    }
                    Err(error) => seen.insert(path.clone()).then(|| EditContractItem::Error {
                        file: path.clone(),
                        error,
                    }),
                }
            })
            .collect();
        Self {
            corpus_status,
            items,
        }
    }

    #[must_use]
    pub fn render_markdown(&self) -> String {
        let body = join_items(self.items.iter().map(|item| match item {
            EditContractItem::Ok { file, contract } => contract.render_markdown(file),
            EditContractItem::Error { file, error } => {
                format!("# Edit contract: {file}\n\n> {}", error.message)
            }
        }));
        if self.corpus_status == CorpusStatus::Partial {
            format!(
                "> Warning: partial spec compilation; rules from unhealthy directories may be missing.\n\n{body}"
            )
        } else {
            body
        }
    }
}

#[derive(Template)]
#[template(path = "contract.md", escape = "none")]
struct ContractTemplate<'a> {
    file: &'a str,
    contract: &'a EditContract,
    owners: &'a str,
    history: Option<&'a str>,
    also_in_scope: [(&'static str, &'a [String]); 4],
    has_operations: bool,
}

struct ContractWorkspace<'b, 'a> {
    bound: &'b BoundWorkspace<'a>,
    lock: Option<&'b Lockfile>,
    root: Option<PathBuf>,
    ignore: IgnoreFilter,
    forbidden: BTreeMap<EntityKey, BTreeMap<EntityKey, ForbiddenOrigin>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathState {
    File,
    Directory,
    Prospective,
}

impl<'b, 'a> ContractWorkspace<'b, 'a> {
    fn new(bound: &'b BoundWorkspace<'a>, lock: Option<&'b Lockfile>) -> Result<Self, ItemError> {
        let root = bound
            .repo_root()
            .map(Path::canonicalize)
            .transpose()
            .map_err(ItemError::workspace)?;
        let custom = root
            .as_ref()
            .map(|root| ael_kcl::load_ignore_patterns(&root.join(".ael")))
            .transpose()
            .map_err(ItemError::workspace)?
            .unwrap_or_default();
        Ok(Self {
            bound,
            lock,
            root,
            ignore: effective_ignore_filter(&custom),
            forbidden: bound.graph().forbidden_component_origins(),
        })
    }

    fn resolve_path(&self, input: &str) -> Result<(String, PathState), ItemError> {
        let outside = || {
            ItemError::new(
                ItemErrorCode::OutsideRepo,
                "Path escapes the repository root.",
            )
        };
        let invalid = || {
            ItemError::new(
                ItemErrorCode::InvalidPath,
                "Expected a repository file or directory path.",
            )
        };
        if input.trim().is_empty() || input.contains('\0') {
            return Err(invalid());
        }
        let input = input.replace('\\', "/");
        let path = Path::new(&input);
        let relative = if path.is_absolute() {
            let root = self.root.as_deref().ok_or_else(outside)?;
            path.strip_prefix(root)
                .or_else(|_| path.strip_prefix(self.bound.repo_root().expect("backing root")))
                .map_err(|_| outside())?
                .to_str()
                .ok_or_else(invalid)?
        } else {
            &input
        };
        let file = normalize_rel_path(".", relative).ok_or_else(outside)?;
        let Some(root) = &self.root else {
            if file.is_empty() {
                return Err(invalid());
            }
            let exists = self.bound.index().contains_file(&file)
                || self
                    .bound
                    .index()
                    .verification_spans()
                    .iter()
                    .any(|span| span.file == file);
            let state = if exists {
                PathState::File
            } else {
                PathState::Prospective
            };
            return Ok((file, state));
        };

        // Resolve the closest existing ancestor so prospective paths cannot escape via symlinks.
        let candidate = root.join(file);
        let mut prefix = candidate.as_path();
        loop {
            match prefix.canonicalize() {
                Ok(resolved) => {
                    let rel = resolved.strip_prefix(root).map_err(|_| outside())?;
                    let metadata = fs::metadata(&resolved).map_err(ItemError::workspace)?;
                    let (path, state) = match (prefix == candidate, metadata.file_type()) {
                        (true, kind) if kind.is_dir() => (rel.to_path_buf(), PathState::Directory),
                        (true, kind) if kind.is_file() => (rel.to_path_buf(), PathState::File),
                        (false, kind) if kind.is_dir() => (
                            rel.join(candidate.strip_prefix(prefix).expect("ancestor prefix")),
                            PathState::Prospective,
                        ),
                        _ => return Err(invalid()),
                    };
                    let file = path.to_str().ok_or_else(invalid)?;
                    return Ok((if file.is_empty() { "." } else { file }.to_owned(), state));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    match prefix.symlink_metadata() {
                        Ok(_) => return Err(invalid()),
                        Err(error) if error.kind() == ErrorKind::NotFound => {}
                        Err(error) => return Err(ItemError::workspace(error)),
                    }
                    if prefix == root {
                        return Err(ItemError::workspace(error));
                    }
                    prefix = prefix
                        .parent()
                        .expect("candidate is below the workspace root");
                }
                Err(error) if error.kind() == ErrorKind::NotADirectory => return Err(invalid()),
                Err(error) => return Err(ItemError::workspace(error)),
            }
        }
    }

    fn project(&self, file: &str, state: PathState) -> EditContract {
        let bound = self.bound;
        let graph = bound.graph();
        let owner_globs = if state == PathState::Directory {
            self.directory_owner_globs(file)
        } else {
            bound
                .file_components(file)
                .into_iter()
                .map(|key| (key, self.matching_glob(key, file)))
                .collect()
        };
        let file_owners: BTreeSet<_> = owner_globs.keys().copied().collect();
        let ancestors: BTreeSet<_> = file_owners
            .iter()
            .flat_map(|key| graph.component_ancestors(key).into_iter().skip(1))
            .collect();
        let primary: BTreeSet<_> = file_owners
            .iter()
            .copied()
            .filter(|key| !ancestors.contains(*key))
            .collect();
        let indexed = bound.index().contains_file(file);
        let excluded_from_production = self.ignore.is_ignored(file);
        let kind = match state {
            PathState::Directory => FileKind::Directory,
            PathState::File if indexed => FileKind::Source,
            _ => FileKind::for_path(file, excluded_from_production),
        };
        let supported = supported_source(file);
        let ignored = state != PathState::Directory
            && !indexed
            && (excluded_from_production
                || (kind != FileKind::Other && !supported)
                || (kind == FileKind::Source
                    && supported
                    && self.git_excludes(file).unwrap_or_default()));
        let boundaries_enforced = !file_owners.is_empty()
            && match state {
                PathState::File => indexed,
                PathState::Directory => true,
                PathState::Prospective => kind == FileKind::Source && supported && !ignored,
            };
        let owners: BTreeMap<_, _> = owner_globs
            .into_iter()
            .map(|(key, glob)| {
                (
                    key,
                    OwnerRef {
                        entity: key.to_string(),
                        purpose: glob
                            .and_then(|pattern| graph.owned_glob_purpose(key, pattern))
                            .map(str::to_owned),
                        glob: glob.unwrap_or_default().to_owned(),
                        primary: primary.contains(key),
                        parent: graph.entities[key]
                            .as_component()
                            .expect("component owner")
                            .parent
                            .as_ref()
                            .map(|parent| parent.key().to_string()),
                        extra: graph.entities[key].extra.clone(),
                    },
                )
            })
            .collect();
        let uses = primary
            .iter()
            .flat_map(|key| {
                &graph.entities[*key]
                    .as_component()
                    .expect("component owner")
                    .uses
            })
            .map(|dep| dep.key().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (anchors, local_entities) = self.anchors(file);
        let scopes = scoped_rules(graph, &local_entities, &primary, &ancestors);
        let direct_invariants = scopes.iter().filter_map(|(&key, &(scope, _))| {
            (key.kind == EntityKind::Invariant && scope == ScopeLevel::Symbol).then_some(key)
        });
        let (invariants, constraints) = scopes
            .iter()
            .map(|(&key, &(scope, via))| {
                let entity = &graph.entities[key];
                let category = match &entity.body {
                    ael_model::EntityBody::Invariant(inv) => inv.category.to_string(),
                    ael_model::EntityBody::Constraint(constraint) => {
                        constraint.category.to_string()
                    }
                    _ => unreachable!("scoped rule must be an invariant or constraint"),
                };
                (
                    key.kind,
                    ScopedRuleDto {
                        entity: key.to_string(),
                        title: entity.title.clone(),
                        category,
                        statement: entity.statement.clone(),
                        scope,
                        via: via.to_string(),
                    },
                )
            })
            .partition::<Vec<_>, _>(|(kind, _)| *kind == EntityKind::Invariant);
        let operations = local_entities
            .iter()
            .copied()
            .filter(|key| key.kind == EntityKind::Operation);
        let mut verifiers = if kind == FileKind::Test {
            Vec::new()
        } else {
            bound_verifiers(bound, operations.chain(direct_invariants), None)
        };
        // A test file, or a non-code file such as a proof, can itself be a bound verifier.
        if matches!(kind, FileKind::Test | FileKind::Other) {
            let entities = bound.entities_for_verifier_path(file, bound.index());
            for verifier in bound_verifiers(
                bound,
                entities.into_iter().map(|entity| &entity.key),
                Some(file),
            ) {
                let seen = verifiers.iter().any(|known| {
                    (&known.entity, &known.target, &known.file, known.line)
                        == (
                            &verifier.entity,
                            &verifier.target,
                            &verifier.file,
                            verifier.line,
                        )
                });
                if !seen {
                    verifiers.push(verifier);
                }
            }
        }
        let component_verifiers = if verifiers.is_empty() {
            let component_rules = scopes
                .iter()
                .filter(|(_, (scope, _))| *scope == ScopeLevel::Component)
                .map(|(&key, _)| key);
            bound_verifiers(bound, primary.iter().copied().chain(component_rules), None)
        } else {
            Vec::new()
        };
        let tests = if state == PathState::Directory {
            Vec::new()
        } else {
            self.colocated_tests(file)
        };
        let under_test = if kind == FileKind::Test && state == PathState::File {
            self.under_test(file)
        } else {
            Vec::new()
        };

        let mut contract = EditContract {
            kind,
            exists: state != PathState::Prospective,
            notes: contract_notes(graph, &owners, kind, ignored),
            owners: owners.into_values().collect(),
            boundaries_enforced,
            forbids: if boundaries_enforced {
                self.forbids(&file_owners)
            } else {
                Vec::new()
            },
            forbidden_effects: forbidden_effects(graph, &local_entities),
            uses,
            anchors,
            decisions: relevant_decisions(
                graph,
                &primary,
                scopes
                    .keys()
                    .copied()
                    .filter(|key| key.kind == EntityKind::Invariant),
            ),
            invariants: invariants.into_iter().map(|(_, rule)| rule).collect(),
            constraints: constraints.into_iter().map(|(_, rule)| rule).collect(),
            verifiers,
            component_verifiers,
            tests,
            under_test,
            also_in_scope: AlsoInScopeDto::default(),
        };
        contract.also_in_scope = also_in_scope(
            graph,
            &primary,
            &ancestors,
            &local_entities,
            &contract.listed_entities(),
        );
        contract
    }

    fn git_excludes(&self, file: &str) -> Option<bool> {
        let git = GitRepo::new(self.root.as_deref()?);
        let repo = git.open_repo().ok()?;
        repo.workdir()?;
        let path = git.repo_prefix(&repo).map_or_else(
            || std::borrow::Cow::Borrowed(file),
            |prefix| std::borrow::Cow::Owned(format!("{prefix}/{file}")),
        );
        let index = repo.index_or_empty().ok()?;
        // A missing tracked file will still be discovered when recreated under an ignore rule.
        if index.entry_by_path(path.as_bytes().into()).is_some() {
            return Some(false);
        }
        let mut excludes = repo.excludes(&index, None, Default::default()).ok()?;
        let entry = excludes
            .at_path(path.as_ref(), Some(gix::index::entry::Mode::FILE))
            .ok()?;
        Some(entry.is_excluded())
    }

    fn matching_glob(&self, owner: &EntityKey, file: &str) -> Option<&'a str> {
        self.bound
            .graph()
            .owned_globs(owner)
            .iter()
            .filter(|glob| glob_matches(glob, file))
            .max_by_key(|glob| glob_specificity(glob))
            .map(String::as_str)
    }

    fn directory_owner_globs(&self, directory: &str) -> BTreeMap<&'a EntityKey, Option<&'a str>> {
        let prefix = if directory == "." {
            String::new()
        } else {
            format!("{directory}/")
        };
        let mut paths: BTreeSet<_> = self
            .bound
            .index()
            .files()
            .filter(|file| file.starts_with(&prefix))
            .map(str::to_owned)
            .collect();
        if let Some(root) = &self.root {
            paths.extend(
                walkdir::WalkDir::new(root.join(directory))
                    .into_iter()
                    .filter_map(Result::ok)
                    .filter(|entry| entry.file_type().is_file())
                    .filter_map(|entry| {
                        entry
                            .path()
                            .strip_prefix(root)
                            .expect("path below root")
                            .to_str()
                            .map(str::to_owned)
                    }),
            );
        }

        let mut owners = BTreeMap::new();
        for path in paths {
            for owner in self.bound.file_components(&path) {
                let found = self.matching_glob(owner, &path);
                let best = owners.entry(owner).or_insert(None);
                if found.map(glob_specificity) > best.map(glob_specificity) {
                    *best = found;
                }
            }
        }
        if owners.is_empty() {
            let probe = format!("{prefix}__probe__");
            owners.extend(
                self.bound
                    .owners_for_any_path(&probe)
                    .into_iter()
                    .map(|owner| (owner, self.matching_glob(owner, &probe))),
            );
        }
        owners
    }

    fn forbids(&self, owners: &BTreeSet<&EntityKey>) -> Vec<ForbidRuleDto> {
        let mut rules = BTreeMap::new();
        for owner in owners {
            for (target, origin) in &self.forbidden[*owner] {
                // Apply the self-edge exemption before grouping by the declaration.
                if target != *owner {
                    rules
                        .entry((origin.entry.key(), &origin.declared_by))
                        .or_insert(&origin.entry);
                }
            }
        }
        rules
            .into_iter()
            .map(|((target, declared_by), entry)| ForbidRuleDto {
                target: target.to_string(),
                declared_by: declared_by.to_string(),
                reason: entry.reason.clone(),
                per: entry
                    .per
                    .iter()
                    .map(|rule| rule.key().to_string())
                    .collect(),
            })
            .collect()
    }

    fn anchors(&self, file: &str) -> (Vec<AnchoredSymbolDto>, BTreeSet<&'a EntityKey>) {
        let mut symbols = BTreeMap::new();
        let mut local = BTreeSet::new();
        for span in self
            .bound
            .index()
            .file(file)
            .iter()
            .filter(|span| !span.is_import())
        {
            let owners: BTreeSet<_> = self.bound.concrete_owners(span).collect();
            if owners.is_empty() {
                continue;
            }
            local.extend(owners.iter().copied());
            let (_, entities) = symbols
                .entry(span.canonical_name())
                .or_insert_with(|| (span, BTreeSet::new()));
            entities.extend(owners);
        }
        let mut anchors: Vec<_> = symbols
            .into_iter()
            .map(|(symbol, (span, owners))| {
                let operation = owners.iter().find_map(|key| {
                    let entity = &self.bound.graph().entities[key];
                    let operation = entity.as_operation()?;
                    Some(OperationContractDto {
                        title: entity.title.clone(),
                        statement: entity.statement.clone(),
                        pre: operation.pre.clone(),
                        post: operation.post.clone(),
                        errors: operation.errors.clone(),
                        extra: entity.extra.clone(),
                    })
                });
                let purpose = owners.iter().find_map(|key| {
                    self.bound.graph().symbol_refs(key).iter().find_map(|sym| {
                        let purpose = sym.purpose.as_deref()?;
                        let (resolution, _) = self.bound.resolve_symbol_for(key, sym);
                        matches!(resolution, crate::bound::AnchorResolution::Unique(matched) if matched.file == span.file && matched.span == span.span)
                            .then(|| purpose.to_owned())
                    })
                });
                AnchoredSymbolDto {
                    lock_state: lock_state(self.lock, &owners, &symbol, span),
                    symbol: symbol.into_owned(),
                    lines: [span.start_line(), span.end_line()],
                    entities: owners.into_iter().map(ToString::to_string).collect(),
                    signature: span.signature().map(str::to_owned),
                    purpose,
                    operation,
                }
            })
            .collect();
        anchors.sort_by(|a, b| a.lines.cmp(&b.lines).then_with(|| a.symbol.cmp(&b.symbol)));
        (anchors, local)
    }

    fn colocated_tests(&self, file: &str) -> Vec<String> {
        let directory = dir_of(file);
        let index = self.bound.index();
        let mut nearby: BTreeSet<_> = index
            .files()
            .chain(
                index
                    .verification_spans()
                    .iter()
                    .map(|span| span.file.as_str()),
            )
            .filter(|path| dir_of(path) == directory)
            .map(str::to_owned)
            .collect();
        if let Some(root) = &self.root
            && let Ok(entries) = fs::read_dir(root.join(directory))
        {
            nearby.extend(
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .map(|name| {
                        if directory == "." {
                            name
                        } else {
                            format!("{directory}/{name}")
                        }
                    }),
            );
        }
        nearby
            .into_iter()
            .filter(|path| {
                path != file
                    && FileKind::for_path(path, self.ignore.is_ignored(path)) == FileKind::Test
                    && self
                        .bound
                        .entities_for_verifier_path(path, index)
                        .is_empty()
            })
            .collect()
    }

    fn under_test(&self, file: &str) -> Vec<String> {
        let index = self.bound.index();
        let collect_imports = |spans: &[SymbolSpan]| {
            spans
                .iter()
                .filter(|span| span.is_import())
                .flat_map(|span| index.resolve_import_targets(span))
                .filter(|path| {
                    index.contains_file(path)
                        && FileKind::for_path(path, self.ignore.is_ignored(path))
                            == FileKind::Source
                })
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        if index.contains_file(file) {
            return collect_imports(index.file(file));
        }
        self.root
            .as_ref()
            .and_then(|root| fs::read_to_string(root.join(file)).ok())
            .map(|source| collect_imports(&extract_symbols(Path::new(file), &source)))
            .unwrap_or_default()
    }
}

fn lock_state(
    lock: Option<&Lockfile>,
    owners: &BTreeSet<&EntityKey>,
    symbol: &str,
    span: &SymbolSpan,
) -> LockState {
    let Some(lock) = lock else {
        return LockState::Unavailable;
    };
    let signature = span
        .signature()
        .map(|sig| blake3::hash(sig.as_bytes()).to_hex());
    owners
        .iter()
        .map(|key| {
            let Some(entry) = lock
                .entities
                .get(*key)
                .and_then(|entity| entity.signatures.get(symbol))
            else {
                return LockState::Unlocked;
            };
            if entry
                .signature_hash
                .as_deref()
                .is_some_and(|hash| signature.as_ref().is_none_or(|live| live.as_str() != hash))
            {
                LockState::SignatureChanged
            } else if entry.file != span.file.as_str() {
                LockState::Unlocked
            } else {
                LockState::Match
            }
        })
        .max()
        .expect("anchored symbol has owners")
}

fn scoped_rules<'a>(
    graph: &'a Graph,
    local: &BTreeSet<&'a EntityKey>,
    primary: &BTreeSet<&'a EntityKey>,
    ancestors: &'a BTreeSet<EntityKey>,
) -> BTreeMap<&'a EntityKey, (ScopeLevel, &'a EntityKey)> {
    let mut scoped = BTreeMap::new();
    let scopes = local
        .iter()
        .filter(|key| key.kind != EntityKind::Component)
        .map(|&key| (key, ScopeLevel::Symbol))
        .chain(primary.iter().map(|&key| (key, ScopeLevel::Component)))
        .chain(ancestors.iter().map(|key| (key, ScopeLevel::Ancestor)));
    for (via, scope) in scopes {
        let rules = graph
            .incoming(via)
            .iter()
            .filter(|edge| {
                edge.rel == EdgeRel::Scope
                    && (scope != ScopeLevel::Symbol || edge.src.kind != EntityKind::Invariant)
            })
            .map(|edge| &edge.src)
            .chain(
                graph
                    .outgoing(via)
                    .iter()
                    .filter(|edge| {
                        edge.rel == EdgeRel::Preserves
                            && (scope != ScopeLevel::Symbol
                                || edge.dst.kind != EntityKind::Invariant
                                || via.kind == EntityKind::Operation)
                    })
                    .map(|edge| &edge.dst),
            );
        for key in rules {
            if let Some((key, _)) = graph.entities.get_key_value(key)
                && matches!(key.kind, EntityKind::Invariant | EntityKind::Constraint)
            {
                scoped.entry(key).or_insert((scope, via));
            }
        }
    }

    scoped
}

/// Operations, rules and decisions reachable from the file's owners and anchors that no other
/// section lists.
fn also_in_scope(
    graph: &Graph,
    primary: &BTreeSet<&EntityKey>,
    ancestors: &BTreeSet<EntityKey>,
    local: &BTreeSet<&EntityKey>,
    listed: &BTreeSet<&str>,
) -> AlsoInScopeDto {
    let mut operations: BTreeSet<&EntityKey> = primary
        .iter()
        .flat_map(|owner| graph.incoming(owner))
        .filter(|edge| edge.rel == EdgeRel::Component && edge.src.kind == EntityKind::Operation)
        .map(|edge| &edge.src)
        .collect();
    let mut pending: Vec<&EntityKey> = local
        .iter()
        .copied()
        .filter(|key| key.kind == EntityKind::Operation)
        .collect();
    let mut visited = BTreeSet::new();
    while let Some(operation) = pending.pop() {
        if !visited.insert(operation) {
            continue;
        }
        for edge in graph.outgoing(operation) {
            if edge.rel == EdgeRel::Calls && edge.dst.kind == EntityKind::Operation {
                operations.insert(&edge.dst);
                pending.push(&edge.dst);
            }
        }
    }

    let in_scope: BTreeSet<&EntityKey> = primary
        .iter()
        .copied()
        .chain(ancestors)
        .chain(local.iter().copied())
        .chain(operations.iter().copied())
        .collect();
    let is_rule =
        |key: &EntityKey| matches!(key.kind, EntityKind::Invariant | EntityKind::Constraint);
    let mut rules: BTreeSet<&EntityKey> = BTreeSet::new();
    for key in &in_scope {
        rules.extend(
            graph
                .incoming(key)
                .iter()
                .filter(|edge| edge.rel == EdgeRel::Scope && is_rule(&edge.src))
                .map(|edge| &edge.src),
        );
        rules.extend(
            graph
                .outgoing(key)
                .iter()
                .filter(|edge| edge.rel == EdgeRel::Preserves && is_rule(&edge.dst))
                .map(|edge| &edge.dst),
        );
    }
    let decisions: BTreeSet<&EntityKey> = in_scope
        .iter()
        .chain(&rules)
        .flat_map(|key| graph.incoming(key))
        .filter(|edge| {
            matches!(edge.rel, EdgeRel::Governs | EdgeRel::MotivatedBy)
                && edge.src.kind == EntityKind::Decision
        })
        .map(|edge| &edge.src)
        .collect();

    let ids = |keys: &mut dyn Iterator<Item = &EntityKey>| -> Vec<String> {
        keys.filter(|key| graph.entities.contains_key(*key))
            .map(ToString::to_string)
            .filter(|key| !listed.contains(key.as_str()))
            .collect()
    };
    AlsoInScopeDto {
        operations: ids(&mut operations.iter().copied()),
        invariants: ids(&mut rules
            .iter()
            .copied()
            .filter(|key| key.kind == EntityKind::Invariant)),
        constraints: ids(&mut rules
            .iter()
            .copied()
            .filter(|key| key.kind == EntityKind::Constraint)),
        decisions: ids(&mut decisions.iter().copied()),
    }
}

fn forbidden_effects(graph: &Graph, local_entities: &BTreeSet<&EntityKey>) -> Vec<EffectForbidDto> {
    // Flow step edges include on-error handlers. Walking incoming edges also finds callers
    // whose transitive effect restrictions apply to a local operation.
    let mut reachable = BTreeSet::new();
    let mut pending: Vec<_> = local_entities
        .iter()
        .copied()
        .filter(|key| matches!(key.kind, EntityKind::Operation | EntityKind::Flow))
        .collect();
    while let Some(key) = pending.pop() {
        if reachable.insert(key) {
            pending.extend(
                graph
                    .incoming(key)
                    .iter()
                    .filter(|edge| {
                        matches!(
                            (&edge.rel, edge.src.kind),
                            (EdgeRel::Steps, EntityKind::Flow)
                                | (EdgeRel::Calls, EntityKind::Operation)
                        )
                    })
                    .map(|edge| &edge.src),
            );
        }
    }

    reachable
        .into_iter()
        .filter_map(|key| {
            let entity = graph.entities.get(key)?;
            let effects = if let Some(op) = entity.as_operation() {
                &op.effects
            } else {
                &entity.as_flow()?.effects
            };
            (!effects.forbids.is_empty()).then(|| EffectForbidDto {
                entity: key.to_string(),
                title: entity.title.clone(),
                effects: effects.forbids.iter().map(ToString::to_string).collect(),
            })
        })
        .collect()
}

fn bound_verifiers<'a>(
    bound: &BoundWorkspace<'_>,
    entities: impl Iterator<Item = &'a EntityKey>,
    only_file: Option<&str>,
) -> Vec<BoundVerifierDto> {
    let mut verifiers = Vec::new();
    for key in entities {
        for verifier in bound.graph().verifier_refs(key) {
            let mut locations = Vec::new();
            match verifier {
                VerifierRef::File(file) => {
                    locations.push((Some(normalize_repo_path(&file.path).into_owned()), None));
                }
                VerifierRef::Symbol(symbol) => {
                    let (resolution, matches) = bound.resolve_verification_symbol(symbol);
                    let location = |span: &SymbolSpan| {
                        (Some(span.file.as_str().to_owned()), Some(span.start_line()))
                    };
                    match resolution {
                        AnchorResolution::Unique(span) => locations.push(location(span)),
                        AnchorResolution::Ambiguous if only_file.is_some() => {
                            locations.extend(matches.into_iter().map(location));
                        }
                        _ => locations.push((
                            symbol
                                .file
                                .as_deref()
                                .map(|file| normalize_repo_path(file).into_owned()),
                            None,
                        )),
                    }
                }
                VerifierRef::Label(label) => {
                    let files = bound.verifier_scoped_files(key);
                    locations.extend(
                        bound
                            .index()
                            .resolve_label(&files, label.as_str())
                            .into_iter()
                            .map(|span| (Some(span.file.as_str().to_owned()), Some(span.line))),
                    );
                    if locations.is_empty() {
                        locations.push((None, None));
                    }
                }
            }
            verifiers.extend(
                locations
                    .into_iter()
                    .filter(|(file, _)| only_file.is_none_or(|path| file.as_deref() == Some(path)))
                    .map(|(file, line)| BoundVerifierDto {
                        entity: key.to_string(),
                        kind: verifier.kind().to_string(),
                        target: verifier.display_target(),
                        file,
                        line,
                        purpose: verifier.purpose().map(str::to_owned),
                    }),
            );
        }
    }
    verifiers
}

fn relevant_decisions<'a>(
    graph: &Graph,
    primary: &BTreeSet<&EntityKey>,
    invariants: impl Iterator<Item = &'a EntityKey>,
) -> Vec<DecisionRefDto> {
    let governs = primary
        .iter()
        .flat_map(|key| graph.incoming(key))
        .filter(|edge| edge.rel == EdgeRel::Governs);
    let motivated = invariants
        .flat_map(|key| graph.incoming(key))
        .filter(|edge| edge.rel == EdgeRel::MotivatedBy);
    let mut decisions = BTreeMap::new();
    for edge in governs
        .chain(motivated)
        .filter(|edge| edge.src.kind == EntityKind::Decision)
    {
        decisions.entry(&edge.src).or_insert(&edge.dst);
    }
    decisions
        .into_iter()
        .map(|(decision, via)| DecisionRefDto {
            entity: decision.to_string(),
            via: via.to_string(),
        })
        .collect()
}

fn contract_notes(
    graph: &Graph,
    owners: &BTreeMap<&EntityKey, OwnerRef>,
    kind: FileKind,
    ignored: bool,
) -> Vec<ContractNoteDto> {
    let mut notes = Vec::new();
    if owners.is_empty() {
        notes.push(ContractNoteDto {
            code: ContractNoteCode::Unowned,
            message: format!(
                "No component owns this {}.",
                if kind == FileKind::Directory {
                    "directory"
                } else {
                    "file"
                }
            ),
        });
    }
    if kind == FileKind::Test {
        notes.push(ContractNoteDto {
            code: ContractNoteCode::TestsNotBoundaryChecked,
            message: "Tests are exempt from import boundary checks.".to_owned(),
        });
    } else if ignored {
        notes.push(ContractNoteDto {
            code: ContractNoteCode::IgnoredFile,
            message: "This file is excluded from production indexing.".to_owned(),
        });
    }
    for (key, owner) in owners
        .iter()
        .filter(|(_, owner)| owner.primary && kind != FileKind::Directory)
    {
        if owner.glob.is_empty() {
            continue;
        }
        let directory = glob_directory(&owner.glob);
        let children: Vec<_> = graph
            .incoming(key)
            .iter()
            .filter(|edge| edge.rel == EdgeRel::Parent && edge.src.kind == EntityKind::Component)
            .filter(|edge| {
                graph.owned_globs(&edge.src).iter().any(|glob| {
                    let child_dir = glob_directory(glob);
                    child_dir != directory && Path::new(child_dir).starts_with(directory)
                })
            })
            .map(|edge| format!("`{}`", edge.src))
            .collect();
        if !children.is_empty() {
            notes.push(ContractNoteDto {
                code: ContractNoteCode::SiblingComponentNotMatched,
                message: format!(
                    "No child component of `{key}` matches this file. The child directory globs belong to {}.",
                    children.join(", ")
                ),
            });
        }
    }
    notes
}

fn glob_directory(glob: &str) -> &str {
    let index = glob.find(['*', '?', '[', '{', '\\']).unwrap_or(glob.len());
    glob[..index].rsplit_once('/').map_or("", |(dir, _)| dir)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{HistoryBatch, HistoryBatchItem, HistoryReport};
    use ael_ast::SymbolIndex;
    use ael_testkit::TestRepo;
    use serde_json::Value;

    const AUTH: &str = "src/middleware/bearer-auth/index.ts";
    const AUTH_TEST: &str = "src/middleware/bearer-auth/index.test.ts";
    const HMAC: &str = "src/middleware/hmac-auth/index.ts";

    fn middleware_repo() -> TestRepo {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("contract_fixture", &[])
            .write(
                AUTH,
                "export function authorize(token: string): boolean { return !!token; }\n",
            )
            .write(
                AUTH_TEST,
                "import { authorize } from './index';\nauthorize('token');\n",
            )
            .write(
                "src/middleware/bearer-auth/extra.test.ts",
                "import './index';\n",
            )
            .write(
                "src/middleware/bearer-auth/invariant.test.ts",
                "import './index';\n",
            )
            .write("src/middleware/jwt/jwt.test.ts", "export {};\n")
            .spec(
                "system.k",
                r#"
import ael
import ael.impl
import ael.ref

ael.Component("adapter") { title = "Fixture", statement = "Adapter." }
ael.Component("client") { title = "Fixture", statement = "Client." }
ael.Component("tooling") { title = "Fixture", statement = "Tooling." }
ael.Component("jsx") { title = "Fixture", statement = "JSX." }
ael.Component("jsx_runtime") {
    parent = ref.component("jsx")
    title = "Fixture", statement = "JSX runtime."
}
ael.Component("audit") { title = "Fixture", statement = "Audit hooks." }
impl.Bind(ref.component("audit")) { owns = [impl.glob("src/middleware/bearer-auth/index.ts")] }
ael.Component("crypto") { title = "Fixture", statement = "Crypto." }
ael.Component("middleware") {
    title = "Fixture", statement = "Middleware."
    preserves = [ref.invariant("all_middleware")]
    uses = [ref.component("jsx")]
    forbids = [
        ael.Forbid(ref.component("adapter")) { reason = "Middleware does not load adapters." }
        ref.component("client")
        ref.component("tooling")
    ]
}
impl.Bind(ref.component("middleware")) { owns = [impl.glob("src/middleware/**")] }
ael.Component("auth_middleware") {
    parent = ref.component("middleware")
    title = "Fixture", statement = "Authentication middleware."
    uses = [ref.component("crypto")]
    forbids = [ref.component("jsx"), ref.component("client")]
}
impl.Bind(ref.component("auth_middleware")) {
    owns = [impl.glob("src/middleware/bearer-auth/**")]
    code = [impl.symbol("authorize")]
}
ael.Operation(ref.component("auth_middleware"), "authorize") {
    title = "Fixture", statement = "Validate the token."
    pre = ["A token was supplied."]
    post = ["Only valid tokens are accepted."]
    errors = { invalid = "Invalid token." }
    preserves = [ref.invariant("valid_token")]
}
impl.Bind(ref.component("auth_middleware").operation("authorize")) {
    code = [impl.symbol("authorize")]
    verified_by = [impl.file("src/middleware/bearer-auth/index.test.ts")]
}
ael.Invariant("valid_token") {
    title = "Fixture", statement = "Reject invalid tokens."
    scope = [ref.component("auth_middleware").operation("authorize")]
}
impl.Bind(ref.invariant("valid_token")) {
    verified_by = [impl.file("src/middleware/bearer-auth/invariant.test.ts")]
}
ael.Invariant("jwt_algorithm_pinned_by_caller") {
    title = "Fixture", statement = "The JWT caller pins an algorithm."
    scope = [ref.component("auth_middleware")]
}
impl.Bind(ref.invariant("jwt_algorithm_pinned_by_caller")) {
    verified_by = [impl.file("src/middleware/jwt/jwt.test.ts")]
}
ael.Invariant("all_middleware") {
    title = "Fixture", statement = "Middleware honors ordering."
    scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("all_middleware")) {
    verified_by = [impl.file("src/middleware/compress/index.test.ts")]
}
ael.Decision("auth_tokens") {
    title = "Token validation"
    statement = "Use token validation."
    rationale = "Authentication needs an explicit validation step."
    governs = [ref.component("auth_middleware").operation("authorize")]
    motivated_by = [ref.invariant("valid_token")]
}
ael.Decision("parent_only") {
    title = "Fixture", statement = "Share the parent transport."
    rationale = "Middleware shares the parent transport."
    governs = [ref.component("middleware")]
}
ael.Flow("validate") {
    mode = "pipeline"
    title = "Fixture", statement = "Validate."
    steps = [ref.component("auth_middleware").operation("authorize")]
}
ael.Flow("request") {
    mode = "pipeline"
    title = "Fixture", statement = "Handle a request."
    steps = [ref.flow("validate")]
    effects = { forbids = ["io"] }
}
"#,
            );
        for id in ["compress", "csrf", "cache"] {
            repo.write(
                &format!("src/middleware/{id}/index.ts"),
                &format!("export function {id}(): void {{}}\n"),
            )
            .write(
                &format!("src/middleware/{id}/index.test.ts"),
                "export function test_middleware(): void {}\n",
            )
            .spec(
                &format!("{id}.k"),
                &format!(
                    r#"
import ael
import ael.impl
import ael.ref

ael.Component("{id}") {{
    parent = ref.component("middleware")
    title = "Fixture", statement = "Sibling middleware."
}}
impl.Bind(ref.component("{id}")) {{ owns = [impl.glob("src/middleware/{id}/**")] }}
ael.Operation(ref.component("{id}"), "{id}") {{ title = "Fixture", statement = "Run middleware." }}
impl.Bind(ref.component("{id}").operation("{id}")) {{
    code = [impl.symbol("{id}")]
    verified_by = [impl.file("src/middleware/{id}/index.test.ts")]
}}
"#,
                ),
            );
        }
        repo
    }

    fn assert_closed_objects(schema: &Value) {
        match schema {
            Value::Object(fields) => {
                if fields.get("type").and_then(Value::as_str) == Some("object")
                    && fields.contains_key("properties")
                {
                    assert_eq!(fields["additionalProperties"], false, "{schema}");
                }
                fields.values().for_each(assert_closed_objects);
            }
            Value::Array(items) => items.iter().for_each(assert_closed_objects),
            _ => {}
        }
    }

    #[test]
    fn contract_batch_schema_has_closed_dto_objects() {
        let schema = crate::schema::json_schema_for::<EditContractBatch>();
        assert_eq!(schema["$schema"], crate::schema::SCHEMA_DIALECT);
        assert_eq!(schema["properties"]["items"]["type"], "array");
        assert_closed_objects(&schema);
        assert_closed_objects(&crate::schema::json_schema_for::<HistoryBatch>());
    }

    #[test]
    fn contract_partial_batch_warns_and_keeps_available_items() {
        let repo = middleware_repo();
        repo.spec(
            "broken/bad.k",
            r#"import ael

ael.Component("broken") { unknown_field = true }
"#,
        );
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let paths = [AUTH.to_owned()];
        assert_eq!(
            EditContractBatch::for_paths(&bound, None, &paths).corpus_status,
            CorpusStatus::Complete
        );
        assert!(!workspace.compile_error_messages().is_empty());
        let batch =
            EditContractBatch::for_paths_with_status(&bound, None, &paths, CorpusStatus::Partial);
        assert_eq!(batch.corpus_status, CorpusStatus::Partial);
        assert_eq!(
            serde_json::to_value(&batch).unwrap()["corpus_status"],
            "partial"
        );
        assert!(matches!(
            batch.items.as_slice(),
            [EditContractItem::Ok { .. }]
        ));
        let markdown = batch.render_markdown();
        assert!(markdown.starts_with(
            "> Warning: partial spec compilation; rules from unhealthy directories may be missing."
        ));
        assert!(markdown.contains("component.auth_middleware"));
    }

    #[test]
    fn contract_component_anchor_keeps_sibling_invariant_at_component_scope() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let contract = EditContract::for_path(&bound, None, AUTH).unwrap();
        assert!(
            contract.anchors[0]
                .entities
                .iter()
                .any(|key| key == "component.auth_middleware")
        );
        let jwt = contract
            .invariants
            .iter()
            .find(|rule| rule.entity == "invariant.jwt_algorithm_pinned_by_caller")
            .unwrap();
        assert_eq!(jwt.scope, ScopeLevel::Component);
        assert!(
            !contract
                .verifiers
                .iter()
                .any(|verifier| verifier.entity == jwt.entity)
        );
    }

    #[test]
    fn contract_test_file_lists_only_verifiers_in_that_file() {
        let repo = middleware_repo();
        let file = "src/utils/buffer.test.ts";
        repo.write(file, "export function checksBuffer() {}\n")
            .spec(
                "buffer.k",
                r#"
import ael
import ael.impl
import ael.ref

ael.Invariant("buffer_size") {
    title = "Fixture", statement = "Buffer sizes are stable."
    scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("buffer_size")) {
    verified_by = [
        impl.symbol("checksBuffer"),
        impl.file("src/middleware/jwt/jwt.test.ts")
    ]
}
"#,
            );
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        assert!(
            workspace.compile_errors().is_empty(),
            "{:?}",
            workspace.compile_error_summary()
        );
        let index = SymbolIndex::build(repo.root(), effective_ignore_filter(&[]).patterns());
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let contract = EditContract::for_path(&bound, None, file).unwrap();
        let [verifier] = contract.verifiers.as_slice() else {
            panic!("expected one bound verifier, got {:?}", contract.verifiers);
        };
        assert_eq!(verifier.entity, "invariant.buffer_size");
        assert_eq!(verifier.kind, "symbol");
        assert_eq!(verifier.file.as_deref(), Some(file));
        assert_eq!(verifier.line, Some(1));
    }

    #[test]
    fn contract_uses_the_production_index_for_existing_file_boundaries() {
        let repo = middleware_repo();
        let asset = "src/middleware/bearer-auth/options.json";
        let parser = "src/middleware/bearer-auth/bench_parser.ts";
        repo.write(asset, "{}")
            .write(parser, "export function parse() {}");
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);

        let contract = EditContract::for_path(&bound, None, asset).unwrap();
        assert!(contract.exists);
        assert!(contract.owners.iter().any(|owner| owner.primary));
        assert!(!contract.boundaries_enforced);
        assert!(index.contains_file(parser));
        assert!(
            EditContract::for_path(&bound, None, parser)
                .unwrap()
                .boundaries_enforced
        );
        assert!(
            !EditContract::for_path(&bound, None, "src/middleware/new.json")
                .unwrap()
                .boundaries_enforced
        );
    }

    #[test]
    fn contract_directory_uses_glob_ownership() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let paths =
            ["src/middleware/bearer-auth/", "src/middleware/bearer-auth"].map(str::to_owned);
        let batch = EditContractBatch::for_paths(&bound, None, &paths);
        let [EditContractItem::Ok { contract, .. }] = batch.items.as_slice() else {
            panic!("expected one directory contract, got {:?}", batch.items);
        };
        assert_eq!(serde_json::to_value(contract.kind).unwrap(), "directory");
        assert!(contract.exists);
        assert!(contract.boundaries_enforced);
        assert_eq!(
            contract
                .forbids
                .iter()
                .map(|rule| rule.target.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                "component.adapter",
                "component.client",
                "component.jsx",
                "component.tooling"
            ])
        );
        assert!(contract.owners.iter().any(|owner| {
            owner.primary
                && owner.entity == "component.auth_middleware"
                && owner.glob == "src/middleware/bearer-auth/**"
        }));
    }

    #[test]
    fn contract_directory_matches_extension_globs_even_before_children_are_indexed() {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("directory_contract", &[])
            .write("src/caller.ts", "export function caller() {}")
            .write("src/nested/other.ts", "export function other() {}")
            .spec(
                "system.k",
                r#"
import ael
import ael.impl
import ael.ref
ael.Component("caller") {
    title = "Fixture", statement = "Call application services."
    forbids = [ref.component("callee")]
}
ael.Component("callee") { title = "Fixture", statement = "Provide an isolated service." }
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/*.ts")] }
"#,
            );
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        assert!(
            workspace.compile_errors().is_empty(),
            "{:?}",
            workspace.compile_errors()
        );
        let index = SymbolIndex::default();
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let contract = EditContract::for_path(&bound, None, "src").unwrap();

        assert_eq!(serde_json::to_value(contract.kind).unwrap(), "directory");
        assert!(contract.boundaries_enforced);
        assert_eq!(contract.owners[0].glob, "src/*.ts");
        assert_eq!(contract.forbids[0].target, "component.callee");
        assert!(
            !EditContract::for_path(&bound, None, "src/nested")
                .unwrap()
                .boundaries_enforced
        );
    }

    #[test]
    fn contract_predicts_indexed_kind_for_a_bench_prefixed_source_file() {
        let repo = middleware_repo();
        let file = "src/middleware/bearer-auth/bench_parser.ts";
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let filter = effective_ignore_filter(&[]);
        let before = SymbolIndex::build(repo.root(), filter.patterns());
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &before);
        let prospective = EditContract::for_path(&bound, None, file).unwrap();
        assert!(!prospective.exists);
        assert_eq!(prospective.kind, FileKind::Source);
        assert!(prospective.boundaries_enforced);

        repo.write(file, "export function parse() {}");
        let after = SymbolIndex::build(repo.root(), filter.patterns());
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &after);
        let existing = EditContract::for_path(&bound, None, file).unwrap();
        assert!(after.contains_file(file));
        assert!(existing.exists);
        assert_eq!(existing.kind, prospective.kind);
        assert_eq!(
            existing.boundaries_enforced,
            prospective.boundaries_enforced
        );
    }

    fn scope_repo() -> TestRepo {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("scope_fixture", &[])
            .write("src/lib.rs", "pub fn run() {}\n")
            .write("src/helper.rs", "pub fn help() {}\n")
            .write("tests/core_rule.rs", "#[test]\nfn core_rule() {}\n")
            .write("tests/run.rs", "#[test]\nfn run() {}\n")
            .write("loose/free.rs", "pub fn free() {}\n")
            .spec(
                "system.k",
                r#"
import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
ael.Operation(ref.component("core"), "run") {
    title = "Fixture", statement = "Run."
    preserves = [ref.invariant("run_rule")]
}
impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("run")]
    verified_by = [impl.file("tests/run.rs")]
}
ael.Invariant("core_rule") {
    title = "Fixture", statement = "Core stays consistent."
    scope = [ref.component("core")]
}
impl.Bind(ref.invariant("core_rule")) { verified_by = [impl.file("tests/core_rule.rs")] }
ael.Invariant("run_rule") {
    title = "Fixture", statement = "Run is idempotent."
    scope = [ref.component("core").operation("run")]
}
ael.Constraint("run_limit") {
    category = "resource"
    title = "Fixture", statement = "Run stays under a second."
    scope = [ref.component("core").operation("run")]
}
ael.Decision("run_design") {
    title = "Fixture", statement = "Run in one pass."
    rationale = "Simpler."
    governs = [ref.component("core").operation("run")]
}
"#,
            );
        repo
    }

    fn scope_contract(repo: &TestRepo, path: &str) -> (EditContract, String) {
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        assert_eq!(workspace.compile_error_messages(), Vec::<String>::new());
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let batch = EditContractBatch::for_paths(&bound, None, &[path.to_owned()]);
        let markdown = batch.render_markdown();
        let [EditContractItem::Ok { contract, .. }] = batch.items.as_slice() else {
            panic!("expected one contract: {batch:?}");
        };
        (contract.as_ref().clone(), markdown)
    }

    #[test]
    fn contract_falls_back_to_the_component_verifiers() {
        let repo = scope_repo();
        let (contract, markdown) = scope_contract(&repo, "src/helper.rs");
        assert!(contract.verifiers.is_empty(), "{contract:?}");
        let targets: Vec<_> = contract
            .component_verifiers
            .iter()
            .map(|verifier| (verifier.entity.as_str(), verifier.target.as_str()))
            .collect();
        assert_eq!(targets, [("invariant.core_rule", "tests/core_rule.rs")]);
        assert!(
            markdown.contains(
                "## Verify after editing\nNo verifier covers this file. Run the verifiers of its component:\n- `tests/core_rule.rs` — invariant.core_rule"
            ),
            "{markdown}"
        );
    }

    #[test]
    fn contract_with_file_verifiers_skips_the_component_fallback() {
        let repo = scope_repo();
        let (contract, markdown) = scope_contract(&repo, "src/lib.rs");
        assert!(!contract.verifiers.is_empty(), "{contract:?}");
        assert!(contract.component_verifiers.is_empty(), "{contract:?}");
        assert!(
            !markdown.contains("Run the verifiers of its component"),
            "{markdown}"
        );
    }

    #[test]
    fn contract_of_an_unowned_file_still_has_a_verify_section() {
        let repo = scope_repo();
        let (contract, markdown) = scope_contract(&repo, "loose/free.rs");
        assert!(contract.owners.is_empty(), "{contract:?}");
        assert!(
            markdown.contains("## Verify after editing\nNo verifier covers this file.\n"),
            "{markdown}"
        );
        assert!(!markdown.contains("## Also in scope"), "{markdown}");
    }

    #[test]
    fn contract_lists_unlisted_entities_in_scope_by_id() {
        let repo = scope_repo();
        let (contract, markdown) = scope_contract(&repo, "src/helper.rs");
        let scope = &contract.also_in_scope;
        assert_eq!(scope.operations, ["operation.core::run"]);
        assert_eq!(scope.invariants, ["invariant.run_rule"]);
        assert_eq!(scope.constraints, ["constraint.run_limit"]);
        assert_eq!(scope.decisions, ["decision.run_design"]);
        assert!(
            markdown.contains(
                "## Also in scope\n- Operations: `operation.core::run`\n- Invariants: `invariant.run_rule`\n- Constraints: `constraint.run_limit`\n- Decisions: `decision.run_design`\n\nExpand any id: `ael inspect <id>`"
            ),
            "{markdown}"
        );
    }

    #[test]
    fn contract_of_a_non_code_check_file_lists_its_own_check() {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("other_fixture", &[])
            .write("src/lib.rs", "pub fn serve() {}\n")
            .write("proofs/api.tla", "---- MODULE api ----\n====\n")
            .spec(
                "system.k",
                r#"
import ael
import ael.impl
import ael.ref

ael.Component("api") { title = "Fixture", statement = "API." }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/**")] }
ael.Operation(ref.component("api"), "serve") { title = "Fixture", statement = "Serve." }
impl.Bind(ref.component("api").operation("serve")) {
    code = [impl.symbol("serve")]
    verified_by = [impl.file("proofs/api.tla")]
}
"#,
            );
        let (proof, markdown) = scope_contract(&repo, "proofs/api.tla");
        assert_eq!(proof.kind, FileKind::Other);
        let verifiers: Vec<_> = proof
            .verifiers
            .iter()
            .map(|c| (c.entity.as_str(), c.target.as_str()))
            .collect();
        assert_eq!(verifiers, [("operation.api::serve", "proofs/api.tla")]);
        assert!(
            markdown.contains("## Verify after editing\n- `proofs/api.tla` — operation.api::serve"),
            "{markdown}"
        );
    }

    #[test]
    fn contract_does_not_repeat_listed_entities_in_scope() {
        let repo = scope_repo();
        let (contract, _) = scope_contract(&repo, "src/lib.rs");
        let listed = contract.listed_entities();
        assert!(listed.contains("invariant.run_rule"), "{listed:?}");
        for (_, ids) in contract.also_in_scope.groups() {
            assert!(
                ids.iter().all(|id| !listed.contains(id.as_str())),
                "{ids:?}"
            );
        }
        assert!(contract.also_in_scope.operations.is_empty(), "{contract:?}");
    }

    #[test]
    fn contract_batch_markdown_separates_success_and_error_items() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::default();
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let batch =
            EditContractBatch::for_paths(&bound, None, &[AUTH.to_owned(), "../outside".to_owned()]);
        let markdown = batch.render_markdown();
        assert!(
            markdown.contains("\n\n---\n\n# Edit contract: ../outside\n"),
            "{markdown}"
        );
        assert!(markdown.ends_with('\n'));
    }

    #[test]
    fn history_batch_renders_each_item_with_the_history_template() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let report =
            HistoryReport::build(repo.root(), &workspace, "invariant.valid_token", 0).unwrap();
        let batch = HistoryBatch {
            items: vec![
                HistoryBatchItem::Ok {
                    target: "invariant.valid_token".to_owned(),
                    history: Box::new(report.clone()),
                },
                HistoryBatchItem::Error {
                    target: "nope".to_owned(),
                    error: ItemError::new(ItemErrorCode::UnknownTarget, "No entity matches."),
                },
            ],
        };
        let markdown = batch.render_markdown(false);
        assert!(
            markdown.starts_with(report.render_markdown().trim_end()),
            "{markdown}"
        );
        assert!(markdown.contains("decision.auth_tokens"), "{markdown}");
        assert!(
            markdown.ends_with("\n\n---\n\n# History: `nope`\n\n> No entity matches.\n"),
            "{markdown}"
        );
        let wire = serde_json::to_value(&batch).unwrap();
        assert_eq!(wire["items"][0]["history"]["entity"]["id"], "valid_token");
        assert_eq!(wire["items"][1]["error"]["code"], "unknown_target");
    }

    #[test]
    fn contract_forbid_reports_the_declared_subtree_once() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let contract = EditContract::for_path(&bound, None, AUTH).unwrap();
        let jsx_targets: Vec<_> = contract
            .forbids
            .iter()
            .filter(|rule| rule.target.starts_with("component.jsx"))
            .map(|rule| rule.target.as_str())
            .collect();
        assert_eq!(jsx_targets, ["component.jsx"]);
    }

    #[test]
    fn contract_keeps_only_file_local_operations_and_verifiers() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        if let Some(errors) = workspace.compile_error_summary() {
            panic!("invalid middleware fixture:\n{errors}");
        }
        let index = SymbolIndex::build(
            repo.root(),
            crate::drift::effective_ignore_filter(&[]).patterns(),
        );
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let contract = EditContract::for_path(&bound, None, AUTH).unwrap();
        let markdown = contract.render_markdown(AUTH);
        for sibling in ["compress", "csrf", "cache"] {
            assert!(!markdown.contains(sibling), "{markdown}");
        }
        assert_eq!(contract.uses, ["component.crypto"]);
        assert_eq!(
            contract
                .owners
                .iter()
                .filter(|owner| owner.primary)
                .map(|owner| owner.entity.as_str())
                .collect::<Vec<_>>(),
            ["component.audit", "component.auth_middleware"]
        );
        assert_eq!(contract.anchors.len(), 1);
        assert!(
            contract.anchors[0]
                .signature
                .as_deref()
                .unwrap()
                .contains("token: string")
        );
        assert_eq!(
            contract
                .verifiers
                .iter()
                .map(|verifier| verifier.file.as_deref().unwrap())
                .collect::<Vec<_>>(),
            [AUTH_TEST, "src/middleware/bearer-auth/invariant.test.ts"]
        );
        assert_eq!(contract.tests, ["src/middleware/bearer-auth/extra.test.ts"]);
        assert_eq!(contract.decisions.len(), 1);
        assert_eq!(contract.decisions[0].entity, "decision.auth_tokens");
        assert_eq!(contract.forbidden_effects.len(), 1);
        assert_eq!(contract.forbidden_effects[0].entity, "flow.request");
        assert!(
            markdown.contains("child of `component.middleware`"),
            "{markdown}"
        );
        assert!(markdown.contains("Reject invalid tokens."), "{markdown}");
        assert!(
            !markdown.contains("Middleware honors ordering."),
            "{markdown}"
        );

        assert_eq!(markdown.matches("`component.adapter`").count(), 1);

        let test = EditContract::for_path(&bound, None, AUTH_TEST).unwrap();
        assert!(matches!(test.kind, FileKind::Test));
        assert!(!test.boundaries_enforced);
        assert_eq!(test.verifiers.len(), 1);
        assert_eq!(test.verifiers[0].file.as_deref(), Some(AUTH_TEST));
        assert_eq!(test.under_test, [AUTH]);
    }

    #[test]
    fn contract_projects_live_signature_and_lock_state() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let graph = &workspace.graph;
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), graph, &index);
        let lock = bound.compute_lock();
        let contract = EditContract::for_path(&bound, Some(&lock), AUTH).unwrap();
        assert_eq!(contract.anchors[0].lock_state, LockState::Match);
        let unlocked = EditContract::for_path(&bound, Some(&Lockfile::new()), AUTH).unwrap();
        assert_eq!(unlocked.anchors[0].lock_state, LockState::Unlocked);

        for (source, expected) in [
            (
                "export function authorize(token: string): boolean { return false; }",
                LockState::Match,
            ),
            (
                "export function authorize(token: number): boolean { return false; }",
                LockState::SignatureChanged,
            ),
        ] {
            repo.write(AUTH, source);
            let index = SymbolIndex::build(repo.root(), &[]);
            let bound = BoundWorkspace::new(repo.root(), graph, &index);
            let edited = EditContract::for_path(&bound, Some(&lock), AUTH).unwrap();
            assert_eq!(edited.anchors[0].lock_state, expected);
        }
    }

    #[test]
    fn contract_names_each_lock_state_in_plain_words() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let lock = bound.compute_lock();
        let render = |lock: Option<&Lockfile>| {
            EditContract::for_path(&bound, lock, AUTH)
                .unwrap()
                .render_markdown(AUTH)
        };
        assert!(render(Some(&lock)).contains("| signature locked"));
        assert!(render(Some(&Lockfile::new())).contains("| not in the lock yet"));
        assert!(render(None).contains("| no lock file"));

        repo.write(
            AUTH,
            "export function authorize(token: number): boolean { return false; }",
        );
        let index = SymbolIndex::build(repo.root(), &[]);
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let changed = EditContract::for_path(&bound, Some(&lock), AUTH)
            .unwrap()
            .render_markdown(AUTH);
        assert!(
            changed.contains("| signature differs from the lock"),
            "{changed}"
        );
        for retired in ["| match", "unattested", "| unavailable"] {
            assert!(!changed.contains(retired), "{changed}");
        }
    }

    #[test]
    fn contract_batch_keeps_prospective_files_and_isolates_escapes() {
        let repo = middleware_repo();
        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let index = SymbolIndex::default();
        let bound = BoundWorkspace::new(repo.root(), &workspace.graph, &index);
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), repo.path("escape")).unwrap();
        let paths = [HMAC, "/tmp/escape.ts", HMAC, "escape/future.ts", AUTH].map(str::to_owned);
        let batch = EditContractBatch::for_paths(&bound, None, &paths);
        let [
            EditContractItem::Ok { file, contract },
            EditContractItem::Error { error, .. },
            EditContractItem::Error {
                error: symlink_error,
                ..
            },
            EditContractItem::Ok { .. },
        ] = batch.items.as_slice()
        else {
            panic!("unexpected batch: {batch:?}");
        };
        assert_eq!(file, HMAC);
        assert!(!contract.exists);
        assert_eq!(contract.owners.len(), 1);
        assert_eq!(contract.owners[0].entity, "component.middleware");
        assert!(contract.owners[0].primary);
        assert_eq!(
            contract
                .forbids
                .iter()
                .map(|rule| rule.target.as_str())
                .collect::<Vec<_>>(),
            ["component.adapter", "component.client", "component.tooling"]
        );
        assert!(contract.notes.iter().any(|note| {
            matches!(note.code, ContractNoteCode::SiblingComponentNotMatched)
                && note.message.contains("auth_middleware")
        }));
        assert!(matches!(error.code, ItemErrorCode::OutsideRepo));
        assert!(matches!(symlink_error.code, ItemErrorCode::OutsideRepo));
        assert!(batch.render_markdown().contains("(does not exist yet)"));
    }
}
