#!/usr/bin/env bash
export LC_ALL=C
# tests/golden/25_freestanding/build.sh
# Compile a freestanding LLVM object and link it with the host test harness.
set -euo pipefail
cd "$(dirname "$0")"

TUZOC=../../../target/debug/tuzoc
BUILD=build
mkdir -p "$BUILD"

echo "== emitting freestanding LLVM object =="
"$TUZOC" -tuir-backend llvm -ffreestanding -c freestanding.tuzo -o "$BUILD/freestanding.o"

echo "== compiling helpers =="
clang -I../../../include -U__TUZO_FREESTANDING \
    -D_FORTIFY_SOURCE=0 \
    -c helpers.c -o "$BUILD/helpers.o"

echo "== compiling bare-metal runtime (bump allocator) =="
clang -I../../../include -D__TUZO_FREESTANDING \
    -D_FORTIFY_SOURCE=0 \
    -c ../../../include/tuzo/runtime_freestanding.c -o "$BUILD/runtime_freestanding.o"

echo "== linking =="
clang "$BUILD/freestanding.o" "$BUILD/helpers.o" "$BUILD/runtime_freestanding.o" -o "$BUILD/freestanding"

echo "== running =="
"$BUILD/freestanding"
echo "exit=$?"