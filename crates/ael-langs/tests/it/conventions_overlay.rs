use ael_ast::{
    core::registry::SinglePackWithModel,
    project_model::{LoadInput, ManifestPattern},
    resolve::Tier,
    *,
};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const MODEL: ProjectModelId = ProjectModelId::new("layout");
#[derive(Default, Clone)]
struct Layout;
impl ProjectModel for Layout {
    type Loaded = Vec<String>;
    type FileCache = ();
    fn id(&self) -> ProjectModelId {
        MODEL
    }
    fn manifests(&self) -> &'static [ManifestPattern] {
        &[ManifestPattern::RootExact("layout")]
    }
    fn load(&self, input: &LoadInput) -> ModelLoad<Self::Loaded> {
        let mut result = ModelLoad::default();
        if let Some(bytes) = input.manifests.get("layout") {
            result.data = vec![format!("{}/**", std::str::from_utf8(bytes).unwrap())];
        }
        result
    }
    fn fingerprint(&self, _: &ModelLoad<Self::Loaded>) -> [u8; 32] {
        [0; 32]
    }
    fn conventions(&self, m: &ModelLoad<Self::Loaded>) -> Conventions {
        Conventions {
            test_globs: m.data.clone(),
            ..Default::default()
        }
    }
}
static PARSES: AtomicUsize = AtomicUsize::new(0);
#[derive(Clone)]
struct CountingRust(&'static LanguageMeta);
impl Language for CountingRust {
    type FileData = ();
    type State = ();
    type Models<'a> = &'a ModelLoad<Vec<String>>;
    fn meta(&self) -> &'static LanguageMeta {
        self.0
    }
    fn models(&self) -> &'static [ProjectModelId] {
        &[MODEL]
    }
    fn grammar(&self, _: &Path) -> tree_sitter::Language {
        tree_sitter_rust::LANGUAGE.into()
    }
    fn extract(&self, _: &RepoPath, _: &str, _: &tree_sitter::Tree) -> Extracted<()> {
        PARSES.fetch_add(1, Ordering::Relaxed);
        Extracted::new(vec![], ())
    }
}
#[test]
fn layout_replays_cached_tiers_without_parsing() {
    let rust = ael_langs::builtins()
        .languages()
        .find(|m| m.id.as_str() == "rust")
        .unwrap();
    let registry = Box::leak(Box::new(Registry::new(SinglePackWithModel {
        lang: CountingRust(rust),
        model: Layout,
    })));
    let mut index = SymbolIndex::new(registry);
    let file = "qa/example.rs";
    index.insert(file, "");
    index.insert_verification_only("qa/fixed.rs", "");
    let before = index.clone();
    for dir in ["qa", "other", "qa"] {
        index.insert("layout", dir);
        assert_eq!(index.contains_file(file), dir != "qa");
        assert_eq!(index.tier("qa/fixed.rs"), Some(Tier::VerificationOnly));
    }
    index.remove_file("layout");
    assert!(index.contains_file(file) && before.contains_file(file));
    assert_eq!(PARSES.load(Ordering::Relaxed), 2);
}
