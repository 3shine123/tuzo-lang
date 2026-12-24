#!/usr/bin/env bash
# build-foundation-lib.sh — build the precompiled Foundation library (Plan A).
#
#   ./tools/build-foundation-lib.sh [-j jobs] [outdir] # default: LLVM, -j8, target/foundation
#   FOUNDATION_PIPELINE=legacy ./tools/build-foundation-lib.sh # explicit generated C
#   FOUNDATION_LLVM_OPT=-O2 ./tools/build-foundation-lib.sh # native optimisation level
#
# Per-TU compilation (docs/plans/stable_slots_plan.md §11, plan A): every Foundation
# `.tuzo` is compiled as its OWN translation unit — i.e. as a main file — so R2
# ownership makes each owned class's metadata STRONG automatically. No
# -fstrong-metadata anywhere.
#
#   tuzoc app.tuzo -I include -L<outdir> -ltuzofoundation -o app
#
# The client imports `Foundation.htu` — the DECLARATION-ONLY umbrella (per the
# project's .htu = declarations / .tuzo = implementations convention).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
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

jobs=8
if [[ "${1:-}" == "-j" ]]; then
    [[ "${2:-}" =~ ^[1-9][0-9]*$ ]] || { echo "error: -j requires a positive job count" >&2; exit 2; }
    jobs="$2"
    shift 2
fi
if (( $# > 1 )); then
    echo "usage: $0 [-j jobs] [outdir]" >&2
    exit 2
fi

pipeline="${FOUNDATION_PIPELINE:-llvm}"
case "$pipeline" in
    llvm)
        flags="${FOUNDATION_LLVM_OPT:--O3}"
        case "$flags" in
            -O0|-O1|-O2|-O3|-Os|-Oz) ;;
            *) echo "error: FOUNDATION_LLVM_OPT must be -O0, -O1, -O2, -O3, -Os or -Oz" >&2; exit 2 ;;
        esac
        ;;
    legacy) flags="${FOUNDATION_CFLAGS:--O3}" ;;
    *) echo "error: FOUNDATION_PIPELINE must be llvm or legacy" >&2; exit 2 ;;
esac

default_outdir=target/foundation
[[ "$pipeline" != legacy ]] || default_outdir=target/foundation-legacy
outdir="${1:-$default_outdir}"
mkdir -p "$outdir"
lib="$outdir/libtuzofoundation.a"
lock="$outdir/.foundation-build-lock"
if ! mkdir "$lock"; then
    echo "error: cannot acquire Foundation build lock at $lock" >&2
    exit 1
fi
trap 'wait; rm -rf "$lock"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export LC_ALL=C

# Optimisation flags for the generated C. `-O3` is the default; the archive is
# consumed by other builds, so the semantics- and ptuzobility-changing flags
# stay opt-in:
#
#   FOUNDATION_CFLAGS="-O3 -ffast-math -mcpu=native" ./tools/build-foundation-lib.sh
#
# Two measured caveats before you reach for the aggressive set:
#   * `-ffast-math` drops IEEE semantics — clang folds `NaN == NaN` to TRUE,
#     so NaN-guarded logic in NPNumber/NPValue/NPJSONSerialization/NPDate can
#     silently take the wrong branch (verified with a probe on this toolchain).
#   * `-mcpu=native` bakes this machine's CPU features into the archive, so the
#     `.a` may SIGILL on a different CPU. It is accepted by Apple clang here.
# LTO is deliberately absent: the archive is linked by clients that tuzoc
# compiles without it, so it would buy nothing.
cflags="${FOUNDATION_CFLAGS:--O3}"

# Mach-O prepends `_` to every C symbol; ELF uses the name as written.
sym_prefix=""
case "$(uname -s)" in
    Darwin) sym_prefix="_" ;;
esac

# Weakness is platform-specific in nm output:
#   * Mach-O (Darwin): plain nm shows a weak definition as 'D'/'T' anyway, so
#     `nm -m` and its "weak external" marker are required.
#   * ELF (Linux): weak symbols carry 'W'/'V'/'w'/'v'.
#
# Symbol matching is EXACT, against nm's last field. A substring match
# (`grep -F " $sym"`) is wrong here: `_TUZO_VTABLE_$_NPNotification` is a
# prefix of `_TUZO_VTABLE_$_NPNotificationCenter`, so every TU's weak stub for
# the longer name made the owner's own strong symbol read as weak — a false
# R2 failure the moment the library gained its first class-name prefix
# collision. nm puts the symbol last in both plain and `-m` output.
nm_lines_for() {
    local obj="$1" sym="$2"
    nm -g "$obj" 2>/dev/null | awk -v s="$sym" '$NF == s && $1 ~ /^[0-9a-fA-F]+$/'
}

nm_is_weak() {
    local obj="$1" sym="$2"
    case "$(uname -s)" in
        Darwin)
            nm -m "$obj" 2>/dev/null | awk -v s="$sym" '$NF == s' | grep -q "weak external"
            ;;
        *)
            nm "$obj" 2>/dev/null | awk -v s="$sym" '$NF == s' \
                | grep -qE '^[0-9a-fA-F]+[[:space:]]+[WwVv][[:space:]]'
            ;;
    esac
}

check_strong() {
    local obj="$1" cls="$2"
    local members=("TUZO_VTABLE_\$_${cls}" "TUZO_CLASS_\$_${cls}")
    if [[ "$pipeline" == legacy ]]; then
        members+=("TUZO_META_VTABLE_\$_${cls}_inst" "TUZO_GETCLASS_\$_${cls}")
    fi
    for member in "${members[@]}"; do
        local sym="${sym_prefix}${member}"
        if [ -z "$(nm_lines_for "$obj" "$sym")" ]; then
            echo "  error: symbol $sym not found in $obj" >&2
            exit 1
        fi
        if nm_is_weak "$obj" "$sym"; then
            echo "  error: $sym is WEAK — R2 ownership did not apply (is $cls really implemented in $(basename "$obj" .o).tuzo?)" >&2
            exit 1
        fi
        echo "  ok: $sym"
    done
}

echo "[1/5] transpile + compile each Foundation TU (wrapper = decl surface + implementation)"
# Each TU is a generated WRAPPER: the full declaration surface
# (Foundation.htu, the declaration-only umbrella) first, then the
# implementation .tuzo's own text — the
# @implementation lands in the MAIN FILE (not via #import), so R2 ownership
# still applies and this TU's metadata is strong. The full surface gives
# every TU the same shared vtable segment as a client (same __sig), and stub
# references to sibling implementations resolve from the archive at final
# link. The source .tuzo files stay UNPOLLUTED — self-contained TUs that inline
# them keep exactly the declaration surface they asked for.
# Note: NPObject.tuzo imports "NPObject.htu" in quoted form; the extra
# -I include/Foundation keeps that resolvable from the wrapper's location.
objs=()
tus="$outdir/_tus"
build_pids=()
build_names=()
wait_for_compiles() {
    local failed=0
    for i in "${!build_pids[@]}"; do
        if wait "${build_pids[$i]}"; then
            echo "  ${build_names[$i]}"
        else
            echo "  error: clang failed for ${build_names[$i]}" >&2
            failed=1
        fi
    done
    build_pids=()
    build_names=()
    (( failed == 0 )) || exit 1
}
mkdir -p "$tus"
cache="$outdir/.foundation-cache"
mkdir -p "$cache" "$lock/objects" "$lock/cache"

if command -v python3 >/dev/null 2>&1; then
    python3 - "$tuzoc" "$pipeline" "$flags" "$tus" "$lock/cache" <<'PY'
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys

compiler, pipeline, flags, wrappers, keys = sys.argv[1:]
include = Path('include').resolve()
foundation = include / 'Foundation'
shared = hashlib.sha256()

def add(digest, data):
    digest.update(len(data).to_bytes(8, 'little'))
    digest.update(data)

def add_file(digest, path):
    add(digest, os.fsencode(path))
    add(digest, path.read_bytes())

for value in (pipeline, flags, str(Path(wrappers).resolve()), str(Path(compiler).absolute()),
              os.uname().sysname, os.uname().machine):
    add(shared, os.fsencode(value))
for name in ('PATH', 'SDKROOT', 'DEVELOPER_DIR', 'CPATH', 'C_INCLUDE_PATH',
             'CPLUS_INCLUDE_PATH', 'MACOSX_DEPLOYMENT_TARGET', 'SOURCE_DATE_EPOCH'):
    add(shared, os.fsencode(os.environ.get(name, '')))
for tool in ('clang', 'ar'):
    version_command = [tool, '--version'] if tool == 'clang' else ['clang', '-print-prog-name=ar']
    add(shared, subprocess.check_output(version_command))
add_file(shared, Path(compiler).resolve())
add_file(shared, Path('tools/build-foundation-lib.sh'))
for path in sorted(include.rglob('*')):
    if path.is_file() and path.suffix != '.tuzo':
        add_file(shared, path)

imports = re.compile(rb'^\s*#\s*import\s*(?:<([^>\n]+)>|"([^"\n]+)")', re.M)

def visit(path, directories, digest, seen):
    # Scan inactive branches too, and include every matching search-path candidate.
    path = path.absolute()
    canonical = path.resolve()
    if canonical in seen:
        return
    seen.add(canonical)
    add_file(digest, path)
    for match in imports.finditer(path.read_bytes()):
        name = Path(os.fsdecode(match[1] or match[2]))
        if name.suffix not in ('.htu', '.tuzo'):
            continue
        for directory in (path.parent, *directories):
            candidate = directory / name
            if candidate.is_file():
                visit(candidate, directories, digest, seen)

for source in sorted(foundation.glob('*.tuzo')):
    if source.stem in ('Foundation', 'NPTask'):
        continue
    key = shared.copy()
    dirs = (Path(wrappers).absolute(), include, foundation)
    seen = set()
    visit(foundation / 'Foundation.htu', dirs, key, seen)
    visit(source, dirs, key, seen)
    (Path(keys) / (source.stem + '.input')).write_text(key.hexdigest() + '\n')
PY
fi
# Replay each TU's slot transition from an empty manifest, just like a clean build.
slots="$lock/libtuzofoundation.slots"
: > "$slots"
: > "$lock/members"
rebuilt=0
for gm in include/Foundation/*.tuzo; do
    name="$(basename "$gm" .tuzo)"
    # Skip the self-contained umbrella (Foundation.tuzo): it is not a class —
    # it has no vtable to verify, and archiving it would re-inline every
    # implementation into the library, defeating the per-TU build.
    # Skip NPTask.tuzo for the same reason: `NPTask<T>` is the runtime task
    # HANDLE (route A), not a class — no implementation, no vtable
    # (docs/plans/async_nptask_plan.md §Foundation 壳层).
    [[ "$name" == "Foundation" || "$name" == "NPTask" ]] && continue
    printf '%s\n' "$name" >> "$lock/members"
    input="$lock/cache/$name.input"
    o="$outdir/$name.o"
    if [[ -s "$o" && -f "$input" ]] &&
        [[ "$pipeline" == llvm || -s "$outdir/$name.c" ]] &&
        cmp -s "$input" "$cache/$name.input" &&
        cmp -s "$slots" "$cache/$name.before" && [[ -s "$cache/$name.after" ]]; then
        cp "$slots" "$lock/cache/$name.before"
        cp "$cache/$name.after" "$slots"
        cp "$cache/$name.after" "$lock/cache/$name.after"
        objs+=("$o")
        echo "  $name (cached)"
        continue
    fi
    rebuilt=$((rebuilt + 1))
    wrap="$tus/$name.tuzo"
    {
        if [[ "$(uname -s)" == Linux ]]; then
            printf '#ifndef _DEFAULT_SOURCE\n#define _DEFAULT_SOURCE 1\n#endif\n'
        fi
        echo '#import <Foundation/Foundation.htu>'
        cat "$gm"
        # Foundation promises an erased compatibility class even without local demand.
        if [[ "$pipeline" == llvm ]]; then
            printf '\n'
            sed -n "s/^@interface ${name}<.*/typedef ${name} __tuzo_foundation_erased_${name};/p" "include/Foundation/$name.htu"
        fi
    } > "$wrap"
    c="$lock/objects/$name.c"
    o="$lock/objects/$name.o"
    cp "$slots" "$lock/cache/$name.before"
    if [[ "$pipeline" == llvm ]]; then
        "$tuzoc" -c -tuir-backend llvm "$flags" "$wrap" -o "$o" -I include -I include/Foundation -fno-tuzo-arc --slots "$slots"
        cp "$slots" "$lock/cache/$name.after"
        objs+=("$o")
        printf '  %s\n' "$name"
        continue
    fi
    # MRC by design (user decision): Foundation is the layer that implements
    # the memory primitives, so it manages retain/release explicitly and is
    # compiled with ARC insertion disabled — never at the mercy of the
    # checker's ARC analysis for its own correctness.
    "$tuzoc" -rewrite-tuzo "$wrap" -o "$c" -I include -I include/Foundation -fno-tuzo-arc --slots "$slots"
    cp "$slots" "$lock/cache/$name.after"
    # -fblocks：Foundation 头里有 block 形参（enumerateUsingBlock: 等），原型
    # 展开即含 `(^`。Apple clang 默认开；Linux/上游 clang 必须显式给，否则
    # 归档里的原型就编不过（链接侧的 BlocksRuntime 由 tuzoc 在客户端补）。
    # -Wno-incompatible-pointer-types：Foundation 大量使用 Tuzo/ObjC 风格的
    # 对象指针上/下行转换（例如 `return tuzo_autorelease(arr);`）。Apple
    # clang 21 把它当警告并被 -w 抑制；上游 clang 23 把它升级为硬错误，
    # -w 不再生效。生成 C 的语义本身是合法的（NPObject 是公共前缀），
    # 这里只放宽 Foundation 归档的编译诊断，不改变客户端编译策略。
    clang -c -w -Wno-incompatible-pointer-types -fblocks $cflags "$c" -o "$o" -I include &
    build_pids+=("$!")
    build_names+=("$name")
    objs+=("$o")
    if (( ${#build_pids[@]} == jobs )); then
        wait_for_compiles
    fi
done
wait_for_compiles

# Keep every newly produced artifact under the build lock until all checks pass.
# The previous archive and its sidecar manifests remain usable if any later step fails.
stage_lib="$lock/libtuzofoundation.a"
echo "[2/5] archive"
rm -f "$stage_lib"
ar rcs "$stage_lib" "${objs[@]}"

echo "[3/5] verify per-TU owned metadata is strong (nm)"
# Every Foundation .tuzo implements exactly the class it is named after, so the
# basename IS the owned class. If any of these is weak, ownership did not
# apply and a client TU's stub could win the link — fail loudly instead of
# shipping a landmine.
for gm in include/Foundation/*.tuzo; do
    name="$(basename "$gm" .tuzo)"
    [[ "$name" == "Foundation" || "$name" == "NPTask" ]] && continue   # no vtable to verify (see [1/5])
    obj="$lock/objects/$name.o"
    [[ -f "$obj" ]] || obj="$outdir/$name.o"
    check_strong "$obj" "$name"
done

echo "[4/5] template manifest (so clients can instantiate new specializations)"
# An archive carries only the specializations its own TUs demanded at build
# time. Without the template sources, a client that spells a NEW one
# (`NPArray<MyType *>`) gets an empty weak stub from codegen: it links, and
# jumps to NULL on the first dispatch. The manifest names the sources, so
# `tuzoc` can compile just the demanded specialization and link it in beside
# the archive (see TemplateManifest in crates/tuzoc/src/main.rs).
tmpl_lines=()
tmpl_names=()
for hot in include/Foundation/*.htu; do
    cls="$(sed -n 's/^@interface \([A-Za-z_][A-Za-z0-9_]*\)<.*/\1/p' "$hot" | head -1)"
    [[ -z "$cls" ]] && continue
    impl="include/Foundation/$cls.tuzo"
    [[ -f "$impl" ]] || continue   # NPTask<T> is a runtime handle, not a class
    # Only the text inside the FIRST `<>`: `@interface NPSet<T> : NPObject`
    # must yield `T`, not `T> : NPObject`.
    params="$(sed -n "s/^@interface ${cls}<\([^>]*\)>.*/\1/p" "$hot" | head -1 | tr ',' ' ')"
    tmpl_lines+=("template $cls $params Foundation/$cls.tuzo")
    tmpl_names+=("$cls")
done

# `root` is written relative to the manifest so an installed tree stays
# relocatable; without python3 the absolute include dir is still correct.
include_abs="$(cd include && pwd -P)"
outdir_abs="$(cd "$outdir" && pwd -P)"
if command -v python3 >/dev/null 2>&1; then
    root_rel="$(python3 -c 'import os,sys; print(os.path.relpath(sys.argv[1], sys.argv[2]))' "$include_abs" "$outdir_abs")"
else
    root_rel="$include_abs"
fi

# Metadata the archive already defines: a demand matching one of these needs no
# instantiation (instantiating it again would duplicate the library's body).
defined_flats=()
while IFS= read -r flat; do
    [[ -n "$flat" ]] && defined_flats+=("$flat")
done < <(nm -g "$stage_lib" 2>/dev/null | awk '
    $1 ~ /^[0-9a-fA-F]+$/ && $NF ~ /^_?TUZO_VTABLE_\$_/ {
        sub(/^_?TUZO_VTABLE_\$_/, "", $NF); print $NF
    }' | sort -u)

manifest="$lock/libtuzofoundation.templates"
{
    echo "# tuzo template manifest v1 — generated by tools/build-foundation-lib.sh"
    echo "# A precompiled archive cannot invent a specialization; these entries let"
    echo "# a client's tuzoc compile the demanded one from the shipped template."
    echo "root $root_rel"
    echo "surface Foundation/Foundation.htu"
    for line in "${tmpl_lines[@]+"${tmpl_lines[@]}"}"; do echo "$line"; done
    # Only specialization-shaped flats are interesting here: a bare class name
    # can never be a demanded specialization's flat.
    for f in "${defined_flats[@]+"${defined_flats[@]}"}"; do
        for c in "${tmpl_names[@]+"${tmpl_names[@]}"}"; do
            if [[ "$pipeline" == llvm && "$f" == "$c\$G"* ]] ||
               [[ "$pipeline" == legacy && "$f" == "$c"_* ]]; then
                echo "defined $f"
                break
            fi
        done
    done
} > "$manifest"

# Publish only after the staged archive, every object, and both metadata checks
# are complete. Each rename is local to the output directory and keeps a
# previously usable archive intact if an earlier command failed.
for name in $(cat "$lock/members"); do
    if [[ -f "$lock/objects/$name.c" ]]; then
        cp "$lock/objects/$name.c" "$outdir/$name.c"
    fi
    if [[ -f "$lock/objects/$name.o" ]]; then
        cp "$lock/objects/$name.o" "$outdir/$name.o"
    fi
    cp "$lock/cache/$name.before" "$cache/$name.before"
    cp "$lock/cache/$name.after" "$cache/$name.after"
    if [[ -f "$lock/cache/$name.input" ]]; then
        cp "$lock/cache/$name.input" "$cache/$name.input"
    else
        rm -f "$cache/$name.input"
    fi
done
mv "$stage_lib" "$lib"
cp "$slots" "$outdir/libtuzofoundation.slots"
mv "$manifest" "$outdir/libtuzofoundation.templates"

# Remove cache records for Foundation TUs that no longer exist. The archive
# itself already contains only the current member list above.
while IFS= read -r cached; do
    name="${cached##*/}"
    name="${name%.input}"
    if ! grep -Fxq "$name" "$lock/members"; then
        rm -f "$cache/$name.input" "$cache/$name.before" "$cache/$name.after"
    fi
done < <(find "$cache" -maxdepth 1 -name '*.input' -print)

echo "  $outdir/libtuzofoundation.templates ($((${#tmpl_lines[@]})) templates)"
echo "  incremental: $rebuilt rebuilt, $(($(wc -l < "$lock/members") - rebuilt)) cached"

echo "[5/5] shared library (dynamic linking: .dylib / .so / .dll)"
# The shared library bundles the RUNTIME as well. That is what lets a client
# link ~1/4 the size: with the runtime and every class inside the library, the
# client keeps only its own translation unit. It also means a client that links
# this library must NOT compile the bundled runtime.c — two copies of the
# exception state / autorelease-pool head / tuzo_argc would silently diverge.
# tuzoc handles that side: it skips runtime.c exactly when it links the shared
# Foundation (see `find_libtuzofoundation` / the link step in main.rs).
#
# Failure here is NOT fatal: the static archive is already complete and is the
# fallback, so a platform without a usable shared-lib or Blocks runtime still
# gets a working Foundation.
#
# OFF BY DEFAULT, and tuzoc does not link the result. Linking a client against a
# shared Foundation was measured to break KVC-driven code (NPPredicate filtering
# returns 0 matches, even for pure Foundation objects): a declaration-only
# client emits the non-owned classes' NPClass metadata as zeroed tentative
# definitions with a NULL `.kvc_entries`, which statically lose the weak merge to
# the archive's strong tables but dynamically are what the client's own objects
# point at. Enabling this needs a metadata-interposition design first — see the
# KNOWN ISSUE note on `foundation_shared_name` in crates/tuzoc/src/main.rs.
# Set FOUNDATION_SHARED=1 to build the artifact for that work.
if [[ "${FOUNDATION_SHARED:-0}" != "1" ]]; then
    # Remove any shared library left by an earlier FOUNDATION_SHARED=1 run: a
    # linker resolves `-ltuzofoundation` in favour of the shared library when
    # one sits in the search directory, so a stale artifact would silently drag
    # clients onto the prototyped (KVC-broken) path.
    rm -f "$outdir"/libtuzofoundation.dylib "$outdir"/libtuzofoundation.so \
          "$outdir"/libtuzofoundation.dll "$outdir"/runtime.o
    echo "  (skipped: set FOUNDATION_SHARED=1 to build — see the KNOWN ISSUE in main.rs)"
fi
shared_lib=""
shared_flags=()
case "$(uname -s)" in
    Darwin)  shared_lib="$outdir/libtuzofoundation.dylib"
             shared_flags=(-dynamiclib -install_name "@rpath/libtuzofoundation.dylib") ;;
    Linux)   shared_lib="$outdir/libtuzofoundation.so"
             shared_flags=(-shared -Wl,-soname,libtuzofoundation.so) ;;
    MINGW*|MSYS*|CYGWIN*|Windows*) shared_lib="$outdir/libtuzofoundation.dll"
             shared_flags=(-shared) ;;
    *)       shared_lib="" ;;
esac

if [[ "${FOUNDATION_SHARED:-0}" == "1" && -n "$shared_lib" ]]; then
    runtime_o="$outdir/runtime.o"
    clang -c -w $cflags include/tuzo/runtime.c -o "$runtime_o" -I include
    rm -f "$shared_lib"
    if clang "${shared_flags[@]}" -o "$shared_lib" "${objs[@]}" "$runtime_o" 2>/dev/null; then
        echo "  $shared_lib ($(du -h "$shared_lib" | cut -f1))"
    # Blocks need an explicit runtime on ELF (Darwin gets it from libSystem).
    elif [[ "$(uname -s)" == "Linux" ]] \
        && clang "${shared_flags[@]}" -o "$shared_lib" "${objs[@]}" "$runtime_o" -lBlocksRuntime 2>/dev/null; then
        echo "  $shared_lib (+libBlocksRuntime, $(du -h "$shared_lib" | cut -f1))"
    else
        rm -f "$shared_lib"
        echo "  (skipped: shared-library link failed — clients fall back to the static archive)" >&2
    fi
fi

echo "done: $lib ($(du -h "$lib" | cut -f1))"
if [[ -f "$shared_lib" ]]; then
    echo "      $shared_lib ($(du -h "$shared_lib" | cut -f1)) — preferred by tuzoc when present"
fi
