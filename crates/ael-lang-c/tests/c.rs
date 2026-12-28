use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolKind};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_c::register(&mut b);
    b.build()
});

#[test]
fn c_headers_includes_declarations_and_labels() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ledger");
    REGISTRY.assert_cold_matches_incremental(&fixture);
    let index = REGISTRY.fixture_index(&fixture);

    let imports: Vec<_> = index.file_imports("src/ledger.c").collect();
    assert_eq!(
        index.resolve_import_targets(imports[0]),
        ["include/ledger.h"]
    );
    let sys = index.resolve_import(imports[1]);
    assert_eq!(sys.external[0].import.specifier(), "stdint.h");
    assert!(sys.external[0].import.matches_declared("<stdint.h>"));

    let post = index
        .file("src/ledger.c")
        .iter()
        .find(|s| s.name == "ledger_post")
        .unwrap();
    assert_eq!(post.kind(), SymbolKind::Function);
    assert!(post.is_public());

    let helper = index
        .file("src/ledger.c")
        .iter()
        .find(|s| s.name == "clamp_zero")
        .unwrap();
    assert!(!helper.is_public());

    let labels = REGISTRY.extract_labels(
        Path::new("src/ledger.c"),
        "int f(void) { /* @ael-label apply_delta */ return 1; }",
    );
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].tag, "apply_delta");
}

mod suite {
    use super::REGISTRY;
    use std::path::Path;

    use ael_ast::{
        ReexportHop, ResolvedImportTarget, SymbolKind as K, SymbolSpan, test_support::find_symbol,
    };

    fn assert_decls(spans: &[SymbolSpan], expected: &[(K, &str, Option<bool>)], absent: &[&str]) {
        for &(kind, name, public) in expected {
            assert!(
                spans.iter().any(|s| s.kind() == kind
                    && s.qualified == name
                    && public.is_none_or(|p| s.is_public() == p)),
                "missing ({kind:?}, {name}, {public:?}) in {spans:?}"
            );
        }
        for name in absent {
            assert!(
                !spans.iter().any(|s| s.name == *name),
                "unexpected `{name}` in {spans:?}"
            );
        }
    }

    #[test]
    fn extracts_c_modules_functions_types_values_and_includes() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/aof");
        REGISTRY.assert_cold_matches_incremental(&fixture);
        let index = REGISTRY.fixture_index(&fixture);
        let h_syms = index.file("include/aof.h");
        let module = &h_syms[0];
        assert_eq!(module.kind(), K::Module);
        assert_eq!(module.module_path, "include::aof");
        let types: Vec<_> = h_syms.iter().filter(|s| s.kind().is_type()).collect();
        assert_eq!(types.iter().filter(|s| s.name == "AofEntry").count(), 1);
        assert!(types.iter().all(|t| t.is_public()));
        // Include guard `#define AOF_H` has no value and is excluded; `#define AOF_MAX_BATCH 128` is Const.
        assert_decls(
            h_syms,
            &[
                (K::Struct, "AofEntry", Some(true)),
                (K::TypeAlias, "AofHandle", Some(true)),
                (K::Enum, "AofMode", Some(true)),
                (K::Struct, "AofValue", Some(true)),
                (K::Const, "AOF_MAX_BATCH", None),
                (K::Const, "AOF_VERSION", None),
                (K::Static, "aof_global_fd", None),
                (K::Function, "aof_open", Some(true)),
                (K::Function, "aof_is_open", Some(false)),
                (K::Function, "aof_callback", None),
            ],
            &["AOF_H"],
        );
        let open = find_symbol(h_syms, K::Function, "aof_open");
        assert_eq!(open.signature(), Some("int aof_open(const char *path)"));

        let mut imports = index.file_imports("include/aof.h");
        let system = imports.next().unwrap();
        assert_eq!(system.qualified, "<stdint.h>");
        index.assert_external(system, "stdint.h");
        let local = imports.next().unwrap();
        assert_eq!(local.qualified, "storage/wal.h");
        assert_eq!(
            index.resolve_import_targets(local),
            ["include/storage/wal.h"]
        );
        assert!(imports.next().is_none());

        let c_syms = index.file("src/aof.c");
        assert_eq!(c_syms[0].module_path, "src::aof");
        assert_decls(
            c_syms,
            &[
                (K::Struct, "InternalState", Some(false)),
                (K::Function, "helper", Some(false)),
                (K::Function, "aof_append", Some(true)),
                (K::Function, "test_aof_roundtrip", None),
            ],
            &["local_var"],
        );
        let append = find_symbol(c_syms, K::Function, "aof_append");
        assert!(!append.is_test());
        assert_eq!(
            append.signature(),
            Some("int aof_append(int fd, const void *buf)")
        );
        assert!(find_symbol(c_syms, K::Function, "test_aof_roundtrip").is_test());
        let kv = index.file("kv.c");
        assert_eq!(kv[0].module_path, "kv");
    }

    #[test]
    fn c_distinguishes_prototypes_externs_and_forward_decls_from_definitions() {
        let header = "typedef struct redisServer redisServer;\nextern struct redisServer server;\nvoid setKey(int db, const char *key);\n";
        let source = "struct redisServer { int port; };\nstruct redisServer server;\nstatic void helper(void);\nstatic void helper(void) {}\nvoid setKey(int db, const char *key) { (void)db; (void)key; }\n";
        let header_syms = REGISTRY.extract_symbols("src/server.h".as_ref(), header);
        let source_syms = REGISTRY.extract_symbols("src/db.c".as_ref(), source);
        let defines = |syms: &[ael_ast::SymbolSpan], name: &str, expected: bool| {
            syms.iter()
                .any(|s| s.name == name && s.is_definition() == expected)
        };
        for name in ["redisServer", "server", "setKey"] {
            assert!(defines(&header_syms, name, false), "{name}");
            assert!(defines(&source_syms, name, true), "{name}");
        }
        let helpers: Vec<_> = source_syms
            .iter()
            .filter(|s| s.name == "helper")
            .map(ael_ast::SymbolSpan::is_definition)
            .collect();
        assert_eq!(helpers, [false, true], "prototype then definition");
    }

    #[test]
    fn c_ignored_umbrella_headers_forward_with_first_hops_and_cycle_protection() {
        let caller = "app/caller.c";
        let umbrella = "include/public.h";
        let index = REGISTRY.consumer_index(
            (
                caller,
                "#include \"public.h\"\n#include <stdio.h>\n#include \"local.h\"\n",
            ),
            &[
                ("internal/secret.h", "#include \"public.h\"\n"),
                ("src/secondary.h", "#include \"../internal/secret.h\"\n"),
                ("app/local.h", "void local(void);\n"),
                ("include/local.h", "void fallback(void);\n"),
                ("stdio.h", "void system_decoy(void);\n"),
                ("public.h", "void root_decoy(void);\n"),
            ],
            &[(
                umbrella,
                "#include \"../internal/secret.h\"\n#include \"secondary.h\"\n",
            )],
        );
        assert!(index.file(umbrella).is_empty());
        let mut got = index.detailed_imports(caller);
        for targets in &mut got {
            targets.sort();
        }
        let mut first = vec![
            ResolvedImportTarget {
                file: "internal/secret.h".to_owned(),
                via_reexport: Some(ReexportHop::new("include/public.h", 1)),
            },
            ResolvedImportTarget {
                file: "src/secondary.h".to_owned(),
                via_reexport: Some(ReexportHop::new("include/public.h", 2)),
            },
        ];
        first.sort();
        assert_eq!(
            got,
            vec![
                first,
                vec![],
                vec![ResolvedImportTarget {
                    file: "app/local.h".to_owned(),
                    via_reexport: None,
                }],
            ]
        );
        let system = index.file_imports(caller).nth(1).unwrap();
        index.assert_external(system, "stdio.h");
    }

    #[test]
    fn c_labels_and_body_hash_track_tokens() {
        REGISTRY.assert_labels(
            "src/demo.c",
            "\n// @ael-label c.top\nint f(void) {\n const char *s = \"/* @ael-label fake */\";\n /* @ael-label c.inner:2 */\n return s != 0;\n}",
            &[("c.top", 2), ("c.inner:2", 5)],
        );
        REGISTRY.assert_label_hash_tracks_tokens(
            "src/batch.c",
            |body, n| {
                format!("void commit(int skip) {{ {body} }}\nint other(void) {{ return {n}; }}")
            },
            "// @ael-label guard\n    write_wal();\n",
            "// @ael-label guard\n    /* comment */\n    write_wal() ;\n",
            "if (!skip) { // @ael-label guard\n    write_wal();\n }",
        );
        REGISTRY.assert_body_hash_tracks_tokens(
            "src/lib.c",
            "int compute(int x) {\n int y = x + 1;\n return y * 2;\n}",
            "int y = x + 1;",
            "// note\n int   y = x + 1 ;\n /* block */",
        );
    }

    #[test]
    fn c_notes_document_definition_preference() {
        let meta = REGISTRY.meta_expect(REGISTRY.language_id("c").unwrap());
        assert!(
            meta.notes
                .iter()
                .any(|note| note.contains("picks the definition over prototypes")),
            "{:?}",
            meta.notes
        );
    }
}
