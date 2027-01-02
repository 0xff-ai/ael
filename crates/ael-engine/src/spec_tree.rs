//! `.ael/` captured once, from the worktree or a commit, and identified by its Git tree ID.
//!
//! The ID covers the captured names and bytes only. Ignore rules, index flags, content filters and
//! the executable bit do not affect it, and no object is written to the repository.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use ael_model::{Pinfile, Workspace};
use anyhow::{Context as _, Result, bail, ensure};
use gix::ObjectId;
use gix::bstr::{BStr, BString, ByteSlice as _};
use gix::objs::tree::{Editor, EntryKind};
use gix::objs::{Tree, WriteTo as _, compute_hash};
use walkdir::WalkDir;

use crate::git::{is_safe_relative_path, worktree_changed};
use crate::spec_fs::{
    LEGACY_PINS_FILENAME, PINS_FILENAME, PINS_REL_PATH, UnmigratedLegacyLock, parse_pinfile,
};

/// Schemas that `ael` generates for editors. Never part of a captured spec.
const GEN_DIR: &str = ".gen";

/// Used for every repository, so that one spec has one ID.
const HASH: gix::hash::Kind = gix::hash::Kind::Sha1;

#[derive(Debug)]
struct SpecEntry {
    /// `Tree` is a directory, recorded because an empty one can shadow a sibling `.k` module.
    /// `Link` and `Commit` are not regular files with a portable name, and never compile. Every
    /// other file is a `Blob`.
    kind: EntryKind,
    data: Vec<u8>,
    id: ObjectId,
}

impl SpecEntry {
    fn new(kind: EntryKind, data: Vec<u8>) -> Result<Self> {
        let id = match kind {
            EntryKind::Tree => ObjectId::empty_tree(HASH),
            _ => compute_hash(HASH, gix::object::Kind::Blob, &data)?,
        };
        Ok(Self { kind, data, id })
    }
}

/// Every entry below `.ael/` except `.gen/`, by `/`-separated path.
#[derive(Debug, Default)]
pub(crate) struct SpecTree(BTreeMap<BString, SpecEntry>);

impl SpecTree {
    /// # Errors
    /// Fails with [`crate::git::WorktreeChanged`] when a file disappears during the walk.
    pub(crate) fn read_worktree(repo_root: &Path) -> Result<Self> {
        let ael_dir = repo_root.join(".ael");
        let source = ael_ast::DirSource::new(repo_root);
        let mut entries = BTreeMap::new();
        let mut walk = WalkDir::new(&ael_dir)
            .follow_root_links(false)
            .min_depth(1)
            .into_iter()
            .filter_entry(|e| e.depth() != 1 || e.file_name() != GEN_DIR || is_entry_redirect(e));
        while let Some(entry) = walk.next() {
            let entry = entry.with_context(|| format!("walking `{}`", ael_dir.display()))?;
            let relative = entry.path().strip_prefix(&ael_dir)?;
            let path = gix::path::to_unix_separators_on_windows(gix::path::into_bstr(relative)?)
                .into_owned();
            let kind = entry.file_type();
            let redirect = is_entry_redirect(&entry);
            if redirect && kind.is_dir() {
                walk.skip_current_dir();
            }
            let (kind, data) = if redirect {
                let target = fs::read_link(entry.path()).unwrap_or_default();
                (
                    EntryKind::Link,
                    target.as_os_str().as_encoded_bytes().to_vec(),
                )
            } else if kind.is_dir() {
                (EntryKind::Tree, Vec::new())
            } else if let Some(name) = portable_name(path.as_ref()).filter(|_| kind.is_file()) {
                let file = format!(".ael/{name}");
                let data = source
                    .read_regular_file(&file)?
                    .ok_or_else(|| worktree_changed(file))?;
                (EntryKind::Blob, data)
            } else {
                (EntryKind::Commit, Vec::new())
            };
            entries.insert(path, SpecEntry::new(kind, data)?);
        }
        Ok(Self(entries))
    }

    pub(crate) fn read_commit(repo: &gix::Repository, ael_tree: &gix::Tree<'_>) -> Result<Self> {
        let mut entries = BTreeMap::new();
        for entry in ael_tree
            .traverse()
            .breadthfirst
            .files()
            .context("traversing the committed `.ael/` tree")?
        {
            let path = entry.filepath;
            if entry.mode.is_tree() || path.split_str("/").next() == Some(GEN_DIR.as_bytes()) {
                continue;
            }
            let kind = match entry.mode.kind() {
                _ if portable_name(path.as_ref()).is_none() => EntryKind::Commit,
                EntryKind::BlobExecutable => EntryKind::Blob,
                kind => kind,
            };
            let data = if kind == EntryKind::Commit {
                Vec::new()
            } else {
                repo.find_object(entry.oid)
                    .with_context(|| format!("reading committed `.ael/{path}`"))?
                    .detach()
                    .data
            };
            entries.insert(path, SpecEntry::new(kind, data)?);
        }
        Ok(Self(entries))
    }

    /// Contents of the regular file at `path`.
    pub(crate) fn file(&self, path: &BStr) -> Option<&[u8]> {
        let entry = self.0.get(path)?;
        (entry.kind == EntryKind::Blob).then_some(&entry.data)
    }

    /// Every path that is not a directory.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &BStr> {
        self.0
            .iter()
            .filter(|(_, entry)| entry.kind != EntryKind::Tree)
            .map(|(path, _)| path.as_ref())
    }

    /// Git tree ID of everything captured, including the pins.
    pub(crate) fn id(&self) -> Result<ObjectId> {
        tree_id(&self.0)
    }

    /// Git tree ID of what compilation reads: everything except the pins.
    pub(crate) fn compile_id(&self) -> Result<ObjectId> {
        tree_id(self.compiled())
    }

    fn compiled(&self) -> impl Iterator<Item = (&BString, &SpecEntry)> {
        self.0.iter().filter(|(path, entry)| {
            entry.kind != EntryKind::Blob
                || (*path != PINS_FILENAME && *path != LEGACY_PINS_FILENAME)
        })
    }

    /// Compile a private copy of exactly the captured bytes.
    pub(crate) fn compile(&self) -> Result<Workspace> {
        let temp = tempfile::Builder::new()
            .prefix("ael-spec-")
            .tempdir()
            .context("creating a directory to compile `.ael/`")?;
        let ael_dir = temp.path().join(".ael");
        fs::create_dir(&ael_dir)?;
        for (path, entry) in self.compiled() {
            let target = ael_dir.join(gix::path::from_bstr(path.as_bstr())?);
            match entry.kind {
                EntryKind::Tree => fs::create_dir_all(target)?,
                EntryKind::Blob => {
                    fs::create_dir_all(target.parent().expect("inside `.ael/`"))?;
                    fs::write(target, &entry.data)?;
                }
                _ => bail!("`.ael/{path}` must be a regular file with a portable name"),
            }
        }
        match ael_kcl::load_workspace_from_ael_dir(&ael_dir) {
            Ok(mut workspace) => {
                // Also strip the uncanonicalized `TempDir` path (e.g. macOS `/var/folders` vs `/private/var/folders`).
                ael_kcl::relativize_workspace_locs_against(&mut workspace, temp.path());
                Ok(workspace)
            }
            Err(err) if crate::error::is_empty_workspace(&err) => Err(err),
            Err(err) => Err(crate::error::relativize_error(err, temp.path())),
        }
    }

    /// Parse the captured `.ael/ael.pins`, with the diagnostics of [`crate::SpecDir::read_pins`].
    pub(crate) fn pins(&self) -> Result<Option<Pinfile>> {
        let entry = |name: &str| self.0.get(BStr::new(name));
        let Some(pins) = entry(PINS_FILENAME) else {
            ensure!(entry(LEGACY_PINS_FILENAME).is_none(), UnmigratedLegacyLock);
            return Ok(None);
        };
        ensure!(
            pins.kind == EntryKind::Blob,
            "ael.pins must be a regular file inside .ael/"
        );
        parse_pinfile(std::str::from_utf8(&pins.data)?)
            .map(Some)
            .with_context(|| format!("parsing `{PINS_REL_PATH}`"))
    }
}

fn tree_id<'a>(
    entries: impl IntoIterator<Item = (&'a BString, &'a SpecEntry)>,
) -> Result<ObjectId> {
    let mut editor = Editor::new(Tree::empty(), &gix::objs::find::Never, HASH);
    for (path, entry) in entries {
        editor.upsert(path.split_str("/").map(BStr::new), entry.kind, entry.id)?;
    }
    editor.write(|tree| {
        let mut bytes = Vec::new();
        tree.write_to(&mut bytes)?;
        Ok(compute_hash(HASH, gix::object::Kind::Tree, &bytes)?)
    })
}

fn portable_name(path: &BStr) -> Option<&str> {
    path.to_str()
        .ok()
        .filter(|name| is_safe_relative_path(Path::new(name)))
}

fn is_entry_redirect(entry: &walkdir::DirEntry) -> bool {
    #[cfg(windows)]
    {
        entry.file_type().is_symlink()
            || fs::symlink_metadata(entry.path()).is_ok_and(|meta| ael_kcl::is_redirect(&meta))
    }
    #[cfg(not(windows))]
    {
        entry.file_type().is_symlink()
    }
}
