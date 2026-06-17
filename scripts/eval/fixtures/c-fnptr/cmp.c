#include "cmp.h"

int apply_cmp(cmp_fn fn, int a, int b) {
    return fn(a, b);
}

int int_less(int a, int b) {
    return a < b ? 1 : 0;
}
