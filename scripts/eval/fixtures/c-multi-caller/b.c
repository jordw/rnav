#include "util.h"

int run_b(void) {
    int s = 0;
    for (int i = 0; i < 3; i++) {
        s += helper(i);
    }
    return s;
}
