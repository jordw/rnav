#include "Box.hpp"
#include <iostream>

int main() {
    Box b(3, 5);
    int a = area_of(b);
    std::cout << a << std::endl;
    return 0;
}
