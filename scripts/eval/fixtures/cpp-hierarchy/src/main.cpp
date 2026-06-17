#include "Greeter.hpp"
#include <iostream>
#include <memory>

int main() {
    std::unique_ptr<IGreeter> g = std::make_unique<Hi>();
    Hi h;
    Loud l;
    int r1 = g->greet().length();
    int r2 = l.greet().length();
    int r3 = h.tag().length();
    std::cout << r1 << " " << r2 << " " << r3 << std::endl;
    return 0;
}
