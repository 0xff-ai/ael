namespace b { __device__ inline void step() {} }
namespace { __device__ int local() { return 0; } }
__host__ void cpu() { __device__ void block_only(); }
#define GPU __global__
GPU void via_macro() {}
