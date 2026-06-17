#ifndef POINT_H
#define POINT_H

typedef struct PointS {
    int x;
    int y;
} Point;

Point make_point(int x, int y);
int point_sum(Point p);

#endif
