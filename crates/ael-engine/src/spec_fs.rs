//! Directory-fd contained `.ael/` specification, pinfile, and repo-local file operations.
//!
//! Each component is opened relative to its parent without following links.
//! Replacements are staged and renamed within the final directory.

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions, Permissions};
use std::io::{self, Read, Write};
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

#[derive(Debug, thiserror::Error)]
#[error(
    "unsupported pinfile scheme {scheme} in `{PINS_REL_PATH}` (this version of ael supports schemes 1..=2); upgrade ael or migrate the pinfile"
)]
pub(crate) struct UnsupportedPinScheme {
    scheme: u32,
}

/// Only syntactically corrupt JSON is recoverable. A well-formed document
/// with an invalid version envelope cannot be interpreted as known evidence.
pub(crate) fn is_corrupt_json(err: &anyhow::Error) -> bool {
    err.downcast_ref::<serde_json::Error>()
        .is_some_and(|e| e.is_syntax() || e.is_eof())
}

/// A future scheme can change the shape of every field except the version envelope.
pub(crate) fn parse_pinfile(raw: &str) -> Result<Pinfile> {
    #[derive(serde::Deserialize)]
    struct Envelope {
        #[serde(default = "default_pin_scheme")]
        scheme: u32,
    }

    fn default_pin_scheme() -> u32 {
        ael_model::LEGACY_PIN_SCHEME
    }

    let Envelope { scheme } = serde_json::from_str(raw)?;
    if !Pinfile::is_supported_scheme(scheme) {
        return Err(UnsupportedPinScheme { scheme }.into());
    }
    Ok(serde_json::from_str(raw)?)
}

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
        if trimmed.is_empty() || trimmed.contains('\0') || (cfg!(unix) && trimmed.contains('\\')) {
            return Err(EngineError::InvalidInput(format!(
                "invalid relative spec path {rel_path:?}"
            )));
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
                    if name == ".gen"
                        || name == ".git"
                        || (cfg!(windows)
                            && (name.contains(':')
                                || name.ends_with(['.', ' '])
                                || name.eq_ignore_ascii_case(".gen")
                                || name.eq_ignore_ascii_case(".git")))
                    {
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
        let (parent, name) = self.parent(path.segments(), false)?;
        ensure!(
            regular_permissions(&parent, name)?.is_some(),
            "spec file .ael/{path} does not exist"
        );
        Ok(parent.remove_file(name)?)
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
        let dir = match self.open() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result.context("opening .ael without following symlinks")?,
        };
        if regular_permissions(&dir, filename)?.is_none() {
            return Ok(None);
        }
        let mut file = dir.open_with(
            filename,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )?;
        ensure!(
            file.metadata()?.is_file(),
            "expected regular file .ael/{filename}"
        );
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(Some(text))
    }

    /// Atomically write `content` to a controlled file path under `.ael/` (e.g. `ael.pins`)
    /// while preventing symlink escapes.
    pub(crate) fn write_raw(
        &self,
        segments: &[String],
        rel_path: &str,
        content: &str,
    ) -> Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);

        let (dir, name) = self.parent(segments, true)?;
        let permissions = regular_permissions(&dir, name)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let (temp, mut file) = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let temp = format!(".ael-tmp-{}-{id}", std::process::id());
            match dir.open_with(&temp, &options) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                result => break (temp, result?),
            }
        };
        let publish = || -> io::Result<()> {
            file.write_all(content.as_bytes())?;
            if let Some(mode) = permissions {
                file.set_permissions(mode)?;
            } else {
                #[cfg(unix)]
                {
                    use cap_std::fs::PermissionsExt;
                    file.set_permissions(Permissions::from_mode(0o644))?;
                }
            }
            file.sync_all()?;
            drop(file);
            dir.rename(&temp, &dir, name)
        };
        publish()
            .inspect_err(|_| {
                let _ = dir.remove_file(&temp);
            })
            .with_context(|| format!("writing .ael/{rel_path}"))
    }

    fn open(&self) -> io::Result<Dir> {
        Dir::open_ambient_dir(self.repo_root, cap_std::ambient_authority())?
            .open_dir_nofollow(".ael")
    }

    fn parent<'b>(&self, segments: &'b [String], create: bool) -> Result<(Dir, &'b str)> {
        let (name, parents) = segments.split_last().unwrap();
        let mut dir = self
            .open()
            .context("opening .ael without following symlinks")?;
        for component in parents {
            if create
                && let Err(e) = dir.create_dir(component)
                && e.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e.into());
            }
            dir = dir
                .open_dir_nofollow(component)
                .with_context(|| format!("opening {component} without following symlinks"))?;
        }
        Ok((dir, name))
    }

    /// True when `err` was returned by [`Self::read_pins`] because legacy `.ael/ael.lock`
    /// exists without `.ael/ael.pins`.
    #[must_use]
    pub fn is_legacy_lock_error(err: &anyhow::Error) -> bool {
        err.chain()
            .any(<dyn std::error::Error + 'static>::is::<UnmigratedLegacyLock>)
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
        parse_pinfile(&raw)
            .map(Some)
            .with_context(|| format!("parsing `{PINS_REL_PATH}`"))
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
        if trimmed.is_empty() || trimmed.contains('\0') || (cfg!(unix) && trimmed.contains('\\')) {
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

fn regular_permissions(dir: &Dir, name: &str) -> Result<Option<Permissions>> {
    let meta = match dir.symlink_metadata(name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    ensure!(
        !meta.is_symlink(),
        "target escapes .ael/ via symlink: {name}"
    );
    ensure!(meta.is_file(), "{name} must be a regular file inside .ael/");
    Ok(Some(meta.permissions()))
}
