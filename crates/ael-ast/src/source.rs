//! Snapshot inputs and reusable, configuration-independent language lowerings.
use crate::{
    LanguageId, ProbeStatus, RepoFiles, RepoPath,
    core::{Catalog, CatalogSchema, ParsedFile, Registry},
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
    hash::{Hash, Hasher},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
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
    schema: Option<CatalogSchema>,
}

#[derive(PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Link,
    Other,
}

/// Result of probing and optionally preloading an external-inventory candidate in a single open.
pub enum RegularFileProbe {
    /// Absent, symlink, directory, or non-regular file (omitted from inventory).
    Omitted,
    /// Regular file present on disk, but bytes were not preloaded (e.g. exceeds size limit,
    /// permission denied, or non-Linux platform); retain in inventory so normal reads surface
    /// the exact error or content.
    PresentUnloaded,
    /// Regular file present on disk with its exact contents.
    Present(Vec<u8>),
}

const MAX_SOURCE_FILE_BYTES: u64 = 64 * 1024 * 1024;

fn read_regular_file_bytes(
    file: &mut std::fs::File,
    path: &RepoPath,
    size: u64,
) -> Result<Vec<u8>> {
    use std::io::Read;
    let limit = MAX_SOURCE_FILE_BYTES;
    ensure!(size <= limit, "source too large: {path}");
    let expected = usize::try_from(size).unwrap_or(0);
    // Ask for `expected + 1` bytes so an unchanged regular file completes in a single `read()`
    // syscall without a second EOF probe.
    let mut bytes = vec![0u8; expected.saturating_add(1)];
    let mut total = 0usize;
    loop {
        match file.read(&mut bytes[total..]) {
            Ok(0) => {
                bytes.truncate(total);
                return Ok(bytes);
            }
            Ok(n) => {
                total += n;
                if total == expected && expected > 0 {
                    bytes.truncate(total);
                    return Ok(bytes);
                }
                if total == bytes.len() {
                    let remaining_limit = (limit + 1).saturating_sub(total as u64);
                    file.take(remaining_limit).read_to_end(&mut bytes)?;
                    ensure!(bytes.len() as u64 <= limit, "source too large: {path}");
                    return Ok(bytes);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        }
    }
}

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
            schema: None,
        }
    }

    pub fn with_schema(root: &Path, schema: CatalogSchema) -> Self {
        Self {
            schema: Some(schema),
            ..Self::new(root)
        }
    }

    /// Test a candidate from an external inventory, omitting links and deleted files.
    /// Metadata errors must not be interpreted as deletions.
    pub fn is_regular_file(&self, path: &RepoPath) -> Result<bool> {
        Ok(self.kind(path)? == Some(Kind::File))
    }

    pub fn read_regular_file(&self, file: &str) -> Result<Option<Vec<u8>>> {
        let path = RepoPath::parse(file)?;
        if !self.is_regular_file(&path)? {
            return Ok(None);
        }
        self.read(&SourceEntry {
            path,
            content: None,
        })
        .map(Some)
    }

    /// Test a candidate and preload its bytes in one confined open when possible.
    /// Preserves exact omission and error semantics of `is_regular_file` + `read`.
    pub fn probe_and_read_regular_file(&self, path: &RepoPath) -> Result<RegularFileProbe> {
        RepoPath::parse(path)?;
        #[cfg(target_os = "linux")]
        {
            let name = Path::new(path.as_str());
            match self.open_beneath(name, OFlags::RDONLY | OFlags::NONBLOCK) {
                Ok(Some(mut file)) => {
                    let metadata = file.metadata()?;
                    if !metadata.is_file() {
                        return Ok(RegularFileProbe::Omitted);
                    }
                    let size = metadata.len();
                    if size > MAX_SOURCE_FILE_BYTES {
                        return Ok(RegularFileProbe::PresentUnloaded);
                    }
                    let bytes = read_regular_file_bytes(&mut file, path, size)?;
                    return Ok(RegularFileProbe::Present(bytes));
                }
                Err(err)
                    if matches!(err.kind(), NotFound | NotADirectory)
                        || err.raw_os_error() == Some(Errno::LOOP.raw_os_error()) =>
                {
                    return Ok(RegularFileProbe::Omitted);
                }
                Err(_) | Ok(None) => {
                    // Fall back to `O_PATH` / stat inspection so unreadable regular files stay in
                    // the inventory (letting `read()` emit the exact error), sockets/devices are
                    // omitted, and unexpected parent-directory errors propagate unchanged.
                }
            }
        }
        Ok(if self.is_regular_file(path)? {
            RegularFileProbe::PresentUnloaded
        } else {
            RegularFileProbe::Omitted
        })
    }

    /// Verify that `path` is still a confined regular file with exact bytes `expected`,
    /// reusing a thread-local buffer to avoid per-file heap allocations and extra EOF reads.
    pub fn verify_unchanged(&self, path: &RepoPath, expected: &[u8]) -> bool {
        use std::cell::RefCell;
        use std::io::Read;

        thread_local! {
            static VERIFY_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        }

        let Ok(mut file) = self.open_source(path) else {
            return false;
        };
        let Ok(metadata) = file.metadata() else {
            return false;
        };
        let expected_len = expected.len();
        if !metadata.is_file() || metadata.len() != expected_len as u64 {
            return false;
        }
        VERIFY_BUF.with(|cell| {
            let mut buf = cell.borrow_mut();
            let need = expected_len.saturating_add(1);
            if buf.len() < need {
                buf.resize(need, 0);
            }
            let slice = &mut buf[..need];
            let mut total = 0usize;
            let matched = loop {
                match file.read(&mut slice[total..]) {
                    Ok(0) => break total == expected_len && &slice[..total] == expected,
                    Ok(n) => {
                        total += n;
                        if total > expected_len {
                            break false;
                        }
                        if total == expected_len && expected_len > 0 {
                            break &slice[..expected_len] == expected;
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break false,
                }
            };
            if buf.capacity() > 1024 * 1024 {
                buf.clear();
                buf.shrink_to(256 * 1024);
            }
            matched
        })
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
                let entry_path = match &self.schema {
                    Some(schema) => RepoPath::inventory_entry_in(bytes, schema)?,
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
        let path = &entry.path;
        let mut file = self.open_source(path)?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), "not a regular file: {path}");
        read_regular_file_bytes(&mut file, path, metadata.len())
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

const LOWERING_CACHE_SHARDS: usize = 64;

#[derive(PartialEq, Eq, Hash)]
struct LoweringCacheKey {
    registry: usize,
    language: LanguageId,
    path: RepoPath,
    content: ContentId,
}

type LoweringShard<F> = parking_lot::Mutex<clru::CLruCache<LoweringCacheKey, ParsedFile<F>>>;

pub struct LoweringCache<C: Catalog> {
    shards: Box<[LoweringShard<C::FileData>]>,
    lowerings: AtomicUsize,
}

impl<C: Catalog> std::fmt::Debug for LoweringCache<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoweringCache")
            .field("lowerings", &self.lowering_count())
            .finish_non_exhaustive()
    }
}

impl<C: Catalog> Default for LoweringCache<C> {
    fn default() -> Self {
        Self::with_capacity(const { NonZeroUsize::new(8192).unwrap() })
    }
}

impl<C: Catalog> LoweringCache<C> {
    /// Capacity counts keys, including both byte digests and Git aliases.
    pub fn with_capacity(capacity: NonZeroUsize) -> Self {
        let shard_count = if capacity.get() >= LOWERING_CACHE_SHARDS * 4 {
            LOWERING_CACHE_SHARDS
        } else {
            1
        };
        let per_shard = NonZeroUsize::new(capacity.get().div_ceil(shard_count)).unwrap();
        let shards = (0..shard_count)
            .map(|_| parking_lot::Mutex::new(clru::CLruCache::new(per_shard)))
            .collect();
        Self {
            shards,
            lowerings: AtomicUsize::default(),
        }
    }

    pub fn lowering_count(&self) -> usize {
        self.lowerings.load(Ordering::Relaxed)
    }

    fn shard_for(
        &self,
        key: &LoweringCacheKey,
    ) -> &parking_lot::Mutex<clru::CLruCache<LoweringCacheKey, ParsedFile<C::FileData>>> {
        let mut hasher = rustc_hash::FxHasher::default();
        key.hash(&mut hasher);
        &self.shards[(hasher.finish() as usize) % self.shards.len()]
    }

    fn get(&self, key: &LoweringCacheKey) -> Option<ParsedFile<C::FileData>> {
        self.shard_for(key).lock().get(key).cloned()
    }

    fn put(&self, key: LoweringCacheKey, value: ParsedFile<C::FileData>) {
        let mut guard = self.shard_for(&key).lock();
        guard.put(key, value);
    }

    pub(crate) fn lower<B: AsRef<[u8]>>(
        &self,
        registry: &'static Registry<C>,
        path: &RepoPath,
        id: Option<ContentId>,
        read: impl FnOnce() -> Result<B>,
    ) -> Result<Option<ParsedFile<C::FileData>>> {
        let Some(meta) = registry.language_for_path(path.as_ref()) else {
            return Ok(None);
        };
        let language = meta.id;
        let make_key = |content| LoweringCacheKey {
            registry: std::ptr::from_ref(registry) as usize,
            language,
            path: path.clone(),
            content,
        };
        // Each cached value retains its registry identity, preventing address reuse.
        if let Some(id) = id
            && let Some(hit) = self.get(&make_key(id))
        {
            return Ok(Some(hit));
        }
        let bytes = read()?;
        let bytes = bytes.as_ref();
        let hash = blake3::hash(bytes);
        let digest = ContentId::from_hash(hash);
        let digest_key = make_key(digest);
        let lowered = if let Some(hit) = self.get(&digest_key) {
            hit
        } else {
            let value = registry.parse(language, path, bytes);
            self.lowerings.fetch_add(1, Ordering::Relaxed);
            self.put(digest_key, value.clone());
            value
        };
        if let Some(id) = id.filter(|id| *id != digest) {
            self.put(make_key(id), lowered.clone());
        }
        Ok(Some(lowered))
    }
}
