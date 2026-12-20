use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_go::register(&mut b);
    b.build()
});

#[test]
fn go_workspace_imports_methods_and_tests() {
    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert(
        "go.work",
        "go 1.22\nuse (\n\t./cmd/api\n\t./pkg/ledger\n)\n",
    );
    index.insert("pkg/ledger/go.mod", "module example.com/ledger\ngo 1.22\n");
    index.insert(
        "pkg/ledger/ledger.go",
        r#"package ledger

type Account struct {
	Balance int
}

func (a *Account) Credit(amount int) int {
	// @ael-label credit
	a.Balance += amount
	return a.Balance
}
"#,
    );
    index.insert(
        "cmd/api/go.mod",
        "module example.com/api\ngo 1.22\nrequire example.com/ledger v0.0.0\n",
    );
    index.insert(
        "cmd/api/main.go",
        r#"package main

import (
	"example.com/ledger"
	"github.com/google/uuid"
)

func main() {}
"#,
    );
    index.insert_verification_only(
        "pkg/ledger/ledger_test.go",
        "package ledger\nimport \"testing\"\nfunc TestCredit(t *testing.T) {}\n",
    );

    let imports: Vec<_> = index.file_imports("cmd/api/main.go").collect();
    assert_eq!(
        index.resolve_import_targets(imports[0]),
        ["pkg/ledger/ledger.go"]
    );
    assert_eq!(
        index.resolve_import(imports[1]).external[0]
            .import
            .specifier(),
        "github.com/google/uuid"
    );

    let credit = index.resolve("Account.Credit").next().unwrap();
    assert_eq!(credit.kind(), SymbolKind::Method);
    assert!(credit.is_public());
    assert!(
        index
            .verification_spans()
            .iter()
            .any(|s| s.name == "TestCredit" && s.is_test())
    );
}

mod suite {
    use super::REGISTRY;

    use std::collections::BTreeMap;

    use ael_ast::{
        RepoPath, SymbolKind as K, SymbolSpan,
        resolve::ResolutionIssue,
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

    fn names(list: &[&str]) -> Option<Vec<String>> {
        Some(list.iter().map(|name| (*name).to_owned()).collect())
    }

    #[test]
    fn extracts_go_enriched_kinds_and_blocks() {
        let src = r#"
    package store
    import (
        "fmt"
        "github.com/acme/app/pkg/wal"
    )
    const MaxBatch = 64
    var GlobalRegistry = map[string]int{}
    var _ Reader = (*Engine)(nil)
    type Reader interface { Read() error }
    type Engine struct { id int }
    type EngineID = string
    func NewEngine() *Engine { return &Engine{} }
    func (e *Engine) Close() error { return nil }
    "#;
        let index = REGISTRY.test_index(&[("pkg/store/engine.go", src)]);
        let syms = index.file("pkg/store/engine.go");
        assert_decls(
            syms,
            &[
                (K::Const, "MaxBatch", Some(true)),
                (K::Static, "GlobalRegistry", Some(true)),
                (K::Interface, "Reader", Some(true)),
                (K::Struct, "Engine", Some(true)),
                (K::TypeAlias, "EngineID", Some(true)),
                (K::Function, "NewEngine", Some(true)),
                (K::Method, "Engine::Close", Some(true)),
            ],
            &["_"],
        );
        let package = "github.com/acme/app/pkg/wal";
        let wal = find_symbol(syms, K::Import, package);
        index.assert_external(wal, package);
        assert_eq!(wal.import_ref().unwrap().language_id().as_str(), "go");

        let cfg = REGISTRY.test_index(&[
            (
                "pkg/cfg/cfg.go",
                "package cfg\nconst (\n    A = 1\n    B = 2\n)\nvar (\n    State int\n    _ = 0\n)\n",
            ),
            (
                "pkg/cfg/cfg_test.go",
                "package cfg\nfunc TestCfg(t *int) {}\n",
            ),
        ]);
        assert_decls(
            cfg.file("pkg/cfg/cfg.go"),
            &[
                (K::Const, "A", None),
                (K::Const, "B", None),
                (K::Static, "State", None),
            ],
            &["_"],
        );
        let test_cfg = find_symbol(
            cfg.file_verification_spans("pkg/cfg/cfg_test.go"),
            K::Function,
            "TestCfg",
        );
        assert!(test_cfg.is_test() && !test_cfg.is_public());
    }

    #[test]
    fn go_type_signatures_exclude_braces() {
        let source = "package p\ntype Reader interface {\n    Read() error\n}\ntype EmptyIface interface{}\ntype Engine struct {\n    id int\n}\ntype EmptyStruct struct{}\ntype Alias = string\n";
        let syms = REGISTRY.extract_symbols("pkg/p.go".as_ref(), source);
        for (name, signature) in [
            ("Reader", "type Reader interface"),
            ("EmptyIface", "type EmptyIface interface"),
            ("Engine", "type Engine struct"),
            ("EmptyStruct", "type EmptyStruct struct"),
            ("Alias", "type Alias = string"),
        ] {
            let sym = syms.iter().find(|s| s.name == name).unwrap();
            assert_eq!(sym.signature(), Some(signature), "{name}");
        }
    }

    #[test]
    fn go_declarations_are_named_through_their_package_after_their_file() {
        let index = REGISTRY.test_index(&[
            (
                "context.go",
                "package gin\n\ntype Context struct{}\n\nfunc (c *Context) JSON() {}\n",
            ),
            ("render/json.go", "package render\n\ntype JSON struct{}\n"),
            (
                "binding/binding.go",
                "//go:build !nomsgpack\n\npackage binding\n\ntype Binding interface{}\n",
            ),
            (
                "binding/binding_nomsgpack.go",
                "//go:build nomsgpack\n\npackage binding\n\ntype Binding interface{}\n",
            ),
            ("api/v2/client.go", "package api\n\ntype Client struct{}\n"),
        ]);
        for (anchors, file) in [
            ("gin.Context gin::Context::JSON", "context.go"),
            ("render.JSON", "render/json.go"),
            ("api.Client v2::Client", "api/v2/client.go"),
            ("binding.Binding", "binding/binding.go"),
            ("binding_nomsgpack::Binding", "binding/binding_nomsgpack.go"),
        ] {
            for name in anchors.split_whitespace() {
                assert!(
                    index.resolve(name).map(|s| s.file.as_str()).eq([file]),
                    "{name}"
                );
            }
        }
        assert_eq!(
            index
                .resolve("gin.Context")
                .next()
                .unwrap()
                .canonical_name(),
            "context::Context"
        );

        let shadowed = REGISTRY.test_index(&[
            ("render/json.go", "package render\n\ntype JSON struct{}\n"),
            ("api/render.go", "package api\n\ntype JSON struct{}\n"),
        ]);
        assert!(
            shadowed
                .resolve("render::JSON")
                .map(|s| s.file.as_str())
                .eq(["api/render.go"])
        );
        assert!(
            shadowed
                .resolve("render::json::JSON")
                .map(|s| s.file.as_str())
                .eq(["render/json.go"])
        );
    }

    #[test]
    fn go_workspace_modules_resolve_each_others_packages() {
        let repo = TestRepo::non_git();
        let caller = "app/main.go";
        let caller_source = "package main\nimport \"example.com/lib/util\"\n";
        let index = REGISTRY.repo_index(
            repo.root(),
            &[
                (
                    "go.work",
                    "go 1.22\n\nuse (\n\t./app\n\t\"./lib\" // shared code\n)\n",
                ),
                (
                    "app/go.mod",
                    "module example.com/app\n\nrequire example.com/lib v1.0.0\n",
                ),
                (caller, caller_source),
                ("lib/go.mod", "module example.com/lib\n"),
                ("lib/util/util.go", "package util\n"),
                ("tool/go.mod", "module example.com/tool\n"),
                ("tool/main.go", caller_source),
            ],
            &[],
        );
        assert_eq!(index.imports(caller), vec![vec!["lib/util/util.go"]]);
        assert_eq!(index.imports("tool/main.go"), vec![Vec::<String>::new()]);

        let mut incremental = index.clone();
        incremental.remove_file("go.work");
        std::fs::remove_file(repo.path("go.work")).unwrap();
        let rebuilt = ael_ast::test_support::TestIndex(REGISTRY.build_index(repo.root(), &[]));
        for idx in [&incremental, &rebuilt] {
            assert_eq!(idx.imports(caller), vec![Vec::<String>::new()]);
        }
        assert!(incremental.same_model_state(&rebuilt));
        assert!(!index.same_model_state(&rebuilt));
    }

    #[test]
    fn go_module_replacements_resolve_only_inside_the_workspace() {
        let repo = TestRepo::non_git();
        let caller = "nested/cmd/main.go";
        let manifest = "nested/go.mod";
        let source = r#"module example.com/old

require example.com/new v1.2.3
replace example.com/new v1.2.4 => ../incorrect
replace example.com/new v1.2.3 => "../provider" // workspace replacement
"#;
        let mut index = REGISTRY.repo_index(
            repo.root(),
            &[
                (caller, "package main\nimport \"example.com/new/private\"\nimport \"example.com/new-extra/private\""),
                (manifest, source),
                ("provider/go.mod", "module example.com/new\n"),
                ("provider/private/main.go", "package private"),
                ("provider/private/main_test.go", "package private"),
                ("incorrect/private/main.go", "package private"),
            ],
            &[],
        );
        let local = vec![vec!["provider/private/main.go".to_owned()], vec![]];
        let external = vec![Vec::<String>::new(), vec![]];
        assert_eq!(index.imports(caller), local);
        index.replace_file(manifest, &source.replace("../provider", "../../outside"));
        assert_eq!(index.imports(caller), external);
        index.replace_file(manifest, source);
        assert_eq!(index.imports(caller), local);
        index.remove_file(manifest);
        assert_eq!(index.imports(caller), external);

        let repo = TestRepo::non_git();
        ael_ast::test_support::write_files(
            repo.root(),
            &[
                (
                    caller,
                    "package main\nimport _ \"example.com/new/private\"\n",
                ),
                ("deps/provider/go.mod", "module example.com/new\n"),
                ("deps/provider/private/provider.go", "package private\n"),
            ],
        );
        let root = repo.root().canonicalize().unwrap();
        let absolute = |target: &str| {
            format!("module example.com/old\nreplace example.com/new => \"{target}\"\n")
        };
        let deps = format!("{}/deps/./other/../provider", root.display());
        repo.write(manifest, &absolute(&deps));
        let mut index = ael_ast::test_support::TestIndex(REGISTRY.build_index(&root, &[]));
        let package = vec![vec!["deps/provider/private/provider.go".to_owned()]];
        assert_eq!(index.imports(caller), package);
        index.replace_file(manifest, &absolute("../deps/provider"));
        assert_eq!(index.imports(caller), package);
        let outside = format!("{}-other/deps/provider", root.display());
        index.replace_file(manifest, &absolute(&outside));
        assert_eq!(index.imports(caller), vec![Vec::<String>::new()]);
    }

    #[test]
    fn go_subtests_with_literal_names_are_nested_test_symbols() {
        let spans = REGISTRY.extract_symbols(
            "context_test.go".as_ref(),
            "package gin\n\nimport \"testing\"\n\nfunc TestContextFile(t *testing.T) {\n\
             \tt.Run(\"serve existing file\", func(t *testing.T) {\n\
             \t\tt.Run(`HEAD  request`, func(t *testing.T) {})\n\t})\n\
             \tfor _, tc := range cases {\n\t\tt.Run(tc.name, func(t *testing.T) {})\n\t}\n}\n\n\
             func helper(t *testing.T) {\n\tt.Run(\"not a test\", func(t *testing.T) {})\n}\n",
        );
        let tests = spans
            .iter()
            .filter(|s| s.is_test())
            .map(|s| s.qualified.as_str());
        assert!(tests.eq([
            "TestContextFile",
            "TestContextFile::serve_existing_file",
            "TestContextFile::serve_existing_file::HEAD__request",
        ]));
    }

    #[test]
    fn go_imports_read_the_exported_names_selected_through_their_package_name() {
        let repo = TestRepo::non_git();
        let index = REGISTRY.repo_index(
            repo.root(),
            &[
                ("go.mod", "module example.com/app\n"),
                ("store/store.go", "package store\n\nfunc Get() {}\n\ntype Client struct{}\n\nfunc (c *Client) Get() {}\n\nfunc unexported() {}\n"),
                ("client/v3/client.go", "package clientv3\n\nfunc New() {}\n"),
                ("client/v3/build.go", "//go:build ignore\n\npackage main\n\nfunc main() {}\n"),
                ("api/api.go", "package api\n\nimport (\n\t\"example.com/app/client/v3\"\n\t\"example.com/app/store\"\n)\n\nvar shared store.Client\n\nfunc Serve(c *store.Client) {\n\tstore.Get()\n\tclientv3.New()\n\t_ = store.Client{}\n}\n"),
                ("api/alias.go", "package api\n\nimport s \"example.com/app/store\"\n\nfunc Alias() { s.Get() }\n"),
                ("api/dot.go", "package api\n\nimport . \"example.com/app/store\"\n\nfunc Dot() { Get() }\n"),
                ("api/blank.go", "package api\n\nimport _ \"example.com/app/store\"\n"),
            ],
            &[],
        );
        let client = ["client/v3/build.go", "client/v3/client.go"];
        let new = client.map(|file| (file.to_owned(), names(&["New"]))).into();
        let store = |reads| BTreeMap::from([("store/store.go".to_owned(), reads)]);
        assert_eq!(
            index.import_names("api/api.go"),
            [new, store(names(&["Client", "Get"]))]
        );
        for (file, reads) in [
            ("alias", names(&["Get"])),
            ("dot", None),
            ("blank", names(&[])),
        ] {
            assert_eq!(
                index.import_names(&format!("api/{file}.go")),
                [store(reads)]
            );
        }
    }

    #[test]
    fn go_package_rename_changes_selections_at_the_same_destination() {
        let before = REGISTRY.test_index(&[
            ("go.mod", "module example.org/app"),
            (
                "main.go",
                "package main\nimport \"example.org/app/lib\"\nvar x = old.X\n",
            ),
            ("lib/lib.go", "package old\nconst X = 1\n"),
        ]);
        let mut after = before.clone();
        after.replace_file("lib/lib.go", "package renamed\nconst X = 1\n");

        let import = before.file_imports("main.go").next().unwrap();
        let old = before.resolve_import(import);
        let new = after.resolve_import(import);
        assert_eq!(old.files, new.files);
        assert!(old.names["lib/lib.go"].contains("X"));
        assert!(new.names["lib/lib.go"].is_empty());
        assert!(
            after
                .routing_affected(&before, &["lib/lib.go".into()])
                .contains("main.go")
        );
    }

    #[test]
    fn go_rejected_workspace_blocks_external_fallback() {
        let mut index = REGISTRY.test_index(&[
            ("app/go.mod", "module example.org/app"),
            ("go.work", "use ("),
            ("app/main.go", "package main\nimport \"example.org/lib\""),
        ]);
        let outcome =
            index.resolve_import_outcome(index.file_imports("app/main.go").next().unwrap());
        assert!(outcome.resolution.external.is_empty());
        assert!(matches!(
            outcome.issues.as_slice(),
            [ResolutionIssue::Unresolved { .. }]
        ));
        index.remove_file("go.work");
        assert_eq!(
            index
                .resolve_import(index.file_imports("app/main.go").next().unwrap())
                .external
                .len(),
            1
        );
    }

    #[test]
    fn go_build_variants_require_distinct_files_in_one_package() {
        let index = REGISTRY.test_index(&[
            ("a/bind.go", "package binding\nfunc Bind() {}\n"),
            ("a/bind_linux.go", "package binding\nfunc Bind() {}\n"),
            ("b/bind.go", "package binding\nfunc Bind() {}\n"),
        ]);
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

    #[test]
    fn go_labels_and_body_hash_track_tokens() {
        let src = "package p\n// @ael-label go.lock\nvar s = \"// @ael-label fake\"\n";
        let labels = REGISTRY.extract_labels("pkg/p.go".as_ref(), src);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].file, RepoPath::new("pkg/p.go"));
        assert_eq!((labels[0].tag.as_str(), labels[0].line), ("go.lock", 2));
        assert!(labels[0].scope_hash.is_some());

        let template = "package p\nfunc commit(skip bool) { BODY }\nfunc other() int { return 1 }";
        let body = "// @ael-label guard\n    writeWal()\n";
        let fmt = "// @ael-label guard\n    // harmless\n    writeWal()\n";
        let guarded = "if !skip { BODY }".replace("BODY", &body.replace("\n    ", "\n        "));
        let hash = |src: String| {
            REGISTRY
                .extract_labels("pkg/batch.go".as_ref(), &src)
                .remove(0)
                .scope_hash
        };
        let base = hash(template.replace("BODY", body));
        assert_blake3_hex(base.as_deref());
        assert_eq!(base, hash(template.replace("BODY", fmt).replace('1', "2")));
        assert_ne!(base, hash(template.replace("BODY", &guarded)));

        let base_fn = "package p\nfunc compute(x int) int {\n y := x + 1\n return y * 2\n}";
        let body_hash = |src: &str| {
            REGISTRY
                .extract_symbols("pkg/lib.go".as_ref(), src)
                .iter()
                .find(|s| s.name == "compute")
                .unwrap()
                .body_hash()
                .map(str::to_owned)
        };
        let original = body_hash(base_fn);
        assert_blake3_hex(original.as_deref());
        assert_eq!(
            original,
            body_hash(&base_fn.replace("y := x + 1", "// note\n y := x + 1\n /* block */"))
        );
        assert_ne!(original, body_hash(&base_fn.replace("x + 1", "x + 2")));
    }
}
