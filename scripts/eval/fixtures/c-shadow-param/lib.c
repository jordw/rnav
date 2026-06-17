#include "lib.h"

int compute(int x) {
    return x * 3;
}

/* Param named compute shadows the global compute. The param must
 * remain unchanged when the global function is renamed. */
int wrap_value(int compute) {
    return compute + 1;
}
