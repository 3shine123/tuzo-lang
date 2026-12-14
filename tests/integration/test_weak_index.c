#include <assert.h>
#include <stdlib.h>

static int fail_malloc;
static int fail_realloc;
static int fail_calloc;
static void *test_calloc(size_t count, size_t size) {
    if (fail_calloc) { fail_calloc = 0; return NULL; }
    return calloc(count, size);
}
static void *test_malloc(size_t size) {
    if (fail_malloc) { fail_malloc = 0; return NULL; }
    return malloc(size);
}
static void *test_realloc(void *ptr, size_t size) {
    if (fail_realloc) { fail_realloc = 0; return NULL; }
    return realloc(ptr, size);
}

#define malloc test_malloc
#define realloc test_realloc
#define calloc test_calloc
#include "../../include/tuzo/runtime.c"
#undef calloc
#undef realloc
#undef malloc

static void store(NPObject **slot, NPObject *target) {
    assert(tuzo_weak_byref_store(^NPObject **{ return slot; }, target) == target);
}

static void test_collision(void) {
    static NPObject objects[8 * WEAK_BUCKETS];
    NPObject *targets[4];
    unsigned count = 0;
    for (size_t i = 0; i < sizeof(objects) / sizeof(*objects) && count < 4; ++i) {
        if (weak_hash(&objects[i]) == WEAK_BUCKET_MASK) targets[count++] = &objects[i];
    }
    assert(count == 4);
    NPObject *slots[4] = {0};
    for (int i = 0; i < 3; ++i) store(&slots[i], targets[i]);
    tuzo_weakClearAll(targets[0]);
    assert(!slots[0] && slots[1] == targets[1] && slots[2] == targets[2]);
    store(&slots[3], targets[3]);
    store(&slots[1], targets[3]);
    tuzo_weakUnregister(&slots[2]);
    slots[2] = NULL;
    tuzo_weakClearAll(targets[1]);
    tuzo_weakClearAll(targets[2]);
    assert(slots[1] == targets[3] && slots[3] == targets[3]);
    tuzo_weakClearAll(targets[3]);
    assert(!slots[1] && !slots[3]);
}

static void test_capacity(void) {
    static NPObject objects[MAX_WEAK_ENTRIES + 1];
    NPObject *slots[MAX_WEAK_ENTRIES + 1] = {0};
    for (int i = 0; i <= MAX_WEAK_ENTRIES; ++i) store(&slots[i], &objects[i]);
    assert(!slots[MAX_WEAK_ENTRIES]);
    NPObject *extra = NULL;
    store(&extra, &objects[0]);
    assert(extra == &objects[0]);
    tuzo_weakClearAll(&objects[0]);
    assert(!extra && !slots[0]);
    store(&slots[MAX_WEAK_ENTRIES], &objects[MAX_WEAK_ENTRIES]);
    for (int i = 1; i <= MAX_WEAK_ENTRIES; ++i) {
        assert(slots[i] == &objects[i]);
        tuzo_weakClearAll(&objects[i]);
        assert(!slots[i]);
    }
}

static NPObject *observed;
static int deallocated;
static void dealloc(NPObject *obj, tuzo_SEL sel) {
    (void)obj;
    (void)sel;
    assert(!observed);
    ++deallocated;
}

static void test_allocation_and_release(void) {
    NPClass cls = {.instance_size = sizeof(NPObject), .dealloc = dealloc};
    NPObject *obj = tuzo_alloc(&cls);
    assert(obj);
    fail_malloc = 1;
    store(&observed, obj);
    assert(!observed && !fail_malloc);
    store(&observed, obj);
    assert(observed == obj);
    NPObject *slots[INITIAL_SLOT_CAPACITY] = {0};
    for (int i = 0; i < INITIAL_SLOT_CAPACITY - 1; ++i) store(&slots[i], obj);
    fail_realloc = 1;
    store(&slots[INITIAL_SLOT_CAPACITY - 1], obj);
    assert(!slots[INITIAL_SLOT_CAPACITY - 1] && !fail_realloc);
    for (int i = 0; i < INITIAL_SLOT_CAPACITY - 1; ++i) assert(slots[i] == obj);
    store(&slots[INITIAL_SLOT_CAPACITY - 1], obj);
    assert(slots[INITIAL_SLOT_CAPACITY - 1] == obj);
    tuzo_release(obj);
    assert(deallocated == 1 && !observed);
    for (int i = 0; i < INITIAL_SLOT_CAPACITY; ++i) assert(!slots[i]);
}

static void test_reverse_index(void) {
    enum { N = WEAK_REVERSE_TARGET_THRESHOLD };
    NPObject objects[N];
    NPObject *slots[N] = {0}, *extra = NULL;
    for (int attempt = 0; attempt < 3; ++attempt) {
        for (int i = 0; i < N; ++i) store(&slots[i], &objects[i]);
        fail_calloc = attempt == 0;
        tuzo_weakUnregister(&extra);
        assert(!fail_calloc && (!!weak_reverse == (attempt != 0)));
        fail_calloc = attempt == 1;
        store(&extra, &objects[N - 1]);
        assert(!fail_calloc && (!!weak_reverse == (attempt == 2)));
        assert(extra == &objects[N - 1]);
        /* Last target moves into the first entry; then its last slot moves, too. */
        tuzo_weakClearAll(&objects[0]);
        tuzo_weakUnregister(&slots[N - 1]);
        tuzo_weakUnregister(&extra);
        tuzo_weakClearAll(&objects[N - 1]);
        assert(slots[N - 1] == &objects[N - 1] && extra == &objects[N - 1]);
        slots[N - 1] = extra = NULL;
        for (int i = 1; i < N - 1; ++i) {
            tuzo_weakClearAll(&objects[i]);
            assert(!slots[i]);
        }
        assert(!weak_entries && !weak_reverse && !weak_reverse_disabled);
    }
}

static void test_pool_growth_failure(void) {
    NPClass cls = {.instance_size = sizeof(NPObject), .dealloc = dealloc};
    tuzo_autoreleasepool_t *pool = tuzo_autoreleasepool_push();
    assert(pool);
    deallocated = 0;
    int count = 0;
    do {
        NPObject *obj = tuzo_alloc(&cls);
        assert(obj && tuzo_autorelease(obj) == obj);
        ++count;
    } while (pool->count < pool->capacity);
    assert(count > 0 && pool->count == count);

    NPObject *extra = tuzo_alloc(&cls);
    assert(extra);
    fail_realloc = 1;
    assert(tuzo_autorelease(extra) == extra);
    assert(!fail_realloc && pool->objects && pool->count == count && pool->capacity == count);
    assert(tuzo_autorelease(extra) == extra);
    tuzo_autoreleasepool_pop(pool);
    assert(deallocated == count + 1);
}

int main(void) {
    test_collision();
    test_capacity();
    test_allocation_and_release();
    test_reverse_index();
    assert(weak_entries == 0);
    test_pool_growth_failure();
}
