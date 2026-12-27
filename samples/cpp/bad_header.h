// 두 번 끼워 넣기를 막는 표시가 없는 헤더. 기대: HeaderHygiene
#include <iostream> // 기대: HeaderHygiene
#include <string>

using namespace std; // 기대: HeaderHygiene

int shared_count = 0; // 기대: HeaderHygiene

int twice_of(int x) { // 기대: HeaderHygiene
    return x * 2;
}
