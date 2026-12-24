#!/usr/bin/env bash
export LC_ALL=C
# run_arc_intern_test.sh — regression guard for the ARC intern-table UAF.
#
# The failure is a heap-use-after-free that is invisible in a plain build
# (stdout is lost when the process aborts, so it looks like "no output, exit 1"),
# so this builds with AddressSanitizer and greps the report.
#
#   exit 0  -> clean: no sanitizer report and the expected output is produced
#   exit 1  -> the defect is back (or the repro stopped exercising it)
#
# Out-of-band (needs a sanitizer + a specific program); not part of test_all.py.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

tuzoc="${TUZOC:-}"
if [[ -z "$tuzoc" ]]; then
    for cand in target/debug/tuzoc target/release/tuzoc; do
        if [[ -x "$cand" ]]; then tuzoc="$cand"; break; fi
    done
fi
if [[ -z "$tuzoc" || ! -x "$tuzoc" ]]; then
    echo "error: tuzoc not found (run 'cargo build', or set TUZOC=/path/to/tuzoc)" >&2
    exit 2
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/tuzo_arc_intern.XXXXXX")"
trap 'rm -rf "$work"' EXIT

src="tests/arc_intern/arc_intern_uaf.tuzo"
bin="$work/repro"
log="$work/asan.log"

tuir="$work/repro.tuir"
llvm_ir="$work/repro.ll"
marked_ir="$work/repro.asan-input.ll"
asan_ir="$work/repro.asan.ll"
asan_object="$work/repro.o"

"$tuzoc" -tuir-backend llvm -O0 -S -emit-tuir "$src" -o "$tuir" > "$work/build.log" 2>&1 || {
    echo "FAIL: TUIR emission failed"; sed 's/^/  /' "$work/build.log" | tail -20; exit 1;
}
"$tuzoc" -tuir-backend llvm -O0 -S -emit-llvm "$src" -o "$llvm_ir" >> "$work/build.log" 2>&1 || {
    echo "FAIL: LLVM IR emission failed"; sed 's/^/  /' "$work/build.log" | tail -20; exit 1;
}

# Mark every emitted function for LLVM's native ASan pass before lowering to an object.
python3 - "$llvm_ir" "$marked_ir" <<'PY'
from pathlib import Path
import re
import sys

source = Path(sys.argv[1]).read_text()
instrumented, count = re.subn(r"^(define\b.*?)( \{$)", r"\1 sanitize_address\2", source, flags=re.MULTILINE)
if count == 0:
    raise SystemExit("LLVM IR contains no function definitions to instrument")
Path(sys.argv[2]).write_text(instrumented)
PY
"${OPT:-opt}" -passes=asan -S "$marked_ir" -o "$asan_ir"
if ! grep -Eq 'call void @__asan_report_(load|store)' "$asan_ir"; then
    echo "FAIL: LLVM IR has no ASan memory access checks"
    exit 1
fi
"${CLANG:-clang}" -c "$asan_ir" -o "$asan_object"
platform_libs=()
if [[ "$(uname -s)" == Linux ]]; then
    platform_libs=(-lBlocksRuntime -lm)
    if [[ "$(uname -m)" == aarch64 ]]; then
        platform_libs+=(-latomic)
    fi
fi
"${CLANG:-clang}" -fsanitize=address -g -O0 -fblocks -I include "$asan_object" include/tuzo/runtime.c ${platform_libs[@]+"${platform_libs[@]}"} -o "$bin" > "$work/link.log" 2>&1 || {
    echo "FAIL: ASan link failed"; sed 's/^/  /' "$work/link.log" | tail -20; exit 1;
}

rc=0
"$bin" > "$log" 2>&1 || rc=$?

if grep -q "AddressSanitizer" "$log"; then
    echo "FAIL: AddressSanitizer reported an error (intern-UAF regressed?)"
    grep -m1 "ERROR: AddressSanitizer" "$log" | sed 's/^/  /' || true
    exit 1
fi
if [[ $rc -ne 0 ]]; then
    echo "FAIL: binary exited $rc"
    sed 's/^/  /' "$log" | head -20
    exit 1
fi
if [[ "$(cat "$log")" != "k=second" ]]; then
    echo "FAIL: unexpected output"; sed 's/^/  /' "$log" | head -20
    exit 1
fi

echo "PASS: interned constant survives; no sanitizer report (k=second)"
