#include "Shapes.hpp"
#include <iostream>
#include <string>

// Note: Widget implements both draw() and log_msg() interfaces.
// For documentation purposes we mention log_msg here too.
int main() {
    Widget w;
    Drawable* d = &w;
    Loggable* l = &w;
    std::string a = d->draw();
    std::string b = l->log_msg();
    std::string c = w.draw();
    std::string banner = "log_msg returned: ";
    std::cout << a << " " << b << " " << c << " " << banner << std::endl;
    return 0;
}
