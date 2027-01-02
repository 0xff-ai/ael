//! Windows filesystem operations for the configuration installers.
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

/// Hold each ancestor without FILE_SHARE_DELETE so a rename cannot redirect a write.
/// The path must be absolute. Junctions and other reparse points are refused.
pub(crate) fn pin_directory(path: &Path, create: bool) -> io::Result<Vec<File>> {
    let mut handles = Vec::new();
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component);
        if !matches!(component, Component::Normal(_)) {
            continue;
        }
        let open = || {
            OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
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
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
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
pub(crate) fn open_file(path: &Path, lock: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(lock)
        .create(lock)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file",
        ));
    }
    Ok(file)
}
