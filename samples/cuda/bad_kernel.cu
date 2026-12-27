// GPU 를 놀리거나 느리게 쓰는 코드
#include <cuda_runtime.h>
#include <stdlib.h>

struct Body {
    float x, y, z, mass;
};

__global__ void shade(float* out, const float* in, int n) {
    int i = threadIdx.x + blockIdx.x * blockDim.x;
    if (i < n) out[i] = in[i] * 0.3; // 기대: KernelCost
}

__global__ void column_sum(float* out, const float* m, int width, int height) {
    int col = threadIdx.x;
    float s = 0.0f;
    for (int row = 0; row < height; row++) {
        s += m[col * height + row]; // 기대: KernelCost
    }
    out[col] = s;
}

__global__ void weigh(float* out, const Body* bodies, int n) {
    int i = threadIdx.x + blockIdx.x * blockDim.x;
    if (i < n) out[i] = bodies[i].mass; // 기대: KernelCost
}

__global__ void wrap(int* out, int n, int period) {
    int i = threadIdx.x + blockIdx.x * blockDim.x;
    if (i < n) out[i] = i % period; // 기대: KernelCost
}

void run(int steps, int n) {
    float* host = (float*)malloc(sizeof(float) * n); // 기대: SizeMath
    if (!host) return;
    for (int s = 0; s < steps; s++) {
        float* dev;
        cudaMalloc(&dev, sizeof(float) * n); // 기대: GpuHabit, IgnoredResult
        cudaMemcpy(dev, host, sizeof(float) * n, cudaMemcpyHostToDevice); // 기대: GpuHabit
        shade<<<64, 256>>>(dev, dev, n);
        cudaFree(dev); // 기대: GpuHabit
    }
    free(host);
}

void send(float* dev, int n, cudaStream_t stream) {
    float* host = (float*)malloc(sizeof(float) * n); // 기대: SizeMath
    if (!host) return;
    cudaMemcpyAsync(dev, host, sizeof(float) * n, cudaMemcpyHostToDevice, stream); // 기대: GpuHabit
    cudaStreamSynchronize(stream);
    free(host);
}

int main() {
    float* d = nullptr;
    column_sum<<<1, 256>>>(d, d, 16, 16);
    weigh<<<1, 256>>>(d, (const Body*)d, 16);
    wrap<<<1, 256>>>((int*)d, 16, 7);
    run(3, 1024);
    send(d, 1024, 0);
    return 0;
}

__global__ void exposure(float* img, int n, float gain) {
    int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n)
        img[i] = img[i] * gain * 0.5;  // 기대: KernelCost
}

__global__ void bucket(const int* keys, int* out, int n, int buckets) {
    int i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i < n)
        out[i] = keys[i] / buckets;  // 기대: KernelCost
}
