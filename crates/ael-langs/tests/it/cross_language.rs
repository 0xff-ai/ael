use crate::support::TestRepo;
use ael_ast::*;
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn production_line_counts_and_changed_symbols() {
    let mut index = ael_langs::builtins().new_index();
    index.insert("a.rs", "");
    index.insert("b.rs", "use crate::b;\nfn alpha() {}\nfn beta(){\n\n}");
    index.insert("c.py", "def f():\n return 1\n");
    index.insert_verification_only("tests/t.rs", "fn t(){}");
    let counts = [("a.rs", 1), ("b.rs", 5), ("c.py", 2)];
    assert_eq!(index.file_line_counts(), counts.into());
    let touched = symbols_touching_lines(index.file("b.rs"), &BTreeSet::from([1, 2]));
    assert!(touched.iter().any(|span| span.name == "alpha"));
    assert!(touched.iter().all(|span| !span.is_import()));
    assert!(touched.iter().all(|span| span.name != "beta"));
}

#[test]
fn external_package_boundaries() {
    for (file, source, declared, other) in [
        ("a.rs", "use foo_bar::Thing;", "foo-bar", "foo"),
        ("a.ts", "import '@org/pkg/sub';", "@org/pkg", "@org/p"),
        ("a.go", "package a\nimport \"org.io/mod\"", "org.io", "org"),
        ("a.py", "from p.sub import x", "p.sub.x", "p.sub.y"),
        ("a.c", "#include <sys/a.h>", "<sys/a.h>", "a.h"),
    ] {
        let mut index = ael_langs::builtins().new_index();
        index.insert(file, source);
        let span = index.file_imports(file).next().unwrap();
        let import = &index.resolve_import(span).external[0].import;
        assert!(import.matches_declared(declared));
        assert!(!import.matches_declared(other));
    }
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
    let rust = r##"trait Api<T> { type A: Send = T; const S: &str = r#"a  b"#; fn get(x: T) -> (T,) { (x,) } }"##;
    let interface = r#"export interface Api<T> { readonly x: "a  b"; get(t:T): T; }"#;
    let alias = r#"type Api<T extends string> = "a  b" | `x  ${T}`;"#;
    let body = r##"trait Api<T> { type A: Send = T; const S: &str = r#"a  b"#; fn get(x:T, /* note */) -> (T, /* note */) { todo!() } }"##;
    let wrapped = "export interface Api<T> {\n readonly x:\"a  b\", // note\n get(t: T,):T\n}";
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
    let ts = "import type {T} from 't'; import {type A,b} from 'm';";
    let py = "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n import t\nelse:\n import m";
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
fn language_capabilities() {
    for id in ["rust", "typescript", "python", "go", "c"] {
        let language = ael_langs::builtins().language_id(id).unwrap();
        assert_eq!(language, LanguageId::new(id));
        assert_eq!(language.to_string(), id);
        let caps = ael_langs::builtins().meta_expect(language).capabilities;
        assert_eq!(caps.symbol_level_imports, id != "c");
        assert_eq!(caps.has_transitive_includes, id == "c");
        assert_eq!(caps.flat_namespace, id == "c");
        assert_eq!(caps.precedent_requires_all_names, id == "go");
    }
    assert_eq!(ael_langs::builtins().language_id("ts"), None);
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
        fn parse(&self, _: &RepoPath, _: &[u8]) -> ParsedFile<()> {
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
    let error = registry.select(ids).unwrap_err();
    let CatalogBindError::DuplicateExtension { extension, .. } = error else {
        panic!()
    };
    assert_eq!(extension, "H");
}

#[test]
fn build_variants_require_distinct_files_in_one_package() {
    let mut index = ael_langs::builtins().new_index();
    for file in ["a/bind.go", "a/bind_linux.go", "b/bind.go"] {
        index.insert(file, "package binding\nfunc Bind() {}\n");
    }
    let matches: Vec<_> = index.resolve("Bind").collect();
    assert_eq!(matches.len(), 3);
    assert!(SymbolSpan::collapse_build_variant(&matches).is_none());
    let local = &matches[..2];
    assert_eq!(
        SymbolSpan::collapse_build_variant(local).unwrap().file,
        "a/bind.go"
    );
    assert!(SymbolSpan::collapse_build_variant(&[local[0], local[0]]).is_none());
}
