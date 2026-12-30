//! Compiled specs stored in the user's state directory, observed through the `ael` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Barrier;
use std::thread;
use std::time::{Duration, SystemTime};

use ael_testkit::{TestRepo, ael};
use tempfile::TempDir;

const SYSTEM: &str = r#"import ael
ael.Component("core") { title = "Core", statement = "Compiled statement." }
"#;

fn fixture() -> TestRepo {
    let repo = TestRepo::new();
    repo.with_kcl_mod("cache_test", &[])
        .spec("system.k", SYSTEM)
        .write("src/lib.rs", "pub fn run() {}\n");
    repo
}

struct Cache(TempDir);

impl Cache {
    fn new() -> Self {
        Self(TempDir::new().unwrap())
    }

    /// Everything `ael check` and `ael inspect` print for `repo`.
    fn compile(&self, repo: &impl AsRef<Path>) -> String {
        [
            &["check", "--json"][..],
            &["inspect", "component.core", "--json"],
        ]
        .map(|args| {
            let out = ael!(repo).args(args).env("XDG_STATE_HOME", self.0.path());
            out.run().into_stdout()
        })
        .concat()
    }

    fn entries(&self) -> Vec<PathBuf> {
        let files = fs::read_dir(self.0.path().join("ael/cache")).unwrap();
        files.map(|file| file.unwrap().path()).collect()
    }
}

#[test]
fn cache_invalidates_on_sources_manifests_and_local_dependencies() {
    let repo = fixture();
    let cache = Cache::new();
    let manifest = fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap()
        + "shared = { path = \"support\" }\n";
    repo.spec("kcl.mod", &manifest)
        .spec("support/value.k", "statement = \"First.\"\n")
        .spec(
            "system.k",
            &SYSTEM
                .replace("import ael\n", "import ael\nimport shared\n")
                .replace("\"Compiled statement.\"", "shared.statement"),
        );
    let first = cache.compile(&repo);
    assert!(first.contains("First."), "{first}");
    assert_eq!(cache.entries().len(), 1);

    repo.spec("support/value.k", "statement = \"Second.\"\n");
    assert!(cache.compile(&repo).contains("Second."));
    assert_eq!(cache.entries().len(), 2);

    repo.spec("kcl.mod", &format!("{manifest}\n# changed\n"));
    cache.compile(&repo);
    assert_eq!(cache.entries().len(), 3);

    // Ignored by Git, and still compiled.
    repo.write(".gitignore", "extra.k\n")
        .spec("extra.k", "# extra source\n");
    cache.compile(&repo);
    assert_eq!(cache.entries().len(), 4);

    // An empty directory can shadow a sibling `.k` module.
    fs::create_dir(repo.path(".ael/empty")).unwrap();
    cache.compile(&repo);
    assert_eq!(cache.entries().len(), 5);

    fs::remove_dir(repo.path(".ael/empty")).unwrap();
    repo.remove(".ael/extra.k")
        .spec("kcl.mod", &manifest)
        .spec("support/value.k", "statement = \"First.\"\n");
    assert_eq!(cache.compile(&repo), first);
    assert_eq!(cache.entries().len(), 5);
}

#[test]
fn pins_and_generated_schemas_do_not_recompile() {
    let repo = fixture();
    let cache = Cache::new();
    let first = cache.compile(&repo);
    let cached = cache.entries();

    ael!(&repo, "pin")
        .env("XDG_STATE_HOME", cache.0.path())
        .ok();
    repo.write(".ael/.gen/ael/planted.k", "not valid KCL (\n");
    cache.compile(&repo);
    assert_eq!(cache.entries(), cached);

    // A miss compiles a copy without the planted file.
    fs::remove_file(repo.path(".ael/ael.pins")).unwrap();
    repo.write(".ael/.gen/ael/planted.k", "not valid KCL (\n");
    assert_eq!(Cache::new().compile(&repo), first);
}

#[test]
fn a_hit_returns_what_was_compiled() {
    let change = r#"import ael.change
import ael.ref
change.Change("migration") {
    title = "Migration", statement = "Migrate core.", rationale = "Test active waivers."
    waivers = [change.Waiver {
        rule = "arch/forbidden-dep", scope = [ref.Component("missing")], reason = "During migration"
    }]
}
"#;
    for (file, source) in [
        ("changes/migration.k", change),
        ("system.k", "import ael\nael.Component(\n"),
        (
            "system.k",
            "import ael\nael.Component(\"core\") { title = \"\", statement = 42 }\n",
        ),
        ("system.k", "import ael.nonexistent\nx = nonexistent.Foo\n"),
    ] {
        let repo = fixture();
        let cache = Cache::new();
        repo.spec(file, source);
        let compiled = cache.compile(&repo);
        assert!(compiled.contains(file), "{compiled}");
        assert_eq!(cache.entries().len(), 1);
        assert_eq!(cache.compile(&repo), compiled);
    }

    // Prove that the second run reads the entry.
    let repo = fixture();
    let cache = Cache::new();
    cache.compile(&repo);
    let [entry] = &cache.entries()[..] else {
        panic!("expected one entry");
    };
    let stored = fs::read_to_string(entry).unwrap();
    fs::write(entry, stored.replace("Compiled statement.", "Stored.")).unwrap();
    assert!(cache.compile(&repo).contains("Stored."));
}

#[test]
fn a_commit_and_an_identical_worktree_share_an_entry() {
    let mut repo = fixture();
    repo.commit("initial");
    let cache = Cache::new();
    cache.compile(&repo);
    // The comparison compiles `HEAD` as well as the worktree.
    ael!(&repo, "diff", "HEAD")
        .env("XDG_STATE_HOME", cache.0.path())
        .ok();
    assert_eq!(cache.entries().len(), 1);
}

#[test]
fn cache_recovers_from_damage() {
    let repo = fixture();
    let cache = Cache::new();
    let compiled = cache.compile(&repo);
    let entry = cache.entries().remove(0);
    let stored = fs::read(&entry).unwrap();
    fs::write(&entry, b"{\"graph\":").unwrap();
    assert_eq!(cache.compile(&repo), compiled);
    assert_eq!(fs::read(&entry).unwrap(), stored);

    let blocked = Cache::new();
    fs::write(blocked.0.path().join("ael"), "not a directory").unwrap();
    assert_eq!(blocked.compile(&repo), compiled);
}

#[test]
fn storing_an_entry_deletes_those_unused_for_a_week() {
    let repo = fixture();
    let cache = Cache::new();
    cache.compile(&repo);
    let used = cache.entries().remove(0);
    let unused = used.with_file_name("unused");
    fs::write(&unused, "").unwrap();
    let days_ago = |path: &Path, days: u64| {
        let time = SystemTime::now() - Duration::from_hours(24 * days);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    };

    days_ago(&used, 8);
    days_ago(&unused, 8);
    cache.compile(&repo);
    assert_eq!(cache.entries().len(), 2, "reading deletes nothing");

    repo.spec("extra.k", "# another spec\n");
    cache.compile(&repo);
    assert!(used.exists(), "reading an entry must record its use");
    assert!(!unused.exists());
    assert_eq!(cache.entries().len(), 2);
}

#[test]
fn concurrent_worktrees_share_entries_and_keep_their_own_spec() {
    let mut repo = fixture();
    repo.commit("initial");
    let parent = TempDir::new().unwrap();
    let worktrees = ["a", "b", "c", "d"].map(|name| {
        let path = parent.path().join(name);
        repo.git(&["worktree", "add", "-q", path.to_str().unwrap()]);
        path
    });
    let cache = Cache::new();
    let start = Barrier::new(worktrees.len());
    let outputs = thread::scope(|scope| {
        let runs = worktrees.each_ref().map(|worktree| {
            scope.spawn(|| {
                start.wait();
                cache.compile(worktree)
            })
        });
        runs.map(|run| run.join().unwrap())
    });
    assert!(outputs.iter().all(|output| *output == outputs[0]));
    assert_eq!(cache.entries().len(), 1);

    let edited = SYSTEM.replace("Compiled statement.", "Edited statement.");
    fs::write(worktrees[0].join(".ael/system.k"), edited).unwrap();
    assert!(cache.compile(&worktrees[0]).contains("Edited statement."));
    assert_eq!(cache.compile(&worktrees[1]), outputs[1]);
    assert_eq!(cache.entries().len(), 2);
}

#[test]
fn packages_in_the_kcl_vendor_directory_are_ignored() {
    let repo = fixture();
    repo.spec("ext/values.k", "statement = \"Local.\"\n").spec(
        "system.k",
        &SYSTEM
            .replace("import ael\n", "import ael\nimport ext\n")
            .replace("\"Compiled statement.\"", "ext.statement"),
    );
    let vendor = TempDir::new().unwrap();
    fs::create_dir(vendor.path().join("ext")).unwrap();
    fs::write(
        vendor.path().join("ext/kcl.mod"),
        "[package]\nname = \"ext\"\n",
    )
    .unwrap();
    fs::write(
        vendor.path().join("ext/values.k"),
        "statement = \"Vendor.\"\n",
    )
    .unwrap();
    let out = ael!(&repo, "inspect", "component.core", "--json")
        .env("XDG_STATE_HOME", Cache::new().0.path())
        .env("KCL_PKG_PATH", vendor.path())
        .ok();
    assert!(out.stdout().contains("Local."), "{out}");
}
