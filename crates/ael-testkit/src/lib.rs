//! Hermetic, in-process `gix`-backed repository fixtures shared across AEL test suites.
//!
//! Avoids developer `~/.gitconfig` interference (`commit.gpgsign`, `status.showUntrackedFiles`,
//! `core.autocrlf`) and eliminates duplicated `run_git` / `init_git_repo` preambles across crates.

pub mod middleware;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use gix::bstr::BString;
use gix::objs::tree::{Entry, EntryKind};
use gix::objs::{Commit, Tag, Tree};
use tempfile::TempDir;

pub const KCL_IMPORTS: &str = "import ael\nimport ael.impl\nimport ael.ref";

/// Prefix a spec body with the `ael`, `ael.impl`, and `ael.ref` imports every fixture needs.
#[must_use]
pub fn kcl(body: &str) -> String {
    format!("{KCL_IMPORTS}\n\n{body}")
}

/// The `.ael/` directory of the spec-only fixture `name` under `fixtures/specs/`.
///
/// Compiling writes `.gen/` next to the sources, so copy the directory before compiling it.
#[must_use]
pub fn fixture_spec_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/specs")
        .join(name)
        .join(".ael")
}

/// Hermetic temporary Git + `.ael/` repository fixture.
pub struct TestRepo {
    /// Owns the temporary directory and removes it on drop.
    _dir: TempDir,
    /// The directory's resolved path. On macOS the default temp folder is under `/var`, a link
    /// to `/private/var`, and `ael` reports resolved paths.
    root: PathBuf,
    commit_seq: i64,
}

impl Default for TestRepo {
    fn default() -> Self {
        Self::new()
    }
}

/// Open a test repository with a fixed committer identity, so reflog writes do not depend on the
/// machine's Git config (a fresh CI runner has no `user.name` or `user.email`).
fn open_test_repo(path: &Path) -> gix::Repository {
    gix::open_opts(
        path,
        gix::open::Options::default()
            .config_overrides(["user.name=AEL Test", "user.email=test@ael.dev"]),
    )
    .expect("open test repo")
}

/// The resolved path of a fresh temporary directory.
fn resolved(dir: &TempDir) -> PathBuf {
    dir.path()
        .canonicalize()
        .expect("resolve temp test repo dir")
}

impl TestRepo {
    /// Create a temporary directory initialized as a clean Git repository (`main` branch).
    ///
    /// # Panics
    /// Panics if temporary directory creation or `gix::init` fails.
    #[must_use]
    pub fn new() -> Self {
        let dir = TempDir::new().expect("create temp test repo dir");
        let root = resolved(&dir);
        let repo = gix::init(&root).expect("gix::init test repo");
        // Point HEAD at refs/heads/main deterministically regardless of system init.defaultBranch.
        let head_path = repo.git_dir().join("HEAD");
        fs::write(head_path, "ref: refs/heads/main\n").expect("write HEAD ref");
        Self {
            _dir: dir,
            root,
            commit_seq: 1_700_000_000,
        }
    }

    /// Create a bare temporary directory without Git initialization.
    ///
    /// # Panics
    /// Panics if temporary directory creation fails.
    #[must_use]
    pub fn non_git() -> Self {
        let dir = TempDir::new().expect("create temp non-git dir");
        Self {
            root: resolved(&dir),
            _dir: dir,
            commit_seq: 1_700_000_000,
        }
    }

    /// Root path of the temporary repository on disk.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Join a relative path against the repository root.
    #[must_use]
    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// Write raw bytes to a repository-relative path, creating parent directories as needed.
    ///
    /// # Panics
    /// Panics on filesystem errors.
    pub fn write_bytes(&self, rel: &str, bytes: &[u8]) -> &Self {
        let dest = self.root.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&dest, bytes).expect("write fixture file");
        self
    }

    /// Write UTF-8 text to a repository-relative path, creating parent directories as needed.
    pub fn write(&self, rel: &str, content: &str) -> &Self {
        self.write_bytes(rel, content.as_bytes())
    }

    /// Write a `.ael/<rel>` specification file.
    pub fn spec(&self, rel: &str, content: &str) -> &Self {
        self.write(&format!(".ael/{rel}"), content)
    }

    /// Write a minimal `.ael/kcl.mod` (and `.ael/.gitignore`) configured with optional packs.
    pub fn with_kcl_mod(&self, package_name: &str, packs: &[&str]) -> &Self {
        let mut manifest = format!(
            "[package]\nname = \"{package_name}\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n[dependencies]\nael = {{ path = \".gen/ael\" }}\npacks = {{ path = \".gen/packs\" }}\n"
        );
        if !packs.is_empty() {
            let quoted: Vec<String> = packs.iter().map(|p| format!("\"{p}\"")).collect();
            manifest.push_str(&format!("\n[ael]\npacks = [{}]\n", quoted.join(", ")));
        }
        self.spec("kcl.mod", &manifest);
        self.spec(".gitignore", ".gen/\n");
        self
    }

    /// Remove a file from the working tree (ignoring missing files).
    pub fn remove(&self, rel: &str) -> &Self {
        let _ = fs::remove_file(self.root.join(rel));
        self
    }

    /// Commit all current non-ignored working-tree files in-process via `gix`, advancing `HEAD`
    /// and updating the Git index cleanly (immune to `~/.gitconfig`).
    ///
    /// Returns the 40-char hex commit OID.
    ///
    /// # Panics
    /// Panics if repository operations fail.
    pub fn commit(&mut self, message: &str) -> String {
        self.commit_seq += 60;
        let ts = self.commit_seq;
        self.commit_at(message, ts, 0)
    }

    /// Commit all current working-tree files (excluding `.git/` and `.ael/.gen/`) in-process via
    /// `gix` with an explicit Unix timestamp and timezone offset in seconds.
    ///
    /// Returns the 40-char hex commit OID.
    ///
    /// # Panics
    /// Panics if repository operations fail.
    pub fn commit_at(&mut self, message: &str, unix_secs: i64, tz_offset_secs: i32) -> String {
        let repo = open_test_repo(&self.root);
        let files = collect_worktree_files(&self.root);
        self.commit_tree_entries(&repo, &files, message, unix_secs, tz_offset_secs)
    }

    /// Commit an explicit set of `(repo_relative_path, raw_bytes)` entries in-process via `gix`
    /// without requiring those exact bytes on disk (useful for non-UTF-8 / symlink / special-name
    /// tree tests).
    ///
    /// Returns the 40-char hex commit OID.
    ///
    /// # Panics
    /// Panics if repository operations fail.
    pub fn commit_blobs(&mut self, entries: &[(&str, &[u8])], message: &str) -> String {
        self.commit_seq += 60;
        let ts = self.commit_seq;
        let repo = open_test_repo(&self.root);
        let map: BTreeMap<String, Vec<u8>> = entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.to_vec()))
            .collect();
        self.commit_tree_entries(&repo, &map, message, ts, 0)
    }

    fn commit_tree_entries(
        &self,
        repo: &gix::Repository,
        files: &BTreeMap<String, Vec<u8>>,
        message: &str,
        unix_secs: i64,
        tz_offset_secs: i32,
    ) -> String {
        let tree_id = write_tree_from_map(repo, files);
        let parent = repo
            .head_commit()
            .ok()
            .map(|c| c.id().detach())
            .into_iter()
            .collect();
        let time = gix::date::Time::new(unix_secs, tz_offset_secs);
        let sig = gix::actor::Signature {
            name: BString::from("AEL Test"),
            email: BString::from("test@ael.dev"),
            time,
        };
        let commit = Commit {
            tree: tree_id,
            parents: parent,
            author: sig.clone(),
            committer: sig,
            encoding: None,
            message: BString::from(message),
            extra_headers: Vec::new(),
        };
        let commit_id = repo.write_object(&commit).expect("write commit").detach();

        let head_ref_name = repo
            .head_name()
            .expect("read head name")
            .map(|r| r.as_bstr().to_string())
            .unwrap_or_else(|| "refs/heads/main".to_string());
        repo.reference(
            head_ref_name,
            commit_id,
            gix::refs::transaction::PreviousValue::Any,
            message,
        )
        .expect("update HEAD branch ref");

        // Keep the Git index synchronized with the committed tree so status/index readers agree.
        let index = gix::index::State::from_tree(
            &tree_id,
            &repo.objects,
            gix::validate::path::component::Options::default(),
        )
        .expect("build index from tree");
        let mut index_file = gix::index::File::from_state(index, repo.index_path());
        index_file
            .write(gix::index::write::Options::default(), Default::default())
            .expect("write git index");

        commit_id.to_hex().to_string()
    }

    /// Create a lightweight branch ref pointing at `HEAD`.
    ///
    /// # Panics
    /// Panics if `HEAD` is unborn or ref creation fails.
    pub fn branch(&self, name: &str) -> &Self {
        let repo = open_test_repo(&self.root);
        let head = repo.head_commit().expect("HEAD commit").id().detach();
        repo.reference(
            format!("refs/heads/{name}"),
            head,
            gix::refs::transaction::PreviousValue::Any,
            "create branch",
        )
        .expect("create branch ref");
        self
    }

    /// Create an annotated tag pointing at `HEAD`.
    ///
    /// # Panics
    /// Panics if `HEAD` is unborn or tag creation fails.
    pub fn annotated_tag(&self, name: &str, message: &str) -> &Self {
        let repo = open_test_repo(&self.root);
        let head = repo.head_commit().expect("HEAD commit").id().detach();
        let tag = Tag {
            target: head,
            target_kind: gix::object::Kind::Commit,
            name: BString::from(name),
            tagger: Some(gix::actor::Signature {
                name: BString::from("AEL Test"),
                email: BString::from("test@ael.dev"),
                time: gix::date::Time::new(self.commit_seq, 0),
            }),
            message: BString::from(message),
            signature: None,
        };
        let tag_id = repo.write_object(&tag).expect("write tag object").detach();
        repo.reference(
            format!("refs/tags/{name}"),
            tag_id,
            gix::refs::transaction::PreviousValue::Any,
            "create annotated tag",
        )
        .expect("create tag ref");
        self
    }

    /// Run a hermetic `git` subprocess in `self.root()` with system/global Git config disabled
    /// and deterministic author/committer identity.
    ///
    /// Use for Git CLI interop, index-flag (`--assume-unchanged` / `--skip-worktree`), worktree,
    /// or merge tests that specifically exercise system `git` state.
    ///
    /// # Panics
    /// Panics if `git` fails to spawn or exits non-zero.
    pub fn git(&self, args: &[&str]) -> Output {
        let out = self.git_raw(args);
        assert!(
            out.status.success(),
            "git {:?} failed:\nstdout: {}\nstderr: {}",
            args,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        out
    }

    /// Run a hermetic `git` subprocess without asserting success.
    ///
    /// # Panics
    /// Panics only if `git` fails to spawn.
    #[must_use]
    pub fn git_raw(&self, args: &[&str]) -> Output {
        Command::new("git")
            .args(args)
            .current_dir(&self.root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "AEL Test")
            .env("GIT_AUTHOR_EMAIL", "test@ael.dev")
            .env("GIT_COMMITTER_NAME", "AEL Test")
            .env("GIT_COMMITTER_EMAIL", "test@ael.dev")
            .output()
            .expect("spawn hermetic git")
    }
}

fn collect_worktree_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    collect_dir(root, root, &mut out);
    out
}

fn collect_dir(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .expect("strip root")
            .to_string_lossy()
            .replace('\\', "/");
        if rel == ".ael/.gen" || rel.starts_with(".ael/.gen/") {
            continue;
        }
        if meta.is_dir() {
            collect_dir(root, &path, out);
        } else if meta.is_file() {
            let bytes = fs::read(&path).expect("read worktree file");
            out.insert(rel, bytes);
        }
    }
}

enum DirNode {
    Blob(Vec<u8>),
    Tree(BTreeMap<String, DirNode>),
}

fn write_tree_from_map(repo: &gix::Repository, files: &BTreeMap<String, Vec<u8>>) -> gix::ObjectId {
    let mut root = BTreeMap::new();
    for (path, bytes) in files {
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        insert_node(&mut root, &parts, bytes.clone());
    }
    write_dir_node(repo, &root)
}

fn insert_node(dir: &mut BTreeMap<String, DirNode>, parts: &[&str], bytes: Vec<u8>) {
    match parts {
        [] => {}
        [leaf] => {
            dir.insert((*leaf).to_string(), DirNode::Blob(bytes));
        }
        [head, rest @ ..] => {
            let entry = dir
                .entry((*head).to_string())
                .or_insert_with(|| DirNode::Tree(BTreeMap::new()));
            if let DirNode::Tree(child) = entry {
                insert_node(child, rest, bytes);
            }
        }
    }
}

fn write_dir_node(repo: &gix::Repository, dir: &BTreeMap<String, DirNode>) -> gix::ObjectId {
    let mut entries: Vec<Entry> = Vec::with_capacity(dir.len());
    for (name, node) in dir {
        match node {
            DirNode::Blob(bytes) => {
                let oid = repo.write_blob(bytes).expect("write blob").detach();
                entries.push(Entry {
                    mode: EntryKind::Blob.into(),
                    filename: BString::from(name.as_str()),
                    oid,
                });
            }
            DirNode::Tree(children) => {
                let oid = write_dir_node(repo, children);
                entries.push(Entry {
                    mode: EntryKind::Tree.into(),
                    filename: BString::from(name.as_str()),
                    oid,
                });
            }
        }
    }
    // Git requires canonical tree entry ordering (directories sort as if suffixed with `/`).
    entries.sort();
    repo.write_object(&Tree { entries })
        .expect("write tree")
        .detach()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repo_commits_tags_and_branches_in_process_hermetically() {
        let mut repo = TestRepo::new();
        repo.with_kcl_mod("demo", &[])
            .spec("system.k", "import ael\n")
            .write("src/lib.rs", "pub fn ok() {}\n");
        let c1 = repo.commit("init");
        assert_eq!(c1.len(), 40);
        repo.annotated_tag("v1", "release 1").branch("feature");

        let opened = gix::open(repo.root()).expect("open repo");
        assert_eq!(
            opened
                .rev_parse_single("v1")
                .unwrap()
                .object()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .id
                .to_hex()
                .to_string(),
            c1
        );
        assert_eq!(
            opened
                .rev_parse_single("feature")
                .unwrap()
                .object()
                .unwrap()
                .peel_to_commit()
                .unwrap()
                .id
                .to_hex()
                .to_string(),
            c1
        );
    }
}
