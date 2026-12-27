// C++ 에서 수명과 잠금을 잘못 다루는 코드
#include <chrono>
#include <iostream>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

struct Shape {
    virtual ~Shape() = default;
};
struct Circle : Shape {
    int r = 1;
};

std::string make_name(int id) { return "n" + std::to_string(id); }

const char* name_of(int id) {
    const char* p = make_name(id).c_str(); // 기대: Lifetime
    return p;
}

const std::string& cached() {
    std::string s = "abc";
    return s; // 기대: Lifetime
}

size_t moved(std::string s) {
    std::string t = std::move(s);
    return s.size() + t.size(); // 기대: Lifetime
}

int radius(Shape* s) {
    auto* c = dynamic_cast<Circle*>(s);
    return c->r; // 기대: NullDeref
}

int lookup(const std::map<int, int>& m, int key) {
    auto it = m.find(key);
    return it->second; // 기대: NullDeref
}

int leak(int n) {
    int* data = new int[16];
    if (n < 0) return -1; // 기대: LeakPath
    data[0] = n;
    int r = data[0];
    delete[] data;
    return r;
}

void prune(std::vector<int>& v) {
    for (auto it = v.begin(); it != v.end(); ++it) {
        if (*it == 0) v.erase(it); // 기대: LoopMutation
    }
}

int last(const std::vector<int>& v) {
    int n = 0;
    for (size_t i = 0; i < v.size() - 1; i++) n += v[i]; // 기대: SizeMath
    return n;
}

class Bank {
public:
    void deposit() {
        std::lock_guard<std::mutex> a(accounts_);
        std::lock_guard<std::mutex> b(journal_); // 기대: LockOrder
        total_++;
    }
    void audit() {
        std::lock_guard<std::mutex> b(journal_);
        std::lock_guard<std::mutex> a(accounts_); // 기대: LockOrder
        total_--;
    }
    void slow() {
        std::lock_guard<std::mutex> a(accounts_);
        std::this_thread::sleep_for(std::chrono::seconds(1)); // 기대: LockHeld
    }

private:
    std::mutex accounts_, journal_;
    int total_ = 0;
};

void draw(int x, bool fill, bool border, bool shadow) { // 기대: BoolParams
    std::cout << x << fill << border << shadow;
}

int main() {
    Circle c;
    Bank b;
    std::vector<int> v{1, 0};
    b.deposit();
    b.audit();
    b.slow();
    prune(v);
    draw(1, true, false, true);
    std::cout << name_of(1) << cached() << moved("a");
    return radius(&c) + lookup({}, 1) + leak(1) + last(v);
}
