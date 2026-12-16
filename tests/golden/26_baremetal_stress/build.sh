#!/usr/bin/env bash
export LC_ALL=C
# tests/golden/26_baremetal_stress/build.sh
set -euo pipefail
cd "$(dirname "$0")"

TUZOC=../../../target/debug/tuzoc
BUILD=build
mkdir -p "$BUILD"

echo "== emitting freestanding LLVM object =="
"$TUZOC" -tuir-backend llvm -ffreestanding -c stress.tuzo -o "$BUILD/stress.o"

echo "== compiling helpers (kputs, kputdec, ...) =="
clang -I../../../include -U__TUZO_FREESTANDING \
    -D_FORTIFY_SOURCE=0 \
    -c helpers.c -o "$BUILD/helpers.o"

echo "== compiling bare-metal runtime =="
clang -I../../../include -D__TUZO_FREESTANDING \
    -D_FORTIFY_SOURCE=0 \
    -c ../../../include/tuzo/runtime_freestanding.c -o "$BUILD/runtime_freestanding.o"

echo "== linking =="
clang "$BUILD/stress.o" "$BUILD/helpers.o" "$BUILD/runtime_freestanding.o" -o "$BUILD/stress"

echo "== running =="
"$BUILD/stress"
echo "exit=$?"