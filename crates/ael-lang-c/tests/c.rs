use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_c::register(&mut b);
    b.build()
});

#[test]
fn c_headers_includes_declarations_and_labels() {
    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert(
        "include/ledger.h",
        "typedef struct Account { int cents; } Account;\nint ledger_post(Account *acct, int delta);\n",
    );
    index.insert(
        "src/ledger.c",
        r#"#include "../include/ledger.h"
#include <stdint.h>

static int clamp_zero(int v) { return v < 0 ? 0 : v; }

int ledger_post(Account *acct, int delta) {
    /* @ael-label apply_delta */
    acct->cents = clamp_zero(acct->cents + delta);
    return acct->cents;
}
"#,
    );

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

    use ael_ast::{
        ReexportHop, RepoPath, ResolvedImportTarget, SymbolKind as K, SymbolSpan,
        test_support::{assert_blake3_hex, find_symbol},
    };
    use ael_testkit::TestRepo;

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
        let header = r#"
    #ifndef AOF_H
    #define AOF_H
    #include <stdint.h>
    #include "storage/wal.h"
    #define AOF_MAX_BATCH 128
    typedef struct AofEntry { uint64_t seq; } AofEntry;
    typedef struct { int fd; } AofHandle;
    enum AofMode { AOF_SYNC, AOF_ASYNC };
    union AofValue { int i; double d; };
    extern const int AOF_VERSION;
    extern int aof_global_fd;
    int aof_open(const char *path);
    static inline int aof_is_open(int fd) { return fd >= 0; }
    int *(*aof_callback(int kind))[4];
    #endif
    "#;
        let index =
            REGISTRY.test_index(&[("include/aof.h", header), ("include/storage/wal.h", "")]);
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

        let c_src = r#"
    #include "include/aof.h"
    struct InternalState { int x; };
    static void helper(void) {}
    int aof_append(int fd,
        const void *buf) { int local_var = 42; return local_var; }
    void test_aof_roundtrip(void) {}
    "#;
        let c_syms = REGISTRY.extract_symbols("src/aof.c".as_ref(), c_src);
        assert_eq!(c_syms[0].module_path, "src::aof");
        assert_decls(
            &c_syms,
            &[
                (K::Struct, "InternalState", Some(false)),
                (K::Function, "helper", Some(false)),
                (K::Function, "aof_append", Some(true)),
                (K::Function, "test_aof_roundtrip", None),
            ],
            &["local_var"],
        );
        let append = find_symbol(&c_syms, K::Function, "aof_append");
        assert!(!append.is_test());
        assert_eq!(
            append.signature(),
            Some("int aof_append(int fd, const void *buf)")
        );
        assert!(find_symbol(&c_syms, K::Function, "test_aof_roundtrip").is_test());
        let kv = REGISTRY.extract_symbols("kv.c".as_ref(), "int main(void) { return 0; }");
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
        let repo = TestRepo::non_git();
        let caller = "app/caller.c";
        let umbrella = "include/public.h";
        let index = REGISTRY.repo_index(
            repo.root(),
            &[
                (
                    caller,
                    "#include \"public.h\"\n#include <stdio.h>\n#include \"local.h\"\n",
                ),
                (
                    umbrella,
                    "#include \"../internal/secret.h\"\n#include \"secondary.h\"\n",
                ),
                ("internal/secret.h", "#include \"public.h\"\n"),
                ("src/secondary.h", "#include \"../internal/secret.h\"\n"),
                ("app/local.h", "void local(void);\n"),
                ("include/local.h", "void fallback(void);\n"),
                ("stdio.h", "void system_decoy(void);\n"),
                ("public.h", "void root_decoy(void);\n"),
            ],
            &[umbrella],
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
    fn c_rejects_out_of_repo_relative_includes() {
        let index = REGISTRY.test_index(&[
            ("shared.h", "void shared_c(void);\n"),
            (
                "src/client.c",
                "#include \"../../shared.h\"\n#include \"../shared.h\"\nvoid cc(void) {}\n",
            ),
        ]);
        assert_eq!(
            index.imports("src/client.c"),
            vec![vec![], vec!["shared.h".to_owned()]]
        );
    }

    #[test]
    fn c_labels_ignore_strings_and_scope_hash_tracks_tokens() {
        let src = "\n// @ael-label c.top\nint f(void) {\n const char *s = \"/* @ael-label fake */\";\n \
                   /* @ael-label c.inner:2 */\n return s != 0;\n}";
        let labels = REGISTRY.extract_labels("src/demo.c".as_ref(), src);
        assert_eq!(labels.len(), 2);
        for (label, (tag, line)) in labels.iter().zip([("c.top", 2), ("c.inner:2", 5)]) {
            assert!(label.scope_hash.is_some());
            assert_eq!(label.file, RepoPath::new("src/demo.c"));
            assert_eq!((label.tag.as_str(), label.line), (tag, line));
        }

        let template = "void commit(int skip) { BODY }\nint other(void) { return 1; }";
        let body = "// @ael-label guard\n    write_wal();\n";
        let fmt = "// @ael-label guard\n    /* comment */\n    write_wal() ;\n";
        let guarded = "if (!skip) { BODY }".replace("BODY", &body.replace("\n    ", "\n        "));
        let hash = |src: String| {
            REGISTRY
                .extract_labels("src/batch.c".as_ref(), &src)
                .remove(0)
                .scope_hash
        };
        let base = hash(template.replace("BODY", body));
        assert_blake3_hex(base.as_deref());
        assert_eq!(base, hash(template.replace("BODY", fmt).replace('1', "2")));
        assert_ne!(base, hash(template.replace("BODY", &guarded)));
    }

    #[test]
    fn c_body_hash_tracks_tokens() {
        let base = "int compute(int x) {\n int y = x + 1;\n return y * 2;\n}";
        let hash = |src: &str| {
            REGISTRY
                .extract_symbols("src/lib.c".as_ref(), src)
                .iter()
                .find(|s| s.name == "compute")
                .unwrap()
                .body_hash()
                .map(str::to_owned)
        };
        let original = hash(base);
        assert_blake3_hex(original.as_deref());
        assert_eq!(
            original,
            hash(&base.replace(
                "int y = x + 1;",
                "// note\n int   y = x + 1 ;\n /* block */"
            ))
        );
        assert_ne!(original, hash(&base.replace("x + 1", "x + 2")));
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
