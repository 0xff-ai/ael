// @ael-label entry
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
