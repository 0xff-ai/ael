use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind::*};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_gdscript::register(&mut b);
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
fn gdscript_members_and_preload_targets() {
    let file = "game/audio/night_audio.gd";
    let src = r#"extends "res://game/core/base.gd"
class_name NightAudio
signal heartbeat
const MAX_CHANNELS := 8
static var shared_count := 0
enum State { OFF, ON }
func test_audio_boot():
    pass
func _ready():
    var scene = load("./other.gd")
class Inner:
    const INNER_LIMIT := 2
    func run():
        pass
var library = preload("res://game/audio/library.gd")"#;
    let groups = &[
        (Class, "NightAudio NightAudio.Inner"),
        (
            Const,
            "NightAudio.heartbeat NightAudio.MAX_CHANNELS NightAudio.Inner.INNER_LIMIT",
        ),
        (Static, "NightAudio.shared_count"),
        (Enum, "NightAudio.State"),
        (Method, "NightAudio.Inner.run"),
    ];
    let mut i = index_with![file => src];
    let resolve = |name| i.resolve(name).next().unwrap();
    for &(kind, names) in groups {
        for name in names.split_whitespace() {
            let span = resolve(name);
            assert_eq!(span.kind(), kind, "{name}");
            assert!(span.is_public(), "{name}");
            assert_eq!(
                span.canonical_name(),
                "game::audio::night_audio::".to_owned() + &name.replace('.', "::")
            );
        }
    }
    assert!(resolve("NightAudio.test_audio_boot").is_test());
    assert!(!resolve("NightAudio._ready").is_public());
    let paths = [
        "game/core/base.gd",
        "game/audio/other.gd",
        "game/audio/library.gd",
    ];
    for (p, body) in paths.into_iter().zip([
        "class_name Base",
        "func run():\n    pass",
        "const SOUNDS := {}",
    ]) {
        i.insert(p, body);
    }
    assert_eq!(targets(&i, file), paths.map(|p| vec![p]));
}

#[test]
fn external_segments() {
    let index = index_with!["app.gd" => r#"var lib = load("res://addons/lib.gd")"#];
    let span = index.file_imports("app.gd").next().unwrap();
    let resolution = index.resolve_import(span);
    let import = &resolution.external[0].import;
    assert_eq!(import.specifier(), "res://addons/lib.gd");
    assert!(import.matches_declared("res://addons/lib.gd"));
    assert!(import.matches_declared("res://addons"));
    assert!(!import.matches_declared("res://add"));
}

#[test]
fn local_imports_class_name_and_relative_paths() {
    let mut i = index_with![
        "game/app.gd" => "extends Actor\nconst X = preload(\"other.gd\")\nconst Y = load(\"Actor\")",
        "actor.gd" => "class_name Actor",
        "other.gd" => "",
        "game/other.gd" => "",
    ];
    assert_eq!(
        targets(&i, "game/app.gd"),
        [vec!["actor.gd"], vec!["game/other.gd"], vec![]]
    );
    i.insert("game/child.gd", r#"extends "other.gd""#);
    assert_eq!(targets(&i, "game/child.gd"), [vec!["game/other.gd"]]);
}

#[test]
fn gdscript_function_locals_are_not_file_anchors() {
    let source =
        "func outer():\n    const helper = 1\n    var f = func():\n        const helper = 2\n";
    let spans = REGISTRY.extract_symbols("app.gd".as_ref(), source);
    assert!(spans.iter().any(|s| s.name == "outer"));
    assert!(!spans.iter().any(|s| s.name == "helper"));
}
