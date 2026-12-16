#!/bin/bash
set -u
export LC_ALL=C

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
cd "$SCRIPT_DIR/../.."
TUZOC="${TUZOC:-target/debug/tuzoc}"
if [[ ! -x "$TUZOC" ]]; then
    echo "error: tuzoc binary not found (build it, or set TUZOC=)" >&2
    exit 2
fi
case "${TUZO_EH_FLAG:-}" in
    ''|'-eh checked') ;;
    *) echo 'error: LLVM multi-TU tests require checked EH' >&2; exit 2 ;;
esac

WORK=$(mktemp -d "${TMPDIR:-/tmp}/tuzo_multi_tu.XXXXXX") || exit 2
trap 'rm -rf "$WORK"' EXIT
INCS=(-I "$PWD/include" -I "$PWD/include/Foundation")
FILTER="${1:-}"

run_case() {
    local dir="$1" name out file log symbol rc
    name="$(basename "$dir")"
    out="$WORK/$name"
    mkdir -p "$out" || return 1
    local flags=(-tuir-backend llvm -I "$dir" "${INCS[@]}")
    [[ "${TUZO_EH_FLAG:-}" == '-eh checked' ]] && flags+=(-eh checked)
    [[ -f "$dir/SLOTS_MANIFEST" ]] && flags+=(--slots "$out/slots.manifest")
    local inputs=("$dir/main.tuzo")
    while IFS= read -r file; do
        [[ "$file" == "$dir/main.tuzo" ]] || inputs+=("$file")
    done < <(find "$dir" -name '*.tuzo' | sort)

    if [[ -f "$dir/BUILD_LIB" ]]; then
        local lib_flags=("${flags[@]}") kept=()
        [[ -f "$dir/PIN_SLOTS" ]] && lib_flags+=(--slots "$out/lib$name.slots")
        log="$out/archive.log"
        if ! "$TUZOC" "${lib_flags[@]}" -c "$dir/lib.tuzo" -o "$out/lib.o" >"$log" 2>&1 \
            || ! ar rcs "$out/lib$name.a" "$out/lib.o" >>"$log" 2>&1; then
            echo "FAIL  $name (archive build)"
            sed 's/^/      /' "$log"
            return 1
        fi
        if [[ -f "$dir/TEMPLATES" ]]; then
            { printf 'root %s\n' "$dir"; cat "$dir/TEMPLATES"; } >"$out/lib$name.templates"
        fi
        for file in "${inputs[@]}"; do
            [[ "$file" == "$dir/lib.tuzo" ]] || kept+=("$file")
        done
        inputs=("${kept[@]}" -L "$out" "-l$name")
    fi

    log="$out/build.log"
    if ! "$TUZOC" "${flags[@]}" "${inputs[@]}" -o "$out/app" >"$log" 2>&1; then
        if [[ -f "$dir/EXPECT_FAIL" && -f "$dir/EXPECT_FAIL_MATCH" ]]; then
            symbol=$(<"$dir/EXPECT_FAIL_MATCH")
            if grep -Fq -- "$symbol" "$log"; then
                echo "PASS  $name (expected build diagnostic)"
                return 0
            fi
        fi
        echo "FAIL  $name (build)"
        sed 's/^/      /' "$log"
        return 1
    fi

    log="$out/run.log"
    "$out/app" >"$log" 2>&1
    rc=$?
    if [[ -f "$dir/EXPECT_FAIL" ]]; then
        if [[ $rc -ne 0 && -f "$dir/EXPECT_FAIL_MATCH" ]]; then
            symbol=$(<"$dir/EXPECT_FAIL_MATCH")
            if grep -Fq -- "$symbol" "$log"; then
                echo "PASS  $name (expected runtime diagnostic)"
                return 0
            fi
        fi
        echo "FAIL  $name (expected a specific failure, exit $rc)"
        sed 's/^/      /' "$log"
        return 1
    fi
    if [[ $rc -ne 0 ]]; then
        echo "FAIL  $name (run, exit $rc)"
        sed 's/^/      /' "$log"
        return 1
    fi
    if [[ -f "$dir/expected.txt" ]] && ! diff -u "$dir/expected.txt" "$log"; then
        echo "FAIL  $name (output mismatch)"
        return 1
    fi
    echo "PASS  $name"
}

printf 'using tuzoc: %s (TUIR/LLVM)\n' "$TUZOC"
pass=0
fail=0
for dir in "$SCRIPT_DIR"/[0-9][0-9]_*; do
    [[ -d "$dir" && "${dir##*/}" == *"$FILTER"* ]] || continue
    if run_case "$dir"; then
        pass=$((pass + 1))
    else
        fail=$((fail + 1))
    fi
done
printf 'multi-TU (LLVM): %s passed, %s failed\n' "$pass" "$fail"
[[ $pass -gt 0 && $fail -eq 0 ]]
