#!/usr/bin/env bash
export LC_ALL=C
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
build=$(mktemp -d "${TMPDIR:-/tmp}/tuzo-fourway.XXXXXXXX")
trap 'rm -rf -- "$build"' EXIT

"${TUZOC:-$root/target/debug/tuzoc}" -c "$here/bridge.tuzo" -o "$build/tuzo.o"
clang++ -std=c++17 -c "$here/bridge.cpp" -o "$build/cpp.o"
rustc --edition=2024 --crate-type=lib --emit=obj -C opt-level=2 -C panic=abort \
    "$here/bridge.rs" -o "$build/rust.o"
swiftc -import-objc-header "$here/bridge.h" -c "$here/main.swift" -o "$build/swift.o"
clang -I "$root/include" -c "$root/include/tuzo/runtime.c" -o "$build/runtime.o"
swiftc "$build/swift.o" "$build/tuzo.o" "$build/cpp.o" "$build/rust.o" "$build/runtime.o" \
    -Xlinker -force_load -Xlinker "${TUZO_FOUNDATION_LIB:-$root/target/foundation/libtuzofoundation.a}" \
    -lc++ -o "$build/fourway"

"$build/fourway"
