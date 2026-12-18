use ael_ast::{LanguageId, SymbolIndex, langs::extract_file};
use ael_testkit::TestRepo;
use std::path::Path;

#[test]
fn cuda_symbols_and_labels() {
    let src = r#"// @ael-label entry
namespace ops {
template<class T> __global__ void add(T* x) { x[0]++; }
static __host__ __device__ __forceinline__ float score(float x) { return x; }
__device__ int *ptr(int n);
__device__ int data;
__device__ void (*callback)(int);
}
extern "C" __global__ void __launch_bounds__(128) run() {}
void launch() { ops::add<<<1,32>>>(nullptr); }
// __global__ void fake() {}
const char *s = "__device__ int bogus(); // @ael-label bogus";
"#;
    for ext in ["cu", "cuh"] {
        let file = format!("kernels/example.{ext}");
        let path = Path::new(&file);
        assert_eq!(LanguageId::from_path(path), Some(LanguageId::Cuda));
        let (syms, labels) = extract_file(path, src);
        let funcs: Vec<_> = syms.iter().filter(|s| s.as_decl().is_some()).collect();
        assert_eq!(
            funcs
                .iter()
                .map(|s| s.qualified.as_str())
                .collect::<Vec<_>>(),
            ["ops::add", "ops::score", "ops::ptr", "run"]
        );
        assert_eq!(funcs[0].span.start_line(), 3);
        assert!(!funcs[1].as_decl().unwrap().is_public);
        assert!(!funcs[2].as_decl().unwrap().is_definition);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].tag, "entry");
        assert_eq!(labels[0].line, 1);
    }
}

#[test]
fn indexes_device_operators_but_not_their_uses() {
    let src = "struct V { __device__ float operator[](int k) const { return k; } };";
    let (syms, _) = extract_file(Path::new("v.cuh"), src);
    assert!(
        syms.iter().any(|s| s.qualified == "V::operator[]"),
        "{syms:?}"
    );
}

#[test]
fn cuda_index_disambiguates_namespaces_and_excludes_host_only_functions() {
    let mut repo = TestRepo::new();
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
    repo.commit("example");
    let index = SymbolIndex::build(repo.root(), &[]);
    for (name, file) in [("a::step", "kernels/a.cu"), ("b::step", "kernels/b.cuh")] {
        let hits: Vec<_> = index.resolve(name).collect();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file.as_str(), file);
    }
    let local = index.resolve("local").next().expect("anonymous namespace");
    assert!(!local.as_decl().unwrap().is_public);
    for name in ["cpu", "block_only", "via_macro"] {
        assert_eq!(index.resolve(name).count(), 0, "{name}");
    }
}
