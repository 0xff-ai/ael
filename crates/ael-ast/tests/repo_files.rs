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
        .write("mix.exs", "defmodule Demo.MixProject do\nend\n")
        .write("_build/lib/demo.ex", "defmodule Demo do\nend\n")
        .write(".ael/kcl.mod", "[package]\n");

    let files = repo_files(repo.root());

    for included in [
        "src/lib.rs",
        "src/lib.test.ts",
        "spec/Foo.lean",
        "kernels/k.cu",
        "ci/build.yml",
        "mix.exs",
    ] {
        assert!(
            files.contains(included),
            "{included} is in scope and listed"
        );
    }
    for excluded in [
        "ignored/secret.rs",
        "vendor/dep.rs",
        "_build/lib/demo.ex",
        ".ael/kcl.mod",
    ] {
        assert!(
            !files.contains(excluded),
            "{excluded} is ignored or excluded and is not a repository file"
        );
    }
    assert!(files.any_match("spec/**"));
    assert!(!files.any_match("missing/**"));
    assert_eq!(
        files.with_prefix("spec/").collect::<Vec<_>>(),
        ["spec/Foo.lean"]
    );
    assert_eq!(
        repo_source_files(repo.root()),
        ["src/lib.rs", "src/lib.test.ts"],
        "the source listing excludes mix.exs and is the language-bearing subset"
    );
}

#[test]
fn repo_files_outside_git_walks_the_directory_with_the_same_scope_rules() {
    let repo = TestRepo::non_git();
    repo.write("spec/Foo.lean", "def foo := 1\n")
        .write("src/lib.rs", "pub fn a() {}\n")
        .write("vendor/dep.rs", "pub fn dep() {}\n");

    let files = repo_files(repo.root());

    assert!(files.contains("spec/Foo.lean"));
    assert!(files.contains("src/lib.rs"));
    assert!(!files.contains("vendor/dep.rs"));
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
        classify_repo_path("cmd/main.go"),
        RepoFileKind::Source(LanguageId::Go)
    );
    assert_eq!(classify_repo_path("ci/build.yml"), RepoFileKind::Other);
    assert_eq!(classify_repo_path("mix.exs"), RepoFileKind::Other);
    assert_eq!(
        classify_repo_path("lib/my_app/billing.ex"),
        RepoFileKind::Source(LanguageId::Elixir)
    );
    assert_eq!(
        classify_repo_path("test/my_app/billing_test.exs"),
        RepoFileKind::Test(LanguageId::Elixir)
    );
}
