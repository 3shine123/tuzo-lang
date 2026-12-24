#!/usr/bin/env bash
# LLVM metadata linkage tests for R2 and the precompiled Foundation ABI.
# The production Foundation archive is built by the existing library helper.
# LLVM owners define class metadata and instance vtables. Class sends use
# method symbols, so the generated-C meta vtable is checked by the library
# helper and is not an LLVM owner symbol.
export LC_ALL=C
set -uo pipefail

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

work="$(mktemp -d "${TMPDIR:-/tmp}/tuzo_strong_meta.XXXXXX")" || exit 2
trap 'rm -rf "$work"' EXIT
llvm=(-tuir-backend llvm -I include)
platform="$(uname -s)"
sym_prefix=""
[[ "$platform" == Darwin ]] && sym_prefix=_

pass=0; fail=0
ok()  { echo "PASS  $1"; pass=$((pass+1)); }
bad() { echo "FAIL  $1"; fail=$((fail+1)); }

# Inspect the exact symbol and require a definition for both strong and weak.
# Darwin plain nm hides weakness, so use the Mach-O linkage annotations there.
nm_has_linkage() {
    local obj="$1" sym="$sym_prefix$2" linkage="$3"
    if [[ "$platform" == Darwin ]]; then
        nm -m "$obj" | awk -v s="$sym" -v k="$linkage" '
            $NF == s { print; count++ }
            $NF == s && k == "strong" && $1 ~ /^[[:xdigit:]]+$/ && $(NF-1) == "external" && $(NF-2) !~ /^(weak|private)$/ { match_count++ }
            $NF == s && k == "weak" && $1 ~ /^[[:xdigit:]]+$/ && $(NF-1) == "external" && $(NF-2) == "weak" { match_count++ }
            $NF == s && k == "undefined" && $1 == "(undefined)" && NF == 3 && $2 == "external" { match_count++ }
            END { exit !(count == 1 && match_count == 1) }'
    else
        nm -g "$obj" | awk -v s="$sym" -v k="$linkage" '
            $NF == s { print; count++ }
            $NF == s && k == "strong" && $1 ~ /^[[:xdigit:]]+$/ && $2 ~ /^[BDGRST]$/ { match_count++ }
            $NF == s && k == "weak" && $1 ~ /^[[:xdigit:]]+$/ && $2 ~ /^[VW]$/ { match_count++ }
            $NF == s && k == "undefined" && NF == 2 && $1 == "U" { match_count++ }
            END { exit !(count == 1 && match_count == 1) }'
    fi
}

ir_has_linkage() {
    local ir="$1" sym="$2" linkage="$3"
    awk -v quoted="@\"$sym\"" -v bare="@$sym" -v k="$linkage" '
        ($1 == quoted || $1 == bare) && $2 == "=" {
            print substr($0, 1, 160); count++
            if ((k == "strong" && $3 == "global") ||
                (k == "weak" && $3 == "weak" && $4 == "global") ||
                (k == "undefined" && $3 == "external" && $4 == "global" && NF == 5)) match_count++
        }
        END { exit !(count == 1 && match_count == 1) }' "$ir"
}

compile_probe() {
    local src="$1" dest="$2"
    shift 2
    "$tuzoc" "${llvm[@]}" "$@" -S -emit-llvm "$src" -o "$dest.ll" &&
        "$tuzoc" "${llvm[@]}" "$@" -c "$src" -o "$dest.o"
}

check_symbol() {
    local dest="$1" sym="$2" linkage="$3" label="$4"
    local ir nm
    ir=$(ir_has_linkage "$dest.ll" "$sym" "$linkage"); local ir_rc=$?
    nm=$(nm_has_linkage "$dest.o" "$sym" "$linkage"); local nm_rc=$?
    if (( ir_rc == 0 && nm_rc == 0 )); then
        ok "$label"
    else
        bad "$label (expected $linkage for $sym)"
        printf '      LLVM: %s\n      nm:   %s\n' "${ir:-<absent>}" "${nm:-<absent>}"
    fi
}

# 1. Build the production Foundation archive and check its per-owner symbols.
lib="$work/lib"
lib_ready=0
if FOUNDATION_SHARED=0 TUZOC="$tuzoc" ./tools/build-foundation-lib.sh "$lib" > "$work/lib.log" 2>&1; then
    lib_ready=1
    # Other archive members may reference NPString or carry legacy weak stubs.
    # Verify the exact definition in the archived owner object.
    if ar p "$lib/libtuzofoundation.a" NPString.o > "$work/archived_npstring.o" &&
       nm_has_linkage "$work/archived_npstring.o" 'TUZO_CLASS_$_NPString' strong > "$work/archive.nm" &&
       nm_has_linkage "$work/archived_npstring.o" 'TUZO_VTABLE_$_NPString' strong >> "$work/archive.nm"; then
        ok "1. Foundation archive contains strong NPString class metadata and vtable (nm)"
    else
        bad "1. Foundation archive lacks strong NPString class metadata or vtable"
        tail -12 "$work/archive.nm"
    fi
else
    bad "1. Foundation archive build / per-owner metadata verification"
    tail -20 "$work/lib.log"
fi

# 2. LLVM uses an external reference for the library class. Link the actual
# archive from check 1 explicitly so an installed copy cannot satisfy the test.
client="$work/client.tuzo"
cat > "$client" <<'EOF'
#import <Foundation/Foundation.htu>
#include <stdio.h>
int main() {
    @autoreleasepool {
        NPString s = [NPString stringWithUTF8String:"hello"];
        printf("len=%zu s=%s\n", [s length], [s UTF8String]);
    }
    return 0;
}
EOF
if (( lib_ready )); then
    if compile_probe "$client" "$work/client" --slots-seed "$lib/libtuzofoundation.slots" > "$work/client.log" 2>&1; then
        check_symbol "$work/client" 'TUZO_CLASS_$_NPString' undefined "2a. LLVM Foundation client references external NPString metadata"
    else
        bad "2a. could not emit LLVM IR/object for the Foundation client"
        tail -20 "$work/client.log"
    fi
    if "$tuzoc" "${llvm[@]}" --slots-seed "$lib/libtuzofoundation.slots" "$client" \
            -L "$lib" -ltuzofoundation -o "$work/app" > "$work/app.log" 2>&1; then
        if "$work/app" > "$work/app.out" 2> "$work/app.err" &&
            printf 'len=5 s=hello\n' | cmp -s - "$work/app.out" && [[ ! -s "$work/app.err" ]]; then
            ok "2b. LLVM client links against the strong Foundation archive and prints the expected output"
        else
            bad "2b. Foundation client failed at runtime or produced unexpected output"
            tail -12 "$work/app.out" "$work/app.err"
        fi
    else
        bad "2b. LLVM client failed to link against the Foundation archive"
        tail -20 "$work/app.log"
    fi
fi

# 3. Ownership is automatic. The retired switch must be rejected in both
# argument orders, with its own diagnostic each time.
printf 'int main(void) { return 0; }\n' > "$work/flag_probe.tuzo"
flag_diag='^(error: )?(Unknown argument:|unsupported TUIR CLI option) -fstrong-metadata$'
if "$tuzoc" "${llvm[@]}" "$work/flag_probe.tuzo" -fstrong-metadata -o "$work/flag_after" > "$work/flag_after.log" 2>&1 ||
   "$tuzoc" "${llvm[@]}" -fstrong-metadata "$work/flag_probe.tuzo" -o "$work/flag_before" > "$work/flag_before.log" 2>&1; then
    bad "3. -fstrong-metadata was accepted"
elif grep -Eq "$flag_diag" "$work/flag_after.log" && grep -Eq "$flag_diag" "$work/flag_before.log"; then
    ok "3. deleted -fstrong-metadata is rejected in both argument orders"
else
    bad "3. old flag failed without the expected diagnostic in both orders"
    tail -8 "$work/flag_after.log" "$work/flag_before.log"
fi

# 4. Compile the owners independently. Keep dead stripping off so the linker
# sees both metadata definitions even if neither table is live in the driver.
cat > "$work/model.htu" <<'EOF'
@interface Widget
- (void)show;
@end
EOF
for owner in a b; do
    cat > "$work/$owner.tuzo" <<'EOF'
#import "model.htu"
@implementation Widget
- (void)show { }
@end
EOF
done
cat > "$work/driver.tuzo" <<'EOF'
#import "model.htu"
int main() { Widget w = 0; if (w) { [w show]; } return 0; }
EOF
link_flags=()
[[ "$platform" == Darwin ]] && link_flags=(-fno-dead-strip)
if "$tuzoc" "${llvm[@]}" -c "$work/a.tuzo" -o "$work/a.o" > "$work/owners.log" 2>&1 &&
   "$tuzoc" "${llvm[@]}" -c "$work/b.tuzo" -o "$work/b.o" >> "$work/owners.log" 2>&1 &&
   "$tuzoc" "${llvm[@]}" "${link_flags[@]}" "$work/driver.tuzo" "$work/a.o" -o "$work/one_owner" >> "$work/owners.log" 2>&1; then
    if "$tuzoc" "${llvm[@]}" "${link_flags[@]}" "$work/driver.tuzo" "$work/a.o" "$work/b.o" -o "$work/two_owners" > "$work/duplicate.log" 2>&1; then
        bad "4. two TUs owning Widget linked without error"
    elif [[ "$platform" == Darwin ]] &&
        grep -Fxq "duplicate symbol '_TUZO_CLASS_\$_Widget' in:" "$work/duplicate.log" &&
        grep -Fxq "duplicate symbol '_TUZO_VTABLE_\$_Widget' in:" "$work/duplicate.log"; then
        ok "4. two Widget owners fail to link with duplicate class metadata and vtable symbols"
    elif [[ "$platform" != Darwin ]] &&
        grep -Eq 'multiple definition of .TUZO_CLASS_\$_Widget[^[:alnum:]_]' "$work/duplicate.log" &&
        grep -Eq 'multiple definition of .TUZO_VTABLE_\$_Widget[^[:alnum:]_]' "$work/duplicate.log"; then
        ok "4. two Widget owners fail to link with duplicate class metadata and vtable symbols"
    else
        bad "4. link failed without duplicate Widget metadata diagnostics"
        tail -20 "$work/duplicate.log"
    fi
else
    bad "4. could not compile the owners or link the one-owner control"
    tail -20 "$work/owners.log"
fi

# 5. A standalone .htu and an implementing .tuzo both own their metadata.
cat > "$work/own_iface.htu" <<'EOF'
@interface OwnGm : NPObject
- (int)ping;
@end
EOF
cat > "$work/own.htu" <<'EOF'
#import <Foundation/Foundation.htu>
@interface OwnGh : NPObject
- (int)ping;
@end
@implementation OwnGh : NPObject
- (int)ping { return 42; }
@end
EOF
cat > "$work/own.tuzo" <<'EOF'
#import <Foundation/Foundation.htu>
#import "own_iface.htu"
@implementation OwnGm : NPObject
- (int)ping { return 7; }
@end
EOF
for ext in htu tuzo; do
    if [[ "$ext" == htu ]]; then cls=OwnGh; else cls=OwnGm; fi
    if compile_probe "$work/own.$ext" "$work/$cls" > "$work/$cls.log" 2>&1; then
        check_symbol "$work/$cls" "TUZO_CLASS_\$_$cls" strong "5. standalone .$ext owns strong $cls class metadata"
        check_symbol "$work/$cls" "TUZO_VTABLE_\$_$cls" strong "5. standalone .$ext owns a strong $cls vtable"
    else
        bad "5. could not emit LLVM IR/object for standalone .$ext owner"
        tail -12 "$work/$cls.log"
    fi
done

# 6. Force a class reference. A local declaration can still supply weak LLVM
# metadata. Importing that same declaration makes it external in the client.
cat > "$work/client_decl.htu" <<'EOF'
#import <Foundation/Foundation.htu>
@interface ClientGadget : NPObject
- (int)ping;
@end
EOF
printf 'Class gadget_class(void) { return [ClientGadget class]; }\n' > "$work/class_use.inc"
{ cat "$work/client_decl.htu" "$work/class_use.inc"; } > "$work/client_local.htu"
{ printf '#import "client_decl.htu"\n'; cat "$work/class_use.inc"; } > "$work/client_external.tuzo"
if compile_probe "$work/client_local.htu" "$work/client_local" > "$work/local.log" 2>&1; then
    check_symbol "$work/client_local" 'TUZO_CLASS_$_ClientGadget' weak "6a. local declaration supplies weak class metadata"
    check_symbol "$work/client_local" 'TUZO_VTABLE_$_ClientGadget' weak "6b. local declaration supplies a weak vtable"
else
    bad "6a/b. could not emit LLVM IR/object for the local declaration"
    tail -12 "$work/local.log"
fi
if compile_probe "$work/client_external.tuzo" "$work/client_external" > "$work/external.log" 2>&1; then
    check_symbol "$work/client_external" 'TUZO_CLASS_$_ClientGadget' undefined "6c. imported declaration references external class metadata"
    # A class reference needs no standalone vtable symbol in the client.
    if grep -Eq '^@"?TUZO_VTABLE_\$_ClientGadget"? = ' "$work/client_external.ll"; then
        bad "6d. imported declaration unexpectedly emits a vtable"
    else
        ok "6d. imported declaration emits no vtable stub"
    fi
else
    bad "6c/d. could not emit LLVM IR/object for the imported declaration"
    tail -12 "$work/external.log"
fi

# 7. Keep both root implementations in the main file. LLVM needs the runtime
# declarations that the generated-C path supplies implicitly. Count the named
# class layouts in TUIR because LLVM IR uses numeric type names.
{ printf '#include <tuzo/runtime.h>\n'; cat include/Foundation/NPObject.tuzo; } > "$work/root.tuzo"
if "$tuzoc" "${llvm[@]}" -I include/Foundation -S -emit-tuir "$work/root.tuzo" -o "$work/root.tuir" > "$work/root.log" 2>&1 &&
   "$tuzoc" "${llvm[@]}" -I include/Foundation -c "$work/root.tuzo" -o "$work/root.o" >> "$work/root.log" 2>&1; then
    if [[ $(grep -Ec '^  type %t[0-9]+ = struct "@class tuzo_root" \{' "$work/root.tuir") == 1 &&
          $(grep -Ec '^  type %t[0-9]+ = struct "@class NPObject" \{' "$work/root.tuir") == 1 ]]; then
        ok "7. root TU compiles with exactly one TUIR layout each for tuzo_root and NPObject"
    else
        bad "7. expected exactly one TUIR layout each for tuzo_root and NPObject"
        grep -E 'struct "@class (tuzo_root|NPObject)"' "$work/root.tuir"
    fi
else
    bad "7. could not emit TUIR/object for the root TU"
    tail -20 "$work/root.log"
fi

echo "----"
echo "strong-metadata (LLVM): $pass passed, $fail failed"
exit $((fail > 0))
