#!/usr/bin/env python3
"""Exercise the native LLVM C bridge with a separately compiled C caller."""
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
TUZOC = Path(os.environ.get("TUZOC", ROOT / "target/debug/tuzoc")).resolve()
CC = os.environ.get("CC", "clang")


def run(args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def main():
    os.environ["LC_ALL"] = "C"
    with tempfile.TemporaryDirectory(prefix="bridge-", dir=ROOT / "target") as tmp:
        work = Path(tmp)
        source = work / "library.tuzo"
        owner = work / "library.o"
        header = work / "bridge.h"
        native = [TUZOC, "-tuir-backend", "llvm"]
        source.write_text('''
@interface BridgeBase
- (int) value;
- (void) fail;
+ (int) sum:(int)a with:(int)b;
@end
@implementation BridgeBase
- (int) value { return 7; }
- (void) fail { @throw self; }
+ (int) sum:(int)a with:(int)b { return a + b; }
@end
@interface BridgeChild : BridgeBase
- (int) value;
@end
@implementation BridgeChild
- (int) value { return 99; }
@end
''')
        run([*native, "-c", source, "-o", owner,
             "-emit-bridge-header", header])
        declarations = header.read_text()
        assert "static inline" not in declarations
        assert "tuzo_BridgeBase_" not in declarations
        assert "CL_BridgeBase$CM_sum$A_2$A_with_bridge(int a, int b)" in declarations

        tuir = work / "library.tuir"
        llvm_ir = work / "library.ll"
        assembly = work / "library.s"
        # TUIR text mode does not accept -emit-bridge-header. Check the owner
        # methods there, and check the generated bridge bodies in LLVM and assembly.
        run([*native, "-S", "-emit-tuir", source, "-o", tuir])
        run([*native, "-S", "-emit-llvm", source, "-o", llvm_ir,
             "-emit-bridge-header", work / "llvm-bridge.h"])
        run([*native, "-S", source, "-o", assembly,
             "-emit-bridge-header", work / "assembly-bridge.h"])
        tuir_text = tuir.read_text()
        llvm_text = llvm_ir.read_text()
        assembly_text = assembly.read_text()
        for method in ("CL_BridgeBase$IM_value$A_0", "CL_BridgeBase$IM_fail$A_0",
                       "CL_BridgeBase$CM_sum$A_2$A_with", "CL_BridgeChild$IM_value$A_0"):
            assert re.search(rf'^function @\w+ "{re.escape(method)}" ', tuir_text, re.M), (
                f"native TUIR lacks owner method definition {method}"
            )
            bridge = re.escape(f"{method}_bridge")
            assert re.search(rf'^define [^\n]*@"?{bridge}"?\(', llvm_text, re.M), (
                f"native LLVM IR lacks bridge definition {method}_bridge"
            )
            assert re.search(rf'^\s*"?_?{bridge}"?:', assembly_text, re.M), (
                f"native assembly lacks bridge label {method}_bridge"
            )
        metadata = re.escape("TUZO_CLASS_$_BridgeChild")
        assert re.search(rf'^global @\w+ external %\w+ "{metadata}" ', tuir_text, re.M)
        assert re.search(rf'^@"?{metadata}"? = global ', llvm_text, re.M)
        assert re.search(rf'^\s*"?_?{metadata}"?:', assembly_text, re.M)
        caller = work / "caller.c"
        caller.write_text('''
#include "bridge.h"
extern NPClass TUZO_CLASS_$_BridgeChild;
int main(int argc, char **argv) {
    (void)argv;
    BridgeBase *object = (BridgeBase *)tuzo_alloc(&TUZO_CLASS_$_BridgeChild);
    if (!object) return 1;
    if (argc > 1) CL_BridgeBase$IM_fail$A_0_bridge(object);
    if (CL_BridgeBase$IM_value$A_0_bridge(object) != 99) return 2;
    if (CL_BridgeBase$IM_value$A_0_bridge(0) != 0) return 3;
    if (CL_BridgeBase$CM_sum$A_2$A_with_bridge(19, 23) != 42) return 4;
    tuzo_release((NPObject *)object);
    return 0;
}
''')
        binary = work / "caller"
        caller_object = work / "caller.o"
        run([CC, "-I", ROOT / "include", "-I", work,
             "-c", caller, "-o", caller_object])
        run([CC, "-I", ROOT / "include", owner, caller_object,
             ROOT / "include/tuzo/runtime.c", "-o", binary])
        run([binary])
        failed = subprocess.run([binary, "throw"], cwd=work, capture_output=True, text=True)
        assert failed.returncode != 0, "C boundary swallowed the Tuzo exception"
        assert "uncaught" in failed.stderr.lower(), failed.stderr
        # Check the compiler diagnostic in object-only mode, not a linker error.
        collision = work / "collision.tuzo"
        collision.write_text(source.read_text() +
                             '\nint CL_BridgeBase$IM_value$A_0_bridge(void) { return 0; }\n')
        conflict = subprocess.run(
            [*native, "-c", collision, "-o", work / "collision.o",
             "-emit-bridge-header", work / "collision.h"],
            capture_output=True, text=True,
        )
        assert conflict.returncode != 0, "bridge/C symbol conflict accepted"
        assert "bridge symbol conflict: `CL_BridgeBase$IM_value$A_0_bridge`" in conflict.stderr, (
            conflict.stderr
        )
    print("native LLVM bridge regression: TUIR, LLVM IR, assembly, override, nil, "
          "class method, checked EH, collision passed")


if __name__ == "__main__":
    main()
