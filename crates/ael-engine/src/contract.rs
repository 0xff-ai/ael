//! File-local edit obligations projected from the live workspace bindings.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::target::{PathState, lexical_path, resolve_workspace_path};
use ael_ast::{
    IgnoreFilter, Role, SymbolSpan, dir_of, glob_matches, glob_specificity, normalize_repo_path,
};
use ael_model::views::context::ForbiddenOrigins;
pub use ael_model::views::contract::OwnershipOutcome;
use ael_model::views::contract::{
    ContractEvidence, ContractObligations, EditContractFrame, FileBindings, FileObligationInputs,
};
pub use ael_model::views::{
    AnchoredSymbolDto, BoundVerifierDto, ContractNoteCode, ContractNoteDto, FileKind, ItemError,
    ItemErrorCode, OwnerClaim, OwnerRef, PinState, SymbolContractFocusDto, SymbolOwnerDto,
    TestFileProtectionDto, TestFileProtectionKind,
};
use ael_model::views::{DecisionRefDto, ScopeLevel, ScopedRuleDto};
use ael_model::{EdgeRel, EntityKey, EntityKind, Graph, Pinfile, VerifierRef};
use serde::{Deserialize, Serialize};

use crate::bound::{AnchorLoc, BoundWorkspace, ResolvedVerifier, SpanLoc};
use crate::git::GitRepo;
use crate::map::CorpusStatus;
use crate::refs::{ImporterIndex, summarize_importers_direct};
use crate::{ResolvedTarget, TargetSpec};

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
        let mut workspace = ContractWorkspace::new(bound, pin, false)?;
        let (file, state) = workspace.resolve_path(path)?;
        Ok(workspace.project(&file, state, None))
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
        Self::collect(
            bound,
            pin,
            corpus_status,
            false,
            paths.iter().map(|path| (path.as_str(), path)),
            |ws, path| {
                let (file, state) = ws.resolve_path(path)?;
                Ok((file, state, None))
            },
        )
    }

    /// Resolve file, `FILE#SYMBOL`, and `--symbol NAME` requests in first-seen order.
    /// Task queries include satisfied requirements and their evidence beyond file-local bindings.
    #[must_use]
    pub fn for_targets(
        bound: &BoundWorkspace<'_>,
        pin: Option<&Pinfile>,
        targets: &[String],
        symbols: &[String],
        corpus_status: CorpusStatus,
    ) -> Self {
        let queries: Vec<_> = targets
            .iter()
            .map(|s| (s, false))
            .chain(symbols.iter().map(|s| (s, true)))
            .filter(|(raw, _)| !raw.trim().is_empty())
            .collect();
        let batch_importers = queries.len() > 1;
        Self::collect(
            bound,
            pin,
            corpus_status,
            batch_importers,
            queries
                .into_iter()
                .map(|(raw, force_symbol)| (raw.trim(), (raw, force_symbol))),
            |ws, &(raw, force_symbol)| {
                let (target, state) = ws.resolve_target(raw.trim(), force_symbol)?;
                Ok((target.canonical.clone(), state, Some(target)))
            },
        )
    }

    fn collect<'b, 'a, Q>(
        bound: &'b BoundWorkspace<'a>,
        pin: Option<&'b Pinfile>,
        corpus_status: CorpusStatus,
        batch_importers: bool,
        queries: impl IntoIterator<Item = (&'b str, Q)>,
        mut resolve: impl FnMut(
            &ContractWorkspace<'b, 'a>,
            &Q,
        )
            -> Result<(String, PathState, Option<ResolvedTarget<'b>>), ItemError>,
    ) -> Self {
        let mut workspace = ContractWorkspace::new(bound, pin, batch_importers);
        let mut seen = BTreeSet::new();
        let mut errors = BTreeSet::new();
        let mut items = Vec::new();
        for (raw, query) in queries {
            let resolved = workspace
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|ws| resolve(ws, &query));
            match resolved {
                Ok((key, state, target)) if seen.insert(key.clone()) => {
                    let ws = workspace.as_mut().expect("resolved workspace");
                    let file = target.as_ref().map_or(key.as_str(), |t| t.file.as_str());
                    let contract = ws.project(file, state, target.as_ref());
                    items.push(EditContractItem::Ok {
                        file: key,
                        contract: Box::new(contract),
                    });
                }
                Err(error) if errors.insert(raw.to_owned()) => {
                    items.push(EditContractItem::Error {
                        file: raw.to_owned(),
                        error,
                    })
                }
                _ => {}
            }
        }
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
    batch_importers: bool,
    importers: std::cell::OnceCell<ImporterIndex<'a>>,
}

struct FileAnchors<'a> {
    anchors: Vec<AnchoredSymbolDto>,
    local: FileBindings<'a>,
}

impl<'b, 'a> ContractWorkspace<'b, 'a> {
    fn new(
        bound: &'b BoundWorkspace<'a>,
        pin: Option<&'b Pinfile>,
        batch_importers: bool,
    ) -> Result<Self, ItemError> {
        let root = bound
            .repo_root()
            .map(Path::canonicalize)
            .transpose()
            .map_err(ItemError::workspace)?;
        let ignore = match bound.path_ignore() {
            Some(ignore) => ignore.clone(),
            None => {
                let custom = root
                    .as_ref()
                    .map(|root| ael_kcl::load_ignore_patterns(&root.join(".ael")))
                    .transpose()
                    .map_err(ItemError::workspace)?
                    .unwrap_or_default();
                IgnoreFilter::new(custom)
            }
        };
        Ok(Self {
            bound,
            pin,
            root,
            ignore,
            forbidden_origins: ForbiddenOrigins::new(),
            batch_importers,
            importers: std::cell::OnceCell::new(),
        })
    }

    fn resolve_target(
        &self,
        query: &str,
        force_symbol: bool,
    ) -> Result<(ResolvedTarget<'b>, PathState), ItemError> {
        let mut spec = if force_symbol {
            TargetSpec::Symbol(query.to_owned())
        } else {
            TargetSpec::parse_with_index(
                query,
                |path| match &self.root {
                    Some(root) => root.join(path).symlink_metadata().is_ok(),
                    None => lexical_path(None, path)
                        .is_ok_and(|file| self.bound.repo_files().contains(&file)),
                },
                Some(self.bound.index()),
            )
        };
        let state = match &mut spec {
            TargetSpec::File(file) | TargetSpec::FileSymbol { file, .. } => {
                let (path, state) = self.resolve_path(file)?;
                *file = path;
                state
            }
            TargetSpec::Symbol(_) => PathState::File,
        };
        let target = match spec.resolve(self.bound.index()) {
            Ok(target) => target,
            Err(error)
                if !force_symbol
                    && error.code == ItemErrorCode::UnknownTarget
                    && state == PathState::File =>
            {
                let TargetSpec::FileSymbol { file, symbol } = &spec else {
                    return Err(error);
                };
                if symbol.is_empty() {
                    return Err(error);
                }
                return Ok((
                    ResolvedTarget {
                        canonical: file.clone(),
                        file: file.clone(),
                        symbol: None,
                        resolution_note: Some(format!(
                            "Symbol `{symbol}` not indexed in `{file}` (may be macro-generated or private); showing file contract."
                        )),
                    },
                    state,
                ));
            }
            Err(error) => return Err(error),
        };
        if matches!(spec, TargetSpec::Symbol(_)) {
            self.resolve_path(&target.file)?;
        }
        Ok((target, state))
    }

    fn test_protection(&self, file: &str, kind: FileKind) -> Option<TestFileProtectionDto> {
        let (whole_file_claims, pinned_symbols) = self.bound.file_verifier_claims(file);
        if kind != FileKind::Test && whole_file_claims.is_empty() && pinned_symbols.is_empty() {
            return None;
        }
        let protection = if !whole_file_claims.is_empty() {
            TestFileProtectionKind::WholeFile
        } else if !pinned_symbols.is_empty() {
            TestFileProtectionKind::SymbolPinned
        } else {
            TestFileProtectionKind::Unpinned
        };
        Some(TestFileProtectionDto {
            protection,
            whole_file_claims: whole_file_claims.into_iter().collect(),
            pinned_symbols: pinned_symbols.into_iter().collect(),
        })
    }

    fn project_symbol_focus(
        &self,
        file: &str,
        span: &SymbolSpan,
        is_test: bool,
        verifier_entities: &BTreeSet<EntityKey>,
    ) -> SymbolContractFocusDto {
        let bound = self.bound;
        let index = bound.index();
        let owners: Vec<String> = bound
            .symbol_owners(span)
            .into_iter()
            .map(ToString::to_string)
            .collect();
        let mut code_entities = BTreeSet::new();
        if let Some(bindings) = bound.concrete_bindings(span) {
            code_entities.extend(bindings.owners().cloned());
        }
        let direct_entities: Vec<String> = code_entities
            .union(verifier_entities)
            .map(ToString::to_string)
            .collect();
        let verifier_owners: Vec<&EntityKey> = if is_test {
            verifier_entities.iter().collect()
        } else {
            code_entities.iter().collect()
        };
        let mut direct_verifiers = self.verifiers(verifier_owners.into_iter(), None);
        direct_verifiers.sort_by(|a, b| {
            (
                &a.entity,
                &a.kind,
                &a.target,
                &a.file,
                a.line,
                &a.purpose,
                a.pin_state,
            )
                .cmp(&(
                    &b.entity,
                    &b.kind,
                    &b.target,
                    &b.file,
                    b.line,
                    &b.purpose,
                    b.pin_state,
                ))
        });
        direct_verifiers.dedup();
        let observed_importers = if self.batch_importers {
            self.importers
                .get_or_init(|| ImporterIndex::build(index))
                .summary(index, file, Some(span))
        } else {
            summarize_importers_direct(index, file, Some(span))
        };
        SymbolContractFocusDto {
            file: file.to_owned(),
            symbol: span.canonical_name().into_owned(),
            kind: span.kind().as_str().to_owned(),
            lines: [span.start_line(), span.end_line()],
            is_test_entry: span.is_test_entry(),
            owners,
            direct_entities,
            direct_verifiers,
            observed_importers,
        }
    }

    fn resolve_path(&self, input: &str) -> Result<(String, PathState), ItemError> {
        if let Some(root) = &self.root {
            return resolve_workspace_path(root, self.bound.repo_root(), input);
        }
        let file = lexical_path(None, input)?;
        if file.is_empty() {
            return Err(ItemError::new(
                ItemErrorCode::InvalidPath,
                "Expected a repository path.",
            ));
        }
        let state = if self.bound.repo_files().contains(&file)
            || self.bound.index().role(&file).is_some()
        {
            PathState::File
        } else {
            PathState::Prospective
        };
        Ok((file, state))
    }

    // A language-recognized path carries its adapter role unless `[ael] ignore` excludes it.
    fn file_kind(&self, file: &str) -> FileKind {
        let index = self.bound.index();
        if index.is_manifest(file)
            || ael_langs::builtins()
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

    fn project(
        &mut self,
        file: &str,
        state: PathState,
        target: Option<&ResolvedTarget<'_>>,
    ) -> EditContract {
        let focus = target.and_then(|query| query.symbol);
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
        let FileAnchors { anchors, mut local } = self.anchors(file, focus);
        let symbol_ownership = (state != PathState::Directory && kind != FileKind::Irrelevant)
            .then(|| collect_symbol_ownership(bound, file))
            .flatten();
        let focus_is_test = focus.is_some_and(|span| {
            span.is_test() || bound.index().role(file) == Some(Role::Test) || kind == FileKind::Test
        });
        let focus_verifiers =
            focus.map(|span| bound.verifier_entities_for_span(file, span, focus_is_test));
        let verified: Vec<_> = if let Some(entities) = &focus_verifiers {
            entities
                .iter()
                .filter_map(|key| graph.entities.get_key_value(key).map(|(key, _)| key))
                .collect()
        } else {
            bound
                .entities_for_verifier_path(file, bound.index())
                .into_iter()
                .map(|entity| &entity.key)
                .collect()
        };
        if focus.is_some() {
            local.entities.extend(verified.iter().copied());
        }
        let (subjects, requirements) =
            collect_requirements(graph, &mut local, &file_owners, target.is_some());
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
        let mut obligations = ContractObligations::derive(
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
        extend_subject_decisions(
            graph,
            &mut obligations.decisions,
            &subjects,
            focus.is_some(),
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
        let tests =
            if focus.is_some() || state == PathState::Directory || kind == FileKind::Irrelevant {
                Vec::new()
            } else {
                self.colocated_tests(file)
            };
        let under_test = if focus.is_none() && kind == FileKind::Test && state == PathState::File {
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
        let mut symbol_owners = symbol_ownership
            .map(|ownership| ownership.entries)
            .unwrap_or_default();
        if let Some(span) = focus {
            symbol_owners.retain(|entry| span.canonical_name_eq(&entry.symbol));
        }
        let mut inner = obligations.into_edit_contract(EditContractFrame {
            requirements,
            canonical: target
                .map_or(file, |query| query.canonical.as_str())
                .to_owned(),
            resolution_note: target.and_then(|query| query.resolution_note.clone()),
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
        });
        inner.target_symbol = focus.map(|span| {
            self.project_symbol_focus(
                file,
                span,
                focus_is_test,
                focus_verifiers.as_ref().expect("focus verifiers"),
            )
        });
        inner.test_protection = (state != PathState::Directory)
            .then(|| self.test_protection(file, kind))
            .flatten();
        EditContract { inner }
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

    fn anchors(&self, file: &str, focus: Option<&SymbolSpan>) -> FileAnchors<'b> {
        let mut local = FileBindings::default();
        let mut anchors: Vec<_> = self
            .bound
            .index()
            .file(file)
            .iter()
            .filter(|span| !span.is_import() && span.is_production())
            .filter(|span| focus.is_none_or(|target| target.bytes == span.bytes))
            .filter_map(|span| {
                let bindings = self.bound.concrete_bindings(span)?;
                local.entities.extend(bindings.owners());
                let symbol = span.canonical_name();
                Some(AnchoredSymbolDto {
                    pin_state: pin_state(self.bound, self.pin, bindings.owners(), span),
                    lines: [span.start_line(), span.end_line()],
                    signature: span.signature().map(str::to_owned),
                    ..bindings.anchor(symbol.into_owned())
                })
            })
            .collect();
        anchors.sort_by(|a, b| a.lines.cmp(&b.lines).then_with(|| a.symbol.cmp(&b.symbol)));
        if let Some(bindings) = self.bound.file_bindings(file) {
            local.sites.clone_from(&bindings.sites);
            local.entities.extend(&bindings.entities);
            if let Some(span) = focus {
                let labels = self.bound.index().file_labels(file);
                local.sites.retain(|site| {
                    site.label.as_ref().is_none_or(|label| {
                        labels.iter().any(|mark| {
                            mark.tag == label.tag
                                && mark.line == label.line
                                && span.bytes.contains(mark.scope)
                        })
                    })
                });
                local.entities.retain(|key| {
                    local
                        .sites
                        .iter()
                        .any(|site| site.entity == key.to_string())
                        || anchors
                            .iter()
                            .any(|anchor| anchor.entities.contains(&key.to_string()))
                });
            }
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
        let graph = self.bound.graph();
        let mut verifiers = Vec::new();
        for key in entities {
            for (verifier, resolved) in graph
                .verifier_refs(key)
                .iter()
                .zip(self.bound.entity_resolved_verifiers(key))
            {
                let mut locations: Vec<(Option<String>, Option<usize>, Option<&SymbolSpan>)> =
                    Vec::new();
                match (verifier, resolved) {
                    (VerifierRef::File(_), ResolvedVerifier::File { norm_path, .. }) => {
                        locations.push((Some(norm_path.clone()), None, None));
                    }
                    (
                        VerifierRef::Symbol(sym),
                        ResolvedVerifier::Symbol {
                            resolution,
                            matches,
                        },
                    ) => {
                        let location = |loc: &SpanLoc| {
                            let span = self.bound.span_at(loc);
                            (
                                Some(span.file.as_str().to_owned()),
                                Some(span.start_line()),
                                Some(span),
                            )
                        };
                        match resolution {
                            AnchorLoc::Unique(loc) => locations.push(location(loc)),
                            AnchorLoc::Ambiguous if only_file.is_some() => {
                                locations.extend(matches.iter().map(location));
                            }
                            _ => locations.push((
                                sym.file
                                    .as_deref()
                                    .map(|file| normalize_repo_path(file).into_owned()),
                                None,
                                None,
                            )),
                        }
                    }
                    (VerifierRef::Label(_), ResolvedVerifier::Label { matches }) => {
                        locations.extend(matches.iter().map(|loc| {
                            let span = self.bound.label_at(loc);
                            (Some(span.file.as_str().to_owned()), Some(span.line), None)
                        }));
                        if locations.is_empty() {
                            locations.push((None, None, None));
                        }
                    }
                    _ => {}
                }
                for (file, line, span) in locations {
                    if !only_file.is_none_or(|path| file.as_deref() == Some(path)) {
                        continue;
                    }
                    let pin_state = verifier_pin_state(self.bound, self.pin, key, verifier, span);
                    verifiers.push(BoundVerifierDto {
                        file,
                        line,
                        pin_state,
                        ..BoundVerifierDto::declared(key, verifier)
                    });
                }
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
        let symbol = span.reference_name().to_owned();
        let bindings = bound.concrete_bindings(span);
        let mut purposes = Vec::new();
        for &owner in &owners {
            let (symbols, owner_purposes) = by_owner.entry(owner).or_default();
            symbols.push(symbol.clone());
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
            symbol,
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
        .map(|span| span.reference_name().to_owned())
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

fn collect_requirements<'a>(
    graph: &'a Graph,
    local: &mut FileBindings<'a>,
    file_owners: &BTreeSet<&'a EntityKey>,
    include_requirements: bool,
) -> (BTreeSet<&'a EntityKey>, Vec<ScopedRuleDto>) {
    if !include_requirements {
        return (BTreeSet::new(), Vec::new());
    }
    let subjects = graph.applicable_subjects(
        local
            .entities
            .iter()
            .copied()
            .chain(file_owners.iter().copied()),
    );
    let mut requirements = Vec::new();
    for &key in &subjects {
        if key.kind != EntityKind::Requirement {
            continue;
        }
        let Some(entity) = graph.entities.get(key) else {
            continue;
        };
        let via = graph
            .incoming(key)
            .iter()
            .find(|edge| edge.rel == EdgeRel::Satisfies && subjects.contains(&edge.src))
            .map_or(key, |edge| &edge.src);
        requirements.push(ScopedRuleDto {
            entity: key.to_string(),
            title: entity.title.clone(),
            category: "requirement".to_owned(),
            statement: entity.statement.clone(),
            description: entity.description.clone(),
            rationale: entity.rationale.clone(),
            via: via.to_string(),
            scope: if via.kind == EntityKind::Component {
                ScopeLevel::Component
            } else {
                ScopeLevel::Symbol
            },
            when: entity.config_gates().to_vec(),
            assumes: Vec::new(),
            bounds: graph.bounds_for_entity(key),
        });
        local.entities.insert(key);
    }
    (subjects, requirements)
}

fn extend_subject_decisions(
    graph: &Graph,
    decisions: &mut Vec<DecisionRefDto>,
    subjects: &BTreeSet<&EntityKey>,
    include_non_requirements: bool,
) {
    let mut seen: BTreeSet<_> = decisions.iter().map(|d| d.entity.clone()).collect();
    for &subject in subjects {
        if !include_non_requirements && subject.kind != EntityKind::Requirement {
            continue;
        }
        for decision in graph.decisions_for(subject) {
            let entity = decision.key.to_string();
            if seen.insert(entity.clone()) {
                decisions.push(DecisionRefDto {
                    entity,
                    via: subject.to_string(),
                    title: Some(decision.title),
                    statement: Some(decision.statement),
                });
            }
        }
    }
}

fn verifier_pin_state(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    owner: &EntityKey,
    verifier: &VerifierRef,
    span: Option<&SymbolSpan>,
) -> Option<PinState> {
    if pin.is_none() {
        return Some(PinState::Unavailable);
    }
    match verifier {
        VerifierRef::Symbol(_) => {
            let Some(span) = span else {
                return Some(PinState::Unpinned);
            };
            crate::drift::pin::compare_verifier_symbol_pin(bound, pin, owner, span)
                .map(crate::drift::pin::AnchorPinStatus::into_pin_state)
        }
        VerifierRef::File(file_ref) => {
            let path = normalize_repo_path(&file_ref.path);
            crate::drift::pin::compare_verifier_file_pin(bound, pin, owner, path.as_ref())
                .map(crate::drift::pin::AnchorPinStatus::into_pin_state)
        }
        VerifierRef::Label(_) => Some(PinState::Unavailable),
    }
}

fn pin_state<'a>(
    bound: &BoundWorkspace<'_>,
    pin: Option<&Pinfile>,
    owners: impl Iterator<Item = &'a EntityKey>,
    span: &SymbolSpan,
) -> PinState {
    let Some(pin) = pin else {
        return PinState::Unavailable;
    };
    owners
        .filter_map(|key| crate::drift::pin::compare_code_symbol_pin(bound, Some(pin), key, span))
        .map(crate::drift::pin::AnchorPinStatus::into_pin_state)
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
