// bad_cache.cpp 의 문제를 고친 코드
#include <immintrin.h>
#include <omp.h>

#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <string>
#include <utility>
#include <vector>

struct Bodies {
    std::vector<double> x;
    std::vector<double> mass;
};

struct Small {
    double x;
    double y;
    int id;
    bool alive;
};

struct SplitCounters {
    alignas(64) std::atomic<long> reads;
    alignas(64) std::atomic<long> writes;
};

double total(const Bodies& b) {
    double sum = 0;
#pragma omp simd reduction(+ : sum)
    for (size_t i = 0; i < b.mass.size(); i++) {
        sum += b.mass[i];
    }
    return sum;
}

void tally(const int* data, int n, long* hits) {
#pragma omp parallel
    {
        int tid = omp_get_thread_num();
        long mine = 0;
#pragma omp for
        for (int i = 0; i < n; i++) {
            if (data[i] > 0) mine++;
        }
        hits[tid] = mine;
    }
}

void add_aligned(const float* b) {
    alignas(32) float a[8] = {};
    __m256 x = _mm256_load_ps(a);
    __m256 y = _mm256_loadu_ps(b);
    _mm256_store_ps(a, _mm256_add_ps(x, y));
}

uint32_t load_u32(const uint8_t* buf) {
    uint32_t v;
    std::memcpy(&v, buf + 1, sizeof(v));
    return v;
}

void scale(float* a, int n) {
    for (int i = 0; i < n; i++) {
        a[i] = a[i] * 0.1f + 0.5;
    }
}

void normalize(std::vector<float>& v, float len) {
    const float inv = 1.f / std::sqrt(len);
    for (size_t i = 0; i < v.size(); i++) {
        v[i] = std::sqrt(v[i]) * inv;
    }
}

size_t longest(const std::vector<std::string>& names) {
    size_t best = 0;
    for (const auto& n : names) best = std::max(best, n.size());
    return best;
}

class Roster {
public:
    explicit Roster(std::vector<std::string> names) : names_(std::move(names)) {}
    size_t size() const { return names_.size(); }

private:
    std::vector<std::string> names_;
};

std::string upper(std::string s) {
    for (char& c : s) c = static_cast<char>(c - 32);
    return s;
}

double near(const std::vector<Small>& v) {
    double best = 1e9;
    for (const auto& s : v) {
        best = std::min(best, s.x * s.x + s.y * s.y);
    }
    return best;
}

int main() {
    Bodies b;
    SplitCounters c;
    std::vector<float> v(16);
    int one = 1;
    long hits[8] = {};
    c.reads.fetch_add(1);
    c.writes.fetch_add(1);
    tally(&one, 1, hits);
    add_aligned(v.data());
    scale(v.data(), 16);
    normalize(v, 2.f);
    std::cout << upper("a") << '\n';
    return static_cast<int>(total(b) + near({})) + static_cast<int>(longest({"a"}) + Roster({"a"}).size()) + static_cast<int>(load_u32(reinterpret_cast<const uint8_t*>(v.data())));
}
