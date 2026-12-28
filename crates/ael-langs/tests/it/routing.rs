use std::path::Path;

use ael_ast::{FileUpdate, FileUpdateMode, SymbolIndex};

#[test]
fn checkout_policy() {
    use FileUpdateMode::*;
    let config = ael_langs::builtins()
        .config_from_exclude_patterns(&[])
        .with_languages(
            ael_langs::builtins()
                .select_languages([ael_langs::builtins().language_id("rust").unwrap()].into())
                .unwrap(),
        );
    let mut i = SymbolIndex::for_checkout(Path::new("."), &config, ael_langs::builtins());
    let py = "def run(): pass\n";
    i.insert("app.py", py);
    i.insert_test("test_app.py", "def test_run(): pass\n");
    i.replace_file("other.py", "def other(): pass\n");
    assert!(!i.has_source());
    assert_eq!(i.verification_files().count(), 0);
    let update = |path: &str, src: &str, mode| FileUpdate {
        path: path.into(),
        bytes: src.into(),
        mode,
    };
    let edits = [
        update("app.py", py, InsertProduction),
        update("lib.rs", "pub struct X;", Replace),
    ];
    assert!(!i.is_enabled_source("app.py"));
    i.apply_batch(&edits[..1]);
    assert!(!i.contains_file("app.py"));
    i.apply_batch(&edits);
    assert!(i.parsed_files().eq(["lib.rs"]));
    assert!(!i.verification_files().any(|f| f == "app.py"));
    let raw = ael_langs::builtins().test_index(&[("app.py", py)]);
    assert!(raw.contains_file("app.py"));
}
