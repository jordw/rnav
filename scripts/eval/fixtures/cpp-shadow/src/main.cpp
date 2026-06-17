#include "util.hpp"
#include <iostream>

int main() {
    int a = total();
    int b = with_param(10);
    int c = with_local();
    std::cout << a << " " << b << " " << c << std::endl;
    return 0;
}
