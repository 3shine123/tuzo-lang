// tuzo/runtime_freestanding.c — Freestanding runtime for bare-metal Tuzo.
//
// Provides EVERYTHING the transpiled code needs on bare metal.
// Just link this file alongside the transpiled Tuzo code — no hand-written
// globals, no runtime boilerplate.  The user only needs to provide the
// freestanding header set (stdint.h, stddef.h, stdbool.h).  memcpy and
// memset have weak fallbacks below (the compiler may emit calls to them
// under -ffreestanding; a kernel's own strong definitions win the link).
//
// NOT bundled here: the Clang Blocks runtime.  Block literals reference
// __NSConcreteStackBlock and _Block_copy/_Block_release — on real bare metal,
// either port a Blocks runtime or use `-backend ptuzoble|gcc` (blocks expand
// to plain C functions with no ABI symbols).
//
// Compile with -D__TUZO_FREESTANDING -I<tuzoc>/include.
// On the host (for testing), compile with -U__TUZO_FREESTANDING
// (uses system setjmp/longjmp, __thread globals).

#include <tuzo/runtime.h>
#include <stddef.h>
#include <stdint.h>

// ─── Runtime globals (referenced by transpiled code) ─────────────────────────

NPClass TUZO_CLASS_$_tuzo_root;

#ifdef __TUZO_FREESTANDING
jmp_buf __tuzo_exception_buf;
tuzo_id_t      __tuzo_exception_value;
#else
__thread jmp_buf __tuzo_exception_buf;
__thread tuzo_id_t      __tuzo_exception_value;
#endif

// ─── memcpy (used by @try/@catch jmp_buf save/restore) ──────────────────────

#undef memcpy
__attribute__((weak)) void *memcpy(void *dst, const void *src, size_t n) {
    unsigned char *d = dst;
    const unsigned char *s = src;
    while (n--) *d++ = *s++;
    return dst;
}

// ─── memset (used by tuzo_alloc zeroing; the compiler may emit it too) ───────

#undef memset
__attribute__((weak)) void *memset(void *s, int c, size_t n) {
    unsigned char *d = s;
    while (n--) *d++ = (unsigned char)c;
    return s;
}

// ─── Bump allocator ──────────────────────────────────────────────────────────

#ifndef TUZO_HEAP_SIZE
#define TUZO_HEAP_SIZE 16384
#endif

/* max_align_t (C11, <stddef.h>) — the heap and every allocation must satisfy
 * the strictest fundamental alignment (pointers, double, long double on some
 * targets); a plain char array only guarantees alignment 1. */
static _Alignas(max_align_t) unsigned char tuzo_heap[TUZO_HEAP_SIZE];
static size_t tuzo_heap_off = 0;

void *tuzo_malloc(size_t size) {
    size_t align = _Alignof(max_align_t);
    size = (size + align - 1) & ~(align - 1);
    if (tuzo_heap_off + size > TUZO_HEAP_SIZE) return NULL;
    void *p = &tuzo_heap[tuzo_heap_off];
    tuzo_heap_off += size;
    memset(p, 0, size);   /* contract (runtime.h): tuzo_malloc returns zeroed memory */
    return p;
}

void tuzo_free(void *ptr) {
    (void)ptr; /* bump allocator: never reuses memory */
}

// ─── Protocol conformance (D5.2) ─────────────────────────────────────────────
// Same metadata-based algorithm as the hosted runtime (include/tuzo/runtime.c):
// proto identity/name match, or a required-method subset check through the
// protocol graph, then the superclass chain. Bare-metal targets do not
// necessarily provide strcmp, and equality is all this needs.

static int tuzo_name_eq(const char *a, const char *b) {
    if (!a || !b) return a == b;
    while (*a && *a == *b) { a++; b++; }
    return *a == *b;
}

static int proto_covers(const struct NPProtocol *p, const struct NPProtocol *target);

static int proto_requires(const struct NPProtocol *p, const char *sel) {
    for (int i = 0; i < p->required_count; i++) {
        if (tuzo_name_eq(p->required_methods[i].name, sel)) return 1;
    }
    for (int i = 0; i < p->parent_count; i++) {
        if (p->parents[i] && proto_requires(p->parents[i], sel)) return 1;
    }
    return 0;
}

static int proto_covers(const struct NPProtocol *p, const struct NPProtocol *target) {
    if (!p || !target) return 0;
    if (p == target) return 1;
    if (tuzo_name_eq(p->name, target->name)) return 1;
    /* structural: p requires everything target requires (with parents) */
    for (int i = 0; i < target->required_count; i++) {
        if (!proto_requires(p, target->required_methods[i].name)) return 0;
    }
    return 1;
}

static int class_conforms(const NPClass *cls, const struct NPProtocol *proto, int depth) {
    if (!cls || !proto || depth > 32) return 0;
    for (int i = 0; i < cls->protocol_count; i++) {
        if (cls->protocols[i] && proto_covers(cls->protocols[i], proto)) return 1;
    }
    /* walk the superclass chain — conformance is inherited */
    return cls->superclass ? class_conforms(cls->superclass, proto, depth + 1) : 0;
}

int tuzo_class_conformsToProtocol(NPClass *cls, struct NPProtocol *proto) {
    return class_conforms(cls, proto, 0);
}

void tuzo_register_category_protocols(NPClass *cls, struct NPProtocol **protocols, int count) {
    if (!cls || !protocols || count <= 0) return;
    int old_count = cls->protocol_count;
    int add = 0;
    for (int i = 0; i < count; i++) {
        int duplicate = 0;
        for (int j = 0; j < old_count; j++) {
            if (cls->protocols && cls->protocols[j] == protocols[i]) { duplicate = 1; break; }
        }
        if (!duplicate) add++;
    }
    if (!add) return;
    struct NPProtocol **merged = tuzo_malloc((size_t)(old_count + add) * sizeof(*merged));
    if (!merged) __builtin_trap();
    for (int i = 0; i < old_count; i++) merged[i] = cls->protocols[i];
    int n = old_count;
    for (int i = 0; i < count; i++) {
        int duplicate = 0;
        for (int j = 0; j < n; j++) if (merged[j] == protocols[i]) { duplicate = 1; break; }
        if (!duplicate) merged[n++] = protocols[i];
    }
    cls->protocols = merged;
    cls->protocol_count = n;
}

// ─── Autorelease pool ────────────────────────────────────────────────────────
// Bare-metal: single-core, no __thread.

struct tuzo_autoreleasepool {
    struct tuzo_autoreleasepool *next;
    NPObject **objects;
    int count;
    int capacity;
};

static tuzo_autoreleasepool_t *current_pool = NULL;

tuzo_autoreleasepool_t *tuzo_autoreleasepool_push(void) {
    tuzo_autoreleasepool_t *pool = tuzo_malloc(sizeof(tuzo_autoreleasepool_t));
    if (!pool) return NULL;
    pool->next = current_pool;
    pool->objects = NULL;
    pool->count = 0;
    pool->capacity = 0;
    current_pool = pool;
    return pool;
}

void tuzo_autoreleasepool_pop(tuzo_autoreleasepool_t *pool) {
    if (!pool) return;
    for (int i = 0; i < pool->count; i++) {
        tuzo_release(pool->objects[i]);
    }
    tuzo_free(pool->objects);
    current_pool = pool->next;
    tuzo_free(pool);
}

tuzo_SEL tuzo_sel_register_name(const char *name) {
    unsigned hash = 0x811C9DC5;
    for (const char *p = name; *p; p++) {
        hash ^= (unsigned char)*p;
        hash *= 0x01000193;
    }
    tuzo_SEL sel = { name, hash };
    return sel;
}

// ─── Type introspection (parity with hosted runtime.c) ──────────────────────
// Same isa-chain walk as the hosted runtime: walk obj->isa up the superclass
// chain looking for cls. Ten lines of pure C — no allocation, no libc.

int tuzo_isKindOf(NPObject *obj, NPClass *cls) {
    if (!obj || !cls) return 0;
    NPClass *isa = obj->isa;
    while (isa) {
        if (isa == cls) return 1;
        isa = isa->superclass;
    }
    return 0;
}

/* Official ObjC spelling of isKindOf: (kept as a compatible alias).
 * Same isa-chain walk. */
int tuzo_isKindOfClass(NPObject *obj, NPClass *cls) {
    return tuzo_isKindOf(obj, cls);
}

// ─── Checked-exception backend (-eh checked) ────────────────────────────────
// Flag/val follow the same dual-mode pattern as the exception globals above:
// __thread on the host (matches runtime.h declarations), plain globals in
// freestanding (single core).
#ifdef __TUZO_FREESTANDING
int  __tuzo_eh_flag;
tuzo_id_t   __tuzo_eh_val;
#else
__thread int  __tuzo_eh_flag;
__thread tuzo_id_t   __tuzo_eh_val;
#endif

void tuzo_console_write(const char *s, unsigned len);
static const char *tuzo_safe_isa_name(tuzo_id_t obj);

int __tuzo_eh_isa(NPObject *obj, NPClass *cls) {
    if (!obj || !cls) return 0;
    return tuzo_isKindOf(obj, cls) ? 1 : 0;
}

void tuzo_eh_uncaught(void) {
    const char *cls = tuzo_safe_isa_name(__tuzo_eh_val);
    tuzo_console_write("*** Terminating app due to uncaught exception of class '", 0);
    tuzo_console_write(cls, 0);
    tuzo_console_write("'\n", 0);
    __builtin_trap();
}

// ─── Async task API (same shape as hosted runtime.c) ────────────────────────
// Cooperative single-thread state machine pump; identical logic to the host,
// with tuzo_malloc/tuzo_free instead of calloc/free. No new overhead: a task
// costs one struct + its frame, same as hosted.

/* Allocator injection: NULL = tuzo_malloc/tuzo_free defaults (bump
 * allocator); tuzo_task_set_allocator swaps in a static pool on bare metal. */
static tuzo_task_alloc_fn task_alloc = NULL;
static tuzo_task_free_fn  task_free_fn = NULL;
static size_t task_live = 0;

static void ensure_default_allocator(void) {
    if (!task_alloc) task_alloc = tuzo_malloc;
    if (!task_free_fn) task_free_fn = tuzo_free;
}

void tuzo_task_set_allocator(tuzo_task_alloc_fn alloc, tuzo_task_free_fn free_fn) {
    task_alloc = alloc;
    task_free_fn = free_fn;
}

size_t tuzo_task_live_count(void) { return task_live; }

struct tuzo_task_capture {
    NPObject *object;
    struct tuzo_task_capture *next;
};

void __tuzo_task_retain_capture(NPTask *task, NPObject *object) {
    if (!object) return;
    struct tuzo_task_capture *capture = task_alloc(sizeof(*capture));
    if (!capture) __builtin_trap();
    tuzo_retain(object);
    capture->object = object;
    capture->next = task->owned_captures;
    task->owned_captures = capture;
}

static void task_release_captures(NPTask *task) {
    struct tuzo_task_capture *capture = task->owned_captures;
    task->owned_captures = NULL;
    while (capture) {
        struct tuzo_task_capture *next = capture->next;
        tuzo_release(capture->object);
        task_free_fn(capture);
        capture = next;
    }
}

/* One place frees a task (bump allocator: tuzo_free is a no-op, kept for API
 * parity), so the live counter can never drift from the injected allocator. */
static void task_destroy(NPTask *t) {
    if (!t) return;
    task_release_captures(t);
    if (t->owns_result) tuzo_release((NPObject *)t->result);
    ensure_default_allocator();
    if (t->owns_self) tuzo_release(t->self_obj);
    if (t->frame) task_free_fn(t->frame);
    task_free_fn(t);
    if (task_live) task_live--;
}

NPTask *tuzo_task_create(tuzo_task_entry_fn entry, NPObject *self_obj, size_t frame_size) {
    ensure_default_allocator();
    NPTask *t = (NPTask *)task_alloc(sizeof(NPTask));
    if (!t) return NULL;
    task_live++;
    t->state = 1;   /* state 1 = the entry's first case; 0 means "not started" */
    t->finished = 0;
    t->failed = 0;  /* §9 try-await channel: garbage here makes every await
                       look failed */
    t->entry = entry;
    t->self_obj = self_obj;
    t->owns_self = 0;
    t->frame = frame_size ? task_alloc(frame_size) : NULL;
    t->result = NULL;
    t->owns_result = 0;
    t->owned_captures = NULL;
    t->parent = NULL;
    t->qnext = NULL;
    t->coro = NULL;  /* stackful scheduler is hosted-only; M2 drives here */
    t->queued = 0;  /* scheduler idempotency flag reads this before enqueue */
    return t;
}

NPTask *tuzo_task_create_owned_receiver(tuzo_task_entry_fn entry, NPObject *self_obj, size_t frame_size) {
    NPTask *task = tuzo_task_create(entry, self_obj, frame_size);
    if (task && self_obj) {
        tuzo_retain(self_obj);
        task->owns_self = 1;
    }
    return task;
}

int tuzo_task_resume(NPTask *task) {
    if (!task || task->finished) return 1;
    if (task->entry) {
        if (task->entry(task) != 0) {
            task->finished = 1;
        }
    } else {
        task->finished = 1;
    }
    if (task->finished) task_release_captures(task);
    return task->finished ? 1 : 0;
}

void tuzo_task_finish(NPTask *task) {
    if (task) task->finished = 1;
}

void tuzo_task_set_object_result(NPTask *task, NPObject *result) {
    tuzo_retain(result);
    if (task->owns_result) tuzo_release((NPObject *)task->result);
    task->result = result;
    task->owns_result = 1;
}

static void *task_result_for_caller(NPTask *task) {
    if (task->owns_result && task->result) {
        NPObject *result = (NPObject *)task->result;
        tuzo_retain(result);
        return tuzo_autorelease(result);
    }
    return task->result;
}

/* Failure channel (same contract as runtime.c): the error value rides
 * `result`, `failed` re-arms the awaiting side's checked-EH flag, and the
 * task owns one reference until task_destroy (the throw's in-flight
 * autorelease dies with the throwing task's pool). */
void tuzo_task_fail(NPTask *task, NPObject *err) {
    if (!task) return;
    tuzo_task_set_object_result(task, err);
    task->failed = 1;
    task->finished = 1;
}

void *tuzo_task_join(NPTask *task) {
    if (!task) return NULL;
    while (!task->finished) {
        (void)tuzo_task_resume(task);
    }
    void *result = task_result_for_caller(task);
    task_destroy(task);
    return result;
}

void tuzo_task_dispose(NPTask *task) {
    /* A task still linked in the ready queue keeps its memory: the queue walks
     * `qnext` and would step into a freed object. Join/await it first. */
    if (!task || !task->finished || task->queued) return;
    task_destroy(task);
}

// ─── NPTask scheduling layer (doc/async_nptask_plan.md, stage C) ────────────
// Same shape as the hosted runtime.c. Zero libc dependencies: the allocator
// injection above defaults to tuzo_malloc/tuzo_free (bump allocator), so the
// pump works on bare metal — the main loop owns it:
// `while (1) { tuzo_sched_run(); __WFI(); }`

enum { TASK_READY = 0, TASK_QUEUED = 1, TASK_DONE = 2 };

static NPTask *sched_head = NULL;
static NPTask *sched_tail = NULL;
static NPTask *sched_current = NULL;

NPTask *tuzo_task_current(void) { return sched_current; }

static void sched_enqueue(NPTask *t) {
    t->qnext = NULL;
    if (sched_tail) sched_tail->qnext = t;
    else sched_head = t;
    sched_tail = t;
    t->queued = 1;
}

int tuzo_task_start(NPTask *task) {
    if (!task || task->finished) return task != NULL;
    if (task->queued) return 1;                 /* idempotent */
    sched_enqueue(task);
    return 1;
}

NPTask *tuzo_task_spawn(NPTask *task) {
    if (!task) return NULL;
    /* Identity only: cancellation propagation is a later spec (rule 4). */
    task->parent = sched_current;
    (void)tuzo_task_start(task);
    return task;
}

void tuzo_task_mark_ready(NPTask *task) {
    (void)tuzo_task_start(task);
}

// ─── Timer scheduling layer (Foundation/NPTimer) ─────────────────────────────
// Same registry shape as the hosted runtime.c, with two bare-metal forks:
// NO default clock — until tuzo_sched_set_clock installs a tick source no
// timer ever comes due (poll is a no-op), and NO tuzo_sched_run_loop — the
// main loop owns the wait (`while (1) { tuzo_sched_run(); __WFI(); }`).

static uint64_t (*timer_clock)(void) = NULL;

void tuzo_sched_set_clock(uint64_t (*fn)(void)) {
    timer_clock = fn;   /* NULL = no time source; freestanding has no default */
}

struct tuzo_timer_s {
    uint64_t deadline;              /* absolute ms in the clock's domain */
    uint64_t period;                /* 0 = one-shot */
    tuzo_timer_fn fn;
    void *user;
    int valid;
    struct tuzo_timer_s *next;
};

static struct tuzo_timer_s *timer_head = NULL;

static void timer_insert(struct tuzo_timer_s *t) {
    struct tuzo_timer_s **link = &timer_head;
    while (*link && (*link)->deadline <= t->deadline) link = &(*link)->next;
    t->next = *link;
    *link = t;
    t->valid = 1;
}

tuzo_timer tuzo_sched_add_timer(uint64_t delay_ms, uint64_t period_ms,
                                tuzo_timer_fn fn, void *user) {
    if (!fn) return NULL;
    struct tuzo_timer_s *t = tuzo_malloc(sizeof(*t));
    if (!t) return NULL;
    t->deadline = timer_clock() + delay_ms;
    t->period = period_ms;
    t->fn = fn;
    t->user = user;
    t->next = NULL;
    timer_insert(t);
    return t;
}

void tuzo_sched_cancel_timer(tuzo_timer timer) {
    if (!timer) return;
    timer->period = 0;
    if (!timer->valid) return;
    struct tuzo_timer_s **link = &timer_head;
    while (*link && *link != timer) link = &(*link)->next;
    if (*link) {
        *link = timer->next;
        timer->next = NULL;
    }
    timer->valid = 0;   /* the node outlives the schedule: isValid stays answerable */
}

int tuzo_sched_timer_valid(tuzo_timer timer) {
    return timer ? timer->valid : 0;
}

void tuzo_sched_poll(void) {
    if (!timer_clock) return;
    uint64_t now = timer_clock();
    while (timer_head && timer_head->deadline <= now) {
        struct tuzo_timer_s *t = timer_head;
        timer_head = t->next;
        t->next = NULL;
        t->valid = 0;
        t->fn(t->user);
        if (t->period) {
            uint64_t now2 = timer_clock();
            do { t->deadline += t->period; } while (t->deadline <= now2);
            timer_insert(t);
        }
    }
}

int tuzo_sched_has_work(void) {
    return sched_head != NULL || timer_head != NULL;
}

void tuzo_sched_run(void) {
    /* due timers first: a timer callback may enqueue tasks, and the queue
     * below is what carries them; timers added during that queue run wait
     * for the next pump */
    tuzo_sched_poll();
    while (sched_head) {
        NPTask *t = sched_head;
        sched_head = t->qnext;
        if (!sched_head) sched_tail = NULL;
        t->queued = 0;
        if (t->finished) continue;
        sched_current = t;
        (void)tuzo_task_resume(t);
        sched_current = NULL;
        /* finished tasks are dropped (frame/task freed by stage-D desugar at
         * the join point; legacy join still owns its own lifetime) */
    }
}

void *tuzo_task_await(NPTask *task) {
    if (!task) return NULL;
    if (task == sched_current) {
        /* self-await cycle: fatal (single thread, no one to make progress) */
        tuzo_console_write("fatal: task awaits itself\n", 0);
        __builtin_trap();
    }
    (void)tuzo_task_start(task);
    /* Blocking drive, top-level or in-task alike (M2 synchronous-drive
     * model): an in-task await on an independent nested task drives it
     * inline; direct self-await is checked above. */
    while (!task->finished) {
        if (sched_head) { tuzo_sched_run(); continue; }
        (void)tuzo_task_resume(task);
    }
    if (task->failed) {
        __tuzo_eh_flag = 1;
        __tuzo_eh_val = (tuzo_id_t)task->result;
        /* @throw's ownership contract, re-applied in the waiting context. */
        if (__tuzo_eh_val) {
            tuzo_retain(__tuzo_eh_val);
            tuzo_autorelease(__tuzo_eh_val);
        }
        return NULL;
    }
    return task_result_for_caller(task);
}

void *tuzo_task_await_consume(NPTask *task) {
    void *result = tuzo_task_await(task);
    /* After the await the task is finished by definition; disposing loses
     * nothing (a failed task's error value already rode out through result). */
    tuzo_task_dispose(task);
    return result;
}

// ─── Weak reference side table (fixed-size, no allocation) ──────────────────
// Hosted runtime uses a malloc'd slot array; bare metal uses a static table
// with a fixed number of slots per target. Zero heap overhead, linear scan.
// 64 targets × 8 slots each = 4 KiB static data — tune via TUZO_WEAK_MAX.

#ifndef TUZO_WEAK_MAX_TARGETS
#define TUZO_WEAK_MAX_TARGETS 64
#endif
#define TUZO_WEAK_SLOTS_PER_TARGET 8

typedef struct {
    NPObject *object;                 /* NULL = free entry */
    NPObject **slots[TUZO_WEAK_SLOTS_PER_TARGET];
} WeakEntry;

static WeakEntry weak_table[TUZO_WEAK_MAX_TARGETS];

static WeakEntry *find_weak_entry(NPObject *target) {
    for (int i = 0; i < TUZO_WEAK_MAX_TARGETS; i++) {
        if (weak_table[i].object == target)
            return &weak_table[i];
    }
    return NULL;
}

void tuzo_weakRegister(NPObject **weak_loc, NPObject *target) {
    if (!target || !weak_loc) return;
    WeakEntry *entry = find_weak_entry(target);
    if (!entry) {
        /* first free entry; full table → silently drop (bare-metal policy) */
        for (int i = 0; i < TUZO_WEAK_MAX_TARGETS; i++) {
            if (!weak_table[i].object) { entry = &weak_table[i]; break; }
        }
        if (!entry) return;
        entry->object = target;
        for (int j = 0; j < TUZO_WEAK_SLOTS_PER_TARGET; j++) entry->slots[j] = NULL;
    }
    for (int j = 0; j < TUZO_WEAK_SLOTS_PER_TARGET; j++) {
        if (!entry->slots[j]) { entry->slots[j] = weak_loc; return; }
    }
}

void tuzo_weakUnregister(NPObject **weak_loc) {
    if (!weak_loc) return;
    for (int i = 0; i < TUZO_WEAK_MAX_TARGETS; i++) {
        WeakEntry *entry = &weak_table[i];
        for (int j = 0; j < TUZO_WEAK_SLOTS_PER_TARGET; j++) {
            if (entry->slots[j] == weak_loc) {
                entry->slots[j] = NULL;
                /* last slot gone → release the entry so its target slot is
                 * reclaimable; otherwise every once-weak target pins its
                 * entry forever and the 64-target table silently saturates */
                int empty = 1;
                for (int k = 0; k < TUZO_WEAK_SLOTS_PER_TARGET; k++) {
                    if (entry->slots[k]) { empty = 0; break; }
                }
                if (empty && entry->object) entry->object = NULL;
                return;
            }
        }
    }
}

void tuzo_weakClearAll(NPObject *target) {
    if (!target) return;
    WeakEntry *entry = find_weak_entry(target);
    if (!entry) return;
    for (int j = 0; j < TUZO_WEAK_SLOTS_PER_TARGET; j++) {
        if (entry->slots[j]) *entry->slots[j] = NULL;
        entry->slots[j] = NULL;
    }
    entry->object = NULL;
}

void tuzo_weakAutoCleanup(void *ptr) {
    tuzo_weakUnregister((NPObject **)ptr);
}

// ─── @synchronized monitors ──────────────────────────────────────────────────
// Bare metal is single-core: mutual exclusion is trivially satisfied, so the
// monitor API is a no-op pair that keeps the same signatures as the hosted
// runtime — transpiled code compiles unchanged on both runtimes. (If SMP
// arrives, replace with a spinlock over the same bucket scheme; interrupt-
// based concurrency would additionally need irq-disable around the lock.)

long tuzo_syncLock(void *object) {
    (void)object;
    return 0;
}

void tuzo_syncUnlock(long bucket) {
    (void)bucket;
}

void tuzo_syncAutoCleanup(void *ptr) {
    (void)ptr;
}

// ─── Console hook (exception diagnostics only) ──────────────────────────────
// Bare metal has no stdout/stderr: I/O is NOT a language mechanism, so the
// runtime provides no printf/NPLog. The only output is the uncaught-
// exception report from tuzo_eh_uncaught(), routed through this hook.
// Users override it with their console driver (UART/kputs-style); the weak
// no-op default links cleanly and the program simply traps silently.
//   void tuzo_console_write(const char *s, unsigned len);
// len == 0 means NUL-terminated.

__attribute__((weak)) void tuzo_console_write(const char *s, unsigned len) {
    (void)s; (void)len; /* no console: discard */
}

/* 1 when p came from the bump allocator (a real object), 0 for raw
 * pointers (C string literals cast to tuzo_id_t). Zero cost: two compares. */
static int tuzo_is_heap_object(const void *p) {
    return (const unsigned char *)p >= tuzo_heap
        && (const unsigned char *)p < tuzo_heap + TUZO_HEAP_SIZE;
}

/* Safe class name for tuzo_eh_uncaught: raw literals have no isa. */
static const char *tuzo_safe_isa_name(tuzo_id_t obj) {
    if (obj && tuzo_is_heap_object(obj) && obj->isa && obj->isa->name)
        return obj->isa->name;
    return "?";
}

// ─── Lifecycle ───────────────────────────────────────────────────────────────

/* Field defaults run root→derived (see runtime.c). */
static void tuzo_run_init_chain(NPClass *cls, NPObject *obj) {
    if (!cls) return;
    tuzo_run_init_chain(cls->superclass, obj);
    if (cls->init_instance) cls->init_instance(obj);
}

NPObject *tuzo_alloc(NPClass *cls) {
    if (!cls) return NULL;
    NPObject *obj = (NPObject *)tuzo_malloc(cls->instance_size);
    if (obj) {
        memset(obj, 0, cls->instance_size);
        obj->isa = cls;
        obj->retain_count = 1;
        tuzo_run_init_chain(cls, obj);
    }
    return obj;
}

NPObject *tuzo_init(NPObject *self) {
    return self;
}

NPObject *tuzo_retain(NPObject *obj) {
    /* Raw pointers (@"..." literals without NPString, C strings cast to tuzo_id_t)
     * live outside the bump heap: writing retain_count there faults. No-op. */
    if (!obj || !tuzo_is_heap_object(obj)) return obj;
    obj->retain_count++;
    return obj;
}

void tuzo_release(NPObject *obj) {
    if (!obj || !tuzo_is_heap_object(obj)) return;
    if (obj->retain_count > 0)
        obj->retain_count--;
    if (obj->retain_count == 0) {
        tuzo_weakClearAll(obj);
        // Call dealloc so ivar cleanup runs (e.g. NPString frees _cstr).
        // dealloc's own `[super dealloc]` calls the parent's dealloc directly
        // (not tuzo_release), so no double-free.
        if (obj->isa && obj->isa->dealloc) {
            int pending = __tuzo_eh_flag;
            tuzo_id_t exception = pending ? __tuzo_eh_val : NULL;
            // The callback must run outside the caller's checked unwind.
            if (pending) {
                __tuzo_eh_flag = 0;
                __tuzo_eh_val = NULL;
            }
            obj->isa->dealloc(obj, (tuzo_SEL){ .name = "dealloc", .hash = 0xD9929EB3 });
            if (pending) {
                if (__tuzo_eh_flag) tuzo_eh_uncaught();
                __tuzo_eh_val = exception;
                __tuzo_eh_flag = pending;
            }
        }
        tuzo_free(obj);
    }
}

NPObject *tuzo_autorelease(NPObject *obj) {
    if (!obj || !tuzo_is_heap_object(obj)) return obj;
    tuzo_autoreleasepool_t *pool = current_pool;
    if (!pool) return obj;
    if (pool->count >= pool->capacity) {
        int new_cap = pool->capacity ? pool->capacity * 2 : 16;
        NPObject **new_objs = tuzo_malloc(new_cap * sizeof(NPObject *));
        if (!new_objs) return obj;
        if (pool->objects) {
            for (int i = 0; i < pool->count; i++) new_objs[i] = pool->objects[i];
        }
        pool->objects = new_objs;
        pool->capacity = new_cap;
    }
    pool->objects[pool->count++] = obj;
    return obj;
}

// ─── Process arguments (NPProcessInfo -arguments) ───────────────────────────
// Freestanding has no process and no argument vector; the hooks exist so the
// Foundation layer links, and report an empty list.
int tuzo_argc(void) { return 0; }
const char *tuzo_argv(int index) { (void)index; return NULL; }
