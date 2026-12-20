use ael_ast::{CoreFileView, RepoPath, resolve::Tier};
use rstest::rstest;

#[test]
fn rust_classification_respects_cargo_crate_root_and_preserves_src_docs() {
    let mut index = ael_langs::builtins().new_index();
    index.insert("Cargo.toml", "[workspace]\nmembers = [\"crates/app\"]\n");
    index.insert(
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[test]]\nname = \"custom\"\npath = \"it/custom.rs\"\n",
    );

    // Production paths: src/docs, src/examples, top-level docs, nested tools/tests without Cargo.toml
    for prod in [
        "crates/app/src/lib.rs",
        "crates/app/src/docs/mod.rs",
        "crates/app/src/docs/manifest.rs",
        "crates/app/src/examples/demo.rs",
        "docs/example.rs",
        "tools/tests/helper.rs",
    ] {
        assert_eq!(
            index.classify_path(prod),
            Tier::Production,
            "expected {prod} to be Production"
        );
        assert!(
            !index.is_test_file(prod),
            "expected {prod} not to be a test"
        );
    }

    // VerificationOnly paths: crate-root tests/benches/examples, *_test.rs, explicit [[test]] target
    for test in [
        "crates/app/tests/smoke.rs",
        "crates/app/benches/perf.rs",
        "crates/app/examples/cli.rs",
        "crates/app/src/foo_test.rs",
        "crates/app/it/custom.rs",
    ] {
        assert_eq!(
            index.classify_path(test),
            Tier::VerificationOnly,
            "expected {test} to be VerificationOnly"
        );
        assert!(index.is_test_file(test), "expected {test} to be a test");
    }

    // Inserting a source file inside src/docs indexes it as Production.
    index.insert("crates/app/src/docs/mod.rs", "pub fn render() {}");
    assert!(index.contains_file("crates/app/src/docs/mod.rs"));
    assert_eq!(
        index.tier("crates/app/src/docs/mod.rs"),
        Some(Tier::Production)
    );

    // Inserting a crate-root test file indexes it as VerificationOnly.
    index.insert("crates/app/tests/smoke.rs", "fn test_smoke() {}");
    assert!(!index.contains_file("crates/app/tests/smoke.rs"));
    assert_eq!(
        index.tier("crates/app/tests/smoke.rs"),
        Some(Tier::VerificationOnly)
    );

    // Updating Cargo.toml dynamically refreshes tiers for existing indexed files.
    index.insert("crates/app/extra/check.rs", "pub fn check() {}");
    assert_eq!(
        index.tier("crates/app/extra/check.rs"),
        Some(Tier::Production)
    );
    index.insert(
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[test]]\nname = \"custom\"\npath = \"it/custom.rs\"\n\n[[test]]\nname = \"extra\"\npath = \"extra/check.rs\"\n",
    );
    assert_eq!(
        index.tier("crates/app/extra/check.rs"),
        Some(Tier::VerificationOnly)
    );
}

#[test]
fn rust_fallback_without_cargo_toml() {
    let index = ael_langs::builtins().new_index();
    assert_eq!(index.classify_path("tests/it.rs"), Tier::VerificationOnly);
    assert_eq!(index.classify_path("benches/b.rs"), Tier::VerificationOnly);
    assert_eq!(index.classify_path("examples/e.rs"), Tier::VerificationOnly);
    assert_eq!(
        index.classify_path("src/foo_test.rs"),
        Tier::VerificationOnly
    );
    assert_eq!(index.classify_path("src/docs/mod.rs"), Tier::Production);
    assert_eq!(index.classify_path("src/examples/mod.rs"), Tier::Production);
}

#[test]
fn foundry_classification_uses_manifest_dirs() {
    let mut index = ael_langs::builtins().new_index();
    index.insert(
        "foundry.toml",
        "[profile.default]\nsrc = \"contracts\"\ntest = \"verify\"\nscript = \"deploy\"\n",
    );
    assert_eq!(index.classify_path("contracts/Vault.sol"), Tier::Production);
    assert_eq!(
        index.classify_path("contracts/Vault.t.sol"),
        Tier::VerificationOnly
    );
    assert_eq!(
        index.classify_path("verify/VaultTest.sol"),
        Tier::VerificationOnly
    );
    assert_eq!(
        index.classify_path("deploy/Deploy.sol"),
        Tier::VerificationOnly
    );
}

#[rstest]
#[case("src/foo.rs", &["src/foo_test.rs"])]
#[case("pkg/foo.go", &["pkg/foo_test.go"])]
#[case("src/foo.ts", &["src/foo.test.ts", "src/foo.spec.ts"])]
#[case("src/foo.tsx", &["src/foo.test.tsx", "src/foo.spec.tsx"])]
#[case("pkg/foo.py", &["pkg/test_foo.py", "pkg/foo_test.py"])]
#[case("src/Foo.java", &["src/FooTest.java", "src/FooTests.java"])]
#[case("src/Foo.sol", &["src/Foo.t.sol"])]
#[case("src/Foo.cs", &["src/FooTest.cs", "src/FooTests.cs"])]
#[case("src/foo.luau", &["src/foo.spec.luau"])]
#[case("src/foo.lua", &["src/foo.spec.lua"])]
#[case("src/foo.c", &["src/foo_test.c", "src/test_foo.c"])]
#[case("src/foo.cu", &["src/foo_test.cu", "src/test_foo.cu"])]
#[case("src/foo.gd", &["src/test_foo.gd", "src/foo_test.gd"])]
fn pack_sibling_test_paths(#[case] file: &str, #[case] expected: &[&str]) {
    let got = ael_langs::builtins().sibling_test_paths(&RepoPath::new(file));
    let expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(got, expected, "sibling_test_paths({file})");
}
