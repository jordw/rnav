#include "Vec.hpp"
#include <iostream>

int main() {
    Vec a(1, 2);
    Vec b(3, 4);
    Vec c = a + b;
    int m = c.magnitude_sq();
    std::cout << c.x << " " << c.y << " " << m << std::endl;
    return 0;
}
