use std::path::Path;

use crate::support::TestRepo;
use ael_ast::{FileUpdate, FileUpdateMode, IndexConfig};
use ael_langs::SymbolIndex;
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
    let mut i = SymbolIndex::for_checkout(Path::new("."), &config, ael_langs::builtins());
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
    let cold = || SymbolIndex::build_with_registry(repo.root(), &config, ael_langs::builtins());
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

#[rstest]
#[case(
    "csharp",
    "App.cs",
    "using Game.Core;\nusing static global::Game.Core.MathOps;",
    "Types.cs",
    "namespace Game.Core; public class MathOps {}",
    "namespace Other; public class MathOps {}"
)]
#[case(
    "gdscript",
    "app.gd",
    "extends Actor\nvar lib = preload(\"res://lib.gd\")\n",
    "lib.gd",
    "class_name Actor\n",
    "class_name Other\n"
)]
#[case(
    "luau",
    "app.luau",
    "local lib = require(\"./lib\")",
    "lib/init.lua",
    "return {}",
    "return 1"
)]
fn provider_updates_match_cold_builds(
    #[case] lang: &str,
    #[case] caller: &str,
    #[case] imports: &str,
    #[case] file: &str,
    #[case] source: &str,
    #[case] edited: &str,
    #[values(false, true)] ignored: bool,
) {
    let repo = TestRepo::non_git();
    repo.write(caller, imports);
    let patterns: Vec<_> = ignored.then(|| file.to_owned()).into_iter().collect();
    let config = crate::language_config(lang, &patterns);

    let cold = || SymbolIndex::build_with_registry(repo.root(), &config, ael_langs::builtins());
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
