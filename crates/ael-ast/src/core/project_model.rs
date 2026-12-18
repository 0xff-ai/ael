//! Language-blind project-model trait, per-file memoized manifest store, and transitive reference closure.
use itertools::Itertools;

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet, VecDeque, btree_map::Entry};
use std::sync::{Arc, OnceLock};

use serde::Serialize;

use crate::RepoPath;
use crate::core::id::{LanguageId, ProjectModelId};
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
#[derive(Clone, Default)]
pub struct ManifestFiles(BTreeMap<RepoPath, Arc<ManifestCell>>);

struct ManifestCell {
    bytes: Arc<[u8]>,
    references: Vec<RepoPath>,
    parsed: OnceLock<Box<dyn Any + Send + Sync>>,
}

impl ManifestFiles {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&RepoPath, &[u8])> {
        self.0
            .iter()
            .map(|(path, cell)| (path, cell.bytes.as_ref()))
    }

    /// Memoize a per-file parse result `T` across clones until `path` is replaced or removed.
    pub fn get_or_parse_all<T: Send + Sync + 'static>(
        &self,
        parse: impl Fn(&RepoPath, &[u8]) -> T,
    ) -> impl Iterator<Item = (&RepoPath, &T)> {
        self.0.iter().map(move |(path, cell)| {
            let value = cell
                .parsed
                .get_or_init(|| Box::new(parse(path, &cell.bytes)));
            (path, value.downcast_ref().unwrap())
        })
    }
}

/// Pure, bytes-only ecosystem manifest reader with zero knowledge of concrete languages in `core/`.
pub trait ProjectModel: Send + Sync + 'static {
    type Loaded: serde::Serialize + Send + Sync + 'static;

    fn id(&self) -> ProjectModelId;

    /// Open wire string emitted in `BuildUnit.kind` (defaults to `self.id().as_str()`).
    fn build_unit_kind(&self) -> &'static str {
        self.id().as_str()
    }

    fn manifests(&self) -> &'static [ManifestPattern];

    /// Additional relative manifest/config files transitively referenced by `path`
    fn referenced_manifests(&self, _path: &RepoPath, _bytes: &[u8]) -> Vec<RepoPath> {
        Vec::new()
    }

    fn load(&self, input: &LoadInput<'_>) -> ModelLoad<Self::Loaded>;

    fn load_files(&self, files: &ManifestFiles) -> ModelLoad<Self::Loaded> {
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

/// Neutral container of registered [`ProjectModel`] slots, transitive referenced-manifest
/// tracking, and capability-scoped typed access.
#[derive(Default, Clone)]
pub struct ProjectModels {
    slots: BTreeMap<ProjectModelId, ModelSlot>,
    types: BTreeMap<TypeId, ProjectModelId>,
    // A referenced file can arrive before the primary that owns it.
    sources: ManifestSet,
}

impl ProjectModels {
    pub(crate) fn root_filenames(&self) -> BTreeSet<&'static str> {
        self.slots
            .values()
            .flat_map(|slot| slot.reader.patterns())
            .filter_map(|pattern| match *pattern {
                ManifestPattern::Exact(name) | ManifestPattern::RootExact(name) => Some(name),
                ManifestPattern::PrefixSuffix { .. } => None,
            })
            .collect()
    }

    pub(super) fn hash_schema(&self, h: &mut blake3::Hasher) {
        for (id, s) in &self.slots {
            h.update(format!("{id:?}{:?}", s.reader.patterns()).as_bytes());
        }
    }
    pub fn register<M: ProjectModel>(&mut self, model: M) {
        let id = model.id();
        let ty = TypeId::of::<M>();
        assert!(
            !self.contains(id) && !self.types.contains_key(&ty),
            "duplicate model {id}"
        );
        self.types.insert(ty, id);
        self.slots.insert(
            id,
            ModelSlot {
                reader: Arc::new(model),
                files: ManifestFiles::default(),
                wanted: BTreeSet::new(),
                loaded: OnceLock::new(),
            },
        );
    }

    /// Repeated registrations must agree on both model type and ID.
    pub fn register_shared<M: ProjectModel>(&mut self, model: M) {
        if let Some(id) = self.types.get(&TypeId::of::<M>()) {
            assert_eq!(*id, model.id());
        } else {
            self.register(model);
        }
    }

    pub fn matches_manifest(&self, path: &str) -> bool {
        self.slots.values().any(|slot| slot.primary(path))
    }

    pub fn contains(&self, id: ProjectModelId) -> bool {
        self.slots.contains_key(&id)
    }

    pub fn matches(&self, id: ProjectModelId, path: &str) -> bool {
        self.slots
            .get(&id)
            .is_some_and(|s| s.primary(path) || s.wanted.contains(path))
    }

    /// Compute the transitive closure of primary + `referenced_manifests` across `enabled` models
    /// over an arbitrary path/byte supplier, restricted to `in_repo_scope` paths.
    pub fn discover_closure<'a, E>(
        &self,
        enabled: &BTreeSet<ProjectModelId>,
        candidates: impl IntoIterator<Item = &'a RepoPath>,
        mut read_bytes: impl FnMut(&RepoPath) -> Result<Vec<u8>, E>,
    ) -> Result<BTreeMap<RepoPath, BTreeSet<ProjectModelId>>, E> {
        let paths: BTreeSet<_> = candidates.into_iter().collect();
        let mut result = BTreeMap::<RepoPath, BTreeSet<ProjectModelId>>::new();
        let mut cache = BTreeMap::new();
        for &id in enabled {
            let s = &self.slots[&id];
            let mut queue: VecDeque<_> = paths.iter().copied().filter(|p| s.primary(p)).collect();
            while let Some(p) = queue.pop_front() {
                if !result.entry(p.clone()).or_default().insert(id) {
                    continue;
                }
                let bytes = match cache.entry(p) {
                    Entry::Vacant(e) => e.insert(read_bytes(p)?),
                    Entry::Occupied(e) => e.into_mut(),
                };
                queue.extend(
                    s.reader
                        .references(p, bytes)
                        .iter()
                        .filter_map(|child| paths.get(child).copied()),
                );
            }
        }
        Ok(result)
    }

    pub fn insert_manifest(
        &mut self,
        enabled: &BTreeSet<ProjectModelId>,
        path: RepoPath,
        bytes: Arc<[u8]>,
    ) -> BTreeSet<ProjectModelId> {
        let mut changed = BTreeSet::new();
        self.sources.insert(path.clone(), bytes);
        for &id in enabled {
            let s = self.slots.get_mut(&id).unwrap();
            if !s.primary(&path) && !s.wanted.contains(&path) {
                continue;
            }
            let replacing = s.files.0.contains_key(&path);
            let mut queue = vec![path.clone()];
            while let Some(p) = queue.pop() {
                let Some(bytes) = self.sources.get(&p) else {
                    continue;
                };
                if s.files.0.get(&p).is_some_and(|cell| cell.bytes == *bytes) {
                    continue;
                }
                let refs = s.reader.references(&p, bytes);
                queue.extend_from_slice(&refs);
                s.wanted.extend(refs.iter().cloned());
                s.files.0.insert(
                    p,
                    Arc::new(ManifestCell {
                        bytes: bytes.clone(),
                        references: refs,
                        parsed: OnceLock::new(),
                    }),
                );
                changed.insert(id);
            }
            if changed.contains(&id) {
                s.loaded.take();
                if replacing {
                    s.prune();
                }
            }
        }
        changed
    }

    pub fn remove_manifest(
        &mut self,
        enabled: &BTreeSet<ProjectModelId>,
        path: &str,
    ) -> BTreeSet<ProjectModelId> {
        self.sources.remove(path);
        enabled
            .iter()
            .filter_map(|&id| {
                let slot = self.slots.get_mut(&id)?;
                slot.files.0.remove(path)?;
                slot.loaded.take();
                slot.prune();
                Some(id)
            })
            .collect()
    }

    pub fn fingerprint(&self, id: ProjectModelId) -> [u8; 32] {
        let s = &self.slots[&id];
        s.reader.digest(s.loaded())
    }

    fn enabled<'a>(
        &'a self,
        ids: &'a BTreeSet<ProjectModelId>,
    ) -> impl Iterator<Item = &'a ModelSlot> {
        ids.iter().map(|id| &self.slots[id])
    }

    pub fn project_name(&self, enabled: &BTreeSet<ProjectModelId>) -> Option<String> {
        self.enabled(enabled)
            .filter_map(|slot| slot.reader.name(slot.loaded()))
            .min_by_key(|c| c.priority)
            .map(|c| c.name)
    }

    pub fn build_units(
        &self,
        enabled: &BTreeSet<ProjectModelId>,
        has_production_descendant: impl Fn(&str) -> bool,
    ) -> Vec<CoreBuildUnit> {
        self.enabled(enabled)
            .flat_map(|slot| slot.reader.units(slot.loaded()))
            .filter(|u| u.inclusion == UnitInclusion::Always || has_production_descendant(&u.root))
            .collect()
    }

    pub fn scoped<'a>(
        &'a self,
        owner: LanguageId,
        allowed: &'static [ProjectModelId],
    ) -> ScopedModels<'a> {
        ScopedModels {
            models: self,
            owner,
            allowed,
        }
    }

    pub fn conventions_for<'a>(
        &'a self,
        enabled: &'a BTreeSet<ProjectModelId>,
    ) -> impl Iterator<Item = Conventions> + 'a {
        self.enabled(enabled)
            .map(|slot| slot.reader.conventions(slot.loaded()))
    }

    pub fn issues_for<'a>(
        &'a self,
        enabled: &'a BTreeSet<ProjectModelId>,
    ) -> impl Iterator<Item = &'a ManifestIssue> + 'a {
        self.enabled(enabled)
            .flat_map(|slot| slot.reader.issues(slot.loaded()))
    }

    pub fn same_state(&self, other: &Self, enabled: &BTreeSet<ProjectModelId>) -> bool {
        enabled
            .iter()
            .all(|&id| self.fingerprint(id) == other.fingerprint(id))
    }
}

/// Capability-checked model reader enforcing that a [`Language`] only reads models declared in `Language::models()`.
#[derive(Clone, Copy)]
pub struct ScopedModels<'a> {
    models: &'a ProjectModels,
    owner: LanguageId,
    allowed: &'static [ProjectModelId],
}

impl<'a> ScopedModels<'a> {
    pub fn get<M: ProjectModel>(&self) -> &'a ModelLoad<M::Loaded> {
        let id = self.models.types[&TypeId::of::<M>()];
        assert!(
            self.allowed.contains(&id),
            "{} accessed undeclared model {id}",
            self.owner
        );
        self.models.slots[&id].loaded().downcast_ref().unwrap()
    }
}

type Value = dyn Any + Send + Sync;
trait Reader: Send + Sync {
    fn patterns(&self) -> &'static [ManifestPattern];
    fn references(&self, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath>;
    fn read(&self, files: &ManifestFiles) -> Arc<Value>;
    fn digest(&self, v: &Value) -> [u8; 32];
    fn units(&self, v: &Value) -> Vec<CoreBuildUnit>;
    fn name(&self, v: &Value) -> Option<NameCandidate>;
    fn conventions(&self, v: &Value) -> Conventions;
    fn issues<'a>(&self, v: &'a Value) -> &'a [ManifestIssue];
}
impl<M: ProjectModel> Reader for M {
    fn patterns(&self) -> &'static [ManifestPattern] {
        self.manifests()
    }
    fn references(&self, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        self.referenced_manifests(path, bytes)
            .into_iter()
            .filter(|p| crate::paths::in_repo_scope(p))
            .collect()
    }
    fn read(&self, files: &ManifestFiles) -> Arc<Value> {
        Arc::new(self.load_files(files))
    }
    fn digest(&self, v: &Value) -> [u8; 32] {
        self.fingerprint(v.downcast_ref().unwrap())
    }
    fn units(&self, v: &Value) -> Vec<CoreBuildUnit> {
        self.build_units(v.downcast_ref().unwrap())
    }
    fn name(&self, v: &Value) -> Option<NameCandidate> {
        self.project_name(v.downcast_ref().unwrap())
    }
    fn conventions(&self, v: &Value) -> Conventions {
        ProjectModel::conventions(self, v.downcast_ref().unwrap())
    }
    fn issues<'a>(&self, v: &'a Value) -> &'a [ManifestIssue] {
        &v.downcast_ref::<ModelLoad<M::Loaded>>().unwrap().issues
    }
}

#[derive(Clone)]
struct ModelSlot {
    reader: Arc<dyn Reader>,
    files: ManifestFiles,
    wanted: BTreeSet<RepoPath>,
    loaded: OnceLock<Arc<Value>>,
}
impl ModelSlot {
    fn primary(&self, p: &str) -> bool {
        self.reader.patterns().iter().any(|pat| pat.matches(p))
    }
    fn loaded(&self) -> &Value {
        self.loaded
            .get_or_init(|| self.reader.read(&self.files))
            .as_ref()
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
