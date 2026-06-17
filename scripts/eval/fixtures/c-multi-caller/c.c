#include "util.h"

int run_c(int n) {
    return helper(n) * helper(n + 1);
}
