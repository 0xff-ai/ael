use std::{path::Path, sync::LazyLock};

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind::*};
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
    let mut index = REGISTRY.fixture_index(&fixture);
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
        index.remove_file(path);
    }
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
