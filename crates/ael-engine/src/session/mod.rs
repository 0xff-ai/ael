//! Stateful, synchronous, in-process AEL session engine with split cache invalidation.
//!
//! [`Engine`] lazily loads and caches the compiled `.ael/` [`Workspace`], the Tree-sitter
//! [`SymbolIndex`], and Git base-revision snapshots, invalidating each layer independently:
//! - Source edits update [`SymbolIndex`] without recompiling KCL.
//! - Ignore or language selection changes rebuild the index using the warm lowering cache.
//! - Git snapshots use resolved object IDs, with a configuration fingerprint for each index.

mod cache;
mod reports;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ael_ast::{
    DirSource, IgnoreFilter, IndexConfig, RepoFiles, RepoPath, SourceEntry, SourceSet, SymbolIndex,
};
use ael_model::{
    AgentDiagnostic, CheckPhases, Diagnostic, EntityKey, PhaseState, Pinfile, Rule, Severity,
    Workspace,
};
use anyhow::anyhow;

use crate::bound::BoundWorkspace;
use crate::change;
use crate::context::{
    ContextBuilder, ContextEnvelope, ContextOptions, ContextScope, SnippetOptions,
};
use crate::diff::DiffReport;
use crate::drift::{CodeDriftComparer, DriftBase, PrecedentCache};
use crate::error::{EngineError, EngineResult};
use crate::features::{build_base_index_config, build_head_index_config};
use crate::git::{DiffTarget, GitBehaviorReport, GitRepo, GitRev, resolve_commit_tree};
use crate::history::HistoryReport;
use crate::ignore::collect_git_behavior_files;
use crate::manifests::ManifestFacts;
use crate::scan::{RepoScan, ScanOptions, render_scan_jsonl};
pub use crate::session::cache::SharedEngineCache;
use crate::session::cache::{
    CheckCacheKey, CheckInputs, GitRevCache, LiveCache, SourceInputs, pins_digest,
};
use crate::spec_fs::{SpecDir, UnsupportedPinScheme};
use crate::vet::{VetOptions, VetReport};

pub use self::reports::{
    CheckOptions, CheckOutcome, CheckReport, EngineConfig, EvaluatedCheck, FindingId,
    KnownFindings, PinDelta, PinReport, RefreshStatus, ShowEntityDetail, ShowQuery, ShowReport,
    SourceSlice, binding_guidance, split_reexport_location,
};

pub(crate) const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CHECK_BASELINES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PinMode {
    Write,
    Preview,
    Migrate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BaseResolution {
    Resolved(String),
    Failed(String),
}

type ChangeBaseResolutions = BTreeMap<GitRev, BaseResolution>;

fn resolve_rev_at_baseline(
    git: &GitRepo<'_>,
    pinned_oid: &str,
    rev: &GitRev,
) -> anyhow::Result<String> {
    let raw = rev.as_str();
    let effective = if raw == "HEAD" || raw == "@" {
        return Ok(pinned_oid.to_owned());
    } else if let Some(suffix) = raw
        .strip_prefix("HEAD")
        .filter(|s| s.starts_with(['~', '^', ':', '@']))
        .or_else(|| raw.strip_prefix('@').filter(|s| s.starts_with(['~', '^'])))
    {
        GitRev::parse(format!("{pinned_oid}{suffix}"))?
    } else {
        rev.clone()
    };
    git.resolve_rev(&effective)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CheckBaselineKey {
    base: GitRev,
    strict: bool,
    allow_spec_edit: bool,
}

#[derive(Debug, Clone)]
struct CheckBaseline {
    key: CheckBaselineKey,
    change_bases: ChangeBaseResolutions,
    diagnostics: Vec<AgentDiagnostic>,
}

impl CheckBaseline {
    fn is_current(&self, repo_root: &Path) -> bool {
        if self.change_bases.is_empty() {
            return true;
        }
        let git = GitRepo::new(repo_root);
        let pinned_oid = self.key.base.as_str();
        self.change_bases.iter().all(|(rev, res)| {
            match (resolve_rev_at_baseline(&git, pinned_oid, rev).ok(), res) {
                (Some(live), BaseResolution::Resolved(cached)) => &live == cached,
                (None, BaseResolution::Failed(_)) => true,
                _ => false,
            }
        })
    }
}

#[derive(Debug, Clone)]
struct GitBehaviorCache {
    head_oid: String,
    window: usize,
    files_hash: [u8; 32],
    report: GitBehaviorReport,
}

/// Stateful, synchronous, in-process AEL session engine.
#[derive(Debug, Clone)]
pub struct Engine {
    config: EngineConfig,
    ael_dir: PathBuf,
    live: LiveCache,
    git_cache: GitRevCache,
    git_behavior: Option<GitBehaviorCache>,
    check_baselines: VecDeque<CheckBaseline>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpecLoadPolicy {
    /// Fail on invalid `.ael/` or invalid `kcl.mod`; missing/empty `.ael/` uses `kcl.mod` (or defaults).
    FailOnSpecError { use_manifest_when_empty: bool },
    /// Validate `kcl.mod` and keep working when `.ael/` is absent or `.k` files fail (`scan`).
    BestEffortWithManifest,
    /// Never fail on `.ael/`, `kcl.mod`, or index config errors; record `degraded_notes` (`diff --impact`).
    GracefulDegrade,
}

struct SpecLoadState {
    has_authored_spec: bool,
    spec_loaded: bool,
    spec_reloaded: bool,
    source_reloaded: bool,
    config: IndexConfig,
    degraded_notes: Vec<String>,
    load_errors: Vec<String>,
}

impl Engine {
    fn bound_live(&self) -> BoundWorkspace<'_> {
        let ws = self.live.workspace().expect("workspace loaded");
        let index = self.live.index().expect("live index loaded");
        let config = self.live.index_config().expect("live index config loaded");
        let bound = match self.live.ownership() {
            Some(ownership) => BoundWorkspace::for_check(
                &self.config.repo_root,
                &ws.graph,
                index,
                ownership,
                self.live.snapshot(),
            ),
            None => BoundWorkspace::for_worktree(
                &self.config.repo_root,
                &ws.graph,
                index,
                self.live.snapshot(),
            ),
        };
        bound.with_path_ignore(&config.exclude)
    }

    fn load_strict(&mut self) -> EngineResult<()> {
        self.live
            .ensure_loaded(&self.config.repo_root, &self.ael_dir)
            .map(|_| ())
    }

    fn load_best_effort(&mut self, policy: SpecLoadPolicy) -> EngineResult<SpecLoadState> {
        let mut degraded_notes = Vec::new();
        let mut load_errors = Vec::new();
        let mut has_authored_spec = false;
        let mut spec_loaded = false;
        let mut spec_reloaded = false;

        let config = match self
            .live
            .refresh_spec(&self.config.repo_root, &self.ael_dir)
        {
            Ok(reloaded) => {
                has_authored_spec = true;
                spec_loaded = true;
                spec_reloaded = reloaded;
                self.live
                    .workspace_config()
                    .expect("workspace config populated")
                    .clone()
            }
            Err(err) if err.code() == crate::error::ErrorCode::MissingSpec => match policy {
                SpecLoadPolicy::FailOnSpecError {
                    use_manifest_when_empty: false,
                } => self
                    .live
                    .workspace_config()
                    .cloned()
                    .unwrap_or_else(|| ael_langs::builtins().default_config()),
                SpecLoadPolicy::FailOnSpecError {
                    use_manifest_when_empty: true,
                }
                | SpecLoadPolicy::BestEffortWithManifest => manifest_index_config(&self.ael_dir)?,
                SpecLoadPolicy::GracefulDegrade => {
                    let ws = if self.ael_dir.join("kcl.mod").is_file() {
                        crate::features::manifest_settings(&self.ael_dir).unwrap_or_else(|e| {
                            degraded_notes
                                .push(format!("head manifest settings unreadable: {e:#}"));
                            Workspace::default()
                        })
                    } else {
                        Workspace::default()
                    };
                    head_index_config_or_fallback(&ws, false, &mut degraded_notes)
                }
            },
            Err(err) => match policy {
                SpecLoadPolicy::FailOnSpecError { .. } => return Err(err),
                SpecLoadPolicy::BestEffortWithManifest => manifest_index_config(&self.ael_dir)?,
                SpecLoadPolicy::GracefulDegrade => {
                    has_authored_spec = self.ael_dir.is_dir()
                        && ael_kcl::has_authored_files(&self.ael_dir).unwrap_or(false);
                    let message = format!("{err:#}");
                    degraded_notes.push(format!("head workspace load failed: {message}"));
                    load_errors.push(message);
                    head_index_config_or_fallback(
                        &Workspace::default(),
                        has_authored_spec,
                        &mut degraded_notes,
                    )
                }
            },
        };

        let source_reloaded = match self.live.refresh_index(&self.config.repo_root, &config) {
            Ok(reloaded) => reloaded,
            Err(err) if policy == SpecLoadPolicy::GracefulDegrade => {
                let message = format!("{err:#}");
                degraded_notes.push(format!("head worktree index failed: {message}"));
                load_errors.push(message);
                self.live.refresh_index(
                    &self.config.repo_root,
                    &ael_langs::builtins().default_config(),
                )?
            }
            Err(err) => return Err(err),
        };

        Ok(SpecLoadState {
            has_authored_spec,
            spec_loaded,
            spec_reloaded,
            source_reloaded,
            config,
            degraded_notes,
            load_errors,
        })
    }

    /// Construct a new lazily-loaded [`Engine`] for `config`.
    ///
    /// # Errors
    /// Returns an error if `config.repo_root` cannot be canonicalized.
    pub fn new(config: EngineConfig) -> EngineResult<Self> {
        Self::new_with_live(config, LiveCache::default())
    }

    /// Construct a new lazily-loaded [`Engine`] sharing live workspace, symbol index, ownership,
    /// and lowering caches across sibling sessions for the same repository.
    ///
    /// # Errors
    /// Returns an error if `config.repo_root` cannot be canonicalized.
    pub fn with_shared_cache(
        config: EngineConfig,
        shared: SharedEngineCache,
    ) -> EngineResult<Self> {
        Self::new_with_live(config, LiveCache::with_shared(shared))
    }

    fn new_with_live(mut config: EngineConfig, live: LiveCache) -> EngineResult<Self> {
        let raw_root = config.repo_root.clone();
        config.repo_root =
            config
                .repo_root
                .canonicalize()
                .map_err(|source| EngineError::InvalidRepoRoot {
                    path: raw_root,
                    source,
                })?;
        let ael_dir = config.repo_root.join(".ael");
        let git_cache = GitRevCache::new(live.lowerings.clone());
        Ok(Self {
            config,
            ael_dir,
            live,
            git_cache,
            git_behavior: None,
            check_baselines: VecDeque::new(),
        })
    }

    /// Number of source lowerings performed across live and historical snapshots.
    pub fn lowering_count(&self) -> usize {
        self.live.lowerings.lowering_count()
    }

    /// Return the engine's configuration.
    #[must_use]
    pub const fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// Return the canonicalized repository root directory.
    #[must_use]
    pub fn repo_root(&self) -> &Path {
        &self.config.repo_root
    }

    /// Return the currently cached [`Workspace`], if loaded.
    #[must_use]
    pub fn cached_workspace(&self) -> Option<&Workspace> {
        self.live.workspace()
    }

    /// Return the currently cached [`SymbolIndex`], if loaded.
    #[must_use]
    pub fn cached_index(&self) -> Option<&SymbolIndex> {
        self.live.index()
    }

    /// Return the number of cached Git revision snapshots (workspaces + symbol indices).
    #[must_use]
    pub fn cached_git_entries(&self) -> usize {
        self.git_cache.entry_count()
    }

    /// Incrementally refresh only the stale live cache layers:
    /// - `.ael/` changes recompile the KCL [`Workspace`] and invalidate the source index
    ///   only when the effective indexing configuration changes.
    /// - Source file changes update [`SymbolIndex`] without recompiling KCL.
    ///
    /// # Errors
    /// Returns an error if compilation, input discovery or source reads fail.
    pub fn refresh_if_stale(&mut self) -> EngineResult<RefreshStatus> {
        let state = self.load_best_effort(SpecLoadPolicy::FailOnSpecError {
            use_manifest_when_empty: false,
        })?;
        Ok(RefreshStatus {
            spec_reloaded: state.spec_reloaded,
            source_reloaded: state.source_reloaded,
        })
    }

    /// Run full workspace verification, code drift checks, active change/waiver evaluation,
    /// and read-only `.ael/` enforcement against the base.
    ///
    /// `.ael/` is read-only when the base contains `.ael/`, unless [`CheckOptions::allow_spec_edit`] accepts
    /// the change. With no explicit base, a repository without commits (or a directory outside
    /// Git) has no base, so the read-only and base comparisons are skipped.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing (outside read-only `.ael/` error reporting), an
    /// explicit base cannot be resolved, Git verification fails, or KCL compilation fails without
    /// a read-only `.ael/` violation.
    pub fn check(&mut self, opts: &CheckOptions) -> EngineResult<CheckReport> {
        let git = GitRepo::new(&self.config.repo_root);
        let explicit_base = opts.base.clone().or_else(|| self.config.base.clone());
        let base = explicit_base.clone().unwrap_or_else(GitRev::head);

        // Resolve the base to an immutable OID once so read-only enforcement, drift checks, and
        // baseline evaluation inspect the same commit. Only an implicit `HEAD` may be absent.
        let pinned_base =
            if explicit_base.is_some() || git.has_drift_head().map_err(revision_lookup_error)? {
                let oid = git.resolve_rev(&base).map_err(revision_lookup_error)?;
                Some(GitRev::from_resolved_oid(oid))
            } else {
                None
            };
        self.run_check(opts, &base, pinned_base.as_ref())
    }

    fn run_check(
        &mut self,
        opts: &CheckOptions,
        base: &GitRev,
        pinned_base: Option<&GitRev>,
    ) -> EngineResult<CheckReport> {
        let (prv_diags, sources) = self.check_preflight(opts, base, pinned_base)?;
        let meta =
            match self
                .live
                .ensure_check_loaded(&self.config.repo_root, &self.ael_dir, sources)
            {
                Ok(meta) => meta,
                Err(err) => {
                    if prv_diags.is_empty() {
                        return Err(err);
                    }
                    let mut report = readonly_blocked_report(opts.strict, &prv_diags);
                    if opts.review {
                        report.review = Some(crate::review::readonly_check_review());
                    }
                    return Ok(report);
                }
            };
        let cache_key = if prv_diags.is_empty() && !meta.has_active_changes {
            pins_digest(&self.config.repo_root).map(|pins_digest| CheckCacheKey {
                spec_fingerprint: meta.spec_fingerprint,
                index_generation: meta.index_generation,
                pins_digest,
                base_oid: pinned_base.map(|oid| oid.as_str().to_owned()),
                base_display: base.as_str().to_owned(),
                strict: opts.strict,
                allow_spec_edit: opts.allow_spec_edit,
                incremental: opts.incremental,
                review: opts.review,
            })
        } else {
            None
        };
        if let Some(key) = &cache_key
            && let Some(report) = self.live.cached_check(key)
        {
            return Ok(report);
        }
        let CheckInputs {
            snapshot,
            workspace,
            index,
            config,
            ownership,
            clean_sources,
        } = self.live.check_inputs();
        let bound = BoundWorkspace::for_check(
            &self.config.repo_root,
            &workspace.graph,
            index,
            ownership,
            snapshot,
        )
        .with_path_ignore(&config.exclude);
        let pins = SpecDir::new(&self.config.repo_root).read_pins();
        let (mut report, changed_files) = Self::evaluate_check_bound(
            &self.config.repo_root,
            &mut self.git_cache,
            CheckEvalContext {
                opts,
                base,
                pinned_base,
                baseline_change_bases: None,
                prv_diags,
                pins,
                clean_sources: Some(clean_sources),
            },
            workspace,
            config,
            &bound,
        )?;
        if opts.incremental {
            let baseline = Self::check_baseline(
                &self.config.repo_root,
                &mut self.git_cache,
                &mut self.check_baselines,
                opts,
                pinned_base,
                &report,
            )?;
            report.retain_new_diagnostics(&baseline);
        }
        if opts.review {
            let review = if report.is_readonly_spec_violation() {
                crate::review::readonly_check_review()
            } else {
                crate::review::build_check_review(
                    &report,
                    &self.config.repo_root,
                    pinned_base,
                    Some(&bound),
                    changed_files,
                )
            };
            report.review = Some(review);
        }
        if let Some(key) = cache_key {
            self.live.store_check(key, report.clone());
        }
        Ok(report)
    }

    fn check_preflight(
        &mut self,
        opts: &CheckOptions,
        base: &GitRev,
        pinned_base: Option<&GitRev>,
    ) -> EngineResult<(Vec<Diagnostic>, Option<anyhow::Result<SourceInputs>>)> {
        let git = GitRepo::new(&self.config.repo_root);
        // `--allow-spec-edit` accepts a `.ael/` change against the base and nothing else.
        match pinned_base.filter(|_| !opts.allow_spec_edit) {
            Some(pinned) => {
                let verify = || {
                    git.check_readonly_spec_at(pinned, base)
                        .map_err(EngineError::Git)
                };
                if self.live.index().is_some_and(SymbolIndex::has_source) {
                    // Both operations only read the worktree. Apply the source snapshot after
                    // frozen-spec verification and compilation decide its scope.
                    std::thread::scope(|scope| {
                        let read = scope.spawn(|| self.live.read_source_inputs(git.root()));
                        Ok::<_, EngineError>((
                            verify()?,
                            Some(read.join().expect("reading worktree sources")),
                        ))
                    })
                } else {
                    Ok((verify()?, None))
                }
            }
            None => Ok((Vec::new(), None)),
        }
    }

    /// Diagnostics the pinned base has, evaluated in-memory via `GitRevCache` and cached per base.
    fn check_baseline(
        repo_root: &Path,
        git_cache: &mut GitRevCache,
        check_baselines: &mut VecDeque<CheckBaseline>,
        opts: &CheckOptions,
        pinned: Option<&GitRev>,
        report: &CheckReport,
    ) -> EngineResult<Vec<AgentDiagnostic>> {
        let Some(pinned) = pinned else {
            return Ok(Vec::new());
        };
        if report.diagnostics().is_empty() {
            return Ok(Vec::new());
        }

        let key = CheckBaselineKey {
            base: pinned.clone(),
            strict: opts.strict,
            allow_spec_edit: opts.allow_spec_edit,
        };
        if let Some(cached) = check_baselines.iter().find(|cached| cached.key == key)
            && cached.is_current(repo_root)
        {
            return Ok(cached.diagnostics.clone());
        }

        let mut change_bases = BTreeMap::new();
        let diagnostics = Self::evaluate_revision_baseline(
            repo_root,
            git_cache,
            opts,
            pinned,
            &mut change_bases,
        )?;

        check_baselines.retain(|cached| cached.key != key);
        if check_baselines.len() == MAX_CHECK_BASELINES {
            check_baselines.pop_back();
        }
        check_baselines.push_front(CheckBaseline {
            key,
            change_bases,
            diagnostics: diagnostics.clone(),
        });
        Ok(diagnostics)
    }

    fn evaluate_revision_baseline(
        repo_root: &Path,
        git_cache: &mut GitRevCache,
        opts: &CheckOptions,
        pinned: &GitRev,
        change_bases: &mut ChangeBaseResolutions,
    ) -> EngineResult<Vec<AgentDiagnostic>> {
        let git = GitRepo::new(repo_root);
        let repo = git.open_repo().map_err(EngineError::Git)?;
        let root_tree = resolve_commit_tree(&repo, pinned.as_str()).map_err(EngineError::Git)?;
        let Some(ael_tree) = git
            .ael_tree_in(&repo, &root_tree)
            .map_err(EngineError::Git)?
        else {
            return Ok(Vec::new());
        };
        if !GitRepo::ael_tree_has_authored_spec(&ael_tree).map_err(EngineError::Git)? {
            return Ok(Vec::new());
        }

        git_cache
            .ensure_workspace(repo_root, pinned.as_str())
            .map_err(|err| {
                if err.downcast_ref::<ael_kcl::KclError>().is_some() {
                    EngineError::Compile(err)
                } else {
                    EngineError::Git(err)
                }
            })?;
        let ws = git_cache
            .workspace(pinned.as_str())
            .expect("baseline workspace loaded")
            .clone();
        let config = build_head_index_config(&ws)?;
        git_cache
            .ensure_index(repo_root, pinned.as_str(), &config)
            .map_err(EngineError::Git)?;
        let index = git_cache
            .index_arc(pinned.as_str(), &config)
            .expect("baseline index loaded");
        let repo_files = git_cache
            .repo_files(pinned.as_str(), &config)
            .expect("baseline repo files loaded")
            .clone();
        let snapshot = git
            .revision_check_snapshot(&repo, &root_tree, repo_files, &ws.graph, &index)
            .map_err(EngineError::Git)?;
        let pins = GitRepo::read_check_pins_in_tree(&ael_tree);
        let bound = BoundWorkspace::for_revision_check(&ws.graph, &index, snapshot);

        let (base_report, _) = Self::evaluate_check_bound(
            repo_root,
            git_cache,
            CheckEvalContext {
                opts,
                base: pinned,
                pinned_base: Some(pinned),
                baseline_change_bases: Some(change_bases),
                prv_diags: Vec::new(),
                pins,
                clean_sources: None,
            },
            &ws,
            &config,
            &bound,
        )?;
        Ok(base_report.into_diagnostics())
    }

    fn evaluate_check_bound(
        repo_root: &Path,
        git_cache: &mut GitRevCache,
        ctx: CheckEvalContext<'_>,
        ws: &Workspace,
        config: &IndexConfig,
        bound: &BoundWorkspace<'_>,
    ) -> EngineResult<(CheckReport, Option<Vec<String>>)> {
        let CheckEvalContext {
            opts,
            base,
            pinned_base,
            mut baseline_change_bases,
            prv_diags,
            pins,
            clean_sources,
        } = ctx;
        let git = GitRepo::new(repo_root);
        let coverage = bound.coverage();
        let (resolved_verifiers, total_verifiers) = bound.verifier_counts();

        let mut diags = ws.graph.diagnostics.clone();
        let mut root_warnings = Vec::new();

        let mut change_report = change::evaluate_changes_with_base_loader(ws, &mut diags, |rev| {
            let workspace = if let Some(change_bases) = baseline_change_bases.as_deref_mut()
                && let Some(pinned) = pinned_base
                && gix::ObjectId::from_hex(rev.as_str().as_bytes()).is_err()
            {
                let res =
                    change_bases.entry(rev.clone()).or_insert_with(
                        || match resolve_rev_at_baseline(&git, pinned.as_str(), rev) {
                            Ok(oid) => BaseResolution::Resolved(oid),
                            Err(err) => BaseResolution::Failed(format!("{err:#}")),
                        },
                    );
                match res {
                    BaseResolution::Resolved(oid) => {
                        git_cache
                            .ensure_workspace(repo_root, oid)
                            .map_err(|err| format!("{err:#}"))?;
                        Ok(git_cache.workspace(oid).expect("workspace just populated"))
                    }
                    BaseResolution::Failed(err) => Err(err.clone()),
                }
            } else {
                git_cache
                    .get_or_load_workspace(repo_root, rev)
                    .map_err(|err| format!("{err:#}"))
            };
            workspace.and_then(|rev_ws| {
                if let Some(summary) = rev_ws.compile_error_summary() {
                    Err(format!("`.ael/` compile error(s):\n{summary}"))
                } else {
                    Ok(rev_ws.graph.clone())
                }
            })
        });

        let mut phases = CheckPhases {
            spec_compile: PhaseState::Ran,
            static_graph: PhaseState::Ran,
            code_boundaries: PhaseState::Blocked,
            drift_and_pins: PhaseState::Blocked,
        };
        let mut forbidden_imports = None;
        let mut changed_files = None;
        if !diags.iter().any(|d| d.severity == Severity::Error) {
            let cached_base = if baseline_change_bases.is_some() {
                Some(bound.index())
            } else if let Some(pinned) = pinned_base {
                git_cache
                    .ensure_index(repo_root, pinned.as_str(), config)
                    .map_err(EngineError::Git)?;
                git_cache.index(pinned.as_str(), config)
            } else {
                None
            };
            let base = DriftBase {
                rev: pinned_base.unwrap_or(base),
                display_rev: base,
                cached_index: cached_base,
            };
            let code_outcome = bound.verify_code_detailed(
                &base,
                &config.exclude,
                pins,
                resolved_verifiers == total_verifiers,
                clean_sources,
            );
            changed_files = code_outcome.changed_files;
            let mut code_diags = code_outcome.diagnostics;
            let assets_checked = bound.check_unowned_tracked_assets(
                &config.track_assets,
                &config.exclude,
                &mut code_diags,
            )?;
            phases.code_boundaries = if code_outcome.source_checked || assets_checked {
                PhaseState::Ran
            } else {
                PhaseState::Inapplicable
            };
            phases.drift_and_pins = PhaseState::Ran;
            root_warnings.extend(code_outcome.source_root_warnings);
            code_diags.extend(bound.index_issue_diagnostics());
            let code_waivers = ws.apply_waivers(&mut code_diags);
            change_report.waived.extend(code_waivers.waived);
            // A waiver is truly unused only if it matched neither static nor code diagnostics.
            change_report
                .unused_waivers
                .retain(|u| code_waivers.unused_waivers.contains(u));

            code_outcome.groups.dedup(&mut code_diags);
            code_outcome
                .forbidden_imports
                .dedup(bound.graph(), &mut code_diags);
            forbidden_imports = Some(code_outcome.forbidden_imports);

            diags.extend(code_diags);
        } else {
            // Do not flag waivers as unused when code verification was skipped due to earlier errors.
            change_report.unused_waivers.clear();
        }

        diags.extend(prv_diags);
        let violating_files = forbidden_imports
            .as_ref()
            .map(|imports| imports.files())
            .unwrap_or_default();
        let mut precedent_cache = PrecedentCache::default();
        let mut agent_diags: Vec<AgentDiagnostic> = diags
            .iter()
            .map(|raw| {
                let boundary = forbidden_imports
                    .as_ref()
                    .and_then(|imports| imports.boundary(raw));
                let decisions = if raw.rule == Rule::ArchForbiddenDep {
                    boundary
                        .map(|boundary| boundary.governing_decisions(bound.graph()))
                        .unwrap_or_default()
                } else {
                    raw.entity
                        .as_ref()
                        .map(|entity| {
                            if matches!(
                                raw.rule,
                                Rule::PinNeedsUpdate | Rule::DriftSignatureChanged
                            ) {
                                bound.anchor_governing_decisions(entity)
                            } else {
                                bound.scoped_governing_decisions(entity)
                            }
                        })
                        .unwrap_or_default()
                };
                let mut agent = raw.enrich(decisions);
                if boundary.is_some()
                    && let Some(precedent) = bound.forbidden_dep_precedent_excluding(
                        raw,
                        &violating_files,
                        &mut precedent_cache,
                    )
                {
                    agent.fix_in_code.push('\n');
                    agent.fix_in_code.push_str(&precedent);
                }
                agent
            })
            .collect();
        agent_diags.extend(root_warnings.into_iter().map(|diagnostic| AgentDiagnostic {
            diagnostic,
            governing_decisions: Vec::new(),
            fix_in_code: "Check the directories and search order in `.ael/kcl.mod` against the project's import paths.".into(),
            escalate_hint: "Ask the owner to review any change that redirects an existing import.".into(),
            doc: "ael doc kcl.mod".into(),
        }));
        let coverage_label = bound.coverage_label();

        Ok((
            CheckReport {
                strict: opts.strict,
                outcome: CheckOutcome::Evaluated(Box::new(EvaluatedCheck {
                    phases,
                    incremental_base: opts.incremental.then(|| {
                        pinned_base
                            .map_or_else(|| "none".to_owned(), |oid| format!("{base} ({oid})"))
                    }),
                    entities: ws.graph.entities.len(),
                    active_changes: ws.active_changes.clone(),
                    change_report,
                    diagnostics: agent_diags,
                    coverage,
                    coverage_label,
                    resolved_verifiers,
                    total_verifiers,
                })),
                known: None,
                review: None,
            },
            changed_files,
        ))
    }

    /// List every entity, or the entities of one kind.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile.
    pub fn show(&mut self, query: &ShowQuery) -> EngineResult<ShowReport> {
        match query {
            ShowQuery::ByKind(kind) => {
                let ws = self
                    .live
                    .ensure_workspace(&self.config.repo_root, &self.ael_dir)?;
                let entities = ws
                    .graph
                    .entities
                    .values()
                    .filter(|e| e.key.kind == *kind)
                    .cloned()
                    .collect();
                Ok(ShowReport::ByKind {
                    kind: *kind,
                    entities,
                    compile_errors: ws.compile_error_messages(),
                })
            }
            ShowQuery::All => {
                let ws = self
                    .live
                    .ensure_workspace(&self.config.repo_root, &self.ael_dir)?;
                let matches = ws
                    .graph
                    .entities
                    .values()
                    .map(|entity| ShowEntityDetail::from_graph(&ws.graph, entity))
                    .collect();
                Ok(ShowReport::Query {
                    query: String::new(),
                    matches,
                    compile_errors: ws.compile_error_messages(),
                })
            }
        }
    }

    /// Build the [`crate::map::MapReport`] from the compiled spec without scanning source files.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile.
    pub fn map(&mut self) -> EngineResult<crate::map::MapReport> {
        self.map_filtered(None)
    }

    /// Build a [`crate::map::MapReport`] optionally filtered by a case-insensitive keyword query,
    /// from the compiled spec without scanning source files.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile.
    pub fn map_filtered(&mut self, query: Option<&str>) -> EngineResult<crate::map::MapReport> {
        let ws = self
            .live
            .ensure_workspace(&self.config.repo_root, &self.ael_dir)?;
        let pin_status = match SpecDir::new(&self.config.repo_root).read_pins() {
            Ok(Some(_)) => crate::map::MapPinStatus::Present,
            Ok(None) => crate::map::MapPinStatus::Missing,
            Err(_) => crate::map::MapPinStatus::Unreadable,
        };
        Ok(crate::map::MapReport::from_workspace_filtered(
            ws, pin_status, query,
        ))
    }

    /// Build [`crate::contract::EditContractBatch`] edit contracts for one or more paths in a
    /// single workspace bind (works for existing, prospective, and test files).
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile.
    pub fn edit_contracts(
        &mut self,
        paths: &[String],
    ) -> EngineResult<crate::contract::EditContractBatch> {
        self.contract_batch(|bound, pin, corpus_status| {
            crate::contract::EditContractBatch::for_paths(bound, pin, paths, corpus_status)
        })
    }

    /// Build edit contracts for positional file / `FILE#SYMBOL` targets and repeatable
    /// `--symbol NAME` queries in first-seen order, preserving `(path, symbol)` identity.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile.
    pub fn edit_contracts_with_symbols(
        &mut self,
        targets: &[String],
        symbols: &[String],
    ) -> EngineResult<crate::contract::EditContractBatch> {
        self.contract_batch(|bound, pin, corpus_status| {
            crate::contract::EditContractBatch::for_targets(
                bound,
                pin,
                targets,
                symbols,
                corpus_status,
            )
        })
    }

    fn contract_batch(
        &mut self,
        build: impl FnOnce(
            &BoundWorkspace<'_>,
            Option<&Pinfile>,
            crate::map::CorpusStatus,
        ) -> crate::contract::EditContractBatch,
    ) -> EngineResult<crate::contract::EditContractBatch> {
        self.load_strict()?;
        let ws = self.live.workspace().unwrap();
        let bound = self.bound_live();
        let pin = SpecDir::new(&self.config.repo_root)
            .read_pins()
            .map_err(|e| EngineError::InvalidInput(format!("{e:#}")))?;
        let corpus_status = if ws.compile_error_messages().is_empty() {
            crate::map::CorpusStatus::Complete
        } else {
            crate::map::CorpusStatus::Partial
        };
        Ok(build(&bound, pin.as_ref(), corpus_status))
    }

    /// Build a batched [`crate::history::HistoryBatch`] for one or more entity targets.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile.
    pub fn history_batch(
        &mut self,
        targets: &[String],
        commit_limit: usize,
    ) -> EngineResult<crate::history::HistoryBatch> {
        let mut seen = std::collections::BTreeSet::new();
        let mut items = Vec::with_capacity(targets.len());
        for raw in targets {
            let trimmed = raw.trim();
            if trimmed.is_empty() || !seen.insert(trimmed.to_owned()) {
                continue;
            }
            match self.history(trimmed, commit_limit) {
                Ok(report) => items.push(crate::history::HistoryBatchItem::Ok {
                    target: trimmed.to_owned(),
                    history: Box::new(report),
                }),
                Err(err @ (EngineError::EntityResolution(_) | EngineError::InvalidInput(_))) => {
                    items.push(crate::history::HistoryBatchItem::Error {
                        target: trimmed.to_owned(),
                        error: crate::contract::ItemError {
                            code: crate::contract::ItemErrorCode::UnknownTarget,
                            message: err.to_string(),
                        },
                    });
                }
                Err(err) => return Err(err),
            }
        }
        Ok(crate::history::HistoryBatch { items })
    }

    /// Build a deterministic [`ContextEnvelope`] for `queries`.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile.
    pub fn context(
        &mut self,
        queries: &[String],
        opts: &ContextOptions,
    ) -> EngineResult<ContextEnvelope> {
        self.context_for_display(queries, opts.snippets, Some(opts.scope))
    }

    /// Compact displays (no explicit scope) need the full neighborhood for shared claims.
    ///
    /// # Errors
    /// Returns an error if the workspace or its pins cannot be loaded.
    pub fn context_for_display(
        &mut self,
        queries: &[String],
        snippets: Option<SnippetOptions>,
        scope: Option<ContextScope>,
    ) -> EngineResult<ContextEnvelope> {
        self.load_strict()?;
        let ws = self.live.workspace().unwrap();
        let bound = self.bound_live();
        let pin = SpecDir::new(&self.config.repo_root)
            .read_pins()
            .map_err(|e| EngineError::InvalidInput(format!("{e:#}")))?;
        Ok(ContextBuilder::new(
            &bound,
            ContextOptions {
                snippets,
                scope: scope.unwrap_or_default(),
            },
        )
        .with_pinfile(pin.as_ref())
        .with_compile_errors(ws.compile_error_messages())
        .build_with_scope(queries, scope))
    }

    /// Compute a rename-aware semantic diff and code-drift report between `base` and `head`.
    ///
    /// # Errors
    /// Returns an error if Git export, KCL compilation, or drift analysis fails.
    pub fn diff(&mut self, base: &GitRev, head: &DiffTarget) -> EngineResult<DiffReport> {
        let git = GitRepo::new(&self.config.repo_root);
        let mut missing = None;
        if matches!(head, DiffTarget::Worktree) {
            match self
                .live
                .refresh_spec(&self.config.repo_root, &self.ael_dir)
            {
                Ok(_) => {}
                Err(err) if err.code() == crate::error::ErrorCode::MissingSpec => {
                    if base.as_str() == "HEAD"
                        && !git.has_drift_head().map_err(revision_lookup_error)?
                    {
                        return Err(err);
                    }
                    missing = Some(err);
                }
                Err(err) => return Err(err),
            }
        }
        let base_oid = git.resolve_rev(base).map_err(revision_lookup_error)?;
        let head_oid = match head {
            DiffTarget::Revision(rev) => Some(git.resolve_rev(rev).map_err(revision_lookup_error)?),
            DiffTarget::Worktree => None,
        };

        self.git_cache
            .ensure_workspace(&self.config.repo_root, &base_oid)
            .map_err(EngineError::Git)?;
        let base_workspace = self
            .git_cache
            .workspace(&base_oid)
            .expect("base workspace loaded");
        if let Some(msg) = base_workspace.compile_error_summary() {
            return Err(EngineError::Compile(anyhow!(
                "refusing to diff: base revision `{base}` has `.ael/` compile error(s):\n{msg}"
            )));
        }
        if let Some(err) = missing
            && !base_workspace.has_declarations()
        {
            return Err(err);
        }
        // A deleted spec is an empty diff target only. Never cache it as a loaded workspace.
        let empty = Workspace::default();
        let target = match head_oid.as_deref() {
            Some(oid) => {
                self.git_cache
                    .ensure_workspace(&self.config.repo_root, oid)
                    .map_err(EngineError::Git)?;
                self.git_cache
                    .workspace(oid)
                    .expect("head workspace loaded")
            }
            None => self.live.workspace().unwrap_or(&empty),
        };
        if let Some(msg) = target.compile_error_summary() {
            return Err(EngineError::Compile(anyhow!(
                "refusing to diff: head target `{head}` has `.ael/` compile error(s):\n{msg}"
            )));
        }
        let head_config = build_head_index_config(target)?;
        // Compare both trees in the target's production and verification tiers. Language
        // coverage and resolver inputs still come from each tree's own manifest.
        let base_workspace = self
            .git_cache
            .workspace(&base_oid)
            .expect("base workspace loaded");
        let pinned_base = GitRev::from_resolved_oid(base_oid.clone());
        let pinned_head = head_oid.clone().map_or(DiffTarget::Worktree, |oid| {
            DiffTarget::Revision(GitRev::from_resolved_oid(oid))
        });
        let pins = git
            .read_diff_pins(&pinned_base, &pinned_head)
            .map_err(|err| pin_input_error(err, EngineError::Git))?;
        let (base_config, base_config_diags) =
            build_base_index_config(base_workspace, head_config.exclude.clone());
        // Migration proof must reconstruct the original production role, including
        // declarations the head intentionally moved out of scope.
        let trusted_config = (pins.migration().is_some()
            && (base_workspace.settings.ignore != target.settings.ignore
                || base_config.languages() != head_config.languages()))
        .then(|| {
            base_config.with_exclude(IgnoreFilter::new(base_workspace.settings.ignore.clone()))
        });
        if let Some(config) = &trusted_config {
            self.git_cache
                .ensure_index(&self.config.repo_root, &base_oid, config)
                .map_err(EngineError::Git)?;
        }
        if let Some(oid) = head_oid.as_deref() {
            self.git_cache
                .ensure_index(&self.config.repo_root, oid, &head_config)
                .map_err(EngineError::Git)?;
        } else {
            self.live
                .ensure_index(&self.config.repo_root, &head_config)?;
        }

        self.git_cache
            .ensure_index(&self.config.repo_root, &base_oid, &base_config)
            .map_err(EngineError::Git)?;

        let ws_a = self
            .git_cache
            .workspace(&base_oid)
            .expect("base workspace loaded");
        let ws_b = match head_oid.as_deref() {
            Some(oid) => self
                .git_cache
                .workspace(oid)
                .expect("head workspace loaded"),
            None => self.live.workspace().unwrap_or(&empty),
        };
        let before_index = self
            .git_cache
            .index(&base_oid, &base_config)
            .expect("base index loaded");
        let after_index = match head_oid.as_deref() {
            Some(oid) => self
                .git_cache
                .index(oid, &head_config)
                .expect("head index loaded"),
            None => self.live.index().expect("live index loaded"),
        };

        let before_files = self
            .git_cache
            .repo_files(&base_oid, &base_config)
            .expect("base repo files loaded")
            .clone();
        let before_bound =
            BoundWorkspace::for_revision_snapshot(&ws_a.graph, before_index, before_files);
        let after_bound = match &pinned_head {
            DiffTarget::Revision(rev) => {
                let after_files = self
                    .git_cache
                    .repo_files(rev.as_str(), &head_config)
                    .expect("head repo files loaded")
                    .clone();
                BoundWorkspace::for_revision_snapshot(&ws_b.graph, after_index, after_files)
            }
            DiffTarget::Worktree => BoundWorkspace::for_worktree(
                &self.config.repo_root,
                &ws_b.graph,
                after_index,
                self.live.snapshot(),
            ),
        };
        let trusted_index = trusted_config.as_ref().map_or(before_index, |config| {
            self.git_cache
                .index(&base_oid, config)
                .expect("trusted index loaded")
        });
        let mut drift_res = CodeDriftComparer::for_revisions(
            &self.config.repo_root,
            &pinned_base,
            &before_bound,
            &after_bound,
            pins,
            trusted_index,
        )
        .diff_revisions_detailed(&ws_a.graph, &head_config.exclude, &pinned_head)
        .map_err(EngineError::Git)?
        .finish(&before_bound, &after_bound, &head_config)?;
        drift_res.findings.extend(base_config_diags);
        drift_res
            .findings
            .extend(after_bound.index_issue_diagnostics());

        Ok(DiffReport::from_workspaces(
            base.clone(),
            head.clone(),
            ws_a,
            ws_b,
            drift_res.findings,
            drift_res.pinned_changes,
            |findings| drift_res.groups.dedup(&ws_b.graph, findings),
        ))
    }

    /// Compute source/import/test impact for `base..head` with graceful handling of all spec
    /// states (no `.ael/`, added, removed, partial compile). Never depends on the production-only
    /// drift pipeline, so deleted declarations and verifier-only test edits remain visible.
    ///
    /// # Errors
    /// Returns an error if Git revisions cannot be resolved or a snapshot cannot be read.
    pub fn diff_impact(
        &mut self,
        base: &GitRev,
        head: &DiffTarget,
        paths: &[String],
    ) -> EngineResult<crate::impact::DiffImpactReport> {
        let repo_root = self.config.repo_root.clone();
        let git = GitRepo::new(&repo_root);
        let repo = git.open_repo().map_err(EngineError::Git)?;
        let repo_prefix = git.repo_prefix(&repo);
        let base_oid = GitRepo::resolve_rev_in(&repo, base).map_err(revision_lookup_error)?;
        let head_oid = match head {
            DiffTarget::Revision(rev) => {
                Some(GitRepo::resolve_rev_in(&repo, rev).map_err(revision_lookup_error)?)
            }
            DiffTarget::Worktree => None,
        };
        let pinned_base = GitRev::from_resolved_oid(base_oid.clone());
        let base_root_tree = resolve_commit_tree(&repo, &base_oid).map_err(EngineError::Git)?;
        let head_root_tree = head_oid
            .as_deref()
            .map(|oid| resolve_commit_tree(&repo, oid).map_err(EngineError::Git))
            .transpose()?;
        let mut degraded_notes = Vec::new();

        let before = self.load_impact_side(
            &repo,
            &git,
            ImpactSideTarget::Base {
                oid: &base_oid,
                tree: &base_root_tree,
            },
            &mut degraded_notes,
        )?;
        let after = self.load_impact_side(
            &repo,
            &git,
            match (head_oid.as_deref(), head_root_tree.as_ref()) {
                (Some(oid), Some(tree)) => ImpactSideTarget::HeadRevision { oid, tree },
                _ => ImpactSideTarget::HeadWorktree,
            },
            &mut degraded_notes,
        )?;

        let before_bound = before.bind(&repo_root);
        let after_bound = after.bind(&repo_root);
        let raw_target = match head_root_tree.as_ref() {
            Some(tree) => crate::impact::RawChangeTarget::Revision(tree),
            None => crate::impact::RawChangeTarget::Worktree {
                base: &pinned_base,
                before_index: Some(&before.index),
                after_bound: &after_bound,
            },
        };
        let raw_changes =
            crate::impact::raw_file_changes(&git, &repo, &base_root_tree, raw_target)?;
        let fidelity = Some(crate::fidelity::IndexFidelity::compute(
            &after.index,
            Some(after_bound.repo_files()),
            &after.config.exclude,
        ));
        let before_side =
            before.as_impact_side(&before_bound, Some(&base_root_tree), repo_prefix.as_deref());
        let after_side = after.as_impact_side(
            &after_bound,
            head_root_tree.as_ref(),
            repo_prefix.as_deref(),
        );
        Ok(crate::impact::build_diff_impact_report(
            crate::impact::DiffImpactInputs {
                base,
                head,
                paths,
                raw_changes,
                before: &before_side,
                after: &after_side,
                fidelity,
                degraded_notes,
            },
        ))
    }

    fn load_impact_side(
        &mut self,
        repo: &gix::Repository,
        git: &GitRepo<'_>,
        target: ImpactSideTarget<'_>,
        degraded_notes: &mut Vec<String>,
    ) -> EngineResult<LoadedImpactSide> {
        let repo_root = self.config.repo_root.clone();
        match target {
            ImpactSideTarget::Base { oid, tree } | ImpactSideTarget::HeadRevision { oid, tree } => {
                let use_head_config = matches!(target, ImpactSideTarget::HeadRevision { .. });
                let label = if use_head_config { "head" } else { "base" };
                let ael_tree = git.ael_tree_in(repo, tree).map_err(EngineError::Git)?;
                let has_spec = match ael_tree.as_ref() {
                    Some(tree) => {
                        GitRepo::ael_tree_has_authored_spec(tree).map_err(EngineError::Git)?
                    }
                    None => false,
                };
                let mut load_errors = Vec::new();
                let workspace = match self.git_cache.ensure_workspace(&repo_root, oid) {
                    Ok(()) => self.git_cache.workspace(oid).cloned().unwrap_or_default(),
                    Err(err) => {
                        let message = format!("{err:#}");
                        degraded_notes.push(format!("{label} workspace load failed: {message}"));
                        load_errors.push(message);
                        Workspace::default()
                    }
                };
                let workspace = if !has_spec
                    && let Some(manifest_ws) = ael_tree
                        .as_ref()
                        .and_then(GitRepo::ael_tree_manifest_workspace)
                {
                    manifest_ws
                } else {
                    workspace
                };
                let config = if use_head_config {
                    head_index_config_or_fallback(&workspace, has_spec, degraded_notes)
                } else {
                    build_base_index_config(
                        &workspace,
                        IgnoreFilter::new(workspace.settings.ignore.clone()),
                    )
                    .0
                };
                let (index, repo_files) =
                    match self.git_cache.ensure_index(&repo_root, oid, &config) {
                        Ok(()) => (
                            self.git_cache
                                .index_arc(oid, &config)
                                .expect("revision index just cached"),
                            self.git_cache
                                .repo_files(oid, &config)
                                .expect("revision files just cached")
                                .clone(),
                        ),
                        Err(err) => {
                            let message = format!("{err:#}");
                            degraded_notes.push(format!("{label} source index failed: {message}"));
                            load_errors.push(message);
                            let fallback = ael_langs::builtins().default_config();
                            self.git_cache
                                .ensure_index(&repo_root, oid, &fallback)
                                .map_err(EngineError::Git)?;
                            (
                                self.git_cache
                                    .index_arc(oid, &fallback)
                                    .expect("fallback revision index just cached"),
                                self.git_cache
                                    .repo_files(oid, &fallback)
                                    .expect("fallback revision files just cached")
                                    .clone(),
                            )
                        }
                    };
                let pin = match ael_tree
                    .as_ref()
                    .map(|tree| GitRepo::read_pins_in_tree(tree, oid))
                    .transpose()
                {
                    Ok(pin) => pin.flatten(),
                    Err(err) => {
                        degraded_notes.push(format!("{label} pinfile unreadable: {err:#}"));
                        None
                    }
                };
                let mut compile_errors = workspace.compile_error_messages();
                compile_errors.extend(load_errors);
                Ok(LoadedImpactSide {
                    workspace,
                    has_spec,
                    config,
                    index,
                    pin,
                    compile_errors,
                    bound_source: ImpactBoundSource::Revision(repo_files),
                })
            }
            ImpactSideTarget::HeadWorktree => {
                let mut state = self.load_best_effort(SpecLoadPolicy::GracefulDegrade)?;
                degraded_notes.append(&mut state.degraded_notes);
                let workspace = if state.spec_loaded {
                    self.live.workspace().cloned().unwrap_or_default()
                } else if !state.has_authored_spec && self.ael_dir.join("kcl.mod").is_file() {
                    crate::features::manifest_settings(&self.ael_dir).unwrap_or_default()
                } else {
                    Workspace::default()
                };
                let pin = match SpecDir::new(&repo_root).read_pins() {
                    Ok(pin) => pin,
                    Err(err) => {
                        degraded_notes.push(format!("head pinfile unreadable: {err:#}"));
                        None
                    }
                };
                let index = self.live.index_arc();
                let snapshot = self.live.snapshot();
                let mut compile_errors = workspace.compile_error_messages();
                compile_errors.extend(state.load_errors);
                Ok(LoadedImpactSide {
                    workspace,
                    has_spec: state.has_authored_spec,
                    config: state.config,
                    index,
                    pin,
                    compile_errors,
                    bound_source: ImpactBoundSource::Worktree(snapshot),
                })
            }
        }
    }

    /// Walk live governing `Decision`s, assumptions, changes, notes, and Git provenance for `target`.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing/invalid or `target` matches zero or multiple entities.
    pub fn history(&mut self, target: &str, commit_limit: usize) -> EngineResult<HistoryReport> {
        let ws = self
            .live
            .ensure_workspace(&self.config.repo_root, &self.ael_dir)?;
        HistoryReport::build(&self.config.repo_root, ws, target, commit_limit)
    }

    /// Produce a read-only structural repository scan (works even before `.ael/` exists).
    ///
    /// Enriches cluster ownership from `.ael/` on a best-effort basis when a compiling workspace is
    /// present, without ever failing `scan` if `.ael/` is absent or broken.
    ///
    /// # Errors
    /// Returns an error if `.ael/kcl.mod` exists and cannot be parsed.
    pub fn scan(&mut self) -> EngineResult<RepoScan> {
        self.scan_report(&ScanOptions::default())
    }

    /// Cached Git behavioral analysis (per-file commits + co-change pairs) keyed by `HEAD` OID,
    /// window, and BLAKE3 hash of the sorted indexed file set.
    pub(crate) fn cached_git_behavior(
        &mut self,
        indexed_files: &BTreeSet<String>,
        window: usize,
    ) -> GitBehaviorReport {
        if window == 0 {
            return GitBehaviorReport::disabled();
        }
        let git = GitRepo::new(&self.config.repo_root);
        let Some(head_oid) = git.head_oid() else {
            return GitBehaviorReport::default();
        };
        let mut hasher = blake3::Hasher::new();
        for file in indexed_files {
            hasher.update(file.as_bytes());
            hasher.update(b"\0");
        }
        let files_hash = *hasher.finalize().as_bytes();
        if let Some(cached) = &self.git_behavior
            && cached.head_oid == head_oid
            && cached.window == window
            && cached.files_hash == files_hash
        {
            return cached.report.clone();
        }
        let report = git.analyze_behavior(indexed_files, window);
        self.git_behavior = Some(GitBehaviorCache {
            head_oid,
            window,
            files_hash,
            report: report.clone(),
        });
        report
    }

    /// Vet the live `.ael/` draft against live AST imports and Git co-change.
    ///
    /// Works on any compiling `.ael/` draft, including empty workspaces (zero `.k` files) or
    /// partial ownership-only drafts. Never aborts on `bind/unbound-file` or `arch/forbidden-dep`.
    ///
    /// # Errors
    /// Returns [`EngineError::Compile`] for invalid specs or [`EngineError::InvalidInput`]
    /// for unknown components or sections. A missing spec is treated as an empty draft.
    pub fn vet(&mut self, opts: &VetOptions) -> EngineResult<VetReport> {
        let state = self.load_best_effort(SpecLoadPolicy::FailOnSpecError {
            use_manifest_when_empty: true,
        })?;
        if state.spec_loaded
            && let Some(summary) = self
                .live
                .workspace()
                .and_then(Workspace::compile_error_summary)
        {
            return Err(EngineError::Compile(anyhow!(summary)));
        }
        let config = state.config;
        let all_files = self.git_behavior_files(&config.exclude);
        let git = self.cached_git_behavior(&all_files, opts.git_window);
        let index = self.live.index().expect("live index loaded");
        let ignored_files = self.live.ignored_source_count();
        if !state.spec_loaded {
            let graph = ael_model::Graph::default();
            let bound = BoundWorkspace::for_worktree(
                &self.config.repo_root,
                &graph,
                index,
                self.live.snapshot(),
            );
            let assets = bound.tracked_asset_files(&config.track_assets, &config.exclude)?;
            return VetReport::build_empty_with_assets(index, assets, ignored_files, &git, opts);
        }
        let ws = self.live.workspace().expect("workspace loaded");
        let bound = self.bound_live();
        VetReport::build(
            ws,
            &bound,
            index,
            &config.exclude,
            ignored_files,
            &git,
            opts,
        )
    }

    /// Build a repository scan with grouping, Git churn/co-change,
    /// manifest discovery, and opt-in `--symbols` / `--tests`.
    ///
    /// # Errors
    /// Returns an error if `.ael/kcl.mod` exists and cannot be parsed, or `--section` is invalid.
    pub fn scan_report(&mut self, opts: &ScanOptions) -> EngineResult<RepoScan> {
        let section = opts.selected_section()?;
        let git_window = if crate::scan::uses_history(section) {
            opts.git_window
        } else {
            0
        };
        self.with_scan_inputs(git_window, |root, index, repo_files, git, bound, config| {
            let manifests = ManifestFacts::from_index(root, index);
            let assets = if section == Some("files") && !config.track_assets.is_empty() {
                let tracked = crate::features::asset_matcher(&config.track_assets)?;
                repo_files
                    .paths()
                    .filter(|file| {
                        !index.contains_file(file)
                            && !config.exclude.is_ignored(file)
                            && tracked.is_match(file)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let include_fidelity = matches!(section, None | Some("fidelity" | "symbols" | "tests"));
            let mut report = RepoScan::build_with_assets_and_fidelity(
                index,
                &manifests,
                git,
                bound,
                Some(repo_files),
                &config.exclude,
                include_fidelity,
                opts,
                &assets,
            )?;
            if !report.uses_history() && opts.git_window != 0 {
                // Report availability without walking commits or collecting co-changes.
                let repo = GitRepo::new(root).open_repo().ok();
                report.git.disabled = false;
                report.git.git_available = repo.is_some();
                report.git.shallow = repo.is_some_and(|r| r.is_shallow().unwrap_or(false));
            }
            Ok(report)
        })
    }

    /// Stream normalized relational rows (`--jsonl`) for ad-hoc agent slicing.
    ///
    /// # Errors
    /// Returns an error if `.ael/kcl.mod` exists and cannot be parsed, or the selected section has
    /// no rows.
    pub fn scan_jsonl(&mut self, opts: &ScanOptions) -> EngineResult<String> {
        self.with_scan_inputs(opts.git_window, |root, index, _, git, bound, _| {
            let manifests = ManifestFacts::from_index(root, index);
            render_scan_jsonl(index, &manifests, git, bound, opts)
        })
    }

    fn git_behavior_files(&self, ignore: &IgnoreFilter) -> BTreeSet<String> {
        collect_git_behavior_files(
            &self.live.snapshot().files,
            self.live.index().expect("live index loaded"),
            ignore,
        )
    }

    fn load_scan_index(&mut self) -> EngineResult<(IndexConfig, bool)> {
        let state = self.load_best_effort(SpecLoadPolicy::BestEffortWithManifest)?;
        let clean = state.spec_loaded
            && self
                .live
                .workspace()
                .is_some_and(|ws| ws.compile_error_summary().is_none());
        Ok((state.config, clean))
    }

    fn with_scan_inputs<R>(
        &mut self,
        git_window: usize,
        render: impl FnOnce(
            &Path,
            &SymbolIndex,
            &RepoFiles,
            &GitBehaviorReport,
            Option<&BoundWorkspace<'_>>,
            &IndexConfig,
        ) -> EngineResult<R>,
    ) -> EngineResult<R> {
        let (config, loaded) = self.load_scan_index()?;
        let index = self.live.index_arc();
        let git = if git_window == 0 {
            GitBehaviorReport::disabled()
        } else {
            let production = index.parsed_files().map(str::to_owned).collect();
            self.cached_git_behavior(&production, git_window)
        };
        let repo_files = &self.live.snapshot().files;
        let bound = loaded.then(|| self.bound_live());
        render(
            &self.config.repo_root,
            &index,
            repo_files,
            &git,
            bound.as_ref(),
            &config,
        )
    }

    /// Resolve import-level incoming and/or outgoing references for a file or symbol (`ael scan --refs`).
    ///
    /// # Errors
    /// Returns [`EngineError::InvalidInput`] if the target is missing or ambiguous, or if
    /// `.ael/kcl.mod` cannot be parsed.
    pub fn scan_refs_report(
        &mut self,
        opts: &crate::refs::RefsScanOptions,
    ) -> EngineResult<crate::refs::RefsScanReport> {
        self.with_scan_inputs(0, |root, index, _, _, bound, config| {
            crate::refs::build_refs_report(root, index, bound, &config.exclude, opts)
        })
    }

    /// Resolve matching declarations, labels and file anchors.
    ///
    /// # Errors
    /// Returns an error if `--path` escapes or does not exist in the repository, or if
    /// `.ael/kcl.mod` cannot be parsed.
    pub fn scan_anchors_report(
        &mut self,
        opts: &crate::anchor_recipe::AnchorScanOptions,
    ) -> EngineResult<crate::anchor_recipe::AnchorScanReport> {
        let root = &self.config.repo_root;
        let dir = DirSource::new(root);
        let scoped_path = match opts
            .path
            .as_deref()
            .map(|p| p.trim_end_matches('/'))
            .filter(|p| !p.is_empty() && *p != ".")
        {
            Some(raw) => {
                let path = RepoPath::parse_normalized(raw)
                    .map_err(|e| EngineError::InvalidInput(e.to_string()))?;
                let is_dir = dir
                    .dir_exists(&path)
                    .map_err(|e| EngineError::InvalidInput(e.to_string()))?;
                if !is_dir && !dir.is_regular_file(&path).map_err(EngineError::Io)? {
                    return Err(EngineError::InvalidInput(format!(
                        "expected a repository file or directory: {path}"
                    )));
                }
                Some((path.to_string(), is_dir))
            }
            None => None,
        };

        let pin = SpecDir::new(&self.config.repo_root)
            .read_pins()
            .ok()
            .flatten();
        let (config, loaded) = self.load_scan_index()?;
        let index = self.live.index_arc();
        let fidelity = crate::fidelity::IndexFidelity::compute(
            &index,
            Some(&self.live.snapshot().files),
            &config.exclude,
        );
        if !opts.targets.is_empty() {
            let snapshot = self.live.snapshot();
            let bound = loaded.then(|| self.bound_live());
            return Ok(crate::anchor_recipe::batch_report(
                &index,
                &snapshot.files,
                opts,
                bound.as_ref(),
                pin.as_ref(),
                fidelity,
            ));
        }
        let bound = loaded.then(|| self.bound_live());
        Ok(crate::anchor_recipe::scoped_report(
            &index,
            scoped_path,
            opts,
            bound.as_ref(),
            pin.as_ref(),
            fidelity,
        ))
    }

    /// Recompute and atomically write `.ael/ael.pins` for all currently bound `code` symbol
    /// signatures, verifiers, and `@ael-label` anchors.
    ///
    /// The new pin file is a `.ael/` change, so the next check against a base that contains `.ael/`
    /// needs it accepted.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile, or atomic pinfile I/O fails.
    pub fn pin(&mut self) -> EngineResult<PinReport> {
        self.update_pins(PinMode::Write)
    }

    /// Compute the same candidate and delta as [`Self::pin`] without replacing the pinfile.
    ///
    /// # Errors
    /// Returns the same validation and read errors as [`Self::pin`].
    pub fn preview_pins(&mut self) -> EngineResult<PinReport> {
        self.update_pins(PinMode::Preview)
    }

    /// Upgrade an existing pinfile only if every binding verifies under its recorded scheme.
    ///
    /// # Errors
    /// Refuses missing, unsupported or stale pins and unresolved anchors or verifiers.
    pub fn migrate_pins(&mut self) -> EngineResult<PinReport> {
        self.update_pins(PinMode::Migrate)
    }

    fn update_pins(&mut self, mode: PinMode) -> EngineResult<PinReport> {
        let verb = match mode {
            PinMode::Preview => "preview",
            PinMode::Write | PinMode::Migrate => "update",
        };
        self.load_strict()?;
        let ws = self.live.workspace().unwrap();
        if let Some(msg) = ws.compile_error_summary() {
            return Err(EngineError::Compile(anyhow!(
                "refusing to {verb} `.ael/ael.pins` with incomplete spec:\n{msg}"
            )));
        }
        let bound = self.bound_live();
        // Validate the candidate independently so plain pin can recover malformed JSON.
        let mut anchor_errors: Vec<String> = bound
            .verify_anchors()
            .into_iter()
            .filter(|d| {
                d.severity == Severity::Error
                    && matches!(d.rule, Rule::BindBrokenAnchor | Rule::BindMissingVerifier)
            })
            .map(|d| format!("  - {}: {}", d.rule, d.message))
            .collect();
        let projection = bound.live_pins(ael_model::CURRENT_PIN_SCHEME);
        anchor_errors.extend(projection.errors);
        if !anchor_errors.is_empty() {
            let shown: Vec<&str> = anchor_errors.iter().take(5).map(String::as_str).collect();
            let extra = anchor_errors
                .len()
                .checked_sub(5)
                .filter(|&n| n > 0)
                .map(|n| format!("\n  - ... and {n} more anchor/verifier error(s)"))
                .unwrap_or_default();
            return Err(EngineError::Compile(anyhow!(
                "refusing to {verb} `.ael/ael.pins` with unresolved anchors or verifiers:\n{}{extra}",
                shown.join("\n")
            )));
        }
        let spec_dir = SpecDir::new(&self.config.repo_root);
        let prior_pin = match spec_dir.read_pins() {
            Ok(pin) => pin,
            Err(err) if mode != PinMode::Migrate && crate::spec_fs::is_corrupt_json(&err) => None,
            Err(err) => return Err(EngineError::InvalidInput(format!("{err:#}"))),
        };
        let prior = prior_pin.as_ref();
        // A file-only verifier can be repinned from its captured bytes even
        // without an indexed language. Never erase the last evidence that way.
        if !bound.index().has_source()
            && prior.is_some_and(|pin| {
                pin.requires_source()
                    || (!pin.entities.is_empty() && projection.pin.entities.is_empty())
            })
        {
            return Err(EngineError::InvalidInput(format!(
                "cannot {verb} existing pins without source evidence"
            )));
        }
        if matches!(mode, PinMode::Migrate) {
            let existing = prior.ok_or_else(|| {
                EngineError::InvalidInput("cannot migrate missing `.ael/ael.pins`".into())
            })?;
            let diagnostics = bound.verify_pins(existing).diagnostics;
            if !diagnostics.is_empty() {
                return Err(stale_pins(diagnostics.into_iter().map(|d| d.message)));
            }
        }

        let pin = projection.pin;
        // Compare in the recorded scheme, using the same verifier file bytes
        // as the proposed replacement. Verification alone accepts some partial
        // historical fingerprints; migration requires complete evidence.
        let recorded = prior
            .filter(|old| old.scheme != pin.scheme)
            .map(|old| bound.reproject_pins(&pin, old.scheme));
        let snapshot = recorded.as_ref().unwrap_or(&pin);
        let mut delta = PinDelta::between(prior, snapshot);
        if mode == PinMode::Migrate && prior != Some(snapshot) {
            if delta.items.is_empty() {
                delta.items.push("pinfile contains empty entries".into());
            }
            return Err(stale_pins(delta.items));
        }
        if snapshot.scheme != pin.scheme {
            delta
                .items
                .push(format!("pin scheme {} → {}", snapshot.scheme, pin.scheme));
        }
        let should_write = match mode {
            PinMode::Write => true,
            PinMode::Migrate => snapshot.scheme != pin.scheme,
            PinMode::Preview => false,
        };
        if should_write {
            spec_dir.write_pins(&pin).map_err(EngineError::Io)?;
        }
        Ok(PinReport {
            path: crate::spec_fs::PINS_REL_PATH.to_string(),
            entities: pin.entities.len(),
            signatures: pin.total_signatures(),
            verifiers: pin.total_verifiers(),
            labels: pin.total_labels(),
            delta: Some(delta),
        })
    }

    /// True when `.ael/ael.pins` matches the workspace under its recorded scheme.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing or fails to compile, or if `.ael/ael.pins` cannot
    /// be read or parsed.
    pub fn pins_are_current(&mut self) -> EngineResult<bool> {
        self.load_strict()?;
        let ws = self.live.workspace().unwrap();
        if let Some(msg) = ws.compile_error_summary() {
            return Err(EngineError::Compile(anyhow!(
                "cannot compare `.ael/ael.pins` with an incomplete spec:\n{msg}"
            )));
        }
        let Some(pin) = SpecDir::new(&self.config.repo_root)
            .read_pins()
            .map_err(|err| pin_input_error(err, EngineError::Io))?
        else {
            return Ok(false);
        };
        let bound = self.bound_live();
        Ok(bound.live_pins(pin.scheme).matches(&pin))
    }

    /// Return compact Git branch, HEAD OID, and dirty state for this workspace.
    #[must_use]
    pub fn git_state(&self) -> crate::git::GitState {
        GitRepo::new(&self.config.repo_root).status_summary()
    }

    /// Local branches, tags, and recent HEAD commits for revision pickers (see
    /// [`GitRepo::revisions`]).
    #[must_use]
    pub fn git_revisions(&self, ref_limit: usize, commit_limit: usize) -> crate::git::GitRevisions {
        GitRepo::new(&self.config.repo_root).revisions(ref_limit, commit_limit)
    }

    /// Resolve and confine `file` to a regular, non-hidden file inside this workspace root
    /// (allowing `.ael/`).
    fn confine_workspace_file(&self, file: &str) -> EngineResult<ael_ast::RepoPath> {
        let path = RepoPath::parse_normalized(file)
            .map_err(|_| EngineError::InvalidInput("file escapes the workspace".into()))?;
        if path
            .as_str()
            .split('/')
            .any(|part| part.starts_with('.') && part != ".ael")
        {
            return Err(EngineError::InvalidInput(
                "file is under a hidden path".into(),
            ));
        }
        let dir = DirSource::new(&self.config.repo_root);
        if !dir.is_regular_file(&path).map_err(EngineError::Io)? {
            if dir.probe(&path) == ael_ast::ProbeStatus::Unavailable
                || dir.dir_exists(&path).map_err(EngineError::Io)?
            {
                return Err(EngineError::InvalidInput(
                    "file is not a regular workspace file".into(),
                ));
            }
            return Err(EngineError::FileNotFound(file.into()));
        }
        Ok(path)
    }

    /// Read a confined, bounded 1-based inclusive line slice (`max 400 lines`, `max 2 MiB` file)
    /// from a regular, non-hidden workspace file (allowing `.ael/`).
    ///
    /// # Errors
    /// Returns [`EngineError::InvalidInput`] for invalid paths, escapes, hidden paths, non-regular
    /// files, oversized files, or invalid line ranges; [`EngineError::FileNotFound`] if missing.
    pub fn read_source_slice(
        &self,
        file: &str,
        start: usize,
        end: usize,
    ) -> EngineResult<SourceSlice> {
        const MAX_SOURCE_LINES: usize = 400;

        let rel = self.confine_workspace_file(file)?;
        if start == 0 || end == 0 {
            return Err(EngineError::InvalidInput(
                "start and end must be 1-based line numbers".to_string(),
            ));
        }
        if end < start {
            return Err(EngineError::InvalidInput("end precedes start".to_string()));
        }

        let check_size = |size| {
            if size > MAX_SOURCE_BYTES {
                return Err(EngineError::InvalidInput(format!(
                    "file exceeds maximum source slice size ({MAX_SOURCE_BYTES} bytes)"
                )));
            }
            Ok(())
        };
        let metadata = cap_std::fs::Dir::open_ambient_dir(
            &self.config.repo_root,
            cap_std::ambient_authority(),
        )
        .and_then(|root| root.symlink_metadata(rel.as_str()))
        .map_err(|err| EngineError::Io(err.into()))?;
        check_size(metadata.len())?;
        let bytes = DirSource::new(&self.config.repo_root)
            .read(&SourceEntry {
                path: rel.clone(),
                content: None,
            })
            .map_err(EngineError::Io)?;
        check_size(bytes.len() as u64)?;

        let text = String::from_utf8_lossy(&bytes);
        let all: Vec<&str> = text.split('\n').collect();
        let total = all.len();
        let last = end
            .min(start.saturating_add(MAX_SOURCE_LINES - 1))
            .min(total);
        let lines = if start > total {
            Vec::new()
        } else {
            all[start - 1..last]
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        };
        Ok(SourceSlice {
            file: rel.as_str().to_string(),
            start,
            end: last,
            total,
            lines,
        })
    }
}

struct CheckEvalContext<'a> {
    opts: &'a CheckOptions,
    base: &'a GitRev,
    pinned_base: Option<&'a GitRev>,
    baseline_change_bases: Option<&'a mut ChangeBaseResolutions>,
    prv_diags: Vec<Diagnostic>,
    pins: anyhow::Result<Option<Pinfile>>,
    clean_sources: Option<&'a mut crate::bound::CleanSources>,
}

fn readonly_blocked_report(strict: bool, diags: &[Diagnostic]) -> CheckReport {
    CheckReport {
        strict,
        outcome: CheckOutcome::ReadonlySpecBlocked {
            diagnostics: Diagnostic::enrich_standalone(diags),
        },
        known: None,
        review: None,
    }
}

pub(crate) fn discovery_config(root: &Path) -> EngineResult<IndexConfig> {
    manifest_index_config(&root.join(".ael"))
}

/// Discovery can run before the first authored KCL file exists.
fn manifest_index_config(ael_dir: &Path) -> EngineResult<IndexConfig> {
    let ws = crate::features::manifest_settings(ael_dir)?;
    build_head_index_config(&ws)
}

impl BoundWorkspace<'_> {
    pub(crate) fn index_issue_diagnostics(&self) -> Vec<Diagnostic> {
        let index = self.index();
        let mut diagnostics = Vec::new();
        let mut warn = |rule, path: &str, message: String| {
            let diagnostic = Diagnostic::new(rule, message).with_loc(Some(ael_model::SourceLoc {
                file: if rule == Rule::ConfigSourceRootMissing {
                    ".ael/kcl.mod"
                } else {
                    path
                }
                .into(),
                line: 1,
            }));
            let owners = self.primary_file_components(path);
            if owners.is_empty() {
                diagnostics.push(diagnostic);
            } else {
                // Each owner has an independent waiver scope.
                diagnostics.extend(
                    owners
                        .into_iter()
                        .map(|owner| diagnostic.clone().with_entity(owner.clone())),
                );
            }
        };
        for (resolver, roots) in index.missing_source_roots() {
            for root in roots {
                warn(
                    Rule::ConfigSourceRootMissing,
                    root,
                    format!(
                        "Configured [ael.source_roots].{resolver} entry `{root}` does not exist as a directory in the repository"
                    ),
                );
            }
        }
        let mut issues: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
        for issue in index.manifest_issues() {
            issues
                .entry((issue.path.as_str(), issue.operation))
                .or_default()
                .push(issue.message.as_str());
        }
        for ((file, operation), messages) in issues {
            warn(
                Rule::IndexManifestRejected,
                file,
                format!(
                    "Cannot {operation} `{file}`: {}. Import resolution may be incomplete.",
                    messages.join("; ")
                ),
            );
        }
        for issue in index
            .lower_issues()
            .filter(|issue| index.contains_file(&issue.file))
        {
            warn(
                Rule::IndexSourceDecoded,
                &issue.file,
                format!("{} in `{}`.", issue.message, issue.file),
            );
        }
        diagnostics
    }
}

enum ImpactSideTarget<'a> {
    Base {
        oid: &'a str,
        tree: &'a gix::Tree<'a>,
    },
    HeadRevision {
        oid: &'a str,
        tree: &'a gix::Tree<'a>,
    },
    HeadWorktree,
}

enum ImpactBoundSource {
    Revision(RepoFiles),
    Worktree(Arc<crate::git::SourceSnapshot>),
}

struct LoadedImpactSide {
    workspace: Workspace,
    has_spec: bool,
    config: IndexConfig,
    index: Arc<SymbolIndex>,
    pin: Option<Pinfile>,
    compile_errors: Vec<String>,
    bound_source: ImpactBoundSource,
}

impl LoadedImpactSide {
    fn bind<'a>(&'a self, repo_root: &'a Path) -> BoundWorkspace<'a> {
        match &self.bound_source {
            ImpactBoundSource::Revision(files) => BoundWorkspace::for_revision_snapshot(
                &self.workspace.graph,
                &self.index,
                files.clone(),
            ),
            ImpactBoundSource::Worktree(snapshot) => BoundWorkspace::for_worktree(
                repo_root,
                &self.workspace.graph,
                &self.index,
                Arc::clone(snapshot),
            ),
        }
    }

    fn as_impact_side<'a>(
        &'a self,
        bound: &'a BoundWorkspace<'a>,
        revision_tree: Option<&'a gix::Tree<'a>>,
        repo_prefix: Option<&'a str>,
    ) -> crate::impact::ImpactSide<'a, 'a, 'a> {
        crate::impact::ImpactSide {
            workspace: &self.workspace,
            index: &self.index,
            bound,
            pin: self.pin.as_ref(),
            config: &self.config,
            has_spec: self.has_spec,
            compile_errors: self.compile_errors.clone(),
            revision_tree,
            repo_prefix,
        }
    }
}

fn head_index_config_or_fallback(
    ws: &Workspace,
    has_spec: bool,
    degraded_notes: &mut Vec<String>,
) -> IndexConfig {
    match build_head_index_config(ws) {
        Ok(config) => config,
        Err(err) => {
            degraded_notes.push(format!("head index config fell back after error: {err}"));
            if has_spec {
                build_base_index_config(ws, IgnoreFilter::new(ws.settings.ignore.clone())).0
            } else {
                ael_langs::builtins().default_config()
            }
        }
    }
}

fn revision_lookup_error(err: anyhow::Error) -> EngineError {
    let is_user = |cause: &(dyn std::error::Error + 'static)| {
        cause.is::<crate::git::InvalidGitRevision>()
            || cause.is::<gix::revision::spec::parse::Error>()
            || cause.is::<gix::discover::upwards::Error>()
    };
    if err.chain().any(is_user) || gix::error::classify(err.as_ref()).any(|c| is_user(c.error())) {
        EngineError::InvalidInput(format!("{err:#}"))
    } else {
        EngineError::Git(err)
    }
}

fn stale_pins(items: impl IntoIterator<Item = String>) -> EngineError {
    EngineError::InvalidInput(format!(
        "refusing to migrate stale `.ael/ael.pins`:\n{}",
        items.into_iter().collect::<Vec<_>>().join("\n")
    ))
}

fn pin_input_error(err: anyhow::Error, fallback: fn(anyhow::Error) -> EngineError) -> EngineError {
    if err.is::<UnsupportedPinScheme>() {
        EngineError::InvalidInput(format!("{err:#}"))
    } else {
        fallback(err)
    }
}

impl PinDelta {
    pub(crate) fn between(prior: Option<&Pinfile>, next: &Pinfile) -> Self {
        let mut delta = Self::default();
        let migration = prior.filter(|old| old.scheme != next.scheme);
        if let Some(old) = migration {
            delta
                .items
                .push(format!("pin scheme {} → {}", old.scheme, next.scheme));
        }
        let mut all_entities: BTreeSet<&EntityKey> = BTreeSet::new();
        if let Some(p) = prior {
            all_entities.extend(p.entities.keys());
        }
        all_entities.extend(next.entities.keys());

        for entity in all_entities {
            let old = prior.and_then(|p| p.entities.get(entity));
            let new = next.entities.get(entity);

            delta.record_map_changes(
                "signature",
                entity,
                old.map(|e| &e.signatures),
                new.map(|e| &e.signatures),
                |a, b| a.file != b.file || (migration.is_none() && a != b),
            );
            delta.record_map_changes(
                "verifier",
                entity,
                old.map(|e| &e.verifier_symbols),
                new.map(|e| &e.verifier_symbols),
                |a, b| {
                    a.file != b.file
                        || a.body_hash != b.body_hash
                        || (migration.is_none() && a.signature_hash != b.signature_hash)
                },
            );
            delta.record_map_changes(
                "verifier file",
                entity,
                old.map(|e| &e.verifier_files),
                new.map(|e| &e.verifier_files),
                PartialEq::ne,
            );
            delta.record_map_changes(
                "label",
                entity,
                old.map(|e| &e.labels),
                new.map(|e| &e.labels),
                PartialEq::ne,
            );
        }

        delta
    }

    fn record_map_changes<V>(
        &mut self,
        kind: &str,
        entity: &EntityKey,
        old: Option<&BTreeMap<String, V>>,
        new: Option<&BTreeMap<String, V>>,
        changed: impl Fn(&V, &V) -> bool,
    ) {
        let mut keys: BTreeSet<&str> = BTreeSet::new();
        if let Some(m) = old {
            keys.extend(m.keys().map(String::as_str));
        }
        if let Some(m) = new {
            keys.extend(m.keys().map(String::as_str));
        }
        for k in keys {
            let change = match (old.and_then(|m| m.get(k)), new.and_then(|m| m.get(k))) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                (Some(a), Some(b)) if changed(a, b) => "updated",
                _ => continue,
            };
            self.items
                .push(format!("{kind} `{k}` on `{entity}` ({change})"));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;

    use tempfile::TempDir;

    use super::{Engine, EngineConfig};

    use ael_testkit::git_cmd;

    #[test]
    fn cached_git_behavior_invalidates_when_file_paths_change_with_same_count() {
        let dir = TempDir::new().expect("tempdir");
        let root = dir.path();
        git_cmd(root, &["init", "-b", "main"]);
        fs::create_dir_all(root.join("src")).expect("src");
        for i in 0..6 {
            fs::write(
                root.join("src/a.rs"),
                format!("pub fn a() -> i32 {{ {i} }}\n"),
            )
            .expect("a");
            fs::write(
                root.join("src/b.rs"),
                format!("pub fn b() -> i32 {{ {i} }}\n"),
            )
            .expect("b");
            git_cmd(root, &["add", "."]);
            git_cmd(root, &["commit", "-m", &format!("c{i}")]);
        }

        let mut engine = Engine::new(EngineConfig::new(root.to_path_buf())).expect("engine");
        let set1: BTreeSet<String> = ["src/a.rs".to_string(), "src/b.rs".to_string()].into();
        let r1 = engine.cached_git_behavior(&set1, 300);
        assert!(r1.status.git_available);
        assert_eq!(r1.file_commits.get("src/a.rs").copied(), Some(6));
        assert_eq!(r1.file_commits.get("src/b.rs").copied(), Some(6));

        // Same HEAD OID and same file_count (2), but different file paths.
        let set2: BTreeSet<String> = ["src/a.rs".to_string(), "src/c.rs".to_string()].into();
        let r2 = engine.cached_git_behavior(&set2, 300);
        assert!(r2.status.git_available);
        assert_eq!(r2.file_commits.get("src/a.rs").copied(), Some(6));
        assert!(
            !r2.file_commits.contains_key("src/b.rs"),
            "cache must invalidate when indexed file paths change even if count is unchanged"
        );
    }

    const CHECK_CACHE_SPEC: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Core", statement = "Core module." }
ael.Operation(ref.component("core"), "run") { title = "Run", statement = "Run primary logic." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("alpha", file = "src/lib.rs")] }
"#;

    fn cache_repo() -> ael_testkit::TestRepo {
        let mut repo = ael_testkit::TestRepo::new();
        repo.with_kcl_mod("repo", &[])
            .spec("system.k", CHECK_CACHE_SPEC)
            .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
        repo.commit("baseline");
        let mut setup = Engine::new(EngineConfig::new(repo.root().to_path_buf())).unwrap();
        setup.pin().unwrap();
        repo.commit("pins");
        repo
    }

    #[test]
    fn check_report_cache_hits_and_invalidates_on_inputs() {
        let repo = cache_repo();
        let mut engine = Engine::new(EngineConfig::new(repo.root().to_path_buf())).unwrap();
        let opts = crate::CheckOptions::default();
        let first = engine.check(&opts).unwrap();
        assert!(first.passed(), "{:?}", first.diagnostics());
        assert_eq!(engine.live.check_cache_hits(), 0);
        let second = engine.check(&opts).unwrap();
        assert_eq!(engine.live.check_cache_hits(), 1);
        assert_eq!(
            serde_json::to_value(&first).unwrap(),
            serde_json::to_value(&second).unwrap()
        );

        let inc = crate::CheckOptions {
            incremental: true,
            ..opts.clone()
        };
        let _ = engine.check(&inc).unwrap();
        assert_eq!(engine.live.check_cache_hits(), 1);
        let _ = engine.check(&inc).unwrap();
        assert_eq!(engine.live.check_cache_hits(), 2);

        // Source edit invalidates immediately and reports signature drift.
        repo.write("src/lib.rs", "pub fn alpha() -> i64 { 2 }\n");
        let drifted = engine.check(&inc).unwrap();
        assert_eq!(engine.live.check_cache_hits(), 2);
        assert!(
            drifted
                .diagnostics()
                .iter()
                .any(|d| d.rule == ael_model::Rule::DriftSignatureChanged),
            "{:?}",
            drifted.diagnostics()
        );
        let _ = engine.check(&inc).unwrap();
        assert_eq!(engine.live.check_cache_hits(), 3);
        repo.write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
        let _ = engine.check(&inc).unwrap();
        assert_eq!(engine.live.check_cache_hits(), 3);

        // Pinfile edit invalidates immediately and enforces readonly spec.
        let pins = repo.path(".ael/ael.pins");
        let orig_pins = fs::read_to_string(&pins).unwrap();
        fs::write(&pins, format!("{orig_pins}\n")).unwrap();
        let pin_edit = engine.check(&inc).unwrap();
        assert_eq!(engine.live.check_cache_hits(), 3);
        assert!(
            pin_edit
                .diagnostics()
                .iter()
                .any(|d| d.rule == ael_model::Rule::SpecReadonly),
            "{:?}",
            pin_edit.diagnostics()
        );
        fs::write(&pins, &orig_pins).unwrap();
        let _ = engine.check(&opts).unwrap();
        let hits_before_staged = engine.live.check_cache_hits();

        // Staged `.ael/` mutation never bypasses readonly spec via memoized check.
        let spec = repo.path(".ael/system.k");
        let text = fs::read_to_string(&spec).unwrap();
        fs::write(&spec, text.replace("Core module.", "Staged tamper.")).unwrap();
        git_cmd(repo.root(), &["add", ".ael/system.k"]);
        let staged = engine.check(&opts).unwrap();
        assert_eq!(engine.live.check_cache_hits(), hits_before_staged);
        assert!(
            staged
                .diagnostics()
                .iter()
                .any(|d| d.rule == ael_model::Rule::SpecReadonly),
            "{:?}",
            staged.diagnostics()
        );

        // Spec edit with `--allow-spec-edit` invalidates and re-caches cleanly.
        let allowed = crate::CheckOptions {
            allow_spec_edit: true,
            ..inc
        };
        let _ = engine.check(&allowed).unwrap();
        assert_eq!(engine.live.check_cache_hits(), hits_before_staged);
        let _ = engine.check(&allowed).unwrap();
        assert_eq!(engine.live.check_cache_hits(), hits_before_staged + 1);
    }
}
