#!/usr/bin/env bash
# Stress-test compiler extensions in Clang and GCC modes.
# Round 1 uses Clang to compile and run the generated C.
# Round 2 checks GCC-mode syntax, then compiles the generated C with Clang.
# Round 3 checks individual cases in gaps/.
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."

TUZOC="${TUZOC:-target/debug/tuzoc}"
ROOT="$(pwd)"
INC="$ROOT/include"
RUNTIME="$INC/tuzo/runtime.c"
STRA="$ROOT/clang_gcc_stress"
PASS=0; FAIL=0

note() { printf '%s\n' "$*"; }
ok()   { PASS=$((PASS+1)); printf '  ✅ %s\n' "$*"; }
bad()  { FAIL=$((FAIL+1)); printf '  ❌ %s\n' "$*"; }

# ── round 1: clang ──
note "== round 1: clang =="
if "$TUZOC" -rewrite-tuzo -backend clang "$STRA/clang_stress.tuzo" -o /tmp/nsc.c 2>/tmp/nsc.err; then
    ok "clang transpile (-backend clang)"
else
    bad "clang transpile: $(tail -1 /tmp/nsc.err)"
fi
if clang -I "$INC" -o /tmp/nsc /tmp/nsc.c "$RUNTIME" 2>/tmp/nsc.ccerr; then
    ok "clang C-compile"
else
    bad "clang C-compile: $(grep -m1 error /tmp/nsc.ccerr)"
fi
if out=$(/tmp/nsc); then
    ok "clang run → $out"
else
    bad "clang run (exit $?)"
fi

# ── round 2: gcc ──
note "== round 2: gcc =="
if "$TUZOC" -rewrite-tuzo -backend gcc "$STRA/gcc_stress.tuzo" -o /tmp/nsg.c 2>/tmp/nsg.err; then
    ok "GCC-mode transpilation (-backend gcc)"
else
    bad "gcc transpile: $(tail -1 /tmp/nsg.err)"
fi
if clang -I "$INC" -o /tmp/nsg /tmp/nsg.c "$RUNTIME" 2>/tmp/nsg.ccerr; then
    ok "GCC-mode C compilation (using Clang)"
else
    bad "gcc C-compile: $(grep -m1 error /tmp/nsg.ccerr)"
fi
if out=$(/tmp/nsg); then
    ok "gcc run → $out"
else
    bad "gcc run (exit $?)"
fi

# Round 3: regression cases
note "== round 3: regression cases (gaps/) =="
for f in "$STRA"/gaps/*.tuzo; do
    name="$(basename "$f")"
    if "$TUZOC" -rewrite-tuzo -backend clang "$f" -o /tmp/nsc_gap.c 2>/tmp/nsc_gap.err; then
        if clang -I "$INC" -o /tmp/nsc_gap /tmp/nsc_gap.c "$RUNTIME" 2>/tmp/nsc_gap.cc >/dev/null; then
            if grep -q 'warning:' /tmp/nsc_gap.cc; then
                ok "$name: transpilation and C compilation passed with warnings: $(grep -m1 warning /tmp/nsc_gap.cc | sed 's/.*warning: //')"
            else
                ok "$name: transpilation and C compilation passed"
            fi
        else
            bad "$name: generated C failed to compile: $(grep -m1 error /tmp/nsc_gap.cc | sed 's/.*error: //')"
        fi
    else
        bad "$name: transpilation failed: $(grep -m1 error /tmp/nsc_gap.err | sed 's/.*error: //')"
    fi
done

note ""
printf '== Results: %d PASS / %d FAIL ==\n' "$PASS" "$FAIL"
[ "$FAIL" = "0" ]
