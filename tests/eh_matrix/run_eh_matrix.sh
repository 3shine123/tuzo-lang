#!/usr/bin/env bash
export LC_ALL=C
# LLVM checked-EH acceptance matrix. Compare the shipped default with explicit
# -eh checked for every scenario, including stdout, stderr, and exit status.
# Usage: TUZOC=target/debug/tuzoc ./tests/eh_matrix/run_eh_matrix.sh
set -u
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$ROOT"

TUZOC="${TUZOC:-$ROOT/target/debug/tuzoc}"
if [[ ! -x "$TUZOC" ]]; then
    echo "error: tuzoc binary not found (build it, or set TUZOC=)" >&2
    exit 2
fi
TUZOC_ABS="$(cd "$(dirname "$TUZOC")" && pwd)/$(basename "$TUZOC")"
# Handwritten C helpers and the freestanding runtime still need a C compiler.
CC="${CC:-clang}"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/tuzo_eh_matrix.XXXXXX") || exit 2
trap 'rm -rf "$WORK"' EXIT
ROWS="$WORK/rows.txt"
: > "$ROWS"
MODES=(default checked)

eh_argv() {
    EH_ARGV=(-tuir-backend llvm)
    [[ "$1" == checked ]] && EH_ARGV+=(-eh checked)
    return 0
}
record() { printf '%s|%s|%s\n' "$1" "$2" "$3" >> "$ROWS"; }

# Ignore trailing blank lines, including a missing final newline in goldens.
same_output() {
    diff -q <(norm_tail "$1") <(norm_tail "$2") >/dev/null 2>&1
}
norm_tail() {
    awk '{L[n++]=$0} END{while(n>0 && L[n-1]=="") n--; for(i=0;i<n;i++) print L[i]}' "$1"
}
show_failure() {
    echo "  ! $1 / $2 — $3"
    [[ ! -s "$4" ]] || cat "$4"
}
report_scene() {
    local scene="$1"
    if ! diff -q "$WORK/$scene.default.rc" "$WORK/$scene.checked.rc" >/dev/null 2>&1 \
    || ! diff -q "$WORK/$scene.default.stdout" "$WORK/$scene.checked.stdout" >/dev/null 2>&1 \
    || ! diff -q "$WORK/$scene.default.stderr" "$WORK/$scene.checked.stderr" >/dev/null 2>&1; then
        record "$scene" default "DEFAULT!=CHECKED"
        record "$scene" checked "DEFAULT!=CHECKED"
        echo "  ! $scene — default and explicit -eh checked disagree"
    fi
}

# Keep the ARC-to-MRC retry used for fixtures with explicit retain/release.
run_scene() {
    local scene="$1" file="$2" ref="$3"; shift 3
    local extra=("$@") m
    for m in "${MODES[@]}"; do
        eh_argv "$m"
        local d="$WORK/$scene.$m"
        local log="$d.stdout" errf="$d.stderr" bin="$d.bin"
        "$TUZOC_ABS" "${EH_ARGV[@]}" run -o "$bin" \
            ${extra[@]+"${extra[@]}"} "$file" >"$log" 2>"$errf"
        local rc=$? used_mrc=0 status="PASS"
        if [[ $rc -ne 0 ]] && grep -q "not allowed in ARC mode" "$errf"; then
            "$TUZOC_ABS" "${EH_ARGV[@]}" run -o "$bin" -fno-tuzo-arc \
                ${extra[@]+"${extra[@]}"} "$file" >"$log" 2>"$errf"
            rc=$?; used_mrc=1
        fi
        echo "$rc" > "$d.rc"
        [[ $used_mrc -eq 1 ]] && status="PASS(mrc)"
        if [[ $rc -ne 0 ]]; then
            status="FAIL(rc=$rc)"
            show_failure "$scene" "$m" "$status" "$errf"
        elif [[ -n "$ref" ]] && ! same_output "$ref" "$log"; then
            status="FAIL(out)"
            show_failure "$scene" "$m" "$status" "$log"
        fi
        record "$scene" "$m" "$status"
    done
    report_scene "$scene"
}

echo "=== LLVM checked-EH acceptance matrix ==="
echo "tuzoc : $TUZOC_ABS"
echo "helper compiler : $CC"
echo
GOLD="tests/golden"
run_scene "01_plain_tuzo"      "$GOLD/01_basics/hello_world.tuzo"                    "$GOLD/01_basics/hello_world.out"
run_scene "02_try_catch"       "$GOLD/15_exceptions/try_catch.tuzo"                  "$GOLD/15_exceptions/try_catch.out"
run_scene "03_nested_try"      "tests/eh_diff/03_nested_finally.tuzo"                ""
run_scene "04_finally_order"   "tests/eh_matrix/samples/finally_order.tuzo"          ""
run_scene "05_rethrow"         "tests/eh_diff/04_rethrow.tuzo"                       ""
run_scene "06_cross_frame"     "tests/eh_diff/01_cross_frame_release.tuzo"           ""
run_scene "07_arc"             "$GOLD/04_arc/retain_release.tuzo"                    "$GOLD/04_arc/retain_release.out"
# MRC has a different lifetime transcript, so compare the two modes directly.
run_scene "08_mrc"             "$GOLD/04_arc/retain_release.tuzo"                    "" -fno-tuzo-arc
run_scene "09_autoreleasepool" "$GOLD/05_autoreleasepool/nested_pool.tuzo"           "$GOLD/05_autoreleasepool/nested_pool.out"
run_scene "11_foundation_big"  "$GOLD/13_foundation/04_npstring/npstring_test.tuzo"  "$GOLD/13_foundation/04_npstring/npstring_test.out"
run_scene "12_c_superset"      "$GOLD/22_c_superset/c_superset.tuzo"                 ""
run_scene "15_await_eh"        "tests/eh_matrix/samples/async_eh.tuzo"               ""
run_scene "16_block_throw"     "tests/eh_diff/06_block_throw.tuzo"                   ""
run_scene "17_no_throw_plain"  "tests/eh_matrix/samples/no_throw_plain.tuzo"         ""
# Pass assembly through tuzoc so native LLVM assembly support is exercised.
run_scene "18_full_syntax"     "tests/standalone/full_syntax_test.tuzo"                         "" -asm tests/standalone/full_syntax_test.s

scene_multi_tu() {
    local scene="10_multi_tu" m
    for m in "${MODES[@]}"; do
        local d="$WORK/$scene.$m" flag=""
        [[ "$m" == checked ]] && flag="-eh checked"
        TUZO_EH_FLAG="$flag" TUZOC="$TUZOC_ABS" \
            ./tests/multi_tu/run_multi_tu.sh >"$d.stdout" 2>"$d.stderr"
        local rc=$? status="PASS"
        echo "$rc" > "$d.rc"
        if [[ $rc -ne 0 ]] || ! grep -qE '^multi-TU \(LLVM\): [0-9]+ passed, 0 failed$' "$d.stdout"; then
            status="FAIL(cc)"
            show_failure "$scene" "$m" "$status" "$d.stdout"
            [[ ! -s "$d.stderr" ]] || cat "$d.stderr"
        fi
        record "$scene" "$m" "$status"
    done
    report_scene "$scene"
}
scene_multi_tu

# Compile Tuzo directly to LLVM objects. Keep C helpers separately compilable
# and use the hosted link/run harness from golden/25 and stress/baremetal.
# Subshells keep a failed build from terminating the remaining matrix rows.
scene_freestanding() {
    local scene="$1" file="$2" helper="$3" assembly="$4" ref="$5" m
    for m in "${MODES[@]}"; do
        eh_argv "$m"
        local d="$WORK/$scene.$m"
        mkdir -p "$d"
        (
            "$TUZOC_ABS" "${EH_ARGV[@]}" -ffreestanding -c "$file" -o "$d/program.o" || exit 10
            "$CC" -I include -D__TUZO_FREESTANDING -D_FORTIFY_SOURCE=0 \
                -c "$helper" -o "$d/helpers.o" || exit 12
            # Match the program's plain EH globals. Only the final link and console use libc.
            "$CC" -I include -D__TUZO_FREESTANDING -D_FORTIFY_SOURCE=0 \
                -c include/tuzo/runtime_freestanding.c -o "$d/rt.o" || exit 13
            objects=("$d/program.o" "$d/helpers.o" "$d/rt.o")
            if [[ -n "$assembly" ]]; then
                "$CC" -c "$assembly" -o "$d/asm.o" || exit 14
                objects+=("$d/asm.o")
            fi
            local platform_libs=()
            if [[ $(uname -s) == Linux ]]; then
                platform_libs=(-lBlocksRuntime)
            fi
            "$CC" "${objects[@]}" "${platform_libs[@]}" -lm -o "$d/program" || exit 15
        ) >"$d/build.stdout" 2>"$d/build.stderr"
        local rc=$? status="PASS"
        : > "$d.stdout"
        cp "$d/build.stderr" "$d.stderr"
        if [[ $rc -ne 0 ]]; then
            status="FAIL(cc)"
            show_failure "$scene" "$m" "$status" "$d/build.stderr"
            [[ ! -s "$d/build.stdout" ]] || cat "$d/build.stdout"
        else
            "$d/program" >"$d.stdout" 2>>"$d.stderr"
            rc=$?
            if [[ $rc -ne 0 ]]; then
                status="FAIL(rc=$rc)"
                show_failure "$scene" "$m" "$status" "$d.stderr"
            elif [[ -n "$ref" ]] && ! same_output "$ref" "$d.stdout"; then
                status="FAIL(out)"
                show_failure "$scene" "$m" "$status" "$d.stdout"
            fi
        fi
        echo "$rc" > "$d.rc"
        record "$scene" "$m" "$status"
    done
    report_scene "$scene"
}
scene_freestanding "13_freestanding" "$GOLD/25_freestanding/freestanding.tuzo" \
    "$GOLD/25_freestanding/helpers.c" "" "$GOLD/25_freestanding/freestanding.out"
scene_freestanding "14_baremetal_arm64" "tests/stress/baremetal/baremetal_test.tuzo" \
    "tests/stress/baremetal/helpers.c" "tests/stress/baremetal/asm_ext.s" ""

# Inspect LLVM IR from both invocations. Checked EH must use the flag and emit
# no setjmp/longjmp dependency. A missing/failed IR emission fails this gate.
default_backend_gate() {
    local probe="$GOLD/15_exceptions/try_catch.tuzo" m failed=0
    echo "== LLVM default-backend gate =="
    for m in "${MODES[@]}"; do
        eh_argv "$m"
        local ir="$WORK/$m.ll" log="$WORK/$m.ir.log"
        if ! "$TUZOC_ABS" "${EH_ARGV[@]}" -S -emit-llvm -fno-tuzo-arc \
            -o "$ir" "$probe" >"$log" 2>&1; then
            show_failure "default-backend gate" "$m" "FAIL(IR)" "$log"
            failed=1
            continue
        fi
        local flag setj
        flag=$(grep -c "@__tuzo_eh_flag" "$ir" || true)
        setj=$(grep -cE '@[^[:space:](]*(setjmp|longjmp)' "$ir" || true)
        echo "  $m : flag=$flag setjmp=$setj (want flag>0 setjmp=0)"
        if [[ "$flag" -eq 0 || "$setj" -ne 0 ]]; then failed=1; fi

        local free_ir="$WORK/$m.freestanding.ll"
        if ! "$TUZOC_ABS" "${EH_ARGV[@]}" -ffreestanding -S -emit-llvm \
            -o "$free_ir" "$GOLD/25_freestanding/freestanding.tuzo" >"$log" 2>&1; then
            show_failure "freestanding ABI gate" "$m" "FAIL(IR)" "$log"
            failed=1
            continue
        fi
        if ! grep -q '^@__tuzo_eh_flag = external thread_local global i32' "$ir" \
        || ! grep -q '^@__tuzo_eh_val = external thread_local global ptr' "$ir" \
        || ! grep -q '^@__tuzo_eh_flag = external global i32' "$free_ir" \
        || ! grep -q '^@__tuzo_eh_val = external global ptr' "$free_ir"; then
            echo "  ! $m — expected hosted TLS and freestanding plain EH globals"
            failed=1
        fi
    done
    if [[ $failed -eq 0 ]] && cmp -s "$WORK/default.ll" "$WORK/checked.ll"; then
        echo "  GATE OK — default and explicit checked emit identical checked LLVM IR"
        return 0
    fi
    echo "  GATE FAIL — LLVM checked backend selection or IR parity"
    return 1
}
GATE_RC=0
default_backend_gate || GATE_RC=1
echo

SCENES=$(cut -d'|' -f1 "$ROWS" | awk '!seen[$0]++')
printf '%-22s %-20s %-20s %s\n' "scenario" "default" "checked" "verdict"
printf -- '---------------------------------------------------------------------------\n'
TOTAL_FAIL=0
for s in $SCENES; do
    row=()
    for m in "${MODES[@]}"; do
        v="$(grep "^${s}|${m}|" "$ROWS" | cut -d'|' -f3 | tail -1)"
        row+=("${v:-n/a}")
    done
    verdict="OK"
    for v in "${row[@]}"; do
        case "$v" in
            PASS|PASS\(mrc\)) ;;
            *) verdict="FAIL" ;;
        esac
    done
    [[ "$verdict" == OK ]] || TOTAL_FAIL=$((TOTAL_FAIL+1))
    printf '%-22s %-20s %-20s %s\n' "$s" "${row[0]}" "${row[1]}" "$verdict"
done
echo "---------------------------------------------------------------------------"
echo "scenes: $(echo "$SCENES" | wc -l | tr -d ' ')   failing scenes: $TOTAL_FAIL"
[[ $TOTAL_FAIL -eq 0 && $GATE_RC -eq 0 ]]
