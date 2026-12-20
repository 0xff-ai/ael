use ael_ast::{RepoPath, resolve::Role};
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
            Role::Production,
            "expected {prod} to be Production"
        );
        assert!(
            !index.is_test_file(prod),
            "expected {prod} not to be a test"
        );
    }

    // Test paths: crate-root tests/benches, *_test.rs, *_bench.rs, explicit [[test]]/[[bench]] target
    for test in [
        "crates/app/tests/smoke.rs",
        "crates/app/benches/perf.rs",
        "crates/app/src/foo_test.rs",
        "crates/app/src/foo_bench.rs",
        "crates/app/it/custom.rs",
    ] {
        assert_eq!(
            index.classify_path(test),
            Role::Test,
            "expected {test} to be Test"
        );
        assert!(index.is_test_file(test), "expected {test} to be a test");
    }

    // Irrelevant paths: crate-root examples, explicit [[example]] target
    let irrelevant = "crates/app/examples/cli.rs";
    assert_eq!(
        index.classify_path(irrelevant),
        Role::Irrelevant,
        "expected {irrelevant} to be Irrelevant"
    );
    assert!(index.is_irrelevant_file(irrelevant));
    assert!(!index.is_test_file(irrelevant));

    // Inserting a source file inside src/docs indexes it as Production.
    index.insert("crates/app/src/docs/mod.rs", "pub fn render() {}");
    assert!(index.contains_file("crates/app/src/docs/mod.rs"));
    assert_eq!(
        index.role("crates/app/src/docs/mod.rs"),
        Some(Role::Production)
    );

    // Inserting a crate-root test file indexes it as Test.
    index.insert("crates/app/tests/smoke.rs", "fn test_smoke() {}");
    assert!(!index.contains_file("crates/app/tests/smoke.rs"));
    assert_eq!(index.role("crates/app/tests/smoke.rs"), Some(Role::Test));

    // Irrelevant files are classified but not indexed as production or test.
    index.insert("crates/app/examples/cli.rs", "fn main() {}");
    assert!(!index.contains_file("crates/app/examples/cli.rs"));
    assert_eq!(
        index.role("crates/app/examples/cli.rs"),
        Some(Role::Irrelevant)
    );
    assert!(
        !index
            .verification_files()
            .any(|f| f == "crates/app/examples/cli.rs")
    );

    // Updating Cargo.toml dynamically refreshes roles for existing indexed files.
    index.insert("crates/app/extra/check.rs", "pub fn check() {}");
    assert_eq!(
        index.role("crates/app/extra/check.rs"),
        Some(Role::Production)
    );
    index.insert(
        "crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[test]]\nname = \"custom\"\npath = \"it/custom.rs\"\n\n[[test]]\nname = \"extra\"\npath = \"extra/check.rs\"\n",
    );
    assert_eq!(index.role("crates/app/extra/check.rs"), Some(Role::Test));
}

#[test]
fn rust_fallback_without_cargo_toml() {
    let index = ael_langs::builtins().new_index();
    assert_eq!(index.classify_path("tests/it.rs"), Role::Test);
    assert_eq!(index.classify_path("benches/b.rs"), Role::Test);
    assert_eq!(index.classify_path("examples/e.rs"), Role::Irrelevant);
    assert_eq!(index.classify_path("src/foo_test.rs"), Role::Test);
    assert_eq!(index.classify_path("src/docs/mod.rs"), Role::Production);
    assert_eq!(index.classify_path("src/examples/mod.rs"), Role::Production);
}

#[test]
fn foundry_classification_uses_manifest_dirs() {
    let mut index = ael_langs::builtins().new_index();
    index.insert(
        "foundry.toml",
        "[profile.default]\nsrc = \"contracts\"\ntest = \"verify\"\nscript = \"deploy\"\n",
    );
    assert_eq!(index.classify_path("contracts/Vault.sol"), Role::Production);
    assert_eq!(index.classify_path("contracts/Vault.t.sol"), Role::Test);
    assert_eq!(index.classify_path("verify/VaultTest.sol"), Role::Test);
    assert_eq!(index.classify_path("deploy/Deploy.sol"), Role::Irrelevant);
}

#[test]
fn typescript_classification_separates_tests_declarations_and_irrelevant_files() {
    let index = ael_langs::builtins().new_index();

    for prod in [
        "src/app.ts",
        "src/app.tsx",
        "src/types.d.ts",
        "src/types.d.mts",
        "src/types.d.cts",
        "myvite.config.ts",
    ] {
        assert_eq!(
            index.classify_path(prod),
            Role::Production,
            "expected {prod} to be Production"
        );
        assert!(!index.is_test_file(prod) && !index.is_irrelevant_file(prod));
    }

    for test in [
        "src/app.test.ts",
        "src/app.spec.tsx",
        "src/__tests__/app.ts",
        "e2e/login.ts",
        "tests/helper.ts",
    ] {
        assert_eq!(
            index.classify_path(test),
            Role::Test,
            "expected {test} to be Test"
        );
        assert!(index.is_test_file(test));
    }

    for irrelevant in [
        "src/Button.stories.tsx",
        "vite.config.ts",
        "vitest.config.mts",
        "playwright.config.ts",
        "eslint.config.js",
        ".eslintrc.cjs",
        "hardhat.config.ts",
    ] {
        assert_eq!(
            index.classify_path(irrelevant),
            Role::Irrelevant,
            "expected {irrelevant} to be Irrelevant"
        );
        assert!(index.is_irrelevant_file(irrelevant));
        assert!(!index.is_test_file(irrelevant));
    }

    assert!(index.suggested_ignore("src/types.d.ts").is_some());
    assert!(index.suggested_ignore("vite.config.ts").is_none());
}

#[test]
fn foundry_scripts_and_hardhat_config_are_irrelevant() {
    let mut index = ael_langs::builtins().new_index();
    index.insert(
        "foundry.toml",
        "[profile.default]\nsrc = \"contracts\"\ntest = \"verify\"\nscript = \"deploy\"\n",
    );
    assert_eq!(index.classify_path("contracts/Vault.sol"), Role::Production);
    assert_eq!(index.classify_path("verify/VaultTest.sol"), Role::Test);
    assert_eq!(index.classify_path("deploy/Deploy.sol"), Role::Irrelevant);
    assert_eq!(
        index.classify_path("contracts/hardhat.config.ts"),
        Role::Irrelevant
    );
    assert_eq!(
        index.suggested_ignore("lib/forge-std/src/Test.sol"),
        Some("lib/**".to_owned())
    );
}

#[test]
fn production_files_carry_per_symbol_test_roles_for_declarations_and_imports() {
    let mut index = ael_langs::builtins().new_index();
    index.insert("src/tx.rs", "pub struct Tx;\n");
    index.insert(
        "src/db.rs",
        "use crate::tx::Tx;\npub fn open() {}\n#[cfg(test)]\nuse crate::tx::Tx as DirectTestImport;\n#[cfg(test)]\nmod tests {\n    use crate::tx::Tx;\n    pub fn helper() {}\n    #[test]\n    fn opens_with_tx() {}\n}\n",
    );
    assert_eq!(index.classify_path("src/db.rs"), Role::Production);
    assert!(index.contains_file("src/db.rs"));
    let spans = index.file("src/db.rs");
    let open = spans.iter().find(|s| s.name == "open").unwrap();
    assert_eq!(open.role(), Role::Production);
    let helper = spans.iter().find(|s| s.name == "helper").unwrap();
    assert_eq!(helper.role(), Role::Test);
    assert!(helper.is_test());
    let smoke = spans.iter().find(|s| s.name == "opens_with_tx").unwrap();
    assert_eq!(smoke.role(), Role::Test);
    let test_imports: Vec<_> = spans
        .iter()
        .filter(|s| s.is_import() && s.role() == Role::Test)
        .collect();
    assert!(
        test_imports.len() >= 2,
        "expected cfg(test) imports tagged Role::Test: {spans:?}"
    );
    // Production import queries skip per-symbol test imports generically.
    let production_imports: Vec<_> = index.file_imports("src/db.rs").collect();
    assert_eq!(production_imports.len(), 1);
    assert_eq!(production_imports[0].start_line(), 1);
    // Verifier candidates still include inline test declarations.
    assert!(
        index
            .file_verification_spans("src/db.rs")
            .iter()
            .any(|s| s.name == "opens_with_tx" && s.is_test())
    );
}

#[test]
fn test_and_irrelevant_files_are_indexed_by_role() {
    let mut index = ael_langs::builtins().new_index();
    index.insert("src/app.ts", "export function run() {}\n");
    index.insert("src/app.test.ts", "test('works', () => {});\n");
    index.insert("vite.config.ts", "export default {};\n");

    assert!(index.contains_file("src/app.ts"));
    assert!(!index.contains_file("src/app.test.ts"));
    assert_eq!(index.role("src/app.test.ts"), Some(Role::Test));
    assert!(index.verification_files().any(|f| f == "src/app.test.ts"));

    assert!(!index.contains_file("vite.config.ts"));
    assert_eq!(index.role("vite.config.ts"), Some(Role::Irrelevant));
    assert!(!index.verification_files().any(|f| f == "vite.config.ts"));
    assert!(index.file("vite.config.ts").is_empty());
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
#[case("lib/foo.ex", &["test/foo_test.exs"])]
#[case("apps/core/lib/foo/bar.ex", &["apps/core/test/foo/bar_test.exs"])]
fn pack_sibling_test_paths(#[case] file: &str, #[case] expected: &[&str]) {
    let got = ael_langs::builtins().sibling_test_paths(&RepoPath::new(file));
    let expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(got, expected, "sibling_test_paths({file})");
}
