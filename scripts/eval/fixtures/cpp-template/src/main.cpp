#include "Stack.hpp"
#include <iostream>

int main() {
    Stack<int> s;
    s.push(1);
    s.push(2);
    std::string a = serialize<int>(42);
    std::string b = serialize<bool>(true);
    std::cout << s.top() << " " << s.size() << " " << a << " " << b << std::endl;
    return 0;
}
