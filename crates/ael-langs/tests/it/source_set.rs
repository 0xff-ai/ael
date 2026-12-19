use ael_ast::{ContentId, DirSource, ProbeStatus, RepoPath, SourceEntry, SourceSet};
use ael_langs::{LoweringCache, SymbolIndex};
use anyhow::Result;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct MemorySource {
    reads: AtomicUsize,
    id: Option<ContentId>,
    fail: bool,
}
impl SourceSet for MemorySource {
    fn entries(&self) -> Result<Vec<SourceEntry>> {
        Ok(vec![SourceEntry {
            path: RepoPath::new("app.ts"),
            content: self.id,
        }])
    }
    fn read(&self, _: &SourceEntry) -> Result<Vec<u8>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        anyhow::ensure!(!self.fail, "missing blob");
        Ok(b"import './missing';".to_vec())
    }
    fn probe(&self, _: &RepoPath) -> ProbeStatus {
        ProbeStatus::Unavailable
    }
    fn dir_exists(&self, _: &RepoPath) -> Result<bool> {
        Ok(false)
    }
}
fn build(source: &dyn SourceSet, cache: Option<&LoweringCache>) -> Result<SymbolIndex> {
    let config = ael_langs::builtins().config_from_ignore_patterns(&[]);
    SymbolIndex::build_from_source(source, &config, ael_langs::builtins(), cache)
}

#[test]
fn trusted_ids_skip_reads_and_bytes_share_lowerings() {
    let mut source = MemorySource::default();
    let cache = LoweringCache::default();
    let build_mem = |source: &MemorySource| build(source, Some(&cache)).unwrap();
    assert_eq!(
        build_mem(&source).probe("missing.ts"),
        ProbeStatus::Unavailable
    );
    source.id = Some(ContentId::from_oid_bytes(b"oid"));
    build_mem(&source);
    source.fail = true;
    build_mem(&source);
    assert_eq!(source.reads.load(Ordering::Relaxed), 2);
    assert_eq!(cache.lowering_count(), 1);
    source.id = Some(ContentId::from_bytes(b"oid"));
    assert!(build(&source, Some(&cache)).is_err());
}

#[test]
fn inconsistent_digests_cannot_seed_a_clean_index() {
    let source = MemorySource {
        id: Some(ContentId::from_bytes(b"different")),
        ..Default::default()
    };
    let cache = LoweringCache::default();
    for shared in [None, Some(&cache)] {
        assert!(build(&source, shared).is_err());
    }
    assert_eq!(cache.lowering_count(), 0);
}

#[cfg(unix)]
#[test]
fn reads_stay_relative_to_the_open_root() {
    let repo = crate::support::TestRepo::non_git();
    repo.write("dir/a", "inside").write("other/a", "outside");
    std::os::unix::fs::symlink("../other/a", repo.path("dir/link")).unwrap();
    let source = DirSource::new(&repo.path("dir"));
    let read = |path: &str| {
        source.read(&SourceEntry {
            path: RepoPath::new(path),
            content: None,
        })
    };
    std::os::unix::fs::symlink(repo.path("other"), repo.path("dir/out")).unwrap();
    let exists = |path: &str| source.dir_exists(&RepoPath::new(path));
    for path in ["out/a", "../a", "link"] {
        assert_eq!(source.probe(&RepoPath::new(path)), ProbeStatus::Unavailable);
        assert!(read(path).is_err());
    }
    for dir in ["out", "..", "link", &"x".repeat(512)] {
        assert!(exists(dir).is_err());
    }
    assert!(read("/a").is_err());
    assert!(!exists("missing").unwrap());
    assert!(!exists("a/b").unwrap());
    std::fs::rename(repo.path("dir"), repo.path("moved")).unwrap();
    std::os::unix::fs::symlink("other", repo.path("dir")).unwrap();
    assert_eq!(read("a").unwrap(), b"inside");
}

#[test]
fn eviction_counts_aliases_and_preserves_hot_keys() {
    let cache = LoweringCache::with_capacity(std::num::NonZeroUsize::new(2).unwrap());
    let source = MemorySource {
        id: Some(ContentId::from_oid_bytes(b"oid")),
        ..Default::default()
    };
    let build_source = |input: &dyn SourceSet| build(input, Some(&cache)).unwrap();
    build_source(&source);
    let repo = crate::support::TestRepo::non_git();
    let dir = DirSource::new(repo.root());
    for body in ["fn other() {}", "fn changed() {}"] {
        repo.write("other.rs", body);
        build_source(&dir);
        build_source(&source);
        assert_eq!(source.reads.load(Ordering::Relaxed), 1);
    }
    repo.write("other.rs", "fn other() {}");
    build_source(&dir);
    assert_eq!(cache.lowering_count(), 4);
    build_source(&MemorySource::default());
    assert_eq!(cache.lowering_count(), 5);
}

#[rstest::rstest]
#[case("a.ts", ProbeStatus::Enumerated)]
#[case("vendor/a.ts", ProbeStatus::ProbeOnly)]
fn probe_tracks_disk(#[case] file: &str, #[case] present: ProbeStatus) {
    let repo = crate::support::TestRepo::non_git();
    let source = DirSource::new(repo.root());
    let probe = || source.probe(&RepoPath::new(file));
    assert_eq!(probe(), ProbeStatus::Absent);
    repo.write(file, "");
    assert_eq!(probe(), present);
    repo.remove(file);
    assert_eq!(probe(), ProbeStatus::Absent);
}
