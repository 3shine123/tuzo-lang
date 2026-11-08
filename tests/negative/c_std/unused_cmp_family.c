// unused-comparison family probe — clang side (mirror of unused_cmp_family.jeti).
//   clang -Wall -c tests/negative/c_std/unused_cmp_family.c -o /tmp/x.o
int main(void) {
    int a = 1;
    int b = 2;
    int c = 0;

    a == b;                  // ① equality result unused (clang col = the operator)
    a < b;                   // ② relational result unused
    (a == b);                // ③ parenthesized → -Wunused-value, a DIFFERENT family
    c = a == b;              // ④ value consumed → silent
    if (a == b) { c = 1; }   // ⑤ consumed by if → silent
    while (a == b) { break; }// ⑥ consumed by while → silent
    for (; ; a == b) { break; } // ⑦ discarded increment → comparison family
    return c;
}
