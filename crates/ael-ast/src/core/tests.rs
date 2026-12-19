use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::*;
use crate::RepoPath;
use crate::project_model::{LoadInput, ManifestPattern, ManifestSet};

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

#[derive(Clone, Default)]
struct BuildZigModel;
const ID: ProjectModelId = ProjectModelId::new("build_zig");
impl ProjectModel for BuildZigModel {
    type Loaded = usize;
    type FileCache = ();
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
    let mut slot = ModelSlot::new(BuildZigModel);
    let mut sources = ManifestSet::new();
    let enabled = BTreeSet::from([ID]);
    let files = BTreeMap::from([
        (RepoPath::new("build.zig.zon"), "a\na"),
        (RepoPath::new("a"), "b"),
        (RepoPath::new("b"), "a"),
        (RepoPath::new("other"), "name=unused"),
    ]);
    let mut read = BTreeSet::new();
    let closure = discover_model_closure(
        &enabled,
        files.keys(),
        |_, path| slot.matches(path),
        |_, path, bytes| slot.references(path, bytes),
        |path| {
            assert!(read.insert(path.clone()));
            Ok::<_, ()>(files[path].as_bytes().to_vec())
        },
    )
    .unwrap();
    assert_eq!(read.len(), 3);
    assert_eq!(closure["b"], enabled);
    assert!(!read.contains("other"));
    for (path, owners) in closure {
        assert_eq!(owners, enabled);
        sources.insert(path.clone(), Arc::from(files[&path].as_bytes()));
        slot.insert_manifest(&sources, &path);
    }
    assert!(slot.matches("b"));
    assert!(!ModelSlot::new(BuildZigModel).matches("b"));
    let mut shared = slot.clone();
    let mut shared_sources = sources.clone();
    let root = RepoPath::new("sub/build.zig.zon");
    shared_sources.insert(root.clone(), Arc::from(&b"../b"[..]));
    shared.insert_manifest(&shared_sources, &root);
    let snapshot = shared.clone();
    shared_sources.remove("build.zig.zon");
    shared.remove_manifest("build.zig.zon");
    assert!(shared.matches("a"));
    shared_sources.insert(root.clone(), Arc::from([]));
    shared.insert_manifest(&shared_sources, &root);
    assert!(!shared.matches("b"));
    assert_eq!(snapshot.loaded().data, 4);
    assert_eq!(shared.loaded().data, 1);

    assert!(slot.remove_manifest("a"));
    assert!(slot.matches("a"));
    assert!(!slot.matches("b"));
    assert!(slot.remove_manifest("build.zig.zon"));
    assert!(!slot.matches("a"));
}
