#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

cd "$(dirname "$0")/../.."
TUZOC="${TUZOC:-target/debug/tuzoc}"
FIXTURE="${1:-tests/fixtures/hello.tuzo}"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/tuzo_class_meta.XXXXXX")
trap 'rm -rf "$WORK"' EXIT

"$TUZOC" -tuir-backend llvm -S -emit-llvm "$FIXTURE" -o "$WORK/class.ll"

check_contains() {
    if [[ "$1" != *"$2"* ]]; then
        printf 'FAIL: missing LLVM metadata entry %s\n' "$2" >&2
        exit 1
    fi
}

metadata=$(grep -F '@"TUZO_CLASS_$_Student" = global' "$WORK/class.ll")
vtable=$(grep -F '@"TUZO_VTABLE_$_Student" = global' "$WORK/class.ll")
check_contains "$metadata" 'ptr @"TUZO_CLASS_$_NPObject"'
check_contains "$metadata" 'ptr @"TUZO_VTABLE_$_Student"'
check_contains "$metadata" 'ptr @"CL_NPObject$IM_dealloc$A_0"'
check_contains "$vtable" 'ptr @"CL_NPObject$IM_init$A_0"'
check_contains "$vtable" 'ptr @"CL_NPObject$IM_dealloc$A_0"'
check_contains "$vtable" 'ptr @"CL_Student$IM_grade$A_0"'
if [[ "$vtable" == *'$CM_'* ]]; then
    printf 'FAIL: class method in instance vtable\n' >&2
    exit 1
fi

"$TUZOC" -tuir-backend llvm "$FIXTURE" -o "$WORK/class"
"$WORK/class"
printf 'PASS: LLVM class metadata and instance vtable\n'
