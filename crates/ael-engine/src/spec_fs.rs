//! Directory-fd contained `.ael/` pinfile and repo-local file operations.
//!
//! `.ael/` is opened without following symlinks, and pinfile replacements are staged
//! and atomically renamed within `.ael/`.

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use ael_model::Pinfile;
use anyhow::{Context, Result, ensure};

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
struct UnsupportedPinScheme {
    scheme: u32,
}

pub(crate) fn is_unsupported_pin_scheme(err: &anyhow::Error) -> bool {
    err.is::<UnsupportedPinScheme>()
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

/// Capability boundary for symlink-safe, repository-contained `.ael/` pinfile and local-file I/O.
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

    /// Read a controlled regular file directly under `.ael/` (e.g. `ael.pins`) using
    /// dirfd-contained `O_DIRECTORY | O_NOFOLLOW` traversal.
    ///
    /// Returns `Ok(None)` if `.ael/` or `.ael/<filename>` does not exist, and errors if `.ael/` or
    /// `<filename>` is a symlink, escapes `.ael/`, or is not a regular file.
    fn read_raw(&self, filename: &str) -> Result<Option<String>> {
        ensure_flat_ael_filename(filename)?;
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

    /// Atomically write `content` to a controlled regular file directly under `.ael/`
    /// (e.g. `ael.pins`) while preventing symlink escapes.
    fn write_raw(&self, filename: &str, content: &str) -> Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);

        ensure_flat_ael_filename(filename)?;
        let dir = self
            .open()
            .context("opening .ael without following symlinks")?;
        let permissions = regular_permissions(&dir, filename)?;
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
            dir.rename(&temp, &dir, filename)
        };
        publish()
            .inspect_err(|_| {
                let _ = dir.remove_file(&temp);
            })
            .with_context(|| format!("writing .ael/{filename}"))
    }

    fn open(&self) -> io::Result<Dir> {
        Dir::open_ambient_dir(self.repo_root, cap_std::ambient_authority())?
            .open_dir_nofollow(".ael")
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
        self.write_raw(PINS_FILENAME, &json)?;
        Ok(self.repo_root.join(PINS_REL_PATH))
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

fn ensure_flat_ael_filename(filename: &str) -> Result<()> {
    ensure!(
        !filename.is_empty()
            && !filename.contains('/')
            && !filename.contains('\\')
            && filename != "."
            && filename != "..",
        "invalid `.ael/` filename `{filename}`"
    );
    Ok(())
}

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
