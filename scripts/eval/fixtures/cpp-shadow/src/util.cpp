#include "util.hpp"

int total() { return 42; }

int with_param(int total) {
    // 'total' here is the parameter, not the global function
    return total + 1;
}

int with_local() {
    int total = 7;
    // 'total' here is the local variable, shadowing the global
    return total * 2;
}
