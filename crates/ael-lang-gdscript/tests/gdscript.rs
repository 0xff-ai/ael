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

#[rstest]
#[case(false)]
#[case(true)]
fn provider_updates_match_cold_builds(#[case] ignored: bool) {
    let caller = "app.gd";
    let imports = "extends Actor\nvar lib = preload(\"res://lib.gd\")\n";
    let file = "lib.gd";
    let source = "class_name Actor\n";
    let edited = "class_name Other\n";

    let repo = TestRepo::non_git();
    repo.write(caller, imports);
    let patterns: Vec<_> = ignored.then(|| file.to_owned()).into_iter().collect();
    let config = IndexConfig::from_ignore_patterns_in(&REGISTRY, &patterns)
        .with_languages(EnabledLanguages::bind_in(&REGISTRY, &["gdscript".into()].into()).unwrap());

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
