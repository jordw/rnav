#ifndef MATH_HPP
#define MATH_HPP

constexpr int square(int x) {
    return x * x;
}

constexpr int cube(int x) {
    return x * square(x);
}

#endif
