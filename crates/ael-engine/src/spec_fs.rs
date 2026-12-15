//! Directory-fd contained `.ael/` specification, pinfile, and repo-local file operations.
//!
//! Callers construct a [`SpecDir`] rooted at the repository directory and a validated [`SpecPath`]
//! before calling [`SpecDir::write_k`] or [`SpecDir::delete_k`]. On Unix, every path component
//! under `.ael/` is traversed using `openat` + `O_NOFOLLOW` and `statat` + `SYMLINK_NOFOLLOW`,
//! writing through an exclusive temp file and atomic `renameat` to prevent symlink escapes and
//! TOCTOU races.

use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use ael_model::Pinfile;
use anyhow::{Context, Result, ensure};
use derive_more::Display;
use serde::Serialize;
use serde_with::DeserializeFromStr;

use crate::error::{EngineError, EngineResult};

/// Repository-relative path to the structural pinfile.
pub const PINS_REL_PATH: &str = ".ael/ael.pins";

/// Repository-relative path to the legacy 0.2.0 lockfile.
pub const LEGACY_PINS_REL_PATH: &str = ".ael/ael.lock";

/// Pinfile filename inside `.ael/`.
pub(crate) const PINS_FILENAME: &str = "ael.pins";

/// Legacy 0.2.0 lockfile filename inside `.ael/`.
pub(crate) const LEGACY_PINS_FILENAME: &str = "ael.lock";

/// `.ael/ael.lock` exists without `.ael/ael.pins`: the 0.2.0 lockfile has not been migrated.
#[derive(Debug, thiserror::Error)]
#[error(
    "legacy `{LEGACY_PINS_REL_PATH}` found without `{PINS_REL_PATH}`; run `git mv {LEGACY_PINS_REL_PATH} {PINS_REL_PATH}` (the format is compatible; do not run `ael pin` before renaming)"
)]
pub(crate) struct UnmigratedLegacyLock;

/// Validated `.ael/`-relative `.k` specification path guaranteed free of traversal,
/// absolute roots, and `.gen`/`.git` components.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Display, Serialize, DeserializeFromStr,
)]
#[display("{rel_path}")]
#[serde(transparent)]
pub struct SpecPath {
    rel_path: String,
    #[serde(skip)]
    segments: Vec<String>,
}

impl SpecPath {
    /// Parse and validate a path relative to `.ael/` targeting a `.k` specification file.
    ///
    /// # Errors
    /// Returns [`EngineError::InvalidInput`] if `rel_path` is empty, absolute, contains `..`,
    /// references `.gen` or `.git`, ends with a path separator, or does not have the `.k`
    /// extension.
    pub fn parse(rel_path: &str) -> EngineResult<Self> {
        let trimmed = rel_path.trim();
        if trimmed.is_empty() {
            return Err(EngineError::InvalidInput(
                "rel_path must be non-empty".to_string(),
            ));
        }
        if trimmed.ends_with('/') || trimmed.ends_with('\\') {
            return Err(EngineError::InvalidInput(format!(
                "spec tools may only modify `.k` files under `.ael/`, got `{rel_path}`"
            )));
        }
        let rel = Path::new(trimmed);
        if rel.is_absolute() {
            return Err(EngineError::InvalidInput(
                "rel_path must be relative to `.ael/`".to_string(),
            ));
        }

        let mut segments = Vec::new();
        for comp in rel.components() {
            match comp {
                Component::Normal(part) => {
                    let Some(name) = part.to_str() else {
                        return Err(EngineError::InvalidInput(format!(
                            "invalid UTF-8 path component in `{rel_path}`"
                        )));
                    };
                    if name == ".gen" || name == ".git" {
                        return Err(EngineError::InvalidInput(format!(
                            "cannot modify generated or metadata directory `{name}`"
                        )));
                    }
                    segments.push(name.to_string());
                }
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(EngineError::InvalidInput(format!(
                        "path traversal outside `.ael/` is forbidden: `{rel_path}`"
                    )));
                }
            }
        }

        let Some(file_name) = segments.last() else {
            return Err(EngineError::InvalidInput(format!(
                "rel_path must point to a `.k` file, got `{rel_path}`"
            )));
        };
        if Path::new(file_name).extension().and_then(|e| e.to_str()) != Some("k") {
            return Err(EngineError::InvalidInput(format!(
                "spec tools may only modify `.k` files under `.ael/`, got `{rel_path}`"
            )));
        }

        let normalized = segments.join("/");
        Ok(Self {
            rel_path: normalized,
            segments,
        })
    }

    /// Normalized `.ael/`-relative path string (e.g. `"subsystems/auth.k"`).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.rel_path
    }

    /// Repository-relative display path prefixed with `.ael/` (e.g. `".ael/subsystems/auth.k"`).
    #[must_use]
    pub fn display_path(&self) -> String {
        format!(".ael/{}", self.rel_path)
    }

    /// Validated path segments relative to `.ael/`.
    #[must_use]
    pub fn segments(&self) -> &[String] {
        &self.segments
    }
}

impl FromStr for SpecPath {
    type Err = EngineError;

    fn from_str(s: &str) -> EngineResult<Self> {
        Self::parse(s)
    }
}

/// Capability boundary for symlink-safe, repository-contained `.ael/` and local-file I/O.
#[derive(Debug, Clone, Copy)]
pub struct SpecDir<'a> {
    repo_root: &'a Path,
}

impl<'a> SpecDir<'a> {
    /// Wrap a repository root directory for contained `.ael/` operations.
    #[must_use]
    pub const fn new(repo_root: &'a Path) -> Self {
        Self { repo_root }
    }

    /// Borrow the repository root path.
    #[must_use]
    pub const fn repo_root(&self) -> &'a Path {
        self.repo_root
    }

    /// Atomically write `content` to `.ael/<path>` while preventing symlink escapes.
    ///
    /// # Errors
    /// Returns an error if `.ael/` or any path component is a symlink, a parent is not a directory,
    /// or filesystem operations fail.
    pub fn write_k(&self, path: &SpecPath, content: &str) -> Result<()> {
        self.write_raw(path.segments(), path.as_str(), content)
    }

    /// Delete `.ael/<path>` while preventing symlink escapes.
    ///
    /// # Errors
    /// Returns an error if `.ael/` or any path component is a symlink, the target does not exist
    /// or is not a regular file, or filesystem operations fail.
    pub fn delete_k(&self, path: &SpecPath) -> Result<()> {
        platform::delete_spec_file(self.repo_root, path.segments(), path.as_str())
    }

    /// Read a controlled regular file directly under `.ael/` (e.g. `ael.pins`) using
    /// dirfd-contained `O_DIRECTORY | O_NOFOLLOW` traversal.
    ///
    /// Returns `Ok(None)` if `.ael/` or `.ael/<filename>` does not exist, and errors if `.ael/` or
    /// `<filename>` is a symlink, escapes `.ael/`, or is not a regular file.
    pub(crate) fn read_raw(&self, filename: &str) -> Result<Option<String>> {
        ensure!(
            !filename.is_empty()
                && !filename.contains('/')
                && !filename.contains('\\')
                && filename != "."
                && filename != "..",
            "invalid `.ael/` filename `{filename}`"
        );
        platform::read_spec_file(self.repo_root, filename)
    }

    /// Atomically write `content` to a controlled file path under `.ael/` (e.g. `ael.pins`)
    /// while preventing symlink escapes.
    pub(crate) fn write_raw(
        &self,
        segments: &[String],
        rel_path: &str,
        content: &str,
    ) -> Result<()> {
        platform::write_spec_file(self.repo_root, segments, rel_path, content)
    }

    /// True when legacy `.ael/ael.lock` exists without `.ael/ael.pins`.
    ///
    /// # Errors
    /// Returns an error if `.ael/` or either pinfile is a symlink or cannot be read.
    pub fn has_legacy_lock(&self) -> Result<bool> {
        if self.read_raw(PINS_FILENAME)?.is_some() {
            return Ok(false);
        }
        Ok(self.read_raw(LEGACY_PINS_FILENAME)?.is_some())
    }

    /// Read `.ael/ael.pins` if present, refusing symlinked `.ael/`, escaping pinfiles, or
    /// unmigrated legacy `.ael/ael.lock` files.
    ///
    /// # Errors
    /// Returns an error if `.ael/` or `.ael/ael.pins` is a symlink or escapes `.ael/`, if
    /// `.ael/ael.lock` exists without `.ael/ael.pins`, if the pinfile cannot be read, or if it
    /// fails JSON deserialization.
    pub fn read_pins(&self) -> Result<Option<Pinfile>> {
        let Some(raw) = self.read_raw(PINS_FILENAME)? else {
            if self.read_raw(LEGACY_PINS_FILENAME)?.is_some() {
                return Err(UnmigratedLegacyLock.into());
            }
            return Ok(None);
        };
        let pin: Pinfile =
            serde_json::from_str(&raw).with_context(|| format!("parsing `{PINS_REL_PATH}`"))?;
        Ok(Some(pin))
    }

    /// Atomically write `.ael/ael.pins` inside `.ael/` using dirfd-contained symlink-safe I/O.
    ///
    /// # Errors
    /// Returns an error if `.ael/` is missing/symlinked, serialization fails, or atomic write
    /// fails.
    pub fn write_pins(&self, pin: &Pinfile) -> Result<PathBuf> {
        let mut json = serde_json::to_string_pretty(pin).context("serializing `.ael/ael.pins`")?;
        json.push('\n');
        let segments = [PINS_FILENAME.to_string()];
        self.write_raw(&segments, PINS_FILENAME, &json)?;
        Ok(self.repo_root.join(PINS_REL_PATH))
    }

    /// Resolve a repository-relative regular file path safely contained inside `repo_root`.
    ///
    /// # Errors
    /// Returns a human-readable diagnostic reason if `target` is invalid, missing, escapes
    /// `repo_root` via symlink or traversal, or is not a regular file.
    pub fn resolve_local_file(&self, target: &str) -> std::result::Result<PathBuf, String> {
        let canon_root = self
            .repo_root
            .canonicalize()
            .map_err(|e| format!("failed to canonicalize repo root: {e}"))?;
        self.resolve_local_file_with_canon(&canon_root, target)
    }

    pub(crate) fn resolve_local_file_with_canon(
        &self,
        canon_root: &Path,
        target: &str,
    ) -> std::result::Result<PathBuf, String> {
        if !Self::is_safe_relative_path(target) {
            return Err(format!(
                "invalid non-repo-relative path `{target}` (must stay inside repository root)"
            ));
        }
        let candidate = self.repo_root.join(target);
        let meta = match std::fs::symlink_metadata(&candidate) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err("local file missing".to_string());
            }
            Err(e) => {
                return Err(format!("I/O error reading `{target}`: {e}"));
            }
        };
        let canon_target = candidate.canonicalize().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "local file missing or broken symlink".to_string()
            } else {
                format!("I/O error resolving `{target}`: {e}")
            }
        })?;
        if !canon_target.starts_with(canon_root) {
            return Err(format!(
                "path `{target}` escapes repository root via symlink or traversal"
            ));
        }
        let target_meta = if meta.file_type().is_symlink() {
            std::fs::metadata(&canon_target)
                .map_err(|e| format!("I/O error reading `{target}`: {e}"))?
        } else {
            meta
        };
        if !target_meta.is_file() {
            return Err(format!("target `{target}` is not a regular file"));
        }
        Ok(canon_target)
    }

    pub(crate) fn is_safe_relative_path(target: &str) -> bool {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return false;
        }
        let path = Path::new(trimmed);
        !path.is_absolute()
            && path
                .components()
                .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    }
}

#[cfg(windows)]
#[path = "windows.rs"]
pub mod windows;
#[cfg(windows)]
use windows as platform;

#[cfg(unix)]
mod platform {
    use std::fs;
    use std::io::{Read as _, Write as _};
    use std::os::fd::{AsFd, OwnedFd};
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};

    use anyhow::{Context, Result, bail, ensure};
    use rustix::fs::{
        AtFlags, CWD, FileType, Mode, OFlags, fchmod, fstat, mkdirat, openat, renameat, statat,
        unlinkat,
    };
    use rustix::io::Errno;

    static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn open_repo_root_fd(repo_root: &Path) -> Result<OwnedFd> {
        openat(
            CWD,
            repo_root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .with_context(|| format!("opening repository root {}", repo_root.display()))
    }

    fn open_dir_nofollow_opt(
        parent: impl AsFd,
        name: &str,
        err_label: &str,
        create_if_missing: bool,
        missing_ok: bool,
    ) -> Result<Option<OwnedFd>> {
        match statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => {
                let ft = FileType::from_raw_mode(st.st_mode);
                ensure!(
                    ft != FileType::Symlink,
                    "target escapes `.ael/` via symlink: `{err_label}`"
                );
                ensure!(
                    ft == FileType::Directory,
                    "expected directory for `{err_label}`"
                );
            }
            Err(Errno::NOENT) if missing_ok => return Ok(None),
            Err(Errno::NOENT) if create_if_missing => {
                match mkdirat(&parent, name, Mode::from_raw_mode(0o755)) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(err) => {
                        return Err(err).with_context(|| {
                            format!("creating directory `{name}` for `{err_label}`")
                        });
                    }
                }
            }
            Err(err) => {
                return Err(err).with_context(|| format!("stat `{err_label}`"));
            }
        }

        match openat(
            parent,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(fd) => Ok(Some(fd)),
            Err(Errno::NOENT) if missing_ok => Ok(None),
            Err(Errno::LOOP) => {
                bail!("target escapes `.ael/` via symlink: `{err_label}`");
            }
            Err(err) => {
                Err(anyhow::Error::new(err).context(format!("opening directory `{err_label}`")))
            }
        }
    }

    fn open_dir_nofollow(
        parent: impl AsFd,
        name: &str,
        err_label: &str,
        create_if_missing: bool,
    ) -> Result<OwnedFd> {
        open_dir_nofollow_opt(parent, name, err_label, create_if_missing, false)?
            .with_context(|| format!("opening directory `{err_label}`"))
    }

    fn open_ael_parent_fd(
        repo_root: &Path,
        dir_segments: &[String],
        create_parents: bool,
        rel_path: &str,
    ) -> Result<OwnedFd> {
        let repo_fd = open_repo_root_fd(repo_root)?;
        let mut cur_fd = open_dir_nofollow(&repo_fd, ".ael", ".ael", false)?;
        let err_label = format!(".ael/{rel_path}");

        for seg in dir_segments {
            cur_fd = open_dir_nofollow(&cur_fd, seg.as_str(), &err_label, create_parents)?;
        }

        Ok(cur_fd)
    }

    pub fn read_spec_file(repo_root: &Path, filename: &str) -> Result<Option<String>> {
        let repo_fd = open_repo_root_fd(repo_root)?;
        let Some(ael_fd) = open_dir_nofollow_opt(&repo_fd, ".ael", ".ael", false, true)? else {
            return Ok(None);
        };

        let rel_path = format!(".ael/{filename}");
        let file_fd = match openat(
            &ael_fd,
            filename,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        ) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::LOOP) => {
                bail!("target escapes `.ael/` via symlink: `{rel_path}`");
            }
            Err(err) => {
                return Err(err).with_context(|| format!("opening `{rel_path}`"));
            }
        };

        let st = fstat(&file_fd).with_context(|| format!("stat `{rel_path}`"))?;
        let ft = FileType::from_raw_mode(st.st_mode);
        ensure!(
            ft == FileType::RegularFile,
            "`{rel_path}` must be a regular file inside `.ael/`"
        );

        let mut file = fs::File::from(file_fd);
        let mut content = String::new();
        file.read_to_string(&mut content)
            .with_context(|| format!("reading `{rel_path}`"))?;
        Ok(Some(content))
    }

    fn existing_regular_mode(parent: &OwnedFd, name: &str, rel_path: &str) -> Result<Option<Mode>> {
        match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => {
                let ft = FileType::from_raw_mode(st.st_mode);
                ensure!(
                    ft != FileType::Symlink,
                    "target escapes `.ael/` via symlink: `{rel_path}`"
                );
                ensure!(
                    ft == FileType::RegularFile,
                    "target `.ael/{rel_path}` is not a regular file"
                );
                Ok(Some(Mode::from_raw_mode(st.st_mode & 0o7777)))
            }
            Err(Errno::NOENT) => Ok(None),
            Err(err) => Err(err).with_context(|| format!("stat `.ael/{rel_path}`")),
        }
    }

    pub fn write_spec_file(
        repo_root: &Path,
        segments: &[String],
        rel_path: &str,
        content: &str,
    ) -> Result<()> {
        let (file_name, dir_segments) = segments
            .split_last()
            .context("rel_path must point to a `.k` file")?;
        let parent_fd = open_ael_parent_fd(repo_root, dir_segments, true, rel_path)?;

        let mode = existing_regular_mode(&parent_fd, file_name, rel_path)?
            .unwrap_or_else(|| Mode::from_raw_mode(0o644));

        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{file_name}.{}.{seq}.tmp", std::process::id());
        let tmp_fd = openat(
            &parent_fd,
            tmp_name.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )
        .with_context(|| format!("creating temp file for `.ael/{rel_path}`"))?;
        let mut tmp_file = fs::File::from(tmp_fd);

        let result = (|| -> Result<()> {
            tmp_file
                .write_all(content.as_bytes())
                .with_context(|| format!("writing `.ael/{rel_path}`"))?;
            tmp_file
                .sync_all()
                .with_context(|| format!("syncing `.ael/{rel_path}`"))?;
            fchmod(&tmp_file, mode)
                .with_context(|| format!("setting permissions on `.ael/{rel_path}`"))?;
            drop(tmp_file);
            renameat(
                &parent_fd,
                tmp_name.as_str(),
                &parent_fd,
                file_name.as_str(),
            )
            .with_context(|| format!("renaming temp file to `.ael/{rel_path}`"))?;
            Ok(())
        })();

        if result.is_err() {
            let _ = unlinkat(&parent_fd, tmp_name.as_str(), AtFlags::empty());
        }
        result
    }

    pub fn delete_spec_file(repo_root: &Path, segments: &[String], rel_path: &str) -> Result<()> {
        let (file_name, dir_segments) = segments
            .split_last()
            .context("rel_path must point to a `.k` file")?;
        let parent_fd = open_ael_parent_fd(repo_root, dir_segments, false, rel_path)?;

        if existing_regular_mode(&parent_fd, file_name, rel_path)?.is_none() {
            bail!("spec file `.ael/{rel_path}` does not exist");
        }

        unlinkat(&parent_fd, file_name.as_str(), AtFlags::empty())
            .with_context(|| format!("removing `.ael/{rel_path}`"))?;
        Ok(())
    }
}
