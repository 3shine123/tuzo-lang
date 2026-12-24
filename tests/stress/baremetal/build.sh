#!/usr/bin/env bash
# Run native LLVM freestanding objects in a host harness with console stubs.
set -euo pipefail
export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
tuzoc=${TUZOC:-$root/target/debug/tuzoc}
clang=${CLANG:-clang}
platform_libs=()
if [[ $(uname -s) == Linux ]]; then
    platform_libs=(-lBlocksRuntime)
fi
build=$(mktemp -d "${TMPDIR:-/tmp}/tuzo-baremetal-stress.XXXXXX")
trap 'rm -rf -- "$build"' EXIT

# These C/assembly objects provide the runtime and host I/O. All Tuzo sources
# enter as native freestanding LLVM objects. The test executables use the host
# linker and libc for the console stubs.
"$clang" -I "$root/include" -D__TUZO_FREESTANDING -ffreestanding \
    -c "$root/include/tuzo/runtime_freestanding.c" -o "$build/runtime.o"
"$clang" -c "$here/helpers.c" -o "$build/helpers.o"
"$clang" -c "$here/asm_ext.s" -o "$build/asm.o"
printf '#define KERNEL_REFS 1\n#import "%s/kernel_semantics.tuzo"\n' "$here" > "$build/kernel_refs.tuzo"

run_case() {
    local source=$1 optimization=$2 name=${1##*/}
    shift 2
    printf '== native LLVM %s %s ==\n' "$name" "$optimization"
    "$tuzoc" -tuir-backend llvm -ffreestanding "$optimization" -c "$source" -o "$build/test.o" || return 1
    if [[ $name == kernel_semantics.tuzo ]]; then
        local undefined
        undefined=$(nm -u "$build/test.o") || return 1
        if [[ -n $undefined ]]; then
            printf 'Unexpected undefined symbols:\n%s\n' "$undefined" >&2
            return 1
        fi
    fi
    "$clang" "$build/test.o" "$@" "${platform_libs[@]}" -o "$build/test" || return 1
    if ! "$build/test" > "$build/output"; then
        cat "$build/output"
        printf 'FAIL %s %s: executable returned an error\n' "$name" "$optimization" >&2
        return 1
    fi
    cat "$build/output"
    case $name in
        baremetal_test.tuzo)
            if grep -Eq 'FAIL|unreachable' "$build/output" ||
                ! grep -Fxq '[A2] ext asm rotr(0xF000000F,4)=ff000000' "$build/output" ||
                ! grep -Fxq '[A3] asm goto: taken' "$build/output" ||
                ! grep -Fxq '[R7] weak zeroed OK' "$build/output" ||
                ! grep -Fxq '=== baremetal stress done ===' "$build/output"; then
                return 1
            fi
            ;;
        freestanding_features.tuzo)
            grep -Fxq 'freestanding features: 11/1919/19/105 PASS' "$build/output" || return 1
            ;;
    esac
    printf 'PASS %s %s\n' "$name" "$optimization"
}

failed=0
for optimization in -O0 -O2; do
    run_case "$here/kernel_semantics.tuzo" "$optimization" || failed=1
    run_case "$build/kernel_refs.tuzo" "$optimization" "$build/runtime.o" || failed=1
done
run_case "$here/baremetal_test.tuzo" -O0 "$build/runtime.o" "$build/helpers.o" "$build/asm.o" || failed=1
run_case "$here/freestanding_features.tuzo" -O0 "$build/runtime.o" "$build/helpers.o" || failed=1
exit "$failed"
