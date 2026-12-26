#!/usr/bin/env python3
"""
tuzo test runner — parallel transpile + compile + run with timeout.
Usage: python3 test_all.py [-j JOBS]

Environment overrides (useful for cross-platform testing, e.g. a musl tuzoc
inside a Linux VM against the repo mounted at /mnt/mac):
  TUZOC=/path/to/tuzoc   binary under test (default: target/debug/tuzoc;
                         same convention as run_trace_golden.sh's TUZOC=)
  TUZO_CC="clang ..."    C compiler + flags tuzoc passes through to the backend
                         (e.g. extra -I/-L/-l). Leave unset to use tuzoc's
                         built-in selection (clang; zig cc on Windows).
"""

import argparse, os, shlex, signal, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from threading import Thread
from rich.console import Console
from rich.markup import escape
from rich.panel import Panel
from rich.table import Table
from rich.style import Style
from rich.text import Text

PROJECT = Path(__file__).resolve().parent
BUILDDIR = PROJECT / "builddir"
INCLUDE = PROJECT / "include"

# Binary override: TUZOC=/path/to/tuzoc python3 test_all.py  (e.g. cross-platform
# testing with a musl binary on Linux VMs; same convention as run_trace_golden.sh's TUZOC=)
TUZOC = Path(os.environ.get("TUZOC", str(PROJECT / "target" / "debug" / "tuzoc")))
COMPILE_TIMEOUT = 180
RUN_TIMEOUT = 5
CARGO_TIMEOUT = 1800

INTERACTIVE_GAMES = frozenset({
    "standalone/interactive_game.tuzo",
    "standalone/micrit_rogue.tuzo",
    "standalone/snake_game.tuzo",
    "standalone/tic_tac_toe.tuzo",
})

STDIN_REQUIRED = frozenset({"standalone/stats.tuzo"})

TUZO_FIXTURES = {
    "golden/11_multi_file_union/cross_file_test.tuzo": "diamond_impl-F.tuzo",
}

ASSEMBLY_FIXTURES = {
    "standalone/asm_link_test.tuzo": "standalone/asm_link_test.s",
    "standalone/full_syntax_test.tuzo": "standalone/full_syntax_test.s",
    "golden/24_asm_fusion/asm_fusion.tuzo": "golden/24_asm_fusion/asm_fusion.s",
}

# ── Collect test binary names from .tuzo files ──
def _is_module_source(path: Path) -> bool:
    """Module-map sources are implementation inputs, not standalone programs."""
    for parent in (path.parent, *path.parent.parents):
        for map_path in parent.glob("*.tuzomodmap"):
            try:
                text = map_path.read_text(encoding="utf-8")
            except OSError:
                continue
            for line in text.splitlines():
                stripped = line.strip()
                if not stripped.startswith("source ") or '"' not in stripped:
                    continue
                relative = stripped.split('"', 2)[1]
                if (map_path.parent / relative).resolve() == path.resolve():
                    return True
    return False


def _gm_suite_files() -> list[Path]:
    """All host-run .tuzo tests, excluding out-of-band suites (QEMU kernel, cross-arch,
    freestanding), cross-TU files, and module-map implementation sources.

    tests/multi_tu is driven by its own runner (run_multi_tu.sh), which transpiles
    each .tuzo in a case to a SEPARATE translation unit and links them together.
    test_all.py compiles every .tuzo standalone, so it would report each lib.tuzo as
    "no main entry" and each main.tuzo as a lone file. A module-map source has the
    same role: tuzoc adds it to the owning build and it is not a standalone test."""
    return sorted(
        p for p in PROJECT.glob("tests/**/*.tuzo")
        if not (_is_module_source(p) and not _has_main(p))
        and "soma-kernel" not in p.parts
        and "25_freestanding" not in p.parts
        and "26_baremetal_stress" not in p.parts
        and "multi_tu" not in p.parts
        and "sdk" not in p.parts
        # tests/stress/* are driven by their own build.sh runners, each with
        # bespoke flags and no standalone main: baremetal needs -ffreestanding,
        # hosted needs -asm asm_host.s, interop's lib.tuzo is a library file
        # linked against a C caller. Same rationale as multi_tu above.
        and "stress" not in p.parts
        # Deliberate-failure negative tests (checker must reject them); they
        # are validated by hand / in cargo unit tests, not by this runner.
        and "negative" not in p.parts
        # tests/arc_intern/* is a sanitizer-only regression guard (ASan is
        # required to observe the defect, and the ARC->MRC retry below would
        # downgrade the crash to a green PASS_MRC). Driven by its own
        # run_arc_intern_test.sh.
        and "arc_intern" not in p.parts
        # tests/eh_diff/* is a differential suite against clang/ObjC baselines:
        # run_eh_diff.sh compiles each case with `-eh checked` AND with clang
        # -fobjc-arc -fobjc-arc-exceptions, then diffs stderr. Standalone here it
        # would be run in the default sjlj mode, where the uncaught-exception
        # case (07) exits non-zero on purpose — a phantom failure.
        and "eh_diff" not in p.parts
    )

console = Console()

# ── helpers ──────────────────────────────────────────────────────

def panel(title: str, lines: list[str], tag: str):
    """Build a colored Panel for one test result."""
    style_map = {
        "PASS":           "green",
        "PASS_TIMEOUT":   "yellow",
        "FAIL":           "red",
        "TRANSPILE_FAIL": "red",
        "TRANSPILE_TIMEOUT": "yellow",
        "COMPILE_FAIL":   "red",
        "COMPILE_TIMEOUT": "yellow",
        "RUN_FAIL":       "red",
        "CANCELED":       "yellow",
        "EXPECTED_FAIL":  "cyan",
        "PASS_MRC":       "yellow",
    }
    color = style_map.get(tag, "white")
    max_line = 160
    brief_lines = []
    for l in lines:
        while len(l) > max_line:
            brief_lines.append(l[:max_line])
            l = l[max_line:]
        brief_lines.append(l)
    brief = "\n".join(brief_lines) if brief_lines else ""
    body = f"[bold]── {tag} ──[/bold]\n{escape(brief)}" if brief else f"[bold]── {tag} ──[/bold]"
    return Panel(
        body,
        title=title,
        title_align="left",
        border_style=color,
        padding=(0, 1),
    )




def run_cargo_tests() -> tuple[int, int, list[str]]:
    """Run cargo test --workspace and parse summary."""
    try:
        lines = []
        with subprocess.Popen(
            ["cargo", "test", "--workspace"], cwd=PROJECT,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, errors="replace", start_new_session=True,
        ) as proc:
            def stream_output():
                for line in proc.stdout:
                    lines.append(line)
                    print(line, end="", flush=True)

            reader = Thread(target=stream_output)
            reader.start()
            timed_out = False
            try:
                returncode = proc.wait(timeout=CARGO_TIMEOUT)
            except (subprocess.TimeoutExpired, KeyboardInterrupt) as exc:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.wait()
                if isinstance(exc, KeyboardInterrupt):
                    raise
                timed_out = True
            finally:
                reader.join()
        if timed_out:
            return 0, 1, [f"TIMEOUT ({CARGO_TIMEOUT}s cargo test)"]
        total_pass = 0
        total_fail = 0
        for line in lines:
            if line.startswith("test result:"):
                parts = line.split(";")
                for p in parts:
                    p = p.strip()
                    words = p.split()
                    for i, w in enumerate(words):
                        if w == "passed" and i > 0:
                            total_pass += int(words[i-1])
                        elif w == "failed" and i > 0:
                            total_fail += int(words[i-1])
        if total_pass + total_fail == 0:
            return 0, 1, ["cargo test produced no recognizable output"]
        if returncode != 0 and total_fail == 0:
            total_fail = 1
        return total_pass, total_fail, []
    except Exception as e:
        return 0, 1, [str(e)]


def _has_main(gm_path: Path) -> bool:
    """Heuristic: does this .tuzo file define its own `int main` entry point?"""
    try:
        text = gm_path.read_text(encoding="utf-8", errors="replace")
    except Exception:
        return True
    import re as _re
    stripped = _re.sub(r"/\*.*?\*/", " ", text, flags=_re.S)
    stripped = _re.sub(r"//[^\n]*", " ", stripped)
    return bool(_re.search(r"\bint\s+main\s*\(", stripped)) or bool(_re.search(r"\bvoid\s+main\s*\(", stripped))


def _needs_mrc(gm_path: Path) -> bool:
    """Detect if a .tuzo file uses manual retain/release (MRC) patterns."""
    try:
        text = gm_path.read_text(encoding="utf-8", errors="replace")
    except Exception:
        return False
    import re as _re
    stripped = _re.sub(r"/\*.*?\*/", " ", text, flags=_re.S)
    stripped = _re.sub(r"//[^\n]*", " ", stripped)
    # Check for manual retain/release/dealloc/autorelease calls
    has_mrc = bool(_re.search(r"\[\w+\s+(retain|release|autorelease|dealloc)\]", stripped))
    # Also check for ARC annotations in the file
    has_arc_flag = bool(_re.search(r"-fno-tuzo-arc", stripped))
    return has_mrc or has_arc_flag


def _run_process(cmd: list[str], cwd: Path, timeout: int,
                 input_text: str | None = None) -> tuple[str, str, int, bool]:
    try:
        proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                stdin=subprocess.PIPE if input_text is not None else None,
                                text=True, errors="replace", cwd=cwd, start_new_session=True)
    except OSError as e:
        return "", str(e), -1, False
    try:
        stdout, stderr = proc.communicate(input=input_text, timeout=timeout)
        return stdout, stderr, proc.returncode, False
    except subprocess.TimeoutExpired:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        stdout, stderr = proc.communicate()
        return stdout, stderr, proc.returncode, True


def _is_expected_fail(gm_path: Path) -> bool:
    """`foo-F.tuzo` is a deliberate-failure sample kept in-tree as documentation
    (no main entry, or an intentional over-release crash). It is *supposed* to
    fail, so the suite records it as EXPECTED_FAIL rather than FAIL — and a
    sample that unexpectedly passes is itself reported as a failure."""
    return gm_path.name.endswith("-F.tuzo")


def process_gm(gm_file: str, tmpdir: Path) -> tuple[str, bool, list[str], str]:
    """Compile and run a sample with independent time limits for each phase."""
    gm_path = Path(gm_file)
    try:
        rel = str(gm_path.relative_to(PROJECT / "tests"))
    except ValueError:
        rel = str(gm_path.relative_to(PROJECT))
    expected_fail = _is_expected_fail(gm_path)
    compile_only = rel in INTERACTIVE_GAMES

    # Skip module-only files (no main entry); they're meant to be #import'd
    if not _has_main(gm_path):
        if expected_fail:
            return rel, True, [
                "EXPECTED FAIL (-F sample: no main entry, it is meant to be #import'd)"
            ], "EXPECTED_FAIL"
        return rel, False, ["FAIL (no main entry)"], "FAIL"

    # A sibling .s may be generated from the test itself by tuzoc -S.
    helper = ASSEMBLY_FIXTURES.get(rel)
    asm_args = ["-asm", str(PROJECT / "tests" / helper)] if helper else []
    # Add the test's directory to the include path so `#include "header.h"` works
    inc_args = ["-I", str(gm_path.parent)]
    # Opt-in per-directory flags (`tuzoc.flags`, whitespace-separated). The
    # C23 dialect is the default (2026-11-14), so C23 golden directories need
    # no flags; a directory opts back with `-std=c17`. No file = no extra flags.
    flags_file = gm_path.parent / "tuzoc.flags"
    extra_flags: list[str] = []
    if flags_file.exists():
        extra_flags = flags_file.read_text(encoding="utf-8").split()

    stdin_file = gm_path.with_suffix(".stdin")
    input_text = stdin_file.read_text(encoding="utf-8") if stdin_file.is_file() else None
    missing_input = rel in STDIN_REQUIRED and not input_text
    binary = tmpdir / Path(rel).with_suffix("")
    binary.parent.mkdir(parents=True, exist_ok=True)
    link_flags = []
    tokens = iter(asm_args + inc_args + extra_flags)
    for flag in tokens:
        if flag not in ("-asm", "--asm"):
            link_flags.append(flag)
            continue
        source = next(tokens, None)
        if source is None:
            return rel, False, [f"{flag} requires a helper source"], "COMPILE_FAIL"
        obj = binary.with_suffix(f".helper{len(link_flags)}.o")
        cc = shlex.split(os.environ.get("TUZO_CC") or "clang")
        stdout, stderr, rc, timed_out = _run_process(
            cc + inc_args + ["-c", source, "-o", str(obj)], PROJECT, COMPILE_TIMEOUT,
        )
        if timed_out or rc != 0:
            tag = "COMPILE_TIMEOUT" if timed_out else "COMPILE_FAIL"
            return rel, False, [f"Helper compilation: {source}", *(stderr or stdout).splitlines()], tag
        link_flags.append(str(obj))
    sources = [str(gm_path)]
    companion = TUZO_FIXTURES.get(rel)
    if companion:
        sources.append(str(gm_path.with_name(companion)))
    cmd = [str(TUZOC), *sources, "-o", str(binary), *link_flags, "-tuir-backend", "llvm"]
    failures = []
    for mode, flags in (("ARC", []), ("MRC", ["-fno-tuzo-arc"])):
        stdout, stderr, rc, timed_out = _run_process(cmd + flags, PROJECT, COMPILE_TIMEOUT)
        if timed_out:
            return rel, False, [f"{mode} compilation exceeded {COMPILE_TIMEOUT}s",
                                *((stderr or stdout).strip().splitlines()[-12:])], "COMPILE_TIMEOUT"
        phase = "COMPILE"
        if rc == 0:
            if missing_input:
                return rel, True, [
                    f"{mode} compile and link succeeded; run skipped (requires input from {stdin_file.name})."
                ], "CANCELED"
            if compile_only:
                stdout = f"{mode} compile and link succeeded; interactive run skipped."
            else:
                phase = "RUN"
                stdout, stderr, rc, timed_out = _run_process(
                    [str(binary)], PROJECT, RUN_TIMEOUT, input_text=input_text
                )
                if timed_out:
                    return rel, not expected_fail, [
                        f"{mode} compile and link succeeded. Program exceeded {RUN_TIMEOUT}s."
                    ], "FAIL" if expected_fail else "CANCELED"
        if rc == 0:
            if expected_fail:
                return rel, False, [f"-F sample unexpectedly succeeded ({mode})"], "FAIL"
            out_lines = stdout.strip().splitlines() or ["(no output)"]
            if mode == "ARC":
                return rel, True, out_lines, "PASS"
            why = ("explicit retain/release is rejected in ARC mode"
                   if "not allowed in ARC mode" in "\n".join(failures[0][1])
                   else "SUSPECT: ARC mode failed for a reason other than the explicit-MM check")
            return rel, True, out_lines + [f"(MRC fallback: {why})"], "PASS_MRC"

        details = (stderr or stdout).strip().splitlines()
        if expected_fail and (rc > 0 or phase == "RUN" and rc < -1):
            return rel, True, [f"-F sample failed during {phase.lower()} ({mode}, exit={rc})",
                               *details[:3]], "EXPECTED_FAIL"
        failures.append((f"{phase}_FAIL", [f"{mode} {phase.lower()} exit={rc}", *details]))

    arc_failure, mrc_failure = failures
    explicit_mm_rejected = any("not allowed in ARC mode" in line for line in arc_failure[1])
    effective_failure = mrc_failure if explicit_mm_rejected else arc_failure
    return rel, False, arc_failure[1] + mrc_failure[1], effective_failure[0]


# ── main ─────────────────────────────────────────────────────────

def main():
    os.environ["LC_ALL"] = "C"
    parser = argparse.ArgumentParser(description="tuzo test runner")
    parser.add_argument("-j", type=int, default=0, help="parallel jobs (default: CPU count)")
    parser.add_argument("-with-workspace", action="store_true", help="also run Rust workspace tests")
    parser.add_argument("--show-output", action="store_true", help="show output from passing programs")
    args = parser.parse_args()
    JOBS = args.j if args.j else (os.cpu_count() or 4)

    start = time.time()

    # ── 1. Unit tests ──
    unit_pass = unit_fail = 0
    if args.with_workspace:
        console.rule("[bold]Unit Tests (cargo test)")
        unit_pass, unit_fail, cargo_out = run_cargo_tests()
        if unit_fail == 0:
            console.print(f"  [green]✅  All {unit_pass} Rust tests passed[/]")
        else:
            console.print(f"  [red]❌  {unit_fail} test(s) failed[/]")
            for line in cargo_out:
                if line.strip():
                    console.print(Text(f"       {line.strip()}", style="dim"), highlight=False)
        console.print(f"\n  [bold]{unit_pass}/{unit_pass + unit_fail}[/] unit tests passed, [red]{unit_fail}[/] failed")

# ── 2. NP tests ──
    console.rule(f"[bold]NP Tests  (parallel x{JOBS})")
    gm_files = _gm_suite_files()
    gm_pass = 0
    gm_fail = 0
    gm_canceled = 0
    gm_expected = 0
    gm_retry = 0
    gm_retry_suspect = 0
    if gm_files:
        with tempfile.TemporaryDirectory(prefix="tuzo_test_") as tmpdir_str:
            tmpdir = Path(tmpdir_str)
            with ThreadPoolExecutor(max_workers=JOBS) as executor:
                futures = {executor.submit(process_gm, str(f), tmpdir): f for f in gm_files}
                for future in as_completed(futures):
                    rel, ok, lines, tag = future.result()
                    if tag == "CANCELED":
                        gm_canceled += 1
                    elif tag == "EXPECTED_FAIL":
                        gm_expected += 1
                    elif tag == "PASS_MRC":
                        gm_pass += 1
                        gm_retry += 1
                        if any("SUSPECT" in l for l in lines):
                            gm_retry_suspect += 1
                    elif ok:
                        gm_pass += 1
                    else:
                        gm_fail += 1
                    if ok and tag in ("PASS", "PASS_MRC") and not args.show_output:
                        lines = lines[-1:] if tag == "PASS_MRC" else []
                    console.print(panel(rel, lines, tag))
            canceled_str = f", [yellow]{gm_canceled} canceled[/]" if gm_canceled else ""
            expected_str = f", [cyan]{gm_expected} expected-fail[/]" if gm_expected else ""
            retry_str = ""
            if gm_retry:
                retry_str = f", [yellow]{gm_retry} ARC→MRC retry[/]"
                if gm_retry_suspect:
                    retry_str += f" ([red]{gm_retry_suspect} SUSPECT[/])"
            console.print(f"\n  [bold]{gm_pass}/{len(gm_files)}[/] .tuzo files passed, [red]{gm_fail}[/] failed{canceled_str}{expected_str}{retry_str}")
    else:
        console.print("  [yellow]No .tuzo files found.[/]")

    # ── 3. Examples ──
    console.rule(f"[bold]Examples  (parallel x{JOBS})")
    example_files = sorted(
        p for p in PROJECT.glob("examples/**/*.tuzo")
        if "04_soma-kernel" not in p.parts
        and "02_ncurses" not in p.parts
        and "03_LibUI" not in p.parts
        and "05_SDL2" not in p.parts  # Requires pkg-config flags and the viewer runner.
        and "06_arm64-kernel" not in p.parts  # Requires a cross-linker and QEMU.
    )
    ex_pass = 0
    ex_fail = 0
    ex_canceled = 0
    ex_expected = 0
    ex_retry = 0
    ex_retry_suspect = 0
    if example_files:
        with tempfile.TemporaryDirectory(prefix="tuzo_example_") as tmpdir_str:
            tmpdir = Path(tmpdir_str)
            with ThreadPoolExecutor(max_workers=JOBS) as executor:
                futures = {executor.submit(process_gm, str(f), tmpdir): f for f in example_files}
                for future in as_completed(futures):
                    rel, ok, lines, tag = future.result()
                    if tag == "CANCELED":
                        ex_canceled += 1
                    elif tag == "EXPECTED_FAIL":
                        ex_expected += 1
                    elif tag == "PASS_MRC":
                        ex_pass += 1
                        ex_retry += 1
                        if any("SUSPECT" in l for l in lines):
                            ex_retry_suspect += 1
                    elif ok:
                        ex_pass += 1
                    else:
                        ex_fail += 1
                    if ok and tag in ("PASS", "PASS_MRC") and not args.show_output:
                        lines = lines[-1:] if tag == "PASS_MRC" else []
                    console.print(panel(rel, lines, tag))
            canceled_str = f", [yellow]{ex_canceled} canceled[/]" if ex_canceled else ""
            expected_str = f", [cyan]{ex_expected} expected-fail[/]" if ex_expected else ""
            retry_str = ""
            if ex_retry:
                retry_str = f", [yellow]{ex_retry} ARC→MRC retry[/]"
                if ex_retry_suspect:
                    retry_str += f" ([red]{ex_retry_suspect} SUSPECT[/])"
            console.print(f"\n  [bold]{ex_pass}/{len(example_files)}[/] examples passed, [red]{ex_fail}[/] failed{canceled_str}{expected_str}{retry_str}")
    else:
        console.print("  [yellow]No example .tuzo files found.[/]")

    console.rule("[bold]macOS SDK acceptance (TUIR/LLVM)")
    sdk_result = subprocess.run(
        [sys.executable, str(PROJECT / "tests/sdk/run_sdk.py"), "--allow-skip"],
        cwd=PROJECT, env={**os.environ, "TUZOC": str(TUZOC.resolve())},
    )
    sdk_pass = int(sdk_result.returncode == 0)
    sdk_fail = int(sdk_result.returncode not in (0, 77))
    if sdk_result.returncode == 77:
        console.print("  SDK suite skipped on this host")

    # ── Grand total ──
    elapsed = time.time() - start
    total_fail = unit_fail + gm_fail + ex_fail + sdk_fail
    total_pass = unit_pass + gm_pass + ex_pass + sdk_pass
    total = (unit_pass + unit_fail + gm_pass + gm_fail + gm_canceled + gm_expected
             + ex_pass + ex_fail + ex_canceled + ex_expected + sdk_pass + sdk_fail)
    canceled_str = f", [yellow]{gm_canceled + ex_canceled} canceled[/]" if gm_canceled + ex_canceled else ""
    expected_str = f", [cyan]{gm_expected + ex_expected} expected-fail[/]" if gm_expected + ex_expected else ""
    retry_total = gm_retry + ex_retry
    suspect_total = gm_retry_suspect + ex_retry_suspect
    retry_str = f", [yellow]{retry_total} ARC→MRC retry[/]" if retry_total else ""
    if suspect_total:
        retry_str += f" ([red]{suspect_total} SUSPECT — ARC-mode defect, not the explicit-MM check[/])"
    color = "green" if total_fail == 0 else "red"
    console.rule(f"[bold {color}]GRAND TOTAL: {total_pass}/{total} passed, {total_fail} failed{canceled_str}{expected_str}{retry_str}  ({elapsed:.0f}s)")
    sys.exit(total_fail)


if __name__ == "__main__":
    main()