use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

fn temp_dir() -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tuzoc-async-main-{}-{id}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn tuzoc(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuzoc"))
        .env("LC_ALL", "C")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn write_source(dir: &Path, source: &str) -> &'static str {
    fs::write(dir.join("probe.tuzo"), source).unwrap();
    "probe.tuzo"
}

fn build_and_run(dir: &Path, source: &str, pipeline: &[&str], level: &str) -> i32 {
    let input = write_source(dir, source);
    let output = tuzoc(dir, &[pipeline, &[level], &[input, "-o", "probe"]].concat());
    assert!(
        output.status.success(),
        "tuzoc failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Command::new(dir.join("probe"))
        .status()
        .unwrap()
        .code()
        .expect("terminated by signal")
}

#[test]
fn async_main_awaits_chain_and_returns_int_exit() {
    let dir = temp_dir();
    let source = r#"
async int leaf(void) { return 41; }
async int middle(void) { int v = await leaf(); return v + 1; }
async int main(void) { int v = await middle(); return v + 1; }
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(
            build_and_run(&dir, source, &["-tuir-backend", "llvm"], level),
            43,
            "{level}"
        );
        let input = write_source(&dir, source);
        let ir = tuzoc(
            &dir,
            &[
                "-tuir-backend",
                "llvm",
                "-S",
                "-emit-llvm",
                level,
                input,
                "-o",
                "probe.ll",
            ],
        );
        assert!(
            ir.status.success(),
            "{}",
            String::from_utf8_lossy(&ir.stderr)
        );
        let text = fs::read_to_string(dir.join("probe.ll")).unwrap();
        assert!(text.contains("define i32 @main()"), "{text}");
        assert!(!text.contains("define ptr @main("), "{text}");
        assert!(text.contains("@tuzo_async_state___function_main"), "{text}");
        assert!(text.contains("@tuzo_task_await_consume"), "{text}");
    }
}

#[test]
fn async_method_and_main_await_inside_autorelease_pools() {
    let dir = temp_dir();
    let source = r#"
#import <Foundation/NPObject.tuzo>

async int leaf(int value) { return value; }

@interface Worker : NPObject
- (async int)compute:(int)value;
- (int)offset;
@end

@implementation Worker
- (int)offset { return 3; }
- (async int)compute:(int)value {
    @autoreleasepool {
        int result = await leaf(value);
        return result + [self offset];
    }
}
@end

async int main(void) {
    @autoreleasepool {
        Worker worker = [[Worker alloc] init];
        return await [worker compute:39];
    }
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 42, "{level}");
    }
}

#[test]
fn async_method_resolves_value_receivers_across_await() {
    let dir = temp_dir();
    let source = r#"
#import <Foundation/NPObject.tuzo>

struct Stats { int units; };
struct Load { struct Stats stats; };

@interface struct Stats
- (void)addUnits:(int)units;
- (int)total const;
@end
@implementation struct Stats
- (void)addUnits:(int)units { self->units += units; }
- (int)total const { return self->units; }
@end

async int fetch(void) { return 23; }

@interface Loader : NPObject
+ (async int)load:(struct Load)initial;
@end
@implementation Loader : NPObject
+ (async int)load:(struct Load)initial {
    Stats stats = {0};
    [stats addUnits:[initial.stats total]];
    int units = await fetch();
    [stats addUnits:units];
    return [stats total];
}
@end

async int main(void) {
    struct Load initial = {{19}};
    return await [Loader load:initial];
}
"#;
    let legacy_source = source.replace("    Stats stats", "    struct Stats stats");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 42);
        assert_eq!(
            build_and_run(&dir, &legacy_source, &["-pipeline", "legacy"], level),
            42
        );
    }
}

#[test]
fn legacy_async_free_function_resolves_namespaced_value_receivers() {
    let dir = temp_dir();
    let source = r#"
#import <Foundation/NPObject.tuzo>

@namespace Stress
struct Counter { int count; };
@implementation struct Counter
+ (Counter)empty { return (Counter){0}; }
- (void)add:(int)value { self->count += value; }
- (int)take { return self->count--; }
- (int)size const { return self->count; }
@end
@endns

struct Counter { int unrelated; };
async int step(int value) { return value; }
async int run(int seed) {
    Stress::Counter counter = [Stress::Counter empty];
    for (auto i in 0..<2) {
        int value = await step(seed + i);
        [counter add:value];
    }
    int first = [counter take];
    return first + [counter size];
}
async int main(void) { return await run(10); }
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(
            build_and_run(&dir, source, &["-pipeline", "legacy"], level),
            41
        );
    }
}

#[test]
fn async_object_result_survives_child_pool_and_consuming_await() {
    let dir = temp_dir();
    let source = r#"
#import <Foundation/NPObject.tuzo>

static int destroyed;
@interface Result : NPObject
+ (async Result )make;
- (int)value;
@end
@implementation Result : NPObject
+ (async Result )make {
    Result result = [[Result alloc] init];
    return result;
}
- (int)value { return 42; }
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

async Result makeResult(void) {
    @noarc { return [[[Result alloc] init] autorelease]; }
}

typedef Result ResultPointer;
async ResultPointer makeOwnedResult(void) { return [[Result alloc] init]; }

static int number = 17;
static Result slot;
async int *makePointer(void) { return &number; }
async Result *makeSlotPointer(void) { return &slot; }
async id makeId(void) { return [[Result alloc] init]; }
async id makeNil(void) { return nil; }

async int verify(void) {
    Result result = await makeResult();
    if (destroyed != 0) return 1;
    if ([result value] != 42) return 2;
    Result owned = await makeOwnedResult();
    if ([owned value] != 42) return 7;
    Result *slotPointer = await makeSlotPointer();
    if (slotPointer != &slot) return 8;
    id object = await makeId();
    if ([(Result )object value] != 42) return 9;
    id nullObject = await makeNil();
    if (nullObject != nil) return 10;
    int *pointer = await makePointer();
    return pointer == &number && *pointer == 17 ? 0 : 4;
}

async int verifyHeld(void) {
    int before = destroyed;
    NPTask<Result> task = [NPTask spawn:async ^Result  { return await [Result make]; }];
    Result first = await task;
    Result second = await task;
    tuzo_task_dispose(task);
    if (destroyed != before) return 5;
    return first == second && [second value] == 42 ? 0 : 6;
}

static void discard(void) {
    NPTask<Result> task = [NPTask spawn:async ^Result  { return [[Result alloc] init]; }];
    tuzo_task_start(task);
    tuzo_sched_run();
    tuzo_task_dispose(task);
}

static int run(void) {
    int status = [NPTask blockOn:async ^int { return await verify(); }];
    if (status != 0) return status;
    return [NPTask blockOn:async ^int { return await verifyHeld(); }];
}

int main(void) {
    int status = 0;
    @autoreleasepool {
        status = run();
        discard();
    }
    if (status != 0) return status;
    return destroyed == 5 ? 0 : 3;
}
"#;
    for pipeline in [&[][..], &["-pipeline", "legacy"][..]] {
        for level in ["-O0", "-O2"] {
            assert_eq!(
                build_and_run(&dir, source, pipeline, level),
                0,
                "{pipeline:?} {level}"
            );
        }
    }
}

#[test]
fn sync_main_entry_keeps_fallthrough_and_exit_code() {
    let dir = temp_dir();
    for (source, expected) in [
        ("int main(void) { return 37; }\n", 37),
        ("int main(void) { }\n", 0),
        ("int main(int argc, char **argv) { return argc; }\n", 1),
    ] {
        assert_eq!(
            build_and_run(&dir, source, &["-tuir-backend", "llvm"], "-O0"),
            expected,
            "{source}"
        );
    }
}

#[test]
fn async_main_fallthrough_and_explicit_exit_code() {
    let dir = temp_dir();
    let pipeline = ["-tuir-backend", "llvm"];
    assert_eq!(
        build_and_run(&dir, "async int main(void) { }\n", &pipeline, "-O0"),
        0
    );
    assert_eq!(
        build_and_run(
            &dir,
            "async int main(void) { return -1; }\n",
            &pipeline,
            "-O0"
        ),
        255
    );
    assert_eq!(
        build_and_run(
            &dir,
            "async int main(void) { return 9; }\n",
            &pipeline,
            "-O2"
        ),
        9
    );
}

#[test]
fn async_main_signature_rejections_are_source_located() {
    let dir = temp_dir();
    let pipeline = ["-tuir-backend", "llvm"];
    for (source, expected) in [
        (
            "async void main(void) { }\n",
            "async main must return 'int'",
        ),
        (
            "async unsigned int main(void) { return 0; }\n",
            "async main must return 'int'",
        ),
        (
            "async int *main(void) { return 0; }\n",
            "async main must return 'int'",
        ),
        (
            "async int main(long argc, char **argv) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc, char *argv) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc, char **argv, int extra) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int, char **) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(int argc, ...) { return 0; }\n",
            "async main parameters must be '(void)' or '(int argc, char **argv)'",
        ),
        (
            "async int main(void) throws (NPObject) { return 0; }\n",
            "async main cannot declare 'throws'",
        ),
    ] {
        let input = write_source(&dir, source);
        let output = tuzoc(&dir, &[&pipeline[..], &[input, "-o", "probe"]].concat());
        assert!(!output.status.success(), "unexpected success: {source}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "missing `{expected}`:\n{stderr}");
        assert!(
            stderr.contains("probe.tuzo:"),
            "not source located:\n{stderr}"
        );
    }
}

#[test]
fn async_main_forwards_argc_and_argv_to_the_root_task() {
    let dir = temp_dir();
    let source = r#"
int first_len = -1;
int seen_argc = -1;
async int note(int argc, char **argv) {
    seen_argc = argc;
    first_len = 0;
    if (argc > 1) { while (argv[1][first_len]) { first_len = first_len + 1; } }
    return argc;
}
async int main(int argc, char **argv) {
    int v = await note(argc, argv);
    if (seen_argc != argc) { return 91; }
    if (argv[argc] != 0) { return 92; }
    return v * 10 + first_len;
}
"#;
    for (pipeline, level) in [
        (&["-tuir-backend", "llvm"][..], "-O0"),
        (&["-tuir-backend", "llvm"][..], "-O2"),
        (&["-pipeline", "legacy"][..], "-O0"),
        (&["-pipeline", "legacy"][..], "-O2"),
    ] {
        let input = write_source(&dir, source);
        let output = tuzoc(
            &dir,
            &[pipeline, &[level], &[input, "-o", "probe"]].concat(),
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let code = Command::new(dir.join("probe"))
            .arg("hello")
            .arg("bigger")
            .status()
            .unwrap()
            .code()
            .unwrap();
        assert_eq!(code, 3 * 10 + 5, "{pipeline:?} {level}");
    }

    let array_spelling = r#"
async int main(int argc, char *argv[]) {
    int v = 0;
    if (argc > 1) { while (argv[1][v]) { v = v + 1; } }
    if (argv[argc] != 0) { return 92; }
    return v;
}
"#;
    for (pipeline, level) in [
        (&["-tuir-backend", "llvm"][..], "-O0"),
        (&["-tuir-backend", "llvm"][..], "-O2"),
        (&["-pipeline", "legacy"][..], "-O0"),
        (&["-pipeline", "legacy"][..], "-O2"),
    ] {
        let input = write_source(&dir, array_spelling);
        let output = tuzoc(
            &dir,
            &[pipeline, &[level], &[input, "-o", "probe"]].concat(),
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let code = Command::new(dir.join("probe"))
            .arg("xyz")
            .status()
            .unwrap()
            .code()
            .unwrap();
        assert_eq!(code, 3, "{pipeline:?} {level}");
    }
}

#[test]
fn duplicate_entry_points_are_reported_before_any_synth_state() {
    let dir = temp_dir();
    let pipeline = ["-tuir-backend", "llvm"];
    for source in [
        "async int main(void) { return 0; }\nasync int main(void) { return 1; }\n",
        "int main(void) { return 0; }\nasync int main(void) { return 1; }\n",
    ] {
        let input = write_source(&dir, source);
        let output = tuzoc(&dir, &[&pipeline[..], &[input, "-o", "probe"]].concat());
        assert!(!output.status.success(), "unexpected success: {source}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("probe.tuzo:2:1: error: main: duplicate definition of the entry point"),
            "{stderr}"
        );
        assert!(
            stderr.contains(
                "probe.tuzo:1:1: error: main: previous definition of the entry point is here"
            ),
            "{stderr}"
        );
        assert!(
            !stderr.contains("tuzo_async_state___function_main"),
            "{stderr}"
        );
        assert!(
            !stderr.contains("duplicate TUIR function definition"),
            "{stderr}"
        );
    }
}

#[test]
fn unsupported_paths_name_the_llvm_pipeline() {
    let dir = temp_dir();
    let input = write_source(&dir, "async int main(void) { return 0; }\n");
    let adapter = tuzoc(&dir, &["-emit-c", input, "-o", "probe.c"]);
    assert!(!adapter.status.success());
    let stderr = String::from_utf8_lossy(&adapter.stderr);
    assert!(
        stderr.contains("async main requires the TUIR LLVM backend"),
        "{stderr}"
    );
    assert!(stderr.contains("`-tuir-backend llvm`"), "{stderr}");

    let input = write_source(
        &dir,
        "async int leaf(void) { return 0; }\nint main(void) { return 0; }\n",
    );
    let adapter = tuzoc(&dir, &["-emit-c", input, "-o", "probe.c"]);
    assert!(!adapter.status.success());
    let stderr = String::from_utf8_lossy(&adapter.stderr);
    assert!(
        stderr.contains("async functions are not supported by the TUIR C adapter"),
        "{stderr}"
    );
    assert!(stderr.contains("`-tuir-backend llvm`"), "{stderr}");

    let input = write_source(&dir, "async int main(void) { return 0; }\n");
    let freestanding = tuzoc(
        &dir,
        &[
            "-pipeline",
            "legacy",
            "-ffreestanding",
            input,
            "-o",
            "probe",
        ],
    );
    assert!(!freestanding.status.success());
    let stderr = String::from_utf8_lossy(&freestanding.stderr);
    assert!(
        stderr.contains("async main requires the hosted runtime"),
        "{stderr}"
    );
}

#[test]
fn legacy_pipeline_still_supports_async_main() {
    let dir = temp_dir();
    let source = r#"
async int leaf(void) { return 41; }
async int middle(void) { int v = await leaf(); return v + 1; }
async int main(void) { int v = await middle(); return v; }
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(
            build_and_run(&dir, source, &["-pipeline", "legacy"], level),
            42,
            "{level}"
        );
    }
}
