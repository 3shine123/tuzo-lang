#!/usr/bin/env bash
export LC_ALL=C
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
build=$(mktemp -d "${TMPDIR:-/tmp}/tuzo-fourway.XXXXXXXX")
trap 'rm -rf -- "$build"' EXIT

tuzoc=${TUZOC:-$root/target/debug/tuzoc}
foundation=${TUZO_FOUNDATION_LIB:-$root/target/foundation/libtuzofoundation.a}
if [[ ${foundation##*/} != libtuzofoundation.a || ! -f $foundation || ! -f ${foundation%.a}.templates || ! -f ${foundation%.a}.slots ]]; then
    printf '%s\n' "Expected libtuzofoundation.a with its .templates and .slots sidecars: $foundation" >&2
    exit 1
fi
clang++ -std=c++17 -c "$here/bridge.cpp" -o "$build/cpp.o"
rustc --edition=2024 --crate-type=lib --emit=obj -C opt-level=2 -C panic=abort \
    "$here/bridge.rs" -o "$build/rust.o"
swiftc -import-objc-header "$here/bridge.h" -c "$here/main.swift" -o "$build/swift.o"

swift_paths=$(swiftc -print-target-info | python3 -c \
    'import json, sys; print("\n".join(json.load(sys.stdin)["paths"]["runtimeLibraryPaths"]))')
swift_lib_dirs=()
while IFS= read -r path; do
    swift_lib_dirs+=("-L$path")
done <<< "$swift_paths"

# Keep the Tuzo source in the final link so tuzoc can instantiate shipped templates.
for opt in O0 O2; do
    "$tuzoc" -tuir-backend llvm "-$opt" \
        "-L$(dirname "$foundation")" -ltuzofoundation \
        "${swift_lib_dirs[@]}" -lswiftCore -lc++ \
        "$here/bridge.tuzo" "$build/swift.o" "$build/cpp.o" "$build/rust.o" \
        -o "$build/fourway-$opt"
    "$build/fourway-$opt"
done
