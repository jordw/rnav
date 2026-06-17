#ifndef SHAPE_HPP
#define SHAPE_HPP

template <class Derived>
class Shape {
public:
    int describe() const {
        return static_cast<const Derived*>(this)->area();
    }
};

class Square : public Shape<Square> {
public:
    int side;
    Square(int s) : side(s) {}
    int area() const { return side * side; }
};

#endif
