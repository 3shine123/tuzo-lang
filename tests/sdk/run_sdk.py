#!/usr/bin/env python3
import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile

SUITE = Path(__file__).resolve().parent
ROOT = SUITE.parents[1]
CASES = {
    "l0": (["probe"], ["-lm", "-pthread"], b"3 4.0\n", 0),
    "l1": (["files"], [], b"files ok\n", 0),
    "l2": (["main", "catalog"], ["-lsqlite3", "-lz"], b"42 3610a686\n", 0),
    "abi": (["quotient", "stat_value", "point_value", "format_value"],
            ["-framework", "CoreGraphics"],
            b"-122167958643 -6\nstat ABI ok\nCGPoint ABI ok\nCGRect ABI ok\n"
            b"CGRect callback ABI ok\nva_list ABI ok\n", 0),
}
MODELED_DECLARATIONS = {
    ("l0", "probe"): {
        "function": "malloc strcpy strlen free stat pthread_create pthread_join printf sqrt",
        "aggregate": "stat",
        "typedef": "pthread_t",
    },
    ("l1", "files"): {
        "function": "opendir readdir closedir access time puts",
        "typedef": "DIR",
    },
    ("l2", "main"): {"function": "catalog_total catalog_checksum printf"},
    ("l2", "catalog"): {
        "function": (
            "sqlite3_open sqlite3_close sqlite3_prepare_v2 sqlite3_bind_int "
            "sqlite3_step sqlite3_column_int sqlite3_finalize crc32"
        ),
    },
    ("abi", "quotient"): {"function": "ldiv", "typedef": "ldiv_t"},
    ("abi", "stat_value"): {"aggregate": "stat"},
    ("abi", "point_value"): {
        "function": "CGRectApplyAffineTransform",
        "typedef": "CGPoint CGRect CGAffineTransform",
    },
    ("abi", "format_value"): {"function": "vsnprintf", "typedef": "va_list"},
}


def run(args, cwd, *, check=True, timeout=120, env=None):
    result = subprocess.run(args, cwd=cwd, capture_output=True, timeout=timeout, env=env)
    if check and result.returncode:
        raise ValueError(f"{args!s} exited {result.returncode}\n{result.stderr.decode(errors='replace')}")
    return result


def verify_report(report, case, source):
    entries = report["declarations"]
    counts = report["counts"]
    if report["schema_version"] != 1 or not report["header_ast_available"] or not entries:
        raise ValueError("expected a nonempty SDK header AST report")
    if counts["total"] != len(entries):
        raise ValueError("incorrect report total")
    for status in ("modeled", "lazy", "unsupported"):
        if counts[status] != sum(e["status"] == status for e in entries):
            raise ValueError(f"incorrect {status} count")
    for entry in entries:
        if not entry["file"] or entry["line"] < 1 or entry["column"] < 1:
            raise ValueError(f"missing SDK declaration location: {entry}")
        if entry["status"] == "unsupported" and not entry["reason"]:
            raise ValueError(f"missing SDK capability reason: {entry}")

    by_name = {}
    for entry in entries:
        by_name.setdefault((entry["name"], entry["kind"]), []).append(entry)
    for kind, names in MODELED_DECLARATIONS[(case, source)].items():
        for name in names.split():
            matches = by_name.get((name, kind), [])
            if not matches or any(entry["status"] != "modeled" for entry in matches):
                raise ValueError(f"expected modeled {kind} {name} in {case}/{source}: {matches}")


def check_case(case, tuzoc, clang, sdk, work):
    sources, link_flags, stdout, status = CASES[case]
    fixture = SUITE / case
    cc = [clang, "-isysroot", sdk]
    env = {**os.environ, "SDKROOT": sdk, "TUZO_CC": os.environ.get("TUZO_CC") or clang}
    objects = []
    for stem in sources:
        source = fixture / f"{stem}.tuzo"
        obj = work / f"{stem}.o"
        ir = work / f"{stem}.tuir"
        cmd = [tuzoc, source, "-I", fixture, "-tuir-backend", "llvm"]
        result = run([*cmd, "-S", "-emit-tuir", "--header-report", "-o", ir], work, env=env)
        verify_report(json.loads(result.stdout), case, stem)
        run([*cmd, "-c", "-o", obj], work, env=env)
        objects.append(obj)
    oracle_source = fixture / "oracle.c"
    executables = []
    for opt in (["-O0", "-O2"] if case == "abi" else ["-O0"]):
        oracle = work / f"oracle{opt}"
        native = work / f"native{opt}"
        run([*cc, opt, oracle_source, *link_flags, "-o", oracle], work)
        if case == "abi":
            caller = work / f"caller{opt}.o"
            run([*cc, opt, "-DSDK_MIXED_ABI", "-c", oracle_source, "-o", caller], work)
            run([*cc, caller, *objects, *link_flags, "-o", native], work)
        else:
            run([*cc, *objects, *link_flags, "-o", native], work)
        executables.extend((oracle, native))
    for exe in executables:
        result = run([exe], work, check=False, timeout=10)
        if (result.stdout, result.returncode) != (stdout, status):
            raise ValueError(f"{exe.name}: expected {(stdout, status)!r}, got "
                             f"{(result.stdout, result.returncode)!r}; stderr={result.stderr!r}")


def main():
    os.environ["LC_ALL"] = "C"
    parser = argparse.ArgumentParser(description="Run macOS SDK TUIR/LLVM acceptance cases")
    parser.add_argument("cases", nargs="*", metavar="CASE",
                        help=f"{', '.join(CASES)} (default: all)")
    parser.add_argument("--allow-skip", action="store_true", help="skip on hosts other than macOS")
    args = parser.parse_args()
    for case in args.cases:
        if case not in CASES:
            parser.error(f"unknown case: {case}")
    if platform.system() != "Darwin":
        print("SDK acceptance requires a macOS host")
        return 77 if args.allow_skip else 1
    tuzoc = Path(os.environ.get("TUZOC", ROOT / "target/debug/tuzoc")).resolve()
    try:
        sdk = os.environ.get("SDKROOT") or run(
            ["xcrun", "--sdk", "macosx", "--show-sdk-path"], ROOT
        ).stdout.decode().strip()
        clang = run(["xcrun", "--sdk", "macosx", "--find", "clang"], ROOT).stdout.decode().strip()
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        print(f"SDK setup failed: {error}", file=sys.stderr)
        return 1
    failed = 0
    cases = args.cases or CASES
    for case in cases:
        try:
            with tempfile.TemporaryDirectory(prefix=f"tuzo-sdk-{case}-") as tmp:
                check_case(case, tuzoc, clang, sdk, Path(tmp))
        except (ValueError, OSError, subprocess.TimeoutExpired) as error:
            print(f"FAIL {case}: {error}", file=sys.stderr)
            failed += 1
        else:
            print(f"PASS {case}")
    print(f"SDK acceptance: {len(cases) - failed}/{len(cases)} passed")
    return int(bool(failed))


if __name__ == "__main__":
    sys.exit(main())
