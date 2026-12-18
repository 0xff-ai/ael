use ael_ast::{
    project_model::{LoadInput, ManifestPattern},
    resolve::{FileFlags, Tier},
    *,
};
use std::sync::atomic::{AtomicUsize, Ordering};

const MODEL: ProjectModelId = ProjectModelId::new("layout");
struct Layout;
impl ProjectModel for Layout {
    type Loaded = Vec<String>;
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
struct Toy;
impl Language for Toy {
    type FileData = ();
    type State = ();
    fn meta(&self) -> &'static LanguageMeta {
        &super::resolver_contract::TOY
    }
    fn models(&self) -> &'static [ProjectModelId] {
        &[MODEL]
    }
    fn parse(&self, file: &RepoPath, _: &[u8]) -> ParsedFile<()> {
        PARSES.fetch_add(1, Ordering::Relaxed);
        ParsedFile {
            file: file.clone(),
            language: self.meta().id,
            flags: FileFlags::EMPTY,
            spans: vec![],
            labels: vec![],
            data: ().into(),
            issues: vec![],
        }
    }
}
#[test]
fn layout_replays_cached_tiers_without_parsing() {
    let mut b = RegistryBuilder::new();
    b.model(Layout);
    b.language(Toy);
    let mut index = SymbolIndex::new(Box::leak(Box::new(b.build())));
    let file = "qa/example.toy";
    index.insert(file, "");
    index.insert_verification_only("qa/fixed.toy", "");
    let before = index.clone();
    for dir in ["qa", "other", "qa"] {
        index.insert("layout", dir);
        assert_eq!(index.contains_file(file), dir != "qa");
        assert_eq!(index.tier("qa/fixed.toy"), Some(Tier::VerificationOnly));
    }
    index.remove_file("layout");
    assert!(index.contains_file(file) && before.contains_file(file));
    assert_eq!(PARSES.load(Ordering::Relaxed), 2);
}
