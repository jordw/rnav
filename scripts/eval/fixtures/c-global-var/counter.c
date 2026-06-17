#include "counter.h"

int global_counter = 0;

void bump_counter(void) {
    global_counter += 1;
}
