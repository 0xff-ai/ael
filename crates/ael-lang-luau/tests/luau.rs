use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use ael_ast::{
    EnabledLanguages, IndexConfig, Registry, RegistryBuilder, SymbolIndex, SymbolKind::*,
};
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

struct TestRepo(tempfile::TempDir);

impl TestRepo {
    fn non_git() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn root(&self) -> &Path {
        self.0.path()
    }
    fn path(&self, file: &str) -> PathBuf {
        self.root().join(file)
    }
    fn write(&self, file: &str, body: &str) -> &Self {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        self
    }
    fn remove(&self, file: &str) {
        fs::remove_file(self.path(file)).unwrap();
    }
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
    let mut index = SymbolIndex::new(&REGISTRY);
    let caller = "src/systems/movement.lua";
    index.insert(caller, r#"local deep = require("../shared/deep")"#);
    let candidates = [
        "src/shared/deep.luau",
        "src/shared/deep.lua",
        "src/shared/deep/init.luau",
        "src/shared/deep/init.lua",
    ];
    for path in candidates {
        index.insert(path, "return {}");
    }
    for path in candidates {
        let import = index.file_imports(caller).next().unwrap();
        assert_eq!(index.resolve_import_targets(import), [path]);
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
#[case(false)]
#[case(true)]
fn provider_updates_match_cold_builds(#[case] ignored: bool) {
    let caller = "app.luau";
    let imports = "local lib = require(\"./lib\")";
    let file = "lib/init.lua";
    let source = "return {}";
    let edited = "return 1";

    let repo = TestRepo::non_git();
    repo.write(caller, imports);
    let patterns: Vec<_> = ignored.then(|| file.to_owned()).into_iter().collect();
    let config = IndexConfig::from_ignore_patterns_in(&REGISTRY, &patterns)
        .with_languages(EnabledLanguages::bind_in(&REGISTRY, &["luau".into()].into()).unwrap());

    let cold = || SymbolIndex::build_with_config(repo.root(), &config);
    let mut index = cold();
    let routes = |i: &SymbolIndex| {
        i.file_imports(caller)
            .map(|s| i.resolve_import_outcome(s))
            .collect::<Vec<_>>()
    };
    for update in [
        Some(source),
        Some(edited),
        Some(source),
        None,
        Some(source),
        None,
    ] {
        let before = index.clone();
        if let Some(src) = update {
            repo.write(file, src);
            if index.verification_files().any(|f| f == file) {
                index.replace_file(file, src);
            } else if config.ignore.is_ignored(file) {
                index.insert_verification_only(file, src);
            } else {
                index.insert(file, src);
            }
        } else {
            repo.remove(file);
            index.remove_file(file);
        }
        let fresh = cold();
        assert!(
            index
                .routing_affected(&before, &[file.into()])
                .contains(caller)
        );
        assert_eq!(index.spans(), fresh.spans());
        assert_eq!(index.verification_spans(), fresh.verification_spans());
        assert_eq!(routes(&index), routes(&fresh));
        for span in index.file_imports(caller) {
            let r = index.resolve_import(span);
            if update.is_none() {
                assert!(r.files.is_empty() && r.external.len() == 1);
            }
            if update == Some(source) {
                assert_eq!(index.resolve_import_targets(span), [file]);
            }
        }
    }
}
