#!/usr/bin/env python3
"""Ptuzoble C bridge regression: compile a separate C caller and owner TU."""
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TUZOC = Path(os.environ.get("TUZOC", ROOT / "target/debug/tuzoc")).resolve()
CC = os.environ.get("CC", "clang")


def run(args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def main():
    os.environ["LC_ALL"] = "C"
    with tempfile.TemporaryDirectory(prefix="bridge-", dir=ROOT / "target") as tmp:
        work = Path(tmp)
        source = work / "library.tuzo"
        generated = work / "library.c"
        header = work / "bridge.h"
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
        run([TUZOC, "-rewrite-tuzo", source, "-o", generated,
             "-emit-bridge-header", header])
        declarations = header.read_text()
        assert "static inline" not in declarations
        assert "tuzo_BridgeBase_" not in declarations
        assert "T_BridgeBase$CM_sum$A_2$A_with_bridge(int a, int b)" in declarations
        caller = work / "caller.c"
        caller.write_text('''
#include "bridge.h"
extern NPClass TUZO_CLASS_$_BridgeChild;
int main(int argc, char **argv) {
    (void)argv;
    BridgeBase *object = (BridgeBase *)tuzo_alloc(&TUZO_CLASS_$_BridgeChild);
    if (!object) return 1;
    if (argc > 1) T_BridgeBase$IM_fail$A_0_bridge(object);
    if (T_BridgeBase$IM_value$A_0_bridge(object) != 99) return 2;
    if (T_BridgeBase$IM_value$A_0_bridge(0) != 0) return 3;
    if (T_BridgeBase$CM_sum$A_2$A_with_bridge(19, 23) != 42) return 4;
    tuzo_release((NPObject *)object);
    return 0;
}
''')
        binary = work / "caller"
        run([CC, "-I", ROOT / "include", "-I", work,
             "-include", "tuzo/runtime.h", generated, caller,
             ROOT / "include/tuzo/runtime.c", "-o", binary])
        run([binary])
        failed = subprocess.run([str(binary), "throw"], capture_output=True, text=True)
        assert failed.returncode != 0, "C boundary swallowed the Tuzo exception"
        assert "uncaught" in failed.stderr.lower(), failed.stderr
        # A user C function must not occupy a generated bridge's symbol.
        source.write_text(source.read_text() +
                          '\nint T_BridgeBase$IM_value$A_0_bridge(void) { return 0; }\n')
        conflict = subprocess.run([str(TUZOC), "-rewrite-tuzo", str(source),
                                   "-o", str(generated), "-emit-bridge-header", str(header)],
                                  capture_output=True, text=True)
        assert conflict.returncode != 0, "bridge/C symbol conflict accepted"
        assert "bridge symbol conflict" in conflict.stderr, conflict.stderr
    print("bridge regression: override, nil, class method, checked EH, collision passed")


if __name__ == "__main__":
    main()
