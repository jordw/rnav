#include "util.h"
#include <stdio.h>

int run_a(void);
int run_b(void);
int run_c(int n);

int main(void) {
    int total = run_a() + run_b() + run_c(2) + helper(0);
    printf("%d\n", total);
    return 0;
}
