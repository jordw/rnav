#include "widget.h"
#include <stdio.h>

int main(void) {
    struct Widget w;
    w.width = 5;
    w.height = 10;
    printf("%d\n", widget_area(&w));
    return 0;
}
