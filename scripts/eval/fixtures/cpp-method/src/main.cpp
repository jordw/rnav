#include "Counter.hpp"
#include <iostream>

int main() {
    Counter c = Counter::make(3);
    c.increment();
    c.increment();
    c.decrement();
    int r = c.value();
    int d = c.doubled();
    std::cout << r << " " << d << std::endl;
    return 0;
}
