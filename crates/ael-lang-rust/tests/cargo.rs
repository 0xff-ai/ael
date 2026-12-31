use std::sync::LazyLock;

use ael_ast::{
    Registry,
    resolve::{ResolutionIssue, Role},
    test_support::TestIndex,
};
use ael_testkit::fixture;
use rstest::rstest;

static REGISTRY: LazyLock<Registry> =
    LazyLock::new(|| Registry::from_pack(ael_lang_rust::register));

const APP: &str = "crates/app/src/lib.rs";
const BUILD: &str = "crates/app/build.rs";
const TEST: &str = "crates/app/tests/check.rs";
const BENCH: &str = "crates/app/benches/perf.rs";
const SECRET: &str = "crates/secret/src/lib.rs";
const OTHER: &str = "crates/other/src/lib.rs";
const TOKEN: &str = "pub struct Token;";

fn app(toml: &str) -> TestIndex {
    REGISTRY.test_index(&[
        (
            "crates/app/Cargo.toml",
            &format!("[package]\nname='app'\n{toml}"),
        ),
        (SECRET, TOKEN),
        (OTHER, TOKEN),
    ])
}

#[rstest]
#[case(BUILD, "my_serde", "serde")]
#[case(BUILD, "wire", "build-wire")]
#[case(APP, "wire", "runtime-wire")]
#[case(TEST, "escape", "escape")]
#[case(APP, "http_util", "http_util")]
#[case(TEST, "remote", "remote-lib")]
#[case(APP, "local", "local")]
fn dependencies(#[case] file: &str, #[case] alias: &str, #[case] package: &str) {
    let mut i = REGISTRY.fixture_index(&fixture!("dependencies"));
    i.insert(file, &format!("use {alias}::Token;"));
    let span = if file.starts_with("crates/app/tests/") || file.starts_with("crates/app/benches/") {
        i.file_verification_imports(file).first().unwrap()
    } else {
        i.file_imports(file).next().unwrap()
    };
    let r = i.resolve_import(span);
    assert!(r.files.is_empty());
    assert_eq!(r.external.len(), 1);
    assert_eq!(r.external[0].import.specifier(), package);
    i.replace_file(BUILD, "use local::Token;");
    assert_eq!(i.imports(BUILD), [vec![SECRET]]);
}

#[test]
fn proc_macro_token_trees_and_undeclared_crates_do_not_resolve() {
    let macros = "crates/macros/src/lib.rs";
    let expr = "crates/parser/src/grammar/expr.rs";
    let mut i = REGISTRY.test_index(&[
        ("Cargo.toml", "[workspace]\nmembers=['crates/*']"),
        ("crates/macros/Cargo.toml", "[package]\nname='macros'"),
        (macros, "pub fn render() { let _ = quote! { ::hir_ty::next_solver::DbInterner }; }\npub fn opaque() { let _ = codegen! { if ok { use hir_ty::DbInterner; } }; }\nuse hir_ty::DbInterner;\n"),
        ("crates/hir-ty/Cargo.toml", "[package]\nname='hir-ty'"),
        ("crates/hir-ty/src/lib.rs", "pub struct DbInterner;"),
        ("crates/parser/Cargo.toml", "[package]\nname='parser'"),
        ("crates/parser/src/lib.rs", "pub mod grammar;"),
        ("crates/parser/src/grammar/mod.rs", "pub mod paths; pub mod expr;"),
        ("crates/parser/src/grammar/paths.rs", "pub struct P;"),
        (expr, "use crate::grammar::paths::P;\npub fn f(_: paths::P) {}\n"),
        ("crates/paths/Cargo.toml", "[package]\nname='paths'"),
        ("crates/paths/src/lib.rs", "pub struct P;"),
    ]);
    let imports: Vec<_> = i.file_imports(macros).collect();
    assert_eq!(imports.len(), 1, "{imports:?}");
    assert_eq!(imports[0].start_line(), 3);
    assert_eq!(i.imports(macros), [Vec::<String>::new()]);
    assert_eq!(
        i.imports(expr),
        [
            vec!["crates/parser/src/grammar/paths.rs".to_owned()],
            vec![]
        ]
    );
    i.replace_file(
        "crates/macros/Cargo.toml",
        "[package]\nname='macros'\n[dependencies]\nhir-ty={path='../hir-ty'}",
    );
    i.replace_file(
        "crates/parser/Cargo.toml",
        "[package]\nname='parser'\n[dependencies]\npaths={path='../paths'}",
    );
    assert_eq!(
        i.imports(macros),
        [vec!["crates/hir-ty/src/lib.rs".to_owned()]]
    );
    assert_eq!(
        i.imports(expr),
        [
            vec!["crates/parser/src/grammar/paths.rs".to_owned()],
            vec!["crates/paths/src/lib.rs".to_owned()]
        ]
    );
}

#[test]
fn dev_dependencies_are_scoped_to_test_and_cfg_test_units() {
    let inline = "crates/app/src/inner.rs";
    let tests_mod = "crates/app/src/tests.rs";
    let tests_helper = "crates/app/src/tests/helper.rs";
    let i = REGISTRY.test_index(&[
        ("Cargo.toml", "[workspace]\nmembers=['crates/*']"),
        ("crates/app/Cargo.toml", "[package]\nname='app'\n[dev-dependencies]\nsecret={path='../secret'}"),
        (APP, "use secret::Token;\npub fn prod() {}\n#[cfg(test)]\nmod tests {\n    use secret::Token;\n}\n"),
        (inline, "#![cfg(test)]\nuse secret::Token;\n"),
        (TEST, "use secret::Token;\n#[test] fn smoke() {}\n"),
        (BENCH, "use secret::Token;\nfn perf() {}\n"),
        (tests_mod, "use secret::Token;\n"),
        (tests_helper, "use secret::Token;\n"),
        (SECRET, TOKEN),
        ("crates/secret/Cargo.toml", "[package]\nname='secret'"),
    ]);
    // Production imports ignore dev-dependencies; cfg(test) items resolve as Role::Test.
    assert_eq!(i.imports(APP), [Vec::<String>::new()]);
    assert_eq!(i.classify_path(inline), Role::Production);
    assert!(i.imports(inline).is_empty());
    for file in [APP, inline] {
        let test_imports: Vec<_> = i
            .file(file)
            .iter()
            .filter(|s| s.is_import() && s.role() == Role::Test)
            .collect();
        assert_eq!(test_imports.len(), 1, "{file}");
        assert_eq!(
            i.resolve_import_targets(test_imports[0]),
            [SECRET.to_owned()],
            "{file}"
        );
    }
    for file in [TEST, BENCH, tests_mod, tests_helper] {
        assert_eq!(i.classify_path(file), Role::Test, "{file}");
        assert!(!i.contains_file(file), "{file}");
        let got: Vec<_> = i
            .file_verification_imports(file)
            .iter()
            .map(|s| i.resolve_import_targets(s))
            .collect();
        assert_eq!(got, [vec![SECRET.to_owned()]], "{file}");
    }
}

#[test]
fn cfg_test_module_files_and_their_children_are_test_code() {
    let index = REGISTRY.test_index(&[
        (
            "Cargo.toml",
            "[package]\nname='demo'\nversion='0.1.0'\n[dependencies]\nhttp='1'",
        ),
        (
            "src/lib.rs",
            "pub mod ui;\npub mod shared;\n#[cfg(test)]\n#[path = \"shared.rs\"]\nmod shared_tests;\n",
        ),
        (
            "src/ui/mod.rs",
            "pub fn draw() {}\n#[cfg(test)]\nmod tests;\n#[cfg(all(test, unix))]\nmod draw_tests;\n",
        ),
        (
            "src/ui/tests.rs",
            "use http::StatusCode;\nmod helpers;\nuse super::draw;\n#[test]\nfn ok() { let _ = draw(); assert!(StatusCode::OK.is_success()); }\n",
        ),
        ("src/ui/tests/helpers.rs", "use http::Request;\n"),
        ("src/ui/draw_tests.rs", "use http::HeaderMap;\n"),
        ("src/shared.rs", "use http::Method;\npub fn shared() {}\n"),
    ]);
    for file in [
        "src/ui/tests.rs",
        "src/ui/tests/helpers.rs",
        "src/ui/draw_tests.rs",
    ] {
        assert_eq!(index.role(file), Some(Role::Test), "{file}");
        assert!(!index.contains_file(file), "{file}");
        assert_eq!(index.classify_path(file), Role::Production, "{file}");
        assert!(index.file_imports(file).next().is_none(), "{file}");
        assert!(!index.file_verification_imports(file).is_empty(), "{file}");
    }
    // Also declared outside test code: stays production code.
    assert_eq!(index.role("src/shared.rs"), Some(Role::Production));
    assert!(index.contains_file("src/shared.rs"));
    assert_eq!(index.file_imports("src/shared.rs").count(), 1);
    assert_eq!(index.role("src/ui/mod.rs"), Some(Role::Production));
}

#[test]
fn cfg_test_module_files_follow_parent_layout_inline_modules_and_paths() {
    let index = REGISTRY.test_index(&[
        (
            "src/lib.rs",
            "pub mod ui;\npub mod custom;\npub mod nested;\n",
        ),
        ("src/ui.rs", "#[cfg(test)]\nmod tests;\n"),
        ("src/ui/tests.rs", "use http::StatusCode;\nmod helpers;\n"),
        ("src/ui/tests/helpers.rs", "use http::Request;\n"),
        (
            "src/custom/mod.rs",
            "#[cfg(test)]\n#[path = \"checks/custom.rs\"]\nmod tests;\n",
        ),
        ("src/custom/checks/custom.rs", "mod helpers;\n"),
        ("src/custom/checks/custom/helpers.rs", "use http::Uri;\n"),
        (
            "src/nested/mod.rs",
            "#[cfg(test)]\nmod inner { mod tests; }\n",
        ),
        ("src/nested/inner/tests.rs", "use http::Method;\n"),
    ]);
    for file in [
        "src/ui/tests.rs",
        "src/ui/tests/helpers.rs",
        "src/custom/checks/custom.rs",
        "src/custom/checks/custom/helpers.rs",
        "src/nested/inner/tests.rs",
    ] {
        assert_eq!(index.role(file), Some(Role::Test), "{file}");
        assert!(!index.contains_file(file), "{file}");
        assert!(index.file_imports(file).next().is_none(), "{file}");
    }
    for file in ["src/ui.rs", "src/custom/mod.rs", "src/nested/mod.rs"] {
        assert_eq!(index.role(file), Some(Role::Production), "{file}");
    }
}

#[test]
fn alias_scope() {
    let mut i = app("[dependencies]\nsneaky={package='real-secret',path='../secret'}");
    i.insert("crates/secret/Cargo.toml", "[package]\nname='real-secret'");
    i.insert(APP, "use sneaky::Token;");
    i.replace_file(OTHER, "use sneaky::Token;");
    assert!(i.imports(OTHER)[0].is_empty());
    assert_eq!(i.imports(APP), [vec![SECRET]]);
    i.insert("crates/sneaky/src/lib.rs", TOKEN);
    assert_eq!(i.imports(APP), [vec![SECRET]]);
    i.remove_file(SECRET);
    assert!(i.imports(APP)[0].is_empty());
}

#[test]
fn custom_library() {
    let mut i =
        app("[lib]\nname='shared'\npath='lib.rs'\n[dependencies]\nsecret={path='../secret'}");
    let root = "crates/app/lib.rs";
    let inner = "crates/app/inner.rs";
    i.insert(root, "pub mod inner; pub struct Root;");
    i.insert(inner, "use super::Root; pub struct Token;");
    i.insert("crates/shared/src/lib.rs", "pub struct Root;");
    for path in ["src/main.rs", "tests/check.rs"] {
        let file = format!("crates/app/{path}");
        i.insert(&file, "use shared::Root; use shared::inner::Token;");
        let got: Vec<_> = if path.starts_with("src/") {
            i.imports(&file)
        } else {
            i.file_verification_imports(&file)
                .iter()
                .map(|s| i.resolve_import_targets(s))
                .collect()
        };
        assert_eq!(got, [vec![root], vec![inner]]);
    }
    let example = "crates/app/examples/demo.rs";
    i.insert(example, "use shared::Root; use shared::inner::Token;");
    assert!(!i.contains_file(example));
    assert!(i.file_verification_imports(example).is_empty());
    assert_eq!(i.imports(inner), [vec![root]]);
    let manifest = "crates/secret/Cargo.toml";
    i.insert("crates/secret/inner.rs", TOKEN);
    i.insert(APP, "use secret::inner;");
    for dir in ["one", "two"] {
        let base = format!("crates/secret/{dir}");
        let child = format!("{base}/inner.rs");
        i.insert(&format!("{base}/mod.rs"), "pub mod inner;");
        i.insert(&child, TOKEN);
        let src = format!("[package]\nname='secret'\n[lib]\npath='{dir}/mod.rs'");
        i.replace_file(manifest, &src);
        assert_eq!(i.imports(APP), [vec![child]]);
    }
}

#[test]
fn nested_workspace() {
    let fixture = fixture!("nested_workspace");
    REGISTRY.assert_cold_matches_incremental(&fixture);
    let mut i = REGISTRY.fixture_index(&fixture);
    let workspace = "crates/Cargo.toml";
    assert_eq!(i.imports(APP), [vec!["src/lib.rs"]]);
    let before = i.clone();
    i.replace_file(workspace, "[workspace.dependencies]\napi='1'");
    assert!(!i.same_state(&before));
    assert!(i.imports(APP)[0].is_empty());
}

#[test]
fn platform_alternatives() {
    let fixture = fixture!("platform_alternatives");
    REGISTRY.assert_cold_matches_incremental(&fixture);
    let i = REGISTRY.fixture_index(&fixture);
    let r = i.resolve_import(i.file_imports(APP).next().unwrap());
    let mut files = i.imports(APP).remove(0);
    files.sort();
    assert_eq!(files, [OTHER, SECRET]);
    assert_eq!(r.external.len(), 1);
    assert_eq!(r.external[0].import.specifier(), "remote-wire");
}

#[test]
fn library_identifier() {
    let mut i =
        app("[dependencies]\nsecret={path='../secret'}\nalias={package='secret',path='../secret'}");
    for dir in ["secret", "other"] {
        let src = format!("[package]\nname='{dir}'\n[lib]\nname='wire'");
        i.insert(&format!("crates/{dir}/Cargo.toml"), &src);
    }
    i.insert(APP, "use wire::Token; use secret::Token; use alias::Token;");
    assert_eq!(i.imports(APP), [vec![SECRET], vec![], vec![SECRET]]);
}

#[test]
fn inheritance() {
    let mut i = app("[dependencies]
normal={workspace=true,package='secret'}
[dev-dependencies]
alias={workspace=true,package='secret'}
[target.'cfg(unix)'.build-dependencies]
alias={workspace=true,package='secret'}");
    let root = "Cargo.toml";
    i.insert(
        root,
        "[workspace.dependencies]\nsecret={path='crates/secret'}",
    );
    i.insert(APP, "use normal::Token; use alias::Token;");
    assert_eq!(i.imports(APP), [vec![SECRET], vec![]]);
    i.insert(TEST, "use alias::Token;");
    let test_targets: Vec<_> = i
        .file_verification_imports(TEST)
        .iter()
        .map(|s| i.resolve_import_targets(s))
        .collect();
    assert_eq!(test_targets, [vec![SECRET]]);
    i.insert(BUILD, "use alias::Token;");
    assert_eq!(i.imports(BUILD), [vec![SECRET]]);
    let invalid = "[package]\nname='app'\n[dependencies]\nwire={workspace=true,package=42}";
    i.replace_file(root, invalid);
    assert!(
        i.manifest_issues()
            .any(|e| e.path.as_str() == root && !e.message.is_empty())
    );
}

#[test]
fn rejected_workspace_blocks_dependency_inheritance() {
    let mut index = REGISTRY.test_index(&[]);
    let manifest = "[package]\nname='app'\n[dependencies]\ndep.workspace = true";
    index.insert("Cargo.toml", "[workspace");
    index.insert("app/Cargo.toml", manifest);
    index.insert("app/src/lib.rs", "use dep::Thing;");
    let span = index.file_imports("app/src/lib.rs").next().unwrap();
    let issues = index.resolve_import_outcome(span).issues;
    assert!(matches!(
        issues.as_slice(),
        [ResolutionIssue::Unresolved { .. }]
    ));
}

mod suite {
    use super::REGISTRY;

    use std::collections::BTreeSet;

    use ael_ast::{
        ReexportHop, ResolvedImportTarget, SymbolKind as K, SymbolSpan,
        resolve::ResolutionIssue,
        test_support::{assert_decls, find_symbol},
    };
    use ael_testkit::fixture;
    use rstest::rstest;

    #[test]
    fn derives_rust_module_paths_and_normalizes_declaration_headers() {
        for (file, module) in [
            ("src/lib.rs", "crate"),
            ("src/main.rs", "crate"),
            ("src/graph.rs", "crate::graph"),
            ("src/graph/mod.rs", "crate::graph"),
            ("src/a/b.rs", "crate::a::b"),
            ("tests/integration.rs", "tests::integration"),
        ] {
            let index = REGISTRY.test_index(&[(file, "mod nested { fn local() {} }\n")]);
            let nested = format!("{module}::nested::local");
            if file.starts_with("tests/") {
                let found = index.resolve_verification_target_in(Some(file), &nested);
                assert_eq!(found.len(), 1);
                assert_eq!(found[0].canonical_name(), nested);
                continue;
            }
            let root = index.resolve(module).next().unwrap();
            assert_eq!(
                (root.kind(), root.start_line(), root.end_line()),
                (K::Module, 1, 1)
            );
            assert_eq!(
                index.resolve(&nested).next().unwrap().canonical_name(),
                nested
            );
            assert_eq!(index.resolve("local").count(), 1);
        }
        let normalized = REGISTRY.extract_symbols("./src/lib.rs".as_ref(), "pub fn init() {}\n");
        assert_eq!(normalized[0].module_path, "crate");
        assert_eq!(normalized[0].file.as_str(), "src/lib.rs");
        let source = "use crate::x;\npub struct Api<T> { value: T }\nimpl<T> Api<T> {\n    pub fn run(\n        &self, n: [u8; 2]\n    ) -> u8 { n[0] }\n}";
        let syms = REGISTRY.extract_symbols("api.rs".as_ref(), source);
        let headers: Vec<_> = syms.iter().map(SymbolSpan::signature).collect();
        assert_eq!(
            headers,
            [
                None,
                None,
                Some("pub struct Api<T>"),
                Some("pub fn run(&self, n: [u8; 2]) -> u8")
            ]
        );
    }

    #[test]
    fn extracts_rust_enriched_kinds_and_skips_function_locals() {
        let src = r#"
    use crate::error::LockResultExt;
    use crate::tree_store::page_store::{header, page_manager};
    pub const MAX_PAGES: usize = 1024;
    pub static ENGINE_STATE: u64 = 0;
    pub struct Database<B> { backend: B }
    pub enum Mode { Read, Write }
    pub trait Storage { fn sync(&self); }
    pub type PageId = u64;
    impl<B> Database<B> {
        pub const VERSION: u32 = 1;
        pub fn open() {
            const LOCAL_ONLY: usize = 9;
            fn inner_local() {}
            let _ = LOCAL_ONLY;
            inner_local();
        }
        pub fn compact(&mut self) {}
    }
    impl Drop for Database<()> { fn drop(&mut self) {} }
    #[test]
    fn test_smoke() {}
    pub fn helper() {}
    "#;
        let syms = REGISTRY.extract_symbols("src/db.rs".as_ref(), src);
        assert_decls(
            &syms,
            &[
                (K::Struct, "Database", Some(true)),
                (K::Enum, "Mode", Some(true)),
                (K::Trait, "Storage", Some(true)),
                (K::Method, "Storage::sync", None),
                (K::TypeAlias, "PageId", Some(true)),
                (K::Const, "MAX_PAGES", Some(true)),
                (K::Const, "Database::VERSION", Some(true)),
                (K::Static, "ENGINE_STATE", Some(true)),
                (K::Method, "Database::open", None),
                (K::Method, "Database::compact", None),
                (K::Method, "Database::drop", None),
                (K::Function, "helper", Some(true)),
                (K::Function, "test_smoke", None),
            ],
            &["LOCAL_ONLY", "inner_local"],
        );
        assert!(!find_symbol(&syms, K::Function, "helper").is_test());
        assert!(find_symbol(&syms, K::Function, "test_smoke").is_test());
        let names = syms.iter().filter(|s| s.is_import()).map(|s| {
            assert_eq!(s.import_ref().unwrap().language_id().as_str(), "rust");
            s.qualified.as_str()
        });
        assert!(names.eq([
            "crate::error::LockResultExt",
            "crate::tree_store::page_store::header",
            "crate::tree_store::page_store::page_manager",
        ]));
    }

    #[test]
    fn test_attributes_of_common_and_custom_harnesses_mark_tests() {
        let syms = REGISTRY.extract_symbols(
            "src/db.rs".as_ref(),
            "#[test_log::test] fn logged() {}\n\
             #[test_log::test(tokio::test)] async fn logged_async() {}\n\
             #[googletest::test] fn matched() {}\n\
             #[sqlx::test(migrations = \"./m\")] async fn migrated() {}\n\
             #[my_custom_harness::test] fn custom() {}\n\
             #[wasm_bindgen_test::wasm_bindgen_test] fn wasm() {}\n\
             #[rstest::rstest] fn param() {}\n\
             #[test_case::test_case(1)] fn case_fn() {}\n\
             #[test_case::test_matrix([1, 2])] fn matrix() {}\n\
             #[tracing::instrument] fn production() {}\n\
             #[test_helper] fn helper() {}\n",
        );
        let tests: Vec<_> = syms
            .iter()
            .filter(|s| s.is_test())
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(
            tests,
            [
                "logged",
                "logged_async",
                "matched",
                "migrated",
                "custom",
                "wasm",
                "param",
                "case_fn",
                "matrix",
            ]
        );
    }

    #[test]
    fn rust_inline_mod_imports_and_cfg_test_isolation() {
        let inline = REGISTRY.test_index(&[
            ("src/other.rs", "pub struct Thing;\n"),
            ("src/host.rs", "use crate::other::{self, Thing as T};\nmod nested {\n    use super::super::other::Thing;\n}\n"),
        ]);
        assert_eq!(inline.imports("src/host.rs"), vec![vec!["src/other.rs"]; 3]);

        let cfg = REGISTRY.test_index(&[
            ("src/tx.rs", "pub struct Tx;\n"),
            ("src/store.rs", "pub struct Store;\n"),
            ("src/db.rs", "use crate::store::Store;\npub fn open() {}\n#[cfg(test)]\nuse crate::tx::Tx as DirectTestImport;\n#[cfg(test)]\nmod tests {\n    use crate::tx::Tx;\n    #[test]\n    fn opens_with_tx() {}\n}\n"),
        ]);
        assert!(
            cfg.imports("src/db.rs")
                .iter()
                .flatten()
                .map(String::as_str)
                .eq(["src/store.rs"])
        );
        assert!(
            cfg.file("src/db.rs")
                .iter()
                .filter(|s| s.is_test())
                .map(SymbolSpan::canonical_name)
                .any(|s| s == "crate::db::tests::opens_with_tx")
        );

        let vis_src = "pub fn real_api() {}\n#[cfg(test)]\npub fn direct_test_helper() {}\n#[cfg(test)]\npub mod test_helpers {\n    pub struct FakeClock;\n    impl FakeClock { pub fn now() -> u64 { 0 } }\n    pub fn make_fixture() {}\n}\n";
        let syms = REGISTRY.extract_symbols("src/lib.rs".as_ref(), vis_src);
        for name in
            "real_api direct_test_helper test_helpers FakeClock now make_fixture".split_whitespace()
        {
            let public = name == "real_api";
            let sym = syms.iter().find(|s| s.name == name).expect(name);
            assert_eq!(
                (sym.is_public(), sym.is_public_declaration()),
                (public, public),
                "{name}"
            );
        }
    }

    #[test]
    fn cargo_workspace_crate_isolation_and_cross_crate_imports() {
        let mut index = REGISTRY.test_index(&[]);
        for (member, val) in [("a", 1), ("b", 2)] {
            let root = format!("crates/{member}/src");
            index.insert(
                &format!("{root}/lib.rs"),
                &format!(
                    "pub mod util; pub mod worker; pub const ROOT_ITEM: u32 = {val}; use crate::util;"
                ),
            );
            index.insert(&format!("{root}/util.rs"), "pub fn helper() {}");
            index.insert(&format!("{root}/worker.rs"), "use crate::util::helper; use crate::ROOT_ITEM; pub fn run() { helper(); let _ = ROOT_ITEM; }");
        }
        for member in ["a", "b"] {
            let root = format!("crates/{member}/src");
            let util = format!("{root}/util.rs");
            let lib = format!("{root}/lib.rs");
            assert_eq!(
                index.file(&util)[0].module_path,
                format!("crates::{member}::src::util")
            );
            assert_eq!(index.imports(&lib), vec![vec![util.clone()]]);
            assert_eq!(
                index.imports(&format!("{root}/worker.rs")),
                vec![vec![util], vec![lib]]
            );
        }

        let cross_dir = fixture!("cross_crate");
        REGISTRY.assert_cold_matches_incremental(&cross_dir);
        let cross = REGISTRY.fixture_index(&cross_dir);
        assert_eq!(
            cross.imports("crates/ael-cli/src/main.rs"),
            vec![
                vec!["crates/ael-mcp/src/server.rs"],
                vec!["crates/ael-mcp/src/lib.rs", "crates/ael-mcp/src/server.rs"],
                vec!["crates/ael-mcp/src/lib.rs"],
                vec![
                    "crates/ael-model/src/graph.rs",
                    "crates/ael-model/src/lib.rs"
                ],
                vec!["crates/ael-model/src/graph.rs"],
                vec!["crates/ael_engine/src/lib.rs"],
                vec!["crates/ael-mcp/src/server.rs"],
                vec!["crates/ael-mcp/src/lib.rs"],
                vec!["packages/foo-bar/src/util.rs"],
                vec![],
                vec![],
            ]
        );
        for prefix in ["crates/app/src", "src"] {
            let idx = REGISTRY.test_index(&[
                (&format!("{prefix}/lib.rs"), "pub mod api { pub fn run() -> i32 { 1 } }\n"),
                (&format!("{prefix}/main.rs"), "mod api { pub fn run() -> i32 { 2 } }\nuse crate::api::run;\nfn main() { let _ = run(); }\n"),
            ]);
            assert_eq!(
                idx.imports(&format!("{prefix}/main.rs")),
                vec![Vec::<String>::new()]
            );
        }
    }

    #[rstest]
    #[case::receiver("WriteBatch::commit", "pub fn commit(ARGS) -> u8 { 0 }", ("mut self", "self"), true, Some("pub fn commit(self) -> u8"))]
    #[case::boxed("WriteBatch::commit", "pub fn commit(ARGS) {}", ("mut self: Box<Self>", "self: Box<Self>"), true, None)]
    #[case::bindings("apply", "pub fn apply(ARGS) {}", ("mut count: usize, (mut a, mut b): (i32, i32), mut buf: &mut [u8], ref mut tag: String", "count: usize, (a, b): (i32, i32), buf: &mut [u8], ref tag: String"), true, Some("pub fn apply(count: usize, (a, b): (i32, i32), buf: &mut [u8], ref tag: String)"))]
    #[case::trait_method("Batch::commit", "fn commit(ARGS) -> u8;", ("mut self, mut n: usize", "self, n: usize"), true, None)]
    #[case::borrow("WriteBatch::flush", "pub fn flush(ARGS) {}", ("&mut self", "&self"), false, Some("pub fn flush(&mut self)"))]
    #[case::lifetime("WriteBatch::view", "pub fn view<'a>(ARGS) {}", ("&'a mut self", "&'a self"), false, Some("pub fn view<'a>(&'a mut self)"))]
    #[case::slice("touch", "pub fn touch(ARGS) {}", ("buf: &mut [u8]", "buf: &[u8]"), false, None)]
    #[case::pointer("raw", "pub fn raw(ARGS) {}", ("ptr: *mut u8", "ptr: *const u8"), false, None)]
    fn rust_signature_mutability(
        #[case] name: &str,
        #[case] item: &str,
        #[case] args: (&str, &str),
        #[case] same: bool,
        #[case] expected: Option<&str>,
    ) {
        let (kind, source) = match name.split_once("::") {
            Some(("Batch", _)) => (K::Method, format!("pub trait Batch {{ {item} }}")),
            Some((ty, _)) => (
                K::Method,
                format!("pub struct {ty};\nimpl {ty} {{ {item} }}"),
            ),
            None => (K::Function, item.to_owned()),
        };
        let signature = |params| {
            REGISTRY
                .extract_symbols("src/batch.rs".as_ref(), &source.replace("ARGS", params))
                .iter()
                .find(|s| s.kind() == kind && s.qualified == name)
                .unwrap()
                .signature()
                .unwrap()
                .to_owned()
        };
        let actual = signature(args.0);
        assert_eq!(actual == signature(args.1), same);
        if let Some(expected) = expected {
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn rust_reexports_resolve_aliases_transitive_chains_globs_ignored_barrels_and_multiline_pub_use()
     {
        let writer = "src/journal/writer.rs";
        let requests = [
            "SingleWriterTxDatabase",
            "OwnedBatch",
            "DeepSecret",
            "GlobItem",
            "Shadowed",
            "PrivHopSecret",
            "PersistMode as SelfMode",
            "ExtSlice",
            "cfg_mod::InlineExt",
            "CycleA",
        ];
        let source = format!(
            "pub enum PersistMode {{ SyncAll }}\n{}",
            requests.map(|s| format!("use crate::{s};")).join("\n")
        );
        let root = "pub struct Shadowed;\npub use {\n    batch::WriteBatch as OwnedBatch,\n    journal::writer::PersistMode,\n    tx::SingleWriterTxDatabase,\n};\npub use deep::mid::DeepSecret;\npub use glob_src::*;\npub use priv_facade::PrivHopSecret;\npub use external_crate::Slice as ExtSlice;\npub use cycle_a::CycleA;\npub mod cfg_mod { pub use external_crate::InlineExt; }";
        let tx = "pub mod single_writer;\npub use single_writer::SingleWriterTxDatabase;";
        let index = REGISTRY.consumer_index(
            (writer, &source),
            &[
                (
                    "src/tx/single_writer/mod.rs",
                    "pub struct SingleWriterTxDatabase;",
                ),
                ("src/batch/mod.rs", "pub struct WriteBatch;"),
                ("src/deep/leaf.rs", "pub struct DeepSecret;"),
                (
                    "src/deep/mid.rs",
                    "pub\n// comment between pub and use\nuse super::leaf::DeepSecret;",
                ),
                (
                    "src/glob_src.rs",
                    "pub struct GlobItem; pub struct Shadowed;",
                ),
                ("src/priv_origin.rs", "pub struct PrivHopSecret;"),
                (
                    "src/priv_facade.rs",
                    "use crate::priv_origin as po;\npub use po::PrivHopSecret;",
                ),
                (
                    "src/cycle_a.rs",
                    "pub use crate::cycle_b::CycleB as CycleA;",
                ),
                (
                    "src/cycle_b.rs",
                    "pub use crate::cycle_a::CycleA as CycleB;",
                ),
            ],
            &[("src/tx/mod.rs", tx), ("src/lib.rs", root)],
        );
        let detailed = index.detailed_imports(writer);
        assert_eq!(detailed.len(), requests.len());
        for (i, file, line) in [
            (0, "src/tx/single_writer/mod.rs", 5),
            (1, "src/batch/mod.rs", 3),
            (3, "src/glob_src.rs", 8),
        ] {
            assert_eq!(
                detailed[i],
                [ResolvedImportTarget {
                    file: file.into(),
                    via_reexport: Some(ReexportHop::new("src/lib.rs", line))
                }]
            );
        }
        let contains = |n: usize, path: &str| detailed[n].iter().any(|t| t.file == path);
        assert!(contains(2, "src/deep/leaf.rs") && contains(2, "src/deep/mid.rs"));
        assert!(!contains(4, "src/glob_src.rs"));
        assert!(contains(5, "src/priv_origin.rs"));
        assert!(detailed[6..].iter().all(Vec::is_empty));

        let engine = "crates/ael-engine/src/lib.rs";
        let app = "crates/ael-cli/src/main.rs";
        assert_eq!(
            REGISTRY
                .test_index(&[
                    ("crates/ael-ast/src/lib.rs", "pub struct RepoPath;"),
                    (
                        engine,
                        "pub use ael_ast::RepoPath; pub use ext_dep::ExtThing;",
                    ),
                    (
                        app,
                        "use ael_engine::RepoPath; use ael_engine::ExtThing; fn main() {}",
                    ),
                ])
                .imports(app),
            vec![vec![engine.to_owned()], vec![engine.to_owned()]]
        );

        let mut glob = REGISTRY.test_index(&[
            ("src/tx/secret.rs", "pub struct Secret;"),
            ("src/other/unused.rs", "pub struct Unused;"),
        ]);
        glob.insert_test(
            "src/facade/mod.rs",
            "pub use crate::tx::secret::Secret; pub use crate::other::unused::Unused;",
        );
        for (name, local, want) in [
            ("consumer", "", vec![vec!["src/tx/secret.rs"]]),
            ("shadowed", "struct Secret;", vec![vec![]]),
        ] {
            let path = format!("src/journal/{name}.rs");
            glob.insert(&path, &format!("use crate::facade::*;\n{local}\npub fn f() -> usize {{ std::mem::size_of::<Secret>() }}"));
            assert_eq!(glob.imports(&path), want);
        }

        let nested_glob = REGISTRY.test_index(&[
            (
                "src/lib.rs",
                "pub mod sub;\nmod types;\npub use types::Mode;\npub mod nested {\n    use crate::*;\n    use Mode as Local;\n    pub fn pick() -> Local { sub::run(); Local::On }\n}\npub mod self_glob {\n    use self::*;\n    pub use Missing;\n}\n",
            ),
            ("src/sub.rs", "pub fn run() {}\n"),
            ("src/types.rs", "pub enum Mode { On, Off }\n"),
        ]);
        let imports: Vec<_> = nested_glob.file_imports("src/lib.rs").collect();
        let alias = imports
            .iter()
            .copied()
            .find(|imp| imp.name == "Mode" && imp.module_path == "crate::nested")
            .expect("nested `use Mode as Local` import");
        let alias_res = nested_glob.resolve_import(alias);
        assert!(
            alias_res.external.is_empty(),
            "local glob alias must not emit false external package: {alias_res:?}"
        );
        assert_eq!(
            alias_res.files,
            vec![ResolvedImportTarget {
                file: "src/types.rs".into(),
                via_reexport: Some(ReexportHop::new("src/lib.rs", 3)),
            }]
        );
        let inline = imports
            .iter()
            .copied()
            .find(|imp| imp.name == "sub::run" && imp.module_path == "crate::nested")
            .expect("nested `sub::run` inline path");
        let inline_res = nested_glob.resolve_import(inline);
        assert!(inline_res.external.is_empty());
        assert_eq!(
            inline_res.files,
            vec![ResolvedImportTarget {
                file: "src/sub.rs".into(),
                via_reexport: None,
            }]
        );
        let self_missing = imports
            .iter()
            .copied()
            .find(|imp| imp.name == "Missing" && imp.module_path == "crate::self_glob")
            .expect("self_glob `pub use Missing`");
        let missing_res = nested_glob.resolve_import(self_missing);
        assert!(missing_res.files.is_empty());
        assert_eq!(missing_res.external.len(), 1);
        assert_eq!(missing_res.external[0].import.specifier(), "Missing");
    }

    #[test]
    fn rust_target_scope_and_inline_paths() {
        let fixture = fixture!("target_scope");
        REGISTRY.assert_cold_matches_incremental(&fixture);
        let index = REGISTRY.fixture_index(&fixture);
        let main_targets = index.imports("crates/app/src/main.rs");
        assert!(
            main_targets
                .iter()
                .flatten()
                .any(|f| f == "crates/app/src/b.rs")
        );
        assert!(
            !main_targets
                .iter()
                .flatten()
                .any(|f| f == "crates/app/src/a.rs")
        );
        assert_eq!(
            index.imports("crates/app/src/worker.rs"),
            vec![vec!["crates/app/src/b.rs"]]
        );
        assert_eq!(
            index.imports("crates/other/src/lib.rs"),
            vec![
                vec!["crates/app/src/a.rs", "crates/app/src/lib.rs"],
                vec!["crates/other/src/app.rs"],
            ]
        );

        let inline = REGISTRY.test_index(&[
            ("src/tx/mod.rs", "pub struct Secret;\npub trait TxTrait { fn f(); }\npub enum Mode { A }\n"),
            ("src/allowed.rs", "pub struct Allowed<T>(std::marker::PhantomData<T>);\nimpl<T> Allowed<T> { pub fn new() {} }\n"),
            ("src/journal/writer.rs", "#[cfg(all(unix, any(test, feature = \"runtime\")))]\nuse crate::tx::Secret as RuntimeSecret;\npub(in crate::tx) fn vis_only() {}\nmacro_rules! mk { () => { $crate::tx::Secret }; }\npub fn prod(x: crate::tx::Mode) {\n    use crate::tx::Secret;\n    let _ = crate::allowed::Allowed::<crate::tx::Secret>::new();\n    let _ = <() as crate::tx::TxTrait>::f;\n    let _ = matches!(x, crate::tx::Mode::A);\n    let _ = stringify!(crate::tx::Secret);\n    assert_eq!(stringify!(crate::tx::Secret), \"crate::tx::Secret\");\n    let _ = u8::MAX;\n}\n#[cfg(any(test, all(test, unix)))]\nuse crate::tx::Secret as DeadTestOnly;\n#[test]\nfn test_only() { let _ = std::mem::size_of::<crate::tx::Secret>(); }\n#[cfg(test)]\nmod tests { fn helper() { let _ = std::mem::size_of::<crate::tx::Secret>(); } }\n"),
        ]);
        let imports: Vec<_> = inline.file_imports("src/journal/writer.rs").collect();
        assert!(
            imports
                .iter()
                .map(|s| s.start_line())
                .eq([2, 5, 6, 7, 7, 8, 9]),
            "{imports:?}"
        );
        assert_eq!(imports[0].qualified, "crate::tx::Secret");
        let files: BTreeSet<_> = imports
            .iter()
            .flat_map(|s| inline.resolve_import_targets(s))
            .collect();
        assert!(files.contains("src/tx/mod.rs") && files.contains("src/allowed.rs"));
    }

    #[test]
    fn rust_glob_distinguishes_variants_from_references() {
        let index = REGISTRY.test_index(&[
            (
                "src/lib.rs",
                "mod shell; mod dry_run; mod keyword; mod inner_test; pub use shell::Shell; pub use dry_run::DryRun;",
            ),
            ("src/shell.rs", "pub struct Shell;"),
            ("src/dry_run.rs", "pub struct DryRun;"),
            (
                "src/keyword.rs",
                "use super::*; enum Keyword { Shell, Run(DryRun) } mod tests { #![cfg(test)] fn t(_: Shell) {} }",
            ),
            (
                "src/inner_test.rs",
                "#![cfg(test)]\nuse super::*;\nfn only_test(_: Shell) {}\n",
            ),
        ]);
        let targets: Vec<_> = index
            .file_imports("src/keyword.rs")
            .flat_map(|i| index.resolve_import_targets(i))
            .collect();
        assert!(targets.iter().any(|t| t == "src/dry_run.rs"), "{targets:?}");
        assert!(!targets.iter().any(|t| t == "src/shell.rs"), "{targets:?}");
        assert!(index.file_imports("src/inner_test.rs").next().is_none());
    }

    #[test]
    fn rust_cfg_literals_are_opaque() {
        let src = r##"#[cfg(all(not(target_os = r"\"), not(target_os = "),test,(")))]
    pub fn leak(){crate::hidden::run();}
    #[cfg(any(test,all(test,feature="a")))]
    pub fn gated(){crate::gated::run();}
    #[app::test] fn helper(){call!(hidden /* a */ :: run());}"##;
        let spans = REGISTRY.extract_symbols("lib.rs".as_ref(), src);
        assert!(spans.iter().any(|s| s.name == "leak" && s.is_public()));
        let gated = spans
            .iter()
            .find(|s| s.name == "crate::gated::run")
            .expect("cfg(test) inline path remains tagged for generic filtering");
        assert_eq!(gated.role(), ael_ast::Role::Test);
        assert!(spans.iter().any(|s| s.name == "hidden::run"));
    }

    #[test]
    fn cargo_manifest_names_membership_and_rejection() {
        let manifest = "crates/alias/Cargo.toml";
        let lib = "crates/alias/src/lib.rs";
        let caller = "crates/client/src/lib.rs";
        let package = "[package]\nname='foo-bar'\nversion.workspace=true";
        for manifest_first in [true, false] {
            let mut i = REGISTRY.test_index(&[("Cargo.toml", "[workspace]\nmembers=['crates/*']")]);
            if manifest_first {
                i.insert(manifest, package);
            }
            i.insert(lib, "pub fn secret() {}");
            i.insert(
                caller,
                "use alias::secret;\nuse foo_bar::secret;\nuse custom_lib::secret;",
            );
            let check = |i: &ael_ast::SymbolIndex, line, invalid| {
                let hits = i
                    .file_imports(caller)
                    .filter(|s| i.resolve_import_targets(s) == [lib]);
                assert!(hits.map(SymbolSpan::start_line).eq([line]));
                let mut errors = i.manifest_issues().filter(|e| e.operation == "parse");
                if invalid {
                    assert_eq!(errors.next().unwrap().path.as_str(), manifest);
                }
                assert!(errors.next().is_none());
            };
            if !manifest_first {
                check(&i, 1, false);
                i.insert(manifest, package);
            }
            check(&i, 2, false);
            let before = i.clone();
            i.replace_file(manifest, &format!("{package}\n[lib]\nname='custom_lib'"));
            assert_eq!(i.routing_affected(&before, &[]), [caller].into());
            assert_eq!(i.spans(), before.spans());
            check(&i, 3, false);
            for (src, line) in [("[package", 1), ("[workspace]", 1), (package, 2)] {
                i.replace_file(manifest, src);
                check(&i, line, src == "[package");
            }
            i.remove_file(manifest);
            check(&i, 1, false);
        }

        let member = REGISTRY.test_index(&[
            (
                "Cargo.toml",
                "[workspace]\n[package]\nname='app'\n[dependencies]\nlib={path='lib'}",
            ),
            ("lib/Cargo.toml", "[package]\nname='lib'"),
            ("tool/Cargo.toml", "[package]\nname='tool'"),
            (
                "other/Cargo.toml",
                "[package]\nname='other'\nversion.workspace=true",
            ),
        ]);
        let names: Vec<_> = member
            .build_units()
            .into_iter()
            .filter_map(|u| u.name)
            .collect();
        assert_eq!(names, ["app", "lib"]);
        assert!(
            member
                .manifest_issues()
                .any(|i| i.path == "other/Cargo.toml")
        );

        let rooted = REGISTRY.test_index(&[
            ("Cargo.toml", "[package]\nname='root'"),
            ("/Cargo.toml", "[package]\nname='alias'"),
        ]);
        assert_eq!(rooted.build_units()[0].name.as_deref(), Some("root"));
        assert!(rooted.manifest_issues().any(|i| i.path == "/Cargo.toml"));

        let mut rejected = REGISTRY.test_index(&[
            (
                "Cargo.toml",
                "[package]\nname='outer'\n[dependencies]\nwire={package='api',path='api'}",
            ),
            ("api/Cargo.toml", "[package]\nname='api'"),
            ("api/src/lib.rs", "pub struct Token;"),
            ("nested/src/lib.rs", "use wire::Token;"),
        ]);
        assert_eq!(
            rejected.imports("nested/src/lib.rs"),
            vec![vec!["api/src/lib.rs"]]
        );
        rejected.insert("nested/Cargo.toml", "[package");
        assert_eq!(
            rejected.imports("nested/src/lib.rs"),
            vec![Vec::<String>::new()]
        );
        let outcome = rejected
            .resolve_import_outcome(rejected.file_imports("nested/src/lib.rs").next().unwrap());
        assert!(outcome.resolution.external.is_empty());
        assert!(matches!(
            outcome.issues.as_slice(),
            [ResolutionIssue::Unresolved { .. }]
        ));
        assert!(
            REGISTRY
                .test_index(&[("Cargo.toml", "[workspace]\nexclude=['[']")])
                .manifest_issues()
                .any(|i| i.path == "Cargo.toml")
        );
    }

    #[test]
    fn rust_body_hash_and_notes() {
        REGISTRY.assert_body_hash_tracks_tokens(
            "src/lib.rs",
            "pub fn compute(x: i32) -> i32 {\n let y = x + 1;\n y * 2\n}",
            "let y = x + 1;",
            "// leading\n let   y   =   x + 1 ;\n /* block */",
        );

        let meta = REGISTRY.meta_expect(REGISTRY.language_id("rust").unwrap());
        assert!(
            meta.notes
                .iter()
                .any(|n| n.contains("Imports inside `#[cfg(test)]` code")),
            "{:?}",
            meta.notes
        );
    }
}

#[test]
fn many_external_globs_do_not_blow_up_and_chained_local_globs_resolve() {
    let mut deps = String::from("[package]\nname = 'app'\n[dependencies]\n");
    let mut src = String::new();
    for n in 1..=14 {
        deps.push_str(&format!("ext{n:02} = '1'\n"));
        src.push_str(&format!("use ext{n:02}::prelude::*;\n"));
    }
    deps.push_str("ext99 = '1'\n");
    src.push_str("use ext99::Thing;\n");

    let index = REGISTRY.test_index(&[
        ("crates/app/Cargo.toml", &deps),
        ("crates/app/src/lib.rs", &src),
    ]);
    let mut saw_ext99 = false;
    for imp in index.file_imports("crates/app/src/lib.rs") {
        let res = index.resolve_import(imp);
        if res.external.iter().any(|e| e.import.specifier() == "ext99") {
            saw_ext99 = true;
        }
    }
    assert!(saw_ext99, "expected ext99::Thing to resolve as external");

    // Out-of-order chained local globs: `use sub_mod::*;` appears before `use crate::provider::*;`
    let chained = REGISTRY.test_index(&[
        ("crates/app/Cargo.toml", "[package]\nname = 'app'\n"),
        (
            "crates/app/src/lib.rs",
            "pub mod provider;\npub mod consumer;\n",
        ),
        (
            "crates/app/src/provider.rs",
            "pub mod sub_mod { pub struct Secret; }\n",
        ),
        (
            "crates/app/src/consumer.rs",
            "use sub_mod::*;\nuse crate::provider::*;\nuse Secret as LocalSecret;\n",
        ),
    ]);
    let alias = chained
        .file_imports("crates/app/src/consumer.rs")
        .find(|s| s.name == "Secret")
        .expect("alias import span");
    let res = chained.resolve_import(alias);
    assert!(
        res.external.is_empty(),
        "chained local glob should not resolve as external: {:?}",
        res.external
    );
    assert!(
        res.files
            .iter()
            .any(|f| f.file == "crates/app/src/provider.rs"),
        "expected crates/app/src/provider.rs, got: {:?}",
        res.files
    );
}
