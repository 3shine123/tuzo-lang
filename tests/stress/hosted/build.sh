#!/usr/bin/env bash
# This fixture uses Darwin arm64 assembly and requires in-process LLVM.
set -euo pipefail
export LC_ALL=C

HERE=$(cd -- "$(dirname -- "$0")" && pwd)
ROOT=$(cd -- "$HERE/../../.." && pwd)
TUZOC=${TUZOC:-$ROOT/target/debug/tuzoc}
LLVM_AS=${LLVM_AS:-llvm-as}
WORK=$(mktemp -d "${TMPDIR:-/tmp}/tuzo-hosted.XXXXXX")
trap 'rm -rf -- "$WORK"' EXIT

if [[ $(uname -s) != Darwin || $(uname -m) != arm64 ]]; then
    printf '%s\n' 'Hosted stress requires macOS arm64.' >&2
    exit 1
fi

expected=(
    '[C1] Point ==: 1  !=: 0  ptr==&obj: 1'
    '[P1] composed proto serialize=beef'
    '[B1] block(2,3)=10 mul-after=4'
    'square(9)=81 add3(1,2,3)=6 rotr=ff000000'
    '[E3] throws caught risky-fail'
    '[A1] inline mul(21)=441'
    '[ASY] result=43 (expect 43)'
    '=== hosted stress done ==='
)

for opt in O0 O2; do
    out="$WORK/hosted-$opt"
    args=(-tuir-backend llvm "-$opt" -I "$ROOT/include")
    "$TUZOC" "${args[@]}" -S -emit-llvm "$HERE/hosted_test.tuzo" -o "$out.ll"
    "$LLVM_AS" "$out.ll" -o "$out.bc"
    "$TUZOC" "${args[@]}" -native-link -asm "$HERE/asm_host.s" \
        "$HERE/hosted_test.tuzo" -o "$out"
    "$out" > "$out.stdout"

    output=$(<"$out.stdout")
    for marker in "${expected[@]}"; do
        if [[ $output != *"$marker"* ]]; then
            printf 'Hosted stress -%s: missing output: %s\n%s\n' "$opt" "$marker" "$output" >&2
            exit 1
        fi
    done
    printf 'Hosted stress -%s: LLVM IR assembled and native executable passed\n' "$opt"
done

diff -u "$WORK/hosted-O0.stdout" "$WORK/hosted-O2.stdout"
