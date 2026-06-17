#ifndef CMP_H
#define CMP_H

typedef int (*cmp_fn)(int, int);

int apply_cmp(cmp_fn fn, int a, int b);
int int_less(int a, int b);

#endif
