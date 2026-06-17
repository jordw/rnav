#include "lib.hpp"
#include <iostream>

int main() {
    int r = utils::compute(7);
    int n = deep::inner::nested_fn(2);
    std::cout << r << " " << n << std::endl;
    return 0;
}
