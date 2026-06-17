#ifndef STACK_HPP
#define STACK_HPP
#include <vector>
#include <string>

template <class T>
class Stack {
public:
    void push(T v) { data.push_back(v); }
    T top() const { return data.back(); }
    std::size_t size() const { return data.size(); }
private:
    std::vector<T> data;
};

template <class T>
std::string serialize(T v) {
    return std::to_string(v);
}

template <>
inline std::string serialize<bool>(bool v) {
    return v ? "true" : "false";
}

#endif
