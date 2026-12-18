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

#[rstest]
#[case(false)]
#[case(true)]
fn provider_updates_match_cold_builds(#[case] ignored: bool) {
    let caller = "App.cs";
    let imports = "using Game.Core;\nusing static global::Game.Core.MathOps;";
    let file = "Types.cs";
    let source = "namespace Game.Core; public class MathOps {}";
    let edited = "namespace Other; public class MathOps {}";

    let repo = TestRepo::non_git();
    repo.write(caller, imports);
    let patterns: Vec<_> = ignored.then(|| file.to_owned()).into_iter().collect();
    let config = IndexConfig::from_ignore_patterns_in(&REGISTRY, &patterns)
        .with_languages(EnabledLanguages::bind_in(&REGISTRY, &["csharp".into()].into()).unwrap());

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
