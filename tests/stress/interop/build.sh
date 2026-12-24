#!/usr/bin/env bash
export LC_ALL=C
# tests/stress/interop/build.sh
# Link a native Tuzo object, a C caller using the generated bridge header,
# a C helper, ARM64 assembly, and the Tuzo runtime.
set -euo pipefail
cd "$(dirname "$0")"

TUZOC=${TUZOC:-../../../target/debug/tuzoc}
BUILD=${BUILD:-../../../target/stress/interop}
INCLUDE=../../../include
mkdir -p "$BUILD"

echo "== compile Tuzo with LLVM and emit the C bridge header =="
"$TUZOC" --tuir-backend=llvm -c lib.tuzo -o "$BUILD/lib.o" -emit-bridge-header "$BUILD/lib.h"

echo "== compile C and assembly separately =="
clang -I"$INCLUDE" -I"$BUILD" -c caller.c -o "$BUILD/caller.o"
clang -c helper.c -o "$BUILD/helper.o"
clang -c asm_lib.s -o "$BUILD/asm.o"
clang -I"$INCLUDE" -Wno-deprecated-declarations -c "$INCLUDE/tuzo/runtime.c" -o "$BUILD/runtime.o"

echo "== link interop objects =="
platform_libs=()
if [ "$(uname -s)" = Linux ]; then
    platform_libs=(-lBlocksRuntime -lm -latomic)
fi
clang "$BUILD/lib.o" "$BUILD/caller.o" "$BUILD/helper.o" "$BUILD/asm.o" \
    "$BUILD/runtime.o" ${platform_libs[@]+"${platform_libs[@]}"} -o "$BUILD/interop_test"

echo "== run =="
"$BUILD/interop_test"
echo "exit=$?"
