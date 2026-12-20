use crate::TestRepo;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use gix::bstr::BString;
use gix::objs::tree::{Entry, EntryKind};
use gix::objs::{Commit, Tag, Tree};
impl Default for TestRepo {
    fn default() -> Self {
        Self::new()
    }
}

impl TestRepo {
    /// Create a temporary directory initialized as a clean Git repository (`main` branch).
    ///
    /// # Panics
    /// Panics if temporary directory creation or `gix::init` fails.
    #[must_use]
    pub fn new() -> Self {
        let test_repo = Self::non_git();
        let repo = gix::init(&test_repo.root).expect("gix::init test repo");
        // Point HEAD at refs/heads/main deterministically regardless of system init.defaultBranch.
        let head_path = repo.git_dir().join("HEAD");
        fs::write(head_path, "ref: refs/heads/main\n").expect("write HEAD ref");
        test_repo
    }

    /// Open a test repository with a fixed committer identity, so reflog writes do not depend on the
    /// machine's Git config (a fresh CI runner has no `user.name` or `user.email`).
    fn open_repo(&self) -> gix::Repository {
        gix::open_opts(
            &self.root,
            gix::open::Options::default()
                .config_overrides(["user.name=AEL Test", "user.email=test@ael.dev"]),
        )
        .expect("open test repo")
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
        let repo = self.open_repo();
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
        let repo = self.open_repo();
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
            .unwrap_or_else(|| "HEAD".to_string());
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
            gix::validate::path::component::Options {
                // A backslash is a literal filename byte in Unix fixtures.
                protect_windows: cfg!(windows),
                ..Default::default()
            },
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
        let repo = self.open_repo();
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
        let repo = self.open_repo();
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
        git_cmd(&self.root, args)
    }

    /// Run a hermetic `git` subprocess without asserting success.
    ///
    /// # Panics
    /// Panics only if `git` fails to spawn.
    #[must_use]
    pub fn git_raw(&self, args: &[&str]) -> Output {
        run_git(&self.root, args)
    }
}

/// Run Git with isolated configuration and a deterministic identity, asserting success.
pub fn git_cmd(dir: &Path, args: &[&str]) -> Output {
    let out = run_git(dir, args);
    assert!(
        out.status.success(),
        "git {:?} failed:\nstdout: {}\nstderr: {}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    out
}

fn run_git(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_AUTHOR_NAME", "AEL Test")
        .env("GIT_AUTHOR_EMAIL", "test@ael.dev")
        .env("GIT_COMMITTER_NAME", "AEL Test")
        .env("GIT_COMMITTER_EMAIL", "test@ael.dev")
        .output()
        .expect("spawn hermetic git")
}

fn collect_worktree_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    collect_dir(root, root, &mut out);
    out
}

fn collect_dir(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(dir).expect("read fixture directory") {
        let entry = entry.expect("fixture directory entry");
        if entry.file_name() == ".git" {
            continue;
        }
        let path = entry.path();
        let meta = entry.file_type().expect("fixture file type");
        let rel = path.strip_prefix(root).unwrap().to_str().unwrap();
        #[cfg(windows)]
        let rel = rel.replace('\\', "/");
        if rel == ".ael/.gen" || rel.starts_with(".ael/.gen/") {
            continue;
        }
        if meta.is_dir() {
            collect_dir(root, &path, out);
        } else if meta.is_file() {
            let bytes = fs::read(&path).expect("read worktree file");
            out.insert(rel.to_owned(), bytes);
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
            assert!(
                dir.insert((*leaf).to_string(), DirNode::Blob(bytes))
                    .is_none(),
                "blob/tree collision at {leaf}"
            );
        }
        [head, rest @ ..] => {
            let entry = dir
                .entry((*head).to_string())
                .or_insert_with(|| DirNode::Tree(BTreeMap::new()));
            let DirNode::Tree(child) = entry else {
                panic!("blob/tree collision at {head}")
            };
            insert_node(child, rest, bytes);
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

    #[test]
    fn commit_advances_detached_head_only() {
        let mut repo = TestRepo::new();
        let main = repo.commit("initial");
        repo.git(&["checkout", "--detach"]);
        let next = repo.commit("detached");
        for (name, expected) in [("HEAD", next), ("main", main)] {
            assert_eq!(
                String::from_utf8(repo.git(&["rev-parse", name]).stdout)
                    .unwrap()
                    .trim(),
                expected
            );
        }
    }

    #[test]
    #[should_panic(expected = "blob/tree collision")]
    fn rejects_blob_tree_collision() {
        TestRepo::new().commit_blobs(&[("a", b""), ("a/b", b"")], "collision");
    }
}
