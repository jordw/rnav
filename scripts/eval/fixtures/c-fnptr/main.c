#include "cmp.h"
#include <stdio.h>

int main(void) {
    cmp_fn fn = int_less;
    printf("%d\n", apply_cmp(fn, 3, 5));
    return 0;
}
