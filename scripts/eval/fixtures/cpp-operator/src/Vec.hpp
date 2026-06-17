#ifndef VEC_HPP
#define VEC_HPP

class Vec {
public:
    int x;
    int y;
    Vec(int a, int b) : x(a), y(b) {}
    Vec add(const Vec& other) const;
    int magnitude_sq() const;
};

Vec operator+(const Vec& a, const Vec& b);

#endif
