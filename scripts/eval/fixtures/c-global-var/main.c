#include "counter.h"
#include <stdio.h>

int main(void) {
    bump_counter();
    bump_counter();
    bump_counter();
    printf("%d\n", global_counter);
    return 0;
}
