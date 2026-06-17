#include "math.hpp"
#include <iostream>

int main() {
    constexpr int a = square(4);
    constexpr int b = cube(3);
    int dyn = square(5);
    std::cout << a << " " << b << " " << dyn << std::endl;
    return 0;
}
