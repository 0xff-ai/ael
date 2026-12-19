use std::path::Path;

use ael_ast::SymbolKind;
use rstest::rstest;

type SymbolIndex = ael_ast::SymbolIndex<
    ael_ast::SinglePackWithModel<ael_lang_python::PythonLang, ael_lang_python::PyProjectModel>,
>;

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
    let mut index = SymbolIndex::new(ael_lang_python::registry());
    let config = ael_lang_python::registry()
        .config_from_ignore_patterns(&[])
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
    let mut index = SymbolIndex::new(ael_lang_python::registry());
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
    let labels = ael_lang_python::registry().extract_labels(
        Path::new("src/billing/ledger.py"),
        "def post(x):\n    # @ael-label audit\n    return x\n",
    );
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].tag, "audit");
    assert!(labels[0].scope_hash.is_some());
}
