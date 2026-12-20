#ifndef TUZO_RUNTIME_H
#define TUZO_RUNTIME_H

/*
 * Tuzo runtime header.
 *
 * Two modes:
 *   default               — host/OS mode: pulls in libc <setjmp.h>/<stdarg.h>,
 *                           exception state is thread-local (__thread).
 *   __TUZO_FREESTANDING   — bare-metal mode (set by `tuzoc -fno-libc`):
 *                           no libc headers; setjmp/longjmp map to Clang
 *                           builtins; exception state is plain globals
 *                           (single-core assumption). The user supplies
 *                           <stdint.h>/<stddef.h>/<stdbool.h> (freestanding).
 */

#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

#ifdef __TUZO_FREESTANDING
typedef void *jmp_buf[16];
#define setjmp(env)         __builtin_setjmp(env)
#define longjmp(env, val)   __builtin_longjmp((env), (val))
#else
#include <stdarg.h>
#include <setjmp.h>
#endif

// ─── Public types (used by generated code) ─────────────────────────────────────

#ifndef TUZO_BOOL_DEFINED
#define TUZO_BOOL_DEFINED
#ifdef __cplusplus
typedef bool tuzo_BOOL;
#else
typedef _Bool tuzo_BOOL;
#endif
#endif

typedef struct {
    const char *name;
    unsigned hash;
} tuzo_SEL;

typedef struct NPClass NPClass;
typedef struct tuzo_root tuzo_root;
typedef struct NPObject NPObject;
typedef struct NPString NPString;
typedef NPObject *tuzo_id_t;

/* Always declared: the transpiler's tuzo_metaInit() references it.
 * Definition comes from the user (freestanding) or Foundation (host). */
extern NPClass TUZO_CLASS_$_tuzo_root;

/* memcpy is used by the @try/@catch @finally jmp_buf save/restore
 * (the generated code always calls memcpy for nesting save/restore).
 * Guard against macOS's fortified memcpy macro. */
#ifndef memcpy
void *memcpy(void *dst, const void *src, size_t n);
#endif

#ifdef __TUZO_FREESTANDING

#ifndef TUZO_ROOT_DEFINED
#define TUZO_ROOT_DEFINED
struct tuzo_root {
    struct NPClass *isa;
    uint32_t retain_count;
};
#endif

#endif /* end of __TUZO_FREESTANDING guarded structs */

#ifndef NPOBJECT_DEFINED
#define NPOBJECT_DEFINED
struct NPObject {
    struct NPClass *isa;
    uint32_t retain_count;
};
#endif

/* Key-value-coding accessor table for this class (NPPredicate support).
 * Emitted by codegen as the static array TUZO_KVC_$_<Class> when the TU can
 * see the NPPredicate declaration; the last entry's key is NULL (sentinel).
 * NULL on classes compiled without KVC emission — tuzo_kvc_lookup skips
 * those levels and walks on to the superclass. Appended last: existing
 * designated-initializer metadata (`.field = ...`) leaves it NULL. */
/* Key-value-coding accessor table entry (NPPredicate support).
 * Emitted by codegen as the static array TUZO_KVC_$_<Class> when the TU can
 * see the NPPredicate declaration; the last entry's key is NULL (sentinel).
 * The getter wraps an ordinary static vtable dispatch and returns a boxed
 * result (scalars become NPNumber), so the engine needs no reflection. */
typedef struct tuzo_kvc_entry {
    const char *key;            /* NULL marks the sentinel end */
    tuzo_id_t (*get)(tuzo_id_t self);
} tuzo_kvc_entry;

struct NPClass {
    const char *name;
    NPClass *superclass;
    size_t instance_size;
    void *vtable;
    void *class_vtable;
    struct NPProtocol **protocols;
    int protocol_count;
    /* Populated by tuzo_metaInit() (codegen). tuzo_release() calls it when the
     * retain count reaches 0, so per-class dealloc cleanup (free-ing ivars)
     * actually runs. NULL if the class defines no instance dealloc. */
    void (*dealloc)(NPObject *, tuzo_SEL);
    /* KVC: key → getter (tuzo_id_t (*)(tuzo_id_t)). Compiled-time table, no reflection:
     * a key lookup walks the isa chain comparing key strings, then calls
     * the getter — which is an ordinary static vtable dispatch inside. */
    const struct tuzo_kvc_entry *kvc_entries;
    /* Field defaults (`autotype _x = ...;` or an explicit-type ivar with an
     * initializer). tuzo_alloc() runs it on the freshly zeroed instance,
     * superclass levels first. NULL when the class declares no defaults;
     * a subclass still inherits its ancestors' hooks through the isa chain. */
    void (*init_instance)(NPObject *);
};

// ─── Protocol types ──────────────────────────────────────────────────────────

typedef struct NPProtocolMethod {
    const char *name;
    const char *encoding;
} NPProtocolMethod;

struct NPProtocol {
    const char *name;
    struct NPProtocol **parents;
    int parent_count;
    NPProtocolMethod *required_methods;
    int required_count;
    NPProtocolMethod *optional_methods;
    int optional_count;
};

/* Protocol conformance query (D5.2, doc/categories_protocol_plan.md): walks
   the class chain AND each class's protocol list (parents recursively),
   comparing selector-name coverage of `proto`'s required methods against
   the classes' vtables is NOT possible here (no selector → slot map), so
   conformance is metadata-based: proto identity/name match or required-method
   subset check against the class's protocol graph. NULL-safe: any argument
   NULL → 0. */
int tuzo_class_conformsToProtocol(NPClass *cls, struct NPProtocol *proto);
/* Category TUs can add protocol conformances to the owning class metadata
 * after static initialization. The registration is idempotent. */
void tuzo_register_category_protocols(NPClass *cls, struct NPProtocol **protocols, int count);

// ─── Internal types (for runtime implementation) ────────────────────────────────

typedef struct np_vtable np_vtable_t;
typedef struct np_class  np_class_t;
typedef struct np_object np_object_t;

struct np_vtable {
    np_class_t *isa;
    void      (**methods)(void);
    int        method_count;
};

struct np_class {
    np_class_t  *superclass;
    const char  *name;
    size_t       instance_size;
    np_vtable_t *vtable;
    void       (*constructor)(np_object_t *self, ...);
};

struct np_object {
    np_class_t *isa;
};

// ─── Runtime API ────────────────────────────────────────────────────────────────

tuzo_SEL tuzo_sel_register_name(const char *name);

/* Class-metadata initialization. The transpiler emits `tuzo_metaInit()` at the
 * top of every `main` and declares it in generated C; every other symbol in this
 * header is snake_case, so hand-written host code naturally reaches for
 * `tuzo_meta_init()` and hits an implicit-declaration error. This alias accepts
 * that spelling. The target is defined by the generated C (weak, so exactly one
 * TU's copy wins the link); it is not declared here because a declaration would
 * force every TU — including ones with no classes — to define it. */
void tuzo_meta_init(void);

/* Memory allocator (user-provided in freestanding; libc calloc/free on host).
 * tuzo_malloc must zero-initialize memory. */
void *tuzo_malloc(size_t size);
void  tuzo_free(void *ptr);

NPObject *tuzo_alloc(NPClass *cls);
NPObject *tuzo_init(NPObject *self);

// Exception globals (TLS for thread safety; plain globals in freestanding)
#ifdef __TUZO_FREESTANDING
extern jmp_buf __tuzo_exception_buf;
extern tuzo_id_t     __tuzo_exception_value;
#else
extern __thread jmp_buf __tuzo_exception_buf;
extern __thread tuzo_id_t     __tuzo_exception_value;
#endif

// Checked-exception (-eh checked) error flag: 1 while an error propagates.
// Set by desugared `@throw`, cleared by the matching `@catch`; every tuzo
// call site checks it and early-returns to propagate. Same TLS/freestanding
// split as the sjlj exception state above.
#ifdef __TUZO_FREESTANDING
extern int  __tuzo_eh_flag;
extern tuzo_id_t   __tuzo_eh_val;
#else
extern __thread int  __tuzo_eh_flag;
extern __thread tuzo_id_t   __tuzo_eh_val;
#endif
const char *__tuzo_eh_get_origin(void);
void __tuzo_eh_set_origin(const char *origin);
/* Isa check for typed catches: 1 when obj's isa chain matches cls.
 * NULL obj never matches. The desugar passes &TUZO_CLASS_$_<Flat> for the
 * catch type (codegen emits the extern declaration in the same TU). */
int __tuzo_eh_isa(NPObject *obj, NPClass *cls);
/* Uncaught checked exception escaped main: print ObjC wording + abort().
 * Called by main's function-tail guard (desugar) instead of `return zero`. */
void tuzo_eh_uncaught(void);

NPObject *tuzo_retain(NPObject *obj);
void tuzo_release(NPObject *obj);
NPObject *tuzo_autorelease(NPObject *obj);
int tuzo_isKindOf(NPObject *obj, NPClass *cls);
/* Official ObjC spelling of tuzo_isKindOf (same isa-chain walk). */
int tuzo_isKindOfClass(NPObject *obj, NPClass *cls);

/* KVC lookup: walk obj's isa chain, scan each class's kvc_entries table for
 * `key`, call the getter. NULL when no class in the chain declares the key
 * (the caller — valueForKey: / the predicate engine — reports the error).
 * Lives here so the NPPredicate engine (Foundation) and a direct valueForKey:
 * call share one implementation. */
tuzo_id_t tuzo_kvc_value(tuzo_id_t obj, const char *key);

/* Process arguments, for NPProcessInfo -arguments.
 *
 * The runtime reads them from the PLATFORM rather than from `main`'s argc/argv:
 * tuzoc never synthesizes `main` (the user writes it), so Foundation-internal
 * code has no other way to see the program's arguments.
 *   Apple : _NSGetArgc / _NSGetArgv
 *   Linux : /proc/self/cmdline (NUL-separated), split once and cached
 *   other : empty (argc 0) — documented platform gap, not a silent guess
 * Index 0 is the program path, matching ObjC's NSProcessInfo.arguments. */
int tuzo_argc(void);
const char *tuzo_argv(int index);

// ─── Autorelease pool API ────────────────────────────────────────────────────────

typedef struct tuzo_autoreleasepool tuzo_autoreleasepool_t;
tuzo_autoreleasepool_t *tuzo_autoreleasepool_push(void);
void tuzo_autoreleasepool_pop(tuzo_autoreleasepool_t *pool);

// ─── Async task API (route map item #4) ─────────────────────────────────────

/* A cooperative async task. The desugared async method is a state machine:
 * each `await` splits the body into a segment stored in one switch state.
 * The generated method body creates a task, pumps tuzo_task_resume until the
 * state machine finishes (single-threaded cooperative scheduling: pumping
 * always makes progress), and reads the result from the frame. */
typedef struct NPTask NPTask;

/* State-machine entry written by the desugar pass.
 * Returns 0 = suspended at an await, 1 = finished. */
typedef int (*tuzo_task_entry_fn)(NPTask *task);

struct NPTask {
    int state;                          /* current state-machine state */
    int finished;                       /* 0 = running/suspended, 1 = done */
    int failed;                         /* 1 = finished with an async error
                                           (try-await propagation, §9): the
                                           error value rides `result` */
    int queued;                         /* 1 = linked in the ready queue
                                           (scheduling layer; distinct from
                                           `state` — legacy create uses
                                           state=1 for the entry's first
                                           segment) */
    tuzo_task_entry_fn entry;           /* state machine body */
    NPObject *self_obj;                 /* receiver the method runs on */
    void *frame;                        /* lifted locals (per-method struct) */
    void *result;                       /* return value slot (caller casts) */
    NPTask *parent;                     /* awaiting task that created us, if any */
    NPTask *qnext;                      /* ready-queue link (mechanism only;
                                           never aliased with `parent`) */
    void *coro;                         /* hosted stackful-scheduler state
                                           (ucontext + stack); NULL when the
                                           runtime drives tasks synchronously
                                           (M2 fallback / bare metal) */
    int owns_self;
    int owns_result;
    struct tuzo_task_capture *owned_captures;
};

void __tuzo_task_retain_capture(NPTask *task, NPObject *object);

/* Create a task. `frame_size` is the size of the method's lifted-locals
 * struct; the frame is zero-initialized and owned by the task. */
NPTask *tuzo_task_create(tuzo_task_entry_fn entry, NPObject *self_obj, size_t frame_size);
NPTask *tuzo_task_create_owned_receiver(tuzo_task_entry_fn entry, NPObject *self_obj, size_t frame_size);

/* Run the state machine until it suspends (return 0) or finishes (return 1). */
int tuzo_task_resume(NPTask *task);

/* Pump the task to completion (cooperative single-thread scheduling) and
 * free it. Returns the task's result slot value. Legacy M1/M2 API — the
 * NPTask design (doc/async_nptask_plan.md) supersedes it with
 * start/await/mark_ready + tuzo_sched_run; removed with the stage-D desugar
 * switch. */
void *tuzo_task_join(NPTask *task);

/* Mark the task finished (called by the state machine's final state). */
void tuzo_task_finish(NPTask *task);

/* Retain an object result before its producer's local cleanup. */
void tuzo_task_set_object_result(NPTask *task, NPObject *result);

/* try-await error propagation (§9): mark the CURRENT task failed with the
 * error value. The next await/consume point re-arms the checked-EH flag from
 * these two slots instead of aborting — the failure propagates outward by
 * the async error rules. Never silently swallowed (§9.3). */
void tuzo_task_fail(NPTask *task, NPObject *err);

/* try-await propagation helper (§9), emitted around every `try await` point
 * by the async desugar pass: when the checked-EH flag is armed (the awaited
 * child failed) it also marks the CURRENT task failed, so an enclosing task's
 * await re-raises the failure too. No-op when the flag is clear — a mere
 * suspension must not fail the task (§9.4). */
void __tuzo_try_await_propagate(void);

/* Await-value passthrough (§9): run the propagation helper, then yield the
 * awaited value UNCHANGED. A macro rather than a function because the runtime
 * carries every result in a single `void *` slot: the value's own type has to
 * survive the wrap, and any fixed parameter type would break one half of the
 * language — `long` breaks object results, `void *` breaks scalar ones. */
#define __tuzo_try_await_passthrough(v) (__tuzo_try_await_propagate(), (v))

// ─── NPTask scheduling layer (doc/async_nptask_plan.md, stage C) ────────────
/* Lazy tasks + a cooperative ready queue. Mechanism only: scheduling POLICY
 * (when to pump, threading, priorities) belongs to the caller / a future
 * runtime library. Zero libc dependencies — identical shape in
 * runtime_freestanding.c, fully usable on bare metal. */

/* Allocator injection (C++ promise_type custom operator new precedent):
 * defaults to malloc/free on the host and tuzo_malloc/tuzo_free in
 * freestanding. NULL arguments fall back to the defaults. Must be called
 * before the first task is created. */
typedef void *(*tuzo_task_alloc_fn)(size_t);
typedef void (*tuzo_task_free_fn)(void *);
void tuzo_task_set_allocator(tuzo_task_alloc_fn alloc, tuzo_task_free_fn free_fn);

/* READY → enqueue. Idempotent: starting a started/finished task is a no-op. */
int tuzo_task_start(NPTask *task);

/* Explicit concurrency entry (`+[NPTask spawn:<async block>]`, Async Semantics
 * v1 rule 4): records the currently running task as `parent` (identity only —
 * no cancellation propagation in v1) and enqueues the task. Returns the same
 * handle; NULL in, NULL out. The caller owns the returned handle: await it or
 * dispose it after it finishes. */
NPTask *tuzo_task_spawn(NPTask *task);

/* Suspend the caller until `task` finishes; returns its (cached) result.
 * Auto-starts a not-yet-started task. Safe to call repeatedly — the result
 * is cached in the task state (promise/future-box semantics). A task
 * awaiting itself is fatal. When the caller is not itself a task (top-level
 * synchronous context), this pumps the queue until the task completes
 * (blocking-join shape). */
void *tuzo_task_await(NPTask *task);

/* Await + release: blocks exactly like tuzo_task_await, then disposes the
 * task (frame and task object). Structured ownership: the desugar emits this
 * form whenever the awaited operand is a FRESH task — one this expression
 * itself caused to be created (`await [obj asyncThing]`, `await
 * (async ^ {...})()`). Those handles exist nowhere else afterwards, so the
 * awaiting expression is the task's single owner and the await both joins and
 * frees it.
 *
 * `await t` on a HELD handle stays tuzo_task_await (non-consuming): the
 * variable still refers to a live task afterwards, so a second await remains
 * legal (promise/future-box semantics). Its owner is whoever holds it —
 * release with tuzo_task_dispose when the handle outlives its awaits. */
void *tuzo_task_await_consume(NPTask *task);

typedef enum NPTaskOutcomeKind {
    NPTaskSucceeded = 0,
    NPTaskFailed = 1,
    NPTaskCancelled = 2
} NPTaskOutcomeKind;

enum {
    TUZO_TASK_OUTCOME_SUCCEEDED = NPTaskSucceeded,
    TUZO_TASK_OUTCOME_FAILED = NPTaskFailed
};

/* The caller owns any ARC payload, independently of the task cache. */
int __tuzo_task_observe(NPTask *task, int consume, void **payload);

/* Neither cancellation status writes the payload slot. */
enum { TUZO_TASK_WAIT_CANCELLED = -1, TUZO_TASK_WAIT_CHILD_CANCELLED_IN_CLEANUP = -2 };
int __tuzo_task_observe_direct_interruptible(NPTask *task, void **payload);
int __tuzo_task_observe_shared_interruptible(NPTask *task, void **payload);
/* A delivered wait returns 0; target failure still uses checked EH. */
int __tuzo_task_await_interruptible(NPTask *task, int consume, void **payload);

void tuzo_task_request_cancel(NPTask *task);
/* A true result requires the caller to take the cancellation cleanup exit. */
int __tuzo_task_accept_cancel(void);
int __tuzo_task_accept_cleanup_cancel(void);
void __tuzo_task_enter_cancel_cleanup(void);
void __tuzo_task_leave_cancel_cleanup(void);
void __tuzo_task_record_cancel_cleanup_exception(void);

/* Free a finished task's frame and the task object. NULL is a no-op.
 * An unfinished (or still queued) task is ignored on purpose: its frame may
 * still be in use and the ready queue still links through it, so join/await
 * it first — freeing early would be worse than a leak. */
void tuzo_task_dispose(NPTask *task);

/* Live task objects (leak instrument): a body that awaits N fresh tasks comes
 * back to its entry count. Not a scheduling API — diagnostics only. */
size_t tuzo_task_live_count(void);

/* Event-source hook: re-enqueue a suspended task (interrupt / DMA callback /
 * I/O completion on the host). No-op for tasks that are finished or already
 * queued. */
void tuzo_task_mark_ready(NPTask *task);

/* Pump: run every ready task until it suspends or finishes, until the queue
 * drains, then return. The bare-metal drive pattern is a main loop of
 * `tuzo_sched_run()` + a WFI / event wait — the pump is never invoked
 * implicitly in freestanding mode. */
void tuzo_sched_run(void);

/* The task currently executing inside tuzo_sched_run (NULL at top level).
 * Used by tuzo_task_await for self-await detection and by stage-D desugar
 * for in-task suspension. */
NPTask *tuzo_task_current(void);

// ─── Timer scheduling layer (Foundation/NPTimer) ────────────────────────────
/* Deadlined callbacks beside the ready queue. Same mechanism-only discipline
 * as the task layer: a sorted intrusive singly-linked list, no locks, no
 * libc. The time source is INJECTED — hosted runtime.c installs a monotonic
 * millisecond clock by default; freestanding installs none, and until the
 * user provides one no timer ever comes due (the bare-metal owner owns the
 * tick source exactly like they own the pump loop). */

typedef struct tuzo_timer_s *tuzo_timer;

/* Fire callback. Runs inside tuzo_sched_poll / tuzo_sched_run — re-arming
 * (add) and cancelling timers from inside is safe; cancelling the timer
 * that is currently firing is a no-op (it is already detached). */
typedef void (*tuzo_timer_fn)(void *user);

/* Install the monotonic millisecond clock. NULL restores the platform
 * default (hosted: the built-in monotonic clock; freestanding: none). */
void tuzo_sched_set_clock(uint64_t (*fn)(void));

/* Schedule a callback `delay_ms` from now. `period_ms` 0 = one-shot; nonzero
 * = repeating, re-armed on its original cadence (missed beats coalesce to a
 * single late fire, the schedule never drifts — ObjC NSTimer's model). The
 * returned handle stays queryable (tuzo_sched_timer_valid) after it fires or
 * is cancelled: a one-shot reads invalid once fired, matching -[NSTimer
 * isValid]. */
tuzo_timer tuzo_sched_add_timer(uint64_t delay_ms, uint64_t period_ms,
                                tuzo_timer_fn fn, void *user);

/* Remove a scheduled timer. Idempotent; the handle stays queryable. */
void tuzo_sched_cancel_timer(tuzo_timer timer);

/* 1 while the timer is scheduled (or just now firing), 0 once fired
 * (one-shot) or cancelled. NULL reads 0. */
int tuzo_sched_timer_valid(tuzo_timer timer);

/* Fire every due timer once, then return — non-blocking. Repeating timers
 * re-arm; callbacks may enqueue tasks (they run on the next pump). */
void tuzo_sched_poll(void);

/* 1 while either the ready queue or the timer registry is non-empty — the
 * run-loop exit condition. */
int tuzo_sched_has_work(void);

/* HOSTED ONLY (defined in runtime.c, absent from runtime_freestanding.c):
 * block, sleeping between timers, until the registry and the ready queue
 * both drain — `[[NSRunLoop mainRunLoop] run]` with ObjC's run-forever shape
 * minus the modes: Tuzo has one queue, no run-loop modes. On freestanding
 * the caller owns the wait; the pattern is the plan's
 * `while (1) { tuzo_sched_run(); <WFI>; }`. */
void tuzo_sched_run_loop(void);

// ─── Internal API (for runtime implementation) ───────────────────────────────────

void np_class_register(np_class_t *cls);
np_class_t *np_class_create(const char *name, np_class_t *superclass, size_t instance_size);
void np_class_set_vtable(np_class_t *cls, np_vtable_t *vtable);
np_vtable_t *np_vtable_alloc(int method_count);
void np_vtable_set_method(np_vtable_t *vt, int index, void (*method)(void));
np_object_t *np_object_alloc(np_class_t *cls);
void np_object_dealloc(np_object_t *obj);

// ─── Logging (like NSLog / NSObjCRuntime.h) ───────────────────────────────────

void NPLog(NPString *format, ...);
#ifndef __TUZO_FREESTANDING
void __NPLogv(NPString *format, va_list args);
#endif

// ─── Standard I/O (Tuzo standard streams) ───────────────────────────────────
//
// NPPrintf/NPPrintln write to stdout; NPLog keeps writing to stderr. NPScanf
// reads from stdin with scanf semantics and returns the number of assigned
// inputs (EOF on end of input). Tuzo source uses checked brace fields in
// NPPrintln literal formats and printf conversions in NPPrintf. The C ABI
// remains variadic and uses libc format conversions.
//
// C23 `%b`/`%B` are the one exception: libc support is uneven (glibc 2.35+,
// not macOS), so codegen lowers those to `%s` plus tuzo_np_bin(), which
// formats the binary digits and applies the conversion's flags/width/precision
// itself. flags: 1 = `#`, 2 = `-`, 4 = `0`; precision < 0 means omitted.
void NPPrintf(NPString *format, ...);
void NPPrintln(NPString *format, ...);
int NPScanf(NPString *format, ...);
void __tuzo_NPPrintfBytes(const char *format, ...);
void __tuzo_NPPrintlnBytes(const char *format, ...);
int __tuzo_NPScanfBytes(const char *format, ...);
const char *tuzo_np_bin(unsigned long long value, int width, int precision,
                        int flags, int upper);

// ─── Block runtime (Clang Blocks ABI) ─────────────────────────────────────────
/* HOSTED: provided by the platform's Blocks runtime (macOS libSystem; Linux
 * needs -fblocks + -lBlocksRuntime). FREESTANDING (-ffreestanding): no block
 * runtime is bundled — block literals reference __NSConcreteStackBlock and
 * _Block_copy/_Block_release. On real bare metal either link a Blocks runtime
 * port or use `-backend ptuzoble|gcc` (blocks lower to plain C functions with
 * no ABI symbols). */

void *_Block_copy(const void *aBlock);
void _Block_release(const void *aBlock);

// ─── Weak reference API ─────────────────────────────────────────────────────────

void tuzo_weakRegister(NPObject **weak_loc, NPObject *target);
void tuzo_weakUnregister(NPObject **weak_loc);
void tuzo_weakClearAll(NPObject *target);

#ifdef __BLOCKS__
typedef NPObject **(^tuzo_weak_byref_accessor)(void);

// CGBlocks.cpp::emitByrefStructureInit: the runtime invokes move/destroy on promotion/disposal.
typedef struct tuzo_weak_byref_cell {
    void *isa;
    struct tuzo_weak_byref_cell *forwarding;
    int flags;
    int size;
    void (*move)(void *, void *);
    void (*destroy)(void *);
    NPObject *value;
} tuzo_weak_byref_cell;

typedef struct tuzo_weak_byref_block {
    void *isa;
    int flags;
    int reserved;
    NPObject **(*invoke)(struct tuzo_weak_byref_block *);
    const struct tuzo_weak_byref_descriptor *descriptor;
    tuzo_weak_byref_cell *cell;
} tuzo_weak_byref_block;

extern void *_NSConcreteStackBlock[];
void _Block_object_assign(void *, const void *, const int);
void _Block_object_dispose(const void *, const int);

static inline void tuzo_weak_byref_destroy(void *ptr) {
    tuzo_weak_byref_cell *cell = (tuzo_weak_byref_cell *)ptr;
    tuzo_weakUnregister(&cell->value);
}

static inline void tuzo_weak_byref_move(void *to, void *from) {
    tuzo_weak_byref_cell *dst = (tuzo_weak_byref_cell *)to;
    tuzo_weak_byref_cell *src = (tuzo_weak_byref_cell *)from;
    dst->value = src->value;
    tuzo_weak_byref_destroy(src);
    src->value = NULL;
    tuzo_weakRegister(&dst->value, dst->value);
}

static inline void tuzo_weak_byref_scope_exit(tuzo_weak_byref_cell *cell) {
    tuzo_weak_byref_destroy(cell);
    _Block_object_dispose(cell, 8);
}

static inline NPObject **tuzo_weak_byref_address(tuzo_weak_byref_block *block) {
    return &block->cell->forwarding->value;
}

// CGBlocks.cpp::GenerateCopyHelperFunction: the carrier captures a byref cell, not its value.
static inline void tuzo_weak_byref_copy_block(void *to, const void *from) {
    tuzo_weak_byref_block *dst = (tuzo_weak_byref_block *)to;
    const tuzo_weak_byref_block *src = (const tuzo_weak_byref_block *)from;
    _Block_object_assign(&dst->cell, src->cell, 8);
}

static inline void tuzo_weak_byref_dispose_block(const void *ptr) {
    const tuzo_weak_byref_block *block = (const tuzo_weak_byref_block *)ptr;
    _Block_object_dispose(block->cell, 8);
}

static const struct tuzo_weak_byref_descriptor {
    unsigned long reserved;
    unsigned long size;
    void (*copy)(void *, const void *);
    void (*dispose)(const void *);
} tuzo_weak_byref_descriptor = {
    0, sizeof(tuzo_weak_byref_block), tuzo_weak_byref_copy_block, tuzo_weak_byref_dispose_block
};

static inline NPObject *tuzo_weak_byref_store(tuzo_weak_byref_accessor accessor, NPObject *value) {
    NPObject **slot = accessor();
    tuzo_weakUnregister(slot);
    *slot = value;
    tuzo_weakRegister(slot, value);
    return value;
}
#endif

// ─── String literals ──────────────────────────────────────────────────────────

NPObject *tuzo_stringFromCstr(const char *cstr);
void tuzo_weakAutoCleanup(void *ptr);

// ─── @synchronized monitors ──────────────────────────────────────────────────
//
// Per-object lock table keyed by object address (FNV-1a into a fixed bucket
// array). `tuzo_syncLock` spins until the bucket's atomic flag is acquired and
// returns the bucket index to hand to `tuzo_syncUnlock`; the generated code
// holds it in a `long` whose cleanup attribute releases the lock on every
// scope exit (return/break/continue included — `longjmp` past the scope is
// the one exit the attribute cannot see, so the checker warns on `@throw`
// escaping a `@synchronized` block). Buckets are global (not per-object
// allocations): correctness degrades to lock coarsening — two distinct
// objects hashing to the same bucket serialize — never to missed mutual
// exclusion. Freestanding builds keep the API (single-core: lock/unlock are
// no-ops) so transpiled code compiles unchanged.

long tuzo_syncLock(void *object);
void tuzo_syncUnlock(long bucket);
void tuzo_syncAutoCleanup(void *ptr);   // cleanup attr: long* → unlock

// ─── Threads / mutexes / condition variables (hosted only) ──────────────────
//
// 真实线程层（NPThread/NPCondition/NPOperationQueue 的地基）。双后端：
// Win32（CRITICAL_SECTION + CONDITION_VARIABLE + _beginthreadex）与 POSIX
// pthread。原语一律堆上不透明结构——平台头文件（windows.h/pthread.h）只在
// runtime.c 里展开，不进生成代码的翻译单元。
//
// 引用计数与此配套改为原子操作（见 tuzo_retain/tuzo_release）：多线程共享
// 对象是安全前提。仍不原子的：weak 表与 autorelease 池栈（后者本就是
// __thread 每线程一份；weak 表的跨线程竞争按"单写者"约定，跨线程弱引用
// 请用锁保护——与 ObjC 不同，这里诚实写明而不是假装原子）。
// freestanding 下整节不编译（裸机单核，无并发执行体）。
#ifndef __TUZO_FREESTANDING

typedef struct tuzo_thread tuzo_thread_t;
// 0 = 成功，非 0 = 创建失败；句柄堆分配，join/detach 后由运行期释放。
int tuzo_thread_spawn(void *(*fn)(void *), void *arg, tuzo_thread_t **out);
// 等待线程结束（取回 fn 的返回值），随后释放句柄。线程不可 join 两次。
int tuzo_thread_join(tuzo_thread_t *t, void **ret_out);
// 分离：线程自行回收，句柄立即释放，之后不可 join。
int tuzo_thread_detach(tuzo_thread_t *t);

typedef struct tuzo_mutex tuzo_mutex_t;
tuzo_mutex_t *tuzo_mutex_create(void);
void tuzo_mutex_destroy(tuzo_mutex_t *m);
void tuzo_mutex_lock(tuzo_mutex_t *m);
void tuzo_mutex_unlock(tuzo_mutex_t *m);
// 1 = 获取成功；0 = 已被持有（不阻塞）。
int tuzo_mutex_trylock(tuzo_mutex_t *m);

typedef struct tuzo_cond tuzo_cond_t;
tuzo_cond_t *tuzo_cond_create(void);
void tuzo_cond_destroy(tuzo_cond_t *c);
// 必须持有 m 才能等待；返回时重新持有 m（平台语义一致）。
void tuzo_cond_wait(tuzo_cond_t *c, tuzo_mutex_t *m);
void tuzo_cond_signal(tuzo_cond_t *c);
void tuzo_cond_broadcast(tuzo_cond_t *c);

#endif /* !__TUZO_FREESTANDING */

// ─── helpers ──────────────────────────────────────────────────────────────────

#define NP_OBJECT_ISA(obj)        (((np_object_t *)(obj))->isa)
#define NP_CLASS_NAME(cls)        ((cls)->name)
#define NP_CLASS_SUPER(cls)       ((cls)->superclass)
#define NP_VTABLE_LOOKUP(obj, idx)  ((obj)->isa->vtable->methods[(idx)])

#endif /* TUZO_OBJECT_H */
