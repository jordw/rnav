#define M(x) \
    ((x) + 1)
#define DECL(name) \
    static int name(void) { return 0; } \
    struct name##_s { int a; }
struct s { int a; };
static int f(void) {
    return 0;
}
