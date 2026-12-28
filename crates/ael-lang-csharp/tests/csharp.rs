use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind::*};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_csharp::register(&mut b);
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

#[test]
fn csharp_members_and_using_targets() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tilemap");
    REGISTRY.assert_cold_matches_incremental(&fixture);
    let file = "Game/TileMap.cs";
    let groups = &[
        (Module, "Game.Core"),
        (Interface, "Game.Core.ITilePainter"),
        (
            Method,
            "Game.Core.ITilePainter.Paint Game.Core.TileMap.Paint",
        ),
        (Class, "Game.Core.TileMap Game.World.Layer"),
        (
            Const,
            "Game.Core.TileMap.MaxTiles Game.Core.TileMap.Cell.Empty",
        ),
        (Static, "Game.Core.TileMap.SharedCount"),
        (Struct, "Game.Core.TileMap.Cell Game.World.Tile"),
        (TypeAlias, "Game.World.PaintHandler"),
    ];
    let i = REGISTRY.fixture_index(&fixture);
    let resolve = |name| i.resolve(name).next().unwrap();
    for &(kind, names) in groups {
        for name in names.split_whitespace() {
            let span = resolve(name);
            assert_eq!(span.kind(), kind, "{name}");
            assert!(span.is_public(), "{name}");
            assert_eq!(span.canonical_name(), name.replace('.', "::"));
        }
    }
    assert!(resolve("Game.Core.TileMap.Paint_applies_tiles").is_test());
    assert!(!resolve("Game.Core.Hidden").is_public());
    assert!(i.resolve("Game.Core.TileMap.hidden").next().is_none());
    assert_eq!(i.resolve("Game.MathOps.Scale").count(), 1);
    assert_eq!(targets(&i, file), [vec![], vec![file], vec!["Math.cs"]]);
}

#[test]
fn local_imports_with_comments_and_generics() {
    let mut i = index_with!["Client.cs" => "using A /* note */ . B; using Alias = A.Box<int>;"];
    i.insert("B.cs", "namespace A /* . */ . B { class T {} }");
    i.insert("Box.cs", "namespace A { class Box<T> {} }");
    assert_eq!(targets(&i, "Client.cs"), [vec!["B.cs"], vec!["Box.cs"]]);
}

#[test]
fn namespace_search() {
    let meta = REGISTRY
        .meta(REGISTRY.language_id("csharp").unwrap())
        .unwrap();
    assert!(!meta.capabilities.symbol_level_imports());
    let mut i = index_with![
        "Root.cs" => "namespace B {}",
        "Client.cs" => "namespace A.Inner { using B; using global::B; }",
    ];
    for (file, src) in [
        ("Near.cs", "namespace A.B {}"),
        ("Inner.cs", "namespace A.Inner.B {}"),
    ] {
        i.insert(file, src);
        assert_eq!(targets(&i, "Client.cs"), [vec![file], vec!["Root.cs"]]);
    }
}

#[test]
fn csharp_member_access() {
    let source =
        "internal class C {public void M(){} private void P(){}} class D {public class E{}}";
    let spans = REGISTRY.extract_symbols("app.cs".as_ref(), source);
    for name in "C C::M D D::E C::P".split_whitespace() {
        let s = spans.iter().find(|s| s.qualified == name).unwrap();
        assert!(!s.is_public(), "{name}");
        assert_eq!(s.is_restricted(), name != "C::P");
    }
}
