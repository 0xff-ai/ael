use std::{path::Path, sync::LazyLock};

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind::*};
use ael_testkit::TestRepo;
use rstest::rstest;

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_luau::register(&mut b);
    b.build()
});

macro_rules! index_with {
    ($($file:expr => $body:expr),+ $(,)?) => {{
        let mut index = SymbolIndex::new(&REGISTRY);
        $(index.insert($file, $body);)+
        index
    }};
}

#[test]
fn luau_declarations_and_labels() {
    let path = Path::new("movement.luau");
    let src = r#"local Utility=require("../utility")
local deep=require("../shared/deep")
local DEFAULT_SPEED <const> = 12
local cache={}
export type Config = { speed:number }
-- @ael-label helper
local function helper()
 local message="-- @ael-label fake"
end
function Utility.run() end
function Utility:step(dt) end
local function test_movement() end"#;
    let labels = REGISTRY.extract_labels(path, src);
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].tag, "helper");
    assert!(labels[0].scope_hash.is_some());
    let symbols = REGISTRY.extract_symbols(path, src);
    let mut decls = symbols.iter().filter(|s| s.as_decl().is_some());
    for (name, kind, public) in [
        ("Utility", Static, false),
        ("deep", Static, false),
        ("DEFAULT_SPEED", Const, false),
        ("cache", Static, false),
        ("Config", TypeAlias, true),
        ("helper", Function, false),
        ("Utility::run", Function, true),
        ("Utility::step", Method, true),
        ("test_movement", Function, false),
    ] {
        let span = decls.next().unwrap();
        assert_eq!(span.qualified, name);
        assert_eq!(span.kind(), kind);
        assert_eq!(span.is_public(), public);
        assert_eq!(span.is_test(), name == "test_movement");
    }
    assert!(decls.next().is_none());
}

#[test]
fn luau_module_precedence() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/movement");
    REGISTRY.assert_cold_matches_incremental(&fixture);
    let repo = TestRepo::non_git();
    repo.copy_dir(&fixture);
    let mut index = REGISTRY.fixture_index(repo.root());
    let caller = "src/systems/movement.lua";
    let candidates = [
        "src/shared/deep.luau",
        "src/shared/deep.lua",
        "src/shared/deep/init.luau",
        "src/shared/deep/init.lua",
    ];
    for path in candidates {
        let import = index.file_imports(caller).next().unwrap();
        assert_eq!(index.resolve_import_targets(import), [path]);
        repo.remove(path);
        index.remove_file(path);
    }
}

#[test]
fn external_segments() {
    let index = index_with!["app.luau" => r#"local lib = require("@vendor/lib")"#];
    let span = index.file_imports("app.luau").next().unwrap();
    let resolution = index.resolve_import(span);
    let import = &resolution.external[0].import;
    assert_eq!(import.specifier(), "@vendor/lib");
    assert!(import.matches_declared("@vendor/lib"));
    assert!(import.matches_declared("@vendor"));
    assert!(!import.matches_declared("@vend"));
}

#[rstest]
#[case(r#""./li\z  b""#)]
#[case(r#""./li\098""#)]
#[case("[=[./lib]=]")]
#[case(r#""@self/lib""#)]
fn require_literals(#[case] literal: &str) {
    let index = index_with![
        "src/init.luau" => &format!("local lib=require({literal})"),
        "src/lib.luau" => "return {}",
    ];
    let span = index.file_imports("src/init.luau").next().unwrap();
    assert_eq!(index.resolve_import_targets(span), ["src/lib.luau"]);
}

#[rstest]
#[case("app.luau", ("local x,y=1,2", "local x,y=1,3"))]
fn luau_sibling_signatures_isolate_changes(#[case] file: &str, #[case] pair: (&str, &str)) {
    let a = REGISTRY.extract_symbols(file.as_ref(), pair.0);
    let b = REGISTRY.extract_symbols(file.as_ref(), pair.1);
    assert_eq!(
        ael_ast::test_support::contract_hash(&a, "x"),
        ael_ast::test_support::contract_hash(&b, "x"),
    );
    assert_ne!(
        ael_ast::test_support::contract_hash(&a, "y"),
        ael_ast::test_support::contract_hash(&b, "y"),
    );
}

#[test]
fn luau_function_locals_are_not_file_anchors() {
    let source = "local function outer() local function helper() end end\nlocal f = function() local function helper() end end";
    let spans = REGISTRY.extract_symbols("app.luau".as_ref(), source);
    assert!(spans.iter().any(|s| s.name == "outer"));
    assert!(!spans.iter().any(|s| s.name == "helper"));
}

#[test]
fn single_luau_binding_retains_its_header() {
    let source = "local count:number=1";
    let spans = REGISTRY.extract_symbols("app.luau".as_ref(), source);
    let count = spans.iter().find(|s| s.name == "count").unwrap();
    assert_eq!(count.signature(), Some(source));
    let expected = blake3::hash(source.as_bytes()).to_hex();
    for scheme in [ael_ast::PinScheme::Legacy, ael_ast::PinScheme::Contract] {
        assert_eq!(
            count.signature_hash_for_scheme(scheme).as_deref(),
            Some(expected.as_str())
        );
    }
}
