#include "color.h"
#include <stdio.h>

int main(void) {
    enum Color c = GREEN;
    printf("%d\n", color_code(c));
    printf("%d\n", color_code(RED));
    return 0;
}
