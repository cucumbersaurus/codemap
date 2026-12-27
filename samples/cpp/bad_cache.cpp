// 캐시, 정렬, 벡터화, 복사에서 시간을 흘리는 코드
#include <immintrin.h>
#include <omp.h>

#include <atomic>
#include <cmath>
#include <cstdint>
#include <iostream>
#include <string>
#include <vector>

struct Particle { // 기대: StructPadding
    char alive;
    double x;
    char kind;
    double vx;
    bool hit;
    double mass;
    double color[8];
};

struct Counters {
    std::atomic<long> reads;
    std::atomic<long> writes; // 기대: FalseSharing
};

double total_mass(const std::vector<Particle>& ps) {
    double sum = 0;
    for (size_t i = 0; i < ps.size(); i++) {
        sum += ps[i].mass; // 기대: VectorBlock, WideStruct
    }
    return sum;
}

void count(const int* data, int n, long* hits) {
#pragma omp parallel
    {
        int tid = omp_get_thread_num();
#pragma omp for
        for (int i = 0; i < n; i++) {
            if (data[i] > 0) hits[tid]++; // 기대: FalseSharing
        }
    }
}

void add8(float* a, const float* b) {
    __m256 x = _mm256_load_ps(a); // 기대: Alignment
    __m256 y = _mm256_loadu_ps(b);
    _mm256_storeu_ps(a, _mm256_add_ps(x, y));
}

uint32_t read_u32(const uint8_t* buf) {
    return *reinterpret_cast<const uint32_t*>(buf + 1); // 기대: Alignment
}

void smooth(float* a, int n) {
    for (int i = 1; i < n; i++) {
        a[i] = a[i] + a[i - 1]; // 기대: VectorBlock
    }
}

void scale(float* a, int n) {
    for (int i = 0; i < n; i++) {
        a[i] = a[i] * 0.1; // 기대: VectorBlock
    }
}

void normalize(std::vector<float>& v, float len) {
    for (size_t i = 0; i < v.size(); i++) {
        v[i] /= std::sqrt(len); // 기대: LoopWaste
    }
}

int longest(std::vector<std::string> names) { // 기대: CopyCost
    size_t best = 0;
    for (const auto& n : names) best = std::max(best, n.size());
    return static_cast<int>(best);
}

void show(const std::vector<std::string>& names) {
    for (auto n : names) { // 기대: CopyCost
        std::cout << n << std::endl; // 기대: LoopWaste
    }
}

void drain(std::vector<int>& queue) {
    while (!queue.empty()) {
        std::cout << queue.front();
        queue.erase(queue.begin()); // 기대: Quadratic
    }
}

int main() {
    std::vector<Particle> ps(10);
    std::vector<float> v(16);
    std::vector<int> q(3);
    Counters c;
    long hits[8] = {};
    c.reads.fetch_add(1);
    c.writes.fetch_add(1);
    count(q.data(), 3, hits);
    add8(v.data(), v.data() + 8);
    smooth(v.data(), 16);
    scale(v.data(), 16);
    normalize(v, 2.f);
    show({"a"});
    drain(q);
    return static_cast<int>(total_mass(ps)) + longest({"a"}) + static_cast<int>(read_u32(reinterpret_cast<uint8_t*>(v.data())));
}
