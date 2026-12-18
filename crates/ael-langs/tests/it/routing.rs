use std::path::Path;

use crate::support::TestRepo;
use ael_ast::{FileUpdate, FileUpdateMode, IndexConfig, SymbolIndex};
use rstest::rstest;

pub(super) fn targets(index: &SymbolIndex, file: &str) -> Vec<Vec<String>> {
    index
        .file_imports(file)
        .map(|s| index.resolve_import_targets(s))
        .collect()
}

#[rstest]
#[case("app.gd", r#"extends "res://scripts/base.gd"
var stats = preload("res://scripts/Stats.cs")"#,
    &[("game/scripts/base.gd", "class_name Base"), ("game/scripts/Stats.cs", "public class Stats {}"), ("other/not_scripts/base.gd", "extends Node")],
    &["game/scripts/base.gd", "game/scripts/Stats.cs"])]
fn cross_language_local_imports(
    #[case] caller: &str,
    #[case] src: &str,
    #[case] files: &[(&str, &str)],
    #[case] expected: &[&str],
) {
    let mut i = index_with![caller => src];
    for &(path, body) in files {
        i.insert(path, body);
    }
    assert!(
        targets(&i, caller)
            .iter()
            .map(|v| v.join(","))
            .eq(expected.iter().copied())
    );
}

#[test]
fn ambiguous_cross_language_resource() {
    let mut index = index_with!["a.gd" => r#"var x=preload("res://Stats.cs")"#];
    for dir in ["game", "other"] {
        let before = index.clone();
        let file = format!("{dir}/Stats.cs");
        index.insert(&file, "public class Stats {}");
        assert!(index.routing_affected(&before, &[file]).contains("a.gd"));
    }
    let span = index.file_imports("a.gd").next().unwrap();
    let outcome = index.resolve_import_outcome(span);
    assert!(
        matches!(outcome.issues.as_slice(), [ael_ast::resolve::ResolutionIssue::Ambiguous { candidates }] if candidates.len() == 2)
    );
    assert!(outcome.resolution.files.is_empty() && outcome.resolution.external.is_empty());
}

#[test]
fn checkout_policy() {
    use FileUpdateMode::*;
    let config = ael_langs::builtins().config_from_ignore_patterns(&[]);
    let mut i = SymbolIndex::for_checkout(Path::new("."), &config);
    let java = "class A {}";
    i.insert("A.java", java);
    i.insert_verification_only("B.java", "class B {}");
    i.replace_file("C.java", "class C {}");
    assert!(!i.has_source());
    assert_eq!(i.verification_files().count(), 0);
    let update = |path: &str, src: &str, mode| FileUpdate {
        path: path.into(),
        bytes: src.into(),
        mode,
    };
    let edits = [
        update("A.java", java, InsertProduction),
        update("lib.rs", "pub struct X;", Replace),
    ];
    assert!(!i.is_enabled_source("A.java"));
    i.apply_batch(&edits[..1]);
    assert!(!i.contains_file("A.java"));
    i.apply_batch(&edits);
    assert!(i.parsed_files().eq(["lib.rs"]));
    assert!(!i.verification_files().any(|f| f == "A.java"));
    let raw = index_with!["A.java" => java];
    assert!(raw.contains_file("A.java"));
}

#[test]
fn polyglot_provider_changes_match_cold_builds() {
    let repo = TestRepo::non_git();
    let caller = "app.gd";
    let imports = "var stats = preload(\"res://Stats.cs\")\n";
    let file = "game/Stats.cs";
    let source = "public class Stats {}";
    repo.write(caller, imports);
    let config: IndexConfig = ael_langs::builtins()
        .config_from_ignore_patterns(&[])
        .with_languages(
            ael_langs::builtins()
                .bind_languages(&["gdscript".into(), "csharp".into()].into())
                .unwrap(),
        );
    let cold = || SymbolIndex::build_with_config(repo.root(), &config);
    let mut index = cold();
    repo.write(file, source);
    let before = index.clone();
    index.insert(file, source);
    let fresh = cold();
    assert!(
        index
            .routing_affected(&before, &[file.into()])
            .contains(caller)
    );
    assert_eq!(index.spans(), fresh.spans());
    assert_eq!(targets(&index, caller), [vec![file]]);
}
