import argparse
import hashlib
import os
from decimal import Decimal, localcontext
from pathlib import Path
import shutil
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter_ns


SOURCE = Path(__file__).resolve().parent
MODES = {"l": "Loop", "p": "Pi", "m": "64x64", "h": "256x256", "b": "1000 x 128x128"}
SEEDS = ("123456789", "3405691582")


def reference_pi():
    with localcontext() as context:
        context.prec = 3060
        m, l, x, k = 1, 13591409, 1, 6
        series = Decimal(l)
        for i in range(1, 225):
            m = m * (k**3 - 16 * k) // i**3
            l += 545140134
            x *= -262537412640768000
            series += Decimal(m * l) / x
            k += 12
        value = Decimal(426880) * Decimal(10005).sqrt() / series
        return (str(value)[:3002] + "\n").encode("ascii")


def measure(command, cwd, env):
    start = perf_counter_ns()
    result = subprocess.run(command, cwd=cwd, env=env, capture_output=True)
    elapsed = (perf_counter_ns() - start) / 1e6
    if result.returncode:
        raise RuntimeError(f"{command} exited {result.returncode}\n{result.stderr.decode(errors='replace')}")
    return elapsed, result.stdout


def rotate(names, trial):
    start = trial % len(names)
    return names[start:] + names[:start]


def reference_collection(seed, batches, repeated_keys=False):
    mask = (1 << 64) - 1
    total = 0
    for state in range(seed, seed + batches):
        kept = []
        for _ in range(20_000):
            state ^= (state << 13) & mask
            state ^= state >> 7
            state ^= (state << 17) & mask
            score = (state ^ (state >> 23)) & 65535
            if score >= 32768:
                kept.append(32768 | (score & 31) if repeated_keys else score)
        digest = 14695981039346656037
        for score in sorted(kept):
            digest = ((digest ^ score) * 1099511628211) & mask
        total = (total * 33 + digest) & mask
    return f"{total}\n".encode("ascii")


def benchmark(args, work):
    commands = {
        "Tuzo": ([str(args.tuzoc.resolve()), "-O3"], "tuzo"),
        "C++": (["clang++", "-std=c++23", "-O3"], "cpp"),
        "Rust": (["rustc", "--edition=2021", "-C", "opt-level=3"], "rs"),
        "Swift": (["swiftc", "-O", "-whole-module-optimization"], "swift"),
        "Zig": (["zig", "build-exe", "-O", "ReleaseFast"], "zig"),
    }
    if args.zig_llvm:
        commands["Zig"][0].append("-fllvm")
    collection = args.suite in ("advanced", "value")
    source = "perf" if args.suite == "basic" else args.suite
    modes = {"1": "Collection x1", "40": "Collection x40"} if collection else MODES
    if args.suite == "advanced":
        commands["Rust"][0][1] = "--edition=2024"
    else:
        commands["C++"][0][1] = "-std=c++20"
    if args.suite == "value":
        commands["Objective-C"] = (["clang", "-O3", "-fobjc-arc", "-framework", "Foundation"], "m")
    names = list(commands)
    paths = {name: work / f"app-{index}" for index, name in enumerate(names)}
    env = dict(os.environ, LC_ALL="C")
    env.pop("TUZO_CC", None)
    compile_samples = {name: [] for name in names}
    for trial in range(args.build_samples + 1):
        for name in rotate(names, trial):
            command, extension = commands[name]
            output = paths[name]
            output.unlink(missing_ok=True)
            flags = ["-o", str(output)]
            if name == "Zig":
                flags = [f"-femit-bin={output}", "--cache-dir", str(work / f"zig-{trial}")]
            elapsed, _ = measure([*command, SOURCE / f"{source}.{extension}", *flags], work, env)
            if trial:
                compile_samples[name].append(elapsed)

    runtime_samples = {name: {} for name in names}
    pi = None if collection else reference_pi()

    def invocation(name, mode, seed):
        return [paths[name], seed, mode] if collection else [paths[name], mode, seed]

    for mode, label in modes.items():
        expected = {}
        for seed in SEEDS:
            outputs = [measure(invocation(name, mode, seed), work, env)[1] for name in names]
            reference = reference_collection(int(seed), int(mode)) if collection else pi if mode == "p" else outputs[0]
            if any(value != reference for value in outputs):
                raise ValueError(f"Different output for {label} with seed {seed}")
            expected[seed] = outputs[0]
        digest = hashlib.sha256(expected[SEEDS[0]]).hexdigest()
        print(f"{label}: verified both inputs, SHA-256 for first input {digest}", flush=True)
        samples = {name: [] for name in names}
        for trial in range(args.run_samples + 1):
            seed = SEEDS[trial % len(SEEDS)] if args.suite == "value" else SEEDS[0]
            order = (trial - 1) // len(SEEDS) if args.suite == "value" and trial else trial
            for name in rotate(names, order):
                elapsed, output = measure(invocation(name, mode, seed), work, env)
                if output != expected[seed]:
                    raise ValueError(f"Changed output from {name} for {label}")
                if trial:
                    samples[name].append(elapsed)
        for name in names:
            runtime_samples[name][mode] = samples[name]

    columns = ["Language", "Build (ms)", "Mach-O (bytes)", "strip -x (bytes)", *modes.values()]
    print("| " + " | ".join(columns) + " |")
    print("|" + "|".join(["---"] + ["---:"] * (len(columns) - 1)) + "|")
    for name in names:
        path = paths[name]
        stripped = work / "stripped"
        shutil.copyfile(path, stripped)
        measure(["/usr/bin/strip", "-x", stripped], work, env)
        values = [f"{median(runtime_samples[name][mode]):.3f}" for mode in modes]
        print("| " + " | ".join([name, f"{median(compile_samples[name]):.1f}",
                                 str(path.stat().st_size), str(stripped.stat().st_size), *values]) + " |")
    print("\nRaw timing samples in milliseconds")
    for name in names:
        print(name, "build", [round(value, 3) for value in compile_samples[name]])
        for mode, label in modes.items():
            print(name, label, [round(value, 3) for value in runtime_samples[name][mode]])
        print(measure(["/usr/bin/otool", "-L", paths[name]], work, env)[1].decode().strip())


def benchmark_sort(args, work):
    variants = {
        "C++ ranges (vector)": ["-std=c++23"],
        "C++ ranges (stack struct)": ["-std=c++23", "-DSORT_STACK_CONTROL"],
        "C++ ranges (stack int)": ["-std=c++23", "-DSORT_STACK_INT_CONTROL"],
        "qsort": None,
        "introsort": 0,
        "threshold 24": 1,
        "ninther": 2,
        "nearly sorted": 4,
        "64-element bitsets": 8,
        "all four": 15,
        "threshold 24 + ninther": 3,
        "threshold 24 + ninther + nearly sorted": 7,
        "threshold 24 + bitsets": 9,
        "threshold 24 + ninther + bitsets": 11,
        "all four + bitmap tail": 15 | 16,
    }
    for threshold in (24, 48, 64):
        features = 15 | 16 | 32
        variants[f"Bitmap tail + sentinel, cutoff {threshold}"] = (features, threshold)
        variants[f"Bitmap tail + sentinel + equal keys, cutoff {threshold}"] = (features | 64, threshold)

    repeated_keys = args.sort_input == "repeated"
    software_clz = "Bitmap tail + sentinel, cutoff 64 (software CLZ)"
    if repeated_keys:
        software_clz = "Bitmap tail + sentinel + equal keys, cutoff 64 (software CLZ)"
    variants[software_clz] = (127 if repeated_keys else 63, 64)
    paths = {}
    commands = {}
    env = dict(os.environ, LC_ALL="C")
    env.pop("TUZO_CC", None)
    for index, (name, config) in enumerate(variants.items()):
        paths[name] = work / f"sort-{index}"
        if isinstance(config, list):
            defines = ["-DSORT_REPEATED_KEYS"] if repeated_keys else []
            commands[name] = ["clang++", *config, *defines, "-O3", SOURCE / "advanced.cpp"]
            continue
        variant_source = SOURCE / ("advanced.tuzo" if config is None else "advanced_introsort.tuzo")
        defines = "#define SORT_REPEATED_KEYS\n" if repeated_keys else ""
        if config is not None:
            features, threshold = config if isinstance(config, tuple) else (config, 24)
            defines += f"#define SORT_FEATURES {features}\n#define SORT_THRESHOLD {threshold}\n"
        if name == software_clz:
            defines += "#define SORT_SOFTWARE_CLZ\n"
        if defines:
            source = variant_source.read_text()
            variant_source = work / f"sort-{index}.tuzo"
            variant_source.write_text(defines + source)
        commands[name] = [args.tuzoc.resolve(), "-tuir-backend", "llvm", "-O3", variant_source]

    builds = {name: [] for name in variants}
    for trial in range(args.build_samples + 1):
        for name in rotate(list(variants), trial):
            paths[name].unlink(missing_ok=True)
            elapsed, _ = measure([*commands[name], "-o", paths[name]], work, env)
            if trial:
                builds[name].append(elapsed)

    print(f"Sort input: {args.sort_input}", flush=True)
    samples = {name: {} for name in variants}
    for batches in (1, 40):
        expected = {seed: reference_collection(int(seed), batches, repeated_keys) for seed in SEEDS}
        for name in variants:
            samples[name][batches] = []
            for seed in SEEDS:
                _, output = measure([paths[name], seed, str(batches)], work, env)
                if output != expected[seed]:
                    raise ValueError(f"Different output from {name} with seed {seed}, {batches} batches")
        for trial in range(args.run_samples):
            seed = SEEDS[trial % len(SEEDS)]
            for name in rotate(list(variants), trial // len(SEEDS)):
                elapsed, output = measure([paths[name], seed, str(batches)], work, env)
                if output != expected[seed]:
                    raise ValueError(f"Changed output from {name} with seed {seed}, {batches} batches")
                samples[name][batches].append(elapsed)
        print(f"Collection x{batches}: verified both inputs", flush=True)

    print("| Variant | Build median (ms) | Binary (bytes) | Object (bytes) | Object __text (bytes) | x1 median (ms) | x40 median (ms) | x40 min–max (ms) |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|")
    for name in variants:
        obj = paths[name].with_suffix(".o")
        measure([*commands[name], "-c", "-o", obj], work, env)
        _, layout = measure(["/usr/bin/size", "-m", obj], work, env)
        text_size = next(line.split(b":", 1)[1].strip().decode() for line in layout.splitlines()
                         if line.lstrip().startswith(b"Section (__TEXT, __text):"))
        short, long = samples[name][1], samples[name][40]
        print(f"| {name} | {median(builds[name]):.1f} | {paths[name].stat().st_size} | "
              f"{obj.stat().st_size} | {text_size} | {median(short):.3f} | {median(long):.3f} | "
              f"{min(long):.3f}–{max(long):.3f} |")


def main():
    parser = argparse.ArgumentParser(description="Compare native Tuzo, C++, Rust, Swift and Zig on macOS, with Objective-C in the value suite.")
    parser.add_argument("--tuzoc", type=Path, default=SOURCE.parents[1] / "target/release/tuzoc")
    parser.add_argument("--build-samples", type=int, default=5)
    parser.add_argument("--run-samples", type=int, default=10)
    parser.add_argument("--zig-llvm", action="store_true")
    parser.add_argument("--suite", choices=("basic", "advanced", "value", "sort"), default="basic")
    parser.add_argument("--sort-input", choices=("random", "repeated"), default="random")
    args = parser.parse_args()
    if args.build_samples < 1 or args.run_samples < 1:
        parser.error("sample counts must be positive")
    with TemporaryDirectory(prefix="tuzo-perf-") as folder:
        if args.suite == "sort":
            benchmark_sort(args, Path(folder))
        else:
            benchmark(args, Path(folder))


if __name__ == "__main__":
    main()
