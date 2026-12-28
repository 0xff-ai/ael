//! Where a `code` symbol is looked up.

use ael_ast::SymbolIndex;
use ael_engine::{AnchorResolution, BoundWorkspace, ContextOptions};
use ael_model::{Entity, EntityKey, EntityKind, Graph, Rule, SymbolRef};
use ael_testkit::TestRepo;
use serde_json::json;

use crate::{bind_code, bind_symbols, entity, graph, open_engine};

fn index(files: &[(&str, &str)]) -> SymbolIndex {
    let mut index = ael_langs::builtins().new_index();
    for (file, source) in files {
        index.insert(file, source);
    }
    index
}

fn component(id: &str) -> Entity {
    entity(json!({"kind": "component", "id": id, "statement": "Fixture component."}))
}

fn operation_key() -> EntityKey {
    EntityKey::new(EntityKind::Operation, "a::run")
}

/// Component `a` owns `src/a/**`, `b` owns `src/b/**`, and operation `a::run` anchors `symbol`.
fn two_components(symbol: &str) -> Graph {
    graph(
        vec![
            component("a"),
            component("b"),
            entity(json!({
                "kind": "operation", "id": "a::run", "statement": "Runs.",
                "component": {"kind": "component", "id": "a"}
            })),
        ],
        vec![
            bind_code("a", &["src/a/**"]),
            bind_code("b", &["src/b/**"]),
            bind_symbols(EntityKind::Operation, "a::run", &[symbol]),
        ],
    )
}

/// The file `symbol` resolves to for `a::run`, or the broken-anchor message.
fn anchor(files: &[(&str, &str)], symbol: &str) -> Result<String, String> {
    let index = index(files);
    let graph = two_components(symbol);
    let bound = BoundWorkspace::in_memory(&graph, &index);
    let resolution = bound
        .resolve_symbol_for(&operation_key(), &SymbolRef::new(symbol))
        .0;
    let diagnostics = bound.verify_anchors();
    let broken = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.rule == Rule::BindBrokenAnchor);
    match (resolution, broken) {
        (AnchorResolution::Unique(span), None) => Ok(span.file.to_string()),
        (AnchorResolution::Missing | AnchorResolution::Ambiguous, Some(diagnostic)) => {
            Err(diagnostic.message.clone())
        }
        (resolution, broken) => panic!("{resolution:?} disagrees with {broken:?}"),
    }
}

#[test]
fn a_match_in_the_components_own_files_wins_over_matches_elsewhere() {
    let files = [
        ("src/a/io.rs", "pub fn go() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
        ("src/b/net.rs", "pub fn go() {}"),
    ];
    assert_eq!(anchor(&files, "go").as_deref(), Ok("src/a/io.rs"));
    // A longer name reaches past the component's own `go`.
    assert_eq!(anchor(&files, "net::go").as_deref(), Ok("src/b/net.rs"));

    // Two matches in the component's own files stay ambiguous among themselves.
    let own = [
        ("src/a/io.rs", "pub fn go() {}"),
        ("src/a/net.rs", "pub fn go() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
    ];
    let message = anchor(&own, "go").unwrap_err();
    assert!(message.contains("src/a/io.rs:1") && message.contains("src/a/net.rs:1"));
    assert!(!message.contains("src/b/io.rs"), "{message}");
}

#[test]
fn a_unique_production_match_elsewhere_resolves() {
    let files = [
        ("src/a/io.rs", "pub fn other() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
        ("src/b/net.rs", "#[cfg(test)]\nmod tests { fn go() {} }"),
    ];
    assert_eq!(anchor(&files, "go").as_deref(), Ok("src/b/io.rs"));

    // Test code outside the component is not a candidate, even as the only match.
    let test_only = [files[0], files[2]];
    let message = anchor(&test_only, "go").unwrap_err();
    assert!(message.contains("matches no declaration"), "{message}");
}

#[test]
fn several_matches_elsewhere_are_ambiguous() {
    let files = [
        ("src/a/io.rs", "pub fn other() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
        ("src/b/net.rs", "pub fn go() {}"),
    ];
    let message = anchor(&files, "go").unwrap_err();
    assert!(message.contains("ambiguous"), "{message}");
    assert!(message.contains("src/b/io.rs:1") && message.contains("src/b/net.rs:1"));
}

#[test]
fn an_anchor_in_another_components_file_reports_the_owner_and_changes_no_ownership() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Owns a." }
ael.Component("b") { title = "B", statement = "Owns b." }
ael.Operation(ref.component("a"), "run") { title = "Run", statement = "Runs." }
ael.Operation(ref.component("a"), "stop") { title = "Stop", statement = "Stops." }
impl.Bind(ref.component("a")) { code = [impl.glob("src/a/**")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/b/**")] }
impl.Bind(ref.component("a").operation("run")) { code = [impl.symbol("go")] }
impl.Bind(ref.component("a").operation("stop")) { code = [impl.symbol("halt")] }
"#,
        )
        .write("src/a/io.rs", "pub fn halt() {}\n")
        .write("src/b/io.rs", "pub fn go() {}\n");
    let mut engine = open_engine(&repo);
    let [contract] = crate::index_config::contracts(&mut engine, ["src/b/io.rs"]);
    let owners: Vec<_> = contract.owners.iter().map(|owner| &owner.entity).collect();
    assert_eq!(owners, ["component.b"]);
    assert_eq!(contract.anchors[0].entities, ["operation.a::run"]);

    let envelope = engine
        .context(&["component.a".to_owned()], &ContextOptions::default())
        .unwrap();
    let foreign: Vec<_> = envelope
        .resolved_anchors
        .iter()
        .map(|anchor| {
            let owners: Vec<_> = anchor
                .foreign_owners
                .iter()
                .map(EntityKey::to_string)
                .collect();
            (anchor.anchor.as_str(), owners)
        })
        .collect();
    assert_eq!(
        foreign,
        [("go", vec!["component.b".to_owned()]), ("halt", vec![])]
    );
}
