// bad_kernel.cu 의 문제를 고친 코드
#include <cuda_runtime.h>

__global__ void shade_fast(float* out, const float* in, int n) {
    int i = threadIdx.x + blockIdx.x * blockDim.x;
    if (i < n) out[i] = in[i] * 0.3f;
}

__global__ void row_sum(float* out, const float* m, int width, int height) {
    int col = threadIdx.x;
    float s = 0.0f;
    for (int row = 0; row < height; row++) {
        s += m[row * width + col];
    }
    out[col] = s;
}

__global__ void move_all(float4* pos, const float4* vel, int n) {
    int i = threadIdx.x + blockIdx.x * blockDim.x;
    if (i >= n) return;
    pos[i].x += vel[i].x;
    pos[i].y += vel[i].y;
}

__global__ void wrap_fast(int* out, int n) {
    int i = threadIdx.x + blockIdx.x * blockDim.x;
    if (i < n) out[i] = i & 63;
}

void run_all(int steps, int n, cudaStream_t stream) {
    float* dev;
    float* host;
    if (cudaMallocHost(&host, sizeof(float) * n) != cudaSuccess) return;
    if (cudaMalloc(&dev, sizeof(float) * n) != cudaSuccess) {
        cudaFreeHost(host);
        return;
    }
    cudaMemcpyAsync(dev, host, sizeof(float) * n, cudaMemcpyHostToDevice, stream);
    for (int s = 0; s < steps; s++) {
        shade_fast<<<64, 256>>>(dev, dev, n);
    }
    cudaStreamSynchronize(stream);
    cudaFree(dev);
    cudaFreeHost(host);
}

int main() {
    float* d = nullptr;
    row_sum<<<1, 256>>>(d, d, 16, 16);
    move_all<<<1, 256>>>((float4*)d, (float4*)d, 16);
    wrap_fast<<<1, 256>>>((int*)d, 16);
    run_all(3, 1024, 0);
    return 0;
}
