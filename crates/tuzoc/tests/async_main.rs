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
fn trailing_async_is_a_source_error_in_both_pipelines() {
    let dir = temp_dir();
    let input = write_source(
        &dir,
        "\
@interface Probe
- (int)instance const async throws;
+ (int)classMethod async;
@end
int declared(void) async;
int defined(void) throws(int) async { return 1; }
",
    );
    for mode in ["-rewrite-tuzo", "-emit-tuir"] {
        let mut args = vec![mode];
        if mode == "-emit-tuir" {
            args.push("-S");
        }
        args.extend([input, "-o", "probe.out"]);
        let output = tuzoc(&dir, &args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{mode}: {stderr}");
        assert_eq!(
            stderr.matches("trailing 'async' is no longer supported").count(),
            4,
            "{mode}: {stderr}"
        );
        for (line, col) in [(2, 23), (3, 20), (5, 20), (6, 31)] {
            assert!(stderr.contains(&format!("{input}:{line}:{col}:")), "{mode}: {stderr}");
        }
        assert!(!dir.join("probe.out").exists());
    }
    fs::remove_dir_all(dir).unwrap();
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
- async (int)compute:(int)value;
- (int)offset;
@end

@implementation Worker
- (int)offset { return 3; }
- async (int)compute:(int)value {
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
+ async (int)load:(struct Load)initial;
@end
@implementation Loader : NPObject
+ async (int)load:(struct Load)initial {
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
+ async (Result )make;
- (int)value;
@end
@implementation Result : NPObject
+ async (Result )make {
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
fn task_outcome_observes_without_rethrowing() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

async int succeed(void) { return 42; }
async int fail(id original) throws { @throw original; }

async int main(void) {
    @autoreleasepool {
        id original = [[NPObject alloc] init];
        auto inferred_direct = await [NPTask outcomeOf:succeed()];
        if ([inferred_direct kind] != NPTaskSucceeded || [inferred_direct value] != 42) return 1;
        NPTaskOutcome<int> direct = await [NPTask outcomeOf:succeed()];
        if ([direct kind] != NPTaskSucceeded || [direct value] != 42) return 6;
        NPTask<int> task = [NPTask spawn:async ^int { return await fail(original); }];
        @try {
            NPTaskOutcome<int> direct_failure = await [NPTask outcomeOf:fail(original)];
            if ([direct_failure kind] != NPTaskFailed || [direct_failure exception] != original) return 5;
            NPTaskOutcome<int> first = await [task outcome];
            NPTaskOutcome<int> second = await [task outcome];
            tuzo_task_dispose(task);
            if ([first kind] != NPTaskFailed || [second kind] != NPTaskFailed) return 2;
            if ([first exception] != original || [second exception] != original) return 3;
        } @catch (id error) {
            return 4;
        }
    }
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn task_outcome_observes_generated_task_cancelled_before_entry() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int entered;
static int destroyed;
static int cancel_receiver_calls;
static int object_cancel_calls;
static NPTask<int> select_task(NPTask<int> task) {
    ++cancel_receiver_calls;
    return task;
}
@interface Capture : NPObject
- (int)read;
- (void)cancel;
@end
@implementation Capture : NPObject
- (int)read { ++entered; return 42; }
- (void)cancel { ++object_cancel_calls; }
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    for (int cancel = 0; cancel < 2; ++cancel) {
        Capture object = [[Capture alloc] init];
        [object cancel];
        NPTask<int> task = [NPTask spawn:async ^int { return [object read]; }];
        object = nil;
        if (destroyed != cancel) return 1;
        if (cancel) [select_task(task) cancel];
        if (cancel_receiver_calls != cancel || object_cancel_calls != cancel + 1) return 9;
        @try {
            NPTaskOutcome<int> first = await [task outcome];
            NPTaskOutcome<int> second = await [task outcome];
            if (destroyed != cancel + 1) return 8;
            tuzo_task_dispose(task);
            if ([first kind] != [second kind]) return 2;
            if (cancel) {
                if ([first kind] != NPTaskCancelled) return 3;
            } else {
                if ([first kind] != NPTaskSucceeded || [first value] != 42) return 4;
            }
        } @catch (id error) {
            return 5;
        }
        if (entered != 1) return 6;
        if (tuzo_task_live_count() != baseline) return 7;
    }
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn task_outcome_observes_cancellation_after_source_cleanup_exit() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;

async int operation(int cancel) {
    @defer { trace = trace * 10 + 4; }
    @try {
        trace = 1;
        if (cancel == 2) @throw [[NPObject alloc] init];
        if (cancel) tuzo_task_request_cancel(tuzo_task_current());
        [NPTask checkCancellation];
        trace = trace * 10 + 2;
    } @catch (id error) {
        trace = trace * 10 + 9;
        if (cancel == 2) tuzo_task_request_cancel(tuzo_task_current());
        [NPTask checkCancellation];
    } @finally {
        trace = trace * 10 + 3;
    }
    return 42;
}

async int main(void) {
    NPTaskOutcome<int> success = await [NPTask outcomeOf:operation(0)];
    if ([success kind] != NPTaskSucceeded || [success value] != 42) return 1;
    if (trace != 1234) return 2;
    NPTaskOutcome<int> cancelled = await [NPTask outcomeOf:operation(1)];
    if ([cancelled kind] != NPTaskCancelled) return 3;
    if (trace != 134) return 4;
    NPTaskOutcome<int> caught = await [NPTask outcomeOf:operation(2)];
    if ([caught kind] != NPTaskCancelled) return 5;
    if (trace != 1934) return 6;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_checkpoint_runs_defer_without_eh_syntax() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int trace;

async int number(void) { return 42; }

async void operation(int cancel) {
    @defer { trace = trace * 10 + 3; }
    trace = 1;
    if (cancel) tuzo_task_request_cancel(tuzo_task_current());
    ([NPTask checkCancellation]);
    trace = trace * 10 + 2;
}

async int main(void) {
    NPTaskOutcome<void> success = await [NPTask outcomeOf:operation(0)];
    if ([success kind] != NPTaskSucceeded || trace != 123) return 1;
    NPTaskOutcome<void> cancelled = await [NPTask outcomeOf:operation(1)];
    if ([cancelled kind] != NPTaskCancelled || trace != 13) return 2;
    NPTaskOutcome<int> integer = await [NPTask outcomeOf:number()];
    if ([integer kind] != NPTaskSucceeded || [integer value] != 42) return 3;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_checkpoint_respects_local_receiver() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;

@interface CheckpointProbe : NPObject
- (void)checkCancellation;
@end

@implementation CheckpointProbe
- (void)checkCancellation { trace = trace * 10 + 2; }
@end

async void operation(void) {
    @defer { trace = trace * 10 + 4; }
    trace = 1;
    tuzo_task_request_cancel(tuzo_task_current());
    {
        CheckpointProbe NPTask = [[CheckpointProbe alloc] init];
        [NPTask checkCancellation];
    }
    trace = trace * 10 + 3;
    [NPTask checkCancellation];
    trace = 0;
}

async int main(void) {
    NPTaskOutcome<void> result = await [NPTask outcomeOf:operation()];
    return [result kind] != NPTaskCancelled || trace != 1234;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_cancel_parked_shared_observer() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int entered;
static int finished;
static int cleanup;
static int cancelled_deliveries;
static int survivor_value;

async int leaf(void) { return 37; }

async int main(void) {
    NPTask<int> target = [NPTask spawn:async ^int {
        int value = await leaf();
        finished = 1;
        return value;
    }];
    NPTask<int> victim = [NPTask spawn:async ^int {
        @defer { cleanup = finished ? 2 : 1; }
        ++entered;
#ifdef ORDINARY_WAIT
        int value = await target;
#else
        NPTaskOutcome<int> outcome = await [target outcome];
        int value = [outcome kind];
#endif
        ++cancelled_deliveries;
        return value;
    }];
    NPTask<int> survivor = [NPTask spawn:async ^int {
        ++entered;
#ifdef ORDINARY_WAIT
        survivor_value = await target;
#else
        NPTaskOutcome<int> outcome = await [target outcome];
        if ([outcome kind] == NPTaskSucceeded) survivor_value = [outcome value];
#endif
        return 0;
    }];
    NPTask<int> requester = [NPTask spawn:async ^int {
        if (entered != 2 || finished) return 1;
        [victim cancel];
        return 0;
    }];
    NPTaskOutcome<int> request_result = await [requester outcome];
    NPTaskOutcome<int> survivor_result = await [survivor outcome];
    NPTaskOutcome<int> victim_result = await [victim outcome];
    tuzo_task_dispose(requester);
    tuzo_task_dispose(victim);
    tuzo_task_dispose(survivor);
    tuzo_task_dispose(target);
    if ([request_result kind] != NPTaskSucceeded || [request_result value] != 0) return 1;
    if ([survivor_result kind] != NPTaskSucceeded || survivor_value != 37) return 2;
    if (cancelled_deliveries) return 3;
    if (cleanup != 1 || [victim_result kind] != NPTaskCancelled) return 4;
    return 0;
}
"#;
    let ordinary = format!("#define ORDINARY_WAIT 1\n{source}");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "Outcome {level}");
        assert_eq!(
            build_and_run(&dir, &ordinary, &[], level),
            0,
            "ordinary await {level}"
        );
    }
}

#[test]
fn task_outcome_cancel_parked_direct_observer() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int trace;
static int delivered;

async int tick(void) { return 0; }

async int gate(void) {
    await tick();
    return 37;
}

async int child(void) {
    @defer { trace = trace * 10 + 3; }
    trace = 1;
    switch (trace) {
        case 1: {
            NPTaskOutcome<int> result = await [NPTask outcomeOf:gate()];
            delivered = 1;
            return [result value];
        }
        default: return -1;
    }
}

async int main(void) {
    NPTask<int> parent = [NPTask spawn:async ^int {
        @defer { trace = trace * 10 + 4; }
        NPTaskOutcome<int> result = await [NPTask outcomeOf:child()];
        delivered = 2;
        return [result value];
    }];
    NPTask<int> requester = [NPTask spawn:async ^int {
        await tick();
        if (trace != 1 || delivered) return 1;
        trace = 12;
        [parent cancel];
        return 0;
    }];
    NPTaskOutcome<int> request = await [requester outcome];
    NPTaskOutcome<int> result = await [parent outcome];
    tuzo_task_dispose(requester);
    tuzo_task_dispose(parent);
    if ([request kind] != NPTaskSucceeded || [request value] != 0) return 1;
    if ([result kind] != NPTaskCancelled) return 2;
    if (delivered) return 3 + delivered;
    if (trace != 1234) return 6;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_cancellation_skips_direct_operand() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int trace;

static int argument(int cancel) {
    trace = trace * 10 + 2;
    if (cancel) tuzo_task_request_cancel(tuzo_task_current());
    return 37;
}

async int child(int value) {
    trace = trace * 10 + 3;
    return value;
}

async int parent(int cancel) {
    @defer { trace = trace * 10 + 4; }
    trace = 1;
    if (cancel == 2) tuzo_task_request_cancel(tuzo_task_current());
    NPTaskOutcome<int> outcome = await [NPTask outcomeOf:child(argument(cancel == 1))];
    if ([outcome kind] == NPTaskCancelled) return -1;
    return [outcome value];
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> normal = await [NPTask outcomeOf:parent(0)];
    if ([normal kind] != NPTaskSucceeded || [normal value] != 37 || trace != 1234) return 1;
    NPTaskOutcome<int> cancelled = await [NPTask outcomeOf:parent(1)];
    if ([cancelled kind] != NPTaskCancelled || trace != 124) return 2;
    NPTaskOutcome<int> pre_cancelled = await [NPTask outcomeOf:parent(2)];
    if ([pre_cancelled kind] != NPTaskCancelled || trace != 14) return 3;
    if (tuzo_task_live_count() != baseline) return 4;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_cancellation_skips_shared_receiver() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int evaluations;
static int cleanup;

static void mark(void) { ++evaluations; }

async int main(void) {
    NPTask<int> target = [NPTask spawn:async ^int { return 37; }];
    NPTask<int> normal = [NPTask spawn:async ^int {
        NPTaskOutcome<int> result = await [(mark(), target) outcome];
        return [result value];
    }];
    NPTaskOutcome<int> result = await [normal outcome];
    tuzo_task_dispose(normal);
    if ([result kind] != NPTaskSucceeded || [result value] != 37 || evaluations != 1) return 1;

    NPTask<int> victim = [NPTask spawn:async ^int {
        @defer { ++cleanup; }
        tuzo_task_request_cancel(tuzo_task_current());
        NPTaskOutcome<int> unused = await [(mark(), target) outcome];
        return [unused value];
    }];
    NPTaskOutcome<int> cancelled = await [victim outcome];
    tuzo_task_dispose(victim);
    tuzo_task_dispose(target);
    if ([cancelled kind] != NPTaskCancelled || evaluations != 1 || cleanup != 1) return 2;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_cancel_shared_observer_after_wake() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int entered;
static int finished;
static int delivered;
static int cleaned;
static int destroyed;

@interface Payload : NPObject
@end
@implementation Payload : NPObject
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

async int tick(void) { return 37; }

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTask<Payload> target = [NPTask spawn:async ^Payload {
        await tick();
        finished = 1;
        return [[Payload alloc] init];
    }];
    NPTask<int> observer = [NPTask spawn:async ^int {
        @defer { ++cleaned; }
        entered = 1;
        NPTaskOutcome<Payload> result = await [target outcome];
        delivered = [result kind] == NPTaskSucceeded;
        return delivered;
    }];
    NPTask<int> requester = [NPTask spawn:async ^int {
        await tick();
        if (!entered || !finished || delivered || cleaned || destroyed) return 1;
        tuzo_task_dispose(target);
        if (destroyed) return 2;
        [observer cancel];
        return 0;
    }];
    NPTaskOutcome<int> request = await [requester outcome];
    NPTaskOutcome<int> result = await [observer outcome];
    tuzo_task_dispose(requester);
    tuzo_task_dispose(observer);
    if ([request kind] != NPTaskSucceeded || [request value] != 0) return 1;
    if ([result kind] != NPTaskCancelled || delivered || cleaned != 1) return 2;
    if (destroyed != 1 || tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_cancel_shared_failure_after_wake() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int entered;
static int thrown;
static int delivered;
static int caught;
static int cleaned;
static int destroyed;

@interface Failure : NPObject
@end
@implementation Failure : NPObject
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

async int tick(void) { return 37; }

async int fail(void) throws {
    ++thrown;
    Failure error = [[Failure alloc] init];
    @throw error;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTask<int> target = [NPTask spawn:async ^int { return await fail(); }];
    NPTask<int> observer = [NPTask spawn:async ^int {
        @defer { ++cleaned; }
        ++entered;
        @try {
            NPTaskOutcome<int> result = await [target outcome];
            ++delivered;
        } @catch (id error) { ++caught; }
        return 0;
    }];
    NPTask<int> requester = [NPTask spawn:async ^int {
        await tick();
        if (entered != 1 || thrown != 1 || delivered || caught || cleaned || destroyed) return 1;
        tuzo_task_dispose(target);
        if (destroyed) return 2;
        [observer cancel];
        return 0;
    }];
    NPTaskOutcome<int> request = await [requester outcome];
    NPTaskOutcome<int> result = await [observer outcome];
    tuzo_task_dispose(requester);
    tuzo_task_dispose(observer);
    if ([request kind] != NPTaskSucceeded || [request value] != 0) return 1;
    if ([result kind] != NPTaskCancelled || delivered || caught || cleaned != 1) return 2;
    if (destroyed != 1 || tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    let ordinary = source.replace("NPTaskOutcome<int> result = await [target outcome];", "await target;");
    let delivered_failure = ordinary
        .replace("    tuzo_task_dispose(target);\n        if (destroyed) return 2;\n        [observer cancel];", "")
        .replace("    tuzo_task_dispose(observer);", "    tuzo_task_dispose(observer);\n    tuzo_task_dispose(target);")
        .replace("[result kind] != NPTaskCancelled || delivered || caught || cleaned != 1",
                 "[result kind] != NPTaskSucceeded || delivered || caught != 1 || cleaned != 1");
    for level in ["-O0", "-O2"] {
        for (mode, program) in [
            ("outcome cancellation", source),
            ("ordinary cancellation", ordinary.as_str()),
            ("ordinary failure delivery", delivered_failure.as_str()),
        ] {
            assert_eq!(build_and_run(&dir, program, &[], level), 0, "{mode} {level}");
        }
    }
}

#[test]
fn ordinary_await_cancels_parked_exclusive_child() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int parent_entered;
static int child_entered;
static int cleanup;
static int delivered;

async int leaf(void) { return 37; }

async int gate(void) { return await leaf(); }

async int child(void) {
    @defer { cleanup = cleanup * 10 + 1; }
    ++child_entered;
    int value = await gate();
    ++delivered;
    return value;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTask<int> parent = [NPTask spawn:async ^int {
        @defer { cleanup = cleanup * 10 + 2; }
        ++parent_entered;
        int value = await child();
        ++delivered;
        return value;
    }];
    NPTask<int> requester = [NPTask spawn:async ^int {
        await leaf();
        if (parent_entered != 1 || child_entered != 1 || cleanup || delivered) return 1;
        [parent cancel];
        return 0;
    }];
    NPTaskOutcome<int> request = await [requester outcome];
    NPTaskOutcome<int> result = await [parent outcome];
    tuzo_task_dispose(requester);
    tuzo_task_dispose(parent);
    if ([request kind] != NPTaskSucceeded || [request value] != 0) return 1;
    if ([result kind] != NPTaskCancelled) return 2;
    if (cleanup != 12 || delivered || tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_masks_pending_cancellation_during_finally_wait() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;
static int caught;

async int leaf(void) {
    trace = trace * 10 + 3;
    return 37;
}

async int child(void) { return await leaf(); }

async int worker(void) {
    @defer { trace = trace * 10 + 6; }
    @try {
        trace = 1;
#ifdef ALREADY_CANCELLED
        tuzo_task_request_cancel(tuzo_task_current());
        [NPTask checkCancellation];
#endif
    } @finally {
        trace = trace * 10 + 2;
        tuzo_task_request_cancel(tuzo_task_current());
        [NPTask checkCancellation];
        @try {
            int value = await child();
            trace = trace * 10 + (value == 37 ? 4 : 9);
        } @catch (id ex) {
            ++caught;
        }
    }
    trace = trace * 10 + 5;
    [NPTask checkCancellation];
    trace = 0;
    return 1;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker()];
    if ([result kind] != NPTaskCancelled) return 1;
#ifdef ALREADY_CANCELLED
    if (trace != 12346 || caught) return 2;
#else
    if (trace != 123456 || caught) return 2;
#endif
    if (tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    let already_cancelled = format!("#define ALREADY_CANCELLED 1\n{source}");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "pending at {level}");
        assert_eq!(
            build_and_run(&dir, &already_cancelled, &[], level),
            0,
            "accepted at {level}"
        );
    }
}

#[test]
fn ordinary_await_propagates_child_cancellation_outside_cleanup() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int cleaned;
static int delivered;
static int caught;

async int child(void) {
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
    return 37;
}

async int direct(void) {
    @defer { ++cleaned; }
    @try {
        int value = await child();
        ++delivered;
        return value;
    } @catch (id error) { ++caught; }
    return 81;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> exclusive = await [NPTask outcomeOf:direct()];
    if ([exclusive kind] != NPTaskCancelled || cleaned != 1 || delivered || caught) return 1;
    NPTask<int> target = [NPTask spawn:async ^int {
        tuzo_task_request_cancel(tuzo_task_current());
        [NPTask checkCancellation];
        return 37;
    }];
    NPTask<int> waiter = [NPTask spawn:async ^int {
        @defer { ++cleaned; }
        @try {
            int value = await target;
            ++delivered;
            return value;
        } @catch (id error) { ++caught; }
        return 81;
    }];
    NPTaskOutcome<int> shared = await [waiter outcome];
    NPTaskOutcome<int> observed = await [target outcome];
    tuzo_task_dispose(waiter);
    tuzo_task_dispose(target);
    if ([shared kind] != NPTaskCancelled || [observed kind] != NPTaskCancelled) return 2;
    if (cleaned != 2 || delivered || caught || tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_observes_child_cancellation_during_finally() {
    child_cancellation_during_finally(false);
}

#[test]
fn ordinary_await_handles_child_cancellation_during_finally() {
    child_cancellation_during_finally(true);
}

fn child_cancellation_during_finally(ordinary: bool) {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;
static id original;

async int child(void) {
    trace = trace * 10 + 3;
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
    return 37;
}

static int mark_return(void) {
    trace = trace * 10 + 6;
    return 27;
}

async int worker(int entry) throws(NPObject) {
    trace = 1;
    @defer { trace = trace * 10 + 5; }
    @try {
        if (entry == 3) return mark_return();
        if (entry == 1) { @throw original; }
        if (entry == 2) {
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
        }
    } @finally {
        trace = trace * 10 + 2;
#ifdef ORDINARY_WAIT
        await child();
#else
        NPTaskOutcome<int> child_result = await [NPTask outcomeOf:child()];
        if ([child_result kind] != NPTaskCancelled) trace = 99;
#endif
        trace = trace * 10 + 4;
    }
#ifdef ORDINARY_WAIT
    trace = 99;
#endif
    return 17;
}

async int main(void) {
    int entry = CLEANUP_ENTRY;
    size_t baseline = tuzo_task_live_count();
    original = [[NPObject alloc] init];
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker(entry)];
#ifdef ORDINARY_WAIT
    int checks = (trace != (entry == 3 ? 16235 : 1235));
    if ((entry == 0 || entry == 3) && [result kind] != NPTaskCancelled) checks += 2;
    if (checks) return checks;
#else
    if (trace != (entry == 3 ? 162345 : 12345)) return 1;
    if ((entry == 0 || entry == 3) &&
        ([result kind] != NPTaskSucceeded || [result value] != (entry == 3 ? 27 : 17))) return 2;
#endif
    if (entry == 1 && ([result kind] != NPTaskFailed || [result exception] != original)) return 3;
    if (entry == 2 && [result kind] != NPTaskCancelled) return 4;
    if (tuzo_task_live_count() != baseline) return 5;
    return 0;
}
"#;
    let wait_mode = if ordinary { "#define ORDINARY_WAIT 1\n" } else { "" };
    let mut failures = Vec::new();
    for level in ["-O0", "-O2"] {
        for entry in [0, 1, 2, 3] {
            let fixture = format!("{wait_mode}#define CLEANUP_ENTRY {entry}\n{source}");
            let status = build_and_run(&dir, &fixture, &[], level);
            if status != 0 {
                failures.push((entry, level, status));
            }
        }
    }
    assert!(failures.is_empty(), "(entry, optimization, exit): {failures:?}");
}

#[test]
fn ordinary_failed_await_preserves_cleanup_exit_priority() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;
static id original;
static id cleanup_error;

async int child(void) throws(NPObject) {
    trace = trace * 10 + 3;
    @throw cleanup_error;
}

async int worker(int entry) throws(NPObject) {
    trace = 1;
    @defer { trace = trace * 10 + 5; }
    @try {
        if (entry == 1) { @throw original; }
        if (entry == 2) {
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
        }
    } @finally {
        trace = trace * 10 + 2;
#if WAIT_MODE == 0
        await child();
#elif WAIT_MODE == 1
        @try { await child(); }
        @catch (NPObject *error) { if (error != cleanup_error) trace = 99; }
#else
        NPTaskOutcome<int> observed = await [NPTask outcomeOf:child()];
        if ([observed kind] != NPTaskFailed || [observed exception] != cleanup_error) trace = 99;
#endif
        trace = trace * 10 + 4;
    }
    return 17;
}

async int main(void) {
    int entry = CLEANUP_ENTRY;
    size_t baseline = tuzo_task_live_count();
    original = [[NPObject alloc] init];
    cleanup_error = [[NPObject alloc] init];
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker(entry)];
    int checks = (trace != (WAIT_MODE == 0 ? 1235 : 12345));
    if (entry == 2) {
        if ([result kind] != NPTaskCancelled) checks |= 2;
    } else if (WAIT_MODE == 0 || entry == 1) {
        if ([result kind] != NPTaskFailed) checks |= 2;
        else if ([result exception] != (WAIT_MODE == 0 ? cleanup_error : original)) checks |= 4;
    } else if ([result kind] != NPTaskSucceeded || [result value] != 17) {
        checks |= 2;
    }
    if (tuzo_task_live_count() != baseline) checks |= 8;
    return checks;
}
"#;
    let mut failures = Vec::new();
    for level in ["-O0", "-O2"] {
        for mode in [0, 1, 2] {
            for entry in [0, 1, 2] {
                let fixture = format!("#define WAIT_MODE {mode}\n#define CLEANUP_ENTRY {entry}\n{source}");
                let status = build_and_run(&dir, &fixture, &[], level);
                if status != 0 {
                    failures.push((mode, entry, level, status));
                }
            }
        }
    }
    assert!(failures.is_empty(), "(wait mode, entry, optimization, exit): {failures:?}");
}

#[test]
fn failed_await_in_defer_replaces_or_preserves_pending_exit() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;
static id original;
static id cleanup_error;

async int child(void) throws(NPObject) {
    trace = trace * 10 + 3;
    @throw cleanup_error;
}

async int worker(int entry) throws(NPObject) {
    trace = 1;
    @defer { trace = trace * 10 + 5; }
    @defer {
        trace = trace * 10 + 2;
#if WAIT_MODE == 0
        await child();
#elif WAIT_MODE == 1
        @try { await child(); }
        @catch (NPObject *error) { if (error != cleanup_error) trace = 99; }
#else
        NPTaskOutcome<int> observed = await [NPTask outcomeOf:child()];
        if ([observed kind] != NPTaskFailed || [observed exception] != cleanup_error) trace = 99;
#endif
        trace = trace * 10 + 4;
    }
    if (entry == 1) { @throw original; }
    if (entry == 2) {
        tuzo_task_request_cancel(tuzo_task_current());
        [NPTask checkCancellation];
    }
    return 17;
}

async int main(void) {
    int entry = CLEANUP_ENTRY;
    size_t baseline = tuzo_task_live_count();
    original = [[NPObject alloc] init];
    cleanup_error = [[NPObject alloc] init];
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker(entry)];
    int checks = (trace != (WAIT_MODE == 0 ? 1235 : 12345));
    if (entry == 2) {
        if ([result kind] != NPTaskCancelled) checks |= 2;
    } else if (WAIT_MODE == 0 || entry == 1) {
        if ([result kind] != NPTaskFailed) checks |= 2;
        else if ([result exception] != (WAIT_MODE == 0 ? cleanup_error : original)) checks |= 4;
    } else if ([result kind] != NPTaskSucceeded || [result value] != 17) {
        checks |= 2;
    }
    if (tuzo_task_live_count() != baseline) checks |= 8;
    return checks;
}
"#;
    let mut failures = Vec::new();
    for level in ["-O0", "-O2"] {
        for mode in [0, 1, 2] {
            for entry in [0, 1, 2] {
                let fixture = format!("#define WAIT_MODE {mode}\n#define CLEANUP_ENTRY {entry}\n{source}");
                let input = write_source(&dir, &fixture);
                let build = tuzoc(&dir, &[level, input, "-o", "probe"]);
                assert!(build.status.success(), "{level}: {}", String::from_utf8_lossy(&build.stderr));
                let run = Command::new(dir.join("probe")).output().unwrap();
                let diagnostic = if mode == 0 && entry == 2 {
                    "Tuzo: exception escaped cancellation cleanup: NPObject at probe.tuzo:13\n"
                } else {
                    ""
                };
                if run.status.code() != Some(0) || run.stderr != diagnostic.as_bytes() {
                    failures.push((mode, entry, level, run.status.code(), String::from_utf8_lossy(&run.stderr).into_owned()));
                }
            }
        }
    }
    assert!(failures.is_empty(), "(wait mode, entry, optimization, exit, stderr): {failures:?}");
}

#[test]
fn defer_failure_at_block_and_void_function_fallthrough() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
static int trace;
static id original;
async void fail(void) throws(NPObject) { @throw original; }
async void terminal(void) throws(NPObject) {
    @defer { trace = trace * 10 + 1; await fail(); trace = 99; }
}
async void nested(void) throws(NPObject) {
    @defer { trace = trace * 10 + 3; }
    { @defer { trace = trace * 10 + 2; await fail(); trace = 99; } }
    trace = 99;
}
async int main(void) {
    original = [[NPObject alloc] init];
    NPTaskOutcome<void> first = await [NPTask outcomeOf:terminal()];
    int checks = [first kind] != NPTaskFailed || [first exception] != original;
    NPTaskOutcome<void> second = await [NPTask outcomeOf:nested()];
    if ([second kind] != NPTaskFailed || [second exception] != original) checks |= 2;
    if (trace != 123) checks |= 4;
    return checks;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn cancelled_task_reports_escaping_finally_failures_once_in_order() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;
static int destroyed;
static int destroyed_in_scheduler;
static int observers_entered;
static int observers_delivered;
static int both_waiting_during_cleanup;

static void record_destruction(void) {
    ++destroyed;
    if (!tuzo_task_current()) ++destroyed_in_scheduler;
}

@interface FirstFailure : NPObject
@end
@implementation FirstFailure : NPObject
- (void)dealloc { record_destruction(); [super dealloc]; }
@end
@interface SecondFailure : NPObject
@end
@implementation SecondFailure : NPObject
- (void)dealloc { record_destruction(); [super dealloc]; }
@end

async int fail_first(void) throws(NPObject) {
    FirstFailure error = [[FirstFailure alloc] init];
    @throw error;
}
async int fail_second(void) throws(NPObject) {
    SecondFailure error = [[SecondFailure alloc] init];
    @throw error;
}
async int cancel_child(void) {
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
    return 1;
}
async int worker(void) throws(NPObject) {
    @defer { trace = trace * 10 + 5; }
    @try {
        @try {
            @try {
                tuzo_task_request_cancel(tuzo_task_current());
                [NPTask checkCancellation];
                trace = 99;
            } @finally {
                both_waiting_during_cleanup = observers_entered == 2 && observers_delivered == 0;
                trace = trace * 10 + 1;
                @try { await fail_first(); }
                @catch (NPObject *error) { if (error) trace = trace * 10 + 2; }
                NPTaskOutcome<int> observed = await [NPTask outcomeOf:fail_first()];
                if ([observed kind] != NPTaskFailed) trace = 99;
                await fail_first();
                trace = 99;
            }
        } @finally {
            trace = trace * 10 + 3;
            await fail_second();
            trace = 99;
        }
    } @catch (NPObject *error) {
        trace = 99;
    } @finally {
        trace = trace * 10 + 4;
        await cancel_child();
        trace = 99;
    }
    return 17;
}
async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTask<int> task = [NPTask spawn:async ^int { return await worker(); }];
    NPTask<int> observer = [NPTask spawn:async ^int {
        ++observers_entered;
        NPTaskOutcome<int> outcome = await [task outcome];
        ++observers_delivered;
        return [outcome kind] != NPTaskCancelled;
    }];
    ++observers_entered;
    NPTaskOutcome<int> first = await [task outcome];
    ++observers_delivered;
    NPTaskOutcome<int> observer_result = await [observer outcome];
    NPTaskOutcome<int> second = await [task outcome];
    if ([first kind] != NPTaskCancelled || [second kind] != NPTaskCancelled) return 1;
    if (trace != 12345) return 2;
    if (destroyed != 4 || destroyed_in_scheduler != 2) return 3;
    if (!both_waiting_during_cleanup || observers_delivered != 2) return 5;
    if ([observer_result kind] != NPTaskSucceeded || [observer_result value] != 0) return 6;
    tuzo_task_dispose(observer);
    tuzo_task_dispose(task);
    return tuzo_task_live_count() == baseline ? 0 : 4;
}
"#;
    let input = write_source(&dir, source);
    for level in ["-O0", "-O2"] {
        let build = tuzoc(&dir, &[level, input, "-o", "probe"]);
        assert!(build.status.success(), "{level}: {}", String::from_utf8_lossy(&build.stderr));
        let run = Command::new(dir.join("probe")).output().unwrap();
        let diagnostics = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{level}: {diagnostics}");
        assert_eq!(diagnostics.lines().collect::<Vec<_>>(), [
            "Tuzo: exception escaped cancellation cleanup: FirstFailure at probe.tuzo:30",
            "Tuzo: exception escaped cancellation cleanup: SecondFailure at probe.tuzo:34",
        ], "{level}");
    }
}

#[test]
fn cancelled_task_reports_each_escape_of_the_same_exception() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int escapes;
static int destroyed;

@interface RepeatedFailure : NPObject
@end
@implementation RepeatedFailure : NPObject
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

async int worker(void) throws {
    RepeatedFailure error = [[RepeatedFailure alloc] init];
    @try {
        @try {
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
        } @finally {
            ++escapes;
            @throw error;
        }
    } @finally {
        ++escapes;
        @throw error;
    }
    return 1;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker()];
    if ([result kind] != NPTaskCancelled) return 1;
    if (escapes != 2 || destroyed != 1) return 2;
    return tuzo_task_live_count() == baseline ? 0 : 3;
}
"#;
    let input = write_source(&dir, source);
    for level in ["-O0", "-O2"] {
        let build = tuzoc(&dir, &[level, input, "-o", "probe"]);
        assert!(build.status.success(), "{level}: {}", String::from_utf8_lossy(&build.stderr));
        let run = Command::new(dir.join("probe")).output().unwrap();
        let diagnostics = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{level}: {diagnostics}");
        assert_eq!(
            diagnostics.lines().collect::<Vec<_>>(),
            [
                "Tuzo: exception escaped cancellation cleanup: RepeatedFailure at probe.tuzo:22",
                "Tuzo: exception escaped cancellation cleanup: RepeatedFailure at probe.tuzo:26",
            ],
            "{level}"
        );
    }
}

#[test]
fn cancelled_task_reports_original_throw_locations() {
    let dir = temp_dir();
    fs::write(dir.join("cleanup_failures.tuzo"), r#"static int caught_inner;
void fail_direct(NPObject error) throws(NPObject) {
    @try {
        @throw error;
    } @finally {
        NPObject other = [[NPObject alloc] init];
        @try {
            @throw other;
        } @catch (NPObject caught) {
            if (caught == other && caught != error) ++caught_inner;
        }
    }
}
async int fail_awaited(NPObject error) throws(NPObject) {
    @throw error;
}
void fail_deferred(NPObject error) throws(NPObject) {
    @throw error;
}
"#).unwrap();
    let input = write_source(&dir, r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
#import "cleanup_failures.tuzo"

async int worker(void) throws(NPObject) {
    NPObject error = [[NPObject alloc] init];
    @defer { fail_deferred(error); }
    @try {
        @try {
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
        } @finally {
            fail_direct(error);
        }
    } @finally {
        await fail_awaited(error);
    }
    return 1;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker()];
    if ([result kind] != NPTaskCancelled) return 1;
    if (caught_inner != 1) return 3;
    NPObject original = [[NPObject alloc] init];
    int restored = 0;
    @try {
        fail_direct(original);
    } @catch (NPObject caught) {
        restored = caught == original;
    }
    if (!restored || caught_inner != 2) return 4;
    return tuzo_task_live_count() == baseline ? 0 : 2;
}
"#);
    for level in ["-O0", "-O2"] {
        let build = tuzoc(&dir, &[level, input, "-o", "probe"]);
        assert!(build.status.success(), "{level}: {}", String::from_utf8_lossy(&build.stderr));
        let run = Command::new(dir.join("probe")).output().unwrap();
        let diagnostics = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{level}: {diagnostics}");
        let reports: Vec<_> = diagnostics.lines().collect();
        assert_eq!(reports.len(), 3, "{level}: {diagnostics}");
        for (report, line) in reports.iter().zip([4, 15, 18]) {
            assert!(report.starts_with("Tuzo: exception escaped cancellation cleanup: NPObject"), "{level}: {report}");
            assert!(report.ends_with(&format!("cleanup_failures.tuzo:{line}")), "{level}: {report}");
        }
    }
}

#[test]
fn cancelled_task_reports_cleanup_failure_without_waiters() {
    let dir = temp_dir();
    let source = r#"
#include <stdio.h>
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int destroyed;
static int destroyed_in_scheduler;

@interface UnobservedFailure : NPObject
@end
@implementation UnobservedFailure : NPObject
- (void)dealloc {
    ++destroyed;
    if (!tuzo_task_current()) ++destroyed_in_scheduler;
    [super dealloc];
}
@end

async int fail(void) throws(NPObject) {
    UnobservedFailure error = [[UnobservedFailure alloc] init];
    @throw error;
}

int main(int argc, char **argv) {
    size_t baseline = tuzo_task_live_count();
    NPTask<int> task = [NPTask spawn:async ^int {
        @try {
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
        } @finally {
            await fail();
        }
        return 17;
    }];
    tuzo_task_start(task);
    tuzo_sched_run();
    if (destroyed != 1 || destroyed_in_scheduler != 1) return 1;
    if (argc > 1 && !ferror(stderr)) return 3;
    clearerr(stderr);
    tuzo_sched_run();
    if (ferror(stderr)) return 4;
    if (argc > 1) {
        void *payload = nil;
        if (__tuzo_task_observe(task, 0, &payload) != NPTaskCancelled || payload != nil) return 5;
        if (ferror(stderr)) return 6;
    }
    tuzo_task_dispose(task);
    if (destroyed != 1 || tuzo_task_live_count() != baseline) return 2;
    return 0;
}
"#;
    let input = write_source(&dir, source);
    for level in ["-O0", "-O2"] {
        let build = tuzoc(&dir, &[level, input, "-o", "probe"]);
        assert!(build.status.success(), "{level}: {}", String::from_utf8_lossy(&build.stderr));
        let run = Command::new(dir.join("probe")).output().unwrap();
        let diagnostics = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{level}: {diagnostics}");
        assert_eq!(
            diagnostics.lines().collect::<Vec<_>>(),
            ["Tuzo: exception escaped cancellation cleanup: UnobservedFailure at probe.tuzo:21"],
            "{level}"
        );
        #[cfg(unix)]
        {
            let read_only = fs::File::open("/dev/null").unwrap();
            let run = Command::new(dir.join("probe"))
                .arg("check-stderr-failure")
                .stderr(std::process::Stdio::from(read_only))
                .output()
                .unwrap();
            assert_eq!(run.status.code(), Some(0), "{level} with unwritable stderr");
        }
    }
}

#[test]
fn synchronous_factory_return_balances_arc() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int destroyed;

@interface PendingPayload : NPObject
@end
@implementation PendingPayload
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

FACTORY

int main(void) {
    @autoreleasepool {
        PendingPayload p = CREATE;
        if (!p || destroyed != 0) return 1;
    }
    return destroyed == 1 ? 0 : 2;
}
"#;
    let allocation = "[[PendingPayload alloc] init]";
    let factory = format!("static PendingPayload make_payload(void) {{ return {allocation}; }}");
    let retained = format!("__attribute__((np_returns_retained)) {factory}");
    for level in ["-O0", "-O2"] {
        for (name, declaration, expression) in [
            ("direct", "", allocation),
            ("retained", retained.as_str(), "make_payload()"),
            ("unannotated", factory.as_str(), "make_payload()"),
        ] {
            let program = source.replace("FACTORY", declaration).replace("CREATE", expression);
            assert_eq!(build_and_run(&dir, &program, &[], level), 0, "{name} at {level}");
        }
    }
}

#[test]
fn task_outcome_discards_object_return_cancelled_during_finally() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int created;
static int destroyed;
static int cleaned;

@interface PendingPayload : NPObject
@end
@implementation PendingPayload : NPObject
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

async void child(void) {
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
}

async PendingPayload worker(void) {
    @defer { if (created == 1 && destroyed == 0) ++cleaned; }
    @try {
        ++created;
        return [[PendingPayload alloc] init];
    } @finally {
        await child();
        cleaned = 99;
    }
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<PendingPayload> result = await [NPTask outcomeOf:worker()];
    if ([result kind] != NPTaskCancelled) return 1;
    if (created != 1) return 2;
    if (cleaned != 1) return 3;
    if (destroyed != 1) return 4;
    if (tuzo_task_live_count() != baseline) return 5;
    return 0;
}
"#;
    let make_payload = "static PendingPayload make_payload(void) { return [[PendingPayload alloc] init]; }";
    let factory = source
        .replace("return [[PendingPayload alloc] init];", "return make_payload();")
        .replace("async PendingPayload worker(void)", &format!("{make_payload}\n\nasync PendingPayload worker(void)"));
    let retained_factory = factory.replace(&make_payload, &format!("__attribute__((np_returns_retained)) {make_payload}"));
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "direct at {level}");
        assert_eq!(build_and_run(&dir, &retained_factory, &[], level), 0, "retained factory at {level}");
        assert_eq!(build_and_run(&dir, &factory, &[], level), 0, "unannotated factory at {level}");
    }
}

#[test]
fn task_outcome_discards_object_return_cancelled_during_terminal_defer() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int created;
static int destroyed;
static int cleanup_seen_live;

@interface TerminalPayload : NPObject
@end
@implementation TerminalPayload : NPObject
- (instancetype)init { ++created; return [super init]; }
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

async void child(void) {
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
}

async TerminalPayload worker(void) {
    @defer {
        if (created == 1 && destroyed == 0) ++cleanup_seen_live;
        await child();
    }
    return [[TerminalPayload alloc] init];
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<TerminalPayload> result = await [NPTask outcomeOf:worker()];
    if ([result kind] != NPTaskCancelled) return 1;
    if (created != 1 || cleanup_seen_live != 1 || destroyed != 1) return 2;
    if (tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn ordinary_await_cancels_at_defer_block_exit() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int trace;

async void child(void) {
    trace = trace * 10 + 3;
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
}

async int worker(void) {
    @defer { trace = trace * 10 + 5; }
    trace = 1;
    {
        @defer { trace = trace * 10 + 4; }
        @defer {
            trace = trace * 10 + 2;
            await child();
            trace = 99;
        }
    }
    trace = 98;
    return 17;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker()];
    if ([result kind] != NPTaskCancelled) return 1;
    if (trace != 12345) return 2;
    if (tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn ordinary_await_runs_nested_defer_on_cleanup_cancellation() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;
static int destroyed;
@interface LocalPayload : NPObject
- (int)digit;
@end
@implementation LocalPayload : NPObject
- (int)digit { return 4; }
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

#ifdef OUTCOME_PAYLOAD
async LocalPayload make_local_payload(void) { return [[LocalPayload alloc] init]; }
#endif

async void child(void) {
    trace = trace * 10 + 3;
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
}

async int worker(void) {
    @defer { trace = trace * 10 + (destroyed == 1 ? 5 : 9); }
    trace = 1;
    {
#ifdef FINALLY
        @try { } @finally {
#else
        @defer {
#endif
#ifdef OUTCOME_PAYLOAD
            NPTaskOutcome<LocalPayload> held = await [NPTask outcomeOf:make_local_payload()];
            @defer {
                LocalPayload payload = [held value];
                trace = trace * 10 + [payload digit];
            }
#else
            LocalPayload object = [[LocalPayload alloc] init];
            @defer { trace = trace * 10 + [object digit]; }
#endif
            trace = trace * 10 + 2;
            await child();
            @defer { trace = 97; }
            trace = 98;
        }
    }
    trace = 99;
    return 17;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> result = await [NPTask outcomeOf:worker()];
    if ([result kind] != NPTaskCancelled) return 1;
    if (trace != 12345 || destroyed != 1) return 2;
    if (tuzo_task_live_count() != baseline) return 3;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        for cleanup in ["", "#define FINALLY 1\n"] {
            for payload in ["", "#define OUTCOME_PAYLOAD 1\n"] {
                let fixture = format!("{cleanup}{payload}{source}");
                assert_eq!(build_and_run(&dir, &fixture, &[], level), 0, "{level} {cleanup} {payload}");
            }
        }
    }
}

#[test]
fn task_outcome_restores_pending_exit_after_nested_cleanup_catch() {
    let dir = temp_dir();
    let input = write_source(&dir, r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int trace;

async int fail_in_cleanup(NPObject error) throws(NPObject) {
    trace = trace * 10 + 2;
    @throw error;
}

async int worker(int cancel, NPObject original, NPObject nested) throws(NPObject) {
    trace = 1;
    @defer { trace = trace * 10 + 6; }
    @try {
        if (cancel) {
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
        }
        @throw original;
    } @finally {
        @try {
            @try {
                await fail_in_cleanup(nested);
                trace = 99;
            } @finally {
                trace = trace * 10 + 3;
            }
        } @catch (NPObject caught) {
            trace = trace * 10 + (caught == nested && caught != original ? 4 : 9);
        }
        trace = trace * 10 + 5;
    }
    return 17;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPObject original = [[NPObject alloc] init];
    NPObject nested = [[NPObject alloc] init];
    NPTaskOutcome<int> failed = await [NPTask outcomeOf:worker(0, original, nested)];
    if ([failed kind] != NPTaskFailed || [failed exception] != original) return 1;
    if (trace != 123456) return 2;
    NPTaskOutcome<int> cancelled = await [NPTask outcomeOf:worker(1, original, nested)];
    if ([cancelled kind] != NPTaskCancelled) return 3;
    if (trace != 123456) return 4;
    return tuzo_task_live_count() == baseline ? 0 : 5;
}
"#);
    for level in ["-O0", "-O2"] {
        let build = tuzoc(&dir, &[level, input, "-o", "probe"]);
        assert!(build.status.success(), "{level}: {}", String::from_utf8_lossy(&build.stderr));
        let run = Command::new(dir.join("probe")).output().unwrap();
        let diagnostics = String::from_utf8_lossy(&run.stderr);
        assert_eq!(run.status.code(), Some(0), "{level}: {diagnostics}");
        assert!(diagnostics.is_empty(), "{level}: {diagnostics}");
    }
}

#[test]
fn task_outcome_masks_cancellation_during_defer_wait() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int trace;

async int child(void) {
    trace = trace * 10 + 3;
    return 37;
}

async int worker(int terminal) {
    trace = 1;
    {
        @defer {
            trace = trace * 10 + 2;
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
            int value = await child();
            trace = trace * 10 + (value == 37 ? 4 : 9);
        }
        if (terminal == 1) return 17;
        if (terminal == 2) {
            tuzo_task_request_cancel(tuzo_task_current());
            [NPTask checkCancellation];
            trace = 0;
        }
    }
    trace = trace * 10 + 5;
    [NPTask checkCancellation];
    trace = 0;
    return 19;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    NPTaskOutcome<int> pending = await [NPTask outcomeOf:worker(0)];
    if ([pending kind] != NPTaskCancelled || trace != 12345) return 1;
    NPTaskOutcome<int> terminal = await [NPTask outcomeOf:worker(1)];
    if ([terminal kind] != NPTaskSucceeded || [terminal value] != 17 || trace != 1234) return 2;
    NPTaskOutcome<int> accepted = await [NPTask outcomeOf:worker(2)];
    if ([accepted kind] != NPTaskCancelled || trace != 1234) return 3;
    if (tuzo_task_live_count() != baseline) return 4;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_checkpoint_in_nested_async_block() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int trace;

async int main(void) {
    NPTask<int> task = [NPTask spawn:async ^int {
        @defer { trace = trace * 10 + 2; }
        trace = 1;
        tuzo_task_request_cancel(tuzo_task_current());
        [NPTask checkCancellation];
        trace = 0;
        return 42;
    }];
    NPTaskOutcome<int> outcome = await [task outcome];
    tuzo_task_dispose(task);
    if ([outcome kind] != NPTaskCancelled || trace != 12) return 1;
    [NPTask checkCancellation];
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[cfg(unix)]
#[test]
fn task_outcome_checks_accessor_state_independently_of_nil_payload() {
    use std::os::unix::process::ExitStatusExt;

    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

async NPObject empty(void) { return nil; }
async NPObject fail(void) throws { @throw [[NPObject alloc] init]; }
async NPObject cancel(void) {
    tuzo_task_request_cancel(tuzo_task_current());
    [NPTask checkCancellation];
    return nil;
}

async int main(int argc, char **argv) {
    NPTaskOutcome<NPObject> success = await [NPTask outcomeOf:empty()];
    NPTaskOutcome<NPObject> failure = await [NPTask outcomeOf:fail()];
    NPTaskOutcome<NPObject> cancelled = await [NPTask outcomeOf:cancel()];
    if ([success kind] != NPTaskSucceeded || [success value] != nil) return 1;
    if ([failure kind] != NPTaskFailed || [failure exception] == nil) return 2;
    if ([cancelled kind] != NPTaskCancelled) return 3;
    if (argc > 1) {
        switch (argv[1][0]) {
            case 's': return [success exception] != nil;
            case 'f': return [failure value] != nil;
            case 'v': return [cancelled value] != nil;
            case 'e': return [cancelled exception] != nil;
            case 'r':
                switch ([failure kind]) {
                    case NPTaskFailed:
                        failure = success;
                        return [failure value] != nil;
                    default: return 4;
                }
            case 'g':
                switch ([success kind]) {
                    case NPTaskSucceeded: ;
                    case NPTaskFailed: return [success value] != nil;
                    default: return 5;
                }
            case 'x':
                switch ([failure kind]) {
                    case NPTaskFailed: ;
                    case NPTaskSucceeded: return [failure value] != nil;
                    default: return 6;
                }
        }
    }
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
        for case in ["reassigned", "good-fallthrough"] {
            let status = Command::new(dir.join("probe")).current_dir(&dir).arg(case).status().unwrap();
            assert!(status.success(), "{case} at {level}: {status}");
        }
        for case in ["success-exception", "failure-value", "value-cancelled", "exception-cancelled", "x-bad-fallthrough"] {
            let status = Command::new(dir.join("probe")).current_dir(&dir).arg(case).status().unwrap();
            assert_eq!(status.signal(), Some(6), "expected SIGABRT for {case} at {level}: {status}");
        }
    }
}

#[test]
fn task_outcome_rejects_unsupported_pipeline_modes() {
    let dir = temp_dir();
    for observation in [
        "await [NPTask outcomeOf:work()]",
        "await [task outcome]",
    ] {
        let source = format!(r#"
#include <tuzo/runtime.h>
async int work(void) {{ return 7; }}
async int observe(void) {{
    NPTask<int> task = [NPTask spawn:async ^int {{ return 7; }}];
    NPTaskOutcome<int> result = {observation};
    tuzo_task_dispose(task);
    return [result value];
}}
int main(void) {{ return 0; }}
"#);
        let inferred = source.replace("NPTaskOutcome<int> result", "auto result");
        let mut editor = tuzoc::pipeline::Pipeline::new();
        editor.ordered_c_macros = true;
        editor.eh_checked = true;
        let path = dir.join("probe.tuzo");
        let path = path.to_str().unwrap();
        for target in ["__APPLE__", "__linux__", "__FreeBSD__"] {
            editor.native_c_headers = Some(tuzoc::pipeline::CHeaderEnvironment {
                system_dirs: Vec::new(),
                predefines: vec![format!("#define {target} 1")],
            });
            let analysis = editor.analyze_document(&inferred, path);
            if target == "__FreeBSD__" {
                assert!(analysis.diagnostics.iter().any(|diagnostic| {
                    diagnostic.message.contains("task outcome observation requires hosted TUIR LLVM with checked exceptions")
                }), "{target}, {observation}: {:?}", analysis.diagnostics);
            } else {
                assert!(analysis.diagnostics.is_empty(), "{target}, {observation}: {:?}", analysis.diagnostics);
            }
        }
        assert_eq!(build_and_run(&dir, &source, &[], "-O0"), 0);
        for source in [&source, &inferred] {
            for flags in [&["-pipeline", "legacy"][..], &["-ffreestanding"][..]] {
                let input = write_source(&dir, source);
                let output = tuzoc(&dir, &[flags, &[input, "-o", "probe"]].concat());
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(!output.status.success(), "{flags:?}: compiled {observation}");
                assert!(stderr.contains("task outcome observation requires hosted TUIR LLVM with checked exceptions"), "{flags:?}, {observation}: {stderr}");
                assert!(!stderr.contains("__tuzo_task_observation_requires_tuir_llvm")
                    && !stderr.contains("Undefined symbols"), "{stderr}");
            }
        }
    }
}

#[test]
fn task_outcome_stays_local_across_translation_units() {
    let dir = temp_dir();
    let header = dir.join("api.htu");
    fs::write(&header, "async int answer(void);\n").unwrap();
    fs::write(dir.join("producer.tuzo"), r#"
#import "api.htu"
async int answer(void) { return 42; }
"#).unwrap();
    let consumer = write_source(&dir, r#"
#include <tuzo/runtime.h>
#import "api.htu"
async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:answer()];
    return [result kind] != NPTaskSucceeded || [result value] != 42;
}
"#);
    for (producer_opt, consumer_opt) in [("-O0", "-O2"), ("-O2", "-O0")] {
        let producer = tuzoc(&dir, &[producer_opt, "-c", "producer.tuzo", "-o", "producer.o"]);
        assert!(producer.status.success(), "{}", String::from_utf8_lossy(&producer.stderr));
        let linked = tuzoc(&dir, &[consumer_opt, consumer, "producer.o", "-o", "probe"]);
        assert!(linked.status.success(), "{}", String::from_utf8_lossy(&linked.stderr));
        assert!(Command::new(dir.join("probe")).status().unwrap().success());
    }

    for (declaration, diagnostic) in [
        ("NPTaskOutcome<int> export_result(void);", "return type"),
        ("void import_result(NPTaskOutcome<int> result);", "parameter type"),
    ] {
        fs::write(&header, format!("async int answer(void);\n{declaration}\n")).unwrap();
        for input in ["producer.tuzo", consumer] {
            let output = tuzoc(&dir, &["-c", input, "-o", "invalid.o"]);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{input} accepted {declaration}");
            assert!(stderr.lines().any(|line| line.contains("api.htu:2:")
                && line.contains(&format!("NPTaskOutcome cannot be a {diagnostic}"))), "{stderr}");
        }
    }
}

#[test]
fn task_outcome_accesses_file_scope_aliases() {
    let dir = temp_dir();
    let input = write_source(&dir, r#"
#import <Foundation/Foundation.htu>
typedef NPTaskOutcome<int> First;
typedef First Result;
async int work(void) { return 42; }
async int main(void) {
    Result result = await [NPTask outcomeOf:work()];
    NPTaskOutcome<int> copy = result;
    Result alias_copy = copy;
    return [result kind] != NPTaskSucceeded || [result value] != 42 ||
           [copy value] != 42 || [alias_copy value] != 42;
}
"#);
    for opt in ["-O0", "-O2"] {
        let output = tuzoc(&dir, &[opt, input, "-o", "probe"]);
        assert!(output.status.success(), "{opt}: {}", String::from_utf8_lossy(&output.stderr));
        assert!(Command::new(dir.join("probe")).status().unwrap().success(), "{opt}");
    }
}

#[test]
fn task_outcome_block_typedef_preserves_local_storage_rules() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
async int work(void) { return 42; }
async int main(void) {
    typedef NPTaskOutcome<int> Local;
    typedef Local Alias;
    NPTaskOutcome<int> result = await [NPTask outcomeOf:work()];
    OPERATION
}
"#;
    let valid = source.replace("OPERATION", "Alias copy = result; return [copy value] != 42;");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, &valid, &[], level), 0, "{level}");
    }
    for (operation, diagnostic) in [
        ("Alias items[1]; return 0;", "NPTaskOutcome cannot be an array element"),
        ("static Alias slot; return 0;", "NPTaskOutcome requires automatic local storage"),
        ("Alias copy = result; (void)&copy; return 0;", "cannot take the address of an NPTaskOutcome value"),
    ] {
        let input = write_source(&dir, &source.replace("OPERATION", operation));
        let output = tuzoc(&dir, &["-c", input, "-o", "probe.o"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "accepted {operation}");
        assert!(stderr.contains(diagnostic), "{operation}: {stderr}");
    }
}

#[test]
fn task_outcome_rejects_source_signatures() {
    for (declaration, diagnostic) in [
        ("void takes(NPTaskOutcome<int> value);", "parameter"),
        ("NPTaskOutcome<int> gives(void);", "return"),
        ("async NPTaskOutcome<int> gives(void);", "return"),
        ("typedef NPTaskOutcome<int> Result;\nasync Result gives(void);", "return"),
        ("void takes(NPTaskOutcome<int> (*callback)(void));", "parameter"),
        ("void takes(int (*callback)(int, NPTaskOutcome<int>));", "parameter"),
        ("typedef NPTaskOutcome<int> First;\ntypedef First Result;\nResult gives(void);", "return"),
        ("typedef NPTaskOutcome<int> First;\ntypedef First Result;\n@interface Probe : NPObject\n- (void)take:(Result)value;\n@end", "parameter"),
        ("@interface Probe : NPObject\n- (void)take:(NPTaskOutcome<int>)value;\n@end", "parameter"),
        ("@interface Probe : NPObject\n- (NPTaskOutcome<int>)give;\n@end", "return"),
    ] {
        let dir = temp_dir();
        let source = format!(
            "#include <tuzo/runtime.h>\n#import <Foundation/NPObject.tuzo>\n{declaration}\nint main(void) {{ return 0; }}\n"
        );
        let input = write_source(&dir, &source);
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "accepted: {declaration}");
        assert!(
            stderr.contains(&format!("NPTaskOutcome cannot be a {diagnostic} type")),
            "{declaration}: {stderr}"
        );
    }
    let dir = temp_dir();
    let input = write_source(&dir, r#"
#include <tuzo/runtime.h>
async int gives(void);
void takes(int (*callback)(int, int));
static int add(int a, int b) { return a + b; }
int main(void) { int (*callback)(int, int) = add; return callback(20, 22) != 42; }
"#);
    let output = tuzoc(&dir, &[input, "-o", "probe"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(Command::new(dir.join("probe")).status().unwrap().success());
}

#[test]
fn task_outcome_rejects_callable_variable_type() {
    let dir = temp_dir();
    let input = write_source(&dir, "#include <tuzo/runtime.h>\nNPTaskOutcome<int> (*callback)(void);\nint main(void) { return 0; }\n");
    let output = tuzoc(&dir, &[input, "-o", "probe"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "accepted Outcome callback variable");
    assert!(stderr.contains("NPTaskOutcome cannot appear inside another variable type"), "{stderr}");
}

#[test]
fn task_outcome_rejects_nonlocal_storage() {
    for (declaration, body, diagnostic) in [
        ("NPTaskOutcome<int> global;", "", "requires automatic local storage"),
        ("", "static NPTaskOutcome<int> local;", "requires automatic local storage"),
        ("", "extern NPTaskOutcome<int> external;", "requires automatic local storage"),
        ("struct Box { NPTaskOutcome<int> member; };", "", "cannot be an aggregate member"),
        ("typedef NPTaskOutcome<int> Result; struct Box { Result members[2][2]; };", "", "cannot be an aggregate member"),
        ("typedef NPTaskOutcome<int> Result; union Box { Result member; };", "", "cannot be an aggregate member"),
        ("@interface Box : NPObject { @public NPTaskOutcome<int> member; }\n@end\n@implementation Box\n@end", "", "cannot be an aggregate member"),
    ] {
        let dir = temp_dir();
        let source = format!(
            "#include <tuzo/runtime.h>\n#import <Foundation/NPObject.tuzo>\n{declaration}\nint main(void) {{ {body} return 0; }}\n"
        );
        let input = write_source(&dir, &source);
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "accepted: {declaration} {body}");
        assert!(stderr.contains(&format!("NPTaskOutcome {diagnostic}")), "{stderr}");
    }
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
@interface Box : NPObject { @public int member; }
@end
@implementation Box
@end
int main(void) { Box box = [[Box alloc] init]; box->member = 42; return box->member; }
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 42, "{level}");
    }
}

#[test]
fn task_outcome_typeof_rejects_nonautomatic_storage() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
async int succeed(void) { return 42; }
async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:succeed()];
    STORAGE
    return [result value] != 42;
}
"#;
    for storage in ["static", "extern"] {
        let input = write_source(&dir, &source.replace("STORAGE", &format!("{storage} __typeof__(result) slot;")));
        let output = tuzoc(&dir, &["-c", input, "-o", "probe.o"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "accepted {storage} Outcome alias");
        assert!(stderr.contains("NPTaskOutcome requires automatic local storage"), "{storage}: {stderr}");
    }
    let valid = source.replace("STORAGE", "int scalar = 0; static __typeof__(scalar) slot; if (slot) return 2;");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, &valid, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_typeof_local_dispatches_accessors() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
async int succeed(void) { return 42; }
async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:succeed()];
    __typeof__(result) copy = result;
    [(copy) value];
    if ([copy kind] != NPTaskSucceeded) return 1;
    return [copy value] != 42;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_switch_warns_only_for_missing_terminal_cases() {
    for (arms, missing) in [
        ("case NPTaskSucceeded: return [result value] != 42;", true),
        ("case NPTaskSucceeded: return [result value] != 42; default: return 1;", false),
        ("case NPTaskSucceeded: return [result value] != 42; case NPTaskFailed: case NPTaskCancelled: return 1;", false),
    ] {
        let dir = temp_dir();
        let input = write_source(&dir, &format!(r#"
#include <tuzo/runtime.h>
async int succeed(void) {{ return 42; }}
async int main(void) {{
    NPTaskOutcome<int> result = await [NPTask outcomeOf:succeed()];
    switch ([result kind]) {{ {arms} }}
    return 2;
}}
"#));
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arms}: {stderr}");
        assert_eq!(stderr.contains("switch over enum 'NPTaskOutcomeKind' does not cover"), missing, "{arms}: {stderr}");
        if missing {
            assert!(stderr.contains("'NPTaskFailed', 'NPTaskCancelled'"), "{stderr}");
        }
        assert!(std::process::Command::new(dir.join("probe")).status().unwrap().success());
    }
}

#[test]
fn task_outcome_rejects_arrays_but_allows_local_copies() {
    for opt in ["-O0", "-O2"] {
        for (aliases, body) in [
            ("", "NPTaskOutcome<int> items[1] = {result};"),
            ("", "NPTaskOutcome<int> items[1][1] = {{result}};"),
            ("", "typedef NPTaskOutcome<int> Result; Result items[1] = {result};"),
            ("typedef NPTaskOutcome<int> Result; typedef Result Row[1];", "Row items[1] = {{result}};"),
            ("", "typedef NPTaskOutcome<int> Row[1]; Row items = {result};"),
            ("", "NPTaskOutcome<int> items[1] = {result}; unsigned char bytes[sizeof(items)]; memcpy(bytes, items, sizeof(items));"),
            ("", "NPTaskOutcome<int> copy = result; return [copy value] != 42;"),
        ] {
            let dir = temp_dir();
            let source = format!(
                "#include <tuzo/runtime.h>\n#include <string.h>\n{aliases}\nasync int succeed(void) {{ return 42; }}\nasync int main(void) {{\nNPTaskOutcome<int> result = await [NPTask outcomeOf:succeed()];\n{body}\nreturn 0;\n}}\n"
            );
            let input = write_source(&dir, &source);
            let output = tuzoc(&dir, &[opt, input, "-o", "probe"]);
            let stderr = String::from_utf8_lossy(&output.stderr);
            if body.contains("items") {
                assert!(!output.status.success(), "{opt} accepted: {body}");
                assert!(stderr.lines().any(|line| line.contains(":7:") && line.contains("NPTaskOutcome cannot be an array element")), "{opt} {body}: {stderr}");
            } else {
                assert!(output.status.success(), "{opt} {body}: {stderr}");
                let run = std::process::Command::new(dir.join("probe")).output().unwrap();
                assert!(run.status.success(), "{opt} {body}: {run:?}");
            }
        }
    }
}

#[test]
fn task_outcome_requires_valid_local_initialization_and_assignment() {
    for (body, diagnostic) in [
        ("NPTaskOutcome<int> local;", Some("requires an initializer")),
        ("NPTaskOutcome<int> local = {0};", Some("requires an observation or a local copy")),
        ("NPTaskOutcome<unsigned int> local = result;", Some("copy requires the same payload type")),
        ("NPTaskOutcome<unsigned int> local = await [NPTask outcomeOf:other()]; local = result;", Some("copy requires the same payload type")),
        ("static _Thread_local NPTaskOutcome<int> local;", Some("requires automatic local storage")),
        ("NPTaskOutcome<int> local = result; local = await [NPTask outcomeOf:succeed(73)]; result = local; return [result value] != 73;", None),
        ("auto inferred = result; return [inferred value] != 42;", None),
    ] {
        let dir = temp_dir();
        let source = format!(r#"
#include <tuzo/runtime.h>
async int succeed(int n) {{ return n; }}
async unsigned int other(void) {{ return 42; }}
async int main(void) {{
    NPTaskOutcome<int> result = await [NPTask outcomeOf:succeed(42)];
    {body}
    return 0;
}}
"#);
        let input = write_source(&dir, &source);
        if let Some(diagnostic) = diagnostic {
            let output = tuzoc(&dir, &[input, "-o", "probe"]);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "accepted: {body}");
            assert!(stderr.contains(&format!("NPTaskOutcome {diagnostic}")), "{body}: {stderr}");
        } else {
            for level in ["-O0", "-O2"] {
                assert_eq!(build_and_run(&dir, &source, &[], level), 0, "{level}");
            }
        }
    }
}

#[test]
fn task_outcome_cannot_escape_through_block_capture() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

async int succeed(void) { return 42; }

async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:succeed()];
    BODY
}
"#;
    for (body, expected) in [
        (
            "NPTask<int> reader = [NPTask spawn:async ^int { return [result value]; }]; return await reader;",
            "NPTaskOutcome cannot be an aggregate member",
        ),
        (
            "int (^reader)(void) = ^int { return [result value]; }; return reader();",
            "capturing a struct value is outside the TUIR block slice",
        ),
        (
            "__block NPTaskOutcome<int> shared = result; int (^reader)(void) = ^int { return [shared value]; }; return reader();",
            "`__block` requires an ordinary automatic arithmetic scalar",
        ),
    ] {
        let input = write_source(&dir, &source.replace("BODY", body));
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "compiled: {body}");
        assert!(stderr.contains(expected), "{body}: {stderr}");
    }
    let valid = source.replace("BODY",
        "int value = [result value]; int (^reader)(void) = ^int { return value; }; return reader();");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, &valid, &[], level), 42, "{level}");
    }
}

#[test]
fn task_outcome_rejects_variadic_argument() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

static int take(int count, ...) { return count; }
async int succeed(void) { return 42; }

async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:succeed()];
    BODY
}
"#;
    for body in [
        "return take(42, result);",
        "int (*callback)(int, ...) = take; return callback(42, result);",
    ] {
        let input = write_source(&dir, &source.replace("BODY", body));
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "compiled: {body}");
        assert!(stderr.contains("NPTaskOutcome cannot be passed as a variadic argument"), "{body}: {stderr}");
    }
    let valid = source.replace("BODY",
        "int (*callback)(int, ...) = take; return callback([result value], 1);");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, &valid, &[], level), 42, "{level}");
    }
}

#[test]
fn task_outcome_rejects_address_and_raw_byte_operations() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#include <string.h>

async int succeed(void) { return 42; }

async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:succeed()];
    unsigned char bytes[64] = {0};
    OPERATION
    return 0;
}
"#;
    let address = "cannot take the address of an NPTaskOutcome value";
    let invalid_value = "NPTaskOutcome requires an observation or a local copy";
    for (operation, diagnostic) in [
        ("&result;", address),
        ("return ((unsigned char *)&result)[0];", address),
        ("memcpy(bytes, &result, sizeof result);", address),
        ("memcpy(&result, bytes, sizeof result);", address),
        ("memset(&result, 0, sizeof result);", address),
        ("result = *(NPTaskOutcome<int> *)bytes;", "NPTaskOutcome cannot appear inside a cast target type"),
        ("(void)*(NPTaskOutcome<int> *)bytes;", "NPTaskOutcome cannot appear inside a cast target type"),
        ("result = (NPTaskOutcome<int>)0;", invalid_value),
        ("(int)result;", "NPTaskOutcome cannot be cast to another type"),
        ("(void *)result;", "NPTaskOutcome cannot be cast to another type"),
        ("(void)(NPTaskOutcome<int>){0};", "NPTaskOutcome cannot be constructed with a compound literal"),
        ("(void)(NPTaskOutcome<int>[1]){result};", "NPTaskOutcome cannot be constructed with a compound literal"),
        ("struct Box { int n; } box = {result};", "NPTaskOutcome cannot be used as an initializer list element"),
        ("struct Pair { int a; int b; } pair = {1, result};", "NPTaskOutcome cannot be used as an initializer list element"),
        ("struct Box { int n; } box = {.n = result};", "NPTaskOutcome cannot be used as an initializer list element"),
        ("int nested[1][1] = {{result}};", "NPTaskOutcome cannot be used as an initializer list element"),
        ("struct Box { int n; }; (void)(struct Box){.n = result};", "NPTaskOutcome cannot be used as an initializer list element"),
    ] {
        let input = write_source(&dir, &source.replace("OPERATION", operation));
        let output = tuzoc(&dir, &["-c", input, "-o", "probe.o"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "compiled: {operation}");
        assert!(stderr.contains(diagnostic), "{operation}: {stderr}");
    }
    let valid = source.replace(
        "OPERATION",
        "NPTaskOutcome<int> copy = result; struct Box { int n; } box = { .n = [copy value] }; if (!sizeof(copy) || box.n != 42) return 1;",
    );
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, &valid, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_owns_active_payload_until_last_copy_exits() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

static int destroyed;
static uintptr_t original;
@interface Payload : NPObject
- (int)read;
@end
@implementation Payload : NPObject
- (int)read { return 42; }
- (void)dealloc { ++destroyed; [super dealloc]; }
@end

static int inspect(id object) {
    if (destroyed != 5 || (uintptr_t)object != original) return 0;
    return [(Payload)object read];
}

async Payload succeed_owned(void) { return [[Payload alloc] init]; }

async Payload fail(void) throws {
    Payload error = [[Payload alloc] init];
    original = (uintptr_t)error;
    @throw error;
}

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    {
        NPTask<Payload> task = [NPTask spawn:async ^Payload { return [[Payload alloc] init]; }];
        auto first = await ([task outcome]);
        tuzo_task_dispose(task);
        if (tuzo_task_live_count() != baseline || destroyed != 0) return 1;
        {
            NPTaskOutcome<Payload> second = first;
            second = second;
            if (destroyed != 0 || [[second value] read] != 42) return 2;
            first = await [NPTask outcomeOf:fail()];
            if (tuzo_task_live_count() != baseline || destroyed != 0) return 3;
            if ([first kind] != NPTaskFailed || (uintptr_t)[first exception] != original) return 4;
        }
        if (destroyed != 1) return 5;
        @autoreleasepool {
            @try {
                NPTaskOutcome<Payload> copy = first;
                @throw [copy exception];
            } @catch (id caught) {
                if ((uintptr_t)caught != original) return 6;
            }
        }
        if (destroyed != 1) return 9;
    }
    if (destroyed != 2) return 7;
    await [NPTask outcomeOf:fail()];
    if (destroyed != 3 || tuzo_task_live_count() != baseline) return 8;
    if ([(await [NPTask outcomeOf:fail()]) kind] != NPTaskFailed) return 10;
    if (destroyed != 4 || tuzo_task_live_count() != baseline) return 11;
    if ([[(await [NPTask outcomeOf:succeed_owned()]) value] read] != 42) return 12;
    if (destroyed != 5) return 13;
    if (inspect([(await [NPTask outcomeOf:fail()]) exception]) != 42) return 14;
    if (destroyed != 6 || tuzo_task_live_count() != baseline) return 15;
    [(await [NPTask outcomeOf:succeed_owned()]) value];
    if (destroyed != 7 || tuzo_task_live_count() != baseline) return 16;
    (void)[(await [NPTask outcomeOf:fail()]) exception];
    return destroyed == 8 && tuzo_task_live_count() == baseline ? 0 : 17;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
        let aliases = source
            .replace("NPTaskOutcome<Payload> second = first;",
                     "__typeof__(first) second = first; [second value];")
            .replace("NPTaskOutcome<Payload> copy = first;",
                     "__typeof__(first) copy = first;");
        assert_eq!(build_and_run(&dir, &aliases, &[], level), 0, "typeof at {level}");
        let typedefs = source
            .replace(
                "NPTaskOutcome<Payload> second = first;",
                "typedef NPTaskOutcome<Payload> Local; Local second = first;",
            )
            .replace(
                "NPTaskOutcome<Payload> copy = first;",
                "typedef NPTaskOutcome<Payload> Local; Local copy = first;",
            );
        assert_eq!(build_and_run(&dir, &typedefs, &[], level), 0, "typedef at {level}");
    }
}

#[test]
fn task_outcome_rejects_provably_wrong_case_access() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

async int operation(void) { return 42; }

async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:operation()];
    NPTaskOutcome<int> other = result;
    switch ([result kind]) {
        CASES
        default: return 0;
    }
}
"#;
    for (cases, expected) in [
        ("case NPTaskFailed: return [result value];", "'value' accessor requires NPTaskSucceeded"),
        ("case NPTaskSucceeded: { [result exception]; return 0; }", "'exception' accessor requires NPTaskFailed"),
        ("case NPTaskFailed: case NPTaskCancelled: return [result value];", "'value' accessor requires NPTaskSucceeded"),
        ("case NPTaskSucceeded: break; case NPTaskFailed: return [result value];", "'value' accessor requires NPTaskSucceeded"),
    ] {
        let invalid = source.replace("CASES", cases);
        let input = write_source(&dir, &invalid);
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "compiled: {cases}");
        assert!(stderr.contains(expected), "{cases}: {stderr}");
    }
    let valid = source.replace("CASES", "case NPTaskFailed: return [other value];");
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, &valid, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_rejects_provably_wrong_if_access() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
async int operation(void) { return 42; }
async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:operation()];
    BRANCH
    return 0;
}
"#;
    for (branch, expected) in [
        ("if ([result kind] == NPTaskFailed) { return [result value]; }", "'value' accessor requires NPTaskSucceeded"),
        ("if ((NPTaskSucceeded) != ([result kind])) { return [result value]; }", "'value' accessor requires NPTaskSucceeded"),
        ("if ([result kind] == NPTaskSucceeded) {} else { return [result value]; }", "'value' accessor requires NPTaskSucceeded"),
        ("if (NPTaskFailed != [result kind]) { [result exception]; }", "'exception' accessor requires NPTaskFailed"),
    ] {
        let input = write_source(&dir, &source.replace("BRANCH", branch));
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "compiled: {branch}");
        assert!(stderr.contains(expected), "{branch}: {stderr}");
    }
    for branch in [
        "if ([result kind] == NPTaskSucceeded) { return [result value]; }",
        "int NPTaskFailed = NPTaskSucceeded; if ([result kind] == NPTaskFailed) { return [result value]; }",
    ] {
        let valid = source.replace("BRANCH", branch);
        for level in ["-O0", "-O2"] {
            assert_eq!(build_and_run(&dir, &valid, &[], level), 42, "{branch} at {level}");
        }
    }
}

#[test]
fn task_outcome_branch_access_respects_incoming_edges_and_bindings() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

async int succeed(void) { return 42; }
async int fail(void) throws { @throw [[NPObject alloc] init]; }

async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:INITIAL()];
    NPTaskOutcome<int> success = await [NPTask outcomeOf:succeed()];
    BEFORE
    BRANCH {
        ARM
        return [result value];
    } END
    return 2;
}
"#;
    for (branch, end) in [
        ("switch ([result kind]) { case NPTaskFailed:", "}"),
        ("if ([result kind] == NPTaskFailed)", ""),
    ] {
        for (initial, before, arm) in [
            ("succeed", "goto read_value;", "read_value:;"),
            ("fail", "", "NPTaskOutcome<int> result = success;"),
            ("fail", "", "result = success;"),
        ] {
            let source = source.replace("INITIAL", initial).replace("BEFORE", before)
                .replace("BRANCH", branch).replace("ARM", arm).replace("END", end);
            for level in ["-O0", "-O2"] {
                assert_eq!(build_and_run(&dir, &source, &[], level), 42, "{branch}: {arm} at {level}");
            }
        }
    }
}

#[test]
fn task_outcome_lowers_awaits_inside_switch() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
static int trace;
async int mark(int digit) { trace = trace * 10 + digit; return digit; }

async int main(void) {
    size_t baseline = tuzo_task_live_count();
    switch (await mark(1)) {
        case 1: {
            auto observed = await [NPTask outcomeOf:mark(2)];
            if ([observed kind] != NPTaskSucceeded || [observed value] != 2) return 1;
            break;
        }
        default: return 2;
    }
    NPTask<int> task = [NPTask spawn:async ^int { return await mark(3); }];
    switch (trace) {
        case 0: return 3;
        default: {
            auto observed = await [task outcome];
            tuzo_task_dispose(task);
            if ([observed kind] != NPTaskSucceeded || [observed value] != 3) return 4;
            break;
        }
    }
    return trace == 123 && tuzo_task_live_count() == baseline ? 0 : 5;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_accessor_type_contract() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>

async void operation(void) { }

async int main(void) {
    NPTaskOutcome<void> result = await [NPTask outcomeOf:operation()];
    if ([result kind] != NPTaskSucceeded) return 1;
    if (!_Generic([result exception], id: 1, default: 0)) return 2;
    int baseline = tuzo_task_live_count();
    NPTask<void> task = [NPTask spawn:async ^void { await operation(); }];
    NPTaskOutcome<void> first = await [task outcome];
    NPTaskOutcome<void> second = await [task outcome];
    tuzo_task_dispose(task);
    if ([first kind] != NPTaskSucceeded || [second kind] != NPTaskSucceeded) return 3;
    if (tuzo_task_live_count() != baseline) return 4;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }

    let invalid = source.replace("    return 0;", "    [result value];\n    return 0;");
    let input = write_source(&dir, &invalid);
    let output = tuzoc(&dir, &[input, "-o", "probe"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "void value accessor compiled");
    assert!(stderr.contains("NPTaskOutcome<void> has no 'value' accessor"), "{stderr}");
}

#[test]
fn task_outcome_preserves_integer_and_pointer_payload_types() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

typedef const int *ConstIntPtr;
static const int marker = 7;

async long long signed_edge(void) { return -9223372036854775807LL - 1; }
async unsigned long long unsigned_edge(void) { return 18446744073709551615ULL; }
async const int *pointer(int present) { return present ? &marker : (const int *)0; }

async int main(void) {
    NPTaskOutcome<long long> s = await [NPTask outcomeOf:signed_edge()];
    NPTaskOutcome<unsigned long long> u = await [NPTask outcomeOf:unsigned_edge()];
    NPTaskOutcome<const int *> p = await [NPTask outcomeOf:pointer(1)];
    NPTaskOutcome<const int *> empty = await [NPTask outcomeOf:pointer(0)];
    if (!_Generic([s value], long long: 1, default: 0)) return 1;
    if (!_Generic([u value], unsigned long long: 1, default: 0)) return 2;
    if (!_Generic([p value], const int *: 1, default: 0)) return 3;
    if ([s value] != (-9223372036854775807LL - 1) || [u value] != 18446744073709551615ULL) return 4;
    if ([p value] != &marker || [empty kind] != NPTaskSucceeded || [empty value] != 0) return 5;

    NPTask<long long> signed_task = [NPTask spawn:async ^long long { return await signed_edge(); }];
    NPTask<unsigned long long> unsigned_task = [NPTask spawn:async ^unsigned long long { return await unsigned_edge(); }];
    NPTask<ConstIntPtr> pointer_task = [NPTask spawn:async ^ConstIntPtr { return await pointer(1); }];
    NPTask<ConstIntPtr> empty_task = [NPTask spawn:async ^ConstIntPtr { return await pointer(0); }];
    s = await [signed_task outcome];
    u = await [unsigned_task outcome];
    p = await [pointer_task outcome];
    empty = await [empty_task outcome];
    tuzo_task_dispose(signed_task);
    tuzo_task_dispose(unsigned_task);
    tuzo_task_dispose(pointer_task);
    tuzo_task_dispose(empty_task);
    if ([s value] != (-9223372036854775807LL - 1) || [u value] != 18446744073709551615ULL) return 6;
    if ([p value] != &marker || [empty kind] != NPTaskSucceeded || [empty value] != 0) return 7;
    return 0;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_matches_ordinary_await_for_scalar_payloads() {
    let dir = temp_dir();
    let source = r#"
#include <tuzo/runtime.h>

typedef unsigned long long Word;
typedef enum Mode { ModeOff = 0, ModeOn = 42 } Mode;

async signed char narrow(void) { return -128; }
async _Bool boolean(void) { return 1; }
async Word word(void) { return 18446744073709551615ULL; }
async Mode mode(void) { return ModeOn; }

async int main(void) {
    signed char expected_narrow = await narrow();
    _Bool expected_bool = await boolean();
    Word expected_word = await word();
    Mode expected_mode = await mode();
    if (expected_narrow != -128 || !expected_bool || expected_word != 18446744073709551615ULL
        || expected_mode != ModeOn) return 1;

    NPTaskOutcome<signed char> n = await [NPTask outcomeOf:narrow()];
    NPTaskOutcome<_Bool> b = await [NPTask outcomeOf:boolean()];
    NPTaskOutcome<Word> w = await [NPTask outcomeOf:word()];
    NPTaskOutcome<Mode> m = await [NPTask outcomeOf:mode()];
    if ([n kind] != NPTaskSucceeded || [b kind] != NPTaskSucceeded
        || [w kind] != NPTaskSucceeded || [m kind] != NPTaskSucceeded) return 2;
    if (!_Generic([n value], signed char: 1, default: 0)
        || !_Generic([b value], _Bool: 1, default: 0)
        || !_Generic([w value], Word: 1, default: 0)) return 3;
    return [n value] != expected_narrow || [b value] != expected_bool
        || [w value] != expected_word || [m value] != expected_mode;
}
"#;
    for level in ["-O0", "-O2"] {
        assert_eq!(build_and_run(&dir, source, &[], level), 0, "{level}");
    }
}

#[test]
fn task_outcome_value_preserves_enum_type_for_switch() {
    for (expr, is_enum) in [
        ("[result value]", true),
        ("expected", true),
        ("sync_mode()", true),
        ("plain", false),
    ] {
        let dir = temp_dir();
        let input = write_source(
            &dir,
            &format!(
                r#"
#include <tuzo/runtime.h>
typedef enum Mode {{ ModeOff = 0, ModeOn = 42 }} Mode;
Mode sync_mode(void) {{ return ModeOn; }}
async Mode mode(void) {{ return ModeOn; }}
async int main(void) {{
    Mode expected = await mode();
    NPTaskOutcome<Mode> result = await [NPTask outcomeOf:mode()];
    int plain = 42;
    switch ({expr}) {{
        case ModeOn: break;
    }}
    return 0;
}}
"#
            ),
        );
        let output = tuzoc(&dir, &[input, "-o", "probe"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), !is_enum, "{expr}: {stderr}");
        assert_eq!(
            stderr.contains("switch over enum 'Mode' does not cover member(s): 'ModeOff'"),
            is_enum,
            "{expr}: {stderr}"
        );
    }
}

#[test]
fn task_outcome_releases_payload_on_scope_jumps() {
    for (jump, tail) in [
        ("break;", ""),
        ("continue;", ""),
        ("goto done;", "done:;"),
    ] {
        let dir = temp_dir();
        let source = format!(r#"
#include <tuzo/runtime.h>
#import <Foundation/NPObject.tuzo>
static int destroyed;

@interface Payload : NPObject
@end
@implementation Payload : NPObject
- (void)dealloc {{ ++destroyed; [super dealloc]; }}
@end

async Payload succeed(void) {{ return [[Payload alloc] init]; }}

async int main(void) {{
    size_t baseline = tuzo_task_live_count();
    for (int i = 0; i < 1; ++i) {{
        NPTaskOutcome<Payload> result = await [NPTask outcomeOf:succeed()];
        if (destroyed || [result value] == nil) return 1;
        {jump}
    }}
    {tail}
    if (tuzo_task_live_count() != baseline) return 2;
    return destroyed == 1 ? 0 : 3;
}}
"#);
        for level in ["-O0", "-O2"] {
            assert_eq!(build_and_run(&dir, &source, &[], level), 0, "{jump} at {level}");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn synchronous_checked_eh_links_against_m2_runtime() {
    let dir = temp_dir();
    let include = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../include");
    let input = write_source(&dir, r#"
#import <Foundation/NPObject.tuzo>

static void fail(NPObject original) throws(NPObject) { @throw original; }

int main(void) {
    NPObject original = [[NPObject alloc] init];
    @try { fail(original); }
    @catch (NPObject caught) { return caught == original ? 0 : 1; }
    return 2;
}
"#);
    for level in ["-O0", "-O2"] {
        let output = tuzoc(&dir, &[level, "-c", input, "-o", "probe.o"]);
        assert!(output.status.success(), "tuzoc {level}: {}", String::from_utf8_lossy(&output.stderr));
        let output = Command::new("clang")
            .current_dir(&dir)
            .args([level, "-fblocks", "-D__TUZO_ASYNC_M2", "-I"])
            .arg(&include)
            .arg(include.join("tuzo/runtime.c"))
            .args(["probe.o", "-o", "probe"])
            .output()
            .unwrap();
        assert!(output.status.success(), "M2 link {level}: {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(Command::new(dir.join("probe")).status().unwrap().code(), Some(0), "{level}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn runtime_observation_keeps_payload_after_task_disposal() {
    let dir = temp_dir();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let probe = dir.join("observe.c");
    fs::write(&probe, r#"
#include "tuzo/runtime.c"
#include <assert.h>
#include <stdint.h>

static int destroyed;
static NPObject *original;
static void dealloc(NPObject *object, tuzo_SEL selector) {
    (void)object;
    (void)selector;
    ++destroyed;
}
static NPClass payload_class = {
    .name = "OutcomeProbe", .instance_size = sizeof(NPObject), .dealloc = dealloc
};

static int record_cancel_cleanup_failure(NPTask *task) {
    tuzo_task_request_cancel(task);
    assert(__tuzo_task_accept_cancel());
    __tuzo_task_enter_cancel_cleanup();
    original = tuzo_alloc(&payload_class);
    assert(original);
    __tuzo_eh_val = original;
    __tuzo_eh_flag = 1;
    __tuzo_task_record_cancel_cleanup_exception();
    assert(!__tuzo_eh_flag && !__tuzo_eh_val);
    tuzo_release(original);
    __tuzo_task_leave_cancel_cleanup();
    return 1;
}

static void check_cleanup_report_lifetime(void) {
    size_t baseline = tuzo_task_live_count();
    int before = destroyed;
    assert(!sched_current && !sched_home && !cleanup_reports);
    NPTask *task = tuzo_task_create(record_cancel_cleanup_failure, NULL, 0);
    assert(task);
    // Suppress the automatic drain until after this probe consumes the task.
    sched_current = task;
    assert(tuzo_task_resume(task));
    sched_current = NULL;
    void *payload = NULL;
    assert(__tuzo_task_observe(task, 1, &payload) == NPTaskCancelled);
    assert(!payload && tuzo_task_live_count() == baseline);
    assert(destroyed == before);
    assert(cleanup_reports && cleanup_reports->object == original && !cleanup_reports->next);
    report_cleanup_exceptions();
    assert(!cleanup_reports && !cleanup_reports_tail && destroyed == before + 1);
}
static int fail(NPTask *task) {
    original = tuzo_alloc(&payload_class);
    tuzo_task_fail(task, original);
    tuzo_release(original);
    return 0;
}
static int succeed(NPTask *task) {
    task->result = (void *)(uintptr_t)42;
    return 0;
}
static int succeed_after_cancel_request(NPTask *task) {
    tuzo_task_request_cancel(task);
    return succeed(task);
}
static void request_during_cleanup(NPTask *task) {
    tuzo_task_request_cancel(task);
    assert(!__tuzo_task_accept_cancel());
    assert(!task->finished && !__tuzo_eh_flag && !__tuzo_eh_val);
}
static int accept_running_cancel(NPTask *task) {
    assert(!__tuzo_task_accept_cancel());
    __tuzo_task_enter_cancel_cleanup();
    __tuzo_task_enter_cancel_cleanup();
    request_during_cleanup(task);
    __tuzo_task_leave_cancel_cleanup();
    assert(!__tuzo_task_accept_cancel());
    __tuzo_task_leave_cancel_cleanup();
    assert(__tuzo_task_accept_cancel());
    assert(!task->finished);
    assert(task->owns_self && task->self_obj && destroyed == 4);
    tuzo_task_request_cancel(task);
    assert(!__tuzo_task_accept_cancel());
    assert(!__tuzo_eh_flag && !__tuzo_eh_val);
    return 1;
}

static NPTask *leaf, *target, *victim;
static int entered, finished, victim_returned, survivor_returned, sentinel;

static int shared_target(NPTask *task) {
    task->result = tuzo_task_await(leaf);
    finished = 1;
    return 1;
}
static int cancelled_observer(NPTask *task) {
    (void)task;
    void *payload = &sentinel;
    ++entered;
    assert(__tuzo_task_observe_shared_interruptible(target, &payload) == TUZO_TASK_WAIT_CANCELLED);
    assert(payload == &sentinel && !finished);
    assert(!__tuzo_eh_flag && !__tuzo_eh_val);
    victim_returned = 1;
    return 1;
}
static int surviving_observer(NPTask *task) {
    (void)task;
    void *payload = NULL;
    ++entered;
    assert(__tuzo_task_observe_shared_interruptible(target, &payload) == NPTaskSucceeded);
    assert((uintptr_t)payload == 42 && finished);
    survivor_returned = 1;
    return 1;
}
static int cancel_observer(NPTask *task) {
    (void)task;
    assert(entered == 2 && !finished);
    tuzo_task_request_cancel(victim);
    tuzo_task_request_cancel(victim);
    return 1;
}
static void check_shared_wait_cancel(void) {
    size_t baseline = tuzo_task_live_count();
    leaf = tuzo_task_create(succeed, NULL, 0);
    target = tuzo_task_create(shared_target, NULL, 0);
    victim = tuzo_task_create(cancelled_observer, NULL, 0);
    NPTask *survivor = tuzo_task_create(surviving_observer, NULL, 0);
    NPTask *requester = tuzo_task_create(cancel_observer, NULL, 0);
    tuzo_task_start(target);
    tuzo_task_start(victim);
    tuzo_task_start(survivor);
    tuzo_task_start(requester);
    tuzo_sched_run();
    assert(victim_returned && survivor_returned && finished);
    void *payload = &sentinel;
    assert(__tuzo_task_observe(victim, 1, &payload) == NPTaskCancelled && !payload);
    tuzo_task_dispose(survivor);
    tuzo_task_dispose(requester);
    tuzo_task_dispose(target);
    tuzo_task_dispose(leaf);
    assert(tuzo_task_live_count() == baseline);
}

static NPTask *disposer;
static int disposed_before_delivery;

static int dispose_observed_target(NPTask *task) {
    (void)task;
    assert(target->finished && !survivor_returned);
    size_t before = tuzo_task_live_count();
    tuzo_task_dispose(target);
    assert(tuzo_task_live_count() == before);
    disposed_before_delivery = 1;
    return 1;
}
static int target_with_disposer(NPTask *task) {
    tuzo_task_await(leaf);
    original = tuzo_alloc(&payload_class);
    tuzo_task_set_object_result(task, original);
    tuzo_release(original);
    finished = 1;
    tuzo_task_start(disposer);
    return 1;
}
static int observe_disposed_target(NPTask *task) {
    (void)task;
    void *payload = NULL;
    size_t before = tuzo_task_live_count();
    int destroyed_before = destroyed;
    assert(__tuzo_task_observe_shared_interruptible(target, &payload) == NPTaskSucceeded);
    assert(disposed_before_delivery && finished && payload == original);
    assert(tuzo_task_live_count() == before - 1 && destroyed == destroyed_before);
    tuzo_release(payload);
    assert(destroyed == destroyed_before + 1);
    survivor_returned = 1;
    return 1;
}
static void check_shared_wait_lifetime(void) {
    size_t baseline = tuzo_task_live_count();
    finished = survivor_returned = 0;
    leaf = tuzo_task_create(succeed, NULL, 0);
    target = tuzo_task_create(target_with_disposer, NULL, 0);
    disposer = tuzo_task_create(dispose_observed_target, NULL, 0);
    NPTask *survivor = tuzo_task_create(observe_disposed_target, NULL, 0);
    tuzo_task_start(target);
    tuzo_task_start(survivor);
    tuzo_sched_run();
    assert(disposed_before_delivery && survivor_returned);
    assert(tuzo_task_live_count() == baseline + 3);
    tuzo_task_dispose(disposer);
    tuzo_task_dispose(survivor);
    tuzo_task_dispose(leaf);
    assert(tuzo_task_live_count() == baseline);
}

static NPTask *direct_parent;
static int direct_stage, direct_requests;

static int direct_requester(NPTask *task) {
    (void)task;
    assert(direct_stage == 1);
    ++direct_requests;
    tuzo_task_request_cancel(direct_parent);
    tuzo_task_request_cancel(direct_parent);
    return 1;
}
static int direct_child(NPTask *task) {
    (void)task;
    assert(!direct_stage);
    direct_stage = 1;
    void *payload = &sentinel;
    assert(__tuzo_task_observe_shared_interruptible(leaf, &payload) == TUZO_TASK_WAIT_CANCELLED);
    assert(payload == &sentinel && direct_requests == 1);
    assert((uintptr_t)tuzo_task_await(leaf) == 42);
    direct_stage = 2;
    return 1;
}
static int ordinary_wait;

static int wait_direct(NPTask *task, void **payload) {
    return ordinary_wait ? __tuzo_task_await_interruptible(task, 1, payload)
                         : __tuzo_task_observe_direct_interruptible(task, payload);
}

static int direct_waiter(NPTask *task) {
    (void)task;
    void *payload = &sentinel;
    assert(wait_direct(target, &payload) == TUZO_TASK_WAIT_CANCELLED);
    assert(direct_stage == 2 && payload == &sentinel);
    assert(!__tuzo_eh_flag && !__tuzo_eh_val);
    direct_stage = 3;
    return 1;
}
static int cancel_before_direct_wait(NPTask *task) {
    NPTask *unstarted = tuzo_task_create(direct_child, NULL, 0);
    size_t before = tuzo_task_live_count();
    void *payload = &sentinel;
    tuzo_task_request_cancel(task);
    assert(wait_direct(unstarted, &payload) == TUZO_TASK_WAIT_CANCELLED);
    assert(payload == &sentinel && !direct_stage && tuzo_task_live_count() == before - 1);
    return 1;
}
static void check_direct_wait_cancel(void) {
    size_t baseline = tuzo_task_live_count();
    void *payload = &sentinel;
    assert(__tuzo_task_observe(tuzo_task_create(cancel_before_direct_wait, NULL, 0), 1, &payload) == NPTaskCancelled);
    assert(!payload && tuzo_task_live_count() == baseline);

    leaf = tuzo_task_create(succeed, NULL, 0);
    target = tuzo_task_create(direct_child, NULL, 0);
    direct_parent = tuzo_task_create(direct_waiter, NULL, 0);
    NPTask *requester = tuzo_task_create(direct_requester, NULL, 0);
    tuzo_task_start(direct_parent);
    tuzo_task_start(target);
    tuzo_task_start(requester);
    tuzo_sched_run();
    assert(direct_stage == 3 && tuzo_task_live_count() == baseline + 3);
    assert(__tuzo_task_observe(direct_parent, 1, &payload) == NPTaskCancelled && !payload);
    tuzo_task_dispose(requester);
    tuzo_task_dispose(leaf);
    assert(tuzo_task_live_count() == baseline);
}

int main(void) {
    check_shared_wait_cancel();
    check_direct_wait_cancel();
    direct_stage = direct_requests = 0;
    ordinary_wait = 1;
    check_direct_wait_cancel();
    assert(!__tuzo_task_accept_cancel());
    void *first, *second;
    size_t baseline = tuzo_task_live_count();
    assert(__tuzo_task_observe(tuzo_task_create(succeed, 0, 0), 1, &first) == TUZO_TASK_OUTCOME_SUCCEEDED);
    assert((uintptr_t)first == 42 && tuzo_task_live_count() == baseline);

    NPTask *shared = tuzo_task_create(fail, 0, 0);
    assert(__tuzo_task_observe(shared, 0, &first) == TUZO_TASK_OUTCOME_FAILED);
    assert(__tuzo_task_observe(shared, 0, &second) == TUZO_TASK_OUTCOME_FAILED);
    assert(first == original && second == original && !__tuzo_eh_flag && !__tuzo_eh_val);
    tuzo_task_dispose(shared);
    assert(tuzo_task_live_count() == baseline && destroyed == 0);
    tuzo_release(first);
    assert(destroyed == 0);
    tuzo_release(second);
    assert(destroyed == 1);

    assert(__tuzo_task_observe(tuzo_task_create(fail, 0, 0), 1, &first) == TUZO_TASK_OUTCOME_FAILED);
    assert(first == original && !__tuzo_eh_flag && !__tuzo_eh_val);
    assert(tuzo_task_live_count() == baseline && destroyed == 1);
    tuzo_release(first);
    assert(destroyed == 2);

    for (int started = 0; started < 2; ++started) {
        NPObject *receiver = tuzo_alloc(&payload_class);
        NPTask *cancelled = tuzo_task_create_owned_receiver(succeed, receiver, 0);
        tuzo_release(receiver);
        if (started) assert(tuzo_task_start(cancelled));
        tuzo_task_request_cancel(cancelled);
        tuzo_task_request_cancel(cancelled);
        assert(!cancelled->finished);
        first = (void *)(uintptr_t)1;
        assert(__tuzo_task_observe(cancelled, 0, &first) == NPTaskCancelled);
        assert(!first && !cancelled->result && !__tuzo_eh_flag && !__tuzo_eh_val);
        assert(destroyed == 3 + started);
        tuzo_task_request_cancel(cancelled);
        second = (void *)(uintptr_t)1;
        assert(__tuzo_task_observe(cancelled, 1, &second) == NPTaskCancelled);
        assert(!second && tuzo_task_live_count() == baseline);
        assert(destroyed == 3 + started);
    }
    NPTask *completed = tuzo_task_create(succeed, 0, 0);
    assert(__tuzo_task_observe(completed, 0, &first) == NPTaskSucceeded);
    tuzo_task_request_cancel(completed);
    assert(__tuzo_task_observe(completed, 1, &second) == NPTaskSucceeded);
    assert(first == second && (uintptr_t)second == 42);
    NPTask *requested = tuzo_task_create(succeed_after_cancel_request, 0, 0);
    assert(__tuzo_task_observe(requested, 1, &first) == NPTaskSucceeded);
    assert((uintptr_t)first == 42 && !__tuzo_eh_flag && !__tuzo_eh_val);
    NPObject *receiver = tuzo_alloc(&payload_class);
    NPTask *accepted = tuzo_task_create_owned_receiver(accept_running_cancel, receiver, 0);
    tuzo_release(receiver);
    assert(destroyed == 4);
    assert(__tuzo_task_observe(accepted, 0, &first) == NPTaskCancelled);
    assert(destroyed == 5);
    assert(__tuzo_task_observe(accepted, 1, &second) == NPTaskCancelled);
    assert(destroyed == 5);
    assert(!first && !second && !__tuzo_eh_flag && !__tuzo_eh_val);
    assert(tuzo_task_live_count() == baseline);
    check_shared_wait_lifetime();
    check_cleanup_report_lifetime();
    return 0;
}
"#).unwrap();
    for level in ["-O0", "-O2"] {
        let binary = dir.join("observe");
        let compiler = Command::new("clang")
            .args(["-std=gnu11", "-Wno-deprecated-declarations", level, "-I"])
            .arg(root.join("include"))
            .arg(&probe)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(compiler.status.success(), "{level}: {}", String::from_utf8_lossy(&compiler.stderr));
        let run = Command::new(&binary).output().unwrap();
        let diagnostics = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{level}: {diagnostics}");
        assert_eq!(
            diagnostics.lines().collect::<Vec<_>>(),
            ["Tuzo: exception escaped cancellation cleanup: OutcomeProbe"],
            "{level}"
        );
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
fn async_variadic_methods_are_rejected_in_both_pipelines() {
    let dir = temp_dir();
    for pipeline in [
        vec!["-tuir-backend", "llvm"],
        vec!["-pipeline", "legacy"],
    ] {
        for source in [
            "@interface Probe\n- async (int)run:(int)value, ...;\n+ async (int)make:(int)value, ...;\n@end\n",
            "@implementation Probe\n- async (int)run:(int)value, ... { return value; }\n+ async (int)make:(int)value, ... { return value; }\n@end\n",
        ] {
            let input = write_source(&dir, source);
            let mut args = pipeline.clone();
            args.extend([input, "-o", "probe"]);
            let output = tuzoc(&dir, &args);
            assert!(!output.status.success(), "unexpected success: {source}");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("variadic async methods are not supported"),
                "missing diagnostic:\n{stderr}"
            );
            assert!(stderr.contains("probe.tuzo:"), "not source-located:\n{stderr}");
        }
    }
}

#[test]
fn async_variadic_interface_implementation_mismatch_is_rejected() {
    let dir = temp_dir();
    let source = "\\
@interface Probe\n- async (int)run:(int)value, ...;\n@end\n\n@implementation Probe\n- (int)run:(int)value, ... { return value; }\n@end\n";
    let input = write_source(&dir, source);
    let output = tuzoc(&dir, &[input, "-o", "probe"]);
    assert!(!output.status.success(), "unexpected success");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("variadic async methods are not supported")
            || stderr.contains("async") && stderr.contains("mismatch"),
        "missing useful async/variadic mismatch diagnostic:\\n{stderr}"
    );
    assert!(stderr.contains("probe.tuzo:"), "not source-located:\\n{stderr}");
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
