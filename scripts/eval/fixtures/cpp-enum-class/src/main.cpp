#include "Color.hpp"
#include <iostream>

int main() {
    int a = describe_color(Color::Red);
    int b = describe_color(Color::Green);
    int c = describe_color(Color::Blue);
    std::cout << a << " " << b << " " << c << std::endl;
    return 0;
}
