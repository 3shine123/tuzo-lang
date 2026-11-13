#!/bin/bash
# examples/03_LibUI/run_libui.sh — transpile, compile, link, run the libui-ng demo.
#
# Pure Tuzo: the only sources are .tuzo/.htu files. The demo inlines the wrapper
# (include/LibUI.tuzo → one .c file), which is compiled and linked with the
# Tuzo runtime — no hand-written .c/.m files anywhere.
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

BUILD=/tmp/libui_build
rm -rf "$BUILD"
mkdir -p "$BUILD"

# Precompiled Foundation mode: the demo imports Foundation.htu (declarations
# only) and links the archive — the recommended multi-TU shape. Build it once
# if it is not there yet.
FOUNDATION_A="$TUZOLANG/target/foundation/libtuzofoundation.a"
if [ ! -f "$FOUNDATION_A" ]; then
    echo "==> Building libtuzofoundation.a (first run)..."
    "$TUZOLANG/tools/build-foundation-lib.sh" >&2
fi

echo "==> Transpile (tuzoc)..."
"$TUZOC" -rewrite-tuzo "$SCRIPT_DIR/libui_demo.tuzo" -o "$BUILD/libui_demo.c" \
    -I "$SCRIPT_DIR/include" -I "$LIBUI"

echo "==> Compile + link (clang)..."
FLAGS="-std=c99 -fblocks -w"
INCLUDES=(-I "$TUZOLANG/include" -I "$TUZOLANG/include/Foundation" -I "$LIBUI")
if [ "$(uname)" = "Darwin" ]; then
    FRAMEWORKS=(-framework Cocoa)
else
    FRAMEWORKS=()
fi

clang $FLAGS "${INCLUDES[@]}" \
    -x c "$BUILD/libui_demo.c" \
    "$TUZOLANG/include/tuzo/runtime.c" \
    -x none "$FOUNDATION_A" \
    -L "$LIBUI/build/meson-out" -lui \
    -Wl,-rpath,"$LIBUI/build/meson-out" \
    "${FRAMEWORKS[@]}" \
    -o "$BUILD/libui_demo"

echo "==> Run..."
"$BUILD/libui_demo"
