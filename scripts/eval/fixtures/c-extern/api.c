#include "api.h"

int compute_total(int n) {
    int s = 0;
    for (int i = 0; i <= n; i++) s += i;
    return s;
}

int compute_double(int n) {
    return n + n;
}
