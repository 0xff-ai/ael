namespace n {
static __device__ void local();
class C { __device__ void hidden(); public: static __device__ void exposed();
protected: __device__ void derived(); };
struct S { __device__ void visible(); private: __device__ void secret(); };
}