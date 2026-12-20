//! File-local edit obligations projected from the live workspace bindings.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ael_ast::{
    IgnoreFilter, Role, SymbolSpan, dir_of, glob_matches, glob_specificity, normalize_rel_path,
    normalize_repo_path,
};
use ael_model::views::context::ForbiddenOrigins;
pub use ael_model::views::contract::OwnershipOutcome;
use ael_model::views::contract::{
    ContractEvidence, ContractObligations, EditContractFrame, FileBindings, FileObligationInputs,
};
pub use ael_model::views::{
    AnchoredSymbolDto, BoundVerifierDto, ContractNoteCode, ContractNoteDto, FileKind, ItemError,
    ItemErrorCode, OwnerClaim, OwnerRef, PinState, SymbolOwnerDto,
};
use ael_model::{EdgeRel, EntityKey, EntityKind, Graph, Pinfile, VerifierRef};
use fs_err as fs;
use serde::{Deserialize, Serialize};

use crate::bound::{AnchorResolution, BoundWorkspace};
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
    /// Resolve distinct paths in first-seen order with the caller's spec compilation status.
    #[must_use]
    pub fn for_paths(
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
    forbidden_origins: ForbiddenOrigins,
}

struct FileAnchors<'a> {
    anchors: Vec<AnchoredSymbolDto>,
    local: FileBindings<'a>,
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
            ignore: IgnoreFilter::new(custom),
            forbidden_origins: ForbiddenOrigins::new(),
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

    // A language-recognized path carries its adapter role unless `[ael] ignore` excludes it.
    fn file_kind(&self, file: &str) -> FileKind {
        let index = self.bound.index();
        if ael_langs::builtins()
            .language_for_path(Path::new(file))
            .is_none()
        {
            return FileKind::Other;
        }
        if index.is_enabled_source(file) && !self.ignore.is_ignored(file) {
            match index.classify_path(file) {
                Role::Test => FileKind::Test,
                Role::Irrelevant => FileKind::Irrelevant,
                Role::Production => FileKind::Source,
            }
        } else {
            FileKind::Source
        }
    }

    fn project(&mut self, file: &str, state: PathState) -> EditContract {
        let bound = self.bound;
        let graph = bound.graph();
        let indexed = bound.index().contains_file(file);
        let kind = match state {
            PathState::Directory => FileKind::Directory,
            PathState::File if indexed => FileKind::Source,
            _ => self.file_kind(file),
        };
        let owner_globs = if kind == FileKind::Irrelevant {
            BTreeMap::new()
        } else if state == PathState::Directory {
            self.directory_owner_globs(file)
        } else {
            bound
                .file_components(file)
                .into_iter()
                .map(|key| (key, self.matching_glob(key, file)))
                .collect()
        };
        let file_owners: BTreeSet<_> = owner_globs.keys().copied().collect();
        let ownership = match kind {
            FileKind::Directory => OwnershipOutcome::Directory,
            FileKind::Test => OwnershipOutcome::Test,
            FileKind::Irrelevant => OwnershipOutcome::Irrelevant,
            FileKind::Other => OwnershipOutcome::NonSource,
            FileKind::Source
                if !indexed
                    && (self.ignore.is_ignored(file)
                        || !bound.index().is_enabled_source(file)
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
        let FileAnchors { anchors, local } = self.anchors(file);
        let symbol_ownership = (state != PathState::Directory && kind != FileKind::Irrelevant)
            .then(|| collect_symbol_ownership(bound, file))
            .flatten();
        let verified: Vec<_> = bound
            .entities_for_verifier_path(file, bound.index())
            .into_iter()
            .map(|entity| &entity.key)
            .collect();
        let primary_owners = (boundaries_enforced && state != PathState::Directory)
            .then(|| bound.primary_file_components(file));
        let forbid_owners = if !boundaries_enforced {
            None
        } else if let Some(primary) = primary_owners.as_ref() {
            Some(primary)
        } else {
            Some(&file_owners)
        };
        if let Some(forbid_owners) = forbid_owners {
            for &owner in forbid_owners {
                self.forbidden_origins
                    .entry(owner.clone())
                    .or_insert_with(|| {
                        graph
                            .component_forbids(owner)
                            .expanded()
                            .map(|(target, origin)| (target, origin.into()))
                            .collect()
                    });
            }
        }
        let observed_imports = || {
            let mut imports = BTreeMap::<String, BTreeSet<usize>>::new();
            for span in bound.index().file_imports(file) {
                for target in bound.import_components(span).keys() {
                    imports
                        .entry(target.to_string())
                        .or_default()
                        .insert(span.start_line());
                }
            }
            imports
        };
        let obligations = ContractObligations::derive(
            graph,
            FileObligationInputs {
                owners: &file_owners,
                local,
                verified_entities: &verified,
                forbid_owners,
                forbidden_origins: Some(&self.forbidden_origins),
                evidence: if indexed {
                    ContractEvidence::Observed(&observed_imports)
                } else {
                    ContractEvidence::DeclaredOnly
                },
            },
        );
        let owners: BTreeMap<_, _> = owner_globs
            .into_iter()
            .filter_map(|(key, glob)| {
                let mut owner = obligations.scope.owner(graph, key, glob)?;
                let file_claim = graph
                    .file_refs(key)
                    .into_iter()
                    .find(|claim| normalize_repo_path(&claim.path).as_ref() == file);
                let symbol_claim = symbol_ownership
                    .as_ref()
                    .filter(|_| glob.is_none())
                    .and_then(|ownership| ownership.by_owner.get(key));
                if let Some(file_claim) = file_claim {
                    owner.claim = OwnerClaim::File;
                    owner.file = Some(file.to_owned());
                    if let Some(purpose) = &file_claim.purpose {
                        owner.purpose = Some(purpose.clone());
                    }
                } else if let Some((symbols, purposes)) = symbol_claim {
                    owner.claim = OwnerClaim::Symbol;
                    owner.symbols.clone_from(symbols);
                    if owner.purpose.is_none() && !purposes.is_empty() {
                        owner.purpose =
                            Some(purposes.iter().cloned().collect::<Vec<_>>().join("; "));
                    }
                }
                Some((key, owner))
            })
            .collect();
        let verifiers = BoundVerifierDto::for_file(
            kind,
            || self.verifiers(obligations.direct_verifier_owners(), None),
            || self.verifiers(verified.iter().copied(), Some(file)),
        );
        let component_verifiers = self.verifiers(obligations.component_verifier_owners(), None);
        let tests = if state == PathState::Directory || kind == FileKind::Irrelevant {
            Vec::new()
        } else {
            self.colocated_tests(file)
        };
        let under_test = if kind == FileKind::Test && state == PathState::File {
            self.under_test(file)
        } else {
            Vec::new()
        };

        let mut notes = contract_notes(graph, &owners, ownership);
        if let Some(ownership) = &symbol_ownership
            && !ownership.unbound.is_empty()
        {
            let noun = if ownership.unbound.len() == 1 {
                "declaration"
            } else {
                "declarations"
            };
            let names = ownership
                .unbound
                .iter()
                .map(|symbol| format!("`{symbol}`"))
                .collect::<Vec<_>>()
                .join(", ");
            notes.push(ContractNoteDto {
                code: ContractNoteCode::UnboundSymbols,
                message: format!(
                    "Unclaimed production {noun}: {names}. `ael check` reports `bind/unbound-symbol`."
                ),
            });
        }
        let symbol_owners = symbol_ownership
            .map(|ownership| ownership.entries)
            .unwrap_or_default();
        EditContract {
            inner: obligations.into_edit_contract(EditContractFrame {
                kind,
                ownership,
                exists: state != PathState::Prospective,
                notes,
                owners: owners.into_values().collect(),
                symbol_owners,
                boundaries_enforced,
                anchors,
                verifiers,
                component_verifiers,
                tests,
                under_test,
            }),
        }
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
            .into_iter()
            .filter(|glob| glob_matches(glob, file))
            .max_by_key(|glob| glob_specificity(glob))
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

    fn anchors(&self, file: &str) -> FileAnchors<'b> {
        let mut local = FileBindings::default();
        let mut anchors: Vec<_> = self
            .bound
            .index()
            .file(file)
            .iter()
            .filter(|span| !span.is_import() && span.is_production())
            .filter_map(|span| {
                let bindings = self.bound.concrete_bindings(span)?;
                local.entities.extend(bindings.owners());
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
        if let Some(bindings) = self.bound.file_bindings(file) {
            local.entities.extend(&bindings.entities);
            local.sites.clone_from(&bindings.sites);
        }
        FileAnchors { anchors, local }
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
                    && self.file_kind(path) == FileKind::Test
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
        let spans = if index.contains_file(file) {
            index.file(file)
        } else {
            index.file_verification_imports(file)
        };
        spans
            .iter()
            .filter(|span| span.is_import())
            .flat_map(|span| index.resolve_import_targets(span))
            .filter(|path| index.contains_file(path) && self.file_kind(path) == FileKind::Source)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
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
                            file,
                            line,
                            ..BoundVerifierDto::declared(key, verifier)
                        }),
                );
            }
        }
        verifiers
    }
}

struct SymbolOwnership<'a> {
    entries: Vec<SymbolOwnerDto>,
    unbound: Vec<String>,
    /// Each owner's declarations in this file and their distinct purposes.
    by_owner: BTreeMap<&'a EntityKey, (Vec<String>, BTreeSet<String>)>,
}

/// Per-declaration ownership of a file with explicit `impl.symbol(...)` claims, in file order.
fn collect_symbol_ownership<'a>(
    bound: &BoundWorkspace<'a>,
    file: &str,
) -> Option<SymbolOwnership<'a>> {
    if bound.file_all_symbol_owners(file).is_empty() {
        return None;
    }
    let mut declarations: Vec<&SymbolSpan> = bound
        .index()
        .file(file)
        .iter()
        .filter(|span| span.as_decl().is_some() && span.is_production())
        .collect();
    declarations.sort_by_key(|span| (span.start_line(), span.end_line(), &span.qualified));
    let mut entries = Vec::with_capacity(declarations.len());
    let mut by_owner: BTreeMap<&'a EntityKey, (Vec<String>, BTreeSet<String>)> = BTreeMap::new();
    let mut unbound_spans: Vec<&SymbolSpan> = Vec::new();
    for &span in &declarations {
        let owners = bound.symbol_owners(span);
        let bindings = bound.concrete_bindings(span);
        let mut purposes = Vec::new();
        for &owner in &owners {
            let (symbols, owner_purposes) = by_owner.entry(owner).or_default();
            symbols.push(span.qualified.clone());
            let purpose = bindings.and_then(|binding| binding.purpose_for(owner));
            if let Some(purpose) = purpose {
                if !purposes.contains(&purpose) {
                    purposes.push(purpose.clone());
                }
                owner_purposes.insert(purpose);
            }
        }
        if owners.is_empty() {
            unbound_spans.push(span);
        }
        entries.push(SymbolOwnerDto {
            symbol: span.qualified.clone(),
            lines: [span.start_line(), span.end_line()],
            owners: owners.iter().map(ToString::to_string).collect(),
            purpose: (!purposes.is_empty()).then(|| purposes.join("; ")),
        });
    }
    // Report only outermost unbound declarations; their members are unbound with them.
    let unbound = unbound_spans
        .iter()
        .filter(|&&span| {
            !unbound_spans
                .iter()
                .any(|&outer| !std::ptr::eq(outer, span) && outer.contains_member(span))
        })
        .map(|span| span.qualified.clone())
        .collect();
    Some(SymbolOwnership {
        entries,
        unbound,
        by_owner,
    })
}

/// Unbound top-level production declarations in files with explicit symbol claims.
pub(crate) fn unbound_symbols(bound: &BoundWorkspace<'_>, file: &str) -> Vec<String> {
    collect_symbol_ownership(bound, file)
        .map(|ownership| ownership.unbound)
        .unwrap_or_default()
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
    let signature = crate::drift::signature_hash(span, pin.scheme);
    owners
        .filter(|key| key.kind != EntityKind::Component)
        .map(|key| {
            let Some(entry) = pin
                .entities
                .get(key)
                .and_then(|entity| entity.signatures.get(symbol))
            else {
                return PinState::Unpinned;
            };
            if entry.signature_hash != signature {
                PinState::SignatureChanged
            } else if entry.file != span.file.as_str() {
                PinState::Unpinned
            } else {
                PinState::Match
            }
        })
        .max()
        .unwrap_or(PinState::Unpinned)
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
            "No component owns this production source. It fails `ael check` with `bind/unbound-file`.",
        )),
        OwnershipOutcome::Test => Some((
            ContractNoteCode::TestsNotBoundaryChecked,
            "Tests are exempt from import boundary checks.",
        )),
        OwnershipOutcome::Irrelevant => Some((
            ContractNoteCode::IrrelevantFile,
            "Classified as irrelevant (non-production, non-test); excluded from ownership, boundaries, labels, and drift.",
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
