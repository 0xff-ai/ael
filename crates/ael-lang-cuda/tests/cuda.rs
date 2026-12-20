use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{IndexConfig, Registry, RegistryBuilder};
use ael_testkit::TestRepo;
use rstest::rstest;

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_cuda::register(&mut b);
    b.build()
});

#[rstest]
#[case("app.cu", ("__device__ void x(),y(int);", "__device__ void x(),y(float);"))]
fn cuda_sibling_signatures_isolate_changes(#[case] file: &str, #[case] pair: (&str, &str)) {
    let a = REGISTRY.extract_symbols(file.as_ref(), pair.0);
    let b = REGISTRY.extract_symbols(file.as_ref(), pair.1);
    assert_eq!(
        ael_ast::test_support::contract_hash(&a, "x"),
        ael_ast::test_support::contract_hash(&b, "x"),
    );
    assert_ne!(
        ael_ast::test_support::contract_hash(&a, "y"),
        ael_ast::test_support::contract_hash(&b, "y"),
    );
}

#[test]
fn cuda_member_access() {
    let source = "namespace n {
static __device__ void local();
class C { __device__ void hidden(); public: static __device__ void exposed();
protected: __device__ void derived(); };
struct S { __device__ void visible(); private: __device__ void secret(); };
}";
    let spans = REGISTRY.extract_symbols("app.cu".as_ref(), source);
    let public = "n::C::exposed n::S::visible";
    let hidden = "n::local n::C::hidden n::C::derived n::S::secret";
    for (names, visible) in [(public, true), (hidden, false)] {
        for name in names.split_whitespace() {
            let s = spans.iter().find(|s| s.qualified == name).unwrap();
            assert_eq!(s.is_public(), visible, "{name}");
        }
    }
}

#[rstest]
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
        REGISTRY.language_for_path(path).unwrap().id.as_str(),
        "cuda"
    );
    let symbols = REGISTRY.extract_symbols(path, source);
    let labels = REGISTRY.extract_labels(path, source);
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
    let repo = TestRepo::non_git();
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
    assert!(!REGISTRY.build_index(repo.root(), &[]).has_source());
    let config = IndexConfig::from_exclude_patterns_in(REGISTRY.schema(), &[])
        .with_languages(REGISTRY.bind_languages(&["cuda".into()].into()).unwrap());
    let index = ael_ast::SymbolIndex::build_with_registry(repo.root(), &config, &REGISTRY);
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
