use std::collections::BTreeSet;

use crate::support::TestRepo;
use ael_ast::{IndexConfig, SymbolIndex};

#[rstest::rstest]
#[case(ael_langs::builtins().config_from_ignore_patterns(&["tests/**".into()]), &[
    ("src/lib.rs","pub mod api; pub fn boot()->i32{1}"),
    ("src/api.rs","use crate::boot; pub fn serve()->i32{boot()}"),
    ("web/package.json",r#"{"type":"module"}"#),
    ("web/app.ts","import {helper} from './util'; export function run(){return helper()}"),
    ("web/util.ts","export function helper(){return 7}"),
    ("py/app.py","def compute(x:int)->int:\n    return x+1"),
    ("app.go","package app"),
    ("c/core.c","#include \"core.h\"\nint core_init(void){return 0;}"),
    ("c/core.h","int core_init(void);"),
    ("tests/smoke.rs","#[test] fn smoke_test(){assert_eq!(1,1);}")
])]
fn parallel_index(#[case] config: IndexConfig, #[case] files: &[(&str, &str)]) {
    let repo = TestRepo::non_git();
    for &(file, body) in files {
        repo.write(file, body);
    }
    let live = SymbolIndex::build_with_registry(repo.root(), &config, ael_langs::builtins());
    let mut seq = SymbolIndex::for_checkout(repo.root(), &config, ael_langs::builtins());
    for &(file, body) in files {
        seq.insert(file, body);
    }
    seq.refresh_probes(&ael_ast::DirSource::new(repo.root()));
    assert!(live.same_state(&seq));
    assert!(live.parsed_files().eq(seq.parsed_files()));
    assert_eq!(live.indexed_languages(), seq.indexed_languages());
    assert_eq!(live.spans(), seq.spans());
    assert_eq!(live.verification_spans(), seq.verification_spans());
    for s in live.spans().iter().filter(|s| s.is_import()) {
        assert_eq!(
            live.resolve_import_outcome(s),
            seq.resolve_import_outcome(s)
        );
    }
    if live.contains_file("app.go") {
        for (manifest, suffix) in [
            ("nested/package.json", ".ts"),
            ("./tsconfig.json", ".ts"),
            ("nested/Cargo.toml", ".rs"),
            ("go.mod", ".go"),
            ("go.work", ".go"),
            ("pyproject.toml", ".py"),
        ] {
            let affected = live.routing_affected(&live, &[manifest.into()]);
            let expected = live
                .parsed_files()
                .filter(|p| p.ends_with(suffix))
                .collect::<BTreeSet<_>>();
            assert_eq!(affected, expected);
        }
        assert!(live.routing_affected(&live, &[]).is_empty());
    }
}

#[test]
fn discovery_ignores_production_exclusions() {
    let repo = TestRepo::non_git();
    let manifests = [
        ("cfg/Cargo.toml", "[package]\nname='app'"),
        ("cfg/package.json", "{}"),
        ("cfg/pyproject.toml", "[project]\nname='app'"),
        ("cfg/go.mod", "module app"),
        ("cfg/tsconfig.json", r#"{"extends":"./options"}"#),
        ("cfg/options.json", r#"{"extends":"./base.json"}"#),
        ("cfg/base.json", "{}"),
    ];
    for (file, src) in manifests {
        repo.write(file, src);
    }
    repo.write("tests/tsconfig.json", "{}");
    repo.write("fixtures/Cargo.toml", "[package\nbroken =");
    repo.write("fixtures/bad.rs", "fn broken(");
    let config = ael_langs::builtins()
        .config_from_ignore_patterns(&["cfg/**".into(), "tests/**".into()])
        .with_exclude(ael_ast::IgnoreFilter::new(["fixtures/**".into()]));
    let index = SymbolIndex::build_with_registry(repo.root(), &config, ael_langs::builtins());
    for (file, src) in manifests {
        assert_eq!(
            index.input_digests()[file],
            blake3::hash(src.as_bytes()),
            "{file}"
        );
    }
    assert!(index.input_digests().contains_key("tests/tsconfig.json"));
    assert!(!index.input_digests().contains_key("fixtures/Cargo.toml"));
    assert!(!index.input_digests().contains_key("fixtures/bad.rs"));
    assert_eq!(index.manifest_issues().count(), 0);
}
