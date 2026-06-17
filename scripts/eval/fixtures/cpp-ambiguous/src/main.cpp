#include "Foo.hpp"
#include "Bar.hpp"
#include <iostream>

int main() {
    Foo f;
    Bar b;
    std::cout << f.run() << " " << b.run() << std::endl;
    return 0;
}
