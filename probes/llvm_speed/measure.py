import argparse
import os
from pathlib import Path
import random
import statistics
import subprocess
import tempfile
import time

SOURCE = Path(__file__).resolve().parent
ROOT = SOURCE.parents[1]
SEED = 928173


def run(binary, mode, rounds):
    start = time.perf_counter_ns()
    result = subprocess.run(
        [binary, mode, str(SEED), str(rounds)], capture_output=True, check=True
    )
    elapsed_ms = (time.perf_counter_ns() - start) / 1_000_000
    checksum, kernel_ns = map(int, result.stdout.split())
    return checksum, elapsed_ms, kernel_ns / 1_000_000


def measure(binaries, mode, rounds, expected, samples):
    times = {language: [] for language in binaries}
    kernel_times = {language: [] for language in binaries}
    languages = list(binaries)
    shuffle = random.Random(928173)
    for repetition in range(3 + samples):
        shuffle.shuffle(languages)
        for language in languages:
            checksum, elapsed, kernel = run(binaries[language], mode, rounds)
            if expected is None:
                expected = checksum
            if checksum != expected:
                raise RuntimeError(f"{language} {mode}: expected {expected}, got {checksum}")
            if repetition >= 3:
                times[language].append(elapsed)
                kernel_times[language].append(kernel)

    baseline = statistics.median(kernel_times["C++"])
    print(f"{mode}: rounds={rounds:,}, checksum={expected}")
    print(f"{'language':<12} {'kernel ms':>10} {'Q1 ms':>10} {'Q3 ms':>10} {'kernel/C++':>10} {'total ms':>10}")
    for language, values in kernel_times.items():
        median = statistics.median(values)
        q1, _, q3 = statistics.quantiles(values, method="inclusive")
        total = statistics.median(times[language])
        print(f"{language:<12} {median:10.3f} {q1:10.3f} {q3:10.3f} {median / baseline:10.3f} {total:10.3f}")
    print(flush=True)


def main():
    parser = argparse.ArgumentParser(description="Compare TUIR LLVM, C++, and Rust executables.")
    parser.add_argument("--tuzoc", type=Path, default=ROOT / "target/debug/tuzoc")
    parser.add_argument("--samples", type=int, default=11)
    parser.add_argument("--compare-layout", action="store_true", help="also time the original Tuzo array layout")
    parser.add_argument("--steps", type=int, default=200_000_000)
    parser.add_argument("--passes", type=int, default=1024)
    args = parser.parse_args()
    if args.samples < 2 or not all(0 < n <= 2**31 - 1 for n in (args.steps, args.passes)):
        parser.error("use at least two samples and positive 32-bit steps/pass counts")

    with tempfile.TemporaryDirectory(prefix="tuzo-llvm-speed-") as directory:
        build = Path(directory)
        binaries = {"Tuzo LLVM": build / "tuzo", "C++": build / "cpp", "Rust": build / "rust"}
        subprocess.run(
            [args.tuzoc.resolve(), "-pipeline", "tuir", "-tuir-backend", "llvm", "-O3",
             SOURCE / "bench.tuzo", "-o", binaries["Tuzo LLVM"]],
            check=True, cwd=ROOT, env={**os.environ, "TUZO_CC": "clang"},
        )
        subprocess.run(
            ["clang++", "-std=c++17", "-O3", SOURCE / "bench.cpp", "-o", binaries["C++"]],
            check=True,
        )
        subprocess.run(
            ["rustc", "--edition=2024", "-C", "opt-level=3", SOURCE / "bench.rs", "-o", binaries["Rust"]],
            check=True,
        )
        if args.compare_layout:
            original = build / "original.tuzo"
            original.write_text("#define BENCH_ORIGINAL_LAYOUT 1\n" + (SOURCE / "bench.tuzo").read_text())
            binaries["Tuzo original"] = build / "tuzo-original"
            subprocess.run(
                [args.tuzoc.resolve(), "-pipeline", "tuir", "-tuir-backend", "llvm", "-O3",
                 original, "-o", binaries["Tuzo original"]],
                check=True, cwd=ROOT, env={**os.environ, "TUZO_CC": "clang"},
            )
        mask = (1 << 32) - 1
        scan_once = 0
        for index in range(1_048_576):
            value = (SEED + index * 2_654_435_761) & mask
            scan_once += (value ^ (value >> 16)) * 2_246_822_519
        scan_once &= mask
        for language, binary in binaries.items():
            for mode, rounds, expected in [("chain", 100, 483152367), ("scan", 1, scan_once)]:
                actual, _, _ = run(binary, mode, rounds)
                if actual != expected:
                    raise RuntimeError(f"{language} {mode}: expected {expected}, got {actual}")

        print(f"Kernel and total wall time, {args.samples} samples per executable.")
        chain_expected = {100_000_000: 2481979470, 200_000_000: 1956554526}
        scan_expected = {1: scan_once, 1024: 2449094903}
        measure(binaries, "chain", args.steps, chain_expected.get(args.steps), args.samples)
        measure(binaries, "scan", args.passes, scan_expected.get(args.passes), args.samples)


if __name__ == "__main__":
    main()
