/* ucontext is the stackful-async backend. On Darwin the declarations are
 * hidden unless an X/Open feature level is requested; request it before any
 * system header. The coroutine path is hosted POSIX only — bare metal keeps
 * the synchronous M2 driver in runtime_freestanding.c, and `-eh legacy`
 * builds pass -D__TUZO_ASYNC_M2 (longjmp cannot cross coroutine stacks). */
#if !defined(__TUZO_FREESTANDING) && !defined(_XOPEN_SOURCE)
#define _XOPEN_SOURCE 700
#endif

#include "tuzo/runtime.h"
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <time.h>

#if !defined(__TUZO_FREESTANDING) && !defined(__TUZO_ASYNC_M2) \
    && (defined(__APPLE__) || defined(__linux__))
#include <ucontext.h>
#define TUZO_STACKFUL_ASYNC 1
#endif

// ─── TUZO_CLASS_$_tuzo_root (defined weak; codegen's tuzo_metaInit fills it) ──

__attribute__((weak)) NPClass TUZO_CLASS_$_tuzo_root;

// ─── Protocol conformance (D5.2) ─────────────────────────────────────────────

/* Does `set` of protocol `p` (recursively including parents) require every
   required method that `target` requires? Name comparison only, colon-stripped
   (the selector symbol convention). */
static int proto_covers(const struct NPProtocol *p, const struct NPProtocol *target);

static int proto_requires(const struct NPProtocol *p, const char *sel) {
    for (int i = 0; i < p->required_count; i++) {
        if (strcmp(p->required_methods[i].name, sel) == 0) return 1;
    }
    for (int i = 0; i < p->parent_count; i++) {
        if (p->parents[i] && proto_requires(p->parents[i], sel)) return 1;
    }
    return 0;
}

static int proto_covers(const struct NPProtocol *p, const struct NPProtocol *target) {
    if (!p || !target) return 0;
    if (p == target) return 1;
    if (p->name && target->name && strcmp(p->name, target->name) == 0) return 1;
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
    struct NPProtocol **merged = malloc((size_t)(old_count + add) * sizeof(*merged));
    if (!merged) abort();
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

// ─── Exception globals ────────────────────────────────────────────────────────

#ifdef __TUZO_FREESTANDING
jmp_buf __tuzo_exception_buf;
tuzo_id_t      __tuzo_exception_value;
#else
__thread jmp_buf __tuzo_exception_buf;
__thread tuzo_id_t     __tuzo_exception_value;
#endif

// ─── Checked-exception (Swift-scheme) error flag ──────────────────────────────

#ifdef __TUZO_FREESTANDING
int __tuzo_eh_flag;
tuzo_id_t   __tuzo_eh_val;
#else
__thread int __tuzo_eh_flag;
__thread tuzo_id_t   __tuzo_eh_val;
#endif

#ifdef __TUZO_FREESTANDING
static const char *eh_origin;
#else
static __thread const char *eh_origin;
#endif

const char *__tuzo_eh_get_origin(void) {
    return __tuzo_eh_flag ? eh_origin : NULL;
}

void __tuzo_eh_set_origin(const char *origin) {
    eh_origin = origin;
}

int __tuzo_eh_isa(NPObject *obj, NPClass *cls) {
    if (!obj || !cls) return 0;
    return tuzo_isKindOf(obj, cls) ? 1 : 0;
}

// Uncaught checked exception: an exception escaped `main` (flag still armed at
// the function-tail guard of main). Mirror ObjC's wording on stderr, then
// abort — the process MUST NOT exit 0 with an exception in flight.
void tuzo_eh_uncaught(void) {
    const char *cls = (__tuzo_eh_val && __tuzo_eh_val->isa && __tuzo_eh_val->isa->name)
        ? __tuzo_eh_val->isa->name : "?";
    fprintf(stderr, "*** Terminating app due to uncaught exception of class '%s'\n", cls);
    abort();
}

// ─── Weak reference side table ───────────────────────────────────────────────

#include <limits.h>
#define MAX_WEAK_ENTRIES 1024
#define INITIAL_SLOT_CAPACITY 4

typedef struct {
    NPObject *object;
    NPObject ***slots;
    int count;
    int capacity;
} WeakEntry;

static WeakEntry weak_table[MAX_WEAK_ENTRIES];
static int weak_entries = 0;

#define WEAK_BUCKETS (2 * MAX_WEAK_ENTRIES)
#define WEAK_BUCKET_MASK (WEAK_BUCKETS - 1)
/* Zero marks an empty bucket; other values are dense entry indices plus one. */
static unsigned short weak_buckets[WEAK_BUCKETS];

static unsigned weak_hash(NPObject *target) {
    uintptr_t bits = (uintptr_t)target >> 3;
    bits ^= bits >> 11;
    bits ^= bits >> 22;
    return (unsigned)bits & WEAK_BUCKET_MASK;
}

static unsigned weak_bucket(NPObject *target) {
    unsigned b = weak_hash(target);
    while (weak_buckets[b] && weak_table[weak_buckets[b] - 1].object != target)
        b = (b + 1) & WEAK_BUCKET_MASK;
    return b;
}

static void weak_remove_bucket(unsigned hole) {
    unsigned b = (hole + 1) & WEAK_BUCKET_MASK;
    while (weak_buckets[b]) {
        unsigned home = weak_hash(weak_table[weak_buckets[b] - 1].object);
        /* Move entries whose probe would otherwise stop at the new hole. */
        if (((hole - home) & WEAK_BUCKET_MASK) < ((b - home) & WEAK_BUCKET_MASK)) {
            weak_buckets[hole] = weak_buckets[b];
            hole = b;
        }
        b = (b + 1) & WEAK_BUCKET_MASK;
    }
    weak_buckets[hole] = 0;
}

#define WEAK_REVERSE_TARGET_THRESHOLD 64

typedef struct {
    NPObject **slot;
    int entry;
    int position;
} WeakSlotIndex;

static WeakSlotIndex *weak_reverse;
static size_t weak_reverse_capacity, weak_reverse_count;
static int weak_reverse_disabled;

static size_t weak_slot_hash(NPObject **slot) {
    uintptr_t bits = (uintptr_t)slot / sizeof(*slot);
    bits ^= bits >> 16;
    bits *= (uintptr_t)0x9e3779b1u;
    bits ^= bits >> 16;
    return (size_t)bits;
}

static size_t weak_slot_bucket(NPObject **slot) {
    size_t mask = weak_reverse_capacity - 1;
    size_t b = weak_slot_hash(slot) & mask;
    while (weak_reverse[b].slot && weak_reverse[b].slot != slot)
        b = (b + 1) & mask;
    return b;
}

static void weak_reverse_drop(void) {
    free(weak_reverse);
    weak_reverse = NULL;
    weak_reverse_capacity = weak_reverse_count = 0;
}

static int weak_reverse_grow(void) {
    size_t old_capacity = weak_reverse_capacity;
    if (old_capacity > SIZE_MAX / sizeof(*weak_reverse) / 2) return 0;
    size_t capacity = old_capacity ? 2 * old_capacity : 128;
    WeakSlotIndex *old = weak_reverse;
    WeakSlotIndex *index = calloc(capacity, sizeof(*index));
    if (!index) return 0;
    weak_reverse = index;
    weak_reverse_capacity = capacity;
    for (size_t i = 0; i < old_capacity; ++i)
        if (old[i].slot) index[weak_slot_bucket(old[i].slot)] = old[i];
    free(old);
    return 1;
}

static int weak_reverse_insert(NPObject **slot, int entry, int position) {
    if (weak_reverse_count >= weak_reverse_capacity / 2 && !weak_reverse_grow()) return 0;
    size_t b = weak_slot_bucket(slot);
    if (weak_reverse[b].slot) return 0;
    weak_reverse[b] = (WeakSlotIndex){slot, entry, position};
    ++weak_reverse_count;
    return 1;
}

static void weak_reverse_build(void) {
    for (int i = 0; i < weak_entries; ++i) {
        for (int j = 0; j < weak_table[i].count; ++j) {
            if (!weak_reverse_insert(weak_table[i].slots[j], i, j)) {
                weak_reverse_drop();
                return;
            }
        }
    }
}

static void weak_reverse_remove(size_t hole) {
    size_t mask = weak_reverse_capacity - 1;
    for (size_t b = (hole + 1) & mask; weak_reverse[b].slot; b = (b + 1) & mask) {
        size_t home = weak_slot_hash(weak_reverse[b].slot) & mask;
        if (((hole - home) & mask) < ((b - home) & mask)) {
            weak_reverse[hole] = weak_reverse[b];
            hole = b;
        }
    }
    weak_reverse[hole].slot = NULL;
    --weak_reverse_count;
}

void tuzo_weakRegister(NPObject **weak_loc, NPObject *target) {
    if (!target || !weak_loc) return;
    unsigned bucket = weak_bucket(target);
    WeakEntry *entry;
    if (!weak_buckets[bucket]) {
        if (weak_entries >= MAX_WEAK_ENTRIES) goto untracked;
        entry = &weak_table[weak_entries];
        entry->slots = malloc(INITIAL_SLOT_CAPACITY * sizeof(*entry->slots));
        if (!entry->slots) goto untracked;
        entry->object = target;
        entry->count = 0;
        entry->capacity = INITIAL_SLOT_CAPACITY;
        weak_buckets[bucket] = ++weak_entries;
    } else {
        entry = &weak_table[weak_buckets[bucket] - 1];
    }
    if (entry->count >= entry->capacity) {
        size_t capacity = (size_t)entry->capacity * 2;
        if (capacity > INT_MAX || capacity > SIZE_MAX / sizeof(*entry->slots)) goto untracked;
        NPObject ***slots = realloc(entry->slots, capacity * sizeof(*slots));
        if (!slots) goto untracked;
        entry->slots = slots;
        entry->capacity = (int)capacity;
    }
    int position = entry->count++;
    entry->slots[position] = weak_loc;
    /* The dense table remains authoritative if allocation fails or slots are duplicated. */
    if (weak_reverse && !weak_reverse_insert(weak_loc, (int)(entry - weak_table), position)) {
        weak_reverse_drop();
        weak_reverse_disabled = 1;
    }
    return;

untracked:
    /* Stores publish the target before registration; an untracked slot must not dangle. */
    *weak_loc = NULL;
}

void tuzo_weakUnregister(NPObject **weak_loc) {
    if (!weak_loc) return;
    if (!weak_reverse && !weak_reverse_disabled && weak_entries >= WEAK_REVERSE_TARGET_THRESHOLD) {
        weak_reverse_build();
        weak_reverse_disabled = !weak_reverse;
    }
    if (weak_reverse) {
        size_t bucket = weak_slot_bucket(weak_loc);
        WeakSlotIndex record = weak_reverse[bucket];
        if (!record.slot) return;
        WeakEntry *entry = &weak_table[record.entry];
        int last = --entry->count;
        if (record.position != last) {
            NPObject **moved = entry->slots[last];
            entry->slots[record.position] = moved;
            weak_reverse[weak_slot_bucket(moved)].position = record.position;
        }
        weak_reverse_remove(bucket);
        return;
    }
    for (int i = 0; i < weak_entries; i++) {
        WeakEntry *entry = &weak_table[i];
        for (int j = 0; j < entry->count; j++) {
            if (entry->slots[j] == weak_loc) {
                entry->slots[j] = entry->slots[--entry->count];
                return;
            }
        }
    }
}

void tuzo_weakClearAll(NPObject *target) {
    if (!target || !weak_entries) return;
    unsigned bucket = weak_bucket(target);
    if (!weak_buckets[bucket]) return;
    unsigned index = weak_buckets[bucket] - 1;
    WeakEntry *entry = &weak_table[index];
    for (int j = 0; j < entry->count; j++) {
        NPObject **slot = entry->slots[j];
        if (weak_reverse) weak_reverse_remove(weak_slot_bucket(slot));
        *slot = NULL;
    }
    free(entry->slots);
    weak_remove_bucket(bucket);
    --weak_entries;
    if (index != (unsigned)weak_entries) {
        WeakEntry *last = &weak_table[weak_entries];
        unsigned moved = weak_bucket(last->object);
        *entry = *last;
        weak_buckets[moved] = index + 1;
        if (weak_reverse) {
            for (int j = 0; j < entry->count; ++j)
                weak_reverse[weak_slot_bucket(entry->slots[j])].entry = (int)index;
        }
    }
    if (!weak_entries) {
        if (weak_reverse) weak_reverse_drop();
        weak_reverse_disabled = 0;
    }
}

void tuzo_weakAutoCleanup(void *ptr) {
    tuzo_weakUnregister((NPObject **)ptr);
}

// ─── @synchronized monitors ──────────────────────────────────────────────────
//
// Global bucket array of spinlocks keyed by object address (see runtime.h).
// Hosted implementation: C11 atomics — `atomic_flag` test_and_set is a lock
// primitive on every platform clang targets here, no pthread dependency, no
// allocation, no table-growth ceiling. A thread that returns from
// tuzo_syncLock owns bucket[b] until the matching tuzo_syncUnlock.

#include <stdatomic.h>

#define TUZO_SYNC_BUCKETS 256

static atomic_flag tuzo_sync_flags[TUZO_SYNC_BUCKETS];

static unsigned tuzo_sync_hash(void *object) {
    unsigned long v = (unsigned long)(uintptr_t)object;
    unsigned hash = 0x811C9DC5u;
    for (unsigned i = 0; i < sizeof(void *); i++) {
        hash ^= (unsigned char)(v & 0xFFu);
        hash *= 0x01000193u;
        v >>= 8;
    }
    return hash % TUZO_SYNC_BUCKETS;
}

long tuzo_syncLock(void *object) {
    unsigned b = tuzo_sync_hash(object);
    while (atomic_flag_test_and_set_explicit(&tuzo_sync_flags[b], memory_order_acquire)) {
        // spin
    }
    return (long)b;
}

void tuzo_syncUnlock(long bucket) {
    if (bucket < 0 || bucket >= TUZO_SYNC_BUCKETS) return;
    atomic_flag_clear_explicit(&tuzo_sync_flags[bucket], memory_order_release);
}

void tuzo_syncAutoCleanup(void *ptr) {
    tuzo_syncUnlock(*(long *)ptr);
}

// ─── Selectors ───────────────────────────────────────────────────────────────

tuzo_SEL tuzo_sel_register_name(const char *name) {
    unsigned hash = 0x811C9DC5;
    for (const char *p = name; *p; p++) {
        hash ^= (unsigned char)*p;
        hash *= 0x01000193;
    }
    tuzo_SEL sel = { name, hash };
    return sel;
}

// ─── Type introspection ─────────────────────────────────────────────────────────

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

// ─── Autorelease pool ─────────────────────────────────────────────────────────

struct tuzo_autoreleasepool {
    struct tuzo_autoreleasepool *next;
    NPObject **objects;
    int count;
    int capacity;
};

static __thread tuzo_autoreleasepool_t *current_pool = NULL;

tuzo_autoreleasepool_t *tuzo_autoreleasepool_push(void) {
    tuzo_autoreleasepool_t *pool = calloc(1, sizeof(tuzo_autoreleasepool_t));
    if (!pool) return NULL;
    pool->next = current_pool;
    current_pool = pool;
    return pool;
}

void tuzo_autoreleasepool_pop(tuzo_autoreleasepool_t *pool) {
    if (!pool) return;
    for (int i = 0; i < pool->count; i++) {
        /* Clang CGStmt.cpp::EmitAttributedStmt applies this hint only to the drain call. */
#if defined(__APPLE__) && defined(__aarch64__) && defined(__clang__) && defined(__OPTIMIZE__) && defined(__has_c_attribute)
#  if __has_c_attribute(clang::always_inline)
        [[clang::always_inline]]
#  endif
#endif
        tuzo_release(pool->objects[i]);
    }
    free(pool->objects);
    current_pool = pool->next;
    free(pool);
}

// ─── Lifecycle ───────────────────────────────────────────────────────────────

/* Field defaults run root→derived so a subclass default can reference what a
 * superclass level already installed. Recursion depth is the class hierarchy
 * depth, not the object count. */
static void tuzo_run_init_chain(NPClass *cls, NPObject *obj) {
    if (!cls) return;
    tuzo_run_init_chain(cls->superclass, obj);
    if (cls->init_instance) cls->init_instance(obj);
}

NPObject *tuzo_alloc(NPClass *cls) {
    if (!cls) return NULL;
    NPObject *obj = (NPObject *)calloc(1, cls->instance_size);
    if (obj) {
        obj->isa = cls;
        obj->retain_count = 1;
        for (NPClass *ancestor = cls; ancestor; ancestor = ancestor->superclass) {
            if (ancestor->init_instance) {
                tuzo_run_init_chain(cls, obj);
                break;
            }
        }
    }
    return obj;
}

NPObject *tuzo_init(NPObject *self) {
    return self;
}

// ─── Refcount debug trace (TUZO_REFCOUNT_DEBUG) ─────────────────────────────
// Purely a debug aid: reads the env var once, then prints every retain /
// release event to stderr. Default OFF — zero behavior change when unset.
// Static language note: this is plain C control flow baked in at compile
// time; it adds no runtime dynamism to the language itself.
static int tuzo_rc_debug = -1;   // -1 = not yet resolved

static int tuzo_rc_debug_enabled(void) {
    if (tuzo_rc_debug < 0)
        tuzo_rc_debug = getenv("TUZO_REFCOUNT_DEBUG") != NULL;
    return tuzo_rc_debug;
}

static void tuzo_rc_trace(const char *op, NPObject *obj, uint32_t rc_after, const char *note) {
    const char *cls = (obj->isa && obj->isa->name) ? obj->isa->name : "?";
    if (note)
        fprintf(stderr, "[rc] %s %p %s rc=%u (%s)\n", op, (void *)obj, cls, rc_after, note);
    else
        fprintf(stderr, "[rc] %s %p %s rc=%u\n", op, (void *)obj, cls, rc_after);
}

NPObject *tuzo_retain(NPObject *obj) {
    if (!obj) return NULL;
#ifdef __TUZO_FREESTANDING
    /* 单核裸机：没有并发执行体，普通自增即可（也避免依赖原子内建）。 */
    obj->retain_count++;
#else
    /* 多线程安全：引用计数必须原子（见 runtime.h 线程层一节的说明）。 */
  #if defined(_MSC_VER)
    _InterlockedExchangeAdd((volatile long *)&obj->retain_count, 1);
  #else
    __atomic_add_fetch(&obj->retain_count, 1, __ATOMIC_RELAXED);
  #endif
#endif
    if (tuzo_rc_debug_enabled())
        tuzo_rc_trace("retain", obj, obj->retain_count, NULL);
    return obj;
}

void tuzo_release(NPObject *obj) {
    if (!obj) return;
    int freed = 0;
#ifdef __TUZO_FREESTANDING
    if (obj->retain_count > 0)
        obj->retain_count--;
    freed = (obj->retain_count == 0);
#else
  #if defined(_MSC_VER)
    /* 返回减之前的值：减到 0 的那一次负责释放。 */
    freed = (_InterlockedExchangeAdd((volatile long *)&obj->retain_count, -1) == 1);
  #else
    freed = (__atomic_sub_fetch(&obj->retain_count, 1, __ATOMIC_ACQ_REL) == 0);
    if (freed)
        __atomic_thread_fence(__ATOMIC_ACQUIRE); /* 看见其它线程在释放前的全部写入 */
  #endif
#endif
    if (tuzo_rc_debug_enabled()) {
        // Under-counting release (already at 0) is a bug worth flagging.
        const char *note = (freed && obj->isa && obj->isa->dealloc)
            ? "dealloc" : NULL;
        tuzo_rc_trace("release", obj, obj->retain_count, note);
    }
    if (freed) {
        // Zero weak references BEFORE dealloc: dealloc may free other objects
        // (strong ivars) whose memory holds a weak slot pointing back to us
        // (e.g. a child's `__weak parent`). Zeroing first avoids a use-after-free.
        tuzo_weakClearAll(obj);
        // Call dealloc so ivar cleanup runs. dealloc's `[super dealloc]` calls
        // the parent's dealloc directly (not tuzo_release), so no double-free.
        if (obj->isa && obj->isa->dealloc) {
            int pending = __tuzo_eh_flag;
            tuzo_id_t exception = pending ? __tuzo_eh_val : NULL;
#if defined(TUZO_STACKFUL_ASYNC)
            const char *origin = __tuzo_eh_get_origin();
            if (pending) eh_origin = NULL;
#endif
            // The callback must run outside the caller's checked unwind.
            if (pending) {
                __tuzo_eh_flag = 0;
                __tuzo_eh_val = NULL;
            }
            obj->isa->dealloc(obj, (tuzo_SEL){ .name = "dealloc", .hash = 0xD9929EB3 });
            if (pending) {
                if (__tuzo_eh_flag) tuzo_eh_uncaught();
                __tuzo_eh_val = exception;
#if defined(TUZO_STACKFUL_ASYNC)
                eh_origin = origin;
#endif
                __tuzo_eh_flag = pending;
            }
        }
        free(obj);
    }
}

NPObject *tuzo_autorelease(NPObject *obj) {
    if (!obj) return obj;
    tuzo_autoreleasepool_t *pool = current_pool;
    if (!pool) return obj;
    if (pool->count >= pool->capacity) {
        int capacity = pool->capacity ? pool->capacity * 2 : 16;
        NPObject **objects = realloc(pool->objects, capacity * sizeof(NPObject *));
        if (!objects) return obj;
        pool->objects = objects;
        pool->capacity = capacity;
    }
    pool->objects[pool->count++] = obj;
    return obj;
}

// ─── String literals ──────────────────────────────────────────────────────────
// tuzo_stringFromCstr is emitted by the codegen in the generated C code.
// The runtime.h declaration is used by the generated code to call it.
// When NPString is not present, @"..." falls back to a regular C string literal.

// ─── Async tasks (route map item #4) ────────────────────────────────────────

// Cooperative single-thread async: the desugared method pumps its own task
// to completion, so a task's lifetime is fully contained in the call that
// created it (milestone 1). `parent` exists for milestone 2 (task graphs
// where a suspended task resumes its awaiter).

/* Allocator injection: NULL = malloc/free defaults (tuzo_task_set_allocator
 * swaps in a static pool on bare metal). Read through function pointers so
 * the switch can happen before the first task is created. */
static tuzo_task_alloc_fn task_alloc = NULL;   /* set lazily to malloc */
static tuzo_task_free_fn  task_free_fn = NULL; /* set lazily to free */
static size_t task_live = 0;                   /* live task objects */

static void ensure_default_allocator(void) {
    if (!task_alloc) task_alloc = malloc;
    if (!task_free_fn) task_free_fn = free;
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
    if (!capture) abort();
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

/* READY → RUNNING → SUSPENDED → … → DONE, as a tiny explicit queue. Declared
 * up here because the stackful scheduler paths (resume/join/await) use them
 * before the queue helpers below. */
static NPTask *sched_head = NULL;
static NPTask *sched_tail = NULL;
static NPTask *sched_current = NULL;

// ─── Stackful async (hosted POSIX, M3) ──────────────────────────────────────
//
// Each task owns a C stack. `await` suspends the whole C call chain by
// swapping out of the task's stack, so the resumption point IS the await
// expression — the generated state machine still runs its first case to
// completion, and the later cases stay unreachable bookkeeping (the same
// state writes also feed `.tuzo.map` async_states for the debugger).
//
// The scheduler resumes tasks through `sched_home`: the ucontext saved at the
// `swapcontext` inside tuzo_task_resume. A task that awaits simply swaps back
// there; the scheduler loop then continues with the ready queue. There is no
// second "step" entry into a suspended task, which is what makes locals on the
// coroutine stack survive suspension without lifting them into the frame.
#if defined(TUZO_STACKFUL_ASYNC)

#define TUZO_TASK_STACK_BYTES (256u * 1024u)
#define TUZO_TASK_STACK_POOL 8

typedef struct tuzo_cleanup_exception {
    struct tuzo_cleanup_exception *next;
    tuzo_id_t object;
    const char *origin;
} tuzo_cleanup_exception;

static tuzo_cleanup_exception *cleanup_reports;
static tuzo_cleanup_exception *cleanup_reports_tail;

static void report_cleanup_exceptions(void) {
    tuzo_cleanup_exception *record = cleanup_reports;
    cleanup_reports = NULL;
    cleanup_reports_tail = NULL;
    while (record) {
        tuzo_cleanup_exception *next = record->next;
        tuzo_id_t object = record->object;
        const char *name = object && object->isa && object->isa->name ? object->isa->name : "?";
        fprintf(stderr, "Tuzo: exception escaped cancellation cleanup: %s%s%s\n", name,
                record->origin ? " at " : "", record->origin ? record->origin : "");
        tuzo_release(object);
        free(record);
        record = next;
    }
}

typedef struct tuzo_coro {
    ucontext_t ctx;
    void *stack;
    size_t stack_size;
    int started;         /* trampoline not entered yet */
    int cancel_requested;
    int cancelled;
    unsigned cancel_cleanup_depth;
    int child_cancelled_in_cleanup;
    tuzo_cleanup_exception *cleanup_head;
    tuzo_cleanup_exception *cleanup_tail;
    int interruptible_wait;
    size_t observation_refs;
    int dispose_pending;
    NPTask *waiting;     /* child this task is suspended on (NULL = runnable) */
    NPTask *wait_next;   /* link in that child's waiter list */
    NPTask *waiters;     /* tasks suspended on THIS task */
    int eh_flag;         /* saved checked-EH flag/value across a switch */
    tuzo_id_t eh_val;
    const char *eh_origin;
    const char *failure_origin;
    tuzo_autoreleasepool_t *pool; /* saved autorelease-pool stack top */
} tuzo_coro;

/* The scheduler's resume point for the innermost tuzo_sched_run /
 * tuzo_task_resume. Single-threaded by design (the runtime has no locks). */
static ucontext_t *sched_home = NULL;

/* One task starts at a time; avoids passing a pointer through makecontext's
 * int-typed variadic arguments. */
static NPTask *coro_starting = NULL;

static void *stack_pool[TUZO_TASK_STACK_POOL];
static int stack_pool_n = 0;

static tuzo_coro *coro_of(NPTask *t) { return (tuzo_coro *)t->coro; }

static int coro_accept_cancel(tuzo_coro *c) {
    if (!c || !c->cancel_requested || c->cancelled || c->cancel_cleanup_depth) return 0;
    c->cancelled = 1;
    return 1;
}

int __tuzo_task_accept_cancel(void) {
    return sched_current && coro_accept_cancel(coro_of(sched_current));
}

int __tuzo_task_accept_cleanup_cancel(void) {
    tuzo_coro *c = sched_current ? coro_of(sched_current) : NULL;
    if (!c || c->cancel_cleanup_depth || !c->child_cancelled_in_cleanup) return 0;
    c->child_cancelled_in_cleanup = 0;
    if (c->cancelled || __tuzo_eh_flag) return 0;
    c->cancelled = 1;
    return 1;
}

void __tuzo_task_enter_cancel_cleanup(void) {
    tuzo_coro *c = sched_current ? coro_of(sched_current) : NULL;
    if (c) ++c->cancel_cleanup_depth;
}

void __tuzo_task_leave_cancel_cleanup(void) {
    tuzo_coro *c = sched_current ? coro_of(sched_current) : NULL;
    if (c) --c->cancel_cleanup_depth;
}

void __tuzo_task_record_cancel_cleanup_exception(void) {
    tuzo_coro *c = sched_current ? coro_of(sched_current) : NULL;
    if (!c || !c->cancelled || !c->cancel_cleanup_depth || !__tuzo_eh_flag) return;
    tuzo_cleanup_exception *record = malloc(sizeof(*record));
    if (record) {
        record->next = NULL;
        record->object = tuzo_retain(__tuzo_eh_val);
        record->origin = eh_origin;
        if (c->cleanup_tail) c->cleanup_tail->next = record;
        else c->cleanup_head = record;
        c->cleanup_tail = record;
    }
    __tuzo_eh_flag = 0;
    __tuzo_eh_val = NULL;
    eh_origin = NULL;
}

static void *coro_stack_acquire(void) {
    if (stack_pool_n > 0) return stack_pool[--stack_pool_n];
    /* Coroutine stacks are host memory, not the injectable task allocator:
     * a bare-metal pool allocator must never be asked for 256 KiB stacks. */
    return malloc(TUZO_TASK_STACK_BYTES);
}

static void coro_stack_release(void *stack) {
    if (!stack) return;
    if (stack_pool_n < TUZO_TASK_STACK_POOL) stack_pool[stack_pool_n++] = stack;
    else free(stack);
}

static void coro_trampoline(void);

static int coro_init(NPTask *t) {
    if (t->coro) return 0;
    tuzo_coro *c = (tuzo_coro *)calloc(1, sizeof(*c));
    if (!c) return -1;
    c->stack_size = TUZO_TASK_STACK_BYTES;
    c->stack = coro_stack_acquire();
    if (!c->stack || getcontext(&c->ctx) != 0) {
        coro_stack_release(c->stack);
        free(c);
        return -1;
    }
    c->ctx.uc_stack.ss_sp = c->stack;
    c->ctx.uc_stack.ss_size = c->stack_size;
    c->ctx.uc_link = NULL;
    makecontext(&c->ctx, coro_trampoline, 0);
    t->coro = c;
    return 0;
}

/* Wake every task suspended on `t` and hand control back to the scheduler.
 * The entry function has returned (int protocol ignored: `finished` is the
 * single completion source; `tuzo_task_fail` may already have set it). */
static void coro_finish(NPTask *t) {
    tuzo_coro *c = coro_of(t);
    if (c && c->cleanup_head) {
        if (cleanup_reports_tail) cleanup_reports_tail->next = c->cleanup_head;
        else cleanup_reports = c->cleanup_head;
        cleanup_reports_tail = c->cleanup_tail;
        c->cleanup_head = NULL;
        c->cleanup_tail = NULL;
    }
    t->finished = 1;
    NPTask *w = c ? c->waiters : NULL;
    if (c) c->waiters = NULL;
    while (w) {
        tuzo_coro *wc = coro_of(w);
        NPTask *next = wc ? wc->wait_next : NULL;
        if (wc) {
            wc->wait_next = NULL;
            wc->waiting = NULL;
        }
        tuzo_task_start(w);
        w = next;
    }
    if (sched_home) setcontext(sched_home);
    abort(); /* a task must never run without a scheduler resume point */
}

static void coro_trampoline(void) {
    NPTask *t = coro_starting;
    coro_starting = NULL;
    if (!t) abort();
    /* Each task gets its own scope: an implicit autorelease pool keeps
     * autoreleased temporaries from escaping into (or outliving) the
     * creator's stack-bound pool. */
    tuzo_autoreleasepool_t *pool = tuzo_autoreleasepool_push();
    tuzo_coro *c = coro_of(t);
    if (!coro_accept_cancel(c) && t->entry) {
        (void)t->entry(t);
    }
    if (!t->failed && __tuzo_task_accept_cleanup_cancel()) {
        NPObject *result = t->owns_result ? (NPObject *)t->result : NULL;
        t->result = NULL;
        t->owns_result = 0;
        tuzo_release(result);
    }
    if (c->cancelled && t->owns_self) {
        NPObject *receiver = t->self_obj;
        t->self_obj = NULL;
        t->owns_self = 0;
        tuzo_release(receiver);
    }
    task_release_captures(t);
    tuzo_autoreleasepool_pop(pool);
    coro_finish(t);
}

#endif /* TUZO_STACKFUL_ASYNC */


/* One place frees a task, so the live counter can never drift from the
 * injectable allocator (bare-metal pool included). */
static void task_destroy(NPTask *t) {
    if (!t) return;
    task_release_captures(t);
    if (t->owns_result) tuzo_release((NPObject *)t->result);
    ensure_default_allocator();
#if defined(TUZO_STACKFUL_ASYNC)
    if (t->coro) {
        tuzo_coro *c = (tuzo_coro *)t->coro;
        coro_stack_release(c->stack);
        free(c);
        t->coro = NULL;
    }
#endif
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
                       look failed (ASan/scribble exposed exactly that) */
    t->entry = entry;
    t->self_obj = self_obj;
    t->owns_self = 0;
    t->frame = frame_size ? task_alloc(frame_size) : NULL;
    t->result = NULL;
    t->owns_result = 0;
    t->owned_captures = NULL;
    t->parent = NULL;
    t->qnext = NULL;
    t->coro = NULL;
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
#if defined(TUZO_STACKFUL_ASYNC)
    if (!task->coro && coro_init(task) != 0) {
        fprintf(stderr, "fatal: cannot allocate a task coroutine stack\n");
        abort();
    }
    tuzo_coro *c = coro_of(task);
    if (c->waiting) return 0; /* suspended at an await; its child wakes it */
    /* Save the scheduler's per-thread state, install the task's, and switch.
     * The task swaps back here when it suspends or finishes. */
    ucontext_t home;
    ucontext_t *previous_home = sched_home;
    sched_home = &home;
    int sched_eh_flag = __tuzo_eh_flag;
    tuzo_id_t sched_eh_val = __tuzo_eh_val;
    const char *sched_eh_origin = eh_origin;
    tuzo_autoreleasepool_t *sched_pool = current_pool;
    __tuzo_eh_flag = c->eh_flag;
    __tuzo_eh_val = c->eh_val;
    eh_origin = c->eh_origin;
    current_pool = c->pool;
    if (!c->started) {
        c->started = 1;
        coro_starting = task; /* consumed by the trampoline on first entry */
    }
    swapcontext(&home, &c->ctx);
    c->eh_flag = __tuzo_eh_flag;
    c->eh_val = __tuzo_eh_val;
    c->eh_origin = eh_origin;
    c->pool = current_pool;
    __tuzo_eh_flag = sched_eh_flag;
    __tuzo_eh_val = sched_eh_val;
    eh_origin = sched_eh_origin;
    current_pool = sched_pool;
    sched_home = previous_home;
    int finished = task->finished;
    if (!sched_current && !sched_home) report_cleanup_exceptions();
    return finished ? 1 : 0;
#else
    if (task->entry) {
        if (task->entry(task) != 0) {
            task->finished = 1;
        }
    } else {
        task->finished = 1;
    }
    if (task->finished) task_release_captures(task);
    return task->finished ? 1 : 0;
#endif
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

/* try-await error propagation (§9): mark the task failed. `result` carries
 * the error object; the awaiting `try await` site re-arms __tuzo_eh_flag
 * from `failed` (checked EH), so the failure propagates outward through the
 * ordinary EH machinery — including @finally. A PLAIN await ignores `failed`
 * and keeps returning `result` (the checker already forces `try` on failable
 * methods, so this path only exists for defense in depth).
 *
 * The task owns one reference to the error. A throw's in-flight reference is
 * an autorelease in the THROWING task's pool, which drains when that task's
 * coroutine finishes — before the waiter runs and @catch binds the value. The
 * retain here (released in task_destroy) plus the retain/autorelease handoff
 * in tuzo_task_await keeps the object alive across the task boundary. */
void tuzo_task_fail(NPTask *task, NPObject *err) {
    if (!task) return;
#if defined(TUZO_STACKFUL_ASYNC)
    tuzo_coro *c = coro_of(task);
    if (c) c->failure_origin = task == sched_current && err == __tuzo_eh_val ? __tuzo_eh_get_origin() : NULL;
#endif
    tuzo_task_set_object_result(task, err);
    task->failed = 1;
    task->finished = 1;
}

void *tuzo_task_join(NPTask *task) {
    if (!task) return NULL;
#if defined(TUZO_STACKFUL_ASYNC)
    while (!task->finished) {
        if (sched_head) {
            tuzo_sched_run();
            continue;
        }
        tuzo_coro *c = coro_of(task);
        if (c && c->waiting) {
            fprintf(stderr, "fatal: async deadlock: the awaited task is itself "
                            "waiting and nothing is runnable\n");
            abort();
        }
        (void)tuzo_task_resume(task);
    }
#else
    while (!task->finished) {
        (void)tuzo_task_resume(task);
    }
#endif
    void *result = task_result_for_caller(task);
    tuzo_task_dispose(task);
    return result;
}

void tuzo_task_dispose(NPTask *task) {
    /* A task still linked in the ready queue keeps its memory: the queue walks
     * `qnext` and would step into a freed object. Join/await it first. */
    if (!task || !task->finished || task->queued) return;
#if defined(TUZO_STACKFUL_ASYNC)
    tuzo_coro *c = coro_of(task);
    if (c && c->observation_refs) {
        c->dispose_pending = 1;
        return;
    }
#endif
    task_destroy(task);
}

// ─── NPTask scheduling layer (doc/async_nptask_plan.md, stage C) ────────────
// Lazy tasks + a cooperative ready queue. Mechanism only — the pump is never
// invoked implicitly here; hosted entry wrappers (stage D) call
// tuzo_sched_run explicitly, bare-metal main loops own their own pump.

/* READY → RUNNING → SUSPENDED → … → DONE, as a tiny explicit queue. */
enum { TASK_READY = 0, TASK_QUEUED = 1, TASK_DONE = 2 };

NPTask *tuzo_task_current(void) { return sched_current; }

/* try-await propagation helper (§9), emitted around every `try await` point by
 * the async desugar pass. The runtime's tuzo_task_await has already armed
 * __tuzo_eh_flag when the child failed; this marks the CURRENT task failed
 * with the same error so an enclosing task's await sees the failure too. The
 * flag is deliberately left armed — the EH pass's call-site guards after this
 * statement (`if (__tuzo_eh_flag) return <zero>;`) and the @finally exit
 * splices route the failure outward. When the flag is clear this is a no-op
 * (a mere suspension must not fail the task). The value passthrough around
 * this call is the `__tuzo_try_await_passthrough` macro in runtime.h. */
void __tuzo_try_await_propagate(void) {
    if (!__tuzo_eh_flag) return;
    NPTask *cur = sched_current;
    if (!cur) return; /* top-level drive: no task to mark; flag stays armed */
    cur->failed = 1;
    cur->result = (void *)__tuzo_eh_val;
}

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
#if defined(TUZO_STACKFUL_ASYNC)
    if (task->coro && coro_of(task)->waiting) return 1; /* parked at an await */
    if (!task->coro && coro_init(task) != 0) {
        fprintf(stderr, "fatal: cannot allocate a task coroutine stack\n");
        abort();
    }
#endif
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

#if defined(TUZO_STACKFUL_ASYNC)
void tuzo_task_request_cancel(NPTask *task) {
    if (!task || task->finished) return;
    if (coro_init(task) != 0) {
        fprintf(stderr, "fatal: cannot allocate a task coroutine stack\n");
        abort();
    }
    tuzo_coro *c = coro_of(task);
    c->cancel_requested = 1;
    if (c->waiting && c->interruptible_wait && !c->cancel_cleanup_depth && !c->cancelled) {
        NPTask **link = &coro_of(c->waiting)->waiters;
        while (*link != task) link = &coro_of(*link)->wait_next;
        *link = c->wait_next;
        c->wait_next = NULL;
        c->waiting = NULL;
        tuzo_task_start(task);
    }
}
#endif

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
#if defined(TUZO_STACKFUL_ASYNC)
        if (!sched_home) report_cleanup_exceptions();
#endif
        /* finished tasks are dropped (frame/task freed by stage-D desugar at
         * the join point; legacy join still owns its own lifetime) */
    }
}

static int task_wait_until_finished(NPTask *task, int interruptible) {
    NPTask *current = sched_current;
#if defined(TUZO_STACKFUL_ASYNC)
    if (interruptible && __tuzo_task_accept_cancel()) return 0;
#else
    (void)interruptible;
#endif
    if (task == current) {
        /* self-await cycle: fatal by design (no thread to make progress) */
        fprintf(stderr, "fatal: task awaits itself\n");
        abort();
    }
    (void)tuzo_task_start(task);
#if defined(TUZO_STACKFUL_ASYNC)
    if (!task->finished) {
        if (current) {
            /* True suspension: park this whole C call chain on its own stack
             * until the child finishes, then continue at this exact await
             * expression. The scheduler keeps running other ready tasks. */
            tuzo_coro *self = coro_of(current);
            tuzo_coro *child = coro_of(task);
            if (!self || !child || !sched_home) {
                fprintf(stderr, "fatal: await outside the coroutine scheduler\n");
                abort();
            }
            self->waiting = task;
            self->interruptible_wait = interruptible;
            self->wait_next = child->waiters;
            child->waiters = current;
            swapcontext(&self->ctx, sched_home);
            self->interruptible_wait = 0;
            if (interruptible && coro_accept_cancel(self)) return 0;
        } else {
            /* Top-level synchronous context: block-drive the scheduler. */
            while (!task->finished) {
                if (sched_head) {
                    tuzo_sched_run();
                    continue;
                }
                tuzo_coro *child = coro_of(task);
                if (child && child->waiting) {
                    fprintf(stderr, "fatal: async deadlock: the awaited task is "
                                    "itself waiting and nothing is runnable\n");
                    abort();
                }
                (void)tuzo_task_resume(task);
            }
        }
    }
#else
    /* Blocking drive, top-level or in-task alike (M2 synchronous-drive
     * model): cooperative single-thread — an in-task await on an independent
     * nested task can drive it to completion inline; only a cycle deadlocks,
     * and direct self-await is checked above. */
    while (!task->finished) {
        if (sched_head) { tuzo_sched_run(); continue; }
        (void)tuzo_task_resume(task);
    }
#endif
    return 1;
}

static void *task_deliver_await(NPTask *task) {
    /* try-await error propagation (§9): a failed child re-arms the checked-EH
     * flag with its error value. The awaiting site's ordinary EH call-site
     * guard then routes the failure outward (@catch / @finally / further
     * try-await frames) — exactly like a synchronous @throw, and a SUSPENDED
     * await (child merely unfinished when a segment returns) never arms it,
     * so @finally does not fire on suspension (§9.4). */
    if (task->failed) {
        __tuzo_eh_flag = 1;
        __tuzo_eh_val = (tuzo_id_t)task->result;
#if defined(TUZO_STACKFUL_ASYNC)
        tuzo_coro *c = coro_of(task);
        eh_origin = c ? c->failure_origin : NULL;
#endif
        /* Re-raise with @throw's ownership contract: the in-flight
         * reference is an autorelease in the WAITING task's pool (which
         * drains after the @catch body ran), not the finished child's. */
        if (__tuzo_eh_val) {
            tuzo_retain(__tuzo_eh_val);
            tuzo_autorelease(__tuzo_eh_val);
        }
        return NULL;
    }
    return task_result_for_caller(task);
}

void *tuzo_task_await(NPTask *task) {
    if (!task) return NULL;
    task_wait_until_finished(task, 0);
    return task_deliver_await(task);
}

void *tuzo_task_await_consume(NPTask *task) {
    void *result = tuzo_task_await(task);
    /* After the await the task is finished by definition; the failure value
     * already sits in the checked-EH slot, so disposing loses nothing. */
    tuzo_task_dispose(task);
    return result;
}

static int task_wait_for_payload(NPTask *task, int consume, int interruptible,
                                 int observe, void **payload) {
    if (!task) abort();
    if (!task_wait_until_finished(task, interruptible)) {
#if defined(TUZO_STACKFUL_ASYNC)
        if (consume) {
            if (!task->finished && (task->queued || (task->coro && coro_of(task)->started))) {
                tuzo_task_request_cancel(task);
                task_wait_until_finished(task, 0);
            }
            if (task->finished) tuzo_task_dispose(task);
            else task_destroy(task);
        }
#endif
        return TUZO_TASK_WAIT_CANCELLED;
    }
#if defined(TUZO_STACKFUL_ASYNC)
    tuzo_coro *c = coro_of(task);
    if (c && c->cancelled) {
        if (observe) {
            if (consume) tuzo_task_dispose(task);
            *payload = NULL;
            return NPTaskCancelled;
        }
        tuzo_coro *waiter = sched_current ? coro_of(sched_current) : NULL;
        if (interruptible && waiter) {
            if (consume) tuzo_task_dispose(task);
            if (waiter->cancel_cleanup_depth) {
                waiter->child_cancelled_in_cleanup = 1;
                return TUZO_TASK_WAIT_CHILD_CANCELLED_IN_CLEANUP;
            }
            waiter->cancelled = 1;
            return TUZO_TASK_WAIT_CANCELLED;
        }
    }
#endif
    if (!observe) {
        *payload = task_deliver_await(task);
        if (consume) tuzo_task_dispose(task);
        return 0;
    }
    int kind = task->failed ? TUZO_TASK_OUTCOME_FAILED : TUZO_TASK_OUTCOME_SUCCEEDED;
    void *result = task->result;
    if (task->owns_result && result) tuzo_retain((NPObject *)result);
    if (consume) tuzo_task_dispose(task);
    *payload = result;
    return kind;
}


int __tuzo_task_observe(NPTask *task, int consume, void **payload) {
    return task_wait_for_payload(task, consume, 0, 1, payload);
}

int __tuzo_task_observe_direct_interruptible(NPTask *task, void **payload) {
    return task_wait_for_payload(task, 1, 1, 1, payload);
}

static int task_wait_shared_interruptible(NPTask *task, int observe, void **payload) {
#if defined(TUZO_STACKFUL_ASYNC)
    if (__tuzo_task_accept_cancel()) return TUZO_TASK_WAIT_CANCELLED;
    if (!task) abort();
    if (coro_init(task) != 0) {
        fprintf(stderr, "fatal: cannot allocate a task coroutine stack\n");
        abort();
    }
    tuzo_coro *c = coro_of(task);
    ++c->observation_refs;
    int status = task_wait_for_payload(task, 0, 1, observe, payload);
    if (!--c->observation_refs && c->dispose_pending) task_destroy(task);
    return status;
#else
    return task_wait_for_payload(task, 0, 1, observe, payload);
#endif
}

int __tuzo_task_observe_shared_interruptible(NPTask *task, void **payload) {
    return task_wait_shared_interruptible(task, 1, payload);
}

int __tuzo_task_await_interruptible(NPTask *task, int consume, void **payload) {
    if (!task) {
#if defined(TUZO_STACKFUL_ASYNC)
        if (__tuzo_task_accept_cancel()) return TUZO_TASK_WAIT_CANCELLED;
#endif
        *payload = NULL;
        return 0;
    }
    if (consume) return task_wait_for_payload(task, 1, 1, 0, payload);
    return task_wait_shared_interruptible(task, 0, payload);
}
// ─── Timer scheduling layer (Foundation/NPTimer) ─────────────────────────────
// Deadlined callbacks beside the ready queue: a sorted intrusive singly-linked
// list, no locks, no allocation beyond the timer nodes. The clock defaults to
// the host's monotonic clock; tuzo_sched_set_clock(NULL) restores it, any
// other function replaces it (tests use a virtual clock this way).

static uint64_t (*timer_clock)(void) = NULL;

static uint64_t tuzo_host_clock_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000u + (uint64_t)ts.tv_nsec / 1000000u;
}

void tuzo_sched_set_clock(uint64_t (*fn)(void)) {
    timer_clock = fn ? fn : tuzo_host_clock_ms;
}

struct tuzo_timer_s {
    uint64_t deadline;              /* absolute ms in the clock's domain */
    uint64_t period;                /* 0 = one-shot */
    tuzo_timer_fn fn;
    void *user;
    int valid;                      /* 0 once fired (one-shot) or cancelled */
    struct tuzo_timer_s *next;
};

static struct tuzo_timer_s *timer_head = NULL;

static void timer_insert(struct tuzo_timer_s *t) {
    /* sorted by deadline; equal deadlines keep insertion order (FIFO) */
    struct tuzo_timer_s **link = &timer_head;
    while (*link && (*link)->deadline <= t->deadline) link = &(*link)->next;
    t->next = *link;
    *link = t;
    t->valid = 1;
}

tuzo_timer tuzo_sched_add_timer(uint64_t delay_ms, uint64_t period_ms,
                                tuzo_timer_fn fn, void *user) {
    if (!fn) return NULL;
    struct tuzo_timer_s *t = malloc(sizeof(*t));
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
    if (!timer_clock) return;   /* no time source: nothing is ever due */
    uint64_t now = timer_clock();
    while (timer_head && timer_head->deadline <= now) {
        /* Detach before invoking the callback, which may cancel rearming. */
        struct tuzo_timer_s *t = timer_head;
        timer_head = t->next;
        t->next = NULL;
        t->valid = 0;
        t->fn(t->user);
        if (t->period) {
            /* repeating: re-arm on the ORIGINAL cadence — missed beats
             * coalesce to the one late fire just delivered, and the schedule
             * does not drift (NSTimer's model: never burst-compensate) */
            uint64_t now2 = timer_clock();
            do { t->deadline += t->period; } while (t->deadline <= now2);
            timer_insert(t);
        }
    }
}

int tuzo_sched_has_work(void) {
    return sched_head != NULL || timer_head != NULL;
}

/* HOSTED ONLY: the NSRunLoop-run shape. Sleeps until the nearest deadline
 * (bounded so a wake-up race still re-polls promptly), pumps timers and the
 * ready queue, exits when both drain. Freestanding has no definition — the
 * bare-metal owner owns the wait. */
void tuzo_sched_run_loop(void) {
    for (;;) {
        tuzo_sched_poll();
        tuzo_sched_run();
        if (!tuzo_sched_has_work()) return;
        uint64_t now = timer_clock();
        uint64_t deadline = timer_head ? timer_head->deadline : now;
        if (deadline > now) {
            uint64_t sleep_ms = deadline - now;
            if (sleep_ms > 100u) sleep_ms = 100u;   /* new timers still get seen */
            struct timespec ts = {
                .tv_sec = (time_t)(sleep_ms / 1000u),
                .tv_nsec = (long)(sleep_ms % 1000u) * 1000000L,
            };
            nanosleep(&ts, NULL);
        }
    }
}

// ─── Logging ─────────────────────────────────────────────────────────────────

// NPLog takes a Foundation `NPString *` format. The `struct NPString` layout is
// generated by the transpiler (from NPString.htu's `@public` ivars), so runtime.c
// mirrors that layout here to reach `_cstr` without depending on the generated
// header. Keep in sync with NPString.htu (isa/retain_count base + _cstr/_length/
// _hash/_hashIsValid).
struct __tuzo_npstring_layout {
    void *isa;
    uint32_t retain_count;
    char *_cstr;
    size_t _length;
    uint32_t _hash;
    int _hashIsValid;
};

void NPLog(NPString *format, ...) {
    const char *cstr = format ? ((struct __tuzo_npstring_layout *)format)->_cstr : "";
    va_list args;
    va_start(args, format);
    vfprintf(stderr, cstr ? cstr : "", args);
    va_end(args);
    fprintf(stderr, "\n");
}

void __NPLogv(NPString *format, va_list args) {
    const char *cstr = format ? ((struct __tuzo_npstring_layout *)format)->_cstr : "";
    vfprintf(stderr, cstr ? cstr : "", args);
    fprintf(stderr, "\n");
}

// ─── Standard I/O ───────────────────────────────────────────────────────────

// C23 `%b`/`%B` for NPPrintf/NPPrintln. libc support is still uneven (glibc
// 2.35+ has it; macOS libc prints a literal "b"), so codegen lowers those
// conversions to `%s` plus a call here. All padding is done in this helper:
// flags are 1 = `#`, 2 = `-`, 4 = `0`; precision < 0 means "omitted".
//
// Buffers are per-thread scratch space, one slot per pending conversion. The
// rotating counter keeps nested print calls from sharing a slot; 64 slots are
// far beyond any single call, and each string is consumed by its printf before
// the same slot comes around again.
#define TUZO_NP_BIN_SLOTS 64
static __thread char  *tuzo_np_bin_buf[TUZO_NP_BIN_SLOTS];
static __thread size_t tuzo_np_bin_cap[TUZO_NP_BIN_SLOTS];
static __thread unsigned tuzo_np_bin_next;

const char *tuzo_np_bin(unsigned long long value, int width, int precision,
                        int flags, int upper) {
    unsigned slot = tuzo_np_bin_next++ % TUZO_NP_BIN_SLOTS;
    int left = (flags & 2) != 0;
    long long w = width;
    if (w < 0) {
        left = 1;
        w = -w;
    }

    // The `#` prefix marks a nonzero result only (C23 7.23.6.1p7).
    int alt = (flags & 1) != 0 && value != 0;

    char digits[64];
    int ndigits = 0;
    if (!(precision == 0 && value == 0)) {
        do {
            digits[ndigits++] = (char)('0' + (value & 1u));
            value >>= 1;
        } while (value != 0);
    }
    int plen = alt ? 2 : 0;
    int pcount = precision > ndigits ? precision - ndigits : 0;
    long long body = (long long)plen + pcount + ndigits;
    int zero = (flags & 4) != 0 && precision < 0;
    long long total = body < w ? w : body;
    long long pad = total - body;

    size_t need = (size_t)total + 1;
    if (need > tuzo_np_bin_cap[slot]) {
        char *grown = (char *)realloc(tuzo_np_bin_buf[slot], need);
        if (!grown) return "";
        tuzo_np_bin_buf[slot] = grown;
        tuzo_np_bin_cap[slot] = need;
    }
    char *out = tuzo_np_bin_buf[slot];
    size_t pos = 0;
    if (!left && !zero) {
        for (long long k = 0; k < pad; k++) out[pos++] = ' ';
    }
    if (alt) {
        out[pos++] = '0';
        out[pos++] = upper ? 'B' : 'b';
    }
    if (!left && zero) {
        for (long long k = 0; k < pad; k++) out[pos++] = '0';
    }
    for (int k = 0; k < pcount; k++) out[pos++] = '0';
    while (ndigits > 0) out[pos++] = digits[--ndigits];
    if (left) {
        for (long long k = 0; k < pad; k++) out[pos++] = ' ';
    }
    out[pos] = '\0';
    return out;
}

static const char *np_stdio_format(NPString *format) {
    return format ? ((struct __tuzo_npstring_layout *)format)->_cstr : NULL;
}

void NPPrintf(NPString *format, ...) {
    const char *bytes = np_stdio_format(format);
    va_list args;
    va_start(args, format);
    vfprintf(stdout, bytes ? bytes : "", args);
    va_end(args);
}

void NPPrintln(NPString *format, ...) {
    const char *bytes = np_stdio_format(format);
    va_list args;
    va_start(args, format);
    vfprintf(stdout, bytes ? bytes : "", args);
    va_end(args);
    fputc('\n', stdout);
}

int NPScanf(NPString *format, ...) {
    const char *bytes = np_stdio_format(format);
    if (!bytes) return EOF;
    va_list args;
    va_start(args, format);
    int assigned = vfscanf(stdin, bytes, args);
    va_end(args);
    return assigned;
}

void __tuzo_NPPrintfBytes(const char *format, ...) {
    va_list args;
    va_start(args, format);
    vfprintf(stdout, format, args);
    va_end(args);
}

void __tuzo_NPPrintlnBytes(const char *format, ...) {
    va_list args;
    va_start(args, format);
    vfprintf(stdout, format, args);
    va_end(args);
    fputc('\n', stdout);
}

int __tuzo_NPScanfBytes(const char *format, ...) {
    va_list args;
    va_start(args, format);
    int assigned = vfscanf(stdin, format, args);
    va_end(args);
    return assigned;
}

// ─── KVC lookup (NPPredicate support) ───────────────────────────────────────

// Walk obj's isa chain and scan each class's TUZO_KVC_$_<Class> table for
// `key`. Codegen emits the tables (see doc/nppredicate_plan.md §2); classes
// compiled without KVC emission leave the field NULL and the walk continues
// to the superclass. The getter itself is an ordinary static vtable dispatch,
// so this is table-driven lookup, never reflection.
tuzo_id_t tuzo_kvc_value(tuzo_id_t obj, const char *key) {
    if (!obj || !key) return NULL;
    // Every object (NPObject or tuzo_root) starts with the isa pointer.
    NPClass *cls = *(NPClass **)obj;
    for (int depth = 0; cls && depth < 64; cls = cls->superclass, depth++) {
        const tuzo_kvc_entry *e = cls->kvc_entries;
        if (!e) continue;
        for (; e->key; e++) {
            if (strcmp(e->key, key) == 0) {
                return e->get(obj);
            }
        }
    }
    return NULL;
}

// ─── Process arguments (NPProcessInfo -arguments) ───────────────────────────
// Read from the platform, not from `main`: tuzoc never synthesizes main, so a
// library cannot otherwise see the program's arguments. Index 0 is the program
// path, matching ObjC's NSProcessInfo.arguments.
#if defined(__APPLE__)
#include <crt_externs.h>
int tuzo_argc(void) {
    return *_NSGetArgc();
}
const char *tuzo_argv(int index) {
    int n = *_NSGetArgc();
    if (index < 0 || index >= n) return NULL;
    return (*_NSGetArgv())[index];
}
#elif defined(__linux__)
// /proc/self/cmdline holds the arguments NUL-separated. Split once into a
// cached array; absent or unreadable (no procfs) leaves argc 0.
static char  *tuzo_argv_blob = NULL;
static char **tuzo_argv_ptrs = NULL;
static int    tuzo_argc_cache = 0;

static void tuzo_argv_load(void) {
    if (tuzo_argv_blob) return;
    FILE *f = fopen("/proc/self/cmdline", "rb");
    if (!f) return;
    size_t cap = 4096, len = 0;
    char *buf = (char *)malloc(cap);
    if (!buf) { fclose(f); return; }
    for (;;) {
        if (len + 1024 > cap) {
            size_t ncap = cap * 2;
            char *nb = (char *)realloc(buf, ncap);
            if (!nb) break;
            buf = nb;
            cap = ncap;
        }
        size_t got = fread(buf + len, 1, cap - len, f);
        if (got == 0) break;
        len += got;
    }
    fclose(f);
    if (len == 0) { free(buf); return; }
    int n = 0;
    for (size_t i = 0; i < len; i++) if (buf[i] == '\0') n++;
    if (buf[len - 1] != '\0') n++;          // last entry unterminated
    if (n == 0) { free(buf); return; }
    char **ptrs = (char **)malloc(sizeof(char *) * (size_t)(n + 1));
    if (!ptrs) { free(buf); return; }
    int k = 0;
    ptrs[k++] = buf;
    for (size_t i = 0; i + 1 < len; i++) {
        if (buf[i] == '\0') ptrs[k++] = buf + i + 1;
    }
    tuzo_argv_blob = buf;
    tuzo_argv_ptrs = ptrs;
    tuzo_argc_cache = k;
}

int tuzo_argc(void) {
    tuzo_argv_load();
    return tuzo_argc_cache;
}

const char *tuzo_argv(int index) {
    tuzo_argv_load();
    if (index < 0 || index >= tuzo_argc_cache) return NULL;
    return tuzo_argv_ptrs[index];
}
#else
// Documented platform gap (see the header): no capture path is wired up here,
// so callers see an empty argument list rather than a guess.
int tuzo_argc(void) { return 0; }
const char *tuzo_argv(int index) { (void)index; return NULL; }
#endif

// ─── Threads / mutexes / condition variables (hosted only) ──────────────────
#ifndef __TUZO_FREESTANDING

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0600     /* TryEnterCriticalSection / CONDITION_VARIABLE */
#endif
#include <windows.h>
#include <process.h>
#else
#include <pthread.h>
#endif

struct tuzo_thread {
#ifdef _WIN32
    HANDLE handle;
#else
    pthread_t handle;
#endif
    void *ret;   /* fn 的返回值，join 时取走（Win32 经 trampoline 写回） */
};

#ifdef _WIN32
typedef struct {
    void *(*fn)(void *);
    void *arg;
    tuzo_thread_t *t;
} tuzo_thread_arg;

static unsigned __stdcall tuzo_thread_trampoline(void *p) {
    tuzo_thread_arg a = *(tuzo_thread_arg *)p;
    free(p);
    a.t->ret = a.fn(a.arg);
    return 0;
}
#endif

int tuzo_thread_spawn(void *(*fn)(void *), void *arg, tuzo_thread_t **out) {
    if (!out) return -1;
    tuzo_thread_t *t = (tuzo_thread_t *)calloc(1, sizeof *t);
    if (!t) return -1;
#ifdef _WIN32
    tuzo_thread_arg *a = (tuzo_thread_arg *)malloc(sizeof *a);
    if (!a) { free(t); return -1; }
    a->fn = fn; a->arg = arg; a->t = t;
    uintptr_t h = _beginthreadex(NULL, 0, tuzo_thread_trampoline, a, 0, NULL);
    if (!h) { free(a); free(t); return -1; }
    t->handle = (HANDLE)h;
#else
    if (pthread_create(&t->handle, NULL, fn, arg) != 0) { free(t); return -1; }
#endif
    *out = t;
    return 0;
}

int tuzo_thread_join(tuzo_thread_t *t, void **ret_out) {
    if (!t) return -1;
#ifdef _WIN32
    WaitForSingleObject(t->handle, INFINITE);
    CloseHandle(t->handle);
#else
    void *ret = NULL;
    pthread_join(t->handle, &ret);
    t->ret = ret;
#endif
    if (ret_out) *ret_out = t->ret;
    free(t);
    return 0;
}

int tuzo_thread_detach(tuzo_thread_t *t) {
    if (!t) return -1;
#ifdef _WIN32
    CloseHandle(t->handle);
#else
    pthread_detach(t->handle);
#endif
    free(t);
    return 0;
}

struct tuzo_mutex {
#ifdef _WIN32
    CRITICAL_SECTION cs;
#else
    pthread_mutex_t m;
#endif
};

tuzo_mutex_t *tuzo_mutex_create(void) {
    tuzo_mutex_t *m = (tuzo_mutex_t *)calloc(1, sizeof *m);
    if (!m) return NULL;
#ifdef _WIN32
    InitializeCriticalSection(&m->cs);
#else
    if (pthread_mutex_init(&m->m, NULL) != 0) { free(m); return NULL; }
#endif
    return m;
}

void tuzo_mutex_destroy(tuzo_mutex_t *m) {
    if (!m) return;
#ifdef _WIN32
    DeleteCriticalSection(&m->cs);
#else
    pthread_mutex_destroy(&m->m);
#endif
    free(m);
}

void tuzo_mutex_lock(tuzo_mutex_t *m) {
#ifdef _WIN32
    EnterCriticalSection(&m->cs);
#else
    pthread_mutex_lock(&m->m);
#endif
}

void tuzo_mutex_unlock(tuzo_mutex_t *m) {
#ifdef _WIN32
    LeaveCriticalSection(&m->cs);
#else
    pthread_mutex_unlock(&m->m);
#endif
}

int tuzo_mutex_trylock(tuzo_mutex_t *m) {
    if (!m) return 0;
#ifdef _WIN32
    return TryEnterCriticalSection(&m->cs) ? 1 : 0;
#else
    return pthread_mutex_trylock(&m->m) == 0 ? 1 : 0;
#endif
}

struct tuzo_cond {
#ifdef _WIN32
    CONDITION_VARIABLE cv;
#else
    pthread_cond_t c;
#endif
};

tuzo_cond_t *tuzo_cond_create(void) {
    tuzo_cond_t *c = (tuzo_cond_t *)calloc(1, sizeof *c);
    if (!c) return NULL;
#ifndef _WIN32
    if (pthread_cond_init(&c->c, NULL) != 0) { free(c); return NULL; }
#endif
    return c;
}

void tuzo_cond_destroy(tuzo_cond_t *c) {
    if (!c) return;
#ifndef _WIN32
    pthread_cond_destroy(&c->c);
#endif
    free(c);
}

void tuzo_cond_wait(tuzo_cond_t *c, tuzo_mutex_t *m) {
#ifdef _WIN32
    SleepConditionVariableCS(&c->cv, &m->cs, INFINITE);
#else
    pthread_cond_wait(&c->c, &m->m);
#endif
}

void tuzo_cond_signal(tuzo_cond_t *c) {
#ifdef _WIN32
    WakeConditionVariable(&c->cv);
#else
    pthread_cond_signal(&c->c);
#endif
}

void tuzo_cond_broadcast(tuzo_cond_t *c) {
#ifdef _WIN32
    WakeAllConditionVariable(&c->cv);
#else
    pthread_cond_broadcast(&c->c);
#endif
}

#endif /* !__TUZO_FREESTANDING */
