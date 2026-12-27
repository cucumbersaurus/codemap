// bad_lifetime.cpp 의 문제를 고친 코드
#include <cstdlib>
#include <iostream>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <vector>

struct Node {
    virtual ~Node() = default;
};
struct Leaf : Node {
    int r = 1;
};

std::string title(int id) { return "n" + std::to_string(id); }

void print_title(int id) {
    const std::string s = title(id);
    const char* p = s.c_str();
    std::cout << p << title(id).c_str();
}

size_t reuse(std::string s) {
    std::string t = std::move(s);
    s = "again";
    return s.size() + t.size();
}

int leaf_size(Node* n) {
    if (auto* c = dynamic_cast<Leaf*>(n)) return c->r;
    return 0;
}

int find_or(const std::map<int, int>& m, int key, int other) {
    auto it = m.find(key);
    if (it == m.end()) return other;
    return it->second;
}

int owned(int n) {
    auto data = std::make_unique<int[]>(16);
    if (n < 0) return -1;
    data[0] = n;
    return data[0];
}

void sweep(std::vector<int>& v) {
    for (auto it = v.begin(); it != v.end();) {
        if (*it == 0) {
            it = v.erase(it);
        } else {
            ++it;
        }
    }
}

void drop_first(std::vector<int>& v, int x) {
    for (auto it = v.begin(); it != v.end(); ++it) {
        if (*it == x) {
            v.erase(it);
            break;
        }
    }
}

int pairs(const std::vector<int>& v) {
    int n = 0;
    for (size_t i = 0; i + 1 < v.size(); i++) n += v[i] * v[i + 1];
    return n;
}

// #if 와 #else 는 하나만 컴파일된다
void release(int* p) {
#ifdef USE_DELETE
    delete p;
#else
    std::free(p);
#endif
}

// 같은 이름을 블록마다 다르게 쓴다
int shadow(int n) {
    int sum = 0;
    {
        int buf[2] = {1, 2};
        sum += buf[1];
    }
    for (int i = 0; i < n; i++) {
        int buf[4] = {1, 2, 3, 4};
        sum += buf[3];
    }
    return sum;
}

void put(std::map<int, std::unique_ptr<Leaf>>& m, std::unique_ptr<Leaf> p) {
    m[p->r] = std::move(p);
}

class Worker {
public:
    void run() {
        std::unique_lock<std::mutex> lk(work_);
        lk.unlock();
        issue();
        lk.lock();
    }
    void outer() {
        std::lock_guard<std::recursive_mutex> lk(again_);
        inner();
    }

private:
    void issue() { std::lock_guard<std::mutex> lk(work_); }
    void inner() { std::lock_guard<std::recursive_mutex> lk(again_); }
    std::mutex work_;
    std::recursive_mutex again_;
};

class Vault {
public:
    void deposit() {
        std::scoped_lock lock(accounts_, journal_);
        total_++;
    }
    void audit() {
        std::lock_guard<std::mutex> a(accounts_);
        std::lock_guard<std::mutex> b(journal_);
        total_--;
    }
    int read() {
        int copy = 0;
        {
            std::lock_guard<std::mutex> b(journal_);
            copy = total_;
        }
        std::lock_guard<std::mutex> a(accounts_);
        return copy;
    }

private:
    std::mutex accounts_, journal_;
    int total_ = 0;
};

int main() {
    Leaf c;
    Vault b;
    std::vector<int> v{1, 0};
    b.deposit();
    b.audit();
    sweep(v);
    drop_first(v, 1);
    print_title(1);
    release(nullptr);
    std::map<int, std::unique_ptr<Leaf>> m;
    put(m, std::make_unique<Leaf>());
    Worker w;
    w.run();
    w.outer();
    return leaf_size(&c) + find_or({}, 1, 2) + owned(1) + pairs(v) + shadow(2) + b.read() + static_cast<int>(reuse("a"));
}
