//! Ordered installation with atomic replacement of individual files.
//! An error stops the plan without rolling back earlier changes.

use anyhow::{Context, Result, ensure};
#[cfg(unix)]
use rustix::fs::{
    AtFlags, FileType, FlockOperation, Mode, OFlags, RawMode, fchmod, flock, mkdirat, open, openat,
    readlinkat, renameat, statat, symlinkat, unlinkat,
};
#[cfg(unix)]
use rustix::io::Errno;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::fd::{AsFd, OwnedFd};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

pub(crate) fn resolve_state_path(path: &Path) -> io::Result<PathBuf> {
    // Resolve links in existing ancestors even when the destination does not exist yet.
    match path.canonicalize() {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if let Some(target) = dangling_symlink_target(path)? {
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "{} is a symbolic link to {}, which does not exist",
                            path.display(),
                            target.display()
                        ),
                    ));
                }
                Err(error)
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let Some(parent) = path.parent() else {
                    return Err(error);
                };
                let mut resolved = resolve_state_path(parent)?;
                match path.components().next_back() {
                    Some(Component::Normal(name)) => resolved.push(name),
                    Some(Component::ParentDir) => {
                        resolved.pop();
                    }
                    _ => return Err(error),
                }
                Ok(resolved)
            }
            Ok(_) | Err(_) => Err(error),
        },
        Err(error) => Err(error),
    }
}

/// Follow a symlink chain (bounded against cycles) and return the final missing target.
fn dangling_symlink_target(path: &Path) -> io::Result<Option<PathBuf>> {
    const MAX_HOPS: usize = 40;
    let mut current = path.to_path_buf();
    for _ in 0..MAX_HOPS {
        let target = fs::read_link(&current)?;
        let next = current
            .parent()
            .map_or_else(|| target.clone(), |parent| parent.join(&target));
        match fs::symlink_metadata(&next) {
            Ok(meta) if meta.file_type().is_symlink() => current = next,
            Ok(_) => return Ok(None),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Some(target)),
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::other(format!(
        "{} has too many levels of symbolic links",
        path.display()
    )))
}

fn split_file_path(path: &Path) -> io::Result<(&Path, &OsStr)> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    parent.zip(path.file_name()).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a file path", path.display()),
        )
    })
}

pub(crate) fn apply_changes(changes: &[Change]) -> Result<()> {
    for change in changes {
        change.apply()?;
    }
    Ok(())
}

pub(crate) fn managed_digest(scope: &str, body: &str) -> String {
    let digest = blake3::Hasher::new()
        .update(scope.as_bytes())
        .update(body.as_bytes())
        .finalize()
        .to_hex();
    digest[..16].to_owned()
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FileContents {
    pub(crate) bytes: Vec<u8>,
    pub(crate) mode: u32,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ConfigEntry {
    Regular(FileContents),
    Link(PathBuf),
}

pub(crate) struct ConfigFile {
    pub(crate) path: PathBuf,
    pub(crate) destination: PathBuf,
    pub(crate) entry: Option<ConfigEntry>,
}

impl ConfigFile {
    pub(crate) fn read(path: PathBuf) -> Result<Self> {
        let destination = resolve_state_path(&std::path::absolute(&path)?)
            .with_context(|| format!("resolving {}", path.display()))?;
        Self::at_destination(path, destination)
    }

    pub(crate) fn read_local(path: PathBuf) -> Result<Self> {
        let (parent, name) = split_file_path(&path)?;
        let parent = resolve_state_path(&std::path::absolute(parent)?)
            .with_context(|| format!("resolving {}", parent.display()))?;
        let destination = parent.join(name);
        Self::at_destination(path, destination)
    }

    pub(crate) fn read_verified_hook(path: PathBuf) -> Result<Self> {
        // git_hook_path already resolved and checked the directory. Reopen it without following
        // links, and preserve the final hook entry so installation can wrap and restore symlinks.
        Self::at_destination(path.clone(), path)
    }

    pub(crate) fn read_project(root: &Path, path: PathBuf, follow_final: bool) -> Result<Self> {
        let relative = path
            .strip_prefix(root)
            .expect("configuration is under its project");
        let mut destination = root.to_path_buf();
        let mut components = relative.components().peekable();
        while let Some(component) = components.next() {
            destination.push(component);
            let resolved = resolve_state_path(&destination)
                .with_context(|| format!("resolving {}", path.display()))?;
            ensure!(
                resolved.starts_with(root),
                "{} resolves outside the repository",
                destination.display()
            );
            if follow_final || components.peek().is_some() {
                destination = resolved;
            }
        }
        Self::at_destination(path, destination)
    }

    fn at_destination(path: PathBuf, destination: PathBuf) -> Result<Self> {
        #[cfg(unix)]
        let entry = split_file_path(&destination)
            .map_err(anyhow::Error::from)
            .and_then(|(parent, name)| match open_config_dir(parent, false) {
                Ok(dir) => read_config_at(&dir, name),
                Err(Errno::NOENT) => Ok(None),
                Err(err) => Err(err.into()),
            })
            .with_context(|| format!("reading {}", path.display()))?;
        #[cfg(windows)]
        let entry =
            read_config(&destination).with_context(|| format!("reading {}", path.display()))?;
        Ok(Self {
            path,
            destination,
            entry,
        })
    }

    pub(crate) fn contents(&self) -> Option<&FileContents> {
        match &self.entry {
            Some(ConfigEntry::Regular(contents)) => Some(contents),
            _ => None,
        }
    }

    pub(crate) fn mode(&self, default: u32) -> u32 {
        self.contents().map_or(default, |file| file.mode)
    }
}

#[cfg(unix)]
fn open_config_dir(path: &Path, create: bool) -> rustix::io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut components = path.components();
    let root = components.next().expect("absolute configuration directory");
    debug_assert_eq!(root, Component::RootDir);
    let mut dir = open(root.as_os_str(), flags, Mode::empty())?;
    // Walk the resolved destination by descriptor so a swapped parent cannot redirect the write.
    for name in components.map(Component::as_os_str) {
        dir = match openat(&dir, name, flags, Mode::empty()) {
            Err(Errno::NOENT) if create => {
                match mkdirat(&dir, name, Mode::from_raw_mode(0o777)) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(err) => return Err(err),
                }
                openat(&dir, name, flags, Mode::empty())?
            }
            result => result?,
        };
    }
    Ok(dir)
}

#[cfg(unix)]
fn read_config_at(dir: impl AsFd, name: &OsStr) -> Result<Option<ConfigEntry>> {
    let stat = match statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => stat,
        Err(Errno::NOENT) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::Symlink => {
            let target = readlinkat(dir, name, Vec::new())?;
            Ok(Some(ConfigEntry::Link(
                OsStr::from_bytes(target.to_bytes()).into(),
            )))
        }
        FileType::RegularFile => {
            let mut file = File::from(openat(
                dir,
                name,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )?);
            let metadata = file.metadata()?;
            ensure!(metadata.is_file(), "expected a regular file");
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(Some(ConfigEntry::Regular(FileContents {
                bytes,
                mode: metadata.permissions().mode() & 0o7777,
            })))
        }
        _ => anyhow::bail!("expected a regular file"),
    }
}

pub(crate) struct Change {
    pub(crate) file: ConfigFile,
    /// The entry the file should hold afterwards; `None` removes it.
    pub(crate) next: Option<ConfigEntry>,
}

enum ChangeKind {
    Unchanged,
    Create,
    Remove,
    Update,
}

impl ChangeKind {
    fn completed(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Create => "created",
            Self::Remove => "removed",
            Self::Update => "updated",
        }
    }

    fn planned(self) -> Option<&'static str> {
        match self {
            Self::Unchanged => None,
            Self::Create => Some("create"),
            Self::Remove => Some("remove"),
            Self::Update => Some("update"),
        }
    }
}

impl Change {
    pub(crate) fn report(&self, out: &mut impl Write, dry_run: bool) -> io::Result<()> {
        let path = self.file.path.display();
        if dry_run && let Some(action) = self.planned_action() {
            return writeln!(out, "would {action} {path}");
        }
        writeln!(out, "{} {path}", self.action())
    }

    pub(crate) fn planned_action(&self) -> Option<&'static str> {
        self.kind().planned()
    }

    pub(crate) fn action(&self) -> &'static str {
        self.kind().completed()
    }

    fn kind(&self) -> ChangeKind {
        match (&self.file.entry, &self.next) {
            (current, next) if current == next => ChangeKind::Unchanged,
            (None, Some(_)) => ChangeKind::Create,
            (Some(_), None) => ChangeKind::Remove,
            _ => ChangeKind::Update,
        }
    }

    fn apply(&self) -> Result<()> {
        if self.file.entry == self.next {
            return Ok(());
        }
        self.replace(self.next.as_ref())
            .with_context(|| format!("updating {}", self.file.path.display()))
    }

    #[cfg(unix)]
    fn replace(&self, next: Option<&ConfigEntry>) -> Result<()> {
        let (parent, name) = split_file_path(&self.file.destination)?;
        let dir = open_config_dir(parent, true)?;
        // Lock the directory so replacements serialize without a sidecar in the project.
        flock(&dir, FlockOperation::LockExclusive)?;
        let current = read_config_at(&dir, name)?;
        if current.as_ref() == next {
            return Ok(());
        }
        ensure!(
            current == self.file.entry,
            "configuration changed during planning; rerun the command"
        );
        let Some(next) = next else {
            unlinkat(&dir, name, AtFlags::empty()).context("removing file")?;
            drop(dir);
            // Prune empty AEL-managed ancestor directories (e.g. `.agents/skills/<name>`,
            // `.agents/skills`, `.agents`, `.pi/extensions`, `.pi`), stopping at the first
            // non-empty or non-managed directory.
            prune_empty_managed_ancestors(parent);
            return Ok(());
        };
        let mut pending = name.to_os_string();
        pending.push(format!(".ael-{}.tmp", std::process::id()));
        let written = match next {
            ConfigEntry::Regular(next) => {
                let mut file = File::from(openat(
                    &dir,
                    &pending,
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC,
                    Mode::from_raw_mode(0o600),
                )?);
                file.write_all(&next.bytes).and_then(|()| {
                    let mode = RawMode::try_from(next.mode & 0o7777)
                        .expect("file permission bits fit in RawMode");
                    fchmod(&file, Mode::from_raw_mode(mode)).map_err(Into::into)
                })
            }
            ConfigEntry::Link(target) => {
                symlinkat(target, &dir, &pending)?;
                Ok(())
            }
        };
        let result =
            written.and_then(|()| renameat(&dir, &pending, &dir, name).map_err(Into::into));
        if result.is_err() {
            let _ = unlinkat(&dir, &pending, AtFlags::empty());
        }
        result.context("publishing replacement")
    }
}

/// Remove `start` and its empty AEL-managed ancestors (such as `.agents/skills/<name>`,
/// `.agents/skills`, `.agents`, `.pi/extensions` and `.pi`), stopping at the first directory
/// that is non-empty or not managed by AEL.
fn prune_empty_managed_ancestors(start: &Path) {
    let mut dir = start;
    for _ in 0..3 {
        let (Some(name), Some(parent)) = (dir.file_name().and_then(|n| n.to_str()), dir.parent())
        else {
            break;
        };
        let top = matches!(name, ".agents" | ".claude" | ".pi");
        let managed =
            top || matches!(name, "skills" | "extensions" | "ael") || name.starts_with("ael-");
        if !managed || !remove_empty_dir(parent, name) || top {
            break;
        }
        dir = parent;
    }
}

#[cfg(unix)]
fn remove_empty_dir(parent: &Path, name: &str) -> bool {
    open_config_dir(parent, false).is_ok_and(|fd| unlinkat(fd, name, AtFlags::REMOVEDIR).is_ok())
}

#[cfg(windows)]
fn remove_empty_dir(parent: &Path, name: &str) -> bool {
    fs::remove_dir(parent.join(name)).is_ok()
}

#[cfg(windows)]
use crate::windows::{open_file, pin_directory};

#[cfg(windows)]
pub(crate) fn directory_lock(dir: &Path) -> Result<File> {
    let hash = blake3::hash(dir.as_os_str().as_encoded_bytes()).to_hex();
    let locks_dir = ael_engine::state_dir::state_dir()?.join("locks");
    ael_engine::state_dir::create_dir(&locks_dir)?;
    let file = open_file(&locks_dir.join(format!("{}.lock", &hash[..16])), true)?;
    file.lock()?;
    Ok(file)
}

#[cfg(windows)]
fn read_config(path: &Path) -> Result<Option<ConfigEntry>> {
    let read = || -> io::Result<ConfigEntry> {
        let (parent, name) = split_file_path(path)?;
        let _parents = pin_directory(parent, false)?;
        if path.symlink_metadata()?.is_symlink() {
            return Ok(ConfigEntry::Link(fs::read_link(path)?));
        }
        let mut bytes = Vec::new();
        open_file(path, false)?.read_to_end(&mut bytes)?;
        // Git for Windows runs hooks through its shell without POSIX mode bits.
        let mode = if name == "pre-commit" { 0o755 } else { 0o644 };
        Ok(ConfigEntry::Regular(FileContents { bytes, mode }))
    };
    match read() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        result => Ok(Some(result?)),
    }
}

#[cfg(windows)]
impl Change {
    fn replace(&self, next: Option<&ConfigEntry>) -> Result<()> {
        let path = &self.file.destination;
        let (parent, _) = split_file_path(path)?;
        let parents = pin_directory(parent, true)?;
        let _lock = directory_lock(parent)?;
        let current = read_config(path)?;
        if current.as_ref() == next {
            return Ok(());
        }
        ensure!(
            current == self.file.entry,
            "configuration changed during planning; rerun the command"
        );
        match next {
            None => {
                fs::remove_file(path)?;
                drop(parents);
                prune_empty_managed_ancestors(parent);
            }
            Some(ConfigEntry::Regular(contents)) => {
                let mut pending = tempfile::NamedTempFile::new_in(parent)?;
                pending.write_all(&contents.bytes)?;
                pending.persist(path)?;
            }
            Some(ConfigEntry::Link(target)) => {
                let staging = tempfile::tempdir_in(parent)?;
                let link = staging.path().join("link");
                std::os::windows::fs::symlink_file(target, &link)?;
                fs::rename(link, path)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_file_path_requires_parent_and_file_name() {
        let (parent, name) = split_file_path(Path::new("/repo/.claude/settings.json")).unwrap();
        assert_eq!(parent, Path::new("/repo/.claude"));
        assert_eq!(name, OsStr::new("settings.json"));

        for invalid in ["", "/", ".", "..", "settings.json", "/repo/.."] {
            let err = split_file_path(Path::new(invalid)).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{invalid}");
        }
    }
}
