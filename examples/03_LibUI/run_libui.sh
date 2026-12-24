#!/bin/bash
# Build the libui-ng demo with TUIR/LLVM, link it, and run it.
#
# Requires: libui-ng built with meson (set LIBUI_DIR to your checkout)
#           tuzoc (built at ../../target/debug/tuzoc or ../../target/release/tuzoc)
set -e

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
TUZOLANG="$(cd "$SCRIPT_DIR/../.." && pwd)"

if [ -n "${TUZOC:-}" ]; then
    TUZOC="$TUZOC"
elif [ -x "$TUZOLANG/target/debug/tuzoc" ]; then
    TUZOC="$TUZOLANG/target/debug/tuzoc"
else
    TUZOC="$TUZOLANG/target/release/tuzoc"
fi

if [ -n "${LIBUI_DIR:-}" ]; then
    LIBUI="$LIBUI_DIR"
elif [ -d "$TUZOLANG/../libui-ng" ]; then
    LIBUI="$(cd "$TUZOLANG/../libui-ng" && pwd)"
else
    echo "Error: libui-ng not found. Set LIBUI_DIR to your libui-ng checkout." >&2
    exit 1
fi

LIBUI_LIB="$(cd "$LIBUI/build/meson-out" && pwd)"
BUILD="$(mktemp -d "${TMPDIR:-/tmp}/tuzo-libui.XXXXXX")"
trap 'rm -f "$BUILD/libui_demo.o" "$BUILD/libui_demo"; rmdir "$BUILD"' EXIT

FOUNDATION_A="$TUZOLANG/target/foundation/libtuzofoundation.a"
FOUNDATION_SLOTS="$TUZOLANG/target/foundation/libtuzofoundation.slots"
if [ ! -f "$FOUNDATION_A" ] || [ ! -f "$FOUNDATION_SLOTS" ]; then
    echo "==> Building libtuzofoundation.a (first run)..."
    TUZOC="$TUZOC" "$TUZOLANG/tools/build-foundation-lib.sh" >&2
fi

echo "==> Compile (tuzoc, TUIR/LLVM)..."
"$TUZOC" -c "$SCRIPT_DIR/libui_demo.tuzo" -o "$BUILD/libui_demo.o" \
    -I "$SCRIPT_DIR/include" -I "$LIBUI" --slots "$FOUNDATION_SLOTS"

echo "==> Link (clang)..."
# Weak metadata stubs in other members can satisfy references before the owner is loaded.
if [ "$(uname)" = "Darwin" ]; then
    FOUNDATION_LINK=(-Xlinker -force_load -Xlinker "$FOUNDATION_A" -framework Cocoa)
else
    FOUNDATION_LINK=(-Wl,--whole-archive "$FOUNDATION_A" -Wl,--no-whole-archive)
fi
RUNTIME_LINK=()
if [ "$(uname -s)" = Linux ]; then
    RUNTIME_LINK=(-lm -lBlocksRuntime)
    if [ "$(uname -m)" = aarch64 ]; then
        RUNTIME_LINK+=(-latomic)
    fi
fi

clang -std=c99 -fblocks -I "$TUZOLANG/include" \
    "$BUILD/libui_demo.o" "$TUZOLANG/include/tuzo/runtime.c" \
    "${FOUNDATION_LINK[@]}" -L "$LIBUI_LIB" -lui "-Wl,-rpath,$LIBUI_LIB" \
    "${RUNTIME_LINK[@]}" -o "$BUILD/libui_demo"

echo "==> Run..."
"$BUILD/libui_demo"
