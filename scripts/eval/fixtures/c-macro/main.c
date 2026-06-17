#include "limits.h"
#include <stdio.h>

int main(void) {
    int v = MAX_BUFFER;
    printf("%d %d\n", clamp(v), clamp(0));
    return 0;
}
