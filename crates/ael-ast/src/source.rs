//! Snapshot inputs and reusable, configuration-independent language lowerings.
use crate::{
    LanguageId, ProbeStatus, RepoFiles, RepoPath,
    core::{ErasedParse, Registry},
    paths::in_repo_scope,
};
use anyhow::{Result, ensure};
#[cfg(target_os = "linux")]
use rustix::{
    fs::{FileType, Mode, OFlags, ResolveFlags, fstat, openat2},
    io::Errno,
};
use std::io::ErrorKind::{NotADirectory, NotFound};

use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// The high bit distinguishes opaque Git identities from verifiable byte digests.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ContentId([u8; 32]);
impl ContentId {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self::from_hash(blake3::hash(bytes))
    }
    fn from_hash(hash: blake3::Hash) -> Self {
        let mut digest = *hash.as_bytes();
        digest[0] &= 0x7f;
        Self(digest)
    }

    pub fn from_oid_bytes(oid: &[u8]) -> Self {
        let mut digest = blake3::derive_key("ael Git blob OID v1", oid);
        digest[0] |= 0x80;
        Self(digest)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceEntry {
    pub path: RepoPath,
    /// Only immutable sources may promise an identity before reading the bytes.
    pub content: Option<ContentId>,
}

impl SourceEntry {
    /// Byte digests are checked here. An object-backed source must verify the
    /// object itself because the index does not know its hash algorithm.
    pub(crate) fn read_verified(&self, source: &dyn SourceSet) -> Result<Vec<u8>> {
        let bytes = source.read(self)?;
        if let Some(id) = self.content
            && id.0[0] & 0x80 == 0
        {
            ensure!(
                id == ContentId::from_bytes(&bytes),
                "content mismatch for {}",
                self.path
            );
        }
        Ok(bytes)
    }
}

/// One generation of a repository. Only an immutable entry can skip a read.
/// Object-backed implementations must verify their object IDs on read.
pub trait SourceSet: Sync {
    /// Sorted, unique normalized paths in repository scope, including assets.
    fn entries(&self) -> Result<Vec<SourceEntry>>;
    fn read(&self, entry: &SourceEntry) -> Result<Vec<u8>>;
    fn probe(&self, path: &RepoPath) -> ProbeStatus;
    fn dir_exists(&self, path: &RepoPath) -> Result<bool>;
    fn workspace_root(&self) -> Option<PathBuf> {
        None
    }

    fn repo_files(&self) -> Result<RepoFiles> {
        Ok(RepoFiles::from_paths(
            self.entries()?.into_iter().map(|e| e.path.to_string()),
        ))
    }
}

/// Filesystem-only enumeration. No Git metadata or ignore rules are consulted.
pub struct DirSource {
    root: PathBuf,
    directory: std::io::Result<cap_std::fs::Dir>,
    registry: Option<&'static Registry>,
}

#[derive(PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Link,
    Other,
}

const MAX_SOURCE_FILE_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(windows)]
fn is_reparse_point(metadata: &cap_std::fs::Metadata) -> bool {
    use cap_std::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

impl DirSource {
    pub fn new(root: &Path) -> Self {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        Self {
            directory: cap_std::fs::Dir::open_ambient_dir(&root, cap_std::ambient_authority()),
            root,
            registry: None,
        }
    }

    pub fn with_registry(root: &Path, registry: &'static Registry) -> Self {
        Self {
            registry: Some(registry),
            ..Self::new(root)
        }
    }

    /// Test a candidate from an external inventory, omitting links and deleted files.
    /// Metadata errors must not be interpreted as deletions.
    pub fn is_regular_file(&self, path: &RepoPath) -> Result<bool> {
        Ok(self.kind(path)? == Some(Kind::File))
    }

    fn kind(&self, path: &RepoPath) -> Result<Option<Kind>> {
        RepoPath::parse(path)?;
        match self.inspect(Path::new(path.as_str())) {
            Ok(kind) => Ok(Some(kind)),
            Err(error) if matches!(error.kind(), NotFound | NotADirectory) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn dir(&self) -> std::io::Result<&cap_std::fs::Dir> {
        self.directory
            .as_ref()
            .map_err(|e| std::io::Error::new(e.kind(), e.to_string()))
    }

    #[cfg(target_os = "linux")]
    fn open_beneath(&self, path: &Path, flags: OFlags) -> std::io::Result<Option<std::fs::File>> {
        match openat2(
            self.dir()?,
            path,
            flags | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
        ) {
            Ok(fd) => Ok(Some(fd.into())),
            Err(Errno::NOSYS) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    fn open_source(&self, path: &RepoPath) -> Result<std::fs::File> {
        RepoPath::parse(path)?;
        let name = Path::new(path.as_str());
        // A FIFO swapped in after inventory must not block the metadata check.
        #[cfg(target_os = "linux")]
        if let Some(file) = self.open_beneath(name, OFlags::RDONLY | OFlags::NONBLOCK)? {
            return Ok(file);
        }
        ensure!(
            self.inspect(name)? == Kind::File,
            "not a regular file: {path}"
        );
        Ok(self.dir()?.open(name)?.into_std())
    }

    fn inspect(&self, path: &Path) -> std::io::Result<Kind> {
        #[cfg(target_os = "linux")]
        match self.open_beneath(path, OFlags::PATH) {
            Ok(Some(file)) => {
                return Ok(match FileType::from_raw_mode(fstat(&file)?.st_mode) {
                    FileType::RegularFile => Kind::File,
                    FileType::Directory => Kind::Directory,
                    FileType::Symlink => Kind::Link,
                    _ => Kind::Other,
                });
            }
            Err(err) if err.raw_os_error() == Some(Errno::LOOP.raw_os_error()) => {
                return Ok(Kind::Link);
            }
            Err(err) => return Err(err),
            Ok(None) => {}
        }

        let dir = self.dir()?;
        let mut prefix = PathBuf::new();
        let mut kind = Kind::Other;
        for component in path.components() {
            prefix.push(component);
            let meta = dir.symlink_metadata(&prefix)?;
            #[cfg(windows)]
            if is_reparse_point(&meta) {
                return Ok(Kind::Link);
            }
            if meta.is_symlink() {
                return Ok(Kind::Link);
            }
            kind = if meta.is_file() {
                Kind::File
            } else if meta.is_dir() {
                Kind::Directory
            } else {
                Kind::Other
            };
        }
        Ok(kind)
    }
}

impl SourceSet for DirSource {
    fn entries(&self) -> Result<Vec<SourceEntry>> {
        let dir = self.dir()?;
        let mut pending = vec![PathBuf::new()];
        let mut entries = Vec::new();
        while let Some(base) = pending.pop() {
            let children = if base.as_os_str().is_empty() {
                dir.entries()?
            } else {
                dir.read_dir(&base)?
            };
            for entry in children {
                let entry = entry?;
                let kind = entry.file_type()?;
                if !kind.is_file() && !kind.is_dir() {
                    continue;
                }
                #[cfg(windows)]
                if is_reparse_point(&entry.metadata()?) {
                    continue;
                }
                let name = entry.file_name();
                if name
                    .to_str()
                    .is_some_and(|s| crate::EXCLUDED_DIRS.contains(&s))
                {
                    continue;
                }
                let path = base.join(name);
                if kind.is_dir() {
                    pending.push(path);
                    continue;
                }
                let bytes = path.as_os_str().as_encoded_bytes();
                #[cfg(windows)]
                let bytes = &bytes
                    .iter()
                    .map(|&b| if b == b'\\' { b'/' } else { b })
                    .collect::<Vec<_>>();
                let entry_path = match self.registry {
                    Some(reg) => RepoPath::inventory_entry_in(bytes, reg)?,
                    None => std::str::from_utf8(bytes)
                        .ok()
                        .and_then(|s| RepoPath::parse(s).ok()),
                };
                if let Some(path) = entry_path {
                    entries.push(SourceEntry {
                        path,
                        content: None,
                    });
                }
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }

    fn read(&self, entry: &SourceEntry) -> Result<Vec<u8>> {
        use std::io::Read;
        let path = &entry.path;
        let file = self.open_source(path)?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), "not a regular file: {path}");
        let limit = MAX_SOURCE_FILE_BYTES;
        ensure!(metadata.len() <= limit, "source too large: {path}");
        let mut bytes = Vec::with_capacity(
            usize::try_from(metadata.len())
                .unwrap_or(0)
                .saturating_add(1),
        );
        file.take(limit + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= limit, "source too large: {path}");
        Ok(bytes)
    }

    fn probe(&self, path: &RepoPath) -> ProbeStatus {
        match self.kind(path) {
            Ok(Some(Kind::File)) if in_repo_scope(path) => ProbeStatus::Enumerated,
            Ok(Some(Kind::File)) => ProbeStatus::ProbeOnly,
            Ok(Some(Kind::Link)) | Err(_) => ProbeStatus::Unavailable,
            Ok(_) => ProbeStatus::Absent,
        }
    }

    fn dir_exists(&self, path: &RepoPath) -> Result<bool> {
        let kind = self.kind(path)?;
        ensure!(
            kind != Some(Kind::Link),
            "symlink in source directory {path}"
        );
        Ok(kind == Some(Kind::Directory))
    }

    fn workspace_root(&self) -> Option<PathBuf> {
        Some(self.root.clone())
    }
}

#[derive(PartialEq, Eq, Hash)]
struct LoweringCacheKey {
    registry: usize,
    language: LanguageId,
    path: RepoPath,
    content: ContentId,
}

pub struct LoweringCache {
    values: Mutex<clru::CLruCache<LoweringCacheKey, ErasedParse>>,
    lowerings: AtomicUsize,
}

impl std::fmt::Debug for LoweringCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoweringCache")
            .field("lowerings", &self.lowering_count())
            .finish_non_exhaustive()
    }
}

impl Default for LoweringCache {
    fn default() -> Self {
        Self::with_capacity(NonZeroUsize::new(8192).unwrap())
    }
}

impl LoweringCache {
    /// Capacity counts keys, including both byte digests and Git aliases.
    pub fn with_capacity(capacity: NonZeroUsize) -> Self {
        Self {
            values: Mutex::new(clru::CLruCache::new(capacity)),
            lowerings: AtomicUsize::default(),
        }
    }

    pub fn lowering_count(&self) -> usize {
        self.lowerings.load(Ordering::Relaxed)
    }

    pub(crate) fn lower<B: AsRef<[u8]>>(
        &self,
        registry: &'static Registry,
        path: &RepoPath,
        id: Option<ContentId>,
        read: impl FnOnce() -> Result<B>,
    ) -> Result<Option<ErasedParse>> {
        let Some(meta) = registry.language_for_path(path.as_ref()) else {
            return Ok(None);
        };
        let language = meta.id;
        let key = |content| LoweringCacheKey {
            registry: std::ptr::from_ref(registry) as usize,
            language,
            path: path.clone(),
            content,
        };
        // Each cached value retains its registry identity, preventing address reuse.
        let lookup = |content| self.values.lock().unwrap().get(&key(content)).cloned();
        if let Some(hit) = id.and_then(lookup) {
            return Ok(Some(hit));
        }
        let bytes = read()?;
        let bytes = bytes.as_ref();
        let hash = blake3::hash(bytes);
        let digest = ContentId::from_hash(hash);
        let lowered = if let Some(hit) = lookup(digest) {
            hit
        } else {
            let value = registry.parse(language, path, bytes);
            self.lowerings.fetch_add(1, Ordering::Relaxed);
            self.values.lock().unwrap().put(key(digest), value.clone());
            value
        };
        if let Some(id) = id.filter(|id| *id != digest) {
            self.values.lock().unwrap().put(key(id), lowered.clone());
        }
        Ok(Some(lowered))
    }
}
