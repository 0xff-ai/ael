//! Split spec, source, and OID-keyed Git revision caches with BLAKE3 fingerprinting.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ael_ast::{IgnoreFilter, IndexConfig, RepoPath, SourceEntry, SourceSet};
use ael_langs::{LoweringCache, SymbolIndex};
use ael_model::{Graph, Workspace};
use anyhow::{Context, Result};
use walkdir::WalkDir;

use crate::bound::{CleanSources, ComponentOwnership};
use crate::error::{EngineError, EngineResult};
use crate::features::build_head_index_config;
use crate::git::{
    GitRepo, GitRev, SourceSnapshot, WorktreeChanged, WorktreeSource, retry_worktree,
};
use crate::spec_fs::PINS_FILENAME;

const MAX_CACHED_GIT_ENTRIES: usize = 32;

/// Deterministic BLAKE3 fingerprint of a set of filesystem entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fingerprint(blake3::Hash);

impl Fingerprint {
    pub(crate) fn for_spec(repo_root: &Path, ael_dir: &Path) -> Result<Self> {
        let mut entries = Vec::new();
        for entry in WalkDir::new(ael_dir)
            .follow_root_links(false)
            .into_iter()
            .filter_entry(|e| {
                let name = e.file_name().to_str().unwrap_or("");
                e.file_type().is_symlink() || (name != ".gen" && name != PINS_FILENAME)
            })
        {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type();
            // An empty package directory can shadow its sibling .k module.
            let digest = if kind.is_dir() {
                blake3::hash(b"dir\0")
            } else if kind.is_symlink() {
                blake3::Hasher::new()
                    .update(b"symlink\0")
                    .update(fs::read_link(path)?.as_os_str().as_encoded_bytes())
                    .finalize()
            } else if kind.is_file() {
                blake3::Hasher::new()
                    .update(b"file\0")
                    .update(&fs::read(path)?)
                    .finalize()
            } else {
                continue;
            };
            entries.push((path.strip_prefix(repo_root)?.to_owned(), digest));
        }
        Ok(Self::finalize(entries))
    }

    fn finalize(mut entries: Vec<(PathBuf, blake3::Hash)>) -> Self {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hasher = blake3::Hasher::new();
        for (path, digest) in entries {
            let path = path.as_os_str().as_encoded_bytes();
            hasher.update(&(path.len() as u64).to_le_bytes());
            hasher.update(path);
            hasher.update(digest.as_bytes());
        }
        Self(hasher.finalize())
    }
}

#[derive(Debug, Clone)]
struct CompiledWorkspace {
    workspace: Workspace,
    config: IndexConfig,
    fingerprint: Fingerprint,
}

pub(super) struct SourceInputs {
    source: WorktreeSource,
    updates: Vec<ael_ast::FileUpdate>,
    removed: Vec<String>,
}

#[derive(Debug, Clone)]
struct LiveIndex {
    snapshot: Arc<SourceSnapshot>,
    index: SymbolIndex,
    config: IndexConfig,
}

impl LiveIndex {
    fn new(
        root: &Path,
        config: &IndexConfig,
        cache: &LoweringCache,
        graph: Option<&Graph>,
    ) -> Result<Self> {
        let (index, snapshot) = GitRepo::new(root).index_snapshot(config, cache, graph)?;
        Ok(Self {
            snapshot,
            index,
            config: config.clone(),
        })
    }

    fn read_source_inputs(&self, root: &Path) -> Result<SourceInputs> {
        let source = GitRepo::new(root).worktree_source()?;
        let paths =
            SymbolIndex::source_inputs_from_source(&source, &self.config, ael_langs::builtins())?;
        let mut previous = self
            .index
            .input_digests()
            .iter()
            .collect::<BTreeMap<_, _>>();
        let mut updates = Vec::new();
        for path in paths {
            let bytes = source.read(&SourceEntry {
                path: RepoPath::new(&path),
                content: None,
            })?;
            let old = previous.remove(&path);
            if old != Some(&blake3::hash(&bytes)) {
                let mode = if old.is_some() {
                    ael_ast::FileUpdateMode::Replace
                } else {
                    ael_ast::FileUpdateMode::InsertProduction
                };
                updates.push(ael_ast::FileUpdate { path, bytes, mode });
            }
        }
        // Discovery has already inspected all tracked candidates. A symlink
        // replacement is absent from both a fresh and a refreshed inventory.
        Ok(SourceInputs {
            source,
            updates,
            removed: previous.into_keys().cloned().collect(),
        })
    }

    fn apply(
        &mut self,
        inputs: &SourceInputs,
        cache: &LoweringCache,
        config: &IndexConfig,
    ) -> Result<(bool, bool)> {
        let config_changed = &self.config != config;
        let roots_changed = self
            .index
            .refresh_source_roots(&inputs.source, config.source_roots())?;
        if self.config.ignore != config.ignore {
            self.index.retier(&config.ignore);
        }
        if config_changed {
            self.config = config.clone();
        }
        let paths_changed = !inputs.removed.is_empty()
            || inputs.updates.iter().any(|u| {
                u.mode != ael_ast::FileUpdateMode::Replace || !self.index.is_enabled_source(&u.path)
            });
        let changed = !inputs.updates.is_empty() || !inputs.removed.is_empty();
        self.index
            .apply_batch_with_cache(&inputs.updates, Some(cache));
        for path in &inputs.removed {
            self.index.remove_file(path);
        }
        let probes_changed = self.index.refresh_probes(&inputs.source);
        let routing_changed = config_changed || roots_changed || probes_changed;
        Ok((changed || routing_changed, paths_changed || routing_changed))
    }
}

pub(super) struct CheckInputs<'a> {
    pub snapshot: Arc<SourceSnapshot>,
    pub workspace: &'a Workspace,
    pub index: &'a SymbolIndex,
    pub config: &'a IndexConfig,
    pub ownership: &'a ComponentOwnership,
    pub clean_sources: &'a mut CleanSources,
}

/// Live working-tree caches for the compiled `.ael/` [`Workspace`] and [`SymbolIndex`].
#[derive(Debug, Clone, Default)]
pub(crate) struct LiveCache {
    pub(super) lowerings: Arc<LoweringCache>,
    workspace: Option<CompiledWorkspace>,
    index: Option<LiveIndex>,
    ownership: Option<ComponentOwnership>,
    clean_sources: CleanSources,
}

impl LiveCache {
    pub(crate) fn workspace(&self) -> Option<&Workspace> {
        self.workspace.as_ref().map(|c| &c.workspace)
    }

    pub(crate) fn index(&self) -> Option<&SymbolIndex> {
        self.index.as_ref().map(|c| &c.index)
    }

    pub(super) fn snapshot(&self) -> Arc<SourceSnapshot> {
        self.index
            .as_ref()
            .expect("live index loaded")
            .snapshot
            .clone()
    }

    /// Count verification-only source inputs, including files with no declarations.
    pub(super) fn ignored_source_count(&self) -> usize {
        let live = self.index.as_ref().expect("live index loaded");
        live.index
            .input_digests()
            .keys()
            .filter(|file| {
                live.index.is_enabled_source(file) && live.config.ignore.is_ignored(file)
            })
            .count()
    }

    pub(crate) fn invalidate_workspace(&mut self) {
        self.workspace = None;
        self.ownership = None;
        self.clean_sources = CleanSources::default();
    }

    pub(crate) fn refresh_spec(&mut self, repo_root: &Path, ael_dir: &Path) -> EngineResult<bool> {
        let exists = ael_dir
            .try_exists()
            .with_context(|| format!("checking {}", ael_dir.display()))
            .map_err(EngineError::Io)?;
        if !exists {
            self.invalidate_workspace();
            return Err(EngineError::MissingSpec);
        }
        let latest_spec = Fingerprint::for_spec(repo_root, ael_dir).map_err(EngineError::Io)?;
        if self
            .workspace
            .as_ref()
            .is_some_and(|c| c.fingerprint == latest_spec)
        {
            return Ok(false);
        }

        let workspace = match ael_kcl::load_workspace_from_ael_dir(ael_dir) {
            Ok(workspace) => workspace,
            Err(err) if crate::error::is_empty_workspace(&err) => {
                self.invalidate_workspace();
                return Err(if ael_dir.join("kcl.mod").is_file() {
                    EngineError::EmptySpec
                } else {
                    EngineError::UninitializedSpecDir
                });
            }
            Err(err) => return Err(EngineError::Compile(err)),
        };
        let config = build_head_index_config(&workspace)?;
        self.workspace = Some(CompiledWorkspace {
            workspace,
            config,
            fingerprint: latest_spec,
        });
        self.ownership = None;
        self.clean_sources = CleanSources::default();
        Ok(true)
    }

    pub(super) fn workspace_config(&self) -> Option<&IndexConfig> {
        self.workspace.as_ref().map(|c| &c.config)
    }

    pub(crate) fn refresh_index(
        &mut self,
        root: &Path,
        config: &IndexConfig,
    ) -> EngineResult<bool> {
        self.refresh_retry(root, config, None)
    }

    pub(super) fn read_source_inputs(&self, root: &Path) -> Result<SourceInputs> {
        self.index
            .as_ref()
            .expect("live index loaded")
            .read_source_inputs(root)
    }

    fn refresh_retry(
        &mut self,
        root: &Path,
        config: &IndexConfig,
        mut inputs: Option<Result<SourceInputs>>,
    ) -> EngineResult<bool> {
        retry_worktree(|| self.refresh_with_inputs(root, config, inputs.take()))
            .map_err(EngineError::Io)
    }

    fn refresh_with_inputs(
        &mut self,
        root: &Path,
        config: &IndexConfig,
        inputs: Option<Result<SourceInputs>>,
    ) -> Result<bool> {
        let graph = self.workspace.as_ref().map(|ws| &ws.workspace.graph);
        let mut mutated = false;
        let refresh = || -> Result<(bool, bool)> {
            let Some(current) = self
                .index
                .as_mut()
                .filter(|live| live.config.languages() == config.languages())
            else {
                self.index = Some(LiveIndex::new(root, config, &self.lowerings, graph)?);
                return Ok((true, true));
            };
            // Discovery includes both tiers, so ignore edits can reuse the prefetch.
            let inputs = match inputs.transpose()? {
                Some(inputs) => inputs,
                None => current.read_source_inputs(root)?,
            };
            let changes = current.apply(&inputs, &self.lowerings, config)?;
            mutated = changes.0;
            current.snapshot = inputs.source.finish(graph, Some(config))?;
            Ok(changes)
        };
        let (changed, paths_changed) = refresh().inspect_err(|error| {
            // Validation can leave an intact generation available. Once in-place
            // lowering has changed it, every dependent cache must go with it.
            if mutated || !(error.is::<WorktreeChanged>() || error.is::<ael_ast::InvalidRepoPath>())
            {
                self.index = None;
                self.ownership = None;
                self.clean_sources = CleanSources::default();
            }
        })?;
        if paths_changed {
            self.ownership = None;
        }
        if changed {
            self.clean_sources = CleanSources::default();
        }
        Ok(changed)
    }

    pub(crate) fn ensure_workspace(
        &mut self,
        repo_root: &Path,
        ael_dir: &Path,
    ) -> EngineResult<&Workspace> {
        self.refresh_spec(repo_root, ael_dir)?;
        Ok(self.workspace().expect("refresh_spec populates workspace"))
    }

    pub(crate) fn ensure_index(
        &mut self,
        repo_root: &Path,
        config: &IndexConfig,
    ) -> EngineResult<&SymbolIndex> {
        self.refresh_index(repo_root, config)?;
        Ok(self.index().expect("refresh_index populates index"))
    }

    pub(crate) fn ensure_loaded(
        &mut self,
        repo_root: &Path,
        ael_dir: &Path,
    ) -> EngineResult<(&Workspace, &SymbolIndex, &IgnoreFilter)> {
        self.refresh_loaded(repo_root, ael_dir, None)?;
        let ws = self.workspace().expect("workspace loaded");
        let index = self.index.as_ref().expect("index loaded");
        Ok((ws, &index.index, &index.config.ignore))
    }

    pub(crate) fn ensure_check_inputs(
        &mut self,
        repo_root: &Path,
        ael_dir: &Path,
        sources: Option<Result<SourceInputs>>,
    ) -> EngineResult<CheckInputs<'_>> {
        self.refresh_loaded(repo_root, ael_dir, sources)?;
        let workspace = &self.workspace.as_ref().expect("workspace loaded").workspace;
        let index = self.index.as_ref().expect("index loaded");
        let ownership = self
            .ownership
            .get_or_insert_with(|| ComponentOwnership::new(&workspace.graph, &index.index));
        Ok(CheckInputs {
            snapshot: index.snapshot.clone(),
            workspace,
            index: &index.index,
            config: &index.config,
            ownership,
            clean_sources: &mut self.clean_sources,
        })
    }

    fn refresh_loaded(
        &mut self,
        repo_root: &Path,
        ael_dir: &Path,
        sources: Option<Result<SourceInputs>>,
    ) -> EngineResult<()> {
        self.refresh_spec(repo_root, ael_dir)?;
        let config = self.workspace_config().expect("workspace loaded").clone();
        self.refresh_retry(repo_root, &config, sources)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
enum RevisionKey {
    Workspace(String),
    Index(String, [u8; 32]),
}

#[derive(Debug, Clone)]
enum RevisionEntry {
    Workspace(Box<Workspace>),
    Index(Box<SymbolIndex>),
}

/// Workspaces and revision indices share one eviction budget.
#[derive(Debug)]
pub(crate) struct GitRevCache {
    pub(super) lowerings: Arc<LoweringCache>,
    entries: clru::CLruCache<RevisionKey, RevisionEntry>,
}

impl Default for GitRevCache {
    fn default() -> Self {
        Self::new(Arc::default())
    }
}

impl Clone for GitRevCache {
    fn clone(&self) -> Self {
        let mut cache = Self::new(self.lowerings.clone());
        // Iteration starts at the most recently used entry.
        for (key, value) in self.entries.iter().rev() {
            cache.entries.put(key.clone(), value.clone());
        }
        cache
    }
}

impl GitRevCache {
    pub(super) fn new(lowerings: Arc<LoweringCache>) -> Self {
        Self {
            lowerings,
            entries: clru::CLruCache::new(
                std::num::NonZeroUsize::new(MAX_CACHED_GIT_ENTRIES).unwrap(),
            ),
        }
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn ensure_workspace(&mut self, repo_root: &Path, oid: &str) -> Result<()> {
        let key = RevisionKey::Workspace(oid.into());
        if self.entries.get(&key).is_none() {
            let ws = GitRepo::new(repo_root).compile_revision_str(oid)?;
            self.entries
                .put(key, RevisionEntry::Workspace(Box::new(ws)));
        }
        Ok(())
    }

    pub(crate) fn workspace(&self, oid: &str) -> Option<&Workspace> {
        match self.entries.peek(&RevisionKey::Workspace(oid.into()))? {
            RevisionEntry::Workspace(ws) => Some(ws),
            _ => unreachable!(),
        }
    }

    pub(crate) fn ensure_index(
        &mut self,
        repo_root: &Path,
        oid: &str,
        config: &IndexConfig,
    ) -> Result<()> {
        let key = RevisionKey::Index(oid.into(), config.fingerprint());
        if self.entries.get(&key).is_none() {
            let idx =
                GitRepo::new(repo_root).index_revision_with_cache(config, oid, &self.lowerings)?;
            self.entries.put(key, RevisionEntry::Index(Box::new(idx)));
        }
        Ok(())
    }

    pub(crate) fn index(&self, oid: &str, config: &IndexConfig) -> Option<&SymbolIndex> {
        match self
            .entries
            .peek(&RevisionKey::Index(oid.into(), config.fingerprint()))?
        {
            RevisionEntry::Index(idx) => Some(idx),
            _ => unreachable!(),
        }
    }

    pub(crate) fn get_or_load_workspace(
        &mut self,
        repo_root: &Path,
        rev: &GitRev,
    ) -> Result<&Workspace> {
        let oid = GitRepo::new(repo_root).resolve_rev(rev)?;
        self.ensure_workspace(repo_root, &oid)?;
        Ok(self.workspace(&oid).expect("workspace just populated"))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn rust_only() -> IndexConfig {
        ael_langs::builtins()
            .config_from_ignore_patterns(&[])
            .with_languages(
                ael_langs::builtins()
                    .select_languages([ael_langs::builtins().language_id("rust").unwrap()].into())
                    .unwrap(),
            )
    }

    #[test]
    fn refresh_rejects_inventory_changes_between_prefetch_and_probes() {
        let repo = ael_testkit::TestRepo::non_git();
        repo.write("app.ts", "import './dep';");
        let mut live = LiveCache::default();
        let config = ael_langs::builtins().config_from_ignore_patterns(&[]);
        live.refresh_index(repo.root(), &config).unwrap();
        let prefetched = live.read_source_inputs(repo.root()).unwrap();
        repo.write("dep.ts", "export function added() {}");
        assert!(
            live.refresh_with_inputs(repo.root(), &config, Some(Ok(prefetched)))
                .is_err()
        );
        let next = live.ensure_index(repo.root(), &config).unwrap();
        assert!(next.contains_file("dep.ts"));
    }

    #[test]
    fn refresh_retries_changed_inputs_but_ignores_unrelated_scratch_files() {
        let repo = ael_testkit::TestRepo::new();
        repo.write("app.rs", "fn old() {}");
        let mut live = LiveCache::default();
        let config = rust_only();
        live.refresh_index(repo.root(), &config).unwrap();
        let prefetched = live.read_source_inputs(repo.root());
        repo.write("scratch.tmp", "temporary");
        assert!(
            !live
                .refresh_with_inputs(repo.root(), &config, Some(prefetched))
                .unwrap()
        );
        let prefetched = live.read_source_inputs(repo.root());
        repo.write("app.rs", "fn changed() {}");
        assert!(
            live.refresh_retry(repo.root(), &config, Some(prefetched))
                .unwrap()
        );
        assert_eq!(live.index().unwrap().resolve("changed").count(), 1);
    }

    #[test]
    fn symlink_replacement_removes_indexed_source() {
        let mut repo = ael_testkit::TestRepo::new();
        repo.write("a.rs", "fn old() {}")
            .write("z.rs", "fn last() {}");
        repo.commit("sources");
        let mut live = LiveCache::default();
        let config = rust_only();
        live.ensure_index(repo.root(), &config).unwrap();
        repo.write("a.rs", "fn changed() {}").remove("z.rs");
        symlink("a.rs", repo.path("z.rs")).unwrap();
        let recovered = live.ensure_index(repo.root(), &config).unwrap();
        assert_eq!(recovered.resolve("changed").count(), 1);
        assert!(!recovered.contains_file("z.rs"));
    }

    #[test]
    fn live_and_revision_indexes_follow_language_selection() {
        let mut repo = ael_testkit::TestRepo::new();
        repo.write("lib.rs", "fn run() {}")
            .write("app.py", "def run(): pass");
        let oid = repo.commit("mixed languages");
        let mut cache = GitRevCache::default();
        let all = ael_langs::builtins().config_from_ignore_patterns(&[]);
        let rust = rust_only();
        let mut live = LiveCache::default();
        for (config, python) in [(&all, true), (&rust, false), (&all, true)] {
            cache.ensure_index(repo.root(), &oid, config).unwrap();
            let revision = cache.index(&oid, config).unwrap();
            let current = live.ensure_index(repo.root(), config).unwrap();
            for index in [revision, current] {
                assert!(index.contains_file("lib.rs"));
                assert_eq!(index.contains_file("app.py"), python);
            }
            assert!(!live.refresh_index(repo.root(), config).unwrap());
        }
        assert_eq!(cache.entry_count(), 2);
        let tracked = all.with_track_assets(vec!["assets/**".into()]);
        assert!(live.refresh_index(repo.root(), &tracked).unwrap());
    }

    #[test]
    fn for_spec_hashes_symlinks_and_detects_add_retarget_and_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path();
        let ael_dir = repo_root.join(".ael");
        fs::create_dir_all(&ael_dir).unwrap();
        fs::write(ael_dir.join("system.k"), "# baseline\n").unwrap();

        let outside_a = repo_root.join("outside_a.k");
        let outside_b = repo_root.join("outside_b.k");
        fs::write(&outside_a, "# a\n").unwrap();
        fs::write(&outside_b, "# b\n").unwrap();

        let fp_clean = Fingerprint::for_spec(repo_root, &ael_dir).unwrap();

        let link_path = ael_dir.join("escape.k");
        symlink(&outside_a, &link_path).unwrap();
        let fp_link_a = Fingerprint::for_spec(repo_root, &ael_dir).unwrap();
        assert_ne!(fp_clean, fp_link_a, "a planted symlink must invalidate");

        fs::remove_file(&link_path).unwrap();
        symlink(&outside_b, &link_path).unwrap();
        let fp_link_b = Fingerprint::for_spec(repo_root, &ael_dir).unwrap();
        assert_ne!(fp_link_a, fp_link_b, "retargeting must invalidate");

        fs::remove_file(&link_path).unwrap();
        let fp_after_remove = Fingerprint::for_spec(repo_root, &ael_dir).unwrap();
        assert_eq!(
            fp_clean, fp_after_remove,
            "removal restores the fingerprint"
        );
    }

    #[test]
    fn git_rev_cache_evicts_least_recently_used_entry_at_capacity() {
        let mut repo = ael_testkit::TestRepo::new();
        repo.write("lib.rs", "fn run() {}");
        let oids: Vec<_> = (0..=MAX_CACHED_GIT_ENTRIES)
            .map(|i| repo.commit(&i.to_string()))
            .collect();
        let config = rust_only();
        let mut cache = GitRevCache::default();
        for oid in &oids[..MAX_CACHED_GIT_ENTRIES] {
            cache.ensure_index(repo.root(), oid, &config).unwrap();
        }
        cache.ensure_index(repo.root(), &oids[0], &config).unwrap();
        let mut cloned = cache.clone();
        cloned
            .ensure_workspace(repo.root(), oids.last().unwrap())
            .unwrap();
        assert_eq!(cloned.entry_count(), MAX_CACHED_GIT_ENTRIES);
        assert!(cloned.index(&oids[0], &config).is_some());
        assert!(cloned.index(&oids[1], &config).is_none());
        assert!(cache.index(&oids[1], &config).is_some());
    }
}
