#!/bin/bash
export LC_ALL=C
# Compare Tuzo exception behavior with Objective-C. KNOWN-FAIL cases are counted separately.
set -u
cd "$(dirname "$0")"
ROOT="$(cd ../.. && pwd)"
if [[ "$(uname -s)" != Darwin ]]; then
    echo "SKIP: Objective-C ARC/Foundation EH comparison requires macOS"
    exit 0
fi
TUZOC="${TUZOC:-$ROOT/target/debug/tuzoc}"
case "${EH_FLAG:--eh checked}" in
    '-eh checked') ;;
    *) echo 'error: LLVM differential tests require checked EH' >&2; exit 2 ;;
esac
OBJCC="${OBJCC:-clang}"
WORK="${TMPDIR:-/tmp}/tuzo_eh_diff"
mkdir -p "$WORK"

PASS=0; FAIL=0; KFAIL=0; SKIP=0
FAILED_CASES=""

# Cache Objective-C binaries until their source changes.
objc_bin() {
    local stem="$1" bin="$WORK/$stem.objc"
    if [ ! -x "$bin" ] || [ "$m" -nt "$bin" ]; then
        # Enable ARC cleanup during Objective-C exception unwinding.
        $OBJCC -fobjc-arc -fobjc-arc-exceptions -framework Foundation -o "$bin" "$m" 2>"$WORK/$stem.objc.cc" || {
            echo "OBJC-CC-FAIL $stem"; cat "$WORK/$stem.objc.cc"; return 1; }
    fi
    echo "$bin"
}

for np in *.tuzo; do
    stem="${np%.tuzo}"
    m="$stem.m"
    if [ ! -f "$m" ]; then
        echo "SKIP   $stem (no .m pair)"; SKIP=$((SKIP+1)); continue
    fi

    # Compile and run the Objective-C reference.
    bin="$(objc_bin "$stem")" || { FAIL=$((FAIL+1)); FAILED_CASES="$FAILED_CASES $stem"; continue; }
    "$bin" 2>"$WORK/$stem.objc.out"; objc_rc=$?

    tuzo_bin="$WORK/$stem.tuzo"
    if ! "$TUZOC" -tuir-backend llvm -eh checked "$np" -o "$tuzo_bin" >"$WORK/$stem.tuzo.cc" 2>&1; then
        echo "FAIL   $stem (Tuzo build failed)"
        cat "$WORK/$stem.tuzo.cc"
        FAIL=$((FAIL+1)); FAILED_CASES="$FAILED_CASES $stem"
        continue
    fi
    "$tuzo_bin" 2>"$WORK/$stem.tuzo.out"; tuzo_rc=$?

    # Compare the uncaught-exception prefix, ignoring platform-specific class names and backtraces.
    cmp_from="$WORK/$stem.tuzo.out"; cmp_to="$WORK/$stem.objc.out"
    if [ "$stem" = "07_uncaught" ]; then
        grep '^\*\*\* Terminating' "$WORK/$stem.tuzo.out" | sed "s/class '[^']*'/class 'X'/" > "$WORK/$stem.tuzo.f" 2>/dev/null
        grep '^\*\*\* Terminating' "$WORK/$stem.objc.out" | sed "s/class '[^']*'/class 'X'/" > "$WORK/$stem.objc.f" 2>/dev/null
        cmp_from="$WORK/$stem.tuzo.f"; cmp_to="$WORK/$stem.objc.f"
    fi

    known_fail=0
    grep -q "KNOWN-FAIL" "$np" && known_fail=1

    if diff -u "$cmp_to" "$cmp_from" >"$WORK/$stem.diff" 2>&1; then
        echo "PASS   $stem"
        PASS=$((PASS+1))
    else
        if [ "$known_fail" = 1 ]; then
            echo "KFAIL  $stem (known-fail: diff below)"
            sed 's/^/         /' "$WORK/$stem.diff" | head -12
            KFAIL=$((KFAIL+1))
        else
            echo "FAIL   $stem (tuzo_rc=$tuzo_rc objc_rc=$objc_rc; diff below)"
            sed 's/^/         /' "$WORK/$stem.diff" | head -12
            FAIL=$((FAIL+1)); FAILED_CASES="$FAILED_CASES $stem"
        fi
    fi
done

echo "----------------------------------------"
echo "pass=$PASS fail=$FAIL kfail=$KFAIL skip=$SKIP"
[ -n "$FAILED_CASES" ] && echo "failed:$FAILED_CASES"
[ "$FAIL" -eq 0 ]
