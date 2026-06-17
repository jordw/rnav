#ifndef WIDGET_H
#define WIDGET_H

struct Widget {
    int width;
    int height;
};

int widget_area(struct Widget *w);

#endif
