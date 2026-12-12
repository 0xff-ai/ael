//! Public contract of the repository file universe: every in-scope file is listed once and
//! classified once, assets without an adapter included, and `repo_source_files` is its
//! language-bearing subset.

use ael_ast::{LanguageId, RepoFileKind, classify_repo_path, repo_files, repo_source_files};
use ael_testkit::TestRepo;

#[test]
fn repo_files_lists_tracked_and_untracked_in_scope_files_including_assets() {
    let mut repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn a() {}\n")
        .write("src/lib.test.ts", "export {};\n")
        .write(".gitignore", "ignored/\n");
    repo.commit("initial");
    repo.write("spec/Foo.lean", "def foo := 1\n")
        .write("kernels/k.cu", "__global__ void k() {}\n")
        .write("ci/build.yml", "name: ci\n")
        .write("ignored/secret.rs", "pub fn secret() {}\n")
        .write("vendor/dep.rs", "pub fn dep() {}\n")
        .write(".ael/kcl.mod", "[package]\n");

    let files = repo_files(repo.root());

    assert_eq!(
        files.kind("src/lib.rs"),
        Some(RepoFileKind::Source(LanguageId::Rust)),
        "tracked language files are listed"
    );
    assert_eq!(
        files.kind("src/lib.test.ts"),
        Some(RepoFileKind::Test(LanguageId::TypeScript)),
        "test-shaped language files are classified as tests"
    );
    for asset in ["spec/Foo.lean", "kernels/k.cu", "ci/build.yml"] {
        assert_eq!(
            files.kind(asset),
            Some(RepoFileKind::Other),
            "untracked asset {asset} is listed without a language"
        );
    }
    for excluded in ["ignored/secret.rs", "vendor/dep.rs", ".ael/kcl.mod"] {
        assert_eq!(
            files.kind(excluded),
            None,
            "{excluded} is ignored or excluded and is not a repository file"
        );
    }
    assert_eq!(
        files.with_prefix("spec/").collect::<Vec<_>>(),
        ["spec/Foo.lean"]
    );
    assert_eq!(
        repo_source_files(repo.root()),
        ["src/lib.rs", "src/lib.test.ts"],
        "the source listing is the language-bearing subset of the universe"
    );
}

#[test]
fn repo_files_outside_git_walks_the_directory_with_the_same_scope_rules() {
    let repo = TestRepo::non_git();
    repo.write("spec/Foo.lean", "def foo := 1\n")
        .write("src/lib.rs", "pub fn a() {}\n")
        .write("vendor/dep.rs", "pub fn dep() {}\n");

    let files = repo_files(repo.root());

    assert_eq!(files.kind("spec/Foo.lean"), Some(RepoFileKind::Other));
    assert_eq!(
        files.kind("src/lib.rs"),
        Some(RepoFileKind::Source(LanguageId::Rust))
    );
    assert_eq!(files.kind("vendor/dep.rs"), None);
}

#[test]
fn classification_is_a_pure_function_of_the_path() {
    assert_eq!(
        classify_repo_path("spec/Foo.lean"),
        RepoFileKind::Other,
        "a language without an adapter is an asset"
    );
    assert_eq!(
        classify_repo_path("pkg/widget.spec.ts"),
        RepoFileKind::Test(LanguageId::TypeScript)
    );
    assert_eq!(
        classify_repo_path("cmd/main.go").language(),
        Some(LanguageId::Go)
    );
    assert_eq!(classify_repo_path("ci/build.yml").language(), None);
}
