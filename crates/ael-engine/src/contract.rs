//! File-local edit obligations projected from the live workspace bindings.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ael_ast::{
    IgnoreFilter, RepoFileKind, SymbolSpan, classify_repo_path, dir_of, extract_symbols,
    glob_matches, glob_specificity, normalize_rel_path, normalize_repo_path, supported_source,
};
use ael_model::views::DependencyDto;
pub use ael_model::views::contract::OwnershipOutcome;
use ael_model::views::contract::{CodeBindingDto, OwnerScope, ScopedRules};
pub use ael_model::views::{
    AlsoInScopeDto, AnchoredSymbolDto, BoundVerifierDto, ContractNoteCode, ContractNoteDto,
    DecisionRefDto, EffectForbidDto, FileKind, ForbidRuleDto, ItemError, ItemErrorCode,
    OperationContractDto, OwnerRef, PinState, ScopeLevel, ScopedRuleDto,
};
use ael_model::{EdgeRel, EntityKey, EntityKind, Graph, Pinfile, VerifierRef};
use fs_err as fs;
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

/// Local obligations for a repository file or directory.
///
/// Wraps [`ael_model::views::EditContract`] transparently on the wire while adding workspace
/// projection.
#[derive(
    Debug,
    Clone,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    derive_more::Deref,
    derive_more::DerefMut,
)]
pub struct EditContract {
    #[serde(flatten)]
    #[deref]
    #[deref_mut]
    pub inner: ael_model::views::EditContract,
}

// Language extractors can tag test symbols in files that still enter the production index. Only
// ignored test-shaped files are reported as tests; the path classification lives in `ael_ast`.
fn file_kind_for_path(file: &str, excluded_from_production: bool) -> FileKind {
    match classify_repo_path(file) {
        RepoFileKind::Other => FileKind::Other,
        RepoFileKind::Test(_) if excluded_from_production => FileKind::Test,
        RepoFileKind::Source(_) | RepoFileKind::Test(_) => FileKind::Source,
    }
}

impl EditContract {
    /// Resolve local editing obligations, including glob ownership for directories and future files.
    ///
    /// # Errors
    /// The path must identify a file or directory location within the workspace.
    pub fn for_path(
        bound: &BoundWorkspace<'_>,
        pin: Option<&Pinfile>,
        path: &str,
    ) -> Result<Self, ItemError> {
        let mut workspace = ContractWorkspace::new(bound, pin)?;
        let (file, state) = workspace.resolve_path(path)?;
        Ok(workspace.project(&file, state))
    }
}

impl EditContractBatch {
    /// Resolve distinct paths in first-seen order, keeping errors alongside successful items.
    #[must_use]
    pub fn for_paths(bound: &BoundWorkspace<'_>, pin: Option<&Pinfile>, paths: &[String]) -> Self {
        Self::for_paths_with_status(bound, pin, paths, CorpusStatus::Complete)
    }

    /// Resolve distinct paths in first-seen order with the caller's spec compilation status.
    #[must_use]
    pub fn for_paths_with_status(
        bound: &BoundWorkspace<'_>,
        pin: Option<&Pinfile>,
        paths: &[String],
        corpus_status: CorpusStatus,
    ) -> Self {
        let mut workspace = ContractWorkspace::new(bound, pin);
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
                        let workspace = workspace.as_mut().expect("path resolved in workspace");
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
}

struct ContractWorkspace<'b, 'a> {
    bound: &'b BoundWorkspace<'a>,
    pin: Option<&'b Pinfile>,
    root: Option<PathBuf>,
    ignore: IgnoreFilter,
    // Populated only for owners requested by this batch; discarded before the next refresh.
    forbid_rules: BTreeMap<EntityKey, Vec<ForbidRuleDto>>,
}

struct FileAnchors<'a> {
    anchors: Vec<AnchoredSymbolDto>,
    code_bindings: Vec<CodeBindingDto>,
    operations: BTreeMap<String, OperationContractDto>,
    local_entities: BTreeSet<&'a EntityKey>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathState {
    File,
    Directory,
    Prospective,
}

/// Deduplication key for contract requests. Absolute paths require a matching root.
/// Filesystem aliases and symlink confinement are checked during resolution.
#[must_use]
pub fn lexical_path_key(root: Option<&Path>, input: &str) -> Option<String> {
    lexical_path(root, input).ok()
}

fn outside() -> ItemError {
    ItemError::new(
        ItemErrorCode::OutsideRepo,
        "Path escapes the repository root.",
    )
}

fn invalid() -> ItemError {
    ItemError::new(
        ItemErrorCode::InvalidPath,
        "Expected a repository file or directory path.",
    )
}

fn lexical_path<'a>(
    roots: impl IntoIterator<Item = &'a Path>,
    input: &str,
) -> Result<String, ItemError> {
    if input.trim().is_empty() || input.contains('\0') {
        return Err(invalid());
    }
    let input = input.replace('\\', "/");
    let path = Path::new(&input);
    let relative = if path.is_absolute() {
        roots
            .into_iter()
            .find_map(|root| path.strip_prefix(root).ok())
            .ok_or_else(outside)?
            .to_str()
            .ok_or_else(invalid)?
    } else {
        &input
    };
    normalize_rel_path(".", relative).ok_or_else(outside)
}

impl<'b, 'a> ContractWorkspace<'b, 'a> {
    fn new(bound: &'b BoundWorkspace<'a>, pin: Option<&'b Pinfile>) -> Result<Self, ItemError> {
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
            pin,
            root,
            ignore: effective_ignore_filter(&custom),
            forbid_rules: BTreeMap::new(),
        })
    }

    fn resolve_path(&self, input: &str) -> Result<(String, PathState), ItemError> {
        let roots = self
            .root
            .as_deref()
            .into_iter()
            .chain(self.bound.repo_root());
        let file = lexical_path(roots, input)?;
        let Some(root) = &self.root else {
            if file.is_empty() {
                return Err(invalid());
            }
            let exists = self.bound.repo_files().contains(&file)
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

    fn project(&mut self, file: &str, state: PathState) -> EditContract {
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
        let scope = OwnerScope::for_file(graph, &file_owners);
        let indexed = bound.index().contains_file(file);
        let excluded_from_production = self.ignore.is_ignored(file);
        let kind = match state {
            PathState::Directory => FileKind::Directory,
            PathState::File if indexed => FileKind::Source,
            _ => file_kind_for_path(file, excluded_from_production),
        };
        let ownership = match kind {
            FileKind::Directory => OwnershipOutcome::Directory,
            FileKind::Test => OwnershipOutcome::Test,
            FileKind::Other => OwnershipOutcome::NonSource,
            FileKind::Source
                if !indexed
                    && (excluded_from_production
                        || !supported_source(file)
                        || self.git_excludes(file).unwrap_or_default()) =>
            {
                OwnershipOutcome::Ignored
            }
            FileKind::Source if file_owners.is_empty() => OwnershipOutcome::UnownedWillFail,
            FileKind::Source => OwnershipOutcome::Owned,
        };
        let boundaries_enforced = match state {
            PathState::File => indexed && !file_owners.is_empty(),
            PathState::Directory => !file_owners.is_empty(),
            PathState::Prospective => ownership == OwnershipOutcome::Owned,
        };
        let owners: BTreeMap<_, _> = owner_globs
            .into_iter()
            .map(|(key, glob)| (key, scope.owner(graph, key, glob)))
            .collect();
        let OwnerScope { primary, ancestors } = scope;
        let FileAnchors {
            anchors,
            code_bindings,
            operations,
            local_entities,
        } = self.anchors(file);
        let (uses, mut dependencies) =
            DependencyDto::for_file(graph, primary.iter().copied(), &local_entities);
        if indexed && !dependencies.is_empty() {
            let mut imports = BTreeMap::<String, BTreeSet<usize>>::new();
            for span in bound
                .index()
                .file(file)
                .iter()
                .filter(|span| span.is_import())
            {
                for target in bound.import_components(span).keys() {
                    imports
                        .entry(target.to_string())
                        .or_default()
                        .insert(span.start_line());
                }
            }
            for dependency in &mut dependencies {
                dependency.observed_import_lines =
                    Some(imports.get(&dependency.to).cloned().unwrap_or_default());
            }
        }
        let rules =
            ScopedRules::for_file(graph, &local_entities, &code_bindings, &primary, &ancestors);
        let mut verifiers = if kind == FileKind::Test {
            Vec::new()
        } else {
            self.verifiers(rules.direct_verifier_owners(graph, &local_entities), None)
        };
        let verified = bound.entities_for_verifier_path(file, bound.index());
        let unverified_gaps = rules.unverified_gaps(
            graph,
            &local_entities,
            &primary,
            verified.iter().map(|entity| &entity.key),
        );
        // A test file, or a non-code file such as a proof, can itself be a bound verifier.
        if matches!(kind, FileKind::Test | FileKind::Other) {
            for verifier in
                self.verifiers(verified.into_iter().map(|entity| &entity.key), Some(file))
            {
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
        let component_verifiers =
            self.verifiers(rules.component_verifier_owners(graph, &primary), None);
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

        // Forbidden imports are governed by the most-specific owner(s), matching
        // `ael check`: a child component's file must not list a parent's ban on
        // the child itself as a self-prohibition (#141).
        let forbid_owners: BTreeSet<_> = if state == PathState::Directory {
            file_owners.clone()
        } else {
            let primary = bound.primary_file_components(file);
            let filtered: BTreeSet<_> = file_owners
                .iter()
                .copied()
                .filter(|owner| primary.contains(owner))
                .collect();
            if filtered.is_empty() {
                file_owners.clone()
            } else {
                filtered
            }
        };

        let mut contract = EditContract {
            inner: ael_model::views::EditContract {
                kind,
                ownership,
                exists: state != PathState::Prospective,
                notes: contract_notes(graph, &owners, ownership),
                owners: owners.into_values().collect(),
                boundaries_enforced,
                forbids: if boundaries_enforced {
                    self.forbids(&forbid_owners)
                } else {
                    Vec::new()
                },
                forbidden_effects: EffectForbidDto::for_file(graph, &local_entities),
                uses,
                dependencies,
                anchors,
                code_bindings,
                operations,
                decisions: rules.decisions(graph, &primary),
                invariants: rules.invariants.into_values().collect(),
                constraints: rules.constraints.into_values().collect(),
                assumptions: rules.assumptions,
                verifiers,
                component_verifiers,
                unverified_gaps,
                tests,
                under_test,
                also_in_scope: AlsoInScopeDto::default(),
            },
        };
        contract.also_in_scope =
            contract.related_entities(graph, &primary, &ancestors, &local_entities);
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
        let mut owners = BTreeMap::new();
        for path in self.bound.repo_files().with_prefix(&prefix) {
            for owner in self.bound.file_components(path) {
                let found = self.matching_glob(owner, path);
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

    fn forbids(&mut self, owners: &BTreeSet<&EntityKey>) -> Vec<ForbidRuleDto> {
        let mut rules = BTreeMap::new();
        let graph = self.bound.graph();
        for owner in owners {
            let cached = self
                .forbid_rules
                .entry((*owner).clone())
                .or_insert_with(|| {
                    let mut declarations = BTreeMap::new();
                    for (target, (declared_by, entry)) in graph.component_forbids(owner).expanded()
                    {
                        // Apply the self-edge exemption before grouping by the declaration.
                        if &target != *owner {
                            declarations
                                .entry((entry.key(), declared_by))
                                .or_insert(entry);
                        }
                    }
                    declarations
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
                });
            for rule in cached {
                rules
                    .entry((rule.target.clone(), rule.declared_by.clone()))
                    .or_insert_with(|| rule.clone());
            }
        }
        rules.into_values().collect()
    }

    fn anchors(&self, file: &str) -> FileAnchors<'a> {
        let mut local_entities = BTreeSet::new();
        let mut anchors: Vec<_> = self
            .bound
            .index()
            .file(file)
            .iter()
            .filter(|span| !span.is_import())
            .filter_map(|span| {
                let bindings = self.bound.concrete_bindings(span)?;
                local_entities.extend(bindings.owners());
                let symbol = span.canonical_name();
                Some(AnchoredSymbolDto {
                    pin_state: pin_state(self.pin, bindings.owners(), &symbol, span),
                    lines: [span.start_line(), span.end_line()],
                    signature: span.signature().map(str::to_owned),
                    ..bindings.anchor(symbol.into_owned())
                })
            })
            .collect();
        anchors.sort_by(|a, b| a.lines.cmp(&b.lines).then_with(|| a.symbol.cmp(&b.symbol)));
        let code_bindings = self
            .bound
            .file_bindings(file)
            .map_or_else(Vec::new, |bindings| {
                local_entities.extend(&bindings.entities);
                bindings.sites.clone()
            });
        let operations =
            OperationContractDto::for_entities(self.bound.graph(), local_entities.iter().copied());
        FileAnchors {
            anchors,
            code_bindings,
            operations,
            local_entities,
        }
    }

    fn colocated_tests(&self, file: &str) -> Vec<String> {
        let directory = dir_of(file);
        let index = self.bound.index();
        let nearby: BTreeSet<_> = self
            .bound
            .repo_files()
            .paths()
            .chain(
                index
                    .verification_spans()
                    .iter()
                    .map(|span| span.file.as_str()),
            )
            .filter(|path| dir_of(path) == directory)
            .collect();
        nearby
            .into_iter()
            .filter(|path| {
                *path != file
                    && file_kind_for_path(path, self.ignore.is_ignored(path)) == FileKind::Test
                    && self
                        .bound
                        .entities_for_verifier_path(path, index)
                        .is_empty()
            })
            .map(str::to_owned)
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
                        && file_kind_for_path(path, self.ignore.is_ignored(path))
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

    fn verifiers<'k>(
        &self,
        entities: impl Iterator<Item = &'k EntityKey>,
        only_file: Option<&str>,
    ) -> Vec<BoundVerifierDto> {
        let mut verifiers = Vec::new();
        for key in entities {
            for verifier in self.bound.graph().verifier_refs(key) {
                let mut locations = Vec::new();
                match verifier {
                    VerifierRef::File(file) => {
                        locations.push((Some(normalize_repo_path(&file.path).into_owned()), None));
                    }
                    VerifierRef::Symbol(symbol) => {
                        let (resolution, matches) = self.bound.resolve_verification_symbol(symbol);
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
                        let files = self.bound.verifier_scoped_files(key);
                        locations.extend(
                            self.bound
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
                        .filter(|(file, _)| {
                            only_file.is_none_or(|path| file.as_deref() == Some(path))
                        })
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
}

fn pin_state<'a>(
    pin: Option<&Pinfile>,
    owners: impl Iterator<Item = &'a EntityKey>,
    symbol: &str,
    span: &SymbolSpan,
) -> PinState {
    let Some(pin) = pin else {
        return PinState::Unavailable;
    };
    let signature = span
        .signature()
        .map(|sig| blake3::hash(sig.as_bytes()).to_hex());
    owners
        .map(|key| {
            let Some(entry) = pin
                .entities
                .get(key)
                .and_then(|entity| entity.signatures.get(symbol))
            else {
                return PinState::Unpinned;
            };
            if entry
                .signature_hash
                .as_deref()
                .is_some_and(|hash| signature.as_ref().is_none_or(|live| live.as_str() != hash))
            {
                PinState::SignatureChanged
            } else if entry.file != span.file.as_str() {
                PinState::Unpinned
            } else {
                PinState::Match
            }
        })
        .max()
        .expect("anchored symbol has owners")
}

fn contract_notes(
    graph: &Graph,
    owners: &BTreeMap<&EntityKey, OwnerRef>,
    ownership: OwnershipOutcome,
) -> Vec<ContractNoteDto> {
    let mut notes = Vec::new();
    let note = match ownership {
        OwnershipOutcome::UnownedWillFail => Some((
            ContractNoteCode::Unowned,
            "No component owns this production source. It fails `ael check` with `bind/unowned-file`.",
        )),
        OwnershipOutcome::Test => Some((
            ContractNoteCode::TestsNotBoundaryChecked,
            "Tests are exempt from import boundary checks.",
        )),
        OwnershipOutcome::Ignored => Some((
            ContractNoteCode::IgnoredFile,
            "This file is excluded from production indexing.",
        )),
        _ => None,
    };
    if let Some((code, message)) = note {
        notes.push(ContractNoteDto {
            code,
            message: message.to_owned(),
        });
    }
    for (key, owner) in owners
        .iter()
        .filter(|(_, owner)| owner.primary && ownership != OwnershipOutcome::Directory)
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
mod tests;
