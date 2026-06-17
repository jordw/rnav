#include "lib.h"
#include <stdio.h>

int notes_value(void);

int main(void) {
    int v = helper(5);
    printf("helper returned %d\n", v);
    printf("notes: %d\n", notes_value());
    return 0;
}
