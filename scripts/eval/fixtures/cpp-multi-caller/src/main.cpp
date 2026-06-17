#include "core.hpp"
#include <iostream>

int run_a();
int run_b();
int run_c();

int main() {
    int t = run_a() + run_b() + run_c() + process(0);
    std::cout << t << std::endl;
    return 0;
}
