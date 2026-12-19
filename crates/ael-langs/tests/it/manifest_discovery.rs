use std::collections::BTreeSet;

use crate::support::TestRepo;
use ael_ast::IndexConfig;
use ael_langs::SymbolIndex;

#[rstest::rstest]
fn cargo_names(#[values(true, false)] manifest_first: bool) {
    let manifest = "crates/alias/Cargo.toml";
    let lib = "crates/alias/src/lib.rs";
    let caller = "crates/client/src/lib.rs";
    let package = "[package]\nname='foo-bar'\nversion.workspace=true";
    let mut i = ael_langs::builtins().new_index();
    i.insert("Cargo.toml", "[workspace]\nmembers=['crates/*']");
    if manifest_first {
        i.insert(manifest, package);
    }
    i.insert(lib, "pub fn secret() {}");
    i.insert(
        caller,
        "use alias::secret;\nuse foo_bar::secret;\nuse custom_lib::secret;",
    );
    let check = |i: &SymbolIndex, line, invalid| {
        let imports = i
            .file_imports(caller)
            .filter(|s| i.resolve_import_targets(s) == [lib]);
        assert!(imports.map(ael_ast::SymbolSpan::start_line).eq([line]));
        let mut errors = i.manifest_issues().filter(|e| e.operation == "parse");
        if invalid {
            let e = errors.next().unwrap();
            assert_eq!(e.path.as_str(), manifest);
            assert!(!e.message.is_empty());
        }
        assert!(errors.next().is_none());
    };
    if !manifest_first {
        check(&i, 1, false);
        i.insert(manifest, package);
    }
    check(&i, 2, false);
    let before = i.clone();
    i.replace_file(manifest, &format!("{package}\n[lib]\nname='custom_lib'"));
    assert_eq!(i.routing_affected(&before, &[]), [caller].into());
    assert_eq!(i.spans(), before.spans());
    check(&i, 3, false);
    for (src, line) in [("[package", 1), ("[workspace]", 1), (package, 2)] {
        i.replace_file(manifest, src);
        check(&i, line, src == "[package");
    }
    i.remove_file(manifest);
    check(&i, 1, false);
}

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
#[case(crate::language_config("solidity", &[]), &[
    ("foundry.toml","[profile.default]\nlibs=['lib']\nremappings=['@core/=src/core/']"),
    ("remappings.txt","@math/=src/math/"),
    ("lib/solmate/src/ERC20.sol","contract ERC20 {}"),
    ("src/math/FixedPoint.sol","library FixedPoint {function mul(uint a,uint b) internal pure returns(uint){return a*b;}}"),
    ("src/core/Vault.sol","import '@math/FixedPoint.sol'; import 'solmate/ERC20.sol'; contract Vault {function deposit(uint x) external {}}"),
    ("src/periphery/Router.sol","import '@core/Vault.sol'; contract Router {function route() external {}}")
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
    let index = ael_langs::builtins().build_index(repo.root(), &["cfg/**".into()]);
    for (file, src) in manifests {
        assert_eq!(
            index.input_digests()[file],
            blake3::hash(src.as_bytes()),
            "{file}"
        );
    }
}
