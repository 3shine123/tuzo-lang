// caller.c — plain C host for three-way interop:
//   C (this file) → Tuzo (lib.c, via bridge header lib.h) → asm (asm_lib.s)
//   and Tuzo → C (helper.c) / Tuzo → asm directly.
// Build: see build.sh. main() must call tuzo_metaInit() first.
#include <stdio.h>
#include "lib.h"

// Free functions and class metadata are not bridged — declare manually;
// method wrappers use the full segmented symbol plus `_bridge`.
extern int tuzo_add(int a, int b);
extern NPClass TUZO_CLASS_$_Calc;
extern NPClass TUZO_CLASS_$_DerivedCalc;

int main(void) {
    tuzo_metaInit();   // required before any class use

    // ── 1. C → Tuzo free function (which links ARM64 asm) ──
    printf("[X1] tuzo_add(20,22) = %d (expect 42)\n", tuzo_add(20, 22));

    // ── 2. C → Tuzo object lifecycle ──
    // Allocate through runtime metadata, then initialize through the typed bridge.
    Calc *calc = (Calc *)T_Calc$IM_init$A_0_bridge((Calc *)tuzo_alloc(&TUZO_CLASS_$_Calc));
    if (!calc) { printf("alloc/init failed\n"); return 1; }

    T_Calc$IM_add$A_1_bridge(calc, 10);
    T_Calc$IM_add$A_1_bridge(calc, 32);
    printf("[X2] total = %d (expect 42)\n", T_Calc$IM_total$A_0_bridge(calc));

    // ── 3. C → Tuzo method → ARM64 asm ──
    printf("[X3] squareOf(9) via asm = %d (expect 81)\n",
           T_Calc$IM_squareOf$A_1_bridge(calc, 9));

    // ── 4. C → Tuzo method → plain C helper ──
    printf("[X4] scale 6 by 7 via C helper = %d (expect 42)\n",
           T_Calc$IM_scale$A_2$A_by_bridge(calc, 6, 7));

    // ── 5. C → Tuzo method that uses a block internally ──
    int r = T_Calc$IM_mix$A_2$A_with_bridge(calc, 5, 8);
    printf("[X5] mix(5,with:8) = %d (expect 41), total now %d (expect 83)\n",
           r, T_Calc$IM_total$A_0_bridge(calc));

    if (T_Calc$CM_sum$A_2$A_with_bridge(19, 23) != 42) return 2;
    if (T_Calc$IM_total$A_0_bridge(NULL) != 0) return 3;
    T_Calc$IM_add$A_1_bridge(NULL, 7);
    if (r != 41 || T_Calc$IM_total$A_0_bridge(calc) != 83) return 4;
    Calc *derived = (Calc *)tuzo_alloc(&TUZO_CLASS_$_DerivedCalc);
    if (T_Calc$IM_total$A_0_bridge(derived) != 123) return 5;
    tuzo_release((NPObject *)derived);
    tuzo_release((NPObject *)calc);
    printf("=== interop done ===\n");
    return 0;
}
