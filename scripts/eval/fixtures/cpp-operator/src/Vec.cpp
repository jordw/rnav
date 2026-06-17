#include "Vec.hpp"

Vec Vec::add(const Vec& other) const {
    return Vec(x + other.x, y + other.y);
}

int Vec::magnitude_sq() const {
    return x * x + y * y;
}

Vec operator+(const Vec& a, const Vec& b) {
    return a.add(b);
}
