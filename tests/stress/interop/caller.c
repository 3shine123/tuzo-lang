// caller.c — plain C host for three-way interop:
//   C calls native Tuzo methods through lib.h, and Tuzo calls C and ARM64 assembly.
// Native class metadata is initialized statically.
#include <stdio.h>
#include "lib.h"

// The bridge header declares method wrappers and class metadata.
extern int tuzo_add(int a, int b);

int main(void) {

    // ── 1. C → Tuzo free function (which links ARM64 asm) ──
    printf("[X1] tuzo_add(20,22) = %d (expect 42)\n", tuzo_add(20, 22));

    // ── 2. C → Tuzo object lifecycle ──
    // Allocate through runtime metadata, then initialize through the typed bridge.
    Calc *calc = (Calc *)CL_Calc$IM_init$A_0_bridge((Calc *)tuzo_alloc(&TUZO_CLASS_$_Calc));
    if (!calc) { printf("alloc/init failed\n"); return 1; }

    CL_Calc$IM_add$A_1_bridge(calc, 10);
    CL_Calc$IM_add$A_1_bridge(calc, 32);
    printf("[X2] total = %d (expect 42)\n", CL_Calc$IM_total$A_0_bridge(calc));

    // ── 3. C → Tuzo method → ARM64 asm ──
    printf("[X3] squareOf(9) via asm = %d (expect 81)\n",
           CL_Calc$IM_squareOf$A_1_bridge(calc, 9));

    // ── 4. C → Tuzo method → plain C helper ──
    printf("[X4] scale 6 by 7 via C helper = %d (expect 42)\n",
           CL_Calc$IM_scale$A_2$A_by_bridge(calc, 6, 7));

    // ── 5. C → Tuzo method that uses a block internally ──
    int r = CL_Calc$IM_mix$A_2$A_with_bridge(calc, 5, 8);
    printf("[X5] mix(5,with:8) = %d (expect 41), total now %d (expect 83)\n",
           r, CL_Calc$IM_total$A_0_bridge(calc));

    if (CL_Calc$CM_sum$A_2$A_with_bridge(19, 23) != 42) return 2;
    if (CL_Calc$IM_total$A_0_bridge(NULL) != 0) return 3;
    CL_Calc$IM_add$A_1_bridge(NULL, 7);
    if (r != 41 || CL_Calc$IM_total$A_0_bridge(calc) != 83) return 4;
    Calc *derived = (Calc *)tuzo_alloc(&TUZO_CLASS_$_DerivedCalc);
    if (CL_Calc$IM_total$A_0_bridge(derived) != 123) return 5;
    tuzo_release((NPObject *)derived);
    tuzo_release((NPObject *)calc);
    printf("=== interop done ===\n");
    return 0;
}
