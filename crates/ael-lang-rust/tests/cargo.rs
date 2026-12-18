use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, resolve::ResolutionIssue};
use rstest::rstest;

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_rust::register(&mut b);
    b.build()
});

macro_rules! index_with {
    ($($file:expr => $body:expr),+ $(,)?) => {{
        let mut index = SymbolIndex::new(&REGISTRY);
        $(index.insert($file, $body);)+
        index
    }};
}

fn targets(index: &SymbolIndex, file: &str) -> Vec<Vec<String>> {
    index
        .file_imports(file)
        .map(|s| index.resolve_import_targets(s))
        .collect()
}

const APP: &str = "crates/app/src/lib.rs";
const BUILD: &str = "crates/app/build.rs";
const SECRET: &str = "crates/secret/src/lib.rs";
const OTHER: &str = "crates/other/src/lib.rs";
const TOKEN: &str = "pub struct Token;";

fn app(toml: &str) -> SymbolIndex {
    index_with![
        "crates/app/Cargo.toml" => &format!("[package]\nname='app'\n{toml}"),
        SECRET => TOKEN,
        OTHER => TOKEN,
    ]
}

#[rstest]
#[case(BUILD, "my_serde", "serde")]
#[case(BUILD, "wire", "build-wire")]
#[case(APP, "wire", "runtime-wire")]
#[case(APP, "escape", "escape")]
#[case(APP, "http_util", "http_util")]
#[case(APP, "remote", "remote-lib")]
#[case(APP, "local", "local")]
fn dependencies(#[case] file: &str, #[case] alias: &str, #[case] package: &str) {
    let mut i = app("[dependencies]
wire={package='runtime-wire',version='1'}
[build-dependencies]
wire={package='build-wire',version='1'}
my-serde={package='serde',version='1'}
[dev-dependencies]
escape={path='../../../escape'}
[target.'cfg(unix)'.dependencies]
http_util='1'
[target.'cfg(unix)'.dev-dependencies]
remote={package='remote-lib',git='https://example.org/repo'}
[target.'cfg(unix)'.build-dependencies]
local={path='../secret'}");
    for name in ["escape", "http_util"] {
        i.insert(&format!("crates/{name}/src/lib.rs"), TOKEN);
    }
    i.insert(file, &format!("use {alias}::Token;"));
    let r = i.resolve_import(i.file_imports(file).next().unwrap());
    assert!(r.files.is_empty());
    assert_eq!(r.external.len(), 1);
    assert_eq!(r.external[0].import.specifier(), package);
    i.replace_file(BUILD, "use local::Token;");
    assert_eq!(targets(&i, BUILD), [vec![SECRET]]);
}

#[test]
fn alias_scope() {
    let mut i = app("[dependencies]\nsneaky={package='real-secret',path='../secret'}");
    i.insert("crates/secret/Cargo.toml", "[package]\nname='real-secret'");
    i.insert(APP, "use sneaky::Token;");
    i.replace_file(OTHER, "use sneaky::Token;");
    assert!(targets(&i, OTHER)[0].is_empty());
    assert_eq!(targets(&i, APP), [vec![SECRET]]);
    i.insert("crates/sneaky/src/lib.rs", TOKEN);
    assert_eq!(targets(&i, APP), [vec![SECRET]]);
    i.remove_file(SECRET);
    assert!(targets(&i, APP)[0].is_empty());
}

#[test]
fn custom_library() {
    let mut i = app("[lib]\nname='shared'\npath='lib.rs'");
    let root = "crates/app/lib.rs";
    let inner = "crates/app/inner.rs";
    i.insert(root, "pub mod inner; pub struct Root;");
    i.insert(inner, "use super::Root; pub struct Token;");
    i.insert("crates/shared/src/lib.rs", "pub struct Root;");
    for path in ["src/main.rs", "tests/check.rs", "examples/demo.rs"] {
        let file = format!("crates/app/{path}");
        i.insert(&file, "use shared::Root; use shared::inner::Token;");
        assert_eq!(targets(&i, &file), [vec![root], vec![inner]]);
    }
    assert_eq!(targets(&i, inner), [vec![root]]);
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
        assert_eq!(targets(&i, APP), [vec![child]]);
    }
}

#[test]
fn nested_workspace() {
    let mut i = app("[target.'cfg(unix)'.dev-dependencies]\nclient={package='api',workspace=true}");
    let workspace = "crates/Cargo.toml";
    i.insert(
        "Cargo.toml",
        "[package]\nname='repo'\n[workspace.dependencies]\napi='1'",
    );
    i.insert("src/lib.rs", TOKEN);
    i.insert(
        workspace,
        "[workspace.dependencies]\napi={path='..',package='repo'}",
    );
    i.insert(APP, "use client::Token;");
    assert_eq!(targets(&i, APP), [vec!["src/lib.rs"]]);
    let before = i.clone();
    i.replace_file(workspace, "[workspace.dependencies]\napi='1'");
    assert!(!i.same_state(&before));
    assert!(targets(&i, APP)[0].is_empty());
}

#[test]
fn platform_alternatives() {
    let mut i = app(r#"[target.'cfg(unix)'.dependencies]
wire={package='secret',path='../secret'}
[target.'cfg(windows)'.dependencies]
wire={package='other',path='../other'}
[target.'cfg(target_arch = "wasm32")'.dependencies]
wire={package='remote-wire',version='1'}"#);
    i.insert(APP, "use wire::Token;");
    let r = i.resolve_import(i.file_imports(APP).next().unwrap());
    let mut files = targets(&i, APP).remove(0);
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
    assert_eq!(targets(&i, APP), [vec![SECRET], vec![], vec![SECRET]]);
}

#[test]
fn inheritance() {
    let mut i = app("[dev_dependencies]
alias={workspace=true,package='secret'}
[target.'cfg(unix)'.build_dependencies]
alias={workspace=true,package='secret'}");
    let root = "Cargo.toml";
    i.insert(
        root,
        "[workspace.dependencies]\nsecret={path='crates/secret'}",
    );
    for file in [APP, BUILD] {
        i.insert(file, "use alias::Token;");
        assert_eq!(targets(&i, file), [vec![SECRET]]);
    }
    let invalid = "[package]\nname='app'\n[dependencies]\nwire={workspace=true,package=42}";
    i.replace_file(root, invalid);
    assert!(
        i.manifest_issues()
            .any(|e| e.path.as_str() == root && !e.message.is_empty())
    );
}

#[test]
fn rejected_workspace_blocks_dependency_inheritance() {
    let mut index = SymbolIndex::new(&REGISTRY);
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
