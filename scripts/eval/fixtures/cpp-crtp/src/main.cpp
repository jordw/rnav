#include "Shape.hpp"
#include <iostream>

int main() {
    Square s(4);
    int d = s.describe();
    int a = s.area();
    std::cout << d << " " << a << std::endl;
    return 0;
}
