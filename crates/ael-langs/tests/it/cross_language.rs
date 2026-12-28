use crate::support::TestRepo;
use ael_ast::test_support::contract_hash;
use ael_ast::*;
use ael_testkit::{fixture_files, fixture_str};
use rstest::rstest;
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn production_line_counts_and_changed_symbols() {
    let mut index = ael_langs::builtins().test_index(&fixture_files!(
        "cross_language/production_line_counts_and_changed_symbols",
        ["a.rs", "b.rs", "c.py"]
    ));
    index.insert_test(
        "tests/t.rs",
        fixture_str!("cross_language/production_line_counts_and_changed_symbols/tests/t.rs"),
    );
    let counts = [("a.rs", 1), ("b.rs", 5), ("c.py", 2)];
    assert_eq!(index.file_line_counts(), counts.into());
    let touched = symbols_touching_lines(index.file("b.rs"), &BTreeSet::from([1, 2]));
    assert!(touched.iter().any(|span| span.name == "alpha"));
    assert!(touched.iter().all(|span| !span.is_import()));
    assert!(touched.iter().all(|span| span.name != "beta"));
}

/// Each request keeps its own specifier and matches whole path segments of a declared package.
#[rstest]
#[case::rust("a.rs", "use foo_bar::Thing;", "foo_bar", &["foo-bar"], "foo")]
#[case::typescript("a.ts", "import '@org/pkg/sub';", "@org/pkg/sub", &["@org/pkg"], "@org/p")]
#[case::go("a.go", "package a\nimport \"org.io/mod\"", "org.io/mod", &["org.io"], "org")]
#[case::python("a.py", "from p.sub import x", "p/sub", &["p.sub.x"], "p.sub.y")]
#[case::c("a.c", "#include <sys/a.h>", "sys/a.h", &["<sys/a.h>"], "a.h")]
#[case::luau(
    "a.luau",
    r#"local lib = require("@vendor/lib")"#,
    "@vendor/lib",
    &["@vendor/lib", "@vendor"],
    "@vend"
)]
#[case::csharp(
    "a.cs",
    "using global::Vendor.Core.IO;",
    "Vendor::Core::IO",
    &["Vendor::Core::IO", "Vendor.Core"],
    "Vendor::Cor"
)]
#[case::gdscript(
    "a.gd",
    r#"var lib = load("res://addons/lib.gd")"#,
    "res://addons/lib.gd",
    &["res://addons/lib.gd", "res://addons"],
    "res://add"
)]
fn external_package_boundaries(
    #[case] file: &str,
    #[case] source: &str,
    #[case] specifier: &str,
    #[case] declared: &[&str],
    #[case] other: &str,
) {
    let index = ael_langs::builtins().test_index(&[(file, source)]);
    let span = index.file_imports(file).next().unwrap();
    let import = &index.resolve_import(span).external[0].import;
    assert_eq!(import.specifier(), specifier);
    for package in declared {
        assert!(import.matches_declared(package), "{package}");
    }
    assert!(!import.matches_declared(other), "{other}");
}

/// `src/` holds the caller, so `../..` leaves the repository and `..` stays inside it.
#[rstest]
#[case::python(
    "src/client.py",
    "from ...shared import run\nfrom ..shared import run as ok\n",
    "shared/__init__.py",
    "def run(): pass\n"
)]
#[case::c(
    "src/client.c",
    "#include \"../../shared.h\"\n#include \"../shared.h\"\n",
    "shared.h",
    "void run(void);\n"
)]
#[case::typescript(
    "src/client.ts",
    "import { run } from '../../shared';\nimport { run as ok } from '../shared';\n",
    "shared/index.ts",
    "export function run() {}\n"
)]
fn relative_imports_cannot_leave_the_repository(
    #[case] caller: &str,
    #[case] imports: &str,
    #[case] target: &str,
    #[case] declaration: &str,
) {
    let index = ael_langs::builtins().test_index(&[(caller, imports), (target, declaration)]);
    assert_eq!(index.imports(caller), [vec![], vec![target.to_owned()]]);
}

/// Declarators that share one statement are pinned separately.
#[rstest]
#[case::luau("a.luau", "local x,y=1,2", "local x,y=1,3")]
#[case::csharp(
    "a.cs",
    "class C {static int x=1,y=2;}",
    "class C {static int x=1,y=3;}"
)]
#[case::cuda("a.cu", "__device__ void x(),y(int);", "__device__ void x(),y(float);")]
fn sibling_signatures_isolate_changes(
    #[case] file: &str,
    #[case] before: &str,
    #[case] after: &str,
) {
    let [before, after] = [before, after]
        .map(|source| ael_langs::builtins().extract_symbols(Path::new(file), source));
    assert_eq!(contract_hash(&before, "x"), contract_hash(&after, "x"));
    assert_ne!(contract_hash(&before, "y"), contract_hash(&after, "y"));
}

#[rstest]
#[case::luau(
    "a.luau",
    "local function outer() local function helper() end end\nlocal f = function() local function helper() end end"
)]
#[case::gdscript(
    "a.gd",
    fixture_str!("cross_language/function_locals_are_not_file_anchors/gdscript/a.gd")
)]
fn function_locals_are_not_file_anchors(#[case] file: &str, #[case] source: &str) {
    let spans = ael_langs::builtins().extract_symbols(Path::new(file), source);
    assert!(spans.iter().any(|span| span.name == "outer"));
    assert!(!spans.iter().any(|span| span.name == "helper"));
}

#[rstest]
#[case::ts_exported_interface(
    "a.ts",
    "interface Api {x:string}",
    "export interface Api {x:string}",
    false
)]
#[case::ts_exported_type("a.ts", "type Api={x:string}", "export type Api={x:string}", false)]
#[case::ts_default_export(
    "a.ts",
    "export interface Api {}",
    "export default interface Api {}",
    false
)]
#[case::rust_macro_trailing_comma(
    "a.rs",
    "trait Api { const N:usize=choose!(x); }",
    "trait Api { const N:usize=choose!(x,); }",
    false
)]
#[case::rust_macro_tuple(
    "a.rs",
    "trait Api { const N:usize=choose!((x)); }",
    "trait Api { const N:usize=choose!((x,)); }",
    false
)]
#[case::rust_const_block(
    "a.rs",
    "trait Api { const N:usize={const fn f()->usize{1} f()}; }",
    "trait Api { const N:usize={const fn f()->usize{2} f()}; }",
    false
)]
#[case::rust_formatting_and_body(
    "a.rs",
    "trait Api<T>{fn f(x:(T,T)){a()}}",
    "trait Api<T,>{fn f(x:(T,T,),){b()}}",
    true
)]
fn contract_hash_covers_the_api_surface(
    #[case] file: &str,
    #[case] before: &str,
    #[case] after: &str,
    #[case] same: bool,
) {
    let [before, after] = [before, after]
        .map(|source| ael_langs::builtins().extract_symbols(Path::new(file), source));
    assert_eq!(
        contract_hash(&before, "Api") == contract_hash(&after, "Api"),
        same
    );
}

/// A nested manifest is a build unit only when its directory holds sources.
#[rstest]
#[case::python(
    "pyproject.toml",
    ["[project]\nname='root'", "[project]\nname='member'"],
    "member/app.py",
    "class Token: pass"
)]
#[case::foundry(
    "foundry.toml",
    ["[profile.default]", "[profile.default]"],
    "member/Token.sol",
    "contract Token {}"
)]
fn build_units_require_sources(
    #[case] manifest: &str,
    #[case] manifests: [&str; 2],
    #[case] source_file: &str,
    #[case] source: &str,
) {
    let [root, nested] = manifests;
    let repo = TestRepo::non_git();
    repo.write(manifest, root)
        .write(&format!("member/{manifest}"), nested)
        .write(&format!("other/{manifest}"), nested)
        .write(source_file, source);
    let index = ael_langs::builtins().fixture_index(repo.root());
    let roots: BTreeSet<_> = index
        .build_units()
        .into_iter()
        .map(|unit| unit.root.to_string())
        .collect();
    assert_eq!(roots, BTreeSet::from(["".to_owned(), "member".to_owned()]));
}

#[test]
fn named_and_wildcard_imports() {
    for (file, source) in [
        ("a.rs", "use crate::m::X as Y;\nuse crate::n::*;"),
        ("a.ts", "import {X as Y} from './m'; export * from './n';"),
    ] {
        let mut index = ael_langs::builtins().new_index();
        index.insert(file, source);
        use itertools::Itertools;
        let (named, wildcard) = index.file_imports(file).collect_tuple().unwrap();
        let mention = |matches, precise| ImportMention { matches, precise };
        assert_eq!(named.import_mentions("X"), mention(true, true));
        assert_eq!(named.import_mentions("Y"), mention(false, true));
        assert_eq!(wildcard.import_mentions("Z"), mention(true, false));
    }
}

#[test]
fn contract_hashes_preserve_literals_and_elide_bodies() {
    let rust = fixture_str!(
        "cross_language/contract_hashes_preserve_literals_and_elide_bodies/rust/api.rs"
    );
    let interface = fixture_str!(
        "cross_language/contract_hashes_preserve_literals_and_elide_bodies/interface/api.ts"
    );
    let alias = fixture_str!(
        "cross_language/contract_hashes_preserve_literals_and_elide_bodies/alias/api.ts"
    );
    let body = fixture_str!(
        "cross_language/contract_hashes_preserve_literals_and_elide_bodies/body/api.rs"
    );
    let wrapped = fixture_str!(
        "cross_language/contract_hashes_preserve_literals_and_elide_bodies/wrapped/api.ts"
    );
    let split = alias.replace("= ", "=\n | /* note */ ").replace(';', "");
    let rust_changes = &["Send", "= T", "(T,)", "{ (x,) }", "x: T"][..];
    for (file, source, equivalent, changes) in [
        ("api.rs", rust, body, rust_changes),
        ("api.ts", interface, wrapped, &["readonly ", ": T;", "get"]),
        ("api.ts", alias, split.as_str(), &["x  ", "string"]),
    ] {
        let hash = |text: &str| {
            let symbols = ael_langs::builtins().extract_symbols(Path::new(file), text);
            let api = symbols.iter().find(|s| s.name == "Api").unwrap();
            api.signature_hash_for_scheme(ael_ast::PinScheme::Contract)
                .unwrap()
        };
        assert_eq!(hash(source), hash(equivalent));
        for old in changes.iter().copied().chain(["a  b"]) {
            assert_ne!(hash(source), hash(&source.replace(old, "")), "{old}");
        }
    }
}

#[test]
fn type_only_origins() {
    use TypeOnlyOrigin::*;
    let ts = fixture_str!("cross_language/type_only_origins/a.ts");
    let py = fixture_str!("cross_language/type_only_origins/a.py");
    let cases = [
        ("a.ts", ts, ExplicitTypeDeclaration),
        ("a.py", py, ProvenTypingGuard),
    ];
    for (file, text, origin) in cases {
        let mut index = ael_langs::builtins().new_index();
        index.insert(file, text);
        let imports = index.file_imports(file).skip(usize::from(file == "a.py"));
        let origins = imports.map(|span| index.import_type_only_origin(span));
        assert!(origins.eq([origin, Ordinary]));
    }
}

#[test]
fn checkout_failures_and_ignored_reexports() {
    let repo = TestRepo::non_git();
    let root = repo.path("missing");
    let manifests = ael_langs::builtins().manifests_only(&root).0;
    for index in [ael_langs::builtins().build_index(&root, &[]), manifests] {
        let issue = index.lower_issues().next().unwrap();
        assert!(issue.message.contains("missing"));
    }
    repo.write("app.ts", "import {run} from './gateway';")
        .write("other.ts", "import 'stable';");
    let ignored = ["gateway.ts".to_owned()];
    let build = |name: &str| {
        repo.write("gateway.ts", &format!("export {{run}} from '{name}';"));
        ael_langs::builtins().build_index(repo.root(), &ignored)
    };
    let before = build("first");
    let after = build("second");
    let callers = after.routing_affected(&before, &ignored);
    assert_eq!(callers, BTreeSet::from(["app.ts"]));
}

#[test]
fn extension_owners() {
    struct Stub(&'static LanguageMeta);
    impl Language for Stub {
        type FileData = ();
        type State = ();
        fn meta(&self) -> &'static LanguageMeta {
            self.0
        }
        fn grammar(&self, _: &Path) -> tree_sitter::Language {
            unreachable!("extension collision test never parses files")
        }
        fn extract(&self, _: &RepoPath, _: &str, _: &tree_sitter::Tree) -> Extracted<()> {
            unreachable!("extension collision test never parses files")
        }
    }

    let mut first = *ael_langs::builtins().languages().next().unwrap();
    first.extensions = &["h", "lua"];
    let mut second = first;
    second.id = LanguageId::new("other");
    second.extensions = &["H"];
    let mut builder = RegistryBuilder::new();
    builder.language(Stub(Box::leak(Box::new(first))));
    builder.language(Stub(Box::leak(Box::new(second))));
    let registry = builder.build();
    let ids = BTreeSet::from([first.id, second.id]);
    let error = registry.select_languages(ids).unwrap_err();
    let CatalogBindError::DuplicateExtension { extension, .. } = error else {
        panic!()
    };
    assert_eq!(extension, "H");
}
