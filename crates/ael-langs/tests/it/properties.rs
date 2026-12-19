use ael_langs::SymbolIndex;
use hegel::{Database, TestCase, generators as gs};
use std::path::Path;

const PATHS: &[(&str, &str)] = &[
    ("src/lib.rs", "rust"),
    ("kernels/add.cu", "cuda"),
    ("kernels/add.cuh", "cuda"),
    ("src/Vault.sol", "solidity"),
    ("src/App.java", "java"),
    ("src/Service.cs", "csharp"),
    ("game/world.gd", "gdscript"),
    ("src/module.luau", "luau"),
    ("src/module.lua", "luau"),
    ("src/core.c", "c"),
    ("include/core.h", "c"),
    ("src/app.ts", "typescript"),
    ("src/view.tsx", "typescript"),
    ("pkg/service.go", "go"),
    ("app/worker.py", "python"),
];

fn lines(source: &str) -> Vec<(usize, usize)> {
    let mut offset = 0;
    source
        .split('\n')
        .map(|line| {
            let start = offset;
            let end = start + line.len();
            offset = end + 1;
            (start, end)
        })
        .collect()
}
fn assert_valid(path: &Path, source: &str) {
    let ranges = lines(source);
    let symbols = ael_langs::builtins().extract_symbols(path, source);
    assert_eq!(symbols, ael_langs::builtins().extract_symbols(path, source));
    for symbol in &symbols {
        let (start, end) = (symbol.start_line(), symbol.end_line());
        assert!(
            (1..=ranges.len()).contains(&start)
                && (1..=ranges.len()).contains(&end)
                && start <= end
        );
        let (a, _) = ranges[start - 1];
        let (_, b) = ranges[end - 1];
        assert!(
            a <= b && b <= source.len() && source.is_char_boundary(a) && source.is_char_boundary(b)
        );
        let _ = &source[a..b];
        if let Some(hash) = symbol.body_hash() {
            assert_eq!(hash.len(), 64);
            assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
    for label in ael_langs::builtins().extract_labels(path, source) {
        assert!((1..=ranges.len()).contains(&label.line));
        assert!(!label.tag.is_empty());
    }
}

#[hegel::test(database = Database::Disabled)]
fn arbitrary_utf8(tc: TestCase) {
    static SAMPLE_PATHS_CHECKED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    SAMPLE_PATHS_CHECKED.get_or_init(|| {
        for lang in ael_langs::builtins().languages().map(|m| m.id) {
            assert!(PATHS.iter().any(|(_, id)| *id == lang.as_str()), "{lang}");
        }
    });
    let (path, lang) = PATHS[tc.draw(gs::integers::<usize>().max_value(PATHS.len() - 1))];
    let path = Path::new(path);
    assert_eq!(
        ael_langs::builtins()
            .language_for_path(path)
            .unwrap()
            .id
            .as_str(),
        lang
    );
    assert_valid(path, &tc.draw(gs::text().max_size(400)));
}

#[hegel::test(database = Database::Disabled)]
fn multilingual_syntax(tc: TestCase) {
    let (path, lang) = PATHS[tc.draw(gs::integers::<usize>().max_value(PATHS.len() - 1))];
    let path = Path::new(path);
    let id = tc.draw(gs::from_regex("[a-z][a-z0-9_]{0,12}"));
    let comment = tc.draw(gs::text().max_size(80)).replace(['\r', '\n'], " ");
    let literal = tc
        .draw(gs::text().max_size(60))
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(['\r', '\n'], " ");
    let tag = tc.draw(gs::from_regex("[a-z][a-z0-9_-]{0,10}"));
    let marker = match lang {
        "gdscript" | "python" => "#",
        "luau" => "--",
        _ => "//",
    };
    let label = format!("{marker} {comment}\n{marker} @ael-label {tag}\n");
    let value = format!("\"{literal}\"");
    let source = match lang {
        "rust" => format!("{label}pub fn {id}() -> &'static str {{\n    {value}\n}}\n"),
        "cuda" => format!("{label}__global__ void {id}() {{}}\n"),
        "solidity" => format!(
            "contract Vault {{ {label}function {id}() external pure returns (string memory) {{ return unicode{value}; }} }}"
        ),
        "java" => format!("class App {{ {label}String {id}() {{ return {value}; }} }}"),
        "c" => format!("{label}const char *{id}(void) {{\n    return {value};\n}}\n"),
        "csharp" => format!(
            "{label}public class Sample {{\n    public void {id}() {{\n        var value = {value};\n    }}\n}}\n"
        ),
        "gdscript" => format!("{label}func {id}():\n    var value = {value}\n"),
        "luau" => format!("{label}local function {id}()\n    local value = {value}\nend\n"),
        "typescript" => {
            format!("{label}export function {id}(): string {{\n    return {value};\n}}\n")
        }
        "go" => format!("package sample\n{label}func {id}() string {{\n    return {value}\n}}\n"),
        "python" => format!("{label}def {id}():\n    return {value}\n"),
        _ => unreachable!(),
    };
    assert_valid(path, &source);
}

#[hegel::test(database = Database::Disabled)]
fn unsupported_extensions(tc: TestCase) {
    let paths = ["README.md", "notes.txt", "Cargo.toml", "data.json"];
    let path = paths[tc.draw(gs::integers::<usize>().max_value(paths.len() - 1))];
    let source = tc.draw(gs::text().max_size(200));
    assert!(
        ael_langs::builtins()
            .extract_symbols(Path::new(path), &source)
            .is_empty()
    );
    assert!(
        ael_langs::builtins()
            .extract_labels(Path::new(path), &source)
            .is_empty()
    );
}

#[test]
fn typescript_helpers_are_not_registered_tests() {
    let path = "tests/test-utils.ts";
    let source = "export function replacer() {}\nexport const test_helper = () => {};\nit('works', () => {});";
    let spans = ael_langs::builtins().extract_symbols(Path::new(path), source);
    assert_eq!(spans.iter().filter(|s| s.is_test()).count(), 1);
}

#[test]
fn rust_glob_distinguishes_variants_from_references() {
    let index = index_with![
        "src/lib.rs" => "mod shell; mod dry_run; mod keyword; pub use shell::Shell; pub use dry_run::DryRun;",
        "src/shell.rs" => "pub struct Shell;",
        "src/dry_run.rs" => "pub struct DryRun;",
        "src/keyword.rs" => "use super::*; enum Keyword { Shell, Run(DryRun) }",
    ];
    let targets: Vec<_> = index
        .file_imports("src/keyword.rs")
        .flat_map(|i| index.resolve_import_targets(i))
        .collect();
    assert!(targets.iter().any(|t| t == "src/dry_run.rs"), "{targets:?}");
    assert!(!targets.iter().any(|t| t == "src/shell.rs"), "{targets:?}");
}

#[test]
fn typescript_callable_exports_keep_wrapped_implementations() {
    let source = r#"
const impl = () => 1;
export const cast = impl as unknown as T;
export const checked = impl satisfies T;
export const grouped = (() => 2);
export const wrapped = wrap(impl);
export const inline = memo((x: number) => x);
export const data = (1 as number);
export const items = xs.map(x => x);
export const plain = () => 0;
"#;
    let spans = ael_langs::builtins().extract_symbols(Path::new("src/store.ts"), source);
    let functions: Vec<_> = spans
        .iter()
        .filter(|s| s.is_public_declaration() && s.kind().is_callable())
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        functions,
        ["cast", "checked", "grouped", "wrapped", "inline", "plain"]
    );
}

#[rstest::rstest]
fn cuda_symbols_and_labels(#[values("example.cu", "example.cuh")] file: &str) {
    let source = r#"// @ael-label entry
namespace ops {
template<class T> __global__ void add(T* x) { x[0]++; }
static __host__ __device__ __forceinline__ float score(float x) { return x; }
__device__ int *ptr(int n);
__device__ int data;
__device__ void (*callback)(int);
}
extern "C" __global__ void __launch_bounds__(128) run() {}
struct V { __device__ float operator[](int k) const { return k; } };
void launch() { ops::add<<<1,32>>>(nullptr); }
// __global__ void fake() {}
const char *s = "__device__ int bogus(); // @ael-label bogus";
"#;
    let path = Path::new(file);
    assert_eq!(
        ael_langs::builtins()
            .language_for_path(path)
            .unwrap()
            .id
            .as_str(),
        "cuda"
    );
    let symbols = ael_langs::builtins().extract_symbols(path, source);
    let labels = ael_langs::builtins().extract_labels(path, source);
    let declarations: Vec<_> = symbols.iter().filter(|s| s.as_decl().is_some()).collect();
    assert!(declarations.iter().map(|s| s.qualified.as_str()).eq([
        "ops::add",
        "ops::score",
        "ops::ptr",
        "run",
        "V::operator[]"
    ]));
    assert_eq!(declarations[0].span.start_line(), 3);
    assert!(!declarations[1].is_public());
    assert!(!declarations[2].is_definition());
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].tag, "entry");
    assert_eq!(labels[0].line, 1);
}

#[test]
fn cuda_index_disambiguates_namespaces_and_excludes_host_only_functions() {
    let repo = crate::support::TestRepo::non_git();
    repo.write("kernels/a.cu", "namespace a { __global__ void step() {} }")
        .write(
            "kernels/b.cuh",
            r#"
namespace b { __device__ inline void step() {} }
namespace { __device__ int local() { return 0; } }
__host__ void cpu() { __device__ void block_only(); }
#define GPU __global__
GPU void via_macro() {}
"#,
        );
    assert!(
        !ael_langs::builtins()
            .build_index(repo.root(), &[])
            .has_source()
    );
    let config = crate::language_config("cuda", &[]);
    let index = SymbolIndex::build_with_registry(repo.root(), &config, ael_langs::builtins());
    for (name, file) in [("a::step", "kernels/a.cu"), ("b::step", "kernels/b.cuh")] {
        let hits: Vec<_> = index.resolve(name).collect();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file.as_str(), file);
    }
    assert!(!index.resolve("local").next().unwrap().is_public());
    for name in ["cpu", "block_only", "via_macro"] {
        assert_eq!(index.resolve(name).count(), 0, "{name}");
    }
}
