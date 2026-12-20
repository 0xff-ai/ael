use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{IndexConfig, Registry, RegistryBuilder, SymbolIndex, SymbolKind};
use rstest::rstest;

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_python::register(&mut b);
    b.build()
});

fn targets(index: &SymbolIndex, file: &str) -> Vec<Vec<String>> {
    index
        .file_imports(file)
        .map(|s| index.resolve_import_targets(s))
        .collect()
}

#[rstest]
#[case("a/pkg/__init__.py")]
#[case("a/pkg.py")]
fn concrete_python_prefix_blocks_later_children(#[case] parent: &str) {
    let mut index = SymbolIndex::new(&REGISTRY);
    let config = IndexConfig::from_ignore_patterns_in(REGISTRY.schema(), &[])
        .try_with_source_roots(&[("python".into(), vec!["a".into(), "b".into()])].into())
        .unwrap();
    index.set_source_roots(config.source_roots());
    index.insert("app.py", "import pkg.sub\nfrom pkg import sub\n");
    index.insert("b/pkg/sub.py", "");
    index.insert("a/pkg/other.py", "");
    assert_eq!(targets(&index, "app.py")[0], ["b/pkg/sub.py"]);
    index.insert(parent, "");
    let routes = targets(&index, "app.py");
    assert!(routes[0].is_empty());
    assert_eq!(routes[1], [parent]);
}

#[test]
fn python_declarations_labels_and_pyproject_roots() {
    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert(
        "pyproject.toml",
        r#"[project]
name = "billing"
[tool.setuptools.packages.find]
where = ["src"]
"#,
    );
    index.insert(
        "src/billing/ledger.py",
        r#"class Ledger:
    def post(self, cents: int) -> int:
        # @ael-label audit
        return cents
"#,
    );
    index.insert(
        "src/billing/api.py",
        "from billing.ledger import Ledger\nimport requests\n",
    );
    assert_eq!(
        targets(&index, "src/billing/api.py"),
        [vec!["src/billing/ledger.py"], vec![]]
    );
    let post = index.resolve("Ledger.post").next().unwrap();
    assert_eq!(post.kind(), SymbolKind::Method);
    assert!(post.is_public());
    let labels = REGISTRY.extract_labels(
        Path::new("src/billing/ledger.py"),
        "def post(x):\n    # @ael-label audit\n    return x\n",
    );
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].tag, "audit");
    assert!(labels[0].scope_hash.is_some());
}
