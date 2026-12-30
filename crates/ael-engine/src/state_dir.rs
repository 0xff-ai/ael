//! The per-user directory for the files that AEL keeps outside repositories.

use std::fs::DirBuilder;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, io};

use anyhow::{Context as _, Result};

/// `$XDG_STATE_HOME/ael`, else `%LOCALAPPDATA%\ael` on Windows, else `~/.local/state/ael`.
/// Relative values count as unset.
///
/// # Errors
/// Returns an error if none of the applicable variables holds an absolute path.
pub fn state_dir() -> Result<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let hint = if cfg!(windows) {
        "no directory for AEL's files: set LOCALAPPDATA, XDG_STATE_HOME, or HOME to an absolute path"
    } else {
        "no directory for AEL's files: set HOME or XDG_STATE_HOME to an absolute path"
    };
    absolute("XDG_STATE_HOME")
        .or_else(|| cfg!(windows).then(|| absolute("LOCALAPPDATA")).flatten())
        .or_else(|| absolute("HOME").map(|home| home.join(".local").join("state")))
        .map(|base| base.join("ael"))
        .context(hint)
}

/// Create `dir` and its missing parents, readable only by the user on Unix.
///
/// # Errors
/// Returns an error if a directory cannot be created.
pub fn create_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(dir)
}

/// Time since `path` was last modified.
#[must_use]
pub fn unused_for(path: &Path) -> Option<Duration> {
    fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()
}

/// Delete the files in `dir` that have not been modified for `limit`. Ignores failures.
pub fn delete_unused_files(dir: &Path, limit: Duration) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        if unused_for(&file.path()) > Some(limit) {
            let _ = fs::remove_file(file.path());
        }
    }
}
