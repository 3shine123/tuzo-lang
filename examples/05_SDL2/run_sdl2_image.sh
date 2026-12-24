#!/bin/bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
TUZOC="${TUZOC:-$ROOT/target/debug/tuzoc}"
IMAGE="${1:-$SCRIPT_DIR/tuzo_tree_rings.bmp}"
ONCE="${2:-}"
if [ "${1:-}" = --once ]; then
    IMAGE="$SCRIPT_DIR/tuzo_tree_rings.bmp"
    ONCE=--once
fi
if [ "$#" -gt 2 ] || { [ -n "$ONCE" ] && [ "$ONCE" != --once ]; }; then
    echo "usage: $0 [image.bmp] [--once]" >&2
    exit 2
fi
BUILD="$(mktemp -d "${TMPDIR:-/tmp}/tuzo-sdl2.XXXXXX")"
trap 'rm -f "$BUILD/sdl2_image"; rmdir "$BUILD"' EXIT

if [ ! -f "$ROOT/target/debug/libtuzo.a" ]; then
    echo "Tuzo runtime archive is missing; build the workspace first" >&2
    exit 1
fi

if [ ! -f "$ROOT/target/foundation/libtuzofoundation.a" ]; then
    TUZOC="$TUZOC" "$ROOT/tools/build-foundation-lib.sh"
fi

pkg-config --exists sdl2 || { echo "SDL2 development files not found" >&2; exit 1; }

"$TUZOC" -tuir-backend llvm $(pkg-config --cflags sdl2) \
    "$ROOT/include/SDL2/SDL2.tuzo" "$SCRIPT_DIR/sdl2_image_lib.tuzo" "$SCRIPT_DIR/sdl2_image.tuzo" \
    $(pkg-config --libs-only-L --libs-only-l sdl2) -o "$BUILD/sdl2_image"
"$BUILD/sdl2_image" "$IMAGE" ${ONCE:+--once}
