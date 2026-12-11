use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::langs::typescript::{ts_external_specifier, ts_import_candidates};
use ael_ast::{
    AnchorTarget, CHeader, CLang, ImportRef, ImportResolveCtx, LanguageId, LanguageSpec,
    PythonImport, PythonLang, RepoPath, ResolvedImportTarget, RustLang, SymbolIndex,
    SymbolKind as K, SymbolSpan, TypeScriptLang, extract_labels, extract_symbols,
};
use ael_testkit::TestRepo;

/// Verify declarations via compact whitespace-separated specs:
/// `+Kind:Qual` (public), `-Kind:Qual` (private), `Kind:Qual` (any visibility), `!name` (absent).
fn assert_decls(syms: &[SymbolSpan], spec: &str) {
    for token in spec.split_whitespace() {
        if let Some(absent) = token.strip_prefix('!') {
            assert!(
                !syms.iter().any(|s| s.name == absent),
                "unexpected symbol `{absent}` in {syms:?}"
            );
            continue;
        }
        let (is_pub, rest) = if let Some(r) = token.strip_prefix('+') {
            (Some(true), r)
        } else if let Some(r) = token.strip_prefix('-') {
            (Some(false), r)
        } else {
            (None, token)
        };
        let (kind_str, qualified) = rest
            .split_once(':')
            .unwrap_or_else(|| panic!("invalid decl spec `{token}`"));
        assert!(
            syms.iter().any(|s| {
                format!("{:?}", s.kind()) == kind_str
                    && s.qualified == qualified
                    && is_pub.is_none_or(|p| s.is_public() == p)
            }),
            "missing decl `{token}` in {syms:?}"
        );
    }
}

fn find_sym<'a>(syms: &'a [SymbolSpan], kind: K, name: &str) -> &'a SymbolSpan {
    syms.iter()
        .find(|s| s.kind() == kind && s.name == name)
        .unwrap_or_else(|| panic!("missing ({kind:?}, {name}) in {syms:?}"))
}

fn index_with(files: &[(&str, &str)]) -> SymbolIndex {
    let mut index = SymbolIndex::default();
    for &(path, src) in files {
        index.insert(path, src);
    }
    index
}

fn resolved_imports(index: &SymbolIndex, file: &str) -> Vec<Vec<String>> {
    index
        .file_imports(file)
        .map(|imp| index.resolve_import_targets(imp))
        .collect()
}

fn assert_blake3_hex(hash: Option<&str>) {
    let h = hash.expect("expected BLAKE3 hash");
    assert_eq!(h.len(), 64, "expected 64-char hex digest, got {h}");
    assert!(h.bytes().all(|b| b.is_ascii_hexdigit()), "non-hex: {h}");
}

fn canonicals(spans: &[&SymbolSpan]) -> Vec<String> {
    let mut out: Vec<String> = spans
        .iter()
        .map(|s| s.canonical_name().into_owned())
        .collect();
    out.sort();
    out
}

#[test]
fn derives_rust_module_paths_and_inline_names() {
    for (file, module) in [
        ("src/lib.rs", "crate"),
        ("src/main.rs", "crate"),
        ("src/graph.rs", "crate::graph"),
        ("src/graph/mod.rs", "crate::graph"),
        ("src/a/b.rs", "crate::a::b"),
        ("tests/integration.rs", "tests::integration"),
    ] {
        let index = index_with(&[(file, "mod nested { fn local() {} }\n")]);
        let root = index.resolve(module).next().unwrap();
        assert_eq!(
            (root.kind(), root.start_line(), root.end_line()),
            (K::Module, 1, 1)
        );
        let nested = format!("{module}::nested::local");
        assert_eq!(
            index.resolve(&nested).next().unwrap().canonical_name(),
            nested
        );
        assert_eq!(index.resolve("local").count(), 1);
    }

    let norm_syms = extract_symbols(Path::new("./src/lib.rs"), "pub fn init() {}\n");
    assert_eq!(norm_syms[0].module_path, "crate");
    assert_eq!(norm_syms[0].file.as_str(), "src/lib.rs");
}

#[test]
fn normalizes_rust_declaration_headers() {
    let source = "use crate::x;\npub struct Api<T> { value: T }\nimpl<T> Api<T> {\n    pub fn run(\n        &self, n: [u8; 2]\n    ) -> u8 { n[0] }\n}";
    let symbols = extract_symbols(Path::new("api.rs"), source);
    let headers: Vec<_> = symbols.iter().map(SymbolSpan::signature).collect();
    assert_eq!(
        headers,
        [
            None,
            None,
            Some("pub struct Api<T>"),
            Some("pub fn run(&self, n: [u8; 2]) -> u8"),
        ]
    );
}

#[test]
fn extracts_rust_enriched_kinds_and_skips_function_locals() {
    let src = r#"
use crate::error::LockResultExt;
use crate::tree_store::page_store::{header, page_manager};
pub const MAX_PAGES: usize = 1024;
pub static ENGINE_STATE: u64 = 0;
pub struct Database<B> { backend: B }
pub enum Mode { Read, Write }
pub trait Storage { fn sync(&self); }
pub type PageId = u64;
impl<B> Database<B> {
    pub const VERSION: u32 = 1;
    pub fn open() {
        const LOCAL_ONLY: usize = 9;
        fn inner_local() {}
        let _ = LOCAL_ONLY;
        inner_local();
    }
    pub fn compact(&mut self) {}
}
impl Drop for Database<()> { fn drop(&mut self) {} }
#[test]
fn test_smoke() {}
pub fn helper() {}
"#;
    let syms = extract_symbols(Path::new("src/db.rs"), src);

    assert_decls(
        &syms,
        "+Struct:Database +Enum:Mode +Trait:Storage Method:Storage::sync +TypeAlias:PageId \
         +Const:MAX_PAGES +Const:Database::VERSION +Static:ENGINE_STATE \
         Method:Database::open Method:Database::compact Method:Database::drop \
         +Function:helper Function:test_smoke !LOCAL_ONLY !inner_local",
    );
    assert!(!find_sym(&syms, K::Function, "helper").is_test());
    assert!(find_sym(&syms, K::Function, "test_smoke").is_test());

    let imports: Vec<_> = syms.iter().filter(|s| s.kind() == K::Import).collect();
    for expected in [
        "crate::error::LockResultExt",
        "crate::tree_store::page_store::header",
    ] {
        assert!(imports.iter().any(|s| {
            s.import_ref() == Some(&ImportRef::RustPath(expected.to_string()))
                && (expected != "crate::error::LockResultExt" || s.qualified == expected)
        }));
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
    let h_syms = extract_symbols(Path::new("include/aof.h"), header);
    assert_eq!(
        (h_syms[0].kind(), h_syms[0].module_path.as_str()),
        (K::Module, "include::aof")
    );

    let types: Vec<_> = h_syms.iter().filter(|s| s.kind().is_type()).collect();
    assert_eq!(
        types.iter().filter(|t| t.name == "AofEntry").count(),
        1,
        "typedef struct AofEntry must be deduplicated: {types:?}"
    );
    assert!(types.iter().all(|t| t.is_public()));
    assert_decls(
        &h_syms,
        // Include guard `#define AOF_H` has no value and is excluded; `#define AOF_MAX_BATCH 128` is Const.
        "+Struct:AofEntry +TypeAlias:AofHandle +Enum:AofMode +Struct:AofValue \
         Const:AOF_MAX_BATCH Const:AOF_VERSION Static:aof_global_fd \
         +Function:aof_open -Function:aof_is_open Function:aof_callback !AOF_H",
    );
    assert_eq!(
        find_sym(&h_syms, K::Function, "aof_open").signature(),
        Some("int aof_open(const char *path)")
    );

    let imports: Vec<_> = h_syms
        .iter()
        .filter(|s| s.kind() == K::Import)
        .map(|s| (s.qualified.as_str(), s.import_ref().cloned()))
        .collect();
    assert_eq!(
        imports,
        vec![
            (
                "<stdint.h>",
                Some(ImportRef::CHeader(CHeader::System {
                    path: "stdint.h".into()
                }))
            ),
            (
                "storage/wal.h",
                Some(ImportRef::CHeader(CHeader::Local {
                    path: "storage/wal.h".into()
                }))
            ),
        ]
    );

    let c_src = r#"
#include "include/aof.h"
struct InternalState { int x; };
static void helper(void) {}
int aof_append(
    int fd,
    const void *buf
) {
    int local_var = 42;
    return local_var;
}
void test_aof_roundtrip(void) {}
"#;
    let c_syms = extract_symbols(Path::new("src/aof.c"), c_src);
    assert_eq!(c_syms[0].module_path, "src::aof");
    assert_decls(
        &c_syms,
        "-Struct:InternalState -Function:helper +Function:aof_append Function:test_aof_roundtrip !local_var",
    );

    let append = find_sym(&c_syms, K::Function, "aof_append");
    assert!(!append.is_test());
    assert_eq!(
        append.signature(),
        Some("int aof_append(int fd, const void *buf)")
    );
    assert!(find_sym(&c_syms, K::Function, "test_aof_roundtrip").is_test());
    assert_eq!(
        extract_symbols(Path::new("kv.c"), "int main(void) { return 0; }")[0].module_path,
        "kv"
    );
}

#[test]
fn extracts_typescript_go_and_python_enriched_kinds() {
    let cases = [
        (
            "src/engine.ts",
            r#"
import { dep } from './dep';
export const DEFAULT_PORT = 8080;
export let activeCount = 0;
export const runArrow = (x: number): number => x + 1;
export interface Store { get(k: string): string; }
export type Key = string;
export enum Status { Ready, Closed }
export class Engine {
    constructor() {}
    public start(): void {}
    private stop(): void {}
    #secret(): void {}
}
"#,
            "+Const:DEFAULT_PORT +Static:activeCount +Function:runArrow +Interface:Store \
             +TypeAlias:Key +Enum:Status +Class:Engine +Method:Engine::start \
             -Method:Engine::stop -Method:Engine::#secret !constructor",
        ),
        (
            "pkg/store/engine.go",
            r#"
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
"#,
            "+Const:MaxBatch +Static:GlobalRegistry +Interface:Reader +Struct:Engine \
             +TypeAlias:EngineID +Function:NewEngine +Method:Engine::Close !_",
        ),
        (
            "app/service.py",
            r#"
from pkg import util
MAX_RETRIES = 3
cache_state = {}
type UserId = int
class Service:
    def serve(self):
        inner_const = 1
        return inner_const
    def _internal(self):
        pass
def entrypoint():
    pass
"#,
            "+Const:MAX_RETRIES +Static:cache_state +TypeAlias:UserId +Class:Service \
             +Method:Service::serve -Method:Service::_internal +Function:entrypoint !inner_const",
        ),
    ];

    for (path, src, spec) in cases {
        let syms = extract_symbols(Path::new(path), src);
        assert_decls(&syms, spec);
        if path.ends_with(".go") {
            let wal = ImportRef::GoPackage("github.com/acme/app/pkg/wal".into());
            assert!(
                syms.iter()
                    .any(|s| s.kind() == K::Import && s.import_ref() == Some(&wal))
            );
        }
    }
}

#[test]
fn extracts_labels_across_languages_and_ignores_strings() {
    type LabelCase<'a> = (&'a str, &'a str, &'a [(&'a str, usize)]);
    let cases: &[LabelCase<'_>] = &[
        (
            "src/demo.rs",
            "\n// @ael-label top.rust:1\npub fn demo() {\n    let s = \"// @ael-label not-a-comment\";\n    /* multi-line\n     * @ael-label inner_rust-label\n     */\n    let _ = s;\n}\n",
            &[("top.rust:1", 2), ("inner_rust-label", 6)],
        ),
        (
            "src/demo.c",
            "\n// @ael-label c.top\nint f(void) {\n    const char *s = \"/* @ael-label fake */\";\n    /* @ael-label c.inner:2 */\n    return s != 0;\n}\n",
            &[("c.top", 2), ("c.inner:2", 5)],
        ),
        (
            "app/auth.py",
            "# @ael-label py.auth\ns = '# @ael-label fake'\n",
            &[("py.auth", 1)],
        ),
        (
            "src/app.ts",
            "// @ael-label ts.boundary\nconst s = '// @ael-label fake';\n",
            &[("ts.boundary", 1)],
        ),
        (
            "pkg/p.go",
            "package p\n// @ael-label go.lock\nvar s = \"// @ael-label fake\"\n",
            &[("go.lock", 2)],
        ),
    ];

    for &(path, src, expected) in cases {
        let got: Vec<_> = extract_labels(Path::new(path), src)
            .into_iter()
            .map(|l| {
                assert!(l.scope_hash.is_some(), "missing scope_hash for `{}`", l.tag);
                (l.file, l.tag, l.line)
            })
            .collect();
        let want: Vec<_> = expected
            .iter()
            .map(|&(tag, line)| (RepoPath::new(path), tag.to_string(), line))
            .collect();
        assert_eq!(got, want);
    }

    // AST scope_hash across all 5 languages ignores comments/whitespace and unrelated functions,
    // but detects wrapping labeled statements in a conditional bypass.
    let scope_cases = [
        (
            "src/batch.rs",
            "pub fn commit(skip: bool) {\n    // @ael-label guard\n    write_wal();\n}\npub fn other() -> i32 { 1 }\n",
            "pub fn commit(skip: bool) {\n    // @ael-label guard\n    // harmless comment\n    write_wal() ;\n}\npub fn other() -> i32 { 2 }\n",
            "pub fn commit(skip: bool) {\n    if !skip {\n        // @ael-label guard\n        write_wal();\n    }\n}\npub fn other() -> i32 { 1 }\n",
        ),
        (
            "src/batch.c",
            "void commit(int skip) {\n    // @ael-label guard\n    write_wal();\n}\nint other(void) { return 1; }\n",
            "void commit(int skip) {\n    // @ael-label guard\n    /* comment */\n    write_wal() ;\n}\nint other(void) { return 2; }\n",
            "void commit(int skip) {\n    if (!skip) {\n        // @ael-label guard\n        write_wal();\n    }\n}\nint other(void) { return 1; }\n",
        ),
        (
            "src/batch.ts",
            "export function commit(skip: boolean) {\n  // @ael-label guard\n  writeWal();\n}\nexport function other() { return 1; }\n",
            "export function commit(skip: boolean) {\n  // @ael-label guard\n  /* note */\n  writeWal() ;\n}\nexport function other() { return 2; }\n",
            "export function commit(skip: boolean) {\n  if (!skip) {\n    // @ael-label guard\n    writeWal();\n  }\n}\nexport function other() { return 1; }\n",
        ),
        (
            "pkg/batch.go",
            "package p\nfunc commit(skip bool) {\n\t// @ael-label guard\n\twriteWal()\n}\nfunc other() int { return 1 }\n",
            "package p\nfunc commit(skip bool) {\n\t// @ael-label guard\n\t// harmless\n\twriteWal()\n}\nfunc other() int { return 2 }\n",
            "package p\nfunc commit(skip bool) {\n\tif !skip {\n\t\t// @ael-label guard\n\t\twriteWal()\n\t}\n}\nfunc other() int { return 1 }\n",
        ),
        (
            "app/batch.py",
            "def commit(skip):\n    # @ael-label guard\n    write_wal()\ndef other():\n    return 1\n",
            "def commit(skip):\n    # @ael-label guard\n    # harmless\n    write_wal()\ndef other():\n    return 2\n",
            "def commit(skip):\n    if not skip:\n        # @ael-label guard\n        write_wal()\ndef other():\n    return 1\n",
        ),
    ];
    for (file, base, reformatted, bypassed) in scope_cases {
        let hash_of = |src| extract_labels(Path::new(file), src)[0].scope_hash.clone();
        let (h_base, h_fmt, h_bypass) = (hash_of(base), hash_of(reformatted), hash_of(bypassed));
        assert_blake3_hex(h_base.as_deref());
        assert_eq!(
            h_base, h_fmt,
            "{file}: comments/whitespace must not change scope_hash"
        );
        assert_ne!(
            h_base, h_bypass,
            "{file}: conditional bypass must change scope_hash"
        );
    }
}

#[test]
fn verification_index_and_scoped_labels_work_across_ignored_paths() {
    let dir = TestRepo::non_git();
    dir.write(
        "src/engine.c",
        "// @ael-label engine_bounds\nint engine_run(void) { return 0; }\n",
    )
    .write(
        "src/other.rs",
        "// @ael-label engine_bounds\npub fn other() {}\n",
    )
    .write("tests/test_engine.c", "void test_smoke(void) {}\n")
    .write("tests/spec.rs", "#[test]\nfn rust_smoke() {}\n");

    let index = SymbolIndex::build(dir.root(), &["tests/**".to_string()]);
    for (file, name) in [
        (Some("tests/test_engine.c"), "test_smoke"),
        (None, "tests::spec::rust_smoke"),
    ] {
        assert_eq!(index.resolve_verification_target_in(file, name).len(), 1);
    }
    assert!(index.has_source() && index.labels().len() == 2);

    let scoped = BTreeSet::from(["src/engine.c".to_string()]);
    let matches = index.resolve_label(&scoped, "engine_bounds");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].file.as_str(), "src/engine.c");

    // `resolve_label` matches tags literally without splitting on `#`, and `@ael-label` allows `#`.
    assert!(
        index
            .resolve_label(&scoped, "src/other.rs#engine_bounds")
            .is_empty()
    );

    let issue_index = index_with(&[(
        "src/issue.rs",
        "// @ael-label issue#123\npub fn handle_issue() {}\n",
    )]);
    let issue_scoped = BTreeSet::from(["src/issue.rs".to_string()]);
    let issue_matches = issue_index.resolve_label(&issue_scoped, "issue#123");
    assert_eq!(issue_matches.len(), 1);
    assert_eq!(
        (
            issue_matches[0].tag.as_str(),
            issue_matches[0].file.as_str()
        ),
        ("issue#123", "src/issue.rs")
    );
    assert_eq!(
        issue_index
            .resolve_label(&BTreeSet::new(), "issue#123")
            .len(),
        1
    );
}

#[test]
fn rejects_out_of_repo_relative_imports_and_resolves_repo_root_ts_index() {
    let index = index_with(&[
        ("index.ts", "export function rootFn() {}\n"),
        ("shared/index.ts", "export function sharedTs() {}\n"),
        ("shared/__init__.py", "def shared_py(): pass\n"),
        ("shared.h", "void shared_c(void);\n"),
        (
            "src/client.ts",
            "import { sharedTs } from '../../shared';\nimport { rootFn } from '..';\nexport function c() { return [sharedTs, rootFn]; }\n",
        ),
        (
            "src/client.py",
            "from ...shared import shared_py\nfrom ..shared import shared_py as ok_py\ndef c(): return ok_py\n",
        ),
        (
            "src/client.c",
            "#include \"../../shared.h\"\n#include \"../shared.h\"\nvoid cc(void) {}\n",
        ),
    ]);

    assert_eq!(
        resolved_imports(&index, "src/client.ts"),
        vec![Vec::<String>::new(), vec!["index.ts".to_string()]]
    );
    assert_eq!(
        resolved_imports(&index, "src/client.c"),
        vec![Vec::<String>::new(), vec!["shared.h".to_string()]]
    );
    let py_targets = |pred: fn(&str) -> bool| -> BTreeSet<String> {
        index
            .file_imports("src/client.py")
            .filter(|s| pred(&s.name))
            .flat_map(|s| index.resolve_import_targets(s))
            .collect()
    };
    assert!(py_targets(|n| n.starts_with("...")).is_empty());
    assert_eq!(
        py_targets(|n| n.starts_with("..") && !n.starts_with("...")),
        BTreeSet::from(["shared/__init__.py".to_string()])
    );
}

#[test]
fn language_import_resolution_precedence_and_disambiguation() {
    fn check_lang(lang: &dyn LanguageSpec, files: &str, cases: &[(&str, ImportRef, &str)]) {
        let mut idx = SymbolIndex::default();
        for f in files.split_whitespace() {
            idx.insert(f, "");
        }
        for (from_file, imp, expected) in cases {
            let ctx = ImportResolveCtx {
                from_file,
                module_path: &idx.file(from_file)[0].module_path,
                index: &idx,
            };
            let want: Vec<String> = expected.split_whitespace().map(str::to_string).collect();
            assert_eq!(lang.resolve_import(&ctx, imp), want, "{from_file} {imp:?}");
        }
    }

    let ts_rel = |raw: &str, norm: &str| ImportRef::RelativePath {
        raw: raw.into(),
        normalized: Some(RepoPath::new(norm)),
    };
    let c_loc = |p: &str| ImportRef::CHeader(CHeader::Local { path: p.into() });
    let c_sys = |p: &str| ImportRef::CHeader(CHeader::System { path: p.into() });
    let py_abs = |p: &str| ImportRef::PythonModule(PythonImport::Absolute { path: p.into() });
    let rs_path = |p: &str| ImportRef::RustPath(p.into());

    // 1. TypeScript: exact -> file -> index.
    let ts_imp = || ts_rel("../api", "src/api");
    check_lang(
        &TypeScriptLang,
        "src/api.ts src/api/index.ts src/client/app.ts",
        &[("src/client/app.ts", ts_imp(), "src/api.ts")],
    );
    check_lang(
        &TypeScriptLang,
        "src/api/index.tsx src/client/app.ts",
        &[("src/client/app.ts", ts_imp(), "src/api/index.tsx")],
    );

    // 2. C: local-relative includes take precedence over workspace include roots.
    check_lang(
        &CLang,
        "a/helper.h z/helper.h z/work.c x/work.c include/unique.h",
        &[
            ("z/work.c", c_loc("helper.h"), "z/helper.h"),
            ("x/work.c", c_loc("helper.h"), ""),
            ("x/work.c", c_loc("unique.h"), "include/unique.h"),
            ("x/work.c", c_sys("stdint.h"), ""),
        ],
    );

    // 3. Python: pkg/__init__.py over pkg.py; multi-root ambiguity omitted.
    check_lang(
        &PythonLang,
        "pkg.py pkg/__init__.py app/call.py",
        &[("app/call.py", py_abs("pkg"), "pkg/__init__.py")],
    );
    check_lang(
        &PythonLang,
        "r1/shared/__init__.py r2/shared/__init__.py consumer/main.py",
        &[("consumer/main.py", py_abs("shared"), "")],
    );

    // 4. Rust: crate::, self::, super::, stdlib ignored.
    check_lang(
        &RustLang,
        "src/lib.rs src/a/mod.rs src/a/sub.rs src/b.rs",
        &[
            ("src/a/sub.rs", rs_path("crate::b::Item"), "src/b.rs"),
            ("src/a/mod.rs", rs_path("self::sub::Thing"), "src/a/sub.rs"),
            ("src/a/sub.rs", rs_path("super::super::b::Item"), "src/b.rs"),
            ("src/a/sub.rs", rs_path("std::collections::BTreeMap"), ""),
        ],
    );

    // SymbolIndex::resolve_import_targets for `use crate::ROOT_LIMIT` + scoped Const anchors.
    let rs_idx = index_with(&[
        ("src/lib.rs", "pub const ROOT_LIMIT: usize = 10;\n"),
        ("src/worker.rs", "use crate::ROOT_LIMIT;\npub fn run() {}\n"),
    ]);
    assert_eq!(
        resolved_imports(&rs_idx, "src/worker.rs"),
        vec![vec!["src/lib.rs"]]
    );
    let owned = BTreeSet::from(["src/lib.rs".to_string()]);
    assert_eq!(rs_idx.resolve_scoped(&owned, "ROOT_LIMIT").len(), 1);
    assert_eq!(
        rs_idx.resolve_scoped(&owned, "src/lib.rs#ROOT_LIMIT").len(),
        1
    );
}

#[test]
fn handles_barrel_reexports_go_blocks_py_relative_and_rust_inline_mod_imports() {
    let index = index_with(&[
        ("src/index.ts", "export { helper } from './helper';\n"),
        ("src/helper.ts", "export function helper() {}\n"),
        (
            "src/user.ts",
            "import { helper } from '.';\nexport const X = helper;\n",
        ),
        (
            "pkg/cfg/cfg.go",
            "package cfg\nconst (\n    A = 1\n    B = 2\n)\nvar (\n    State int\n    _ = 0\n)\n",
        ),
        (
            "pkg/cfg/cfg_test.go",
            "package cfg\nfunc TestCfg(t *int) {}\n",
        ),
        ("pkg/__init__.py", "def init_fn(): pass\n"),
        ("pkg/sibling.py", "def sib(): pass\n"),
        (
            "pkg/mod.py",
            "from . import sibling\nclass C:\n    @staticmethod\n    def make(): pass\n",
        ),
        ("src/other.rs", "pub struct Thing;\n"),
        (
            "src/host.rs",
            "use crate::other::{self, Thing as T};\nmod nested {\n    use super::super::other::Thing;\n}\n",
        ),
    ]);

    for (file, want) in [
        ("src/index.ts", vec![vec!["src/helper.ts"]]),
        ("src/user.ts", vec![vec!["src/helper.ts"]]),
        ("src/host.rs", vec![vec!["src/other.rs"]; 3]),
    ] {
        assert_eq!(resolved_imports(&index, file), want, "{file}");
    }

    assert_decls(
        index.file("pkg/cfg/cfg.go"),
        "Const:A Const:B Static:State !_",
    );
    let test_cfg = find_sym(index.file("pkg/cfg/cfg_test.go"), K::Function, "TestCfg");
    assert!(test_cfg.is_test() && !test_cfg.is_public());

    let py_rel_targets: BTreeSet<String> = resolved_imports(&index, "pkg/mod.py")
        .into_iter()
        .flatten()
        .collect();
    assert!(
        py_rel_targets.contains("pkg/sibling.py") && py_rel_targets.contains("pkg/__init__.py")
    );
    assert_decls(index.file("pkg/mod.py"), "Method:C::make");
}

#[test]
fn rust_skips_cfg_test_imports_while_preserving_test_functions() {
    let index = index_with(&[
        ("src/tx.rs", "pub struct Tx;\n"),
        ("src/store.rs", "pub struct Store;\n"),
        (
            "src/db.rs",
            "use crate::store::Store;\npub fn open() {}\n#[cfg(test)]\nuse crate::tx::Tx as DirectTestImport;\n#[cfg(test)]\nmod tests {\n    use crate::tx::Tx;\n    #[test]\n    fn opens_with_tx() {}\n}\n",
        ),
    ]);

    let targets: Vec<String> = resolved_imports(&index, "src/db.rs")
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(targets, vec!["src/store.rs"]);
    assert!(
        index
            .file("src/db.rs")
            .iter()
            .any(|s| s.is_test() && s.canonical_name() == "crate::db::tests::opens_with_tx")
    );
}

#[test]
fn glob_literal_separator_and_ts_fields_getters_and_vitest_cases() {
    let ts_src = "export class Context {\n    bodyCache: Record<string, unknown> = {}\n    json = (data: unknown) => data\n    get res(): string { return \"\" }\n    set res(v: string) {}\n}\n";
    let syms = extract_symbols(Path::new("src/context.ts"), ts_src);
    for q in ["Context::bodyCache", "Context::json"] {
        assert!(
            syms.iter().any(|s| s.qualified == q && s.is_public()),
            "{q}"
        );
    }
    for q in ["Context::res", "Context::set_res"] {
        assert_eq!(syms.iter().filter(|s| s.qualified == q).count(), 1, "{q}");
    }

    let test_src = "describe('JWT middleware', () => {\n    it('rejects alg mismatch', () => {})\n    test('accepts valid HS256 token', () => {})\n})\n";
    let test_syms = extract_symbols(Path::new("src/middleware/jwt/index.test.ts"), test_src);
    for q in [
        "jwt_middleware::rejects_alg_mismatch",
        "jwt_middleware::accepts_valid_hs256_token",
    ] {
        assert!(
            test_syms.iter().any(|s| s.is_test() && s.qualified == q),
            "{q}"
        );
    }
}

#[test]
fn c_distinguishes_prototypes_externs_and_forward_decls_from_definitions() {
    let hdr = "typedef struct redisServer redisServer;\nextern struct redisServer server;\nvoid setKey(int db, const char *key);\n";
    let src = "struct redisServer { int port; };\nstruct redisServer server;\nstatic void helper(void);\nstatic void helper(void) {}\nvoid setKey(int db, const char *key) { (void)db; (void)key; }\n";
    let hdr_syms = extract_symbols(Path::new("src/server.h"), hdr);
    let src_syms = extract_symbols(Path::new("src/db.c"), src);

    for name in ["redisServer", "server", "setKey"] {
        assert!(
            hdr_syms
                .iter()
                .any(|s| s.name == name && !s.is_definition())
        );
        assert!(src_syms.iter().any(|s| s.name == name && s.is_definition()));
    }
    let helpers: Vec<_> = src_syms.iter().filter(|s| s.name == "helper").collect();
    assert_eq!(
        (
            helpers.len(),
            helpers.iter().filter(|s| s.is_definition()).count()
        ),
        (2, 1)
    );
}

#[test]
fn symbol_span_body_hash_ignores_comments_and_whitespace_but_detects_token_changes() {
    let cases = [
        (
            "src/lib.rs",
            "compute",
            "pub fn compute(x: i32) -> i32 {\n    let y = x + 1;\n    y * 2\n}\n",
            "pub fn compute(x: i32) -> i32 {\n    // leading\n    let   y   =   x + 1 ;\n    /* block */\n    y * 2\n}\n",
            "pub fn compute(x: i32) -> i32 {\n    let y = x + 2;\n    y * 2\n}\n",
        ),
        (
            "src/lib.c",
            "compute",
            "int compute(int x) {\n    int y = x + 1;\n    return y * 2;\n}\n",
            "int compute(int x) {\n    // note\n    int   y = x + 1 ;\n    /* block */\n    return y * 2;\n}\n",
            "int compute(int x) {\n    int y = x + 2;\n    return y * 2;\n}\n",
        ),
        (
            "src/lib.ts",
            "compute",
            "export function compute(x: number): number {\n  const y = x + 1;\n  return y * 2;\n}\n",
            "export function compute(x: number): number {\n  // note\n  const   y = x + 1 ;\n  /* block */\n  return y * 2;\n}\n",
            "export function compute(x: number): number {\n  const y = x + 2;\n  return y * 2;\n}\n",
        ),
        (
            "pkg/lib.go",
            "compute",
            "package p\nfunc compute(x int) int {\n\ty := x + 1\n\treturn y * 2\n}\n",
            "package p\nfunc compute(x int) int {\n\t// note\n\ty := x + 1\n\t/* block */\n\treturn y * 2\n}\n",
            "package p\nfunc compute(x int) int {\n\ty := x + 2\n\treturn y * 2\n}\n",
        ),
        (
            "app/lib.py",
            "compute",
            "def compute(x):\n    y = x + 1\n    return y * 2\n",
            "def compute(x):\n    # note\n    y  =  x + 1\n    return y * 2\n",
            "def compute(x):\n    y = x + 2\n    return y * 2\n",
        ),
    ];

    for (file, name, base, ws, edited) in cases {
        let find = |src: &str| {
            extract_symbols(Path::new(file), src)
                .into_iter()
                .find(|s| s.name == name)
                .unwrap_or_else(|| panic!("{file}: missing symbol {name}"))
        };
        let (b, w, e) = (find(base), find(ws), find(edited));
        assert_blake3_hex(b.body_hash());
        assert_eq!(
            b.body_hash(),
            w.body_hash(),
            "{file}: comment/ws invariance"
        );
        assert_ne!(
            b.body_hash(),
            e.body_hash(),
            "{file}: token change detection"
        );
    }
}

#[test]
fn cargo_workspace_crate_imports_stay_isolated_per_member() {
    let mut index = SymbolIndex::default();
    for (member, val) in [("a", 1), ("b", 2)] {
        index.insert(
            &format!("crates/{member}/src/lib.rs"),
            &format!("pub mod util;\npub mod worker;\npub const ROOT_ITEM: u32 = {val};\nuse crate::util;\n"),
        );
        index.insert(
            &format!("crates/{member}/src/util.rs"),
            "pub fn helper() {}\n",
        );
        index.insert(
            &format!("crates/{member}/src/worker.rs"),
            "use crate::util::helper;\nuse crate::ROOT_ITEM;\npub fn run() { helper(); let _ = ROOT_ITEM; }\n",
        );
    }

    for member in ["a", "b"] {
        assert_eq!(
            index.file(&format!("crates/{member}/src/util.rs"))[0].module_path,
            format!("crates::{member}::src::util")
        );
        assert_eq!(
            resolved_imports(&index, &format!("crates/{member}/src/lib.rs")),
            vec![vec![format!("crates/{member}/src/util.rs")]]
        );
        assert_eq!(
            resolved_imports(&index, &format!("crates/{member}/src/worker.rs")),
            vec![
                vec![format!("crates/{member}/src/util.rs")],
                vec![format!("crates/{member}/src/lib.rs")],
            ]
        );
    }
}

#[test]
fn cargo_workspace_cross_crate_imports_resolve_and_ignore_external_crates() {
    let index = index_with(&[
        (
            "crates/ael-mcp/src/lib.rs",
            "pub mod server;\npub use server::McpServer;\npub struct Config;\n",
        ),
        ("crates/ael-mcp/src/server.rs", "pub struct McpServer;\n"),
        (
            "crates/ael-model/src/lib.rs",
            "pub mod graph;\npub use graph::Graph;\n",
        ),
        ("crates/ael-model/src/graph.rs", "pub struct Graph;\n"),
        ("crates/ael_engine/src/lib.rs", "pub struct Engine;\n"),
        ("packages/foo-bar/src/lib.rs", "pub mod util;\n"),
        ("packages/foo-bar/src/util.rs", "pub fn helper() {}\n"),
        (
            "crates/ael-cli/src/main.rs",
            concat!(
                "use ael_mcp::server::McpServer;\n",
                "use ael_mcp::McpServer as ReexportedServer;\n",
                "use ael_mcp;\n",
                "use ::ael_model::Graph;\n",
                "use ::ael_model::graph::Graph as DirectGraph;\n",
                "use ::ael_engine::Engine;\n",
                "use ::ael_mcp::{server::McpServer as GroupedServer, Config};\n",
                "use foo_bar::util::helper;\n",
                "use serde::Serialize;\n",
                "use std::collections::BTreeMap;\n",
                "fn main() {}\n",
            ),
        ),
    ]);

    assert_eq!(
        resolved_imports(&index, "crates/ael-cli/src/main.rs"),
        vec![
            vec!["crates/ael-mcp/src/server.rs".to_string()],
            vec![
                "crates/ael-mcp/src/lib.rs".to_string(),
                "crates/ael-mcp/src/server.rs".to_string(),
            ],
            vec!["crates/ael-mcp/src/lib.rs".to_string()],
            vec![
                "crates/ael-model/src/graph.rs".to_string(),
                "crates/ael-model/src/lib.rs".to_string(),
            ],
            vec!["crates/ael-model/src/graph.rs".to_string()],
            vec!["crates/ael_engine/src/lib.rs".to_string()],
            vec!["crates/ael-mcp/src/server.rs".to_string()],
            vec!["crates/ael-mcp/src/lib.rs".to_string()],
            vec!["packages/foo-bar/src/util.rs".to_string()],
            Vec::<String>::new(),
            Vec::<String>::new(),
        ]
    );
}

#[test]
fn cargo_workspace_same_member_lib_and_main_do_not_cross_resolve() {
    for prefix in ["crates/app/src", "src"] {
        let lib = format!("{prefix}/lib.rs");
        let main = format!("{prefix}/main.rs");
        let index = index_with(&[
            (&lib, "pub mod api { pub fn run() -> i32 { 1 } }\n"),
            (
                &main,
                "mod api { pub fn run() -> i32 { 2 } }\nuse crate::api::run;\nfn main() { let _ = run(); }\n",
            ),
        ]);
        assert_eq!(
            resolved_imports(&index, &main),
            vec![Vec::<String>::new()],
            "use crate::api::run in {main} must not resolve to {lib}"
        );
    }
}

#[test]
fn ast_targeted_fixes_cfg_test_ts_anchors_decls_and_go_interfaces() {
    // 1. Rust items under `#[cfg(test)]` are marked non-public so test helpers don't inflate coverage.
    let rs_src = "pub fn real_api() {}\n#[cfg(test)]\npub fn direct_test_helper() {}\n#[cfg(test)]\npub mod test_helpers {\n    pub struct FakeClock;\n    impl FakeClock { pub fn now() -> u64 { 0 } }\n    pub fn make_fixture() {}\n}\n";
    let rs_syms = extract_symbols(Path::new("src/lib.rs"), rs_src);
    for (name, expected_pub) in [
        ("real_api", true),
        ("direct_test_helper", false),
        ("test_helpers", false),
        ("FakeClock", false),
        ("now", false),
        ("make_fixture", false),
    ] {
        let sym = rs_syms
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(
            (sym.is_public(), sym.is_public_declaration()),
            (expected_pub, expected_pub),
            "{name}"
        );
    }

    // 2. TypeScript test calls only match when the first argument is a string literal.
    let ts_test_src = "const target = 42;\ntest(target, \"trailing string is not a test name\");\nit(123, \"also not a test name\");\nit(\"actual test case\", () => {});\n";
    let test_names: Vec<String> = extract_symbols(Path::new("tests/check.test.ts"), ts_test_src)
        .into_iter()
        .filter(|s| s.is_test())
        .map(|s| s.qualified)
        .collect();
    assert_eq!(test_names, vec!["actual_test_case"]);

    // 3. TypeScript multi-declarator statements get distinct spans and hashes per declarator.
    let ts_multi_syms = extract_symbols(
        Path::new("src/multi.ts"),
        "export const alpha = () => 1,\n    beta = () => 2;\nexport const ONE = 1,\n    TWO = 2;\n",
    );
    for (first, second, l1, l2) in [("alpha", "beta", 1, 2), ("ONE", "TWO", 3, 4)] {
        let a = ts_multi_syms.iter().find(|s| s.name == first).unwrap();
        let b = ts_multi_syms.iter().find(|s| s.name == second).unwrap();
        assert_eq!(
            (a.start_line(), a.end_line(), b.start_line(), b.end_line()),
            (l1, l1, l2, l2)
        );
        assert_ne!(a.body_hash(), b.body_hash());
    }

    // 4. Go interface/struct type signatures consistently exclude `{`.
    let go_src = "package p\ntype Reader interface {\n    Read() error\n}\ntype EmptyIface interface{}\ntype Engine struct {\n    id int\n}\ntype EmptyStruct struct{}\ntype Alias = string\n";
    let go_syms = extract_symbols(Path::new("pkg/p.go"), go_src);
    let sig_of = |name| {
        go_syms
            .iter()
            .find(|s| s.name == name)
            .and_then(SymbolSpan::signature)
    };
    for (name, sig) in [
        ("Reader", "type Reader interface"),
        ("EmptyIface", "type EmptyIface interface"),
        ("Engine", "type Engine struct"),
        ("EmptyStruct", "type EmptyStruct struct"),
        ("Alias", "type Alias = string"),
    ] {
        assert_eq!(sig_of(name), Some(sig), "{name}");
    }

    // 5. Non-UTF-8 source files are decoded lossily and still indexed rather than silently dropped.
    let dir = TestRepo::non_git();
    dir.write_bytes("src/bad.go", &[0xff_u8, 0xfe_u8, 0xfd_u8])
        .write_bytes(
            "src/latin1.c",
            b"/* caf\xe9 */\nint answer(void) { return 42; }\n",
        )
        .write("src/good.rs", "pub fn ok() {}\n");
    let idx = SymbolIndex::build(dir.root(), &[]);
    assert_eq!(
        idx.indexed_languages(),
        &BTreeSet::from([LanguageId::Rust, LanguageId::C, LanguageId::Go])
    );
    assert!(idx.contains_file("src/bad.go"));
    assert!(idx.contains_file("src/latin1.c"));
    assert_eq!(idx.resolve("answer").count(), 1);
}

#[test]
fn anchor_suffix_and_dot_alias_matrix() {
    // `AnchorTarget::parse` splits on `#` first and preserves dots in file paths.
    assert_eq!(
        AnchorTarget::parse("src/api.ts#Router.dispatch"),
        AnchorTarget::FileScoped {
            file: "src/api.ts",
            name: "Router.dispatch"
        }
    );
    assert_eq!(
        AnchorTarget::parse("./tests/test_auth.py#test_login"),
        AnchorTarget::FileScoped {
            file: "tests/test_auth.py",
            name: "test_login"
        }
    );

    let files = [
        (
            "app/auth.py",
            "class Service:\n    def verify(self):\n        return True\n    def handle(self):\n        return True\n",
        ),
        (
            "internal/pkg.go",
            "package pkg\ntype Server struct{}\nfunc Handle() {}\nfunc (s *Server) Handle() {}\nfunc (s *Server) Serve() {}\n",
        ),
        (
            "src/api.ts",
            "export class Router {\n    dispatch(): void {}\n}\n",
        ),
        ("src/c_mod.c", "int c_func(void) { return 0; }\n"),
        (
            "src/crate_mod.rs",
            "pub fn foo() {}\npub struct Service;\nimpl Service {\n    pub fn handle(&self) {}\n}\n",
        ),
        (
            "src/storage/pager.rs",
            "pub fn flush() {}\npub struct Pager;\nimpl Pager { pub fn flush_page(&self) {} }\n",
        ),
        (
            "src/storage/wal.rs",
            "pub fn flush() {}\npub struct Wal;\nimpl Wal { pub fn append(&mut self) {} }\n",
        ),
        ("tests/test_auth.py", "def test_helper():\n    pass\n"),
    ];
    let index = index_with(&files);
    let all_owned: BTreeSet<String> = files.iter().map(|(f, _)| (*f).to_string()).collect();
    let empty_owned = BTreeSet::new();

    // (candidate, expected space-separated sorted canonical matches across scoped & unscoped lookups)
    let matrix: &[(&str, &str)] = &[
        // Ambiguous bare function & `::`-aligned module/type suffix disambiguation (Rust).
        (
            "flush",
            "crate::storage::pager::flush crate::storage::wal::flush",
        ),
        ("pager::flush", "crate::storage::pager::flush"),
        ("wal::flush", "crate::storage::wal::flush"),
        ("Wal::append", "crate::storage::wal::Wal::append"),
        ("wal::Wal::append", "crate::storage::wal::Wal::append"),
        // Bare method names rejected (Rust & Go).
        ("append", ""),
        ("flush_page", ""),
        ("Serve", ""),
        ("Server.Serve", "internal::pkg::Server::Serve"),
        // Go / Python / TypeScript positive `.` + `::` parity and file-scoped `#`.
        ("pkg.Handle", "internal::pkg::Handle"),
        ("pkg::Handle", "internal::pkg::Handle"),
        ("Server.Handle", "internal::pkg::Server::Handle"),
        (
            "internal/pkg.go#Server.Handle",
            "internal::pkg::Server::Handle",
        ),
        ("auth.Service.verify", "app::auth::Service::verify"),
        ("auth::Service::verify", "app::auth::Service::verify"),
        ("app/auth.py#Service.verify", "app::auth::Service::verify"),
        ("tests.test_auth", "tests::test_auth"),
        ("api.Router.dispatch", "src::api::Router::dispatch"),
        ("api::Router::dispatch", "src::api::Router::dispatch"),
        ("./src/api.ts#Router.dispatch", "src::api::Router::dispatch"),
        // Rust & C: `::` accepted, `.` rejected (scoped, unscoped, and file-scoped).
        ("crate_mod::foo", "crate::crate_mod::foo"),
        ("c_mod::c_func", "src::c_mod::c_func"),
        ("crate_mod.foo", ""),
        ("src/crate_mod.rs#crate_mod.foo", ""),
        ("c_mod.c_func", ""),
        // Polyglot isolation: `Service::handle` matches Rust + Python; `Service.handle` matches ONLY Python.
        (
            "Service::handle",
            "app::auth::Service::handle crate::crate_mod::Service::handle",
        ),
        ("Service.handle", "app::auth::Service::handle"),
        // Partial-segment and malformed dot runs rejected.
        ("al::flush", ""),
        ("kg.Handle", ""),
        ("pkg..Handle", ""),
        (".pkg.Handle", ""),
        ("pkg.Handle.", ""),
    ];

    for &(candidate, expected) in matrix {
        let want: Vec<String> = expected.split_whitespace().map(str::to_string).collect();
        let scoped = index.resolve_scoped(&all_owned, candidate);
        assert_eq!(canonicals(&scoped), want, "resolve_scoped({candidate})");
        if !candidate.contains('#') {
            let unscoped: Vec<_> = index.resolve(candidate).collect();
            assert_eq!(canonicals(&unscoped), want, "resolve({candidate})");
            assert_eq!(
                canonicals(&index.resolve_scoped(&empty_owned, candidate)),
                want,
                "empty({candidate})"
            );
        }
    }

    // Explicit `resolve_scoped_in` positive (TS) and negative (Rust dot).
    assert_eq!(
        canonicals(&index.resolve_scoped_in(&all_owned, Some("src/api.ts"), "Router.dispatch")),
        vec!["src::api::Router::dispatch"]
    );
    assert!(
        index
            .resolve_scoped_in(&all_owned, Some("src/crate_mod.rs"), "Service.handle")
            .is_empty()
    );

    // `anchor_suffixes()` returns shortest-to-longest canonical (`::`-separated) suffixes >= qualified.
    let check_suffixes = |anchor: &str, want: &str| {
        let expected: Vec<&str> = want.split_whitespace().collect();
        assert_eq!(
            index.resolve(anchor).next().unwrap().anchor_suffixes(),
            expected,
            "{anchor}"
        );
    };
    check_suffixes(
        "pager::flush",
        "flush pager::flush storage::pager::flush crate::storage::pager::flush",
    );
    check_suffixes(
        "wal::Wal::append",
        "Wal::append wal::Wal::append storage::wal::Wal::append crate::storage::wal::Wal::append",
    );
    check_suffixes(
        "api.Router.dispatch",
        "Router::dispatch api::Router::dispatch src::api::Router::dispatch",
    );
}

#[test]
fn verification_target_anchor_matrix() {
    let mut index = SymbolIndex::default();
    for (file, src) in [
        (
            "tests/test_auth.py",
            "def test_login():\n    pass\nclass AuthTestCase:\n    def test_token_expiry(self):\n        pass\n",
        ),
        (
            "tests/auth.test.ts",
            "export class AuthSuite {\n    test_rejects_expired(): void {}\n}\n",
        ),
        (
            "pkg/server_test.go",
            "package pkg\nfunc TestServerHandle() {}\n",
        ),
        ("tests/test_mod.rs", "#[test]\nfn test_rs() {}\n"),
        ("tests/wal.rs", "#[test]\nfn test_wal() {}\n"),
    ] {
        index.insert_verification_only(file, src);
    }

    let check = |file: Option<&str>, candidate: &str, want: Option<(&str, &str)>| {
        let hits: Vec<_> = index
            .resolve_verification_target_in(file, candidate)
            .into_iter()
            .map(|s| (s.file.as_str().to_string(), s.canonical_name().into_owned()))
            .collect();
        let expected: Vec<_> = want
            .into_iter()
            .map(|(f, c)| (f.to_string(), c.to_string()))
            .collect();
        assert_eq!(hits, expected, "file={file:?} candidate={candidate}");
    };
    let hit = |cand, want| check(None, cand, Some(want));
    let hit_in = |file, cand, want| check(Some(file), cand, Some(want));
    let miss = |file, cand| check(file, cand, None);

    let py_login = ("tests/test_auth.py", "tests::test_auth::test_login");
    let py_exp = (
        "tests/test_auth.py",
        "tests::test_auth::AuthTestCase::test_token_expiry",
    );
    let ts_exp = (
        "tests/auth.test.ts",
        "tests::auth.test::AuthSuite::test_rejects_expired",
    );
    let go_srv = ("pkg/server_test.go", "pkg::server_test::TestServerHandle");
    let rs_mod = ("tests/test_mod.rs", "tests::test_mod::test_rs");
    let rs_wal = ("tests/wal.rs", "tests::wal::test_wal");

    // Python: file-scoped & unscoped dot + `::` parity.
    hit_in("tests/test_auth.py", "test_login", py_login);
    hit("test_auth.test_login", py_login);
    hit("test_auth::test_login", py_login);
    hit_in(
        "tests/test_auth.py",
        "AuthTestCase.test_token_expiry",
        py_exp,
    );
    hit("test_auth.AuthTestCase.test_token_expiry", py_exp);

    // TypeScript: dotted filename `auth.test.ts` edge case & partial-segment rejection.
    hit("auth.test.AuthSuite.test_rejects_expired", ts_exp);
    hit("auth.test::AuthSuite::test_rejects_expired", ts_exp);
    hit_in(
        "tests/auth.test.ts",
        "AuthSuite.test_rejects_expired",
        ts_exp,
    );
    miss(None, "test.AuthSuite.test_rejects_expired");

    // Go: dotted verification target.
    hit("pkg.server_test.TestServerHandle", go_srv);

    // Rust: `::` suffix matching works; `.` and partial segments rejected.
    hit("test_mod::test_rs", rs_mod);
    miss(None, "test_mod.test_rs");
    miss(Some("tests/test_mod.rs"), "test_mod.test_rs");
    hit("wal::test_wal", rs_wal);
    miss(None, "al::test_wal");
}

#[test]
fn rust_signature_strips_by_value_mut_bindings_but_preserves_ref_and_pointer_mut() {
    let sig_of = |src: &str, kind: K, qualified: &str| {
        let syms = extract_symbols(Path::new("src/batch.rs"), src);
        syms.iter()
            .find(|s| s.kind() == kind && s.qualified == qualified)
            .unwrap_or_else(|| panic!("missing ({kind:?}, {qualified}) in {syms:?}"))
            .signature()
            .expect("declaration signature")
            .to_string()
    };

    // By-value `mut self` vs `self` are API-identical.
    let mut_self = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn commit(mut self) -> u8 { 0 } }",
        K::Method,
        "WriteBatch::commit",
    );
    let plain_self = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn commit(self) -> u8 { 0 } }",
        K::Method,
        "WriteBatch::commit",
    );
    assert_eq!(mut_self, plain_self);
    assert_eq!(mut_self, "pub fn commit(self) -> u8");

    // Boxed receiver `mut self: Box<Self>` vs `self: Box<Self>` are API-identical.
    let mut_boxed = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn commit(mut self: Box<Self>) {} }",
        K::Method,
        "WriteBatch::commit",
    );
    let plain_boxed = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn commit(self: Box<Self>) {} }",
        K::Method,
        "WriteBatch::commit",
    );
    assert_eq!(mut_boxed, plain_boxed);

    // By-value `mut` parameter bindings (simple, tuple, struct, ref mut, and mixed with `&mut` type).
    let with_mut_bindings = sig_of(
        "pub fn apply(mut count: usize, (mut a, mut b): (i32, i32), mut buf: &mut [u8], ref mut tag: String) {}",
        K::Function,
        "apply",
    );
    let without_mut_bindings = sig_of(
        "pub fn apply(count: usize, (a, b): (i32, i32), buf: &mut [u8], ref tag: String) {}",
        K::Function,
        "apply",
    );
    assert_eq!(with_mut_bindings, without_mut_bindings);
    assert_eq!(
        with_mut_bindings,
        "pub fn apply(count: usize, (a, b): (i32, i32), buf: &mut [u8], ref tag: String)"
    );

    // Trait method signature item (`function_signature_item`) also strips by-value `mut`.
    let trait_mut = sig_of(
        "pub trait Batch { fn commit(mut self, mut n: usize) -> u8; }",
        K::Method,
        "Batch::commit",
    );
    let trait_plain = sig_of(
        "pub trait Batch { fn commit(self, n: usize) -> u8; }",
        K::Method,
        "Batch::commit",
    );
    assert_eq!(trait_mut, trait_plain);

    // Reference & pointer mutability ARE part of the public API and must stay distinct.
    let ref_mut_self = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn flush(&mut self) {} }",
        K::Method,
        "WriteBatch::flush",
    );
    let ref_self = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn flush(&self) {} }",
        K::Method,
        "WriteBatch::flush",
    );
    assert_ne!(ref_mut_self, ref_self);
    assert_eq!(ref_mut_self, "pub fn flush(&mut self)");

    let lt_ref_mut = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn view<'a>(&'a mut self) {} }",
        K::Method,
        "WriteBatch::view",
    );
    let lt_ref = sig_of(
        "pub struct WriteBatch;\nimpl WriteBatch { pub fn view<'a>(&'a self) {} }",
        K::Method,
        "WriteBatch::view",
    );
    assert_ne!(lt_ref_mut, lt_ref);
    assert_eq!(lt_ref_mut, "pub fn view<'a>(&'a mut self)");

    let param_ref_mut = sig_of("pub fn touch(buf: &mut [u8]) {}", K::Function, "touch");
    let param_ref = sig_of("pub fn touch(buf: &[u8]) {}", K::Function, "touch");
    assert_ne!(param_ref_mut, param_ref);

    let param_ptr_mut = sig_of("pub fn raw(ptr: *mut u8) {}", K::Function, "raw");
    let param_ptr_const = sig_of("pub fn raw(ptr: *const u8) {}", K::Function, "raw");
    assert_ne!(param_ptr_mut, param_ptr_const);
}

#[test]
fn ts_ignored_bun_barrel_routes_only_the_named_import() {
    let consumer = "src/middleware/bearer-auth/index.ts";
    let barrel = "src/adapter/bun/index.ts";
    let origin = "src/adapter/bun/conninfo.ts";
    let repo = TestRepo::non_git();
    repo.write(origin, "export function getConnInfo() {}")
    .write(
        "src/adapter/bun/serve-static.ts",
        "export function serveStatic() {}",
    )
    .write(
        consumer,
        "import { getConnInfo } from '../../adapter/bun';\n\
         import { getConnInfo as explicit } from '../../adapter/bun/index';\n\
         import { getConnInfo as withExtension } from '../../adapter/bun/index.ts';",
    )
    .write(
        barrel,
        "// Bun adapter\nexport { serveStatic } from './serve-static';\nexport { getConnInfo } from './conninfo';",
    );
    let index = SymbolIndex::build(repo.root(), &[barrel.into()]);

    assert!(!index.files().any(|file| file == barrel));
    assert!(index.file(barrel).is_empty());
    assert_eq!(resolved_imports(&index, consumer), vec![vec![origin]; 3]);
    for import in index.file_imports(consumer) {
        assert_eq!(
            index.resolve_import_targets_detailed(import),
            vec![ResolvedImportTarget {
                file: origin.into(),
                via_reexport: Some((barrel.into(), 3)),
            }],
        );
    }
}

#[test]
fn ts_ignored_star_barrel_routes_to_implementation() {
    let mut index = index_with(&[
        ("app.ts", "import { getConnInfo } from './adapter';"),
        ("adapter/conninfo.ts", "export function getConnInfo() {}"),
    ]);
    index.insert_verification_only("adapter/index.ts", "\nexport * from './conninfo';");

    let import = index.file_imports("app.ts").next().unwrap();
    assert_eq!(
        index.resolve_import_targets_detailed(import),
        vec![ResolvedImportTarget {
            file: "adapter/conninfo.ts".into(),
            via_reexport: Some(("adapter/index.ts".into(), 2)),
        }],
    );
}

#[test]
fn ts_star_barrel_selects_terminal_exports() {
    let mut index = index_with(&[
        (
            "app.ts",
            "import { safe } from './gateway';\n\
             import { host } from './gateway';\n\
             import * as gateway from './gateway';",
        ),
        ("safe.ts", "export const safe = 1;"),
        ("adapter.ts", "const impl = 1; export { impl as host };"),
        ("default.ts", "export default function onlyDefault() {}"),
    ]);
    index.insert_verification_only(
        "gateway.ts",
        "export * from './safe'; export * from './adapter'; export * from './default';",
    );

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![
            vec!["safe.ts"],
            vec!["adapter.ts"],
            vec!["adapter.ts", "safe.ts"]
        ],
    );
}

#[test]
fn ts_indexed_facade_is_a_dependency_for_direct_imports() {
    let facade = "private/facade.ts";
    let leaf = "permitted/lib.ts";
    let consumer = "consumer/app.ts";
    let index = index_with(&[
        (
            consumer,
            "import '../private/facade';\n\
             import('../private/facade');\n\
             require('../private/facade');\n\
             import * as facade from '../private/facade';\n\
             import { allowed } from '../private/facade.ts';\n\
             import { allowed as direct } from '../private/facade';",
        ),
        (
            facade,
            "import { allowed } from '../permitted/lib';\nexport { allowed };",
        ),
        (leaf, "export const allowed = 1;"),
    ]);

    assert_eq!(index.file_imports(consumer).count(), 6);
    for import in index.file_imports(consumer) {
        assert_eq!(
            index.resolve_import_targets_detailed(import),
            vec![
                ResolvedImportTarget {
                    file: leaf.into(),
                    via_reexport: Some((facade.into(), 2)),
                },
                ResolvedImportTarget {
                    file: facade.into(),
                    via_reexport: None,
                },
            ],
        );
    }
}

#[test]
fn ts_indexed_facade_is_a_dependency_for_direct_reexports() {
    let consumer = "consumer/app.mjs";
    let facade = "private/facade.mjs";
    let leaf = "permitted/lib.mjs";
    let consumer_source = "export * from '../private/facade.mjs';\n\
                           export { api } from '../private/facade.mjs';";
    let facade_source = "globalThis.loaded = true;\nexport { api } from '../permitted/lib.mjs';";
    let mut index = index_with(&[(consumer, consumer_source), (leaf, "export const api = 1;")]);
    index.insert_verification_only(facade, facade_source);
    let forwarded = ResolvedImportTarget {
        file: leaf.into(),
        via_reexport: Some((facade.into(), 2)),
    };

    assert_eq!(resolved_imports(&index, consumer), vec![vec![leaf]; 2]);

    index.insert(facade, facade_source);
    assert_eq!(index.file_imports(consumer).count(), 2);
    for import in index.file_imports(consumer) {
        assert_eq!(
            index.resolve_import_targets_detailed(import),
            vec![
                forwarded.clone(),
                ResolvedImportTarget {
                    file: facade.into(),
                    via_reexport: None,
                },
            ],
        );
    }
}

#[test]
fn ts_module_wide_import_forwards_through_an_ignored_barrel() {
    let mut index = index_with(&[
        ("app.ts", "import './gateway';"),
        ("private/api.ts", "export const api = 1;"),
    ]);
    index.insert_verification_only(
        "gateway.ts",
        "export const local = 1;\nexport { api } from './private/api';",
    );

    let import = index.file_imports("app.ts").next().unwrap();
    assert_eq!(
        index.resolve_import_targets_detailed(import),
        vec![ResolvedImportTarget {
            file: "private/api.ts".into(),
            via_reexport: Some(("gateway.ts".into(), 2)),
        }],
    );
}

#[test]
fn ts_named_directory_facade_import_keeps_the_reexport_hop() {
    let consumer = "src/consumer/app.ts";
    let facade = "src/gateway/index.ts";
    let leaf = "src/adapter/index.ts";
    let index = index_with(&[
        (consumer, "import { host } from '../gateway';"),
        (facade, "\nexport { host } from '../adapter';"),
        (leaf, "export const host = 1;"),
    ]);

    let import = index.file_imports(consumer).next().unwrap();
    assert_eq!(
        index.resolve_import_targets_detailed(import),
        vec![ResolvedImportTarget {
            file: leaf.into(),
            via_reexport: Some((facade.into(), 2)),
        }],
    );
}

#[test]
fn ts_named_import_drops_ambiguous_star_exports() {
    let mut index = index_with(&[
        ("app.ts", "import { host, safe } from './gateway';"),
        ("private/host.ts", "export const host = 1;"),
        ("public/host.ts", "export const host = 2;"),
        ("public/safe.ts", "export const safe = 3;"),
    ]);
    index.insert_verification_only("left.ts", "export * from './private/host';");
    index.insert_verification_only("right.ts", "export * from './public/host';");
    index.insert_verification_only(
        "gateway.ts",
        "export * from './left'; export * from './right'; export * from './public/safe';",
    );

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![vec!["public/safe.ts"]]
    );
}

#[test]
fn ts_empty_explicit_esm_star_branches_do_not_hide_a_named_export() {
    let mut index = index_with(&[
        ("app.ts", "import { hidden } from './gateway';"),
        ("private/mod.mjs", "export const hidden = 1;"),
        ("empty.mjs", "void 0;"),
        ("empty.mts", "void 0;"),
    ]);
    index.insert_verification_only(
        "gateway.ts",
        "export * from './empty.mjs';\n\
         export * from './empty.mts';\n\
         export * from './private/mod.mjs';",
    );

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![vec!["private/mod.mjs"]]
    );
}

#[test]
fn ts_package_type_controls_empty_javascript_star_branches() {
    let mut repo = TestRepo::new();
    repo.write("package.json", r#"{"type":"module"}"#)
        .write("nested/package.json", r#"{"type":"commonjs"}"#)
        .write("private/origin.mjs", "export const hidden = 1;")
        .write("pkg/empty.js", "void 0;")
        .write("nested/empty.js", "void 0;")
        .write(
            "pkg/barrel.js",
            "export * from '../private/origin.mjs'; export * from './empty.js';",
        )
        .write(
            "nested/barrel.js",
            "export * from '../private/origin.mjs'; export * from './empty.js';",
        )
        .write(
            "consumer.ts",
            "import { hidden } from './pkg/barrel.js';\n\
             import { hidden as nested } from './nested/barrel.js';",
        );
    let revision = repo.commit("package scopes");
    let ignore = ["**/barrel.js".to_owned(), "**/package.json".to_owned()];
    let live = SymbolIndex::build(repo.root(), &ignore);

    repo.write("package.json", r#"{"type":"commonjs"}"#)
        .write("nested/package.json", r#"{"type":"module"}"#);
    let historical = SymbolIndex::at_revision(repo.root(), &ignore, &revision).unwrap();

    for (name, index) in [("live", live), ("historical", historical)] {
        assert_eq!(
            resolved_imports(&index, "consumer.ts"),
            vec![vec!["private/origin.mjs"], vec![]],
            "{name} package scopes",
        );
    }
}

#[test]
fn ts_type_only_import_propagates_through_reexport_barrel() {
    let mut index = index_with(&[
        ("pkg/lib.js", "export class Foo {}\n"),
        ("pkg/lib.d.ts", "export declare class Foo {}\n"),
        (
            "caller_type.ts",
            "import type { Foo } from './permitted/gateway.js';\nexport type Value = Foo;\n",
        ),
        (
            "caller_value.ts",
            "import { Foo } from './permitted/gateway.js';\nexport const value = Foo;\n",
        ),
    ]);
    index.insert_verification_only(
        "permitted/gateway.js",
        "export { Foo } from '../pkg/lib.js';\n",
    );

    assert_eq!(
        resolved_imports(&index, "caller_type.ts"),
        vec![vec!["pkg/lib.d.ts"]]
    );
    assert_eq!(
        resolved_imports(&index, "caller_value.ts"),
        vec![vec!["pkg/lib.js"]]
    );
}

#[test]
fn ts_named_import_drops_ambiguous_star_aliases_from_the_same_file() {
    let mut index = index_with(&[
        ("app.ts", "import { x } from './gateway';"),
        ("private/mod.mjs", "export const a = 1, b = 2;"),
    ]);
    index.insert_verification_only("left.ts", "export { a as x } from './private/mod.mjs';");
    index.insert_verification_only("right.ts", "export { b as x } from './private/mod.mjs';");
    index.insert_verification_only(
        "gateway.ts",
        "export * from './left';\nexport * from './right';",
    );

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![Vec::<String>::new()]
    );
}

#[test]
fn ts_named_import_resolves_star_aliases_to_the_same_local_binding() {
    let mut index = index_with(&[
        ("app.ts", "import { x } from './gateway';"),
        (
            "private/mod.mjs",
            "export const a = 1;\nexport { a as alias };",
        ),
    ]);
    index.insert_verification_only("left.ts", "export { a as x } from './private/mod.mjs';");
    index.insert_verification_only(
        "right.ts",
        "export { alias as x } from './private/mod.mjs';",
    );
    index.insert_verification_only(
        "gateway.ts",
        "export * from './left';\nexport * from './right';",
    );

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![vec!["private/mod.mjs"]]
    );
}

#[test]
fn ts_named_import_resolves_star_diamond_to_one_origin() {
    let mut index = index_with(&[
        ("app.ts", "import { host } from './gateway';"),
        ("private/host.ts", "export const host = 1;"),
    ]);
    index.insert_verification_only("left.ts", "export { host } from './private/host';");
    index.insert_verification_only("right.ts", "export * from './private/host';");
    index.insert_verification_only(
        "gateway.ts",
        "\nexport * from './left';\nexport * from './right';",
    );

    let import = index.file_imports("app.ts").next().unwrap();
    assert_eq!(
        index.resolve_import_targets_detailed(import),
        vec![ResolvedImportTarget {
            file: "private/host.ts".into(),
            via_reexport: Some(("gateway.ts".into(), 2)),
        }],
    );
}

#[test]
fn ts_default_export_forwards_through_transparent_expressions() {
    let mut index = index_with(&[
        (
            "app.ts",
            "import a from './parenthesized';\n\
             import b from './cast';\n\
             import c from './satisfies';\n\
             import d from './non-null';\n\
             import e from './assertion';",
        ),
        ("private/handler.ts", "export const h = 1;"),
    ]);
    for (file, expression) in [
        ("parenthesized.ts", "(h)"),
        ("cast.ts", "(h as Foo)"),
        ("satisfies.ts", "h satisfies Foo"),
        ("non-null.ts", "h!"),
        ("assertion.ts", "<Foo>h"),
    ] {
        index.insert_verification_only(
            file,
            &format!("import {{ h }} from './private/handler';\nexport default {expression};"),
        );
    }

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![vec!["private/handler.ts"]; 5]
    );
}

#[test]
fn ts_module_calls_resolve_only_static_templates() {
    let consumer = "src/app/feature/main.ts";
    let index = index_with(&[
        (
            consumer,
            "import(`../../adapter/bun`);\n\
             require(`../private/api`);\n\
             type T = typeof import(`../private/api`);\n\
             import(`../../adapter/${x}`);\n\
             require(`../private/${x}`);",
        ),
        ("src/adapter/bun/index.ts", "export const bun = 1;"),
        ("src/app/private/api.ts", "export const api = 1;"),
    ]);

    assert_eq!(
        resolved_imports(&index, consumer),
        vec![
            vec!["src/adapter/bun/index.ts"],
            vec!["src/app/private/api.ts"],
            vec!["src/app/private/api.ts"]
        ],
    );
}

#[test]
fn ts_external_imports_keep_specifiers_and_request_modes_without_local_targets() {
    let index = index_with(&[
        (
            "app.ts",
            r#"import fs from 'node:fs';
import { readFile } from 'node:fs/promises';
import 'fs';
import('node:child_process');
import(`node:fs`);
export * from 'node:crypto';
import secret from '@scope/secret/sub';
require('fs');
import type { Stats } from 'node:fs';
import { type ReadStream } from 'fs';
type Crypto = typeof import('node:crypto');
export type { Stats } from 'node:fs';
import { type Stats as Info, readFileSync } from 'fs';
function f(require: (s: string) => void) { require('fs'); }
import(`node:${name}`);
import '/fs';
import './fs';"#,
        ),
        ("fs.ts", "export const local = true;"),
        ("node:fs.ts", "export const local = true;"),
        ("@scope/secret/sub.ts", "export default 1;"),
    ]);

    let mut imports = index.file_imports("app.ts");
    for (spec, is_type_only) in [
        ("node:fs", false),
        ("node:fs/promises", false),
        ("fs", false),
        ("node:child_process", false),
        ("node:fs", false),
        ("node:crypto", false),
        ("@scope/secret/sub", false),
        ("fs", false),
        ("node:fs", true),
        ("fs", true),
        ("node:crypto", true),
        ("node:fs", true),
        ("fs", false),
    ] {
        let span = imports.next().unwrap();
        assert_eq!(
            span.import_ref().and_then(ts_external_specifier),
            Some(spec)
        );
        assert!(
            matches!(
                span.import_ref(),
                Some(ImportRef::TypeScriptPath { type_only, .. }) if *type_only == is_type_only
            ),
            "{span:?}"
        );
        assert!(index.resolve_import_targets(span).is_empty(), "{span:?}");
    }
    let local = imports.next().unwrap();
    assert_eq!(local.start_line(), 17);
    assert_eq!(index.resolve_import_targets(local), ["fs.ts"]);
    assert!(imports.next().is_none());
}

#[test]
fn ts_module_specifiers_decode_escapes_in_calls_and_declarations() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            r#"import type { api } from '../private/\u0061pi';
export { api } from '../private/\u{61}pi';
import('..\/private\/api');
import('\x2e\x2e/private/api');
require(`../private/\x61pi`);
type T = typeof import('../private/a\
pi');
import('../private/quote\'');
import("../private/quote\"");
import(`../private/tick\``);
import('../private\\api');
import('../private/\uD83D\uDE80');"#,
        ),
        ("private/api.ts", "export const api = 1;"),
        ("private/quote'.ts", "export {};"),
        ("private/quote\".ts", "export {};"),
        ("private/tick`.ts", "export {};"),
        ("private/🚀.ts", "export {};"),
    ]);

    let mut expected = vec![vec!["private/api.ts"]; 6];
    expected.extend([
        vec!["private/quote'.ts"],
        vec!["private/quote\".ts"],
        vec!["private/tick`.ts"],
        vec!["private/api.ts"],
        vec!["private/🚀.ts"],
    ]);
    assert_eq!(resolved_imports(&index, "consumer/app.ts"), expected);
}

#[test]
fn ts_escaped_module_specifiers_forward_through_ignored_facades() {
    let mut index = index_with(&[
        ("app.ts", "import { named, forwarded } from './gateway';"),
        ("private/api.ts", "export const api = 1;"),
    ]);
    index.insert_verification_only(
        "gateway.ts",
        r#"import { api } from './private/\x61pi';
export { api as named };
export { api as forwarded } from './private/\u0061pi';"#,
    );

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![vec!["private/api.ts"]]
    );
}

#[test]
fn ts_require_ignores_lexical_bindings_and_keeps_unshadowed_calls() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "function call(require: (s: string) => string) { return require('../private/api'); }\n\
             function normal() { return require('../private/api'); }\n\
             { require('../private/api'); const { loader: require } = loaders; }\n\
             { let require = loader; (() => require('../private/api'))(); }\n\
             function hoisted() { require('../private/api'); if (flag) { var require = loader; } }\n\
             function nested() { require('../private/api'); function require() {} }\n\
             try {} catch ({ require }) { require('../private/api'); }\n\
             const fn = function require() { require('../private/api'); };\n\
             const gen = function* require() { require('../private/api'); };\n\
             const methods = { require() { require('../private/api'); },\n\
                 call(require: Loader) { require('../private/api'); } };\n\
             require => require('../private/api');\n\
             { const { require: other } = loaders; require('../private/api'); }",
        ),
        (
            "consumer/imported.ts",
            "import { load as require } from 'loader'; require('../private/api');",
        ),
        ("private/api.ts", "export const api = 1;"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["private/api.ts"]; 3]
    );
    assert_eq!(
        index
            .file_imports("consumer/app.ts")
            .map(SymbolSpan::start_line)
            .collect::<Vec<_>>(),
        vec![2, 10, 13],
    );
    let mut imports = index.file_imports("consumer/imported.ts");
    let import = imports.next().unwrap();
    assert_eq!(
        import.import_ref().and_then(ts_external_specifier),
        Some("loader")
    );
    assert!(imports.next().is_none());
}

#[test]
fn ts_require_ignores_type_bindings_and_body_bindings_in_parameter_defaults() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "import type { require } from 'loader';\n\
             declare var require: NodeRequire;\n\
             function load(x = require('../private/api')) {\n\
                 require('../private/api');\n\
                 var require = loader;\n\
             }",
        ),
        ("private/api.ts", "export const api = 1;"),
    ]);

    let mut imports = index.file_imports("consumer/app.ts");
    let loader = imports.next().unwrap();
    assert!(matches!(
        loader.import_ref(),
        Some(ImportRef::TypeScriptPath { raw, type_only: true, .. }) if raw == "loader"
    ));
    assert!(index.resolve_import_targets(loader).is_empty());
    let call = imports.next().unwrap();
    assert_eq!(call.start_line(), 3);
    assert_eq!(index.resolve_import_targets(call), ["private/api.ts"]);
    assert!(imports.next().is_none());
}

#[test]
fn ts_explicit_module_extension_skips_directory_index_fallback() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "import '../private/pkg.mjs';\n\
             import '../private/pkg';\n\
             import '../private/source.mjs';\n\
             import '../private/view.jsx';",
        ),
        ("private/pkg/index.ts", "export const pkg = 1;"),
        ("private/source.mts", "export const source = 1;"),
        ("private/view.ts", "export const view = 1;"),
        ("private/view.tsx", "export const view = <div />;"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![
            vec![],
            vec!["private/pkg/index.ts"],
            vec!["private/source.mts"],
            vec!["private/view.tsx"],
        ],
    );
}

#[test]
fn ts_runtime_requests_prefer_executable_facade_over_declaration_companion() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "export { api } from '../pkg/facade.mjs';\n\
             export * from '../pkg/facade.mjs';\n\
             import '../pkg/facade.mjs';\n\
             import { api } from '../pkg/facade.mjs';\n\
             import { type Foo, api as mixed } from '../pkg/facade.mjs';\n\
             void import('../pkg/facade.mjs');\n\
             void require('../pkg/facade.mjs');",
        ),
        ("pkg/facade.mjs", "export const api = 1;"),
        ("pkg/facade.d.mts", "export declare const api: number;"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/facade.mjs"]; 7],
    );
}

#[test]
fn ts_type_only_requests_prefer_declaration_companion_over_executable_facade() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "import type { api } from '../pkg/facade.mjs';\n\
             export type { api } from '../pkg/facade.mjs';\n\
             import { type Foo, type Bar } from '../pkg/facade.mjs';\n\
             type T = typeof import('../pkg/facade.mjs');\n\
             type U = import('../pkg/facade.mjs').Foo;",
        ),
        ("pkg/facade.mjs", "export const api = 1;"),
        ("pkg/facade.d.mts", "export declare const api: number;"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/facade.d.mts"]; 5],
    );
}

#[test]
fn ts_runtime_barrel_hop_prefers_executable_facade_over_declaration_companion() {
    let mut index = index_with(&[
        (
            "consumer/app.ts",
            "import { api } from '../pkg/barrel.mjs';",
        ),
        ("pkg/facade.mjs", "export const api = 1;"),
        ("pkg/facade.d.mts", "export declare const api: number;"),
    ]);
    index.insert_verification_only("pkg/barrel.mjs", "export * from './facade.mjs';");

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/facade.mjs"]],
    );
}

#[test]
fn ts_explicit_js_type_import_prefers_typescript_source() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "import type { Foo } from '../pkg/lib.js';",
        ),
        ("pkg/lib.js", "export class Foo {}"),
        ("pkg/lib.ts", "export interface Foo {}"),
        ("pkg/lib.d.ts", "export declare class Foo {}"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/lib.ts"]]
    );
}

#[test]
fn ts_explicit_js_value_import_prefers_typescript_source() {
    let index = index_with(&[
        ("consumer/app.ts", "import { Foo } from '../pkg/lib.js';"),
        ("pkg/lib.js", "export class Foo {}"),
        ("pkg/lib.ts", "export class Foo {}"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/lib.ts"]],
    );
}

#[test]
fn ts_explicit_js_type_import_prefers_declaration_over_javascript() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "import type { Foo } from '../pkg/lib.js';",
        ),
        ("pkg/lib.js", "export class Foo {}"),
        ("pkg/lib.d.ts", "export declare class Foo {}"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/lib.d.ts"]]
    );
}

#[test]
fn ts_explicit_js_import_falls_back_to_jsx() {
    let index = index_with(&[
        ("consumer/app.ts", "import { View } from '../pkg/lib.js';"),
        ("pkg/lib.jsx", "export const View = <div />;"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/lib.jsx"]]
    );
}

#[test]
fn ts_explicit_extension_candidates_follow_companion_precedence() {
    for (ext, expected) in [
        ("js", &["ts", "tsx", "d.ts", "js", "jsx"][..]),
        ("jsx", &["tsx", "ts", "d.ts", "jsx", "js"]),
        ("mjs", &["mts", "d.mts", "mjs"]),
        ("cjs", &["cts", "d.cts", "cjs"]),
        ("ts", &["ts", "d.ts"]),
        ("tsx", &["tsx", "d.ts"]),
        ("mts", &["mts", "d.mts"]),
        ("cts", &["cts", "d.cts"]),
    ] {
        assert_eq!(
            ts_import_candidates(&format!("pkg/lib.{ext}")),
            expected
                .iter()
                .map(|ext| format!("pkg/lib.{ext}"))
                .collect::<Vec<_>>(),
            "explicit .{ext} specifier",
        );
    }
}

#[test]
fn ts_extensionless_import_falls_back_to_declaration() {
    let index = index_with(&[
        ("consumer/app.ts", "import type { Foo } from '../pkg/lib';"),
        ("pkg/lib.d.ts", "export declare class Foo {}"),
    ]);

    assert_eq!(
        resolved_imports(&index, "consumer/app.ts"),
        vec![vec!["pkg/lib.d.ts"]]
    );
}

#[test]
fn ts_indexed_facade_routes_to_implementation_and_keeps_local_exports() {
    let index = index_with(&[
        (
            "consumer/app.ts",
            "import { host } from '../gateway';\nimport { local } from '../gateway';",
        ),
        (
            "gateway/index.ts",
            "export const local = 1;\nexport { host } from '../adapter/impl';",
        ),
        ("adapter/impl.ts", "export const host = 1;"),
    ]);
    let mut imports = index.file_imports("consumer/app.ts");
    assert_eq!(
        index.resolve_import_targets_detailed(imports.next().unwrap()),
        vec![ResolvedImportTarget {
            file: "adapter/impl.ts".into(),
            via_reexport: Some(("gateway/index.ts".into(), 2)),
        }],
    );
    assert_eq!(
        index.resolve_import_targets(imports.next().unwrap()),
        vec!["gateway/index.ts"],
    );
}

#[test]
fn ts_ignored_facade_forwards_local_imports_to_ignored_implementation() {
    let mut index = index_with(&[(
        "app.ts",
        "import { publicHost } from './gateway';\nimport host from './gateway';\n\
         import namedDefault from './other';",
    )]);
    index.insert_verification_only(
        "gateway/index.ts",
        "import { host as h } from '../adapter/impl';\n\
         export { h as publicHost };\nexport default h;",
    );
    index.insert_verification_only(
        "other.ts",
        "import x from './adapter/impl';\nexport default x;",
    );
    index.insert_verification_only(
        "adapter/impl.ts",
        "export const host = 1; export default 2;",
    );

    assert_eq!(index.files().collect::<Vec<_>>(), vec!["app.ts"]);
    for (import, hop) in index.file_imports("app.ts").zip([
        ("gateway/index.ts", 2),
        ("gateway/index.ts", 3),
        ("other.ts", 2),
    ]) {
        assert_eq!(
            index.resolve_import_targets_detailed(import),
            vec![ResolvedImportTarget {
                file: "adapter/impl.ts".into(),
                via_reexport: Some((hop.0.into(), hop.1)),
            }],
        );
    }
    assert_eq!(index.file_imports("app.ts").count(), 3);
}

#[test]
fn ts_extracts_string_literal_module_calls_as_relative_imports() {
    let index = index_with(&[
        (
            "app.ts",
            "async function load() { await import(/* lazy */ './adapter/conninfo'); }\n\
             const required = require('./adapter/conninfo');\n\
             type T = typeof import('./adapter/conninfo');\n\
             type U = import('./adapter/conninfo').ConnInfo;\n\
             const ignored = [require(variable, './unrelated'), loader.require('./unrelated')];",
        ),
        ("adapter/conninfo.ts", "export interface ConnInfo {}"),
    ]);

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![vec!["adapter/conninfo.ts"]; 4],
    );
    assert_eq!(
        index
            .file_imports("app.ts")
            .map(|import| match import.import_ref().unwrap() {
                ImportRef::RelativePath { .. } => false,
                ImportRef::TypeScriptPath { type_only, .. } => *type_only,
                other => panic!("unexpected import {other:?}"),
            })
            .collect::<Vec<_>>(),
        [false, false, true, true],
    );
}

#[test]
fn ts_ignored_barrel_chain_keeps_first_hop_through_star_cycle() {
    let mut index = index_with(&[
        ("app.ts", "import { value } from './a';"),
        ("b/impl.ts", "export const value = 1;"),
    ]);
    index.insert_verification_only("a/index.ts", "\nexport * from '../b';");
    index.insert_verification_only(
        "b/index.ts",
        "export * from '../a';\nexport * from './impl';",
    );
    let import = index.file_imports("app.ts").next().unwrap();
    assert_eq!(
        index.resolve_import_targets_detailed(import),
        vec![ResolvedImportTarget {
            file: "b/impl.ts".into(),
            via_reexport: Some(("a/index.ts".into(), 2)),
        }],
    );
}

#[test]
fn ts_ignored_star_cycle_without_an_export_terminates() {
    let mut index = index_with(&[("app.ts", "import { missing } from './a';")]);
    index.insert_verification_only("a/index.ts", "export * from '../b';");
    index.insert_verification_only("b/index.ts", "export * from '../a';");

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![Vec::<String>::new()]
    );
}

#[test]
fn ts_ignored_barrels_route_type_default_and_namespace_exports() {
    let mut index = index_with(&[
        (
            "app.ts",
            "import { PublicType } from './types.mts';\n\
             import { foo } from './facade.mjs';\n\
             import { ns } from './facade.mjs';",
        ),
        ("impl.cts", "export type T = number;"),
        ("default.cjs", "export default 1;"),
        ("ns.jsx", "export const item = <div />;"),
    ]);
    index.insert_verification_only(
        "types.mts",
        "export type { T as PublicType } from './impl.cts';",
    );
    index.insert_verification_only(
        "facade.mjs",
        "export { default as foo } from './default.cjs';\nexport * as ns from './ns.jsx';",
    );

    assert_eq!(
        resolved_imports(&index, "app.ts"),
        vec![vec!["impl.cts"], vec!["default.cjs"], vec!["ns.jsx"]],
    );
}

#[test]
fn rust_reexports_resolve_aliases_transitive_chains_globs_ignored_barrels_and_multiline_pub_use() {
    // 1. Multi-line `pub\n// comment\nuse`, prefix-less `pub use { ... }`, transitive chains,
    //    private local alias -> `pub use`, globs with local precedence, inline mod re-exports,
    //    external rewrites, and cross-crate facade boundaries.
    let mut index = SymbolIndex::default();
    // Insert ignored barrels via `insert_verification_only` in reverse order to prove
    // order-independence and routing through ignored `src/lib.rs` / `src/tx/mod.rs`.
    index.insert(
        "src/journal/writer.rs",
        concat!(
            "pub enum PersistMode { SyncAll }\n",
            "use crate::SingleWriterTxDatabase;\n",
            "use crate::OwnedBatch;\n",
            "use crate::DeepSecret;\n",
            "use crate::GlobItem;\n",
            "use crate::Shadowed;\n",
            "use crate::PrivHopSecret;\n",
            "use crate::PersistMode as SelfMode;\n",
            "use crate::ExtSlice;\n",
            "use crate::cfg_mod::InlineExt;\n",
            "use crate::CycleA;\n",
        ),
    );
    index.insert(
        "src/tx/single_writer/mod.rs",
        "pub struct SingleWriterTxDatabase;\n",
    );
    index.insert("src/batch/mod.rs", "pub struct WriteBatch;\n");
    index.insert("src/deep/leaf.rs", "pub struct DeepSecret;\n");
    index.insert(
        "src/deep/mid.rs",
        "pub\n// comment between pub and use\nuse super::leaf::DeepSecret;\n",
    );
    index.insert(
        "src/glob_src.rs",
        "pub struct GlobItem;\npub struct Shadowed;\n",
    );
    index.insert("src/priv_origin.rs", "pub struct PrivHopSecret;\n");
    index.insert(
        "src/priv_facade.rs",
        "use crate::priv_origin as po;\npub use po::PrivHopSecret;\n",
    );
    index.insert(
        "src/cycle_a.rs",
        "pub use crate::cycle_b::CycleB as CycleA;\n",
    );
    index.insert(
        "src/cycle_b.rs",
        "pub use crate::cycle_a::CycleA as CycleB;\n",
    );
    // Ignored barrels (simulating generated `kcl.mod` ignores).
    index.insert_verification_only(
        "src/tx/mod.rs",
        "pub mod single_writer;\npub use single_writer::SingleWriterTxDatabase;\n",
    );
    index.insert_verification_only(
        "src/lib.rs",
        concat!(
            "pub struct Shadowed;\n",
            "pub use {\n",
            "    batch::WriteBatch as OwnedBatch,\n",
            "    journal::writer::PersistMode,\n",
            "    tx::SingleWriterTxDatabase,\n",
            "};\n",
            "pub use deep::mid::DeepSecret;\n",
            "pub use glob_src::*;\n",
            "pub use priv_facade::PrivHopSecret;\n",
            "pub use external_crate::Slice as ExtSlice;\n",
            "pub use cycle_a::CycleA;\n",
            "pub mod cfg_mod {\n",
            "    pub use external_crate::InlineExt;\n",
            "}\n",
        ),
    );

    type DetailedHit = (String, Option<(String, usize)>);
    let detailed: Vec<Vec<DetailedHit>> = index
        .file_imports("src/journal/writer.rs")
        .map(|imp| {
            index
                .resolve_import_targets_detailed(imp)
                .into_iter()
                .map(|t| (t.file, t.via_reexport))
                .collect()
        })
        .collect();

    // `SingleWriterTxDatabase` routes through ignored `src/lib.rs` (member line 5) -> ignored `src/tx/mod.rs` -> origin.
    assert_eq!(
        detailed[0],
        vec![(
            "src/tx/single_writer/mod.rs".to_string(),
            Some(("src/lib.rs".to_string(), 5))
        )]
    );
    // `OwnedBatch` routes via alias in prefix-less `pub use { ... }` (member line 3).
    assert_eq!(
        detailed[1],
        vec![(
            "src/batch/mod.rs".to_string(),
            Some(("src/lib.rs".to_string(), 3))
        )]
    );
    // `DeepSecret` traverses multi-line `pub\n// comment\nuse` + non-root barrel `src/deep/mid.rs`.
    let deep_files: Vec<&str> = detailed[2].iter().map(|(f, _)| f.as_str()).collect();
    assert!(
        deep_files.contains(&"src/deep/leaf.rs"),
        "expected leaf origin: {:?}",
        detailed[2]
    );
    assert!(
        deep_files.contains(&"src/deep/mid.rs"),
        "expected non-root barrel: {:?}",
        detailed[2]
    );
    // `GlobItem` resolves via `pub use glob_src::*;`.
    assert_eq!(
        detailed[3],
        vec![(
            "src/glob_src.rs".to_string(),
            Some(("src/lib.rs".to_string(), 8))
        )]
    );
    // `Shadowed` is defined in `src/lib.rs`, NOT hijacked by `pub use glob_src::*;` (`src/lib.rs` is ignored -> empty, not `glob_src.rs`).
    assert!(
        !detailed[4].iter().any(|(f, _)| f == "src/glob_src.rs"),
        "local declaration must take precedence over glob re-export: {:?}",
        detailed[4]
    );
    // `PrivHopSecret` resolves through private `use crate::priv_origin as po; pub use po::PrivHopSecret;`.
    assert!(
        detailed[5].iter().any(|(f, _)| f == "src/priv_origin.rs"),
        "expected private local binding hop to resolve: {:?}",
        detailed[5]
    );
    // `SelfMode` (`PersistMode`) is defined in `src/journal/writer.rs` itself -> self-only (empty).
    assert!(
        detailed[6].is_empty(),
        "self-origin re-export must not trigger a dependency: {:?}",
        detailed[6]
    );
    // `ExtSlice` & inline-mod `InlineExt` rewrite to external crates -> empty (never fall back to `src/lib.rs`).
    assert!(
        detailed[7].is_empty(),
        "same-crate external re-export must end empty: {:?}",
        detailed[7]
    );
    assert!(
        detailed[8].is_empty(),
        "inline-mod external re-export must end empty: {:?}",
        detailed[8]
    );
    // Cyclic re-export terminates cleanly with empty result (never hangs or blames last barrel).
    assert!(
        detailed[9].is_empty(),
        "cycle must resolve empty: {:?}",
        detailed[9]
    );

    // 2. Cross-crate facade re-export (`ael_engine::RepoPath` re-exporting `ael_ast::RepoPath`)
    //    must stop at `ael_engine/src/lib.rs` instead of jumping into a third workspace crate.
    let ws = index_with(&[
        ("crates/ael-ast/src/lib.rs", "pub struct RepoPath;\n"),
        (
            "crates/ael-engine/src/lib.rs",
            "pub use ael_ast::RepoPath;\npub use ext_dep::ExtThing;\n",
        ),
        (
            "crates/ael-cli/src/main.rs",
            "use ael_engine::RepoPath;\nuse ael_engine::ExtThing;\nfn main() {}\n",
        ),
    ]);
    assert_eq!(
        resolved_imports(&ws, "crates/ael-cli/src/main.rs"),
        vec![
            vec!["crates/ael-engine/src/lib.rs".to_string()],
            vec!["crates/ael-engine/src/lib.rs".to_string()],
        ]
    );
    // 3. Consumer wildcard (`use crate::facade::*;`) through an ignored facade resolves ONLY
    //    re-exported names actually referenced as identifiers in the consumer file.
    let mut glob_idx = SymbolIndex::default();
    glob_idx.insert("src/tx/secret.rs", "pub struct Secret;\n");
    glob_idx.insert("src/other/unused.rs", "pub struct Unused;\n");
    glob_idx.insert_verification_only(
        "src/facade/mod.rs",
        "pub use crate::tx::secret::Secret;\npub use crate::other::unused::Unused;\n",
    );
    glob_idx.insert(
        "src/journal/consumer.rs",
        "use crate::facade::*;\npub fn f() -> usize { std::mem::size_of::<Secret>() }\n",
    );
    glob_idx.insert(
        "src/journal/shadowed.rs",
        "use crate::facade::*;\nstruct Secret;\npub fn g() -> usize { std::mem::size_of::<Secret>() }\n",
    );
    let glob_targets = resolved_imports(&glob_idx, "src/journal/consumer.rs");
    assert_eq!(
        glob_targets,
        vec![vec!["src/tx/secret.rs".to_string()]],
        "consumer wildcard must resolve referenced Secret through ignored facade without pulling in Unused"
    );
    let shadowed_targets = resolved_imports(&glob_idx, "src/journal/shadowed.rs");
    assert_eq!(
        shadowed_targets,
        vec![Vec::<String>::new()],
        "local `struct Secret;` must shadow wildcard `use crate::facade::*;` without flagging tx/secret.rs"
    );
}

#[test]
fn rust_target_scope_isolates_lib_and_main_reexports_and_preserves_extern_prelude() {
    // 1. `src/lib.rs` and `src/main.rs` exporting the same name from different origins stay
    //    isolated — including a binary-only submodule (`mod worker;` in `main.rs`).
    let index = index_with(&[
        ("crates/app/src/a.rs", "pub struct Api;\n"),
        ("crates/app/src/b.rs", "pub struct Api;\n"),
        ("crates/app/src/lib.rs", "pub mod a;\npub use a::Api;\n"),
        (
            "crates/app/src/main.rs",
            "mod b;\nmod worker;\npub use b::Api;\nfn main() { let _ = crate::Api; worker::run(); }\n",
        ),
        (
            "crates/app/src/worker.rs",
            "use crate::Api;\npub fn run() { let _ = std::mem::size_of::<Api>(); }\n",
        ),
        ("crates/other/src/app.rs", "pub struct LocalApp;\n"),
        (
            "crates/other/src/lib.rs",
            "mod app;\nuse ::app::Api;\nuse app::LocalApp;\n",
        ),
    ]);

    let main_targets: Vec<Vec<String>> = resolved_imports(&index, "crates/app/src/main.rs");
    assert!(
        main_targets
            .iter()
            .all(|ts| !ts.iter().any(|f| f == "crates/app/src/a.rs")),
        "main.rs must never resolve crate::Api to lib.rs origin a.rs: {main_targets:?}"
    );
    assert!(
        main_targets
            .iter()
            .any(|ts| ts.iter().any(|f| f == "crates/app/src/b.rs")),
        "main.rs must resolve crate::Api to its own origin b.rs: {main_targets:?}"
    );

    let worker_targets: Vec<Vec<String>> = resolved_imports(&index, "crates/app/src/worker.rs");
    assert_eq!(
        worker_targets,
        vec![vec!["crates/app/src/b.rs".to_string()]],
        "binary-only submodule worker.rs must resolve crate::Api to main.rs origin b.rs, not lib.rs origin a.rs"
    );

    // Leading `::app::Api` resolves in extern prelude (`crates/app/src/a.rs` + `crates/app/src/lib.rs`),
    // NOT local `mod app`; bare `app::LocalApp` resolves to local `crates/other/src/app.rs`.
    assert_eq!(
        resolved_imports(&index, "crates/other/src/lib.rs"),
        vec![
            vec![
                "crates/app/src/a.rs".to_string(),
                "crates/app/src/lib.rs".to_string(),
            ],
            vec!["crates/other/src/app.rs".to_string()],
        ]
    );
}

#[test]
fn rust_inline_paths_fn_local_use_generic_args_macros_and_exclusions() {
    let index = index_with(&[
        (
            "src/tx/mod.rs",
            "pub struct Secret;\npub trait TxTrait { fn f(); }\npub enum Mode { A }\n",
        ),
        (
            "src/allowed.rs",
            "pub struct Allowed<T>(std::marker::PhantomData<T>);\nimpl<T> Allowed<T> { pub fn new() {} }\n",
        ),
        (
            "src/journal/writer.rs",
            concat!(
                "#[cfg(all(unix, any(test, feature = \"runtime\")))]\n",
                "use crate::tx::Secret as RuntimeSecret;\n",
                "pub(in crate::tx) fn vis_only() {}\n",
                "macro_rules! mk { () => { $crate::tx::Secret }; }\n",
                "pub fn prod(x: crate::tx::Mode) {\n",
                "    use crate::tx::Secret;\n",
                "    let _ = crate::allowed::Allowed::<crate::tx::Secret>::new();\n",
                "    let _ = <() as crate::tx::TxTrait>::f;\n",
                "    let _ = matches!(x, crate::tx::Mode::A);\n",
                "    let _ = stringify!(crate::tx::Secret);\n",
                "    assert_eq!(stringify!(crate::tx::Secret), \"crate::tx::Secret\");\n",
                "    let _ = u8::MAX;\n",
                "}\n",
                "#[cfg(any(test, all(test, unix)))]\n",
                "use crate::tx::Secret as DeadTestOnly;\n",
                "#[test]\n",
                "fn test_only() { let _ = std::mem::size_of::<crate::tx::Secret>(); }\n",
                "#[cfg(test)]\n",
                "mod tests { fn helper() { let _ = std::mem::size_of::<crate::tx::Secret>(); } }\n",
            ),
        ),
    ]);

    let imports: Vec<(usize, String, Vec<String>)> = index
        .file_imports("src/journal/writer.rs")
        .map(|s| {
            (
                s.start_line(),
                s.qualified.clone(),
                index.resolve_import_targets(s),
            )
        })
        .collect();

    // Nested `#[cfg(all(unix, any(test, feature = "runtime")))]` compiles in production and must be captured.
    assert!(
        imports
            .iter()
            .any(|(l, q, t)| *l == 2 && q == "crate::tx::Secret" && t == &["src/tx/mod.rs"]),
        "nested cfg(all(unix, any(test, feature))) use must be captured: {imports:?}"
    );
    // `pub(in crate::tx)` (line 3) and `macro_rules!` (line 4) must NOT be captured.
    assert!(
        !imports.iter().any(|(l, _, _)| *l == 3 || *l == 4),
        "visibility_modifier and macro_definition must be skipped: {imports:?}"
    );
    // Function-local `use` (line 6), generic argument (line 7), `<T as Trait>` (line 8), macro arg (line 9).
    for expected_line in [5usize, 6, 7, 8, 9] {
        assert!(
            imports
                .iter()
                .any(|(l, _, t)| *l == expected_line && t.iter().any(|f| f == "src/tx/mod.rs")),
            "expected tx dependency on line {expected_line}: {imports:?}"
        );
    }
    // `stringify!(crate::tx::Secret)` (line 10), `u8::MAX` (line 11), `#[cfg(any(test, all(test, unix)))]` (line 14),
    // `#[test]` fn (line 16), and `#[cfg(test)] mod tests` (line 18) must NOT emit tx deps.
    assert!(
        !imports.iter().any(|(l, _, _)| *l >= 10),
        "stringify!, primitives, test-only cfg, #[test] fn, and #[cfg(test)] mod must be skipped: {imports:?}"
    );
}

#[test]
fn go_imports_use_the_nearest_module_and_production_package_files() {
    let mut repo = TestRepo::new();
    let caller = "nested/cmd/main.go";
    let secret = "nested/internal/secret/secret.go";
    let helper = "nested/internal/secret/helper.go";
    let imports = r#"package cmd
import (
    s "example.com/nested/internal/secret"
    . "example.com/nested/internal/secret"
    _ `example.com/nested/internal/secret`
    "fmt"
    "net/http"
    "third.example/internal/secret"
    "example.com/nested-extra/internal/secret"
    "example.com/root/nested/internal/secret"
    "example.com/nested"
)
"#;
    repo.write("go.mod", "module example.com/root\n")
        .write(
            "nested/go.mod",
            "module \"example.com/nested\" // workspace member\n",
        )
        .write(caller, imports)
        .write(secret, "package secret\n")
        .write(helper, "package secret\n")
        .write("nested/root.go", "package nested\n")
        .write(
            "cmd/outer.go",
            "package cmd\nimport \"example.com/root/nested/internal/secret\"\n",
        )
        .write("nested/internal/secret/secret_test.go", "package secret\n")
        .write("nested/internal/secret/sub/file.go", "package sub\n")
        .write("nested/fmt/fmt.go", "package fmt\n")
        .write("nested/net/http/http.go", "package http\n")
        .write("internal/secret/secret.go", "package secret\n");
    let revision = repo.commit("Go modules");
    let expected = vec![
        vec![helper, secret],
        vec![helper, secret],
        vec![helper, secret],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec!["nested/root.go"],
    ];
    let ignore = ["**/go.mod".into(), "go.mod".into()];
    let live = SymbolIndex::build(repo.root(), &ignore);
    assert_eq!(resolved_imports(&live, caller), expected);
    assert_eq!(
        resolved_imports(&live, "cmd/outer.go"),
        vec![Vec::<String>::new()]
    );
    let at_revision = SymbolIndex::at_revision(repo.root(), &ignore, &revision).unwrap();
    assert_eq!(resolved_imports(&at_revision, caller), expected);

    repo.write("nested/go.mod", "module example.com/renamed\n");
    let renamed = SymbolIndex::build(repo.root(), &ignore);
    assert_eq!(
        resolved_imports(&renamed, caller),
        vec![Vec::<String>::new(); 9]
    );
    std::fs::remove_file(repo.path("nested/go.mod")).unwrap();
    let without_nested = SymbolIndex::build(repo.root(), &ignore);
    let mut expected = vec![vec![]; 9];
    expected[7] = vec![helper, secret];
    assert_eq!(resolved_imports(&without_nested, caller), expected);
}

#[test]
fn python_named_imports_route_through_ignored_src_package_barrels() {
    let repo = TestRepo::non_git();
    let caller = "app.py";
    let barrel = "src/pkg/__init__.py";
    let nested = "src/pkg/inner/__init__.py";
    repo.write(caller, "from pkg import secret as chosen\nfrom pkg import inner\nfrom pkg.sub import secret\nimport pkg as api\napi.secret()\nfrom pathlib import Path\n")
        .write(barrel, "from .sub import secret\nfrom . import inner\nfrom .noise import unused\n__all__ = ['secret', 'inner']\n")
        .write(nested, "from ..other.mod import walk\nfrom .. import inner\n")
        .write("src/pkg/sub.py", "def secret(): pass\n")
        .write("src/pkg/other/mod.py", "def walk(): pass\n")
        .write("src/pkg/noise.py", "def unused(): pass\n")
        .write("src/pkg/pathlib.py", "class Path: pass\n");
    let index = SymbolIndex::build(repo.root(), &[barrel.into(), nested.into()]);
    assert!(index.file(barrel).is_empty() && index.file(nested).is_empty());
    let imports: Vec<_> = index
        .file_imports(caller)
        .map(|span| index.resolve_import_targets_detailed(span))
        .collect();
    let hop = |file: &str, line| ResolvedImportTarget {
        file: file.into(),
        via_reexport: Some((barrel.into(), line)),
    };
    assert_eq!(imports[0], vec![hop("src/pkg/sub.py", 1)]);
    assert_eq!(imports[1], vec![hop("src/pkg/other/mod.py", 2)]);
    assert_eq!(
        imports[2],
        vec![ResolvedImportTarget {
            file: "src/pkg/sub.py".into(),
            via_reexport: None
        }]
    );
    assert!(imports[3].contains(&hop("src/pkg/sub.py", 1)));
    assert!(imports[4].is_empty());
    assert_eq!(imports.len(), 5);
}

#[test]
fn python_star_reexports_respect_literal_all_and_terminate_on_cycles() {
    let mut index = index_with(&[
        (
            "app.py",
            "from pkg import exposed\nfrom pkg import hidden\nfrom pkg import *\nfrom pkg import missing\n",
        ),
        (
            "pkg/impl.py",
            "def _private(): pass\ndef hidden(): pass\nfrom . import missing\n__all__ = ['_private']\n",
        ),
        ("pkg/noise.py", "def hidden(): pass\n"),
    ]);
    index.insert_verification_only(
        "pkg/__init__.py",
        "from .impl import *\nfrom .impl import _private as exposed\n__all__ = ('exposed',)\n",
    );
    let routed: Vec<_> = index
        .file_imports("app.py")
        .map(|span| index.resolve_import_targets_detailed(span))
        .collect();
    let hit = ResolvedImportTarget {
        file: "pkg/impl.py".into(),
        via_reexport: Some(("pkg/__init__.py".into(), 2)),
    };
    assert_eq!(routed, vec![vec![hit.clone()], vec![], vec![hit], vec![]]);
}

#[test]
fn c_ignored_umbrella_headers_forward_with_first_hops_and_cycle_protection() {
    let repo = TestRepo::non_git();
    let caller = "app/caller.c";
    let umbrella = "include/public.h";
    repo.write(
        caller,
        "#include \"public.h\"\n#include <stdio.h>\n#include \"local.h\"\n",
    )
    .write(
        umbrella,
        "#include \"../internal/secret.h\"\n#include \"secondary.h\"\n",
    )
    .write("internal/secret.h", "#include \"public.h\"\n")
    .write("src/secondary.h", "#include \"../internal/secret.h\"\n")
    .write("app/local.h", "void local(void);\n")
    .write("include/local.h", "void fallback(void);\n")
    .write("stdio.h", "void system_decoy(void);\n")
    .write("public.h", "void root_decoy(void);\n");
    let index = SymbolIndex::build(repo.root(), &[umbrella.into()]);
    assert!(index.file(umbrella).is_empty());
    let mut imports = index.file_imports(caller);
    let targets: BTreeSet<_> = index
        .resolve_import_targets_detailed(imports.next().unwrap())
        .into_iter()
        .collect();
    assert_eq!(
        targets,
        BTreeSet::from([
            ResolvedImportTarget {
                file: "internal/secret.h".into(),
                via_reexport: Some((umbrella.into(), 1))
            },
            ResolvedImportTarget {
                file: "src/secondary.h".into(),
                via_reexport: Some((umbrella.into(), 2))
            },
        ])
    );
    let system = imports.next().unwrap();
    assert_eq!(
        system.import_ref(),
        Some(&ImportRef::CHeader(CHeader::System {
            path: "stdio.h".into()
        }))
    );
    assert!(index.resolve_import_targets(system).is_empty());
    assert_eq!(
        index.resolve_import_targets(imports.next().unwrap()),
        vec!["app/local.h"]
    );
}

#[test]
fn python_star_imports_do_not_load_unbound_package_children() {
    let mut index = index_with(&[
        (
            "app.py",
            "from facade import noise\nfrom facade import present\nfrom facade import *\nfrom backend import noise\n",
        ),
        ("backend/__init__.py", "def present(): pass\n"),
        ("backend/noise.py", "def loud(): pass\n"),
    ]);
    index.insert_verification_only("facade/__init__.py", "from backend import *\n");
    assert_eq!(
        resolved_imports(&index, "app.py"),
        vec![
            vec![],
            vec!["backend/__init__.py"],
            vec!["backend/__init__.py"],
            vec!["backend/__init__.py", "backend/noise.py"],
        ]
    );
}

fn assert_same_index(live: &SymbolIndex, cold: &SymbolIndex) {
    assert_eq!(
        live.files().collect::<Vec<_>>(),
        cold.files().collect::<Vec<_>>()
    );
    assert_eq!(live.indexed_languages(), cold.indexed_languages());
    assert_eq!(live.spans(), cold.spans());
    assert_eq!(live.verification_spans(), cold.verification_spans());
    assert_eq!(live.labels(), cold.labels());
    assert!(live.has_same_ts_package_types(cold));
    for file in cold.files() {
        assert_eq!(live.file(file), cold.file(file));
        assert_eq!(live.file_labels(file), cold.file_labels(file));
        assert_eq!(
            resolved_imports(live, file),
            resolved_imports(cold, file),
            "{file}"
        );
    }
    for span in cold.spans().iter().filter(|span| !span.is_import()) {
        assert_eq!(
            live.resolve(&span.name).collect::<Vec<_>>(),
            cold.resolve(&span.name).collect::<Vec<_>>()
        );
    }
    for span in cold.verification_spans() {
        assert_eq!(
            live.resolve_verification_target_in(None, &span.name),
            cold.resolve_verification_target_in(None, &span.name),
        );
    }
}

#[test]
fn replacing_and_removing_sources_preserves_cold_index_and_barrel_routing() {
    let repo = TestRepo::non_git();
    let ignore = ["web/gateway.mjs".to_string()];
    let gateway = "web/gateway.mjs";
    let caller = "web/caller.mjs";
    let go_source = "go/main.go";
    let rust_root = "src/lib.rs";
    let rust_caller = "src/caller.rs";
    repo.write(
        gateway,
        "export * from './private.mjs';\nexport * from './empty.js';",
    )
    .write(caller, "import { secret } from './gateway.mjs';")
    .write("web/private.mjs", "export function secret() { return 1 }")
    .write("web/empty.js", "void 0;")
    .write("web/package.json", r#"{"type":"commonjs"}"#)
    .write("go.mod", "module example.com/base")
    .write(go_source, "package main\nimport \"example.com/base/pkg\"")
    .write("pkg/api.go", "package pkg\nfunc Open() {}")
    .write(
        rust_root,
        "pub mod caller; pub mod private; pub use private::Secret;",
    )
    .write(rust_caller, "use crate::Secret;")
    .write(
        "src/private.rs",
        "pub struct Secret;\n// @ael-label payload\npub fn foo() {}",
    );
    let mut live = SymbolIndex::build(repo.root(), &ignore);
    let cold = || SymbolIndex::build(repo.root(), &ignore);
    assert_same_index(&live, &cold());

    for (path, replacement) in [
        ("web/package.json", r#"{"type":"module"}"#),
        ("go.mod", "module example.com/renamed"),
        (
            gateway,
            "export const secret = 0;\nexport function gatewayCheck() {}",
        ),
        (
            rust_root,
            "pub mod caller; pub mod private; pub use private::Other;",
        ),
        ("src/private.rs", "pub struct Other;\npub fn bar() {}"),
        ("src/a.rs", "pub fn bar() {}"),
    ] {
        repo.write(path, replacement);
        live.replace_file(path, replacement);
        assert_same_index(&live, &cold());
    }

    for path in [
        "src/a.rs",
        "src/private.rs",
        "web/private.mjs",
        gateway,
        "web/package.json",
        "go.mod",
        go_source,
        "pkg/api.go",
        rust_root,
        rust_caller,
    ] {
        repo.remove(path);
        live.remove_file(path);
        assert_same_index(&live, &cold());
    }
}

#[test]
fn wave_f_go_replacements_resolve_subpackages_and_update_incrementally() {
    let caller = "nested/cmd/main.go";
    let import = "package main\nimport \"example.com/new/private\"\nimport \"example.com/new-extra/private\"\nimport \"example.com/remote/private\"";
    let manifest = "nested/go.mod";
    let source = r#"module example.com/old

require (
    example.com/new v1.2.3
    example.com/remote v1.0.0
)
replace (
    example.com/new v1.2.4 => ../incorrect
    example.com/new v1.2.3 => "../provider" // workspace replacement
    example.com/remote => example.com/fork v1.0.1
)
"#;
    let mut index = index_with(&[
        (caller, import),
        (manifest, source),
        ("provider/go.mod", "module example.com/new\n"),
        ("provider/private/main.go", "package private"),
        ("provider/private/main_test.go", "package private"),
        ("incorrect/private/main.go", "package private"),
    ]);
    let local = vec![vec!["provider/private/main.go".to_owned()], vec![], vec![]];
    let external = vec![Vec::<String>::new(); 3];
    assert_eq!(resolved_imports(&index, caller), local);
    index.replace_file(manifest, &source.replace("../provider", "../../outside"));
    assert_eq!(resolved_imports(&index, caller), external);
    index.replace_file(manifest, source);
    assert_eq!(resolved_imports(&index, caller), local);
    index.remove_file(manifest);
    assert_eq!(resolved_imports(&index, caller), external);
}

#[test]
fn absolute_go_replacements_resolve_only_inside_the_workspace() {
    let caller = "nested/cmd/main.go";
    let manifest = "nested/go.mod";
    let repo = TestRepo::non_git();
    let root = repo.root().canonicalize().unwrap();
    let source =
        |target: &str| format!("module example.com/old\nreplace example.com/new => \"{target}\"\n");
    repo.write(
        caller,
        "package main\nimport _ \"example.com/new/private\"\n",
    )
    .write(
        manifest,
        &source(&format!("{}/deps/./other/../provider", root.display())),
    )
    .write("deps/provider/go.mod", "module example.com/new\n")
    .write("deps/provider/private/provider.go", "package private\n");
    let mut index = SymbolIndex::build(&root, &[]);

    let package = vec![vec!["deps/provider/private/provider.go".to_owned()]];
    assert_eq!(resolved_imports(&index, caller), package);
    index.replace_file(manifest, &source("../deps/provider"));
    assert_eq!(resolved_imports(&index, caller), package);
    index.replace_file(
        manifest,
        &source(&format!("{}-other/deps/provider", root.display())),
    );
    assert_eq!(resolved_imports(&index, caller), vec![Vec::<String>::new()]);
}

/// Walkers must be iterative: hostile sources nest arbitrarily deep, and a recursive walker aborts
/// the process with a stack overflow instead of returning spans. Each case runs on a deliberately
/// small worker stack so any reintroduced recursion fails loudly here.
fn on_small_stack(name: &str, body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(512 * 1024)
        .spawn(body)
        .expect("spawn the deep-AST worker")
        .join()
        .expect("deeply nested ASTs must not overflow the stack");
}

#[test]
fn indexes_deeply_nested_parentheses_without_stack_overflow() {
    const DEPTH: usize = 50_000;
    let source = format!("{}1{}", "(".repeat(DEPTH), ")".repeat(DEPTH));
    on_small_stack("ael-deep-parens", move || {
        let path = Path::new("deep/nested.py");
        assert!(
            extract_symbols(path, &source)
                .iter()
                .all(|s| !s.is_import())
        );
        assert!(extract_labels(path, &source).is_empty());
        let mut index = SymbolIndex::default();
        index.insert("deep/nested.py", &source);
        assert_eq!(index.file_imports("deep/nested.py").count(), 0);
    });
}

#[test]
fn indexes_long_binary_expression_chain_without_stack_overflow() {
    // `a + b + c + ...` is left-associative, so N terms build an N-deep binary-expression chain:
    // the same unbounded AST depth as nested parens, and the same overflow risk.
    const TERMS: usize = 20_000;
    let chain = vec!["1"; TERMS].join(" + ");
    let source = format!("fn deep() -> i32 {{ {chain} }}\n");
    on_small_stack("ael-deep-chain", move || {
        let path = Path::new("deep/chain.rs");
        let symbols = extract_symbols(path, &source);
        assert!(
            symbols.iter().any(|span| span.name == "deep"),
            "{symbols:?}"
        );
        assert!(extract_labels(path, &source).is_empty());
        let mut index = SymbolIndex::default();
        index.insert("deep/chain.rs", &source);
        assert_eq!(index.file_imports("deep/chain.rs").count(), 0);
    });
}

#[test]
fn every_documented_label_comment_form_is_scanned() {
    for &lang in LanguageId::ALL {
        let path = format!("probe.{}", lang.extensions()[0]);
        for form in lang.label_comment_forms() {
            let source = format!("{}\n", form.replace("<tag>", "probe_tag"));
            let tags: Vec<String> = extract_labels(Path::new(&path), &source)
                .into_iter()
                .map(|label| label.tag)
                .collect();
            assert_eq!(tags, vec!["probe_tag".to_owned()], "{lang}: `{form}`");
        }
    }
}

/// External specifiers an import reaches, each with its first forwarding hop.
type ExternalRoutes = Vec<(String, Option<(String, usize)>)>;

/// Each import's workspace files and external specifiers, with the first forwarding hop.
fn python_import_routes(
    index: &SymbolIndex,
    file: &str,
) -> Vec<(Vec<ResolvedImportTarget>, ExternalRoutes)> {
    index
        .file_imports(file)
        .map(|span| {
            let resolution = index.resolve_import(span);
            let external = resolution
                .external
                .iter()
                .map(|hit| (hit.import.specifier().to_owned(), hit.via_reexport.clone()))
                .collect();
            (resolution.files, external)
        })
        .collect()
}

#[test]
fn python_module_imports_reach_only_the_attributes_read_from_indexed_modules() {
    let repo = TestRepo::non_git();
    let caller = "pkg/app.py";
    repo.write("pkg/__init__.py", "")
        .write(
            "pkg/cli.py",
            "import platform\nfrom .helpers import shout\nfrom .noise import unused\ndef run(): pass\n",
        )
        .write("pkg/helpers.py", "def shout(): pass\n")
        .write("pkg/noise.py", "def unused(): pass\n")
        .write(
            caller,
            "from . import cli\nimport pkg.cli as tool\nimport pkg.cli\ncli.run()\ntool.shout()\npkg.cli.platform.system()\n",
        );
    let index = SymbolIndex::build(repo.root(), &[]);
    let direct = |file: &str| ResolvedImportTarget {
        file: file.into(),
        via_reexport: None,
    };
    let routes = python_import_routes(&index, caller);
    assert_eq!(routes.len(), 3);
    // `cli.run` is defined in `cli.py`, so `cli.py`'s own imports stay out of the importer's.
    assert_eq!(
        routes[0],
        (
            vec![direct("pkg/__init__.py"), direct("pkg/cli.py")],
            vec![]
        )
    );
    assert_eq!(
        routes[1],
        (
            vec![
                direct("pkg/cli.py"),
                ResolvedImportTarget {
                    file: "pkg/helpers.py".into(),
                    via_reexport: Some(("pkg/cli.py".into(), 2)),
                },
            ],
            vec![]
        )
    );
    assert_eq!(
        routes[2],
        (
            vec![direct("pkg/cli.py")],
            vec![("platform".into(), Some(("pkg/cli.py".into(), 1)))]
        )
    );
}

#[test]
fn python_monorepo_projects_resolve_their_own_packages_first() {
    let mut repo = TestRepo::new();
    let caller = "libs/a/src/alpha/cli.py";
    let manifest = "libs/a/pyproject.toml";
    repo.write(manifest, "[project]\nname = \"a\"\n")
        .write("libs/a/src/alpha/__init__.py", "def run(): pass\n")
        .write("libs/a/common/__init__.py", "def make(): pass\n")
        .write("libs/b/pyproject.toml", "[project]\nname = \"b\"\n")
        .write("libs/b/beta/__init__.py", "def go(): pass\n")
        .write("libs/b/ns/tool.py", "def use(): pass\n")
        .write("libs/b/common/__init__.py", "def make(): pass\n")
        .write("libs/c/pyproject.toml", "[project]\nname = \"c\"\n")
        .write("libs/c/common/__init__.py", "def make(): pass\n")
        .write(
            caller,
            "from alpha import run\nfrom common import make\nfrom beta import go\nfrom ns.tool import use\n",
        )
        .write("scripts/check.py", "from common import make\nfrom beta import go\n");
    let revision = repo.commit("Python projects");
    let ignore: [String; 0] = [];
    let live = SymbolIndex::build(repo.root(), &ignore);
    let expected = vec![
        vec!["libs/a/src/alpha/__init__.py".to_owned()],
        vec!["libs/a/common/__init__.py".to_owned()],
        vec!["libs/b/beta/__init__.py".to_owned()],
        vec!["libs/b/ns/tool.py".to_owned()],
    ];
    assert_eq!(resolved_imports(&live, caller), expected);
    // Three projects provide `common`, so a file outside all of them resolves to none.
    assert_eq!(
        resolved_imports(&live, "scripts/check.py"),
        vec![vec![], vec!["libs/b/beta/__init__.py".to_owned()]]
    );
    let at_revision = SymbolIndex::at_revision(repo.root(), &ignore, &revision).unwrap();
    assert_eq!(resolved_imports(&at_revision, caller), expected);

    // Without its manifest, `libs/a` is not a project: `alpha` is no longer found, and
    // `common` comes from neither of the two projects that still provide it.
    let mut incremental = live.clone();
    incremental.remove_file(manifest);
    std::fs::remove_file(repo.path(manifest)).unwrap();
    let rebuilt = SymbolIndex::build(repo.root(), &ignore);
    let without = vec![
        vec![],
        vec![],
        vec!["libs/b/beta/__init__.py".to_owned()],
        vec!["libs/b/ns/tool.py".to_owned()],
    ];
    assert_eq!(resolved_imports(&rebuilt, caller), without);
    assert_eq!(resolved_imports(&incremental, caller), without);
    assert!(!live.has_same_python_projects(&rebuilt));
    assert!(incremental.has_same_python_projects(&rebuilt));
}

#[test]
fn python_overloads_accessors_and_branch_definitions_are_one_symbol() {
    let source = |setter_body: &str| {
        format!(
            "import sys\nfrom typing import overload\n\n\
             class App:\n    @overload\n    def template_filter(self, name: int) -> int: ...\n    \
             @overload\n    def template_filter(self, name: str) -> str: ...\n    \
             def template_filter(self, name=None):\n        return name\n\n    \
             @property\n    def size(self) -> int:\n        return 1\n\n    \
             @size.setter\n    def size(self, value: int) -> None:\n        {setter_body}\n\n\
             if sys.version_info >= (3, 11):\n    def now():\n        return 1\nelse:\n    \
             def now():\n        return 2\n\n\
             try:\n    from fast import parse\nexcept ImportError:\n    def parse(text):\n        \
             return text\n\n\
             def later():\n    pass\n\ndef later():\n    return 1\n"
        )
    };
    let path = Path::new("pkg/app.py");
    let spans = PythonLang.extract_symbols(path, &source("pass"));
    let decls = |qualified: &str| -> Vec<&SymbolSpan> {
        spans
            .iter()
            .filter(|span| span.qualified == qualified && !span.is_import())
            .collect()
    };
    let [filter] = decls("App::template_filter")[..] else {
        panic!("{spans:?}")
    };
    assert_eq!((filter.start_line(), filter.end_line()), (6, 10));
    assert_eq!(
        filter.signature(),
        Some("def template_filter(self, name=None)")
    );
    let [size] = decls("App::size")[..] else {
        panic!("{spans:?}")
    };
    assert_eq!((size.start_line(), size.end_line()), (13, 18));
    assert_eq!(size.signature(), Some("def size(self) -> int"));
    let [now] = decls("now")[..] else {
        panic!("{spans:?}")
    };
    assert_eq!((now.start_line(), now.end_line()), (21, 25));
    assert_eq!(decls("parse").len(), 1);
    // Two plain definitions of one name are not variants of each other.
    assert_eq!(decls("later").len(), 2);

    let edited = PythonLang.extract_symbols(path, &source("return None"));
    let edited_size = edited
        .iter()
        .find(|span| span.qualified == "App::size")
        .unwrap();
    assert_ne!(edited_size.body_hash(), size.body_hash());
}

#[test]
fn python_nested_classes_qualify_through_their_enclosing_classes() {
    let spans = PythonLang.extract_symbols(
        Path::new("pkg/models.py"),
        "class Model:\n    class Meta:\n        ordering = ['id']\n\n        def label(self):\n            \
         return 'x'\n\n    class _Private:\n        def run(self):\n            pass\n\n\
         def factory():\n    class Local:\n        pass\n    return Local\n",
    );
    assert_decls(
        &spans,
        "+Class:Model +Class:Model::Meta +Method:Model::Meta::label \
         -Class:Model::_Private -Method:Model::_Private::run +Function:factory !Local",
    );
}

#[test]
fn python_tests_are_test_functions_and_methods_of_test_classes() {
    let is_test = |spans: &[SymbolSpan], qualified: &str| {
        spans
            .iter()
            .find(|span| span.qualified == qualified)
            .unwrap_or_else(|| panic!("missing {qualified} in {spans:?}"))
            .is_test()
    };
    let production = PythonLang.extract_symbols(
        Path::new("pkg/app.py"),
        "import unittest\n\nclass Flask:\n    def test_client(self):\n        pass\n\n\
         class VectorStoreIntegrationTests:\n    def test_add(self):\n        pass\n\n\
         class Checks(unittest.TestCase):\n    def test_parse(self):\n        pass\n\n\
         def test_override():\n    pass\n",
    );
    assert!(!is_test(&production, "Flask::test_client"));
    assert!(is_test(
        &production,
        "VectorStoreIntegrationTests::test_add"
    ));
    assert!(is_test(&production, "Checks::test_parse"));
    assert!(is_test(&production, "test_override"));
    assert_decls(&production, "+Method:Flask::test_client");

    let fixtures = PythonLang.extract_symbols(
        Path::new("tests/conftest.py"),
        "import pytest\n\n@pytest.fixture\ndef app():\n    return 1\n\ndef test_ok(app):\n    pass\n",
    );
    assert!(!is_test(&fixtures, "app"));
    assert!(is_test(&fixtures, "test_ok"));
}

#[test]
fn python_enum_and_protocol_classes_declare_enums_and_interfaces() {
    let spans = PythonLang.extract_symbols(
        Path::new("pkg/kinds.py"),
        "import enum\nimport typing as t\nfrom dataclasses import dataclass\n\n\
         class Color(enum.Enum):\n    RED = 1\n\n\
         class Level(int, enum.IntEnum):\n    LOW = 1\n\n\
         class Reader(t.Protocol[T]):\n    def read(self) -> bytes: ...\n\n\
         class Plain(metaclass=Meta):\n    pass\n\n\
         @dataclass\nclass Point:\n    x: int\n",
    );
    assert_decls(
        &spans,
        "+Enum:Color +Enum:Level +Interface:Reader +Method:Reader::read +Class:Plain +Class:Point",
    );
}

#[test]
fn go_declarations_are_named_through_their_package_after_their_file() {
    let index = index_with(&[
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
    let files = |index: &SymbolIndex, anchor: &str| -> Vec<String> {
        index
            .resolve(anchor)
            .map(|span| span.file.as_str().to_owned())
            .collect()
    };
    assert_eq!(files(&index, "gin.Context"), ["context.go"]);
    assert_eq!(files(&index, "gin::Context::JSON"), ["context.go"]);
    assert_eq!(files(&index, "render.JSON"), ["render/json.go"]);
    assert_eq!(files(&index, "api.Client"), ["api/v2/client.go"]);
    assert_eq!(files(&index, "v2::Client"), ["api/v2/client.go"]);
    // `binding.go` is also `binding::Binding` through its file name, which wins.
    assert_eq!(files(&index, "binding.Binding"), ["binding/binding.go"]);
    assert_eq!(
        files(&index, "binding_nomsgpack::Binding"),
        ["binding/binding_nomsgpack.go"]
    );
    // Lock keys stay the file names.
    let context = index.resolve("gin.Context").next().unwrap();
    assert_eq!(context.canonical_name(), "context::Context");

    // A name through a file wins over the same name through another package.
    let shadowed = index_with(&[
        ("render/json.go", "package render\n\ntype JSON struct{}\n"),
        ("api/render.go", "package api\n\ntype JSON struct{}\n"),
    ]);
    assert_eq!(files(&shadowed, "render::JSON"), ["api/render.go"]);
    assert_eq!(files(&shadowed, "render::json::JSON"), ["render/json.go"]);
}

#[test]
fn go_workspace_modules_resolve_each_others_packages() {
    let repo = TestRepo::non_git();
    let caller = "app/main.go";
    let caller_source = "package main\nimport \"example.com/lib/util\"\n";
    repo.write(
        "go.work",
        "go 1.22\n\nuse (\n\t./app\n\t\"./lib\" // shared code\n)\n",
    )
    .write(
        "app/go.mod",
        "module example.com/app\n\nrequire example.com/lib v1.0.0\n",
    )
    .write(caller, caller_source)
    .write("lib/go.mod", "module example.com/lib\n")
    .write("lib/util/util.go", "package util\n")
    .write("tool/go.mod", "module example.com/tool\n")
    .write("tool/main.go", caller_source);
    let index = SymbolIndex::build(repo.root(), &[]);
    assert_eq!(
        resolved_imports(&index, caller),
        vec![vec!["lib/util/util.go".to_owned()]]
    );
    // `tool` is not in the workspace, so the import stays external there.
    assert_eq!(
        resolved_imports(&index, "tool/main.go"),
        vec![Vec::<String>::new()]
    );

    let mut incremental = index.clone();
    incremental.remove_file("go.work");
    std::fs::remove_file(repo.path("go.work")).unwrap();
    let rebuilt = SymbolIndex::build(repo.root(), &[]);
    for index in [&incremental, &rebuilt] {
        assert_eq!(resolved_imports(index, caller), vec![Vec::<String>::new()]);
    }
    assert!(incremental.has_same_go_modules(&rebuilt));
    assert!(!index.has_same_go_modules(&rebuilt));
}

#[test]
fn go_subtests_with_literal_names_are_nested_test_symbols() {
    let spans = extract_symbols(
        Path::new("context_test.go"),
        "package gin\n\nimport \"testing\"\n\nfunc TestContextFile(t *testing.T) {\n\
         \tt.Run(\"serve existing file\", func(t *testing.T) {\n\
         \t\tt.Run(`HEAD  request`, func(t *testing.T) {})\n\t})\n\
         \tfor _, tc := range cases {\n\t\tt.Run(tc.name, func(t *testing.T) {})\n\t}\n}\n\n\
         func helper(t *testing.T) {\n\tt.Run(\"not a test\", func(t *testing.T) {})\n}\n",
    );
    let tests: Vec<&str> = spans
        .iter()
        .filter(|span| span.is_test())
        .map(|span| span.qualified.as_str())
        .collect();
    assert_eq!(
        tests,
        [
            "TestContextFile",
            "TestContextFile::serve_existing_file",
            "TestContextFile::serve_existing_file::HEAD__request",
        ]
    );
}

/// Each import's workspace files with the names it reads from each, in import order. A file
/// without names can supply any name.
fn import_names(index: &SymbolIndex, file: &str) -> Vec<BTreeMap<String, Option<Vec<String>>>> {
    index
        .file_imports(file)
        .map(|span| {
            let resolution = index.resolve_import(span);
            resolution
                .files
                .iter()
                .map(|target| {
                    let names = resolution
                        .names
                        .get(&target.file)
                        .map(|names| names.iter().cloned().collect());
                    (target.file.clone(), names)
                })
                .collect()
        })
        .collect()
}

fn names(list: &[&str]) -> Option<Vec<String>> {
    Some(list.iter().map(|name| (*name).to_owned()).collect())
}

#[test]
fn go_imports_read_the_exported_names_selected_through_their_package_name() {
    let repo = TestRepo::non_git();
    repo.write("go.mod", "module example.com/app\n")
        .write(
            "store/store.go",
            "package store\n\nfunc Get() {}\n\ntype Client struct{}\n\nfunc (c *Client) Get() {}\n\nfunc unexported() {}\n",
        )
        .write("client/v3/client.go", "package clientv3\n\nfunc New() {}\n")
        .write(
            "client/v3/build.go",
            "//go:build ignore\n\npackage main\n\nfunc main() {}\n",
        )
        .write(
            "api/api.go",
            "package api\n\nimport (\n\t\"example.com/app/client/v3\"\n\t\"example.com/app/store\"\n)\n\nvar shared store.Client\n\nfunc Serve(c *store.Client) {\n\tstore.Get()\n\tclientv3.New()\n\t_ = store.Client{}\n}\n",
        )
        .write(
            "api/alias.go",
            "package api\n\nimport s \"example.com/app/store\"\n\nfunc Alias() { s.Get() }\n",
        )
        .write(
            "api/dot.go",
            "package api\n\nimport . \"example.com/app/store\"\n\nfunc Dot() { Get() }\n",
        )
        .write(
            "api/blank.go",
            "package api\n\nimport _ \"example.com/app/store\"\n",
        );
    let index = SymbolIndex::build(repo.root(), &[]);
    let store = "store/store.go".to_owned();

    // A package used only as a type is read, and the package clause, not the path's last
    // element, names an unaliased import, even beside a build-ignored `package main` file.
    assert_eq!(
        import_names(&index, "api/api.go"),
        vec![
            BTreeMap::from([
                ("client/v3/build.go".to_owned(), names(&["New"])),
                ("client/v3/client.go".to_owned(), names(&["New"])),
            ]),
            BTreeMap::from([(store.clone(), names(&["Client", "Get"]))]),
        ]
    );
    assert_eq!(
        import_names(&index, "api/alias.go"),
        vec![BTreeMap::from([(store.clone(), names(&["Get"]))])]
    );
    assert_eq!(
        import_names(&index, "api/dot.go"),
        vec![BTreeMap::from([(store.clone(), None)])],
        "a dot import can read any exported name"
    );
    assert_eq!(
        import_names(&index, "api/blank.go"),
        vec![BTreeMap::from([(store, names(&[]))])],
        "a blank import reads no name"
    );
}

#[test]
fn python_imports_read_the_names_they_reach_through_reexports_and_submodules() {
    let repo = TestRepo::non_git();
    repo.write("pkg/__init__.py", "from ._impl import Widget as Gadget\n")
        .write("pkg/_impl.py", "class Widget:\n    pass\n")
        .write("pkg/sub.py", "class Foo:\n    pass\n\ndef helper():\n    pass\n")
        .write(
            "pkg/conf.py",
            "class Config:\n    def load(self):\n        pass\n\ndef load():\n    pass\n",
        )
        .write("pkg/whole.py", "def anything():\n    pass\n")
        .write(
            "app.py",
            "from pkg import Gadget\nfrom pkg import sub\nfrom pkg.conf import Config\nimport pkg.whole as whole\n\ndef run():\n    sub.Foo()\n    Config.load()\n    print(whole)\n    return Gadget()\n",
        );
    let index = SymbolIndex::build(repo.root(), &[]);
    let routes = import_names(&index, "app.py");
    // A renamed re-export reads the definition's own name where it is defined.
    assert_eq!(routes[0].get("pkg/_impl.py"), Some(&names(&["Widget"])));
    assert_eq!(routes[0].get("pkg/__init__.py"), Some(&names(&["Gadget"])));
    // A submodule bound by `from pkg import sub` reads the attributes taken from it.
    assert_eq!(routes[1].get("pkg/sub.py"), Some(&names(&["Foo"])));
    // An attribute of an imported class is not a module-level name.
    assert_eq!(
        routes[2],
        BTreeMap::from([("pkg/conf.py".to_owned(), names(&["Config"]))])
    );
    // A module object used whole can supply any name.
    assert_eq!(routes[3].get("pkg/whole.py"), Some(&None));
}
