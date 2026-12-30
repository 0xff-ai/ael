//! Compiled workspaces on disk, one file per compiler version and spec tree ID.
//!
//! The name covers every input, so an entry never becomes stale. Entries live in one directory per
//! week, and creating a new week deletes the others. The cache only saves time: any failure to
//! read or write it is a miss.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use std::{env, fs};

use ael_model::{ChangeLocs, Workspace};
use anyhow::{Context as _, Result};
use gix::ObjectId;

use crate::spec_tree::SpecTree;

const WEEK_SECS: u64 = 7 * 24 * 60 * 60;

/// Return the workspace stored for `spec`, or compile it and store the result.
pub(crate) fn load(spec: &SpecTree) -> Result<Workspace> {
    let path = entry_path(spec.compile_id()?);
    if let Some(workspace) = path.as_deref().and_then(read) {
        return Ok(workspace);
    }
    let workspace = spec.compile()?;
    if let Some(path) = path {
        let _ = write(&path, &workspace);
    }
    Ok(workspace)
}

/// `None` when the user has no cache directory.
fn entry_path(id: ObjectId) -> Option<PathBuf> {
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = absolute("XDG_CACHE_HOME")
        .or_else(|| absolute("LOCALAPPDATA"))
        .or_else(|| absolute("HOME").map(|home| home.join(".cache")))?;
    let week = UNIX_EPOCH.elapsed().ok()?.as_secs() / WEEK_SECS;
    Some(
        base.join("ael/kcl")
            .join(week.to_string())
            .join(format!("{}-{id}", ael_kcl::COMPILER_HASH)),
    )
}

// `Change.locs` is not part of the public wire format, so it is stored beside the workspace.
fn read(entry: &Path) -> Option<Workspace> {
    let (mut workspace, locs): (Workspace, Vec<ChangeLocs>) =
        serde_json::from_slice(&fs::read(entry).ok()?).ok()?;
    for (change, locs) in workspace.active_changes.iter_mut().zip(locs) {
        change.locs = locs;
    }
    Some(workspace)
}

fn write(entry: &Path, workspace: &Workspace) -> Result<()> {
    let week = entry.parent().context("cache entry has no directory")?;
    let root = week.parent().context("cache directory has no parent")?;
    fs::create_dir_all(root)?;
    if fs::create_dir(week).is_ok() {
        for old in fs::read_dir(root)?.flatten().filter(|e| e.path() != week) {
            let _ = fs::remove_dir_all(old.path()).or_else(|_| fs::remove_file(old.path()));
        }
    }
    let locs: Vec<&ChangeLocs> = workspace.active_changes.iter().map(|c| &c.locs).collect();
    let mut file = tempfile::NamedTempFile::new_in(week)?;
    file.write_all(&serde_json::to_vec(&(workspace, locs))?)?;
    file.persist(entry)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use ael_testkit::TestRepo;

    use super::*;

    #[test]
    fn a_stored_workspace_equals_the_compiled_one() {
        let repo = TestRepo::non_git();
        repo.with_kcl_mod("cache_test", &[]).write_fixture(
            r#"
            //- .ael/system.k
            import ael

            ael.System { title = "Lock service", statement = "Grants leases." }
            ael.Term { title = "Lease", statement = "Time-bounded ownership.", avoid = ["lock"] }
            ael.Component("core") { title = "Core", statement = "Runs." }

            //- .ael/changes/migration.k
            import ael.change
            import ael.ref

            change.Change("migration") {
                title = "Migration", statement = "Migrate core.", rationale = "Tests waivers."
                waivers = [change.Waiver {
                    rule = "arch/forbidden-dep", scope = [ref.Component("core")], reason = "Until done."
                }]
            }
        "#,
        );
        let manifest = fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap()
            + "\n[ael]\nexperimental = [\"lang:rust\"]\nignore = [\"docs/**\"]\n";
        repo.write(".ael/kcl.mod", &manifest);
        let compiled = SpecTree::read_worktree(repo.root())
            .unwrap()
            .compile()
            .unwrap();
        assert!(
            !compiled.graph.has_errors(),
            "{:?}",
            compiled.graph.diagnostics
        );

        let cache = tempfile::tempdir().unwrap();
        let entry = cache.path().join("week/entry");
        write(&entry, &compiled).unwrap();
        // `Debug` includes the fields that serialization skips.
        let stored = read(&entry).unwrap();
        assert_eq!(format!("{stored:?}"), format!("{compiled:?}"));
    }
}
