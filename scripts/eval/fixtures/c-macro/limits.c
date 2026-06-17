#include "limits.h"

int clamp(int x) {
    int hi = MAX_BUFFER;
    int lo = MIN_BUFFER;
    if (x > hi) return hi;
    if (x < lo) return lo;
    return x;
}
