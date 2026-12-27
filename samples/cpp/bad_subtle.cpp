// 모양은 멀쩡해 보이는 C++ 실수
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <map>
#include <string>
#include <thread>
#include <vector>

std::size_t weigh(const std::map<std::string, std::string>& headers) {
    std::size_t total = 0;
    for (auto entry : headers)  // 기대: CopyCost
        total += entry.second.size();
    return total;
}

void banner(const std::string& text) {
    std::fprintf(stderr, text.c_str());  // 기대: FormatString
}

std::size_t labels(const std::map<int, std::vector<std::string>>& groups) {
    std::size_t n = 0;
    for (auto entry : groups)  // 기대: CopyCost
        n += entry.second.size();
    return n;
}

std::uint16_t short_length(const std::string& blob) {
    std::uint16_t n = blob.size();  // 기대: SizeMath
    return n;
}

void split_sum(const std::vector<long>& data, std::vector<long>& part, std::size_t workers) {
    std::vector<std::thread> pool;
    for (std::size_t t = 0; t < workers; ++t) {
        pool.emplace_back([&, t] {
            for (std::size_t i = t; i < data.size(); i += workers)
                part[t] += data[i];  // 기대: FalseSharing
        });
    }
    for (auto& th : pool)
        th.join();
}

int main(int argc, char** argv) {
    banner(argv[0]);
    std::vector<long> part(2);
    split_sum({1, 2}, part, 2);
    return static_cast<int>(weigh({{"a", "b"}})) + static_cast<int>(labels({})) + short_length("a") + argc;
}
