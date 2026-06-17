#include <stdio.h>

static int helper(int x) {
    return x + 1;
}

int main(void) {
    int a = helper(1);
    int b = helper(2);
    int c = helper(3);
    int d = helper(4) + helper(5);
    int e = helper(helper(6));
    printf("%d %d %d %d %d\n", a, b, c, d, e);
    return 0;
}
