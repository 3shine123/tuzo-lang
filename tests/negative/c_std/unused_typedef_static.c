// unused typedef / unused function family probe — clang side.
// Measure: clang -Wall -fsyntax-only tests/negative/c_std/unused_typedef_static.c
// Block-scope aliases only (`-Wunused-local-typedef`); static functions with
// internal linkage (`-Wunused-function`), blamed at the definition.
typedef int file_scope_t;

static int never_called(int x) { return x + 1; }

static int called_once(int x) { return x * 2; }

static int via_ptr(int x) { return x; }

static int proto_then_def(int);

static int proto_then_def(int x) { return x; }

static inline int inline_unused(int x) { return x; }

int main(void) {
    int a = called_once(3);
    int (*fp)(int) = via_ptr;
    int b = fp(1);
    {
        typedef int inner_t;
        int v = a;
        v = v + 1;
        b += v;
    }
    typedef int local_t;
    typedef unsigned long pt_t;
    typedef struct Pair { int x; int y; } pair_t;
    typedef long sz_t;
    int s = (int)sizeof(sz_t);
    b += s;
    return a + b;
}
