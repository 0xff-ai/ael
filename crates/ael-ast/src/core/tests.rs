use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::*;
use crate::RepoPath;
use crate::project_model::{LoadInput, ManifestPattern};

#[derive(Debug)]
struct Payload(bool);
impl ImportData for Payload {
    fn sort_key(&self) -> &str {
        "std"
    }
}
const ZIG: LanguageId = LanguageId::new("zig");
#[test]
fn value_keys_exclude_payload_state_and_matcher_addresses() {
    let import = |flag| ImportRef::simple(ZIG, "std").with_data(Payload(flag));
    assert_eq!(import(true), import(false));
    assert!(import(true).data::<Payload>().unwrap().0);
    let package = ExternalImport::new(ZIG, "std", |item, name| item.specifier() == name);
    assert_eq!(package, ExternalImport::new(ZIG, "std", |_, _| false));
    assert!(package.matches_declared("std"));
    assert!(!package.matches_declared("other"));
}
struct BuildZigModel;
const ID: ProjectModelId = ProjectModelId::new("build_zig");
impl ProjectModel for BuildZigModel {
    type Loaded = usize;
    fn id(&self) -> ProjectModelId {
        ID
    }
    fn manifests(&self) -> &'static [ManifestPattern] {
        &[ManifestPattern::Exact("build.zig.zon")]
    }
    fn referenced_manifests(&self, path: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        let dir = crate::dir_of(path.as_str());
        std::str::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|line| RepoPath::new(&crate::normalize_rel_path(dir, line).unwrap()))
            .collect()
    }
    fn load(&self, input: &LoadInput<'_>) -> ModelLoad<usize> {
        ModelLoad {
            data: input.manifests.len(),
            ..Default::default()
        }
    }
    fn fingerprint(&self, loaded: &ModelLoad<usize>) -> [u8; 32] {
        crate::StableDigest::serde(&loaded.data)
    }
}
#[test]
fn shared_cycles_require_a_reachable_root() {
    let mut builder = RegistryBuilder::new();
    builder.model(BuildZigModel);
    let registry = builder.build();
    let mut models = registry.project_models();
    let enabled = BTreeSet::from([ID]);
    let files = BTreeMap::from([
        (RepoPath::new("build.zig.zon"), "a\na"),
        (RepoPath::new("a"), "b"),
        (RepoPath::new("b"), "a"),
        (RepoPath::new("other"), "name=unused"),
    ]);
    let mut read = BTreeSet::new();
    let closure = models
        .discover_closure(&enabled, files.keys(), |path| {
            assert!(read.insert(path.clone()));
            Ok::<_, ()>(files[path].as_bytes().to_vec())
        })
        .unwrap();
    assert_eq!(read.len(), 3);
    assert_eq!(closure["b"], enabled);
    assert!(!read.contains("other"));
    for (path, owners) in closure {
        let bytes = Arc::from(files[&path].as_bytes());
        models.insert_manifest(&owners, path, bytes);
    }
    assert!(models.matches(ID, "b"));
    assert!(!registry.project_models().matches(ID, "b"));
    let mut shared = models.clone();
    let root = RepoPath::new("sub/build.zig.zon");
    shared.insert_manifest(&enabled, root.clone(), Arc::from(&b"../b"[..]));
    let snapshot = shared.clone();
    shared.remove_manifest(&enabled, "build.zig.zon");
    assert!(shared.matches(ID, "a"));
    shared.insert_manifest(&enabled, root, Arc::from([]));
    assert!(!shared.matches(ID, "b"));
    let count = |models: &ProjectModels| models.scoped(ZIG, &[ID]).get::<BuildZigModel>().data;
    assert_eq!(count(&snapshot), 4);
    assert_eq!(count(&shared), 1);

    assert_eq!(models.remove_manifest(&enabled, "a"), enabled);
    assert!(models.matches(ID, "a"));
    assert!(!models.matches(ID, "b"));
    assert_eq!(models.remove_manifest(&enabled, "build.zig.zon"), enabled);
    assert!(!models.matches(ID, "a"));
}
