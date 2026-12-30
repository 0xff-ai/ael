use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{Registry, SymbolKind::*};

static REGISTRY: LazyLock<Registry> =
    LazyLock::new(|| Registry::from_pack(ael_lang_csharp::register));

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
    assert_eq!(i.imports(file), [vec![], vec![file], vec!["Math.cs"]]);
}

#[test]
fn local_imports_with_comments_and_generics() {
    let mut i = REGISTRY.test_index(&[(
        "Client.cs",
        "using A /* note */ . B; using Alias = A.Box<int>;",
    )]);
    i.insert("B.cs", "namespace A /* . */ . B { class T {} }");
    i.insert("Box.cs", "namespace A { class Box<T> {} }");
    assert_eq!(i.imports("Client.cs"), [vec!["B.cs"], vec!["Box.cs"]]);
}

#[test]
fn namespace_search() {
    let meta = REGISTRY
        .meta(REGISTRY.language_id("csharp").unwrap())
        .unwrap();
    assert!(!meta.capabilities.symbol_level_imports());
    let mut i = REGISTRY.test_index(&[
        ("Root.cs", "namespace B {}"),
        (
            "Client.cs",
            "namespace A.Inner { using B; using global::B; }",
        ),
    ]);
    for (file, src) in [
        ("Near.cs", "namespace A.B {}"),
        ("Inner.cs", "namespace A.Inner.B {}"),
    ] {
        i.insert(file, src);
        assert_eq!(i.imports("Client.cs"), [vec![file], vec!["Root.cs"]]);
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

#[test]
fn csharp_test_attributes_of_each_framework() {
    let source = r#"
public class Suite {
    [Fact] public void XunitFact() {}
    [Xunit.Theory] public void XunitTheory(int n) {}
    [SkippableFact] public void XunitSkippableFact() {}
    [SkippableTheory] public void XunitSkippableTheory(int n) {}
    [StaFact] public void XunitStaFact() {}
    [StaTheory] public void XunitStaTheory(int n) {}
    [Test] public void NunitTest() {}
    [TestCase(1)] public void NunitCase(int n) {}
    [TestCaseSource(nameof(Rows))] public void NunitSource(int n) {}
    [TestOf(typeof(Suite))] public void NunitTestOf() {}
    [Test, TestOf(typeof(Suite))] public void NunitTestWithTestOf() {}
    [TestMethod] public void MsTest() {}
    [DataTestMethod, DataRow(1)] public void MsTestData(int n) {}
    [DataTestMethodAttribute] public void MsTestLongName(int n) {}
    [Obsolete] public void Production() {}
}"#;
    let spans = REGISTRY.extract_symbols("Suite.cs".as_ref(), source);
    let production: Vec<_> = spans
        .iter()
        .filter(|s| s.kind() == Method && !s.is_test())
        .map(|s| s.qualified.as_str())
        .collect();
    assert_eq!(production, ["Suite::NunitTestOf", "Suite::Production"]);
}
