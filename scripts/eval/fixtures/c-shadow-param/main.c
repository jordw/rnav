#include "lib.h"
#include <stdio.h>

int main(void) {
    int v = compute(5);
    int w = wrap_value(v);
    printf("%d\n", w);
    return 0;
}
