#include "point.h"
#include <stdio.h>

int main(void) {
    Point p = make_point(3, 4);
    printf("%d\n", point_sum(p));
    return 0;
}
