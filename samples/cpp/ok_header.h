// 선언과 inline 만 있는 헤더
#pragma once
#include <string>

extern int total_count;
constexpr int kLimit = 32;

inline int half_of(int x) { return x / 2; }

template <typename T>
T bigger(T a, T b) {
    return a > b ? a : b;
}

class Named {
public:
    const std::string& name() const { return name_; }

private:
    std::string name_;
};
