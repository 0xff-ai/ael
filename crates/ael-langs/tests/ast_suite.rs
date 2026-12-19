pub mod support;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::{AnchorTarget, RepoPath, SymbolKind as K, SymbolSpan, TypeOnlyOrigin};
use ael_langs::SymbolIndex;
use rstest::rstest;
use support::TestRepo;

/// Verify declarations via compact whitespace-separated specs:
/// `+Kind:Qual` (public), `-Kind:Qual` (private), `Kind:Qual` (any visibility), `!name` (absent).
fn assert_decls(syms: &[SymbolSpan], spec: &str) {
    for token in spec.split_whitespace() {
        if let Some(absent) = token.strip_prefix('!') {
            assert!(!syms.iter().any(|s| s.name == absent), "{token}: {syms:?}");
            continue;
        }
        let public = match token.as_bytes()[0] {
            b'+' => Some(true),
            b'-' => Some(false),
            _ => None,
        };
        let spec = token.trim_start_matches(['+', '-']);
        let (kind, name) = spec.split_once(':').unwrap();
        let found = syms.iter().any(|s| {
            s.qualified == name
                && format!("{:?}", s.kind()) == kind
                && public.is_none_or(|p| s.is_public() == p)
        });
        assert!(found, "missing {token} in {syms:?}");
    }
}

fn find_sym<'a>(syms: &'a [SymbolSpan], kind: K, name: &str) -> &'a SymbolSpan {
    syms.iter()
        .find(|s| s.kind() == kind && s.name == name)
        .unwrap_or_else(|| panic!("missing ({kind:?}, {name}) in {syms:?}"))
}

macro_rules! pairs {
    ($($key:expr => $value:expr),+ $(,)?) => {
        &[$(($key, $value)),+]
    };
}

fn index_with(files: &[(&str, &str)]) -> SymbolIndex {
    let mut index = ael_langs::builtins().new_index();
    for &(path, src) in files {
        index.insert(path, src);
    }
    index
}

/// Same as [`index_with`], but materialized in a temp repo so `SymbolIndex::build` sees real
/// mtimes/git state and can apply `ignored` barrel patterns.
fn repo_index(files: &[(&str, &str)], ignored: &[&str]) -> SymbolIndex {
    let repo = fixture_repo(files);
    let ignored: Vec<String> = ignored.iter().map(|path| (*path).to_string()).collect();
    ael_langs::builtins().build_index(repo.root(), &ignored)
}

fn resolved_imports(index: &SymbolIndex, file: &str) -> Vec<Vec<String>> {
    index
        .file_imports(file)
        .map(|imp| index.resolve_import_targets(imp))
        .collect()
}

fn assert_external(index: &SymbolIndex, span: &SymbolSpan, specifier: &str) {
    let resolution = index.resolve_import(span);
    assert!(resolution.files.is_empty(), "{span:?}");
    assert_eq!(resolution.external.len(), 1, "{span:?}");
    let import = &resolution.external[0].import;
    assert_eq!(import.specifier(), specifier);
    assert!(import.matches_declared(&span.qualified));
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

fn words(spec: &str) -> Vec<String> {
    spec.split_whitespace().map(str::to_string).collect()
}

/// `|` separates imports, whitespace the resolved target files of one import.
fn import_spec(spec: &str) -> Vec<Vec<String>> {
    spec.split('|').map(words).collect()
}

/// Compare the resolved target files of every import in `file` against an [`import_spec`].
fn assert_imports(index: &SymbolIndex, file: &str, spec: &str) {
    assert_eq!(resolved_imports(index, file), import_spec(spec), "{file}");
}

/// One resolved import target: file plus the first re-export hop it crossed.
type DetailedTarget = (String, Option<(String, usize)>);

/// Compact expectation spec for `resolve_import_targets_detailed`: `|` imports, `file@barrel:line` hops.
fn parse_target_spec(spec: &str) -> Vec<Vec<DetailedTarget>> {
    let target = |token: &str| {
        let Some((file, hop)) = token.split_once('@') else {
            return (token.to_owned(), None);
        };
        let (barrel, line) = hop.rsplit_once(':').unwrap();
        (
            file.to_owned(),
            Some((barrel.to_owned(), line.parse().unwrap())),
        )
    };
    let imports = spec.split('|');
    imports
        .map(|s| s.split_whitespace().map(target).collect())
        .collect()
}

fn detailed_targets(index: &SymbolIndex, file: &str) -> Vec<Vec<DetailedTarget>> {
    let targets = |span| {
        let hits = index.resolve_import(span).files;
        hits.into_iter()
            .map(|t| (t.file, t.via_reexport.map(|h| (h.file, h.line))))
            .collect()
    };
    index.file_imports(file).map(targets).collect()
}

/// Compare the detailed resolution of every import in `file`; targets of one import are unordered.
fn assert_detailed_imports(index: &SymbolIndex, file: &str, spec: &str) {
    let mut got = detailed_targets(index, file);
    let mut want = parse_target_spec(spec);
    for targets in got.iter_mut().chain(want.iter_mut()) {
        targets.sort();
    }
    assert_eq!(got, want, "{file}");
}

/// Index one consumer file plus `files`, treating `ignored` files as verification-only barrels.
fn consumer_index(
    consumer: (&str, &str),
    files: &[(&str, &str)],
    ignored: &[(&str, &str)],
) -> SymbolIndex {
    let mut all = vec![consumer];
    all.extend_from_slice(files);
    let mut index = index_with(&all);
    for &(file, source) in ignored {
        index.insert_verification_only(file, source);
    }
    index
}

/// Materialize files for tests that exercise checkout discovery.
fn fixture_repo(files: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::non_git();
    for (path, source) in files {
        repo.write(path, source);
    }
    repo
}

/// Rust `module_path` derivation and declaration headers collapsed to their one-line form.
#[test]
fn derives_rust_module_paths_and_normalizes_declaration_headers() {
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
        let span = (root.kind(), root.start_line(), root.end_line());
        assert_eq!(span, (K::Module, 1, 1));
        let nested = format!("{module}::nested::local");
        let hit = index.resolve(&nested).next().unwrap();
        assert_eq!(hit.canonical_name(), nested);
        assert_eq!(index.resolve("local").count(), 1);
    }
    let normalized =
        ael_langs::builtins().extract_symbols(Path::new("./src/lib.rs"), "pub fn init() {}\n");
    assert_eq!(normalized[0].module_path, "crate");
    assert_eq!(normalized[0].file.as_str(), "src/lib.rs");
    let source = "use crate::x;\npub struct Api<T> { value: T }\nimpl<T> Api<T> {\n    pub fn run(\n        &self, n: [u8; 2]\n    ) -> u8 { n[0] }\n}";
    let syms = ael_langs::builtins().extract_symbols(Path::new("api.rs"), source);
    let headers: Vec<_> = syms.iter().map(SymbolSpan::signature).collect();
    let expected = [
        None,
        None,
        Some("pub struct Api<T>"),
        Some("pub fn run(&self, n: [u8; 2]) -> u8"),
    ];
    assert_eq!(headers, expected);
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
    let syms = ael_langs::builtins().extract_symbols(Path::new("src/db.rs"), src);
    assert_decls(
        &syms,
        "+Struct:Database +Enum:Mode +Trait:Storage Method:Storage::sync +TypeAlias:PageId \
         +Const:MAX_PAGES +Const:Database::VERSION +Static:ENGINE_STATE \
         Method:Database::open Method:Database::compact Method:Database::drop \
         +Function:helper Function:test_smoke !LOCAL_ONLY !inner_local",
    );
    assert!(!find_sym(&syms, K::Function, "helper").is_test());
    assert!(find_sym(&syms, K::Function, "test_smoke").is_test());

    let imports = syms.iter().filter(|s| s.is_import());
    let expected = [
        "crate::error::LockResultExt",
        "crate::tree_store::page_store::header",
        "crate::tree_store::page_store::page_manager",
    ];
    let names = imports.map(|s| {
        assert_eq!(s.import_ref().unwrap().language_id().as_str(), "rust");
        s.qualified.as_str()
    });
    assert!(names.eq(expected));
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
    let index = index_with(pairs![
        "include/aof.h" => header,
        "include/storage/wal.h" => "",
    ]);
    let h_syms = index.file("include/aof.h");
    let module = &h_syms[0];
    assert_eq!(module.kind(), K::Module);
    assert_eq!(module.module_path, "include::aof");
    let types: Vec<_> = h_syms.iter().filter(|s| s.kind().is_type()).collect();
    assert_eq!(types.iter().filter(|s| s.name == "AofEntry").count(), 1);
    assert!(types.iter().all(|t| t.is_public()));
    assert_decls(
        h_syms,
        // Include guard `#define AOF_H` has no value and is excluded; `#define AOF_MAX_BATCH 128` is Const.
        "+Struct:AofEntry +TypeAlias:AofHandle +Enum:AofMode +Struct:AofValue \
         Const:AOF_MAX_BATCH Const:AOF_VERSION Static:aof_global_fd \
         +Function:aof_open -Function:aof_is_open Function:aof_callback !AOF_H",
    );
    let open = find_sym(h_syms, K::Function, "aof_open");
    assert_eq!(open.signature(), Some("int aof_open(const char *path)"));

    let mut imports = index.file_imports("include/aof.h");
    let system = imports.next().unwrap();
    assert_eq!(system.qualified, "<stdint.h>");
    assert_external(&index, system, "stdint.h");
    let local = imports.next().unwrap();
    assert_eq!(local.qualified, "storage/wal.h");
    let targets = index.resolve_import_targets(local);
    assert_eq!(targets, ["include/storage/wal.h"]);
    assert!(imports.next().is_none());

    let c_src = r#"
#include "include/aof.h"
struct InternalState { int x; };
static void helper(void) {}
int aof_append(int fd,
    const void *buf) { int local_var = 42; return local_var; }
void test_aof_roundtrip(void) {}
"#;
    let c_syms = ael_langs::builtins().extract_symbols(Path::new("src/aof.c"), c_src);
    assert_eq!(c_syms[0].module_path, "src::aof");
    assert_decls(
        &c_syms,
        "-Struct:InternalState -Function:helper +Function:aof_append Function:test_aof_roundtrip !local_var",
    );

    let append = find_sym(&c_syms, K::Function, "aof_append");
    assert!(!append.is_test());
    let signature = "int aof_append(int fd, const void *buf)";
    assert_eq!(append.signature(), Some(signature));
    assert!(find_sym(&c_syms, K::Function, "test_aof_roundtrip").is_test());
    let kv =
        ael_langs::builtins().extract_symbols(Path::new("kv.c"), "int main(void) { return 0; }");
    assert_eq!(kv[0].module_path, "kv");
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
        let index = index_with(&[(path, src)]);
        let syms = index.file(path);
        assert_decls(syms, spec);
        if path.ends_with(".go") {
            let package = "github.com/acme/app/pkg/wal";
            let wal = find_sym(syms, K::Import, package);
            assert_external(&index, wal, package);
            assert_eq!(wal.import_ref().unwrap().language_id().as_str(), "go");
        }
    }
}

#[rstest]
#[case("src/demo.rs",
    "\n// @ael-label top.rust:1\npub fn demo() {\n let s = \"// @ael-label not-a-comment\";\n \
     /* multi-line\n * @ael-label inner_rust-label\n */\n let _ = s;\n}",
    &[("top.rust:1",2),("inner_rust-label",6)])]
#[case("src/demo.c",
    "\n// @ael-label c.top\nint f(void) {\n const char *s = \"/* @ael-label fake */\";\n \
     /* @ael-label c.inner:2 */\n return s != 0;\n}", &[("c.top",2),("c.inner:2",5)])]
#[case("app/auth.py","# @ael-label py.auth\ns = '# @ael-label fake'\n",&[("py.auth",1)])]
#[case("src/app.ts","// @ael-label ts.boundary\nconst s = '// @ael-label fake';\n",&[("ts.boundary",1)])]
#[case("pkg/p.go","package p\n// @ael-label go.lock\nvar s = \"// @ael-label fake\"\n",&[("go.lock",2)])]
fn labels_ignore_strings(
    #[case] path: &str,
    #[case] src: &str,
    #[case] expected: &[(&str, usize)],
) {
    let labels = ael_langs::builtins().extract_labels(Path::new(path), src);
    assert_eq!(labels.len(), expected.len());
    for (label, &(tag, line)) in labels.iter().zip(expected) {
        assert!(label.scope_hash.is_some());
        assert_eq!(label.file, RepoPath::new(path));
        assert_eq!((label.tag.as_str(), label.line), (tag, line));
    }
}

#[rstest]
#[case("src/batch.rs", "pub fn commit(skip: bool) { BODY }\npub fn other() -> i32 { 1 }",
    ("write_wal();", "// harmless comment", "if !skip { BODY }"))]
#[case("src/batch.c", "void commit(int skip) { BODY }\nint other(void) { return 1; }",
    ("write_wal();", "/* comment */", "if (!skip) { BODY }"))]
#[case("src/batch.ts", "export function commit(skip: boolean) { BODY }\nexport function other() { return 1; }",
    ("writeWal();", "/* note */", "if (!skip) { BODY }"))]
#[case("pkg/batch.go", "package p\nfunc commit(skip bool) { BODY }\nfunc other() int { return 1 }",
    ("writeWal()", "// harmless", "if !skip { BODY }"))]
#[case("app/batch.py", "def commit(skip):\n    BODY\ndef other():\n    return 1",
    ("write_wal()", "# harmless", "if not skip:\n        BODY"))]
fn label_scope_hash(#[case] path: &str, #[case] template: &str, #[case] edits: (&str, &str, &str)) {
    let (call, comment, guard) = edits;
    let prefix = if path.ends_with(".py") { "#" } else { "//" };
    let label = format!("{prefix} @ael-label guard");
    let body = format!("{label}\n    {call}\n");
    let fmt = format!("{label}\n    {comment}\n    {}\n", call.replace(';', " ;"));
    let guarded = guard.replace("BODY", &body.replace("\n    ", "\n        "));
    let hash = |src: String| {
        ael_langs::builtins()
            .extract_labels(Path::new(path), &src)
            .remove(0)
            .scope_hash
    };
    let base = hash(template.replace("BODY", &body));
    assert_blake3_hex(base.as_deref());
    assert_eq!(base, hash(template.replace("BODY", &fmt).replace('1', "2")));
    assert_ne!(base, hash(template.replace("BODY", &guarded)));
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

    let index = ael_langs::builtins().build_index(dir.root(), &["tests/**".to_string()]);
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
    let index = index_with(pairs![
        "index.ts" => "export function rootFn() {}\n",
        "shared/index.ts" => "export function sharedTs() {}\n",
        "shared/__init__.py" => "def shared_py(): pass\n",
        "shared.h" => "void shared_c(void);\n",
        "src/client.ts" => "import { sharedTs } from '../../shared';\nimport { rootFn } from '..';\nexport function c() { return [sharedTs, rootFn]; }\n",
        "src/client.py" => "from ...shared import shared_py\nfrom ..shared import shared_py as ok_py\ndef c(): return ok_py\n",
        "src/client.c" => "#include \"../../shared.h\"\n#include \"../shared.h\"\nvoid cc(void) {}\n",
    ]);

    assert_imports(&index, "src/client.ts", "|index.ts");
    assert_imports(&index, "src/client.c", "|shared.h");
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
    // An exact file wins over a directory index, with a .tsx index as fallback.
    let index = index_with(&[
        ("src/client/app.ts", "import '../api';\nimport '../api2';"),
        ("src/api.ts", ""),
        ("src/api/index.ts", ""),
        ("src/api2/index.tsx", ""),
    ]);
    assert_imports(
        &index,
        "src/client/app.ts",
        "src/api.ts | src/api2/index.tsx",
    );

    // A sibling wins over ambiguous suffixes. System headers stay external.
    let index = index_with(&[
        ("a/helper.h", ""),
        ("z/helper.h", ""),
        ("include/unique.h", ""),
        ("z/work.c", "#include \"helper.h\"\n"),
        (
            "x/work.c",
            "#include \"helper.h\"\n#include \"unique.h\"\n#include <stdint.h>\n",
        ),
    ]);
    assert_imports(&index, "z/work.c", "z/helper.h");
    assert_imports(&index, "x/work.c", "| include/unique.h |");
    assert_external(
        &index,
        index.file_imports("x/work.c").nth(2).unwrap(),
        "stdint.h",
    );

    // A package wins over a module, but two matching roots are ambiguous.
    let index = index_with(&[
        ("pkg.py", ""),
        ("pkg/__init__.py", ""),
        ("app/call.py", "import pkg"),
        ("r1/shared/__init__.py", ""),
        ("r2/shared/__init__.py", ""),
        ("consumer/main.py", "import shared"),
    ]);
    assert_imports(&index, "app/call.py", "pkg/__init__.py");
    assert_imports(&index, "consumer/main.py", "");

    // Crate, self and parent paths resolve locally. The standard library stays external.
    let index = index_with(&[
        ("src/lib.rs", ""),
        ("src/b.rs", ""),
        ("src/a/mod.rs", "use self::sub::Thing;"),
        (
            "src/a/sub.rs",
            "use crate::b::Item;\nuse super::super::b::Item;\nuse std::collections::BTreeMap;",
        ),
    ]);
    assert_imports(&index, "src/a/sub.rs", "src/b.rs | src/b.rs |");
    assert_imports(&index, "src/a/mod.rs", "src/a/sub.rs");

    // `use crate::ROOT_LIMIT` resolves to the defining file and to scoped Const anchors.
    let rs_index = index_with(&[
        ("src/lib.rs", "pub const ROOT_LIMIT: usize = 10;\n"),
        ("src/worker.rs", "use crate::ROOT_LIMIT;\npub fn run() {}\n"),
    ]);
    assert_imports(&rs_index, "src/worker.rs", "src/lib.rs");
    let owned = BTreeSet::from(["src/lib.rs".to_string()]);
    assert_eq!(rs_index.resolve_scoped(&owned, "ROOT_LIMIT").len(), 1);
    assert_eq!(
        rs_index
            .resolve_scoped(&owned, "src/lib.rs#ROOT_LIMIT")
            .len(),
        1
    );
}

#[test]
fn handles_barrel_reexports_go_blocks_py_relative_and_rust_inline_mod_imports() {
    let index = index_with(pairs![
        "src/index.ts" => "export { helper } from './helper';\n",
        "src/helper.ts" => "export function helper() {}\n",
        "src/user.ts" => "import { helper } from '.';\nexport const X = helper;\n",
        "pkg/cfg/cfg.go" => "package cfg\nconst (\n    A = 1\n    B = 2\n)\nvar (\n    State int\n    _ = 0\n)\n",
        "pkg/cfg/cfg_test.go" => "package cfg\nfunc TestCfg(t *int) {}\n",
        "pkg/__init__.py" => "def init_fn(): pass\n",
        "pkg/sibling.py" => "def sib(): pass\n",
        "pkg/mod.py" => "from . import sibling\nclass C:\n    @staticmethod\n    def make(): pass\n",
        "src/other.rs" => "pub struct Thing;\n",
        "src/host.rs" => "use crate::other::{self, Thing as T};\nmod nested {\n    use super::super::other::Thing;\n}\n",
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
    let index = index_with(pairs![
        "src/tx.rs" => "pub struct Tx;\n",
        "src/store.rs" => "pub struct Store;\n",
        "src/db.rs" => "use crate::store::Store;\npub fn open() {}\n#[cfg(test)]\nuse crate::tx::Tx as DirectTestImport;\n#[cfg(test)]\nmod tests {\n    use crate::tx::Tx;\n    #[test]\n    fn opens_with_tx() {}\n}\n",
    ]);

    let targets = resolved_imports(&index, "src/db.rs");
    assert!(
        targets
            .iter()
            .flatten()
            .map(String::as_str)
            .eq(["src/store.rs"])
    );
    let tests = index.file("src/db.rs").iter().filter(|s| s.is_test());
    let name = "crate::db::tests::opens_with_tx";
    assert!(tests.map(SymbolSpan::canonical_name).any(|s| s == name));
}

#[test]
fn ts_class_fields_getters_and_vitest_case_names() {
    let source = "export class Context {\n    bodyCache: Record<string, unknown> = {}\n    json = (data: unknown) => data\n    get res(): string { return \"\" }\n    set res(v: string) {}\n}\n";
    let syms = ael_langs::builtins().extract_symbols(Path::new("src/context.ts"), source);
    for qualified in ["Context::bodyCache", "Context::json"] {
        assert!(
            syms.iter()
                .any(|s| s.qualified == qualified && s.is_public())
        );
    }
    for qualified in ["Context::res", "Context::set_res"] {
        let count = syms.iter().filter(|s| s.qualified == qualified).count();
        assert_eq!(count, 1, "{qualified}");
    }
    let source = "describe('JWT middleware', () => {\n    it('rejects alg mismatch', () => {})\n    test('accepts valid HS256 token', () => {})\n})\n";
    let syms = ael_langs::builtins()
        .extract_symbols(Path::new("src/middleware/jwt/index.test.ts"), source);
    let names = [
        "jwt_middleware::rejects_alg_mismatch",
        "jwt_middleware::accepts_valid_hs256_token",
    ];
    for qualified in names {
        assert!(syms.iter().any(|s| s.is_test() && s.qualified == qualified));
    }
}

#[test]
fn c_distinguishes_prototypes_externs_and_forward_decls_from_definitions() {
    let header = "typedef struct redisServer redisServer;\nextern struct redisServer server;\nvoid setKey(int db, const char *key);\n";
    let source = "struct redisServer { int port; };\nstruct redisServer server;\nstatic void helper(void);\nstatic void helper(void) {}\nvoid setKey(int db, const char *key) { (void)db; (void)key; }\n";
    let header_syms = ael_langs::builtins().extract_symbols(Path::new("src/server.h"), header);
    let source_syms = ael_langs::builtins().extract_symbols(Path::new("src/db.c"), source);
    let defines = |syms: &[SymbolSpan], name: &str, expected: bool| {
        syms.iter()
            .any(|s| s.name == name && s.is_definition() == expected)
    };
    for name in ["redisServer", "server", "setKey"] {
        assert!(defines(&header_syms, name, false), "{name}");
        assert!(defines(&source_syms, name, true), "{name}");
    }
    let helper_syms: Vec<_> = source_syms.iter().filter(|s| s.name == "helper").collect();
    let helpers: Vec<_> = helper_syms.iter().map(|s| s.is_definition()).collect();
    assert_eq!(helpers, [false, true], "prototype then definition");
}

#[rstest]
#[case("src/lib.rs", "pub fn compute(x: i32) -> i32 {\n let y = x + 1;\n y * 2\n}",
    ("let y = x + 1;", "// leading\n let   y   =   x + 1 ;\n /* block */"))]
#[case("src/lib.c", "int compute(int x) {\n int y = x + 1;\n return y * 2;\n}",
    ("int y = x + 1;", "// note\n int   y = x + 1 ;\n /* block */"))]
#[case("src/lib.ts", "export function compute(x: number): number {\n const y = x + 1;\n return y * 2;\n}",
    ("const y = x + 1;", "// note\n const   y = x + 1 ;\n /* block */"))]
#[case("pkg/lib.go", "package p\nfunc compute(x int) int {\n y := x + 1\n return y * 2\n}",
    ("y := x + 1", "// note\n y := x + 1\n /* block */"))]
#[case("app/lib.py", "def compute(x):\n    y = x + 1\n    return y * 2\n",
    ("y = x + 1", "# note\n    y  =  x + 1"))]
fn body_hash_tracks_tokens(#[case] file: &str, #[case] base: &str, #[case] edit: (&str, &str)) {
    let (stmt, formatted) = edit;
    let hash = |src: &str| {
        let spans = ael_langs::builtins().extract_symbols(Path::new(file), src);
        let hit = spans.iter().find(|s| s.name == "compute").unwrap();
        hit.body_hash().map(str::to_owned)
    };
    let original = hash(base);
    assert_blake3_hex(original.as_deref());
    assert_eq!(original, hash(&base.replace(stmt, formatted)));
    assert_ne!(original, hash(&base.replace("x + 1", "x + 2")));
}

#[test]
fn cargo_workspace_crate_imports_stay_isolated_per_member() {
    let mut index = ael_langs::builtins().new_index();
    for (member, val) in [("a", 1), ("b", 2)] {
        let root = format!("crates/{member}/src");
        let lib = format!(
            "pub mod util; pub mod worker; pub const ROOT_ITEM: u32 = {val}; use crate::util;"
        );
        index.insert(&format!("{root}/lib.rs"), &lib);
        index.insert(&format!("{root}/util.rs"), "pub fn helper() {}");
        let worker = "use crate::util::helper; use crate::ROOT_ITEM; pub fn run() { helper(); let _ = ROOT_ITEM; }";
        index.insert(&format!("{root}/worker.rs"), worker);
    }
    for member in ["a", "b"] {
        let root = format!("crates/{member}/src");
        let util = format!("{root}/util.rs");
        let lib = format!("{root}/lib.rs");
        assert_eq!(
            index.file(&util)[0].module_path,
            format!("crates::{member}::src::util")
        );
        assert_imports(&index, &lib, &util);
        let worker = format!("{root}/worker.rs");
        assert_imports(&index, &worker, &format!("{util} | {lib}"));
    }
}

#[test]
fn cargo_workspace_cross_crate_imports_resolve_and_ignore_external_crates() {
    let index = index_with(pairs![
        "crates/ael-mcp/src/lib.rs" => "pub mod server;\npub use server::McpServer;\npub struct Config;\n",
        "crates/ael-mcp/src/server.rs" => "pub struct McpServer;\n",
        "crates/ael-model/src/lib.rs" => "pub mod graph;\npub use graph::Graph;\n",
        "crates/ael-model/src/graph.rs" => "pub struct Graph;\n",
        "crates/ael_engine/src/lib.rs" => "pub struct Engine;\n",
        "packages/foo-bar/src/lib.rs" => "pub mod util;\n",
        "packages/foo-bar/src/util.rs" => "pub fn helper() {}\n",
        "crates/ael-cli/src/main.rs" => "use ael_mcp::server::McpServer;\n\
             use ael_mcp::McpServer as ReexportedServer;\n\
             use ael_mcp;\n\
             use ::ael_model::Graph;\n\
             use ::ael_model::graph::Graph as DirectGraph;\n\
             use ::ael_engine::Engine;\n\
             use ::ael_mcp::{server::McpServer as GroupedServer, Config};\n\
             use foo_bar::util::helper;\n\
             use serde::Serialize;\n\
             use std::collections::BTreeMap;\n\
             fn main() {}\n",
    ]);

    // `ael-mcp` is reached as `ael_mcp`; third-party crates stay external.
    assert_imports(
        &index,
        "crates/ael-cli/src/main.rs",
        "crates/ael-mcp/src/server.rs \
         | crates/ael-mcp/src/lib.rs crates/ael-mcp/src/server.rs \
         | crates/ael-mcp/src/lib.rs \
         | crates/ael-model/src/graph.rs crates/ael-model/src/lib.rs \
         | crates/ael-model/src/graph.rs | crates/ael_engine/src/lib.rs \
         | crates/ael-mcp/src/server.rs | crates/ael-mcp/src/lib.rs \
         | packages/foo-bar/src/util.rs | |",
    );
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
        assert_imports(&index, &main, "");
    }
}

#[test]
fn cfg_test_visibility_ts_test_literals_multi_declarators_and_go_signatures() {
    // Rust items under `#[cfg(test)]` are non-public so test helpers cannot inflate coverage.
    let source = "pub fn real_api() {}\n#[cfg(test)]\npub fn direct_test_helper() {}\n#[cfg(test)]\npub mod test_helpers {\n    pub struct FakeClock;\n    impl FakeClock { pub fn now() -> u64 { 0 } }\n    pub fn make_fixture() {}\n}\n";
    let syms = ael_langs::builtins().extract_symbols(Path::new("src/lib.rs"), source);
    let names = "real_api direct_test_helper test_helpers FakeClock now make_fixture";
    for name in names.split_whitespace() {
        let public = name == "real_api";
        let sym = syms.iter().find(|s| s.name == name).expect(name);
        let state = (sym.is_public(), sym.is_public_declaration());
        assert_eq!(state, (public, public), "{name}");
    }

    // TypeScript test calls only count when the first argument is a string literal.
    let source = "const target = 42;\ntest(target, \"trailing string is not a test name\");\nit(123, \"also not a test name\");\nit(\"actual test case\", () => {});\n";
    let syms = ael_langs::builtins().extract_symbols(Path::new("tests/check.test.ts"), source);
    let tests = syms.iter().filter(|s| s.is_test());
    assert!(tests.map(|s| s.qualified.as_str()).eq(["actual_test_case"]));

    // Multi-declarator statements get one span and hash per declarator.
    let source =
        "export const alpha = () => 1,\n    beta = () => 2;\nexport const ONE = 1,\n    TWO = 2;\n";
    let syms = ael_langs::builtins().extract_symbols(Path::new("src/multi.ts"), source);
    for (first, second, line) in [("alpha", "beta", 1), ("ONE", "TWO", 3)] {
        let find = |name: &str| syms.iter().find(|s| s.name == name).unwrap();
        let (a, b) = (find(first), find(second));
        let spans = (a.start_line(), a.end_line(), b.start_line(), b.end_line());
        assert_eq!(spans, (line, line, line + 1, line + 1), "{first}/{second}");
        assert_ne!(a.body_hash(), b.body_hash(), "{first}/{second}");
    }

    // Go type signatures consistently exclude the `{`.
    let source = "package p\ntype Reader interface {\n    Read() error\n}\ntype EmptyIface interface{}\ntype Engine struct {\n    id int\n}\ntype EmptyStruct struct{}\ntype Alias = string\n";
    let syms = ael_langs::builtins().extract_symbols(Path::new("pkg/p.go"), source);
    let expected = [
        ("Reader", "type Reader interface"),
        ("EmptyIface", "type EmptyIface interface"),
        ("Engine", "type Engine struct"),
        ("EmptyStruct", "type EmptyStruct struct"),
        ("Alias", "type Alias = string"),
    ];
    for (name, signature) in expected {
        let sym = syms.iter().find(|s| s.name == name).unwrap();
        assert_eq!(sym.signature(), Some(signature), "{name}");
    }
}

#[test]
fn anchor_suffix_and_dot_alias_matrix() {
    for (anchor, file, name) in [
        ("a/api.ts#R.dispatch", "a/api.ts", "R.dispatch"),
        ("./a/t.py#test_login", "a/t.py", "test_login"),
    ] {
        assert_eq!(
            AnchorTarget::parse(anchor),
            AnchorTarget::FileScoped { file, name }
        );
    }
    let files = pairs![
        "app/auth.py" => "class Service:\n def verify(self): pass\n def handle(self): pass",
        "internal/pkg.go" => "package pkg\ntype Server struct{}\nfunc Handle() {}\nfunc (s *Server) Handle() {}\nfunc (s *Server) Serve() {}",
        "src/api.ts" => "export class Router { dispatch(): void {} }",
        "src/c_mod.c" => "int c_func(void) { return 0; }",
        "src/crate_mod.rs" => "pub fn foo() {} pub struct Service; impl Service { pub fn handle(&self) {} }",
        "src/storage/pager.rs" => "pub fn flush() {} pub struct Pager; impl Pager { pub fn flush_page(&self) {} }",
        "src/storage/wal.rs" => "pub fn flush() {} pub struct Wal; impl Wal { pub fn append(&mut self) {} }",
        "tests/test_auth.py" => "def test_helper(): pass",
    ];
    let i = index_with(files);
    let owned = files.map(|(file, _)| file.to_owned()).into();
    let pager = "crate::storage::pager::flush";
    let wal = "crate::storage::wal::flush";
    let append = "crate::storage::wal::Wal::append";
    let dispatch = "src::api::Router::dispatch";
    let handle = "app::auth::Service::handle";
    let aliases = pairs![
        "flush" => "crate::storage::pager::flush crate::storage::wal::flush",
        "pager::flush" => pager,
        "wal::flush" => wal,
        "Wal::append wal::Wal::append" => append,
        "Server.Serve" => "internal::pkg::Server::Serve",
        "pkg.Handle pkg::Handle" => "internal::pkg::Handle",
        "Server.Handle internal/pkg.go#Server.Handle" => "internal::pkg::Server::Handle",
        "auth.Service.verify auth::Service::verify app/auth.py#Service.verify" => "app::auth::Service::verify",
        "tests.test_auth" => "tests::test_auth",
        "api.Router.dispatch api::Router::dispatch ./src/api.ts#Router.dispatch" => dispatch,
        "crate_mod::foo" => "crate::crate_mod::foo",
        "c_mod::c_func" => "src::c_mod::c_func",
        "Service::handle" => "app::auth::Service::handle crate::crate_mod::Service::handle",
        "Service.handle" => handle,
        "append flush_page crate_mod.foo src/crate_mod.rs#crate_mod.foo c_mod.c_func" => "",
        "al::flush kg.Handle pkg..Handle pkg.Handle." => "",
    ];
    for &(aliases, canonical) in aliases {
        let want = words(canonical);
        for name in aliases.split_whitespace() {
            assert_eq!(canonicals(&i.resolve_scoped(&owned, name)), want, "{name}");
            if !name.contains('#') {
                let hits = i.resolve(name).collect::<Vec<_>>();
                assert_eq!(canonicals(&hits), want, "{name}");
                let empty = i.resolve_scoped(&BTreeSet::new(), name);
                assert_eq!(canonicals(&empty), want, "{name}");
            }
        }
    }
    for (file, name, want) in [
        ("src/api.ts", "Router.dispatch", dispatch),
        ("src/crate_mod.rs", "Service.handle", ""),
    ] {
        assert_eq!(
            canonicals(&i.resolve_scoped_in(&owned, Some(file), name)),
            words(want)
        );
    }
    // Methods never expose the bare method name as a suffix.
    for (alias, canonical, shortest) in [
        ("pager::flush", pager, "flush"),
        ("wal::Wal::append", append, "Wal::append"),
        ("api.Router.dispatch", dispatch, "Router::dispatch"),
    ] {
        let mut suffixes = vec![canonical];
        while suffixes.last() != Some(&shortest) {
            suffixes.push(suffixes.last().unwrap().split_once("::").unwrap().1);
        }
        suffixes.reverse();
        assert_eq!(i.resolve(alias).next().unwrap().anchor_suffixes(), suffixes);
    }
}

#[test]
fn verification_target_anchor_matrix() {
    let py = "tests/test_auth.py";
    let ts = "tests/auth.test.ts";
    let go = "pkg/server_test.go";
    let rust = "tests/test_mod.rs";
    let wal = "tests/wal.rs";
    let mut i = ael_langs::builtins().new_index();
    i.insert_verification_only(
        py,
        "def test_login(): pass\nclass AuthTestCase:\n def test_token_expiry(self): pass",
    );
    i.insert_verification_only(
        ts,
        "export class AuthSuite { test_rejects_expired(): void {} }",
    );
    i.insert_verification_only(go, "package pkg\nfunc TestServerHandle() {}");
    i.insert_verification_only(rust, "#[test]\nfn test_rs() {}");
    i.insert_verification_only(wal, "#[test]\nfn test_wal() {}");
    let hits = pairs![
        (py,"tests::test_auth::test_login") => ("test_login","test_auth.test_login test_auth::test_login"),
        (py,"tests::test_auth::AuthTestCase::test_token_expiry") =>
            ("AuthTestCase.test_token_expiry","test_auth.AuthTestCase.test_token_expiry"),
        (ts,"tests::auth.test::AuthSuite::test_rejects_expired") =>
            ("AuthSuite.test_rejects_expired","auth.test.AuthSuite.test_rejects_expired auth.test::AuthSuite::test_rejects_expired"),
        (go,"pkg::server_test::TestServerHandle") => ("","pkg.server_test.TestServerHandle"),
        (rust,"tests::test_mod::test_rs") => ("","test_mod::test_rs"),
        (wal,"tests::wal::test_wal") => ("","wal::test_wal"),
    ];
    for &((file, canonical), (local, aliases)) in hits {
        for (scope, names) in [(Some(file), local), (None, aliases)] {
            for name in names.split_whitespace() {
                let hits = i.resolve_verification_target_in(scope, name);
                assert_eq!(hits.len(), 1, "{name}");
                assert_eq!(hits[0].file.as_str(), file);
                assert_eq!(hits[0].canonical_name(), canonical);
            }
        }
    }
    for (scope, name) in [
        (None, "test.AuthSuite.test_rejects_expired"),
        (None, "test_mod.test_rs"),
        (Some(rust), "test_mod.test_rs"),
        (None, "al::test_wal"),
    ] {
        assert!(i.resolve_verification_target_in(scope, name).is_empty());
    }
}

#[rstest]
#[case::receiver("WriteBatch::commit", "pub fn commit(ARGS) -> u8 { 0 }",
    ("mut self", "self"), true, Some("pub fn commit(self) -> u8"))]
#[case::boxed("WriteBatch::commit", "pub fn commit(ARGS) {}",
    ("mut self: Box<Self>", "self: Box<Self>"), true, None)]
#[case::bindings("apply", "pub fn apply(ARGS) {}",
    ("mut count: usize, (mut a, mut b): (i32, i32), mut buf: &mut [u8], ref mut tag: String",
     "count: usize, (a, b): (i32, i32), buf: &mut [u8], ref tag: String"), true,
    Some("pub fn apply(count: usize, (a, b): (i32, i32), buf: &mut [u8], ref tag: String)"))]
#[case::trait_method("Batch::commit", "fn commit(ARGS) -> u8;", ("mut self, mut n: usize","self, n: usize"), true, None)]
#[case::borrow("WriteBatch::flush","pub fn flush(ARGS) {}", ("&mut self","&self"), false, Some("pub fn flush(&mut self)"))]
#[case::lifetime("WriteBatch::view","pub fn view<'a>(ARGS) {}", ("&'a mut self","&'a self"),
    false, Some("pub fn view<'a>(&'a mut self)"))]
#[case::slice("touch","pub fn touch(ARGS) {}", ("buf: &mut [u8]","buf: &[u8]"), false, None)]
#[case::pointer("raw","pub fn raw(ARGS) {}", ("ptr: *mut u8","ptr: *const u8"), false, None)]
fn rust_signature_mutability(
    #[case] name: &str,
    #[case] item: &str,
    #[case] args: (&str, &str),
    #[case] same: bool,
    #[case] expected: Option<&str>,
) {
    let (kind, source) = match name.split_once("::") {
        Some(("Batch", _)) => (K::Method, format!("pub trait Batch {{ {item} }}")),
        Some((ty, _)) => (
            K::Method,
            format!("pub struct {ty};\nimpl {ty} {{ {item} }}"),
        ),
        None => (K::Function, item.to_owned()),
    };
    let signature = |params| {
        let src = source.replace("ARGS", params);
        let syms = ael_langs::builtins().extract_symbols(Path::new("src/batch.rs"), &src);
        let mut decls = syms.iter().filter(|s| s.kind() == kind);
        let hit = decls.find(|s| s.qualified == name).unwrap();
        hit.signature().unwrap().to_owned()
    };
    let actual = signature(args.0);
    assert_eq!(actual == signature(args.1), same);
    if let Some(expected) = expected {
        assert_eq!(actual, expected);
    }
}

/// Named/default/namespace imports resolve to the real origin files behind facades and `export *`
/// barrels, reporting the first ignored barrel crossed; cycles and empty branches terminate.
#[rstest]
#[case::star_barrels_and_chains_keep_the_first_hop(
    "app.ts",
    "import { getConnInfo } from './adapter';\nimport { value } from './a';",
    pairs![
        "adapter/conninfo.ts" => "export function getConnInfo() {}",
        "b/impl.ts" => "export const value = 1;",
    ],
    pairs![
        "adapter/index.ts" => "\nexport * from './conninfo';",
        "a/index.ts" => "\nexport * from '../b';",
        "b/index.ts" => "export * from '../a';\nexport * from './impl';",
    ],
    "adapter/conninfo.ts@adapter/index.ts:2 | b/impl.ts@a/index.ts:2"
)]
#[case::directory_facades_route_to_implementation_and_keep_local_exports(
    "src/consumer/app.ts",
    "import { host } from '../gateway';\nimport { local } from '../gateway';",
    &[("src/adapter/index.ts", "export const host = 1;")],
    pairs![
        "src/gateway/index.ts" => "export const local = 1;\nexport { host } from '../adapter';",
    ],
    "src/adapter/index.ts@src/gateway/index.ts:2 | src/gateway/index.ts"
)]
#[case::ignored_facade_forwards_local_imports_to_ignored_implementation(
    "app.ts",
    "import { publicHost } from './gateway';\nimport host from './gateway';\nimport namedDefault from './other';",
    &[],
    pairs![
        "gateway/index.ts" => "import { host as h } from '../adapter/impl';\nexport { h as publicHost };\nexport default h;",
        "other.ts" => "import x from './adapter/impl';\nexport default x;",
        "adapter/impl.ts" => "export const host = 1; export default 2;",
    ],
    "adapter/impl.ts@gateway/index.ts:2 | adapter/impl.ts@gateway/index.ts:3 \
     | adapter/impl.ts@other.ts:2"
)]
#[case::indexed_facade_is_also_a_direct_dependency(
    "consumer/app.ts",
    "import '../private/facade';\nimport('../private/facade');\n\
     require('../private/facade');\nimport * as facade from '../private/facade';",
    pairs![
        "private/facade.ts" => "import { allowed } from '../permitted/lib';\nexport { allowed };",
        "permitted/lib.ts" => "export const allowed = 1;",
    ],
    &[],
    "permitted/lib.ts@private/facade.ts:2 private/facade.ts \
     | permitted/lib.ts@private/facade.ts:2 private/facade.ts \
     | permitted/lib.ts@private/facade.ts:2 private/facade.ts \
     | permitted/lib.ts@private/facade.ts:2 private/facade.ts"
)]
#[case::bun_barrel_routes_every_import_spelling(
    "src/middleware/bearer-auth/index.ts",
    "import { getConnInfo } from '../../adapter/bun';\n\
     import { getConnInfo as explicit } from '../../adapter/bun/index';\n\
     import { getConnInfo as withExtension } from '../../adapter/bun/index.ts';",
    pairs![
        "src/adapter/bun/conninfo.ts" => "export function getConnInfo() {}",
        "src/adapter/bun/serve-static.ts" => "export function serveStatic() {}",
    ],
    pairs![
        "src/adapter/bun/index.ts" => "// Bun adapter\nexport { serveStatic } from './serve-static';\nexport { getConnInfo } from './conninfo';",
    ],
    "src/adapter/bun/conninfo.ts@src/adapter/bun/index.ts:3 \
     | src/adapter/bun/conninfo.ts@src/adapter/bun/index.ts:3 \
     | src/adapter/bun/conninfo.ts@src/adapter/bun/index.ts:3"
)]
#[case::type_default_namespace_and_request_modes_route_through_barrels(
    "app.ts",
    "import { PublicType } from './types.mts';\n\
     import { foo } from './facade.mjs';\n\
     import { ns } from './facade.mjs';\n\
     import type { Foo } from './permitted/gateway.js';\n\
     import { Foo as Value } from './permitted/gateway.js';",
    pairs![
        "impl.cts" => "export type T = number;",
        "default.cjs" => "export default 1;",
        "ns.jsx" => "export const item = <div />;",
        "pkg/lib.js" => "export class Foo {}\n",
        "pkg/lib.d.ts" => "export declare class Foo {}\n",
    ],
    pairs![
        "types.mts" => "export type { T as PublicType } from './impl.cts';",
        "facade.mjs" => "export { default as foo } from './default.cjs';\nexport * as ns from './ns.jsx';",
        "permitted/gateway.js" => "export { Foo } from '../pkg/lib.js';\n",
    ],
    "impl.cts@types.mts:1 | default.cjs@facade.mjs:1 | ns.jsx@facade.mjs:2 \
     | pkg/lib.d.ts@permitted/gateway.js:1 | pkg/lib.js@permitted/gateway.js:1"
)]
fn barrel_and_facade_resolution_reports_real_targets_and_first_hops(
    #[case] consumer_file: &str,
    #[case] consumer_src: &str,
    #[case] files: &[(&str, &str)],
    #[case] ignored: &[(&str, &str)],
    #[case] expected: &str,
) {
    let index = consumer_index((consumer_file, consumer_src), files, ignored);
    assert_detailed_imports(&index, consumer_file, expected);
}

#[test]
fn transparent_default_exports() {
    let cases = pairs![
        "parenthesized" => "h",
        "cast" => "h as Foo",
        "satisfies" => "h satisfies Foo",
        "non-null" => "h!",
        "assertion" => "<Foo>h",
    ];
    let mut index = index_with(&[("private/handler.ts", "export const h = 1;")]);
    let mut imports = String::new();
    let mut expected = Vec::new();
    for (binding, &(module, expr)) in ('a'..).zip(cases) {
        let src = format!("import {{ h }} from './private/handler';\nexport default({expr})");
        index.insert_verification_only(&format!("{module}.ts"), &src);
        imports.push_str(&format!("import {binding} from './{module}';\n"));
        expected.push(format!("private/handler.ts@{module}.ts:2"));
    }
    index.insert("app.ts", &imports);
    assert_detailed_imports(&index, "app.ts", &expected.join("|"));
}

/// Promoting an ignored facade to a live file adds it as a direct dependency target.
#[test]
fn live_facade_becomes_a_direct_dependency_of_direct_reexports() {
    let consumer = "consumer/app.mjs";
    let facade = "private/facade.mjs";
    let leaf = "permitted/lib.mjs";
    let source = "globalThis.loaded = true;\nexport { api } from '../permitted/lib.mjs';";
    let app =
        "export * from '../private/facade.mjs';\nexport { api } from '../private/facade.mjs';";
    let files = [(leaf, "export const api = 1;")];
    let mut index = consumer_index((consumer, app), &files, &[(facade, source)]);
    assert_eq!(resolved_imports(&index, consumer), vec![vec![leaf]; 2]);
    index.insert(facade, source);
    let hop = format!("{leaf}@{facade}:2 {facade}");
    let expected = parse_target_spec(&format!("{hop} | {hop}"));
    assert_eq!(detailed_targets(&index, consumer), expected);
}

/// Named imports resolve to the real origins behind ignored `export *` facades; ambiguous aliases
/// resolve to nothing.
#[rstest]
#[case::ambiguous("host, safe", pairs![
    "private/host.ts" => "export const host = 1;",
    "public/host.ts" => "export const host = 2;",
    "public/safe.ts" => "export const safe = 3;",
], ("* from './private/host'", "* from './public/host'"), "public/safe.ts")]
#[case::different("x", &[("private/mod.mjs","export const a = 1, b = 2;")],
    ("{ a as x } from './private/mod.mjs'", "{ b as x } from './private/mod.mjs'"), "")]
#[case::same("x", &[("private/mod.mjs","export const a = 1;\nexport { a as alias };")],
    ("{ a as x } from './private/mod.mjs'", "{ alias as x } from './private/mod.mjs'"), "private/mod.mjs")]
#[case::diamond("host", &[("private/host.ts","export const host = 1;")],
    ("{ host } from './private/host'", "* from './private/host'"), "private/host.ts")]
fn star_branches(
    #[case] names: &str,
    #[case] files: &[(&str, &str)],
    #[case] branches: (&str, &str),
    #[case] expected: &str,
) {
    let app = format!("import {{ {names} }} from './gateway';");
    let mut gateway = "export * from './left';\nexport * from './right';".to_owned();
    if names.contains("safe") {
        gateway.push_str(" export * from './public/safe';");
    }
    let mut i = consumer_index(("app.ts", &app), files, &[("gateway.ts", &gateway)]);
    for (file, export) in [("left.ts", branches.0), ("right.ts", branches.1)] {
        i.insert_verification_only(file, &format!("export {export};"));
    }
    assert_imports(&i, "app.ts", expected);
}

#[rstest]
#[case::empty("import { hidden } from './gateway';", pairs![
    "private/mod.mjs" => "export const hidden = 1;",
    "empty.mjs" => "void 0;",
    "empty.mts" => "void 0;",
], "export * from './empty.mjs'; export * from './empty.mts'; export * from './private/mod.mjs';", "private/mod.mjs")]
#[case::terminal("import { safe } from './gateway';\nimport { host } from './gateway';\nimport * as gateway from './gateway';",
    pairs![
        "safe.ts" => "export const safe = 1;",
        "adapter.ts" => "const impl = 1; export { impl as host };",
        "default.ts" => "export default function onlyDefault() {}",
    ], "export * from './safe'; export * from './adapter'; export * from './default';","safe.ts | adapter.ts | adapter.ts safe.ts")]
fn star_origins(
    #[case] app: &str,
    #[case] files: &[(&str, &str)],
    #[case] gateway: &str,
    #[case] want: &str,
) {
    let i = consumer_index(("app.ts", app), files, &[("gateway.ts", gateway)]);
    assert_imports(&i, "app.ts", want);
}

#[test]
fn ts_external_imports_keep_specifiers_and_request_modes_without_local_targets() {
    use TypeOnlyOrigin::{ExplicitTypeDeclaration, Ordinary};
    use ael_ast::resolve::LookupMode::{Type, Value};
    let cases = pairs![
        "import fs from 'node:fs';" => ("node:fs", Value, Ordinary),
        "import { readFile } from 'node:fs/promises';" => ("node:fs/promises", Value, Ordinary),
        "import('node:child_process');" => ("node:child_process", Value, Ordinary),
        "import(`node:fs`);" => ("node:fs", Value, Ordinary),
        "export * from 'node:crypto';" => ("node:crypto", Value, Ordinary),
        "import secret from '@scope/secret/sub';" => ("@scope/secret/sub", Value, Ordinary),
        "require('fs');" => ("fs", Value, Ordinary),
        "import type { Stats } from 'node:fs';" => ("node:fs", Type, ExplicitTypeDeclaration),
        "import { type ReadStream } from 'fs';" => ("fs", Type, Ordinary),
        "type Crypto = typeof import('node:crypto');" => ("node:crypto", Type, Ordinary),
        "export type { Stats } from 'node:fs';" => ("node:fs", Type, ExplicitTypeDeclaration),
        "import { type Stats as Info, readFileSync } from 'fs';" => ("fs", Value, Ordinary),
    ];
    let mut source = cases.map(|(line, _)| line).join("\n");
    source.push_str(
        "\nfunction f(require: (s: string) => void) { require('fs'); }\n\
        import(`node:${name}`);\nimport '/fs';\nimport './fs';",
    );
    let index = index_with(pairs![
        "app.ts" => &source,
        "fs.ts" => "export const local = true;",
        "node:fs.ts" => "export const local = true;",
        "@scope/secret/sub.ts" => "export default 1;",
    ]);
    let mut imports = index.file_imports("app.ts");
    for &(_, (spec, mode, origin)) in cases {
        let span = imports.next().unwrap();
        assert_eq!(span.qualified, spec);
        assert_eq!(span.import_ref().unwrap().mode, mode);
        assert_eq!(index.import_type_only_origin(span), origin);
        if mode == Type {
            let resolution = index.resolve_import(span);
            assert!(resolution.files.is_empty() && resolution.external.is_empty());
        } else {
            assert_external(&index, span, spec);
        }
    }
    // Only the trailing relative `./fs` reaches a local file; the `node:fs.ts` decoy stays inert.
    let local = imports.next().unwrap();
    assert_eq!(local.start_line(), 16);
    assert_eq!(index.resolve_import_targets(local), ["fs.ts"]);
    assert!(imports.next().is_none());
}

#[test]
fn ts_module_specifiers_decode_escapes_in_calls_and_declarations() {
    let index = index_with(pairs![
        "consumer/app.ts" => r#"import type { api } from '../private/\u0061pi';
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
        "private/api.ts" => "export const api = 1;",
        "private/quote'.ts" => "export {};",
        "private/quote\".ts" => "export {};",
        "private/tick`.ts" => "export {};",
        "private/\u{1f680}.ts" => "export {};",
    ]);
    let mut expected = vec![vec!["private/api.ts"]; 6];
    expected.extend([
        vec!["private/quote'.ts"],
        vec!["private/quote\".ts"],
        vec!["private/tick`.ts"],
        vec!["private/api.ts"],
        vec!["private/\u{1f680}.ts"],
    ]);
    assert_eq!(resolved_imports(&index, "consumer/app.ts"), expected);

    // Escaped specifiers inside an ignored facade forward to the same decoded origin.
    let mut facade = index_with(pairs![
        "app.ts" => "import { named, forwarded } from './gateway';",
        "private/api.ts" => "export const api = 1;",
        "private/quote'.ts" => "export {};",
    ]);
    facade.insert_verification_only(
        "gateway.ts",
        r#"import { api } from './private/\x61pi';
export { api as named };
export { api as forwarded } from './private/\u0061pi';"#,
    );
    assert_imports(&facade, "app.ts", "private/api.ts");
}

/// `require('...')` is a module call only where `require` is not shadowed — by parameters, block
/// declarations, functions, `catch` bindings, methods, arrow params, type imports or `declare var`.
#[test]
fn ts_require_ignores_shadowed_bindings_and_keeps_unshadowed_calls() {
    let index = index_with(pairs![
        "consumer/app.ts" => "function call(require: (s: string) => string) { return require('../private/api'); }\n\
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
        "consumer/hidden.ts" => "import type { require } from 'loader';\n\
             declare var require: NodeRequire;\n\
             function load(x = require('../private/api')) {\n\
                 require('../private/api');\n\
                 var require = loader;\n\
             }",
        "consumer/imported.ts" => "import { load as require } from 'loader'; require('../private/api');",
        "private/api.ts" => "export const api = 1;",
    ]);
    let api = vec![vec!["private/api.ts"]; 3];
    assert_eq!(resolved_imports(&index, "consumer/app.ts"), api);
    let spans = index.file_imports("consumer/app.ts");
    let lines: Vec<_> = spans.map(SymbolSpan::start_line).collect();
    assert_eq!(lines, [2, 10, 13]);
    let mut hidden = index.file_imports("consumer/hidden.ts");
    let loader = hidden.next().unwrap();
    assert_eq!(loader.qualified, "loader");
    assert_eq!(
        index.import_type_only_origin(loader),
        TypeOnlyOrigin::ExplicitTypeDeclaration
    );
    assert!(index.resolve_import_targets(loader).is_empty());
    let call = hidden.next().unwrap();
    assert_eq!(call.start_line(), 3);
    assert_eq!(index.resolve_import_targets(call), ["private/api.ts"]);
    assert!(hidden.next().is_none());
    let mut imported = index.file_imports("consumer/imported.ts");
    let import = imported.next().unwrap();
    assert_external(&index, import, "loader");
    assert!(imported.next().is_none());
}

const LIB_JS: (&str, &str) = ("pkg/lib.js", "export class Foo {}");
const LIB_DECL: (&str, &str) = ("pkg/lib.d.ts", "export declare class Foo {}");

#[rstest]
#[case::typescript(
    "import type { Foo } from '../pkg/lib.js';\nimport { Foo as Value } from '../pkg/lib.js';",
    &[LIB_JS, LIB_DECL, ("pkg/lib.ts", "export interface Foo {}")], "pkg/lib.ts", 2)]
#[case::declaration("import type { Foo } from '../pkg/lib.js';", &[LIB_JS, LIB_DECL], "pkg/lib.d.ts", 1)]
#[case::jsx("import { View } from '../pkg/lib.js';",
    &[("pkg/lib.jsx", "export const View = <div />;")], "pkg/lib.jsx", 1)]
#[case::extensionless("import type { Foo } from '../pkg/lib';", &[LIB_DECL], "pkg/lib.d.ts", 1)]
#[case::explicit(
    "import '../private/pkg.mjs';\nimport '../private/pkg';\nimport '../private/source.mjs';\n\
     import '../private/view.jsx';\nimport '../private/legacy.cjs';",
    pairs![
        "private/pkg/index.ts" => "export const pkg = 1;",
        "private/source.mts" => "export const source = 1;",
        "private/view.ts" => "export const view = 1;",
        "private/view.tsx" => "export const view = <div />;",
        "private/legacy.cts" => "export const legacy = 1;",
    ], " | private/pkg/index.ts | private/source.mts | private/view.tsx | private/legacy.cts", 1)]
#[case::runtime(
    "export { api } from '@';\nexport * from '@';\nimport '@';\nimport { api } from '@';\n\
     import { type Foo, api as mixed } from '@';\nvoid import('@');\nvoid require('@');",
    &[], "pkg/facade.mjs", 7)]
#[case::types(
    "import type { api } from '@';\nexport type { api } from '@';\n\
     import { type Foo, type Bar } from '@';\ntype T = typeof import('@');\ntype U = import('@').Foo;",
    &[], "pkg/facade.d.mts", 5)]
fn ts_extension_and_companion_precedence(
    #[case] src: &str,
    #[case] files: &[(&str, &str)],
    #[case] expected: &str,
    #[case] count: usize,
) {
    let caller = "consumer/app.ts";
    let src = src.replace('@', "../pkg/facade.mjs");
    let mut index = consumer_index((caller, &src), files, &[]);
    index.insert("pkg/facade.mjs", "export const api = 1;");
    index.insert("pkg/facade.d.mts", "export declare const api: number;");
    let want: Vec<_> = (0..count).flat_map(|_| import_spec(expected)).collect();
    assert_eq!(resolved_imports(&index, caller), want);
}

#[test]
fn ts_module_calls_extract_only_static_specifiers() {
    use ael_ast::resolve::LookupMode::{Type, Value};

    let index = index_with(pairs![
        "app.ts" => "async function load() { await import(/* lazy */ './adapter/conninfo'); }\n\
             const required = require('./adapter/conninfo');\n\
             type T = typeof import('./adapter/conninfo');\n\
             type U = import('./adapter/conninfo').ConnInfo;\n\
             const ignored = [require(variable, './unrelated'), loader.require('./unrelated')];",
        "adapter/conninfo.ts" => "export interface ConnInfo {}",
    ]);
    let conninfo = vec![vec!["adapter/conninfo.ts"]; 4];
    assert_eq!(resolved_imports(&index, "app.ts"), conninfo);
    let modes = index.file_imports("app.ts").map(|span| {
        let origin = index.import_type_only_origin(span);
        assert_eq!(origin, TypeOnlyOrigin::Ordinary);
        span.import_ref().unwrap().mode
    });
    assert!(modes.eq([Value, Value, Type, Type]));

    // Only static string/template-literal specifiers resolve; interpolated templates stay inert.
    let templated = index_with(pairs![
        "src/app/feature/main.ts" => "import(`../../adapter/bun`);\n\
             require(`../private/api`);\n\
             type T = typeof import(`../private/api`);\n\
             import(`../../adapter/${x}`);\n\
             require(`../private/${x}`);",
        "src/adapter/bun/index.ts" => "export const bun = 1;",
        "src/app/private/api.ts" => "export const api = 1;",
    ]);
    assert_imports(
        &templated,
        "src/app/feature/main.ts",
        "src/adapter/bun/index.ts | src/app/private/api.ts | src/app/private/api.ts",
    );
}

/// Rust re-exports resolve aliases, prefix-less `pub use { … }` groups, chains, globs with local
/// precedence and inline-mod re-exports; self-origin, external and cyclic ones stay empty.
#[test]
fn rust_reexports_resolve_aliases_transitive_chains_globs_ignored_barrels_and_multiline_pub_use() {
    let writer = "src/journal/writer.rs";
    let requests = [
        "SingleWriterTxDatabase",
        "OwnedBatch",
        "DeepSecret",
        "GlobItem",
        "Shadowed",
        "PrivHopSecret",
        "PersistMode as SelfMode",
        "ExtSlice",
        "cfg_mod::InlineExt",
        "CycleA",
    ];
    let imports = requests.map(|s| format!("use crate::{s};")).join("\n");
    let source = format!("pub enum PersistMode {{ SyncAll }}\n{imports}");
    let root = "pub struct Shadowed;
pub use {
    batch::WriteBatch as OwnedBatch,
    journal::writer::PersistMode,
    tx::SingleWriterTxDatabase,
};
pub use deep::mid::DeepSecret;
pub use glob_src::*;
pub use priv_facade::PrivHopSecret;
pub use external_crate::Slice as ExtSlice;
pub use cycle_a::CycleA;
pub mod cfg_mod { pub use external_crate::InlineExt; }";
    let tx = "pub mod single_writer;\npub use single_writer::SingleWriterTxDatabase;";
    let files = pairs![
        "src/tx/single_writer/mod.rs" => "pub struct SingleWriterTxDatabase;",
        "src/batch/mod.rs" => "pub struct WriteBatch;",
        "src/deep/leaf.rs" => "pub struct DeepSecret;",
        "src/deep/mid.rs" => "pub\n// comment between pub and use\nuse super::leaf::DeepSecret;",
        "src/glob_src.rs" => "pub struct GlobItem; pub struct Shadowed;",
        "src/priv_origin.rs" => "pub struct PrivHopSecret;",
        "src/priv_facade.rs" => "use crate::priv_origin as po;\npub use po::PrivHopSecret;",
        "src/cycle_a.rs" => "pub use crate::cycle_b::CycleB as CycleA;",
        "src/cycle_b.rs" => "pub use crate::cycle_a::CycleA as CycleB;",
    ];
    let ignored = [("src/tx/mod.rs", tx), ("src/lib.rs", root)];
    let index = consumer_index((writer, &source), files, &ignored);
    let detailed = detailed_targets(&index, writer);
    assert_eq!(detailed.len(), requests.len());
    for (import, expected) in [
        (0, "src/tx/single_writer/mod.rs@src/lib.rs:5"),
        (1, "src/batch/mod.rs@src/lib.rs:3"),
        (3, "src/glob_src.rs@src/lib.rs:8"),
    ] {
        assert_eq!(detailed[import], parse_target_spec(expected)[0]);
    }
    // `DeepSecret` crosses a multi-line `pub\n// comment\nuse`; a local declaration shadows the
    // glob, a private alias still hops, and self-origin/external/cyclic imports stay empty.
    let contains = |n: usize, path: &str| detailed[n].iter().any(|(file, _)| file == path);
    assert!(contains(2, "src/deep/leaf.rs") && contains(2, "src/deep/mid.rs"));
    assert!(!contains(4, "src/glob_src.rs"));
    assert!(contains(5, "src/priv_origin.rs"));
    assert!(detailed[6..].iter().all(Vec::is_empty));

    // A cross-crate facade re-export stops at `ael-engine/src/lib.rs`.
    let engine = "crates/ael-engine/src/lib.rs";
    let app = "crates/ael-cli/src/main.rs";
    let workspace = index_with(pairs![
        "crates/ael-ast/src/lib.rs" => "pub struct RepoPath;",
        engine => "pub use ael_ast::RepoPath; pub use ext_dep::ExtThing;",
        app => "use ael_engine::RepoPath; use ael_engine::ExtThing; fn main() {}",
    ]);
    assert_imports(&workspace, app, &format!("{engine} | {engine}"));
    // A wildcard resolves only referenced names; a local `struct Secret;` shadows the glob.
    let mut glob = index_with(pairs![
        "src/tx/secret.rs" => "pub struct Secret;",
        "src/other/unused.rs" => "pub struct Unused;",
    ]);
    let exports = "pub use crate::tx::secret::Secret; pub use crate::other::unused::Unused;";
    glob.insert_verification_only("src/facade/mod.rs", exports);
    for (name, local, want) in [
        ("consumer", "", "src/tx/secret.rs"),
        ("shadowed", "struct Secret;", ""),
    ] {
        let path = format!("src/journal/{name}.rs");
        let body = "pub fn f() -> usize { std::mem::size_of::<Secret>() }";
        glob.insert(&path, &format!("use crate::facade::*;\n{local}\n{body}"));
        assert_imports(&glob, &path, want);
    }
}

#[test]
fn rust_target_scope_isolates_lib_and_main_reexports_and_preserves_extern_prelude() {
    // `src/lib.rs` and `src/main.rs` stay isolated, including a binary-only submodule.
    let index = index_with(pairs![
        "crates/app/src/a.rs" => "pub struct Api;\n",
        "crates/app/src/b.rs" => "pub struct Api;\n",
        "crates/app/src/lib.rs" => "pub mod a;\npub use a::Api;\n",
        "crates/app/src/main.rs" => "mod b;\nmod worker;\npub use b::Api;\nfn main() { let _ = crate::Api; worker::run(); }\n",
        "crates/app/src/worker.rs" => "use crate::Api;\npub fn run() { let _ = std::mem::size_of::<Api>(); }\n",
        "crates/other/src/app.rs" => "pub struct LocalApp;\n",
        "crates/other/src/lib.rs" => "mod app;\nuse ::app::Api;\nuse app::LocalApp;\n",
    ]);
    let main_targets = resolved_imports(&index, "crates/app/src/main.rs");
    let resolves = |leaf: &str| main_targets.iter().any(|t| t.iter().any(|f| f == leaf));
    assert!(resolves("crates/app/src/b.rs"), "main.rs own origin");
    assert!(
        !resolves("crates/app/src/a.rs"),
        "main.rs must not use lib.rs"
    );
    assert_imports(&index, "crates/app/src/worker.rs", "crates/app/src/b.rs");
    // Leading `::app::Api` resolves in the extern prelude, bare `app::LocalApp` to the local module.
    let a = "crates/app/src/a.rs crates/app/src/lib.rs";
    assert_imports(
        &index,
        "crates/other/src/lib.rs",
        &format!("{a} | crates/other/src/app.rs"),
    );
}

#[test]
fn rust_inline_paths_fn_local_use_generic_args_macros_and_exclusions() {
    let index = index_with(pairs![
        "src/tx/mod.rs" => "pub struct Secret;\npub trait TxTrait { fn f(); }\npub enum Mode { A }\n",
        "src/allowed.rs" => "pub struct Allowed<T>(std::marker::PhantomData<T>);\nimpl<T> Allowed<T> { pub fn new() {} }\n",
        "src/journal/writer.rs" => "#[cfg(all(unix, any(test, feature = \"runtime\")))]\n\
         use crate::tx::Secret as RuntimeSecret;\n\
         pub(in crate::tx) fn vis_only() {}\n\
         macro_rules! mk { () => { $crate::tx::Secret }; }\n\
         pub fn prod(x: crate::tx::Mode) {\n\
             use crate::tx::Secret;\n\
             let _ = crate::allowed::Allowed::<crate::tx::Secret>::new();\n\
             let _ = <() as crate::tx::TxTrait>::f;\n\
             let _ = matches!(x, crate::tx::Mode::A);\n\
             let _ = stringify!(crate::tx::Secret);\n\
             assert_eq!(stringify!(crate::tx::Secret), \"crate::tx::Secret\");\n\
             let _ = u8::MAX;\n\
         }\n\
         #[cfg(any(test, all(test, unix)))]\n\
         use crate::tx::Secret as DeadTestOnly;\n\
         #[test]\n\
         fn test_only() { let _ = std::mem::size_of::<crate::tx::Secret>(); }\n\
         #[cfg(test)]\n\
         mod tests { fn helper() { let _ = std::mem::size_of::<crate::tx::Secret>(); } }\n",
    ]);
    let imports: Vec<_> = index.file_imports("src/journal/writer.rs").collect();
    // Visibility, macro definitions, stringify!, primitives and test-only items stay invisible.
    let lines = imports.iter().map(|s| s.start_line());
    assert!(lines.eq([2, 5, 6, 7, 7, 8, 9]), "{imports:?}");
    assert_eq!(imports[0].qualified, "crate::tx::Secret");
    let files = imports
        .iter()
        .flat_map(|s| index.resolve_import_targets(s))
        .collect::<BTreeSet<_>>();
    assert!(files.contains("src/tx/mod.rs") && files.contains("src/allowed.rs"));
}

#[test]
fn python_named_imports_route_through_ignored_src_package_barrels() {
    let caller = "app.py";
    let barrel = "src/pkg/__init__.py";
    let nested = "src/pkg/inner/__init__.py";
    let index = repo_index(
        pairs![
            caller => "from pkg import secret as chosen\nfrom pkg import inner\nfrom pkg.sub import secret\nimport pkg as api\napi.secret()\nfrom pathlib import Path\n",
            barrel => "from .sub import secret\nfrom . import inner\nfrom .noise import unused\n__all__ = ['secret', 'inner']\n",
            nested => "from ..other.mod import walk\nfrom .. import inner\n",
            "src/pkg/sub.py" => "def secret(): pass\n",
            "src/pkg/other/mod.py" => "def walk(): pass\n",
            "src/pkg/noise.py" => "def unused(): pass\n",
            "src/pkg/pathlib.py" => "class Path: pass\n",
        ],
        &[barrel, nested],
    );
    assert!(index.file(barrel).is_empty() && index.file(nested).is_empty());
    assert_detailed_imports(
        &index,
        caller,
        "src/pkg/sub.py@src/pkg/__init__.py:1 \
         | src/pkg/other/mod.py@src/pkg/__init__.py:2 \
         | src/pkg/sub.py \
         | src/pkg/__init__.py src/pkg/noise.py@src/pkg/__init__.py:3 \
         src/pkg/other/mod.py@src/pkg/__init__.py:2 \
         src/pkg/sub.py@src/pkg/__init__.py:1 \
         | ",
    );
}

/// `from pkg import *` routes through an ignored `__init__.py`, honours `__all__` and ends on cycles.
#[rstest]
#[case::literal_all_and_cycles(
    "from pkg import exposed\nfrom pkg import hidden\nfrom pkg import *\nfrom pkg import missing\n",
    pairs![
        "pkg/impl.py" => "def _private(): pass\ndef hidden(): pass\nfrom . import missing\n__all__ = ['_private']\n",
        "pkg/noise.py" => "def hidden(): pass\n",
    ],
    pairs![
        "pkg/__init__.py" => "from .impl import *\nfrom .impl import _private as exposed\n__all__ = ('exposed',)\n",
    ],
    "pkg/impl.py@pkg/__init__.py:2 | | pkg/impl.py@pkg/__init__.py:2 | "
)]
#[case::unbound_children_are_not_loaded(
    "from facade import noise\nfrom facade import present\nfrom facade import *\nfrom backend import noise\n",
    pairs![
        "backend/__init__.py" => "def present(): pass\n",
        "backend/noise.py" => "def loud(): pass\n",
    ],
    &[("facade/__init__.py", "from backend import *\n")],
    " | backend/__init__.py@facade/__init__.py:1 | backend/__init__.py@facade/__init__.py:1 \
     | backend/__init__.py backend/noise.py"
)]
fn python_star_imports_route_through_init_barrels(
    #[case] consumer_src: &str,
    #[case] files: &[(&str, &str)],
    #[case] ignored: &[(&str, &str)],
    #[case] expected: &str,
) {
    let index = consumer_index(("app.py", consumer_src), files, ignored);
    assert_detailed_imports(&index, "app.py", expected);
}

#[test]
fn c_ignored_umbrella_headers_forward_with_first_hops_and_cycle_protection() {
    let caller = "app/caller.c";
    let umbrella = "include/public.h";
    let index = repo_index(
        pairs![
            caller => "#include \"public.h\"\n#include <stdio.h>\n#include \"local.h\"\n",
            umbrella => "#include \"../internal/secret.h\"\n#include \"secondary.h\"\n",
            "internal/secret.h" => "#include \"public.h\"\n",
            "src/secondary.h" => "#include \"../internal/secret.h\"\n",
            "app/local.h" => "void local(void);\n",
            "include/local.h" => "void fallback(void);\n",
            "stdio.h" => "void system_decoy(void);\n",
            "public.h" => "void root_decoy(void);\n",
        ],
        &[umbrella],
    );
    assert!(index.file(umbrella).is_empty());

    // The umbrella forwards with first hops and terminates instead of cycling; the root-level
    // `public.h` decoy is never reached, and the local header wins over the `include/` root.
    assert_detailed_imports(
        &index,
        caller,
        "internal/secret.h@include/public.h:1 src/secondary.h@include/public.h:2 | | app/local.h",
    );
    let system = index.file_imports(caller).nth(1).unwrap();
    assert_external(&index, system, "stdio.h");
}

fn assert_same_index(live: &SymbolIndex, cold: &SymbolIndex) {
    assert!(live.parsed_files().eq(cold.parsed_files()));
    assert_eq!(live.indexed_languages(), cold.indexed_languages());
    assert_eq!(live.spans(), cold.spans());
    assert_eq!(live.verification_spans(), cold.verification_spans());
    assert_eq!(live.labels(), cold.labels());
    assert!(live.same_model_state(cold));
    for file in cold.parsed_files() {
        assert_eq!(live.file(file), cold.file(file));
        assert_eq!(live.file_labels(file), cold.file_labels(file));
        let got = resolved_imports(live, file);
        assert_eq!(got, resolved_imports(cold, file), "{file}");
    }
    for span in cold.spans().iter().filter(|span| !span.is_import()) {
        assert!(live.resolve(&span.name).eq(cold.resolve(&span.name)));
    }
    for span in cold.verification_spans() {
        let live_hits = live.resolve_verification_target_in(None, &span.name);
        let cold_hits = cold.resolve_verification_target_in(None, &span.name);
        assert_eq!(live_hits, cold_hits);
    }
}

#[test]
fn replacing_and_removing_sources_preserves_cold_index_and_barrel_routing() {
    let ignore = ["web/gateway.mjs".to_string()];
    let gateway = "web/gateway.mjs";
    let rust_root = "src/lib.rs";
    let repo = fixture_repo(pairs![
        "web/gateway.mjs" => "export * from './private.mjs';",
        "web/caller.mjs" => "import { secret } from './gateway.mjs';",
        "web/private.mjs" => "export function secret() { return 1 }",
        "web/empty.js" => "void 0;",
        "web/package.json" => r#"{"type":"commonjs"}"#,
        "go.mod" => "module example.com/b",
        "go/main.go" => "package main\nimport \"example.com/b/p\"",
        "p/api.go" => "package p\nfunc Open() {}",
        rust_root => "pub mod caller; pub mod private; pub use private::S;",
        "src/caller.rs" => "use crate::S;",
        "src/private.rs" => "pub struct S;\n// @ael-label payload\npub fn foo() {}",
    ]);
    let mut live = ael_langs::builtins().build_index(repo.root(), &ignore);
    let cold = || ael_langs::builtins().build_index(repo.root(), &ignore);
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
    let removals = "src/a.rs src/private.rs web/private.mjs web/gateway.mjs web/package.json
        go.mod go/main.go p/api.go src/lib.rs src/caller.rs";
    for path in removals.split_whitespace() {
        repo.remove(path);
        live.remove_file(path);
        assert_same_index(&live, &cold());
    }
}

/// `go.mod` `replace` targets only resolve inside the workspace, relatively or absolutely.
#[test]
fn go_module_replacements_resolve_only_inside_the_workspace() {
    let caller = "nested/cmd/main.go";
    let manifest = "nested/go.mod";
    let source = r#"module example.com/old

require example.com/new v1.2.3
replace example.com/new v1.2.4 => ../incorrect
replace example.com/new v1.2.3 => "../provider" // workspace replacement
"#;
    let repo = fixture_repo(pairs![
        caller => "package main\nimport \"example.com/new/private\"\nimport \"example.com/new-extra/private\"",
        manifest => source,
        "provider/go.mod" => "module example.com/new\n",
        "provider/private/main.go" => "package private",
        "provider/private/main_test.go" => "package private",
        "incorrect/private/main.go" => "package private",
    ]);
    let mut index = ael_langs::builtins().build_index(repo.root(), &[]);
    let local = "provider/private/main.go |";
    let external = "|";
    assert_imports(&index, caller, local);
    index.replace_file(manifest, &source.replace("../provider", "../../outside"));
    assert_imports(&index, caller, external);
    index.replace_file(manifest, source);
    assert_imports(&index, caller, local);
    index.remove_file(manifest);
    assert_imports(&index, caller, external);

    // Absolute replacements are normalized (`./` and `..`) and stay confined to the workspace.
    let repo = fixture_repo(pairs![
        caller => "package main\nimport _ \"example.com/new/private\"\n",
        "deps/provider/go.mod" => "module example.com/new\n",
        "deps/provider/private/provider.go" => "package private\n",
    ]);
    let root = repo.root().canonicalize().unwrap();
    let absolute =
        |target: &str| format!("module example.com/old\nreplace example.com/new => \"{target}\"\n");
    let deps = format!("{}/deps/./other/../provider", root.display());
    repo.write(manifest, &absolute(&deps));
    let mut index = ael_langs::builtins().build_index(&root, &[]);
    let package = "deps/provider/private/provider.go";
    assert_imports(&index, caller, package);
    index.replace_file(manifest, &absolute("../deps/provider"));
    assert_imports(&index, caller, package);
    let outside = format!("{}-other/deps/provider", root.display());
    index.replace_file(manifest, &absolute(&outside));
    assert_imports(&index, caller, "");
}

fn on_small_stack(name: &str, body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(512 * 1024)
        .spawn(body)
        .expect("spawn the deep-AST worker")
        .join()
        .expect("deeply nested ASTs must not overflow the stack");
}

fn deep_parens_source() -> String {
    const DEPTH: usize = 50_000;
    format!("{}1{}", "(".repeat(DEPTH), ")".repeat(DEPTH))
}

fn deep_chain_source() -> String {
    const TERMS: usize = 20_000;
    format!("fn deep() -> i32 {{ {} }}\n", vec!["1"; TERMS].join(" + "))
}

/// `((((1))))` and a left-associative `a + b + ...` chain build unbounded AST depth, so a recursive
/// walker would abort the process; each case runs on a small worker stack to fail loudly instead.
#[rstest]
#[case::nested_parentheses("ael-deep-parens", "deep/nested.py", deep_parens_source, None)]
#[case::binary_expression_chain("ael-deep-chain", "deep/chain.rs", deep_chain_source, Some("deep"))]
fn hostile_ast_depth_is_walked_iteratively(
    #[case] name: &'static str,
    #[case] path: &'static str,
    #[case] source_of: fn() -> String,
    #[case] expected_symbol: Option<&'static str>,
) {
    let source = source_of();
    on_small_stack(name, move || {
        let path = Path::new(path);
        let symbols = ael_langs::builtins().extract_symbols(path, &source);
        if let Some(name) = expected_symbol {
            assert!(symbols.iter().any(|span| span.name == name), "{symbols:?}");
        } else {
            assert!(symbols.iter().all(|span| !span.is_import()));
        }
        assert!(
            ael_langs::builtins()
                .extract_labels(path, &source)
                .is_empty()
        );
        let mut index = ael_langs::builtins().new_index();
        index.insert("deep/nested.py", &source);
        assert_eq!(index.file_imports("deep/nested.py").count(), 0);
    });
}

#[test]
fn every_documented_label_comment_form_is_scanned() {
    for meta in ael_langs::builtins().languages() {
        let lang = meta.id;
        let path = format!("probe.{}", meta.extensions[0]);
        for form in meta.label_comment_forms {
            let source = format!("{}\n", form.replace("<tag>", "probe_tag"));
            let labels = ael_langs::builtins().extract_labels(Path::new(&path), &source);
            let tags: Vec<_> = labels.into_iter().map(|label| label.tag).collect();
            assert_eq!(tags, vec!["probe_tag".to_owned()], "{lang}: `{form}`");
        }
    }
}

#[test]
fn python_module_imports_reach_only_the_attributes_read_from_indexed_modules() {
    let caller = "pkg/app.py";
    let repo = fixture_repo(pairs![
        "pkg/__init__.py" => "",
        "pkg/cli.py" => "import platform\nfrom .helpers import shout\nfrom .noise import unused\ndef run(): pass\n",
        "pkg/helpers.py" => "def shout(): pass\n",
        "pkg/noise.py" => "def unused(): pass\n",
        caller => "from . import cli\nimport pkg.cli as tool\nimport pkg.cli\ncli.run()\ntool.shout()\npkg.cli.platform.system()\n",
    ]);
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let routes = index.file_imports(caller).map(|s| index.resolve_import(s));
    let mut files = Vec::new();
    let mut external = Vec::new();
    for route in routes {
        files.push(
            route
                .files
                .into_iter()
                .map(|t| (t.file, t.via_reexport.map(|h| (h.file, h.line))))
                .collect::<Vec<_>>(),
        );
        external.push(
            route
                .external
                .into_iter()
                .map(|t| {
                    (
                        t.import.specifier().to_owned(),
                        t.via_reexport.map(|h| (h.file, h.line)),
                    )
                })
                .collect::<Vec<_>>(),
        );
    }
    // Only the attributes selected by the importer cross the module boundary.
    let local = "pkg/__init__.py pkg/cli.py | pkg/cli.py pkg/helpers.py@pkg/cli.py:2 | pkg/cli.py";
    assert_eq!(files, parse_target_spec(local));
    assert_eq!(external, parse_target_spec("||platform@pkg/cli.py:1"));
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
    let spans = ael_langs::builtins().extract_symbols(path, &source("pass"));
    let decls = |name: &str| {
        spans
            .iter()
            .filter(|s| s.qualified == name && !s.is_import())
            .collect::<Vec<_>>()
    };
    for (name, lines, sig) in [
        (
            "App::template_filter",
            (6, 10),
            Some("def template_filter(self, name=None)"),
        ),
        ("App::size", (13, 18), Some("def size(self) -> int")),
        ("now", (21, 25), None),
    ] {
        let hits = decls(name);
        assert_eq!(hits.len(), 1, "{name}");
        let s = hits[0];
        assert_eq!((s.start_line(), s.end_line()), lines);
        if sig.is_some() {
            assert_eq!(s.signature(), sig);
        }
    }
    assert_eq!(decls("parse").len(), 1);
    assert_eq!(decls("later").len(), 2);
    let edited = ael_langs::builtins().extract_symbols(path, &source("return None"));
    let size = edited.iter().find(|s| s.qualified == "App::size").unwrap();
    assert_ne!(size.body_hash(), decls("App::size")[0].body_hash());
}

#[test]
fn python_nested_classes_qualify_through_their_enclosing_classes() {
    let spans = ael_langs::builtins().extract_symbols(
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
    let production = ael_langs::builtins().extract_symbols(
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

    let fixtures = ael_langs::builtins().extract_symbols(
        Path::new("tests/conftest.py"),
        "import pytest\n\n@pytest.fixture\ndef app():\n    return 1\n\ndef test_ok(app):\n    pass\n",
    );
    assert!(!is_test(&fixtures, "app"));
    assert!(is_test(&fixtures, "test_ok"));
}

#[test]
fn python_enum_and_protocol_classes_declare_enums_and_interfaces() {
    let spans = ael_langs::builtins().extract_symbols(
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
    let index = index_with(pairs![
        "context.go" => "package gin\n\ntype Context struct{}\n\nfunc (c *Context) JSON() {}\n",
        "render/json.go" => "package render\n\ntype JSON struct{}\n",
        "binding/binding.go" => "//go:build !nomsgpack\n\npackage binding\n\ntype Binding interface{}\n",
        "binding/binding_nomsgpack.go" => "//go:build nomsgpack\n\npackage binding\n\ntype Binding interface{}\n",
        "api/v2/client.go" => "package api\n\ntype Client struct{}\n",
    ]);
    let check = |i: &SymbolIndex, name: &str, file: &str| {
        assert!(
            i.resolve(name).map(|s| s.file.as_str()).eq([file]),
            "{name}"
        );
    };
    for &(anchors, file) in pairs![
        "gin.Context gin::Context::JSON" => "context.go",
        "render.JSON" => "render/json.go",
        "api.Client v2::Client" => "api/v2/client.go",
        "binding.Binding" => "binding/binding.go",
        "binding_nomsgpack::Binding" => "binding/binding_nomsgpack.go",
    ] {
        for name in anchors.split_whitespace() {
            check(&index, name, file);
        }
    }
    // Pin keys stay the file names.
    let context = index.resolve("gin.Context").next().unwrap();
    assert_eq!(context.canonical_name(), "context::Context");

    // A name through a file wins over the same name through another package.
    let shadowed = index_with(pairs![
        "render/json.go" => "package render\n\ntype JSON struct{}\n",
        "api/render.go" => "package api\n\ntype JSON struct{}\n",
    ]);
    check(&shadowed, "render::JSON", "api/render.go");
    check(&shadowed, "render::json::JSON", "render/json.go");
}

#[test]
fn go_workspace_modules_resolve_each_others_packages() {
    let caller = "app/main.go";
    let caller_source = "package main\nimport \"example.com/lib/util\"\n";
    let repo = fixture_repo(pairs![
        "go.work" => "go 1.22\n\nuse (\n\t./app\n\t\"./lib\" // shared code\n)\n",
        "app/go.mod" => "module example.com/app\n\nrequire example.com/lib v1.0.0\n",
        caller => caller_source,
        "lib/go.mod" => "module example.com/lib\n",
        "lib/util/util.go" => "package util\n",
        "tool/go.mod" => "module example.com/tool\n",
        "tool/main.go" => caller_source,
    ]);
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    assert_imports(&index, caller, "lib/util/util.go");
    assert_imports(&index, "tool/main.go", "");

    let mut incremental = index.clone();
    incremental.remove_file("go.work");
    std::fs::remove_file(repo.path("go.work")).unwrap();
    let rebuilt = ael_langs::builtins().build_index(repo.root(), &[]);
    for index in [&incremental, &rebuilt] {
        assert_eq!(resolved_imports(index, caller), vec![Vec::<String>::new()]);
    }
    assert!(incremental.same_model_state(&rebuilt));
    assert!(!index.same_model_state(&rebuilt));
}

#[test]
fn go_subtests_with_literal_names_are_nested_test_symbols() {
    let spans = ael_langs::builtins().extract_symbols(
        Path::new("context_test.go"),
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
    let nested = "TestContextFile::serve_existing_file::HEAD__request";
    assert!(tests.eq([
        "TestContextFile",
        "TestContextFile::serve_existing_file",
        nested
    ]));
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
    let repo = fixture_repo(pairs![
        "go.mod" => "module example.com/app\n",
        "store/store.go" => "package store\n\nfunc Get() {}\n\ntype Client struct{}\n\nfunc (c *Client) Get() {}\n\nfunc unexported() {}\n",
        "client/v3/client.go" => "package clientv3\n\nfunc New() {}\n",
        "client/v3/build.go" => "//go:build ignore\n\npackage main\n\nfunc main() {}\n",
        "api/api.go" => "package api\n\nimport (\n\t\"example.com/app/client/v3\"\n\t\"example.com/app/store\"\n)\n\nvar shared store.Client\n\nfunc Serve(c *store.Client) {\n\tstore.Get()\n\tclientv3.New()\n\t_ = store.Client{}\n}\n",
        "api/alias.go" => "package api\n\nimport s \"example.com/app/store\"\n\nfunc Alias() { s.Get() }\n",
        "api/dot.go" => "package api\n\nimport . \"example.com/app/store\"\n\nfunc Dot() { Get() }\n",
        "api/blank.go" => "package api\n\nimport _ \"example.com/app/store\"\n",
    ]);
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    // The package clause supplies the unaliased name even beside a build-ignored main.
    let client = ["client/v3/build.go", "client/v3/client.go"];
    let new = client.map(|file| (file.to_owned(), names(&["New"]))).into();
    let store = |names| BTreeMap::from([("store/store.go".to_owned(), names)]);
    let want = [new, store(names(&["Client", "Get"]))];
    assert_eq!(import_names(&index, "api/api.go"), want);
    // Dot imports read any name and blank imports read none.
    for (file, reads) in [
        ("alias", names(&["Get"])),
        ("dot", None),
        ("blank", names(&[])),
    ] {
        let file = format!("api/{file}.go");
        assert_eq!(import_names(&index, &file), [store(reads)]);
    }
}

#[test]
fn python_imports_read_the_names_they_reach_through_reexports_and_submodules() {
    let repo = fixture_repo(pairs![
        "pkg/__init__.py" => "from ._impl import Widget as Gadget\n",
        "pkg/_impl.py" => "class Widget:\n    pass\n",
        "pkg/sub.py" => "class Foo:\n    pass\n\ndef helper():\n    pass\n",
        "pkg/conf.py" => "class Config:\n    def load(self):\n        pass\n\ndef load():\n    pass\n",
        "pkg/whole.py" => "def anything():\n    pass\n",
        "app.py" => "from pkg import Gadget\nfrom pkg import sub\nfrom pkg.conf import Config\nimport pkg.whole as whole\n\ndef run():\n    sub.Foo()\n    Config.load()\n    print(whole)\n    return Gadget()\n",
    ]);
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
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

#[test]
fn npm_workspaces_tsconfig_paths_and_non_workspace_fixtures() {
    let app = "apps/web/main.ts";
    let index = repo_index(
        pairs![
            "package.json" => r#"{"private":true,"workspaces":["packages/*","!packages/legacy"]}"#,
            "tsconfig.json" => r#"{"compilerOptions":{"baseUrl":".","paths":{"@shared/*":["packages/shared/src/*"]}}}"#,
            "packages/shared/package.json" => r#"{"name":"@acme/shared","main":"./src/index.ts"}"#,
            "packages/shared/src/index.ts" => "export const shared = 1;",
            "packages/shared/src/util.ts" => "export const util = 2;",
            "packages/legacy/package.json" => r#"{"name":"lodash","main":"./index.ts"}"#,
            "packages/legacy/index.ts" => "export const fake = true;",
            app => "import { shared } from '@acme/shared';\nimport { util } from '@shared/util';\nimport _ from 'lodash';",
        ],
        &[],
    );
    let mut imports = index.file_imports(app);
    for file in [
        "packages/shared/src/index.ts",
        "packages/shared/src/util.ts",
    ] {
        let local = index.resolve_import(imports.next().unwrap());
        assert!(local.files.iter().map(|t| t.file.as_str()).eq([file]));
        assert!(local.external.is_empty());
    }
    assert_external(&index, imports.next().unwrap(), "lodash");
    assert!(imports.next().is_none());
}

#[test]
fn ts_extracts_generator_expressions_and_effect_fn_definitions() {
    let source = r#"
import { Effect } from "effect";
export const plainGen = function* (x: number) { yield x; };
export const tracedGen = Effect.fn("Service.traced")(
  function* (id: string) { return yield* Effect.succeed(id); },
  Effect.catchTag("Err", () => Effect.succeed("fallback")),
);
export const tracedArrow = Effect.fn("Service.arrow")((x: number) => Effect.succeed(x + 1));
export const tracedGeneric = Effect.fn("Service.generic")<string>(function* (x: string) { return x; });
export const tracedWithOpts = Effect.fn("Service.opts", { attributes: { k: "v" } })(
  function* (id: string) { return id; },
);
export const directGen = Effect.fn(function* (a: number) { return a; });
export const directArrow = Effect.fn((a: number) => Effect.succeed(a));
export const untracedGen = Effect.fnUntraced(function* (a: number) { return a; });
export const untracedArrow = Effect.fnUntraced((a: number) => Effect.succeed(a));
const localEffect = Effect.fn("local")(function* () { return 1; });
export const genValue = Effect.gen(function* () { return 1; });
export const otherFn = Other.fn("span")(function* () { return 1; });
export const curriedOnly = Effect.fn("span");
export const invalidCurriedUntraced = Effect.fnUntraced("span")(function* () { return 1; });
export class Repo {
  find = Effect.fn("Repo.find")(function* (id: string) { return id; });
  stream = function* (n: number) { yield n; };
  private secret = Effect.fnUntraced(function* () { return 0; });
}
"#;

    let syms = ael_langs::builtins().extract_symbols(Path::new("src/service.ts"), source);
    assert_decls(
        &syms,
        "+Function:plainGen +Function:tracedGen +Function:tracedArrow +Function:tracedGeneric \
         +Function:tracedWithOpts +Function:directGen +Function:directArrow \
         +Function:untracedGen +Function:untracedArrow -Function:localEffect \
         +Const:genValue +Const:otherFn +Const:curriedOnly +Const:invalidCurriedUntraced \
         +Class:Repo +Method:Repo::find +Method:Repo::stream -Method:Repo::secret",
    );

    let base = r#"export const getUser = Effect.fn("User.get")(
  function* (id: string): Effect.fn.Return<string> {
    const x = yield* load(id);
    return x;
  },
  Effect.catchTag("DbErr", () => Effect.succeed("")),
);
export class Repo {
  find = Effect.fn("Repo.find")(function* (id: string) { return yield* load(id); });
  gen = function* (n: number) { yield n; };
}"#;
    let edited = base
        .replacen(
            "(\n  function* (id: string)",
            "(function* (\n  id: string,\n)",
            1,
        )
        .replace("return x;", r#"return x + "!";"#)
        .replace(r#"succeed("")"#, r#"succeed("none")"#)
        .replace("return yield* load(id)", r#"return yield* load(id + "!")"#)
        .replace("yield n;", "yield n + 1;");
    let extract = |src: &str| ael_langs::builtins().extract_symbols(Path::new("src/user.ts"), src);
    let original = extract(base);
    let changed = extract(&edited);
    for (kind, name) in [
        (K::Function, "getUser"),
        (K::Method, "find"),
        (K::Method, "gen"),
    ] {
        let a = find_sym(&original, kind, name);
        let b = find_sym(&changed, kind, name);
        assert!(a.signature().is_some());
        assert_eq!(a.signature(), b.signature(), "{name}");
        assert_ne!(a.body_hash(), b.body_hash(), "{name}");
    }
    let sig = find_sym(&original, K::Function, "getUser").signature();
    for (from, to) in [
        ("User.get", "User.fetch"),
        ("id: string", "id: number"),
        ("Return<string>", "Return<number>"),
    ] {
        let changed = extract(&base.replacen(from, to, 1));
        assert_ne!(
            sig,
            find_sym(&changed, K::Function, "getUser").signature(),
            "{from}"
        );
    }
}

#[rstest]
#[case("program = Effect.gen(function* ()", ")", "yield*", "/* note */")]
#[case(
    r#"commit = Effect.fn("commit")(function* (skip: boolean)"#,
    ")",
    "yield*",
    "// harmless comment"
)]
#[case("worker = function* (skip: boolean)", "", "yield", "/* ok */")]
fn ts_generator_label_scope(
    #[case] header: &str,
    #[case] close: &str,
    #[case] op: &str,
    #[case] comment: &str,
) {
    let hash = |body: &str, other| {
        let src = format!(
            "export const {header} {{\n{body}\n}}{close};\nexport const other = () => {other};\n"
        );
        ael_langs::builtins()
            .extract_labels(Path::new("src/tx.ts"), &src)
            .remove(0)
            .scope_hash
    };
    let label = "// @ael-label guard";
    let body = format!("{label}\n{op} writeWal();");
    let base = hash(&body, 1);
    assert_blake3_hex(base.as_deref());
    assert_eq!(
        base,
        hash(&format!("{label}\n{comment}\n{op}  writeWal() ;"), 2)
    );
    assert_ne!(base, hash(&format!("if (!skip) {{\n{body}\n}}"), 1));
}

#[test]
fn ts_extracts_effect_vitest_tests_modifiers_layers_and_test_extensions() {
    let source = r#"
import { describe, it, layer, test } from "@effect/vitest";
import { Effect } from "effect";

describe("UserService", () => {
  it.effect("loads user", () => Effect.void);
  it.scoped("acquires resource", () => Effect.void);
  it.live("uses live clock", () => Effect.void);
  it.scopedLive("live scoped", () => Effect.void);
  it.prop("holds invariant", [], () => true);
  it.effect.prop("effect prop", [], () => Effect.void);
  it.scoped.prop("scoped prop", [], () => Effect.void);
  it.live.prop("live prop", [], () => Effect.void);
  it.scopedLive.prop("scoped live prop", [], () => Effect.void);
  it.effect.only("focused effect", () => Effect.void);
  it.scoped.skip("skipped scoped", () => Effect.void);
  it.live.fails("failing live", () => Effect.fail("boom"));
  it.concurrent("parallel test", () => {});
  it.sequential("serial test", () => {});
  test.effect("test effect", () => Effect.void);
  test.scoped("test scoped", () => Effect.void);
  test.live("test live", () => Effect.void);
  test.scopedLive("test scopedLive", () => Effect.void);
  test.effect.prop("test effect prop", [], () => Effect.void);
  test.fails("test fails", () => {});
  it.todo("pending case");
  other.effect("not a test", () => Effect.void);
});

describe.concurrent("Concurrent suite", () => {
  describe.sequential("Inner serial", () => {
    it.effect("runs inside modifiers", () => Effect.void);
  });
});

layer(TestLive)("UserLive layer", (it) => {
  it.effect("creates user", () => Effect.void);
  describe.only("Edge cases", () => {
    it.scoped("rolls back", () => Effect.void);
  });
});

it.layer(DbLive)("DbLive suite", (it) => {
  it.live("pings db", () => Effect.void);
  it.layer(NestedLive)("Nested layer", (it) => {
    it.effect("runs nested", () => Effect.void);
  });
});

test.layer(CacheLive)("CacheLive suite", (it) => {
  it.effect("reads cache", () => Effect.void);
});

layer(TestLive)((it) => {
  it.effect("unnamed layer case", () => Effect.void);
});
"#;

    let syms = ael_langs::builtins().extract_symbols(Path::new("src/user.test.ts"), source);
    let tests = syms.iter().filter(|s| s.is_test());
    let actual = tests.map(|s| s.qualified.clone()).collect::<BTreeSet<_>>();
    let mut expected = BTreeSet::new();
    for &(prefix, cases) in pairs![
        "userservice::" => "loads_user acquires_resource uses_live_clock live_scoped holds_invariant
            effect_prop scoped_prop live_prop scoped_live_prop focused_effect skipped_scoped
            failing_live parallel_test serial_test test_effect test_scoped test_live test_scopedlive
            test_effect_prop test_fails",
        "concurrent_suite::inner_serial::" => "runs_inside_modifiers",
        "userlive_layer::" => "creates_user edge_cases::rolls_back",
        "dblive_suite::" => "pings_db nested_layer::runs_nested",
        "cachelive_suite::" => "reads_cache",
        "" => "unnamed_layer_case",
    ] {
        for case in cases.split_whitespace() {
            expected.insert(format!("{prefix}{case}"));
        }
    }
    assert_eq!(actual, expected);

    let minimal = r#"it.effect("handles case", () => Effect.void);"#;
    for ext in ["mts", "cts", "js", "jsx", "mjs", "cjs"] {
        for suffix in ["test", "spec"] {
            let path = format!("src/foo.{suffix}.{ext}");
            let syms = ael_langs::builtins().extract_symbols(Path::new(&path), minimal);
            let mut tests = syms.iter().filter(|s| s.is_test());
            assert!(tests.any(|s| s.qualified == "handles_case"), "{path}");
        }
    }
    for path in ["src/foo.ts", "src/foo.mts", "src/foo.js"] {
        let syms = ael_langs::builtins().extract_symbols(Path::new(path), minimal);
        assert!(!syms.iter().any(SymbolSpan::is_test));
    }
}

#[test]
fn ts_distinguishes_effect_fn_definitions_from_invocations() {
    let source = r#"
export const applied = Effect.fn(function* (cb) { return cb() })(() => 42);
export const wrapped = Effect.fn(((cb) => cb()))(() => 42);
export const pipeline = Effect.fn("p")({}, value, () => 42);
export class Repo {
  find = Effect.fn("find")({ self: this }, /* body */ function* () { return this.id });
}
"#;
    let syms = ael_langs::builtins().extract_symbols(Path::new("repo.ts"), source);
    assert_decls(&syms, "+Const:applied +Const:wrapped +Const:pipeline");
    assert_eq!(
        find_sym(&syms, K::Method, "find").signature(),
        Some(r#"find = Effect.fn("find")({ self: this }, /* body */ function* ()"#)
    );
}

#[test]
fn ts_ordinary_generators_and_concurrent_suites() {
    let source = r#"
export const stream = function* () { yield 1 };
export class Repo { rows = function* () { yield 2 }; }
describe.concurrent("Readers", () => it("works", () => {}));
"#;
    let syms = ael_langs::builtins().extract_symbols(Path::new("repo.test.ts"), source);
    assert_eq!(
        find_sym(&syms, K::Function, "stream").signature(),
        Some("stream = function* ()")
    );
    assert_eq!(
        find_sym(&syms, K::Method, "rows").signature(),
        Some("rows = function* ()")
    );
    assert_decls(&syms, "Function:readers::works");
}

#[test]
fn ts_rejects_invalid_runner_and_suite_modifiers() {
    let source = r#"
it.effect.only.only("duplicate", fn);
it.prop.concurrent("invalid", fn);
test.concurrent.sequential("conflict", fn);
describe.skip.skip("ignored", () => it("leaf", fn));
describe.concurrent.only("valid", () => it.concurrent.skip("nested", fn));
"#;
    let syms = ael_langs::builtins().extract_symbols(Path::new("repo.test.ts"), source);
    assert_decls(
        &syms,
        "!duplicate !invalid !conflict Function:leaf Function:valid::nested",
    );
}

#[rstest]
#[case::named_aliases_and_default_clause(
    r#"import Default, { original as local, default as namedDefault, "x-y" as stringName } from 'pkg';"#,
    &[
        "default",
        "original",
        "x-y",
    ]
)]
#[case::type_declaration("import type { TypeName as Local } from 'pkg';", &["TypeName"])]
#[case::type_specifier("import { type TypeName, value as local } from 'pkg';", &["TypeName", "value"])]
#[case::default_clause("import Default from 'pkg';", &[])]
#[case::namespace("import * as Namespace from 'pkg';", &[])]
#[case::side_effect("import 'pkg';", &[])]
#[case::reexport("export { original as renamed } from 'pkg';", &[])]
#[case::dynamic("import('pkg');", &[])]
fn typescript_import_metadata_preserves_named_specifiers(
    #[case] source: &str,
    #[case] expected: &[&str],
) {
    let index = index_with(&[("consumer.ts", source)]);
    let mut imports = index.file_imports("consumer.ts");
    let span = imports.next().unwrap();
    assert!(imports.next().is_none());
    let language = span.import_ref().unwrap().language_id();
    assert_eq!(language.as_str(), "typescript");
    let names = index.file_named_imports("consumer.ts");
    let actual = names.into_iter().map(|named| {
        assert_eq!(named.span, span);
        assert_eq!(named.specifier, "pkg");
        named.symbol
    });
    assert!(actual.eq(expected.iter().copied()));
}
