#!/usr/bin/env bash
# Native LLVM smoke and execution coverage for compiler-extension fixtures.
set -euo pipefail
export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
tuzoc=${TUZOC:-$root/target/debug/tuzoc}
clang=${CLANG:-clang}
build=$(mktemp -d "${TMPDIR:-/tmp}/tuzo-extension-stress.XXXXXX")
trap 'rm -rf -- "$build"' EXIT

command -v "$tuzoc" >/dev/null || { printf 'Missing tuzoc: %s\n' "$tuzoc" >&2; exit 1; }
command -v "$clang" >/dev/null || { printf 'Missing Clang: %s\n' "$clang" >&2; exit 1; }

assert_output() {
    local name=$1 expected=$2 actual
    actual=$("$build/test")
    # The return address is process-specific. Require a nonzero address.
    if [[ $name == gcc_stress.tuzo ]]; then
        actual=$(printf '%s\n' "$actual" | sed -E 's/ ra=0x[[:xdigit:]]*[1-9a-fA-F][[:xdigit:]]* / ra=<address> /')
    fi
    if [[ $actual != "$expected" ]]; then
        printf 'FAIL %s\nexpected: %s\nactual:   %s\n' "$name" "$expected" "$actual" >&2
        return 1
    fi
}

run_case() {
    local source=$1 expected=$2 mode=clang name diagnostic line status
    shift 2
    if (( $# )); then
        mode=$1
        shift
    fi
    name=${source##*/}
    rm -f -- "$build/test"
    if "$tuzoc" -tuir-backend llvm -O0 "$source" -o "$build/test" 2>"$build/llvm.err"; then
        assert_output "$name" "$expected"
        printf 'PASS LLVM %s\n' "$name"
        return
    else
        status=$?
    fi
    if [[ $status != 1 ]]; then
        cat "$build/llvm.err" >&2
        return "$status"
    fi

    # Only known, fixture-specific diagnostics can select the legacy lane.
    # An additional or different error is a regression.
    local matched=0 known
    while IFS= read -r line; do
        [[ $line == *': error: '* || $line == 'error: '* ]] || continue
        printf '%s\n' "$line" >&2
        diagnostic=${line#*error: }
        known=0
        for expected_error in "$@"; do
            if [[ $diagnostic == "$expected_error" ]]; then
                known=1
                matched=1
                break
            fi
        done
        if [[ $known == 0 ]]; then
            cat "$build/llvm.err" >&2
            return 1
        fi
    done < "$build/llvm.err"
    if [[ $matched == 0 || -e $build/test ]]; then
        cat "$build/llvm.err" >&2
        return 1
    fi
    printf 'BLOCKED LLVM %s\n' "$name"
    if [[ ! -f $build/runtime.o ]]; then
        "$clang" -I "$root/include" -c "$root/include/tuzo/runtime.c" -o "$build/runtime.o" 2>"$build/legacy.err" || {
            cat "$build/legacy.err" >&2
            return 1
        }
    fi
    if ! { "$tuzoc" -rewrite-tuzo -backend "$mode" "$source" -o "$build/test.c" &&
           "$clang" -I "$root/include" "$build/test.c" "$build/runtime.o" -o "$build/test"; } 2>"$build/legacy.err"; then
        cat "$build/legacy.err" >&2
        return 1
    fi
    assert_output "$name" "$expected"
    printf 'PASS legacy %s (%s syntax mode, Clang C compiler)\n' "$name" "$mode"
}

fence='which is outside the TUIR C5 capability fence'
run_case "$here/clang_stress.tuzo" \
    'clang_stress: t2=2 a1=4 a2=16 e=2 cp=1 pc=16 clz=31 b32=44332211 tmp0=77 thru=42 z=5 v=(1,2,3,4) r=(42,9,7) ex=(7,8) helper=42 pureish=23129 modern=105 inl2=3 inl3=4 cst4=4 cst5=5 sgn6=6 sgn7=7' clang \
    "function \`pureish\` carries attribute \`noduplicate\`, $fence" \
    "function \`alloc_thing\` carries attribute \`returns_nonnull\`, $fence" \
    "function \`inl\` carries attribute \`gnu_inline\`, $fence"
run_case "$here/gcc_stress.tuzo" \
    'gcc_stress: t2=2 a1=4 a2=32 e=2 cp=1 ce=111 ffs=3 ctz=3 parity=1 pc=16 pc64=32 ra=<address> tmp0=55 thru=42 v=(1,2,3,4) r=(42,9,7) o1=2 cold=6 flat=7 nore=9 unseq=11 repro=13 o3=49 noundef=16 noipa=18 inl2=3 inl3=4 c4=4 c5=5 s6=6 s7=7' gcc \
    "function \`gcc_opt1\` carries attribute \`noclone\`, $fence" \
    "function \`noreorder_fn\` carries attribute \`no_reorder\`, $fence" \
    "function \`opt_o3\` carries attribute \`optimize (\"O3\" )\`, $fence" \
    "function \`noundef_fn\` carries attribute \`no_sanitize_undefined\`, $fence" \
    "function \`noipa_fn\` carries attribute \`noipa\`, $fence" \
    "function \`ginl\` carries attribute \`gnu_inline\`, $fence"

for source in "$here"/gaps/*.tuzo; do
    case ${source##*/} in
        02_*) run_case "$source" '' clang "typedef \`word8\` requires \`aligned\`, $fence" ;;
        05_*) run_case "$source" 0 ;;
        06_*) run_case "$source" '' clang 'parameter attributes are outside the TUIR slice' ;;
        08_*) run_case "$source" '4 0' ;;
        09_*) run_case "$source" 4042322160 ;;
        10_*) run_case "$source" 'hello world' ;;
        11_*) run_case "$source" 'hi 9' ;;
        12_*) run_case "$source" 3 ;;
        14_*) run_case "$source" '' clang "function \`helper\` carries attribute \`internal_linkage\`, $fence" ;;
        16_*) run_case "$source" 1 ;;
        17_*) run_case "$source" 60 ;;
        *) run_case "$source" '' ;;
    esac
done
