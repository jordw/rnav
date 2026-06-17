#ifndef BOX_HPP
#define BOX_HPP

class Box {
public:
    Box(int w, int h) : width(w), height(h) {}
    friend int area_of(const Box& b);
private:
    int width;
    int height;
};

int area_of(const Box& b);

#endif
