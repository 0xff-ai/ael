use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{LanguageMaturity, Registry, RegistryBuilder, SymbolIndex, SymbolKind};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_cuda::register(&mut b);
    b.build()
});

#[test]
fn cuda_kernels_visibility_and_experimental_maturity() {
    let meta = REGISTRY
        .meta(REGISTRY.language_id("cuda").unwrap())
        .unwrap();
    assert_eq!(meta.maturity, LanguageMaturity::Experimental);

    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert(
        "kernels/reduce.cuh",
        r#"namespace gpu {
__device__ inline float warp_sum(float v) { return v; }
}
namespace {
__device__ float hidden_helper(float v) { return v; }
}
void host_only(float v) {}
"#,
    );
    index.insert(
        "kernels/reduce.cu",
        r#"__global__ void block_reduce(const float* in, float* out, int n) {
    // @ael-label shared_sync
    out[0] = in[0];
}
"#,
    );

    assert_eq!(index.file_imports("kernels/reduce.cu").count(), 0);
    let warp_sum = index.resolve("gpu::warp_sum").next().unwrap();
    assert_eq!(warp_sum.kind(), SymbolKind::Function);
    assert!(warp_sum.is_public());

    let hidden = index
        .file("kernels/reduce.cuh")
        .iter()
        .find(|s| s.name == "hidden_helper")
        .unwrap();
    assert!(!hidden.is_public());
    assert!(
        index
            .file("kernels/reduce.cuh")
            .iter()
            .all(|s| s.name != "host_only")
    );

    let kernel = index
        .file("kernels/reduce.cu")
        .iter()
        .find(|s| s.name == "block_reduce")
        .unwrap();
    assert_eq!(kernel.kind(), SymbolKind::Function);
    assert!(kernel.is_public());

    let labels = REGISTRY.extract_labels(
        Path::new("kernels/reduce.cu"),
        "__global__ void k() { // @ael-label shared_sync\n }",
    );
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].tag, "shared_sync");
}
