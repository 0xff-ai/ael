use crate::support::TestRepo;
use ael_ast::Role;

#[test]
fn repository_paths_are_lossless() {
    for path in [
        "", "/root", "a//b", "a/.", "../a", "a/../b", "x/", "C:file", "a/C:file", "x\0", "a\\b",
    ] {
        assert!(ael_ast::RepoPath::parse(path).is_err(), "{path:?}");
    }
    assert_eq!(ael_ast::RepoPath::parse("src/λ.rs").unwrap(), "src/λ.rs");
}

#[test]
fn repository_scope_and_classification() {
    let repo = TestRepo::non_git();
    repo.write("spec/Foo.lean", "")
        .write("src/lib.rs", "")
        .write("vendor/dep.rs", "");
    let files = ael_langs::builtins().repo_files(repo.root());
    assert!(files.contains("spec/Foo.lean") && files.contains("src/lib.rs"));
    assert!(!files.contains("vendor/dep.rs"));
    let lang = |id| ael_langs::builtins().language_id(id).unwrap();
    let index = ael_langs::builtins().new_index();
    assert_eq!(
        index.language_for_file("pkg/widget.spec.ts"),
        Some(lang("typescript"))
    );
    assert_eq!(index.classify_path("pkg/widget.spec.ts"), Role::Test);
    assert_eq!(index.language_for_file("cmd/main.go"), Some(lang("go")));
    assert_eq!(index.classify_path("cmd/main.go"), Role::Production);
    assert_eq!(index.language_for_file("spec/Foo.lean"), None);
    assert_eq!(index.language_for_file("ci/build.yml"), None);
    assert_eq!(ael_langs::builtins().language_id("ts"), None);
}
