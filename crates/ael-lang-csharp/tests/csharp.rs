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
    let file = "Game/TileMap.cs";
    let src = r#"global using System;
using CoreAlias = Game.Core;
using static Game.MathOps;
namespace Game.Core {
 public interface ITilePainter { void Paint(); }
 public class TileMap : ITilePainter {
  public const int MaxTiles=64;
  public static int SharedCount;
  private int hidden;
  [Fact] public void Paint_applies_tiles() {}
  public void Paint() {}
  public struct Cell { public const byte Empty=0; }
 }
 internal class Hidden {}
}
namespace Game.World {
 public record struct Tile(int X,int Y);
 public record Layer(string Name);
 public delegate void PaintHandler();
}"#;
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
    let mut i = index_with![file => src];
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
    i.insert(
        "Math.cs",
        "namespace Game; public static class MathOps {public static void Scale(){}}",
    );
    assert_eq!(i.resolve("Game.MathOps.Scale").count(), 1);
    assert_eq!(targets(&i, file), [vec![], vec![file], vec!["Math.cs"]]);
}

#[test]
fn external_segments() {
    let index = index_with!["App.cs" => "using global::Vendor.Core.IO;"];
    let span = index.file_imports("App.cs").next().unwrap();
    let resolution = index.resolve_import(span);
    let import = &resolution.external[0].import;
    assert_eq!(import.specifier(), "Vendor::Core::IO");
    assert!(import.matches_declared("Vendor::Core::IO"));
    assert!(import.matches_declared("Vendor.Core"));
    assert!(!import.matches_declared("Vendor::Cor"));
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
    assert!(!meta.capabilities.symbol_level_imports);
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
