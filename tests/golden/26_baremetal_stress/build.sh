#!/usr/bin/env bash
export LC_ALL=C
# tests/golden/26_baremetal_stress/build.sh
set -euo pipefail
cd "$(dirname "$0")"

TUZOC=../../../target/debug/tuzoc
BUILD=build
mkdir -p "$BUILD"

echo "== transpiling =="
"$TUZOC" -rewrite-tuzo -ffreestanding -o "$BUILD/stress.c" stress.tuzo

echo "== compiling transpiled C =="
clang -I../../../include -include tuzo/runtime.h \
    -D_FORTIFY_SOURCE=0 -Wno-unused-variable \
    -c "$BUILD/stress.c" -o "$BUILD/stress.o"

echo "== compiling helpers (kputs, kputdec, ...) =="
clang -I../../../include -U__TUZO_FREESTANDING \
    -D_FORTIFY_SOURCE=0 \
    -c helpers.c -o "$BUILD/helpers.o"

echo "== compiling bare-metal runtime =="
clang -I../../../include -U__TUZO_FREESTANDING \
    -D_FORTIFY_SOURCE=0 \
    -c ../../../include/tuzo/runtime_freestanding.c -o "$BUILD/runtime_freestanding.o"

echo "== linking =="
clang "$BUILD/stress.o" "$BUILD/helpers.o" "$BUILD/runtime_freestanding.o" -o "$BUILD/stress"

echo "== running =="
"$BUILD/stress"
echo "exit=$?"