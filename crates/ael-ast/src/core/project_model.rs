//! Typed project-model contract, per-file memoized manifest store, and transitive closure helpers.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet, VecDeque, btree_map::Entry};
use std::sync::{Arc, OnceLock};

use itertools::Itertools;
use serde::Serialize;

use crate::RepoPath;
use crate::core::id::ProjectModelId;
use crate::paths::in_repo_scope;

#[derive(Debug, Clone, Copy)]
pub enum ManifestPattern {
    Exact(&'static str),
    RootExact(&'static str),
    PrefixSuffix {
        prefix: &'static str,
        suffix: &'static str,
    },
}

impl ManifestPattern {
    pub fn matches(&self, repo_path: &str) -> bool {
        let name = repo_path.rsplit('/').next().unwrap();
        in_repo_scope(repo_path)
            && match *self {
                Self::Exact(n) => name == n,
                Self::RootExact(n) => repo_path == n,
                Self::PrefixSuffix { prefix, suffix } => {
                    name.starts_with(prefix) && name.ends_with(suffix)
                }
            }
    }
}

pub type ManifestSet = BTreeMap<RepoPath, Arc<[u8]>>;

pub struct LoadInput<'a> {
    pub manifests: &'a ManifestSet,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum ManifestStatus {
    Parsed,
    Rejected { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestIssue {
    pub path: RepoPath,
    pub operation: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conventions {
    pub test_globs: Vec<String>,
    pub ignored_globs: Vec<String>,
    /// Exact repository-relative directories, resolved against the declaring project.
    pub auto_ignore_dirs: Vec<String>,
}

/// Whether a discovered [`CoreBuildUnit`] always appears in scan output or requires indexed
/// production descendants under its directory root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitInclusion {
    Always,
    NeedsProductionSources,
}

impl UnitInclusion {
    #[must_use]
    pub const fn for_root(dir: &str) -> Self {
        if dir.is_empty() {
            Self::Always
        } else {
            Self::NeedsProductionSources
        }
    }
}

/// Neutral build unit emitted by a [`ProjectModel`] carrying its open wire `kind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoreBuildUnit {
    pub root: RepoPath,
    pub kind: &'static str,
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exports: Vec<String>,
    pub complete: bool,
    #[serde(skip)]
    pub inclusion: UnitInclusion,
}

/// Priority-ordered workspace name candidate inferred from root manifests during `ael init`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameCandidate {
    pub priority: u8,
    pub name: String,
}

#[derive(Debug, Default)]
pub struct ModelLoad<T> {
    pub data: T,
    pub statuses: BTreeMap<RepoPath, ManifestStatus>,
    pub issues: Vec<ManifestIssue>,
}

pub fn manifest_parts(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

pub fn manifest_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.into()
    } else {
        format!("{dir}/{name}")
    }
}

impl<T> ModelLoad<T> {
    pub fn load(
        input: &LoadInput<'_>,
        read: impl Fn(&mut T, &RepoPath, Result<&str, String>) -> Result<(), String>,
    ) -> Self
    where
        T: Default,
    {
        let mut loaded = Self::default();
        for (path, bytes) in input.manifests {
            let result = RepoPath::parse(path)
                .map_err(|e| e.to_string())
                .and_then(|_| {
                    let source =
                        std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                            .map_err(|e| e.to_string());
                    read(&mut loaded.data, path, source)
                });
            match result {
                Ok(()) => {
                    loaded.statuses.insert(path.clone(), ManifestStatus::Parsed);
                }
                Err(e) => loaded.reject(path.clone(), e),
            }
        }
        loaded
    }

    #[must_use]
    pub fn is_rejected(&self, dir: &str, name: &str) -> bool {
        let path = manifest_path(dir, name);
        matches!(
            self.statuses.get(path.as_str()),
            Some(ManifestStatus::Rejected { .. })
        )
    }

    #[must_use]
    pub fn has_issue_in_dir(&self, dir: &str) -> bool {
        self.issues.iter().any(|issue| {
            RepoPath::is_valid(&issue.path) && crate::paths::dir_of(&issue.path) == dir
        })
    }

    pub fn fingerprint(&self) -> [u8; 32]
    where
        T: serde::Serialize,
    {
        crate::StableDigest::serde(&(&self.data, &self.statuses))
    }

    pub fn reject(&mut self, path: RepoPath, reason: String) {
        self.issues.push(ManifestIssue {
            path: path.clone(),
            operation: "parse",
            message: reason.clone(),
        });
        self.statuses
            .insert(path, ManifestStatus::Rejected { reason });
    }
}

/// Per-file memoized manifest bytes + lazy typed parse cell, shared across cloned snapshots
/// until that specific path's bytes change.
pub struct ManifestFiles<T = ()>(BTreeMap<RepoPath, Arc<ManifestCell<T>>>);

impl<T> Clone for ManifestFiles<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for ManifestFiles<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

struct ManifestCell<T> {
    bytes: Arc<[u8]>,
    references: Vec<RepoPath>,
    parsed: OnceLock<T>,
}

impl<T> ManifestFiles<T> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&RepoPath, &[u8])> {
        self.0
            .iter()
            .map(|(path, cell)| (path, cell.bytes.as_ref()))
    }

    /// Memoize a per-file parse result `T` across clones until `path` is replaced or removed.
    pub fn get_or_parse_all(
        &self,
        parse: impl Fn(&RepoPath, &[u8]) -> T,
    ) -> impl Iterator<Item = (&RepoPath, &T)> {
        self.0.iter().map(move |(path, cell)| {
            let value = cell.parsed.get_or_init(|| parse(path, &cell.bytes));
            (path, value)
        })
    }
}

/// Pure, bytes-only ecosystem manifest reader with zero type erasure.
pub trait ProjectModel: Default + Clone + Send + Sync + 'static {
    type Loaded: serde::Serialize + Send + Sync + 'static;
    type FileCache: Send + Sync + 'static;

    fn id(&self) -> ProjectModelId;

    /// Open wire string emitted in `BuildUnit.kind` (defaults to `self.id().as_str()`).
    fn build_unit_kind(&self) -> &'static str {
        self.id().as_str()
    }

    fn manifests(&self) -> &'static [ManifestPattern];

    /// Additional relative manifest/config files transitively referenced by `path`.
    fn referenced_manifests(&self, _path: &RepoPath, _bytes: &[u8]) -> Vec<RepoPath> {
        Vec::new()
    }

    fn load(&self, input: &LoadInput<'_>) -> ModelLoad<Self::Loaded>;

    fn load_files(&self, files: &ManifestFiles<Self::FileCache>) -> ModelLoad<Self::Loaded> {
        let manifests = files
            .0
            .iter()
            .map(|(path, cell)| (path.clone(), cell.bytes.clone()))
            .collect();
        self.load(&LoadInput {
            manifests: &manifests,
        })
    }

    fn fingerprint(&self, loaded: &ModelLoad<Self::Loaded>) -> [u8; 32] {
        loaded.fingerprint()
    }

    fn build_units(&self, _loaded: &ModelLoad<Self::Loaded>) -> Vec<CoreBuildUnit> {
        Vec::new()
    }

    fn project_name(&self, _loaded: &ModelLoad<Self::Loaded>) -> Option<NameCandidate> {
        None
    }

    fn conventions(&self, _loaded: &ModelLoad<Self::Loaded>) -> Conventions {
        Conventions::default()
    }
}

/// Strongly typed, zero-erasure state slot for a single [`ProjectModel`].
pub struct ModelSlot<M: ProjectModel> {
    model: M,
    files: ManifestFiles<M::FileCache>,
    wanted: BTreeSet<RepoPath>,
    loaded: OnceLock<Arc<ModelLoad<M::Loaded>>>,
}

impl<M: ProjectModel> Clone for ModelSlot<M> {
    fn clone(&self) -> Self {
        Self {
            model: self.model.clone(),
            files: self.files.clone(),
            wanted: self.wanted.clone(),
            loaded: self.loaded.clone(),
        }
    }
}

impl<M: ProjectModel> Default for ModelSlot<M> {
    fn default() -> Self {
        Self::new(M::default())
    }
}

impl<M: ProjectModel> ModelSlot<M> {
    pub fn new(model: M) -> Self {
        Self {
            model,
            files: ManifestFiles::default(),
            wanted: BTreeSet::new(),
            loaded: OnceLock::new(),
        }
    }

    pub fn primary(&self, path: &str) -> bool {
        self.model.manifests().iter().any(|pat| pat.matches(path))
    }

    pub fn matches(&self, path: &str) -> bool {
        self.primary(path) || self.wanted.contains(path)
    }

    pub fn references(&self, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        self.model
            .referenced_manifests(path, bytes)
            .into_iter()
            .filter(|p| in_repo_scope(p))
            .collect()
    }

    pub fn loaded(&self) -> &ModelLoad<M::Loaded> {
        self.loaded
            .get_or_init(|| Arc::new(self.model.load_files(&self.files)))
            .as_ref()
    }

    pub fn insert_manifest(&mut self, sources: &ManifestSet, path: &RepoPath) -> bool {
        if !self.matches(path) {
            return false;
        }
        let replacing = self.files.0.contains_key(path);
        let mut changed = false;
        let mut queue = vec![path.clone()];
        while let Some(p) = queue.pop() {
            let Some(bytes) = sources.get(&p) else {
                continue;
            };
            if self
                .files
                .0
                .get(&p)
                .is_some_and(|cell| cell.bytes == *bytes)
            {
                continue;
            }
            let refs = self.references(&p, bytes);
            queue.extend_from_slice(&refs);
            self.wanted.extend(refs.iter().cloned());
            self.files.0.insert(
                p,
                Arc::new(ManifestCell {
                    bytes: bytes.clone(),
                    references: refs,
                    parsed: OnceLock::new(),
                }),
            );
            changed = true;
        }
        if changed {
            self.loaded.take();
            if replacing {
                self.prune();
            }
        }
        changed
    }

    pub fn remove_manifest(&mut self, path: &str) -> bool {
        if self.files.0.remove(path).is_none() {
            return false;
        }
        self.loaded.take();
        self.prune();
        true
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        self.model.fingerprint(self.loaded())
    }

    pub fn project_name(&self) -> Option<NameCandidate> {
        self.model.project_name(self.loaded())
    }

    pub fn build_units(&self) -> Vec<CoreBuildUnit> {
        self.model.build_units(self.loaded())
    }

    pub fn conventions(&self) -> Conventions {
        self.model.conventions(self.loaded())
    }

    pub fn issues(&self) -> &[ManifestIssue] {
        &self.loaded().issues
    }

    // Recompute reachability from roots so disconnected cycles cannot retain themselves.
    fn prune(&mut self) {
        let mut pending = self
            .files
            .0
            .keys()
            .filter(|p| self.primary(p))
            .cloned()
            .collect_vec();
        self.wanted.clear();
        while let Some(p) = pending.pop() {
            if self.wanted.insert(p.clone())
                && let Some(cell) = self.files.0.get(&p)
            {
                pending.extend_from_slice(&cell.references);
            }
        }
        self.files.0.retain(|p, _| self.wanted.contains(p));
    }
}

/// Heterogeneous container of registered [`ProjectModel`] slots, keyed by open ID and
/// looked up with compile-time type safety via [`Self::get`].
#[derive(Default)]
pub struct ModelStore {
    sources: ManifestSet,
    slots: BTreeMap<ProjectModelId, Box<dyn ModelOps>>,
    types: BTreeMap<TypeId, ProjectModelId>,
}

impl Clone for ModelStore {
    fn clone(&self) -> Self {
        Self {
            sources: self.sources.clone(),
            slots: self
                .slots
                .iter()
                .map(|(&id, slot)| (id, slot.clone_box()))
                .collect(),
            types: self.types.clone(),
        }
    }
}

impl ModelStore {
    pub fn register<M: ProjectModel>(&mut self, model: M) {
        let id = model.id();
        self.types.insert(TypeId::of::<M>(), id);
        self.slots.insert(id, Box::new(ModelSlot::new(model)));
    }

    pub fn get<M: ProjectModel>(&self) -> &ModelLoad<M::Loaded> {
        let id = self.types.get(&TypeId::of::<M>()).unwrap_or_else(|| {
            panic!(
                "project model `{}` is not registered",
                std::any::type_name::<M>()
            )
        });
        self.slots[id]
            .as_any()
            .downcast_ref::<ModelSlot<M>>()
            .expect("project model slot type mismatch")
            .loaded()
    }

    pub fn matches(&self, id: ProjectModelId, path: &str) -> bool {
        self.slots.get(&id).is_some_and(|slot| slot.matches(path))
    }

    pub fn references(&self, id: ProjectModelId, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        self.slots
            .get(&id)
            .map(|slot| slot.references(path, bytes))
            .unwrap_or_default()
    }

    pub fn insert_manifest(
        &mut self,
        owners: &BTreeSet<ProjectModelId>,
        path: RepoPath,
        bytes: Arc<[u8]>,
    ) -> BTreeSet<ProjectModelId> {
        self.sources.insert(path.clone(), bytes);
        let mut changed = BTreeSet::new();
        for &id in owners {
            if let Some(slot) = self.slots.get_mut(&id)
                && slot.insert_manifest(&self.sources, &path)
            {
                changed.insert(id);
            }
        }
        changed
    }

    pub fn remove_manifest(
        &mut self,
        owners: &BTreeSet<ProjectModelId>,
        path: &str,
    ) -> BTreeSet<ProjectModelId> {
        self.sources.remove(path);
        let mut changed = BTreeSet::new();
        for &id in owners {
            if let Some(slot) = self.slots.get_mut(&id)
                && slot.remove_manifest(path)
            {
                changed.insert(id);
            }
        }
        changed
    }

    pub fn fingerprint(&self, id: ProjectModelId) -> [u8; 32] {
        self.slots
            .get(&id)
            .map_or([0; 32], |slot| slot.fingerprint())
    }

    pub fn project_name(&self, enabled: &BTreeSet<ProjectModelId>) -> Option<String> {
        enabled
            .iter()
            .filter_map(|id| self.slots.get(id)?.project_name())
            .min_by_key(|c| c.priority)
            .map(|c| c.name)
    }

    pub fn build_units(&self, enabled: &BTreeSet<ProjectModelId>) -> Vec<CoreBuildUnit> {
        enabled
            .iter()
            .filter_map(|id| self.slots.get(id))
            .flat_map(|slot| slot.build_units())
            .collect()
    }

    pub fn conventions(&self, enabled: &BTreeSet<ProjectModelId>) -> Vec<Conventions> {
        enabled
            .iter()
            .filter_map(|id| self.slots.get(id).map(|slot| slot.conventions()))
            .collect()
    }

    pub fn issues<'a>(&'a self, enabled: &'a BTreeSet<ProjectModelId>) -> Vec<&'a ManifestIssue> {
        enabled
            .iter()
            .filter_map(|id| self.slots.get(id))
            .flat_map(|slot| slot.issues())
            .collect()
    }
}

trait ModelOps: Send + Sync {
    fn clone_box(&self) -> Box<dyn ModelOps>;
    fn as_any(&self) -> &dyn Any;
    fn matches(&self, path: &str) -> bool;
    fn references(&self, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath>;
    fn insert_manifest(&mut self, sources: &ManifestSet, path: &RepoPath) -> bool;
    fn remove_manifest(&mut self, path: &str) -> bool;
    fn fingerprint(&self) -> [u8; 32];
    fn project_name(&self) -> Option<NameCandidate>;
    fn build_units(&self) -> Vec<CoreBuildUnit>;
    fn conventions(&self) -> Conventions;
    fn issues(&self) -> &[ManifestIssue];
}

impl<M: ProjectModel> ModelOps for ModelSlot<M> {
    fn clone_box(&self) -> Box<dyn ModelOps> {
        Box::new(self.clone())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn matches(&self, path: &str) -> bool {
        ModelSlot::matches(self, path)
    }
    fn references(&self, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        ModelSlot::references(self, path, bytes)
    }
    fn insert_manifest(&mut self, sources: &ManifestSet, path: &RepoPath) -> bool {
        ModelSlot::insert_manifest(self, sources, path)
    }
    fn remove_manifest(&mut self, path: &str) -> bool {
        ModelSlot::remove_manifest(self, path)
    }
    fn fingerprint(&self) -> [u8; 32] {
        ModelSlot::fingerprint(self)
    }
    fn project_name(&self) -> Option<NameCandidate> {
        ModelSlot::project_name(self)
    }
    fn build_units(&self) -> Vec<CoreBuildUnit> {
        ModelSlot::build_units(self)
    }
    fn conventions(&self) -> Conventions {
        ModelSlot::conventions(self)
    }
    fn issues(&self) -> &[ManifestIssue] {
        ModelSlot::issues(self)
    }
}

/// Compute the transitive closure of primary + `referenced_manifests` across `enabled` models
/// over an arbitrary path/byte supplier, restricted to `in_repo_scope` paths.
pub fn discover_model_closure<'a, E>(
    enabled: &BTreeSet<ProjectModelId>,
    candidates: impl IntoIterator<Item = &'a RepoPath>,
    matches: impl Fn(ProjectModelId, &str) -> bool,
    references: impl Fn(ProjectModelId, &RepoPath, &[u8]) -> Vec<RepoPath>,
    mut read_bytes: impl FnMut(&RepoPath) -> Result<Vec<u8>, E>,
) -> Result<BTreeMap<RepoPath, BTreeSet<ProjectModelId>>, E> {
    let paths: BTreeSet<_> = candidates.into_iter().collect();
    let mut result = BTreeMap::<RepoPath, BTreeSet<ProjectModelId>>::new();
    let mut cache = BTreeMap::new();
    for &id in enabled {
        let mut queue: VecDeque<_> = paths
            .iter()
            .copied()
            .filter(|p| matches(id, p.as_str()))
            .collect();
        while let Some(p) = queue.pop_front() {
            if !result.entry(p.clone()).or_default().insert(id) {
                continue;
            }
            let bytes = match cache.entry(p) {
                Entry::Vacant(e) => e.insert(read_bytes(p)?),
                Entry::Occupied(e) => e.into_mut(),
            };
            queue.extend(
                references(id, p, bytes)
                    .iter()
                    .filter_map(|child| paths.get(child).copied()),
            );
        }
    }
    Ok(result)
}
