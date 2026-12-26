# Objects, type deduction, and generics

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Objects and messages

Declare a class with `@interface` and define its methods with `@implementation`. `-` introduces an instance method, called on an existing instance (for example, `[counter add:2]`); `+` introduces a class method, called on the class name (for example, `[Counter alloc]`) without first creating an instance. The class object is still the receiver of a `+` message. Each argument label contributes to the selector. A call such as `[counter add:2]` resolves to a vtable slot selected at compile time. An `id` reference can send messages through the same uniform vtable layout.

```tuzo
#import <Foundation/Foundation.htu>

@interface Counter : NPObject {
    int _value;
}
- (int)add:(int)amount;
@end

@implementation Counter
- (int)add:(int)amount {
    _value += amount;
    return _value;
}
@end

int main(void) {
    Counter counter = [[Counter alloc] init];
    NPPrintln(@"{}", [counter add:2]);
    return 0;
}
```

Save this as `counter.tuzo` and run `tuzoc run counter.tuzo` after building Foundation. It prints `2`. `self` is the current receiver, `super` starts method lookup at the superclass, and `instancetype` expresses a result of the receiver's class. Classes without an explicit superclass use `tuzo_root`. Inherit from `NPObject` to use Foundation's base object APIs.

- `@protocol` declares a contract. `@interface Shape : NPObject <Drawable>` declares conformance. `P & Q` expresses a protocol composition.
- `@property` declares an accessor interface. Use `readonly` for a getter-only property and `@synthesize` for explicitly synthesized accessors.
- A category adds methods using `@interface Class (Name)` and `@implementation Class (Name)`. Put declarations for cross-TU calls in the shared header.
- `@selector(add:)` produces a `SEL`. `isKindOfClass:` and `respondsToSelector:` query Foundation objects.

Browse the [golden examples](../../../tests/golden) for inheritance, protocol conformance, categories, properties, and blocks.

### Typed named variadic tails

**Tuzo supports both forms** for functions and methods. These examples sum the same three integers.

**Traditional C / Objective-C: `, ...` and `va_list`.** The caller supplies the count explicitly, and the implementation must know which type to read with `va_arg`. C default argument promotions still apply.

```c
#include <stdarg.h>

int sum(int count, ...) {
    va_list args;
    va_start(args, count);
    int total = 0;
    for (int i = 0; i < count; i++) total += va_arg(args, int);
    va_end(args);
    return total;
}

// sum(3, 1, 2, 3) returns 6.
```

```objc
// Objective-C method declaration (inside @interface)
- (int)sumCount:(int)count, ...;

// [summer sumCount:3, 1, 2, 3] returns 6 with the same va_list loop.
```

**Tuzo typed named tail: `values...`.** The body style—initialize an accumulator, iterate the named tail, and update the result—takes inspiration from Java's `for (int value : rest)` loop. The design that allows the variadic parameter to stand alone, with no required fixed `first` parameter, takes inspiration from Swift. Tuzo places `...` after the name (`int values...`) and exposes a length-aware sequence; these are design inspirations, not claims of Java- or Swift-compatible type or ABI semantics. The compiler checks each trailing argument against the declared element type. The body uses `for-in` without a separate count, sentinel, or `va_list`.

```java
static int sum(int first, int... rest) {
    int total = first;
    for (int value : rest) total += value;
    return total;
}
```

For a direct comparison with Swift's variadic-only function shape, Tuzo also allows `int sum(int values...)`, with no fixed `first` parameter. The same named tail form is available on methods.

```tuzo
int sum(int values...) {
    int total = 0;
    for (int value in values) total += value;
    return total;
}

// Tuzo method declaration (inside @interface)
- (int)sum:(int)values...;

// sum(1, 2, 3) and [summer sum:1, 2, 3] return 6.
```

The named tail must be last and may receive zero, one, or many values. `sum()` and `[summer sum:]` explicitly pass an empty named variadic collection; in `[summer sum:]`, the colon is the call site for the `sum:` selector segment, not an omitted argument, and the tail collection has size zero. An ordinary Objective-C method call requires an argument for every selector colon, so it does not allow this empty-tail call; Tuzo defines it as passing an empty collection. The method still uses the `sum:` selector. Use `, ...` when you need the C variadic ABI, and `values...` when the arguments share one declared element type. See the runnable [function](../../../tests/golden/68_typed_variadic/typed_tail.tuzo) and [method](../../../tests/golden/68_typed_variadic/method_tail.tuzo) examples.

A fixed method argument can have a different type from the tail. Write a comma before the tail to keep it under the preceding selector segment. **A message send writes a separate selector label only if the declaration writes one.**

| Method declaration | Message send | Selector |
| --- | --- | --- |
| `- (int)print:(const char *)format, (int)values...;` | `[printer print:"%d %d", a, b]` | `print:` |
| `- (int)print:(const char *)format values:(int)items...;` | `[printer print:"%d %d" values:a, b]` | `print:values:` |

With no tail values, the first form is `[printer print:"ready"]`; the second still writes the declared label: `[printer print:"ready" values:]`. In both forms, `format` is still required. The tail's local name (`values` or `items`) does not determine the selector.

The [runnable method example](../../../tests/golden/68_typed_variadic/method_tail.tuzo) covers empty, single-value, and multi-value tails. The following calls are from that example: `print:` keeps the tail under the original selector, while `sumFrom:values:` has an explicitly declared `values:` segment.

```tuzo
[worker print:"ready"];
[worker print:"%d", a];
[worker print:"%d %d", a, b];
[worker sumFrom:1 values:];
[worker sumFrom:1 values:a, b];
```

Run it with the default TUIR/LLVM backend from the repository root:

```sh
tuzoc run tests/golden/68_typed_variadic/method_tail.tuzo
```

### Module visibility for object members

Use `@internal` when code in the defining module needs access to an object ivar or to an instance (`-`) or class (`+`) method, but other modules do not. Unlike `@private`, it allows access from unrelated code in the same module. Unlike method-level `@package`, it does not allow access from another module in the same named package. Subclassing does not grant module access.

For example, put the ownership in `module.tuzomodmap` at the project root:

```text
package Acme {
    module Cache {
        header "Engine/Cache.htu"
        source "Engine/Cache.tuzo"
    }
    module Tools {
        source "Tools/Inspect.tuzo"
        use Cache
    }
}
```

The shared `Engine/Cache.htu` contains the interface:

```tuzo
#import <Foundation/Foundation.htu>

@interface Cache : NPObject {
    @internal
    int count;
}
@internal
- (void)reset;
+ (int)defaultCapacity;
@package
- (void)flush;
@public
- (int)size;
@end
```

Once an ordinary function in `Engine.Cache` has a `Cache cache` reference, it can read `cache->count`, send `[cache reset]`, and send `[Cache defaultCapacity]`. A different module in package `Acme` that imports `Engine.Cache` can send `[cache flush]` and `[cache size]`, but cannot make any of those three `@internal` accesses. A consumer outside `Acme.Runtime` can send `[cache size]` only. Imports make declarations visible; they do not grant access rights.

Each label applies until the next label or the end of its section. The ivar block and method section are separate. A source file with no `.tuzomodmap` assignment is its own access domain; text brought in by `#import` cannot declare or borrow that domain. A mapped implementation source receives its module and package identity from the map, and compiling it also compiles the same module's other listed sources, but not sibling modules. `@internal` does not hide an ivar from the object layout or change a method's vtable slot. The existing ivar meaning of `@package` is unchanged. See the [object member access contract](../../plans/method_visibility_contract.md#41-模块与包边界).

### Method modifiers

Read a method signature from left to right: `-` or `+` → optional `final` then optional `async` → `(Result)` → complete selector and parameters → optional receiver `const` → optional `throws` or `throws(Type)`. These are independent declarations, not overloads:

```tuzo
- (void)refresh;
- (int)size const;
- final async (int)load:(int)count withLimit:(int)limit const throws(LoadError);
+ async (void)prepare throws;
```

`final` is for instance or class method declarations in a non-category `@interface`; it forbids subclass overrides and category replacements of the same method kind and selector without introducing a different dispatch syntax. Omit `final` in the definition; repeat the applicable `async` and receiver `const` there. `const` qualifies only an instance receiver, never a `+` method or free function. Struct value **instance** methods currently accept receiver `const`, not `async` or `throws`. See the [final method example](../../../tests/golden/66_final_methods/final_class.tuzo) and the [async and exception rules](../runtime/README.md#async-functions-and-methods).

**Compatibility and design.** The `-` or `+` comes first so the kind of method is immediately visible. `final` and `async` describe the method, not its return type. Moving them out of the return parentheses leaves that slot for C-style types, including typedefs named `async` or `final` such as `(async)` and `(final *)`. The old modifier forms `- (async int)read;` and `- (final int)read;` are errors, not alternate type spellings. Migrate them to `- async (int)read;` and `- final (int)read;`. The older `(async NPTask<T>)` convention must also change its result to `(T)`: the declaration names the delivered value, not its task container.

The complete Objective-C-style selector stays together, including multi-part selectors. C++-style trailing `const` clearly applies to `self`, and the exception contract goes last, in the same place as for functions. Tuzo does not put `async throws` together before the result as a new prefix. Trailing `async` is rejected. Move it before the return-type parentheses (and after `final` if present), leaving `const` and `throws` in place: `- async (int)read const throws;`. `throws` elsewhere can still be a name, for example `- (int)throws;` or a `throws:` selector segment. The layout does not itself change the selector, vtable slot or ARC convention. This change does not introduce `virtual` or `override` modifiers.

### Read-only receivers

A writable object reference can send both kinds of instance message; through `const Widget` or `self` inside a `const` method, send only methods declared with receiver `const`. `super` uses the same receiver restriction. Inside the method, you can read direct state, but not write ivars, embedded fields or array elements, invoke a mutating setter, or implicitly discard the receiver qualifier when passing it elsewhere. Taking the address of an embedded field preserves its qualifier. `@property (readonly)` only omits the setter; it does not make the getter's result immutable or imply a `const` receiver. `Widget * const` instead fixes a pointer to a reference slot, not the object reached through the slot.

Shallow read-only is intentional: a `const` method cannot replace a `Widget child` ivar, but it can read that writable reference and send `[child setValue:100]`. A pointer ivar is similar: the pointer slot is protected, not its pointee unless its own type says so. Even a writable alias that points back to `self` is still writable through that alias. This is not a deep freeze, a stable snapshot or a thread-safety guarantee. The same distinction applies to a value receiver: `const Struct *self` protects inline storage, not objects or other data reached through separately writable references. Copying a struct, not qualifying a receiver, creates the independent inline state shown in the [snapshot example below](#value-methods-in-place-updates-and-read-only-snapshots).

`const` is not part of the selector and does not create a C++-style overload or a second vtable slot. Object calls check the visible declaration while dispatch still uses the actual object's implementation at the existing slot. Keep declarations and definitions consistent; the compiler also rejects a non-`const` override of a `const` superclass method. The broader contract below is not yet a guarantee.

### Future object qualifier and linkage design

**Not implemented.** The design uses `immutable Widget`, not the earlier `readonly Widget` proposal, for an object-level guarantee. `- (immutable Widget)child const` would spell two independent contracts: an immutable result and shallow read-only access to the receiver. Existing C `const` and property `(readonly)` are unchanged. Neither a writable alias nor C's `const struct Widget *` proves immutability; reference rebinding, writing a reference slot, and rebinding a pointer are separate permissions. The design does not add pointer-to-slot covariance or allow regaining write access across a C bridge.

Shallow freezing would fix the root's own fields but allow changes to referenced children; transitive immutability would also protect the reachable data within its guarantee. The design favors starting with provably transitive types (values and already immutable references), constructed and then published without leaking writable `self`, field addresses or child aliases. It does not freeze arbitrary objects in place or ship shallow semantics now and silently strengthen them later. The scope for raw pointers, external resources and runtime state is open. ARC only proves lifetime; safe publication is separate, and even an immutable object need not make effects on unrelated state safe.

The proposed dispatch contract also checks overrides, protocols and category replacements for matching qualifiers, preserves them through protocol conversions, and rejects messages through read-only `id` if the declaration cannot be verified. A layout signature alone cannot detect a qualifier change that leaves the slot intact. The proposed solution is separate, versioned records for public contracts (not vtable fields or new slots), checked at the `tuzoc`-managed final link, before any user code can dispatch. Match class or protocol, method kind and full selector, or the ordinary function's link identity; check receiver, parameter and result qualifiers, including generated accessors. Compare the actual owner and all relevant replaceable implementations, including selected archive members and target architecture; an unused archive member need not be loaded. Missing, unsupported, mismatched or ambiguous evidence at a relevant boundary requires rebuilding the participants with compatible tools, not just editing a header. A symbol name or link map need not uniquely identify an archive member. Unrelated old code and private slots are outside that check; unmanaged links and dynamic loading are outside the proposed guarantee.

## Object references and value types

Older Tuzo declared a struct value as `Point p` and an object reference as `Counter *counter`. When reading unfamiliar code, a `*` could indicate either an object reference or a C pointer to a value, so the star alone did not tell readers whether they were looking at a class or a value type. When writing an ordinary declaration for an unfamiliar type, developers had to know its category before deciding whether to add the star.

Tuzo now uses `Type name` for both ordinary declarations, as Swift and C# do. Each explicit `*` adds one pointer level. The compiler uses the type definition to determine whether an assignment copies a struct value or copies a reference to the same object. Readers can consult that same definition when they need to know whether two variables share object state.

```tuzo
struct Point { int x; int y; };
struct Point p = {10, 20};
struct Point q = p;
q.x = 99;                     // p.x is still 10
struct Point *pointPtr = &p;

Counter counter = [[Counter alloc] init];
Counter alias = counter;
[alias add:2];
[counter add:1];              // Returns 3. Both references share one counter.
```

A struct copy also copies any pointer or reference fields, so those fields still point to the same data or objects. If a struct name is available without the `struct` keyword, `Point p` still declares a value. An explicit `struct Point` names a C tag. A class reference declaration reserves storage for the reference. In the example, `[Counter alloc]` allocates the object and `init` initializes it. ARC continues to apply its strong and weak ownership rules to the references.

### ARC cleanup after a custom `dealloc`

In the TUIR → LLVM pipeline with ARC enabled, put `[[tuzo::arc_cleanup]]` before a class's primary `@interface` to let ARC release the strong fields declared by that class after the existing `dealloc` chain returns. For a class used across translation units, put the attribute on its interface in the shared `.htu`. The C backends and builds with ARC disabled reject the attribute.

For example, a SQLite statement wrapper can hold a strong reference to a `SQLiteDatabase` wrapper. Assuming that wrapper closes the connection in its own `dealloc`, the statement can finalize its raw handle before ARC drops the database reference:

```tuzo
#import <Foundation/Foundation.htu>
#include <sqlite3.h>
@class SQLiteDatabase;

[[tuzo::arc_cleanup]]
@interface SQLiteStatement : NPObject {
    @private
    SQLiteDatabase _database;
    sqlite3_stmt *_stmt;
}
- (void)dealloc;
@end

@implementation SQLiteStatement
- (void)dealloc {
    if (_stmt) sqlite3_finalize(_stmt);
    [super dealloc];
}
@end
```

The attribute is not inherited: each class's declaration determines the policy for its own fields. An unmarked class with a custom `dealloc` still manages its own strong fields; an unmarked class without one keeps its existing automatic cleanup. ARC visits eligible fields from base class to derived class, in reverse declaration order within each class. `[super dealloc]` keeps its existing meaning; it does not trigger this automatic field cleanup early.

Do not manually release a strong field managed by this attribute. To release it early, assign `nil`; ARC releases the old reference at the assignment. Raw C handles such as `sqlite3_stmt *` are not managed by the attribute. If closing a resource can fail and callers need to handle that error, expose a separate `close` method.

### Pointers to reference slots

Each written `*` adds one pointer level. `struct Point *` points to a struct value. `Counter *` points to storage holding a `Counter` reference. Dereference the slot before sending a message to the object:

```tuzo
int addThroughSlot(Counter counter) {
    @noarc {
        Counter *slot = &counter;
        return [*slot add:1];
    }
}
```

This example takes the address of a parameter inside `@noarc`. The current TUIR → LLVM pipeline rejects taking the address of an ARC-managed strong local. A write through an ordinary pointer could bypass ARC's retain and release operations.

### Migrating older Tuzo code

| Older Tuzo spelling | Current spelling | Meaning |
| --- | --- | --- |
| `Counter *counter` | `Counter counter` | A reference to a `Counter` object |
| `Counter **slot` | `Counter *slot` | A pointer to storage holding a reference |
| `(Counter *)value` | `(Counter)value` | A cast to a `Counter` reference |
| `struct Point *p` | `struct Point *p` | A C pointer to a struct value |

Apply the same rule to class references in fields, parameters, return types, and typedef declarations. An old one-star class spelling now means a slot pointer, so update it even if the declaration has no initializer. Ordinary sends use `[counter add:1]`, including after migration. For an actual slot pointer, use `[*slot add:1]`. Keep the pointer spellings required by native C headers and C ABI declarations.

## Value semantics and class methods for values

First define `struct Type`, then use `@implementation struct Type` to define its `-` value instance methods and `+` factories. Call a `+` method on the type name, as in `[EventRing emptyRing]`; call a `-` method on an existing, addressable value, as in `[ring pushEvent:42]`. A `+` factory can return a struct value without allocating an object. For calls across translation units, put the struct layout and the public method declarations in a shared `.htu`, using `@interface struct Type` for the declarations. Import that header in the `.tuzo` file that implements the methods. Methods defined only in the implementation are local to that translation unit. You can omit the interface when all methods are local, but the compiler warns if it has not seen a matching interface before the implementation. The same warning applies to object classes. Both value-method directives use `struct` followed by the existing struct name.

To migrate older value methods, add `struct` after `@interface` and `@implementation`. If the old spelling uses a `for` clause, remove the clause and use the struct's name in the directive.

### Value methods: in-place updates and read-only snapshots

```tuzo
#import <tuzo/runtime.h>

struct EventRing {
    unsigned slots[4];
    unsigned head;
    unsigned count;
};

@interface struct EventRing
+ (EventRing)emptyRing;
- (unsigned)size const;
- (bool)pushEvent:(unsigned)event;
@end

@implementation struct EventRing
+ (EventRing)emptyRing {
    EventRing ring = {0};
    return ring;
}

- (unsigned)size const {
    return self->count;
}

- (bool)pushEvent:(unsigned)event {
    if (self->count == 4) return false;
    unsigned tail = (self->head + self->count) % 4;
    self->slots[tail] = event;
    ++self->count;
    return true;
}
@end

int main(void) {
    EventRing ring = [EventRing emptyRing];
    if (![ring pushEvent:42]) return 1;
    const EventRing snapshot = ring;
    if (![ring pushEvent:99]) return 1;
    NPPrintln(@"ring: {}, snapshot: {}", [ring size], [snapshot size]);
    return 0;
}
```

Save this as `ring.tuzo` and run `tuzoc run ring.tuzo`. It prints `ring: 2, snapshot: 1`. The snapshot copies `count`, `head`, and the entire embedded array. Later changes to `ring` leave the snapshot intact. See the [EventRing golden test](../../../tests/golden/67_value_methods/value_receiver.tuzo) for an example with both push and pop.

- `[EventRing emptyRing]` calls an ordinary `+` class method and returns an `EventRing` value.
- `[ring pushEvent:99]` updates `ring` in place. Inside the method, `self` is an `EventRing *` pointing to the receiver's storage, so fields are accessed through `self->count`.
- The trailing `const` on `size` qualifies the receiver. Here `self` is a `const EventRing *`, so `[snapshot size]` is valid and `[snapshot pushEvent:99]` is rejected. Both kinds of value method require an addressable receiver. Store a factory result in a local before sending it a value message.

If `p` points to a valid `EventRing`, use `[*p size]` to read it or `[*p pushEvent:99]` to update it in place. The `*p` explicitly dereferences the pointer under C pointer rules. If you write `[p size]`, the compiler suggests dereferencing the receiver.

### Read a message through its receiver type

| Declaration of `ring` | Meaning of `[ring size]` | Meaning of `auto copy = ring` |
|---|---|---|
| `EventRing ring` | Calls the value method bound to `EventRing` | Copies the struct |
| `RingObject ring` | Calls the `RingObject` instance method | Both references point to the same object |

Both calls use brackets. Tuzo LSP hover shows `value-method` with the associated struct or `instance-method` with the associated class. Value method signatures show receiver `const`, and completion filters out mutating methods for a `const` receiver.

### Construct a value and return a modified copy

```tuzo
#import <tuzo/runtime.h>

struct Person {
    const char *name;
    int age;
};

@interface struct Person
+ (Person)personWithName:(const char *)name age:(int)age;
+ (Person)person:(Person)person settingAge:(int)age;
@end

@implementation struct Person
+ (Person)personWithName:(const char *)name age:(int)age {
    Person result;
    result.name = name;
    result.age = age;
    return result;
}

+ (Person)person:(Person)person settingAge:(int)age {
    Person result;
    result.name = person.name;
    result.age = age;
    return result;
}
@end

int main(void) {
    Person alice = [Person personWithName:"Alice" age:20];
    Person olderAlice = [Person person:alice settingAge:30];
    NPPrintln(@"{} {}", alice.name, alice.age);
    NPPrintln(@"{} {}", olderAlice.name, olderAlice.age);
    return 0;
}
```

Save this as `person.tuzo` and run `tuzoc run person.tuzo` on the default TUIR → LLVM path. There is no need to build Foundation; `NPPrintln` only displays the result:

```text
Alice 20
Alice 30
```

- `struct Person { ... };` defines a struct. The example uses the shorthand type name `Person`, without a separate `typedef`. `Person alice` holds a struct value; `Person *p` is a pointer to a struct. `Counter counter` above is an object reference, distinct from both.
- `@interface struct Person` declares the factory signatures and `@implementation struct Person` defines them. Send `+` messages to the type name `Person` to construct values.
- In `[Person person:alice settingAge:30]`, `Person` is the type receiver and `person:settingAge:` is the full selector. `alice` is passed by value as an explicit argument, and `+ (Person)` returns a `Person` by value. To send a message to the value itself (`[alice ...]`), define a corresponding `-` method.
- Struct assignment, passing by value, and returning by value all copy the value of the struct. `settingAge:` constructs a new result, so `alice.age` remains `20`. The language does not make the struct immutable; `alice.age = 25;` is still possible. Copying a pointer field copies only the address, not the data at that address.
- The `*` in `const char *name` belongs to the field type, not to `Person alice`. `"Alice"` is a C string literal with static storage duration, not a `@"Alice"` string object. Likewise, `20` is an ordinary integer, not a boxed `@(20)`. If you borrow a different buffer, it must remain valid whenever any copy uses it. Copying the struct neither extends the buffer's lifetime nor isolates changes to shared data.

### An example with no `*` at all

```tuzo
struct Point {
    int x;
    int y;
};

@implementation struct Point
+ (Point)pointWithX:(int)x y:(int)y {
    Point result;
    result.x = x;
    result.y = y;
    return result;
}
@end

int main(void) {
    Point original = [Point pointWithX:2 y:3];
    Point copy;
    copy = original;
    copy.x = 9;
    return (original.x == 2 && copy.x == 9 && copy.y == 3) ? 0 : 1;
}
```

Save this as `value_point.tuzo` and run `tuzoc run value_point.tuzo`. The program prints nothing. Exit status `0` confirms that changing `copy.x` after assignment did not change `original.x`.

### When to use values or objects

Use a value for small state, coordinates, or fixed-capacity buffers. Use an object when callers need shared mutable state, identity, or weak references. Copies of a struct with pointer fields can still refer to the same data. If a struct owns an external resource, define who releases it and whether an explicit copy shares or clones it. Public fields also let callers bypass `pushEvent:` and change `count` directly, which matters when designing the API.

The compiler resolves a value message to a direct function call that receives the receiver's address and the explicit arguments. For the plain C fields shown here, copying and calling value methods require no boxing, object allocation, or ARC. An ordinary `+` factory still uses a class receiver and a selector. Either method body can allocate objects itself.

Small aggregates can stay in registers, and the optimizer can inline methods. Passing larger aggregates by value can involve memory copies, depending on layout, the target ABI, and optimization. Measure the hot path that matters to you. The [counting-bucket benchmark](../../../benchmarks/cross_language/value.tuzo) shows one such workload: each batch advances an independent, small `Scorer` value. The repository also includes an [Objective-C object implementation](../../../benchmarks/cross_language/value.m) of the same algorithm and a [benchmark runner](../../../benchmarks/cross_language/run.py).

**Compiler path:** These examples were verified with the default TUIR → LLVM pipeline and use Tuzo's shorthand for struct type names. For declarations shared with C, use the standard C `struct Tag` spelling or an explicit `typedef`.

## Static type deduction and generics

`auto` deduces a static type. Common uses include initialized locals, `for` declarations, initialized instance fields, and function, instance-method, and class-method results. An eligible method needs a body with consistent return types. Recursive, virtual, protocol methods, and declarations without an implementation, have additional restrictions. See the [deduction rules](../../plans/autotype_design.md).

```tuzo
auto total = 42;
auto greeting = @"Hello";
NPArray<NPString> names = @[@"Ada", @"Tuzo"];
```

Parameterized types such as `NPArray<NPString>` carry the element type through checking. User-defined generics specialize at compile time, and `T : Protocol` adds a protocol bound. Bare container types remain available with erased types. Libraries that supply new specializations to clients ship template sources and a `.templates` manifest alongside the archive. Keep the matching `.slots` file with a library that pins selector slots. See the [multi-TU and generics rules](../../plans/architecture.md).
