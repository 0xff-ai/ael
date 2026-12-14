//! Windows filesystem operations for the spec and configuration installers.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path};

use anyhow::{Result, ensure};

const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const REPARSE_POINT: u32 = 0x400;

/// Hold each ancestor without FILE_SHARE_DELETE so a rename cannot redirect a write.
/// The path must be absolute. Junctions and other reparse points are refused.
pub fn pin_directory(path: &Path, create: bool) -> io::Result<Vec<File>> {
    let mut handles = Vec::new();
    let mut current = std::path::PathBuf::new();
    for component in path.components() {
        current.push(component);
        if !matches!(component, Component::Normal(_)) {
            continue;
        }
        let open = || {
            OpenOptions::new()
                .access_mode(0x80)
                .share_mode(3)
                .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
                .open(&current)
        };
        let handle = match open() {
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                match fs::create_dir(&current) {
                    Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                    _ => open()?,
                }
            }
            result => result?,
        };
        let meta = handle.metadata()?;
        if !meta.is_dir() || meta.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("expected a plain directory: {}", current.display()),
            ));
        }
        handles.push(handle);
    }
    Ok(handles)
}

/// Open an ordinary file without following redirects, optionally creating a lock file.
pub fn open_file(path: &Path, lock: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(lock)
        .create(lock)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    Ok(file)
}

pub(super) fn read_spec_file(root: &Path, name: &str) -> Result<Option<String>> {
    let dir = root.join(".ael");
    let read = || -> io::Result<String> {
        let _parents = pin_directory(&dir, false)?;
        let mut text = String::new();
        open_file(&dir.join(name), false)?.read_to_string(&mut text)?;
        Ok(text)
    };
    match read() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        result => Ok(Some(result?)),
    }
}

fn target(
    root: &Path,
    segments: &[String],
    create: bool,
) -> Result<(std::path::PathBuf, Vec<File>)> {
    let mut path = root.join(".ael");
    for name in segments {
        ensure!(
            !name.contains([':', '/', '\\'])
                && !name.ends_with(['.', ' '])
                && !name.eq_ignore_ascii_case(".gen")
                && !name.eq_ignore_ascii_case(".git"),
            "invalid spec path component: {name}"
        );
        path.push(name);
    }
    let parents = pin_directory(path.parent().unwrap(), create)?;
    match fs::symlink_metadata(&path) {
        Ok(meta) => ensure!(
            meta.is_file() && meta.file_attributes() & REPARSE_POINT == 0,
            "expected a regular spec file"
        ),
        Err(e) if create && e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok((path, parents))
}

pub(super) fn write_spec_file(
    root: &Path,
    segments: &[String],
    _: &str,
    content: &str,
) -> Result<()> {
    let (path, _parents) = target(root, segments, true)?;
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    staged.write_all(content.as_bytes())?;
    staged.persist(path)?;
    Ok(())
}

pub(super) fn delete_spec_file(root: &Path, segments: &[String], _: &str) -> Result<()> {
    let (path, _parents) = target(root, segments, false)?;
    Ok(fs::remove_file(path)?)
}
