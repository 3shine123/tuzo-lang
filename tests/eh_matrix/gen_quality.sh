#!/usr/bin/env bash
export LC_ALL=C
# LLVM IR quality stats for default and explicit checked EH. Count lines that
# reference the EH flag as a guard-density proxy, not the number of branches.
# Neither mode may call setjmp/longjmp, and the two pure fixtures must have no
# EH flag references at all (including in while/do/for conditions).
# Usage: TUZOC=target/debug/tuzoc ./tests/eh_matrix/gen_quality.sh
set -u
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT"

TUZOC="${TUZOC:-$ROOT/target/debug/tuzoc}"
[[ -x "$TUZOC" ]] || { echo "error: tuzoc binary not found (build it, or set TUZOC=)" >&2; exit 2; }
WORK=$(mktemp -d "${TMPDIR:-/tmp}/tuzo_eh_quality.XXXXXX") || exit 2
trap 'rm -rf "$WORK"' EXIT

MODES=(default checked)
GOLD="tests/golden"
# label|file|optional flag
CASES=(
  "no_try|$GOLD/04_arc/retain_release.tuzo|"
  "single_try|$GOLD/15_exceptions/try_catch.tuzo|-fno-tuzo-arc"
  "foundation|$GOLD/13_foundation/04_npstring/npstring_test.tuzo|"
  "big_file|examples/01_JSONEditor/json_editor.tuzo|-fno-tuzo-arc"
  "c_superset|$GOLD/22_c_superset/c_superset.tuzo|"
  "freestanding|$GOLD/25_freestanding/freestanding.tuzo|-ffreestanding"
  "no_throw_plain|tests/eh_matrix/samples/no_throw_plain.tuzo|"
  "loops_pure|tests/eh_matrix/samples/loops_pure.tuzo|"
)

failed=0
printf '%-14s %-9s %8s %8s %8s %9s %8s\n' \
    "case" "mode" "IR lines" "guards" "setjmp" "IR bytes" "obj(s)"
printf -- '--------------------------------------------------------------------------\n'
for entry in "${CASES[@]}"; do
    IFS='|' read -r label file extra <<< "$entry"
    for m in "${MODES[@]}"; do
        args=(-tuir-backend llvm)
        [[ "$m" == checked ]] && args+=(-eh checked)
        [[ -n "$extra" ]] && args+=("$extra")
        out="$WORK/$label.$m.ll"
        if ! "$TUZOC" "${args[@]}" -S -emit-llvm -o "$out" "$file" >"$out.log" 2>&1 || [[ ! -s "$out" ]]; then
            printf '%-14s %-9s %s\n' "$label" "$m" "FAIL(IR)"
            cat "$out.log"
            failed=1
            continue
        fi
        lines=$(wc -l < "$out" | tr -d ' ')
        guards=$(grep -c '@__tuzo_eh_flag' "$out" || true)
        setj=$(grep -cE '@[^[:space:](]*(setjmp|longjmp)' "$out" || true)
        bytes=$(wc -c < "$out" | tr -d ' ')
        # Time IR -> object separately, using tuzoc's LLVM backend.
        obj_args=()
        [[ "$extra" == -ffreestanding ]] && obj_args+=(-ffreestanding)
        TIMEFORMAT='%R'
        if ! t=$( { time "$TUZOC" -x llvm-ir -c ${obj_args[@]+"${obj_args[@]}"} "$out" -o "$out.o" >"$out.obj.log" 2>&1; } 2>&1 ); then
            t="FAIL(obj)"
            failed=1
        fi
        printf '%-14s %-9s %8s %8s %8s %9s %8s\n' \
            "$label" "$m" "$lines" "$guards" "$setj" "$bytes" "$t"
        [[ "$t" != "FAIL(obj)" ]] || cat "$out.obj.log"
        if [[ "$setj" -ne 0 ]]; then
            echo "GATE FAIL $label / $m: $setj setjmp/longjmp references (expected 0)"
            failed=1
        fi
        case "$label" in
            no_throw_plain|loops_pure)
                if [[ "$guards" -eq 0 ]]; then
                    echo "GATE OK   $label / $m: 0 EH flag references"
                else
                    echo "GATE FAIL $label / $m: $guards EH flag references (expected 0)"
                    failed=1
                fi
                ;;
        esac
    done
    printf -- '--------------------------------------------------------------------------\n'
done
[[ $failed -eq 0 ]]
