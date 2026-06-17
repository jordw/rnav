#include "util.h"
#include <stdio.h>

extern int call_square(int n);

int main(void) {
    printf("%d\n", square(5));
    printf("%d\n", call_square(7));
    return 0;
}
