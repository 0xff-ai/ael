use crate::support::TestRepo;
use ael_ast::RepoFileKind::*;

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
    assert_eq!(
        ael_langs::builtins().classify_repo_path("pkg/widget.spec.ts"),
        Test(lang("typescript"))
    );
    assert_eq!(
        ael_langs::builtins().classify_repo_path("cmd/main.go"),
        Source(lang("go"))
    );
    assert_eq!(
        ael_langs::builtins().classify_repo_path("spec/Foo.lean"),
        Other
    );
    assert_eq!(
        ael_langs::builtins().classify_repo_path("ci/build.yml"),
        Other
    );
    assert_eq!(ael_langs::builtins().language_id("ts"), None);
}
