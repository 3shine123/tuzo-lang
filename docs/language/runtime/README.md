# ARC, exceptions, and async

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## ARC, blocks, and exceptions

ARC inserts object retain and release operations. Use `@autoreleasepool` to bound the lifetime of autoreleased values and `@noarc` when a scope explicitly manages reference counts. Raw C allocations follow their own lifetime rules.

Blocks use `^` and can capture surrounding values. A simple block is `int (^square)(int) = ^int(int x) { return x * x; };`. Escaping blocks, captures, and ARC interactions depend on backend support.

`@throw expr;` raises an exception. Use `@try`, `@catch`, and `@finally` to handle it. A trailing `throws` declares propagation without naming a type; `throws(LoadError)` names the exception type (use the correct type spelling for your declaration). Subclasses can satisfy a typed contract. The checker can diagnose an escaping source `@throw` without an annotation or a provably incompatible type where the throw is visible to it; this is not exhaustive, transitive checked-exception analysis at every call site. `throws()` is invalid: use the bare form for an unspecified type, or supply an actual type. `@throw` is a statement, not a signature suffix, and the old `@throws` annotation is rejected. Keeping `throws` contextual lets C identifiers and message selectors keep the name. The default checked backend inserts propagation checks; the legacy source-to-C pipeline also offers `-eh legacy` (setjmp/longjmp). See the [exception backend documentation](../../plans/architecture.md#9-异常处理checked-默认legacy-回退).

## Async functions and methods

Write `async int compute(int n)` for a function and `- async (int)compute:(int)n` for a method. Trailing `async` is rejected in both declarations and definitions: move it before the result type, or before the method's return-type parentheses (after `final` if present). Keep receiver `const` and `throws` after the selector and parameters: `- async (int)compute:(int)n const throws(LoadError)`. See [method modifiers](../objects/README.md#method-modifiers) for applicability and migration from the rejected parenthesized form.

```tuzo
async int twice(int n) {
    return n * 2;
}

async int main(void) {
    int result = await twice(21);
    return result != 42;
}
```

`async` is a signature capability, not a requirement to suspend. A cached result or a synchronous implementation of an async contract can finish immediately; a body-only marker would hide the capability from callers reading the header. `T` in `async T` is the delivered result (`void` for completion only), not `NPTask<T>`. Declaring a synchronous function that returns a task handle is not the same as declaring an async function. The default LLVM path supports `void`, word-sized or narrower integers, and pointers including object references, not arbitrary floating-point or by-value aggregate results.

Await async calls explicitly. Neither a bare call in a statement nor a discarded result implicitly drives the scheduler or creates a source-level handle. `await` is available in an async function, method, or block, not in a synchronous block nested inside one. It binds as a prefix unary operator: `await f() + 1` adds after waiting, and `await await x` groups as `await (await x)` (parsing alone does not establish that both waits are meaningful). A non-task, non-async operand can produce a warning rather than a suspension. Inside a send use `[obj use:(await fetch())]` or `[(await fetchObject()) read]`, so the receiver or argument boundary is explicit.

**Why contextual keywords?** `async` is recognized in signature positions and immediately before a block's `^`; elsewhere it can be an identifier or typedef. In Tuzo mode `async ^` starts a block, not XOR with a variable named `async`; parenthesize the variable for XOR. `await` in prefix position becomes the operator when followed by a unary-expression start. In `await = 5`, `return await;` or `await + 1`, the word can still be an identifier. The ambiguous single `+`, `-`, `*`, `&` stay C operators there; write `await (*p)` to wait on a dereferenced value. `await(x)` is an operator expression in Tuzo, so migrate a C function named `await` if calling it with that spelling. Selector names are not affected. The former `@await` spelling is removed.

**Failure is not a different wait syntax.** Use `@try` around ordinary `await` to handle a failure with `@catch`; otherwise it propagates as an exception, and an uncaught exception terminates rather than returning a substitute value. A suspension by itself does not run `@catch` or `@finally`. The proposed mandatory `try await` was dropped: it would impose a different call-site discipline on async and sync exceptions even though both use the same propagation and original exception object. Use Outcome when you want failure as a value rather than an exception. Cancellation is neither a throw nor a `throws` type.

### Async blocks and task entry

Write `async ^int (int n) { return n + 1; }` with the explicit result **after** `^`, or omit the type: `async ^{ return 42; }`. An omitted type defaults to `void` if there is no value-returning `return`; for value returns, inference is limited, and mixed object/scalar returns or unclassifiable expressions should be given an explicit type. Parameter types are not inferred. The prefix leaves the ordinary `^T` block layout intact (`^async` could already use a typedef as the result); `async T ^` is rejected rather than maintaining two block grammars. A block literal does not run just because it was evaluated. Await an immediately invoked async block explicitly, for example `await (async ^int { return 42; })()`.

- `[NPTask blockOn:async ^int { return await twice(21); }]` is the explicit hosted bridge at a synchronous program edge. Blocking is visible instead of being hidden in an implicit wrapper at any call site.
- `[NPTask spawn:async ^int { return await twice(21); }]` explicitly starts a task and gives you a shareable `NPTask<int>` handle. Await the handle to retrieve the cached result without restarting the body. This separates direct parent/child waiting from independent execution and does not imply parallel threads. Task capture takes ownership where supported, rather than relying on the creating scope to outlive the task.
- Hosted `async int main` is an entry-point exception: it can take `(void)` or `(int argc, char **argv)` (equivalently `char *argv[]`), with named parameters in the second form. No variadics or `throws`. The compiler keeps the C entry ABI and drives the root task to its integer exit code. Freestanding builds keep a synchronous `main` and explicitly drive their scheduler, rather than falling back silently.

These choices supersede body-only async inference, the erased `NPAsync<T>` annotation, implicit blocking and automatic background execution of bare calls. The syntax expresses suspension and concurrency explicitly without making the scheduler policy part of the signature. In particular, a bare call does not adopt eager execution from C#/JavaScript: some targets have no background scheduler. Scoped direct waits and explicit `spawn` let the runtime or user control when execution starts. See [async semantics](../../plans/async_semantics_v1.md) and the [entry-point contract](../../plans/architecture.md#11-入口-abiasync-int-main).

## Terminal observation and cancellation

The first phase is implemented and tested with the default **hosted TUIR → LLVM, checked exceptions** path on macOS arm64. Legacy and freestanding do not provide this Outcome/cancellation contract; Linux and other runtime configurations are not established by that acceptance. Use `<tuzo/runtime.h>` for the public runtime declarations and enum names. This complete example exits with status 0:

```tuzo
#include <tuzo/runtime.h>

async int compute(void) { return 42; }

async int main(void) {
    NPTaskOutcome<int> result = await [NPTask outcomeOf:compute()];
    NPTask<int> task = [NPTask spawn:async ^int { return 7; }];
    [task cancel];
    auto stopped = await [task outcome];
    tuzo_task_dispose(task);
    switch ([result kind]) {
        case NPTaskSucceeded:
            return [result value] != 42 || [stopped kind] != NPTaskCancelled;
        case NPTaskFailed:
        case NPTaskCancelled:
            return 1;
    }
    return 2;
}
```

### Why observe a terminal result?

Use `await [NPTask outcomeOf:operation]` for a direct async operation and `await [task outcome]` for an existing shared task. Both observe the original task without a wrapper; shared observation does not consume its handle. Tuzo uses named messages rather than `await?`, `asOutcome(...)` or `tuzo_task_outcome(...)`: one `await` keeps the suspension visible and the name explains the change in failure delivery. Swift's `Task.result` and Boost.Asio's named error-delivery adapters are precedents for choosing how failure is delivered. Like the three completion channels in C++ execution, Tuzo keeps success, failure and cancellation distinct, rather than folding cancellation into Swift-style `Result` failure or using `nil`. Unlike a live status poll, an Outcome has no pending state.

| Accessor | Result |
| --- | --- |
| `[result kind]` | `NPTaskOutcomeKind`: `NPTaskSucceeded`, `NPTaskFailed`, or `NPTaskCancelled`. |
| `[result value]` | Success only, with the declared `T`. Not available for `NPTaskOutcome<void>`. A null C pointer or `nil` object is a valid success. |
| `[result exception]` | Failure only. Returns the original exception as `id`, without rethrowing or entering `@catch`. |

The second type argument is deliberately absent: `throws(E)` does not change `NPTaskOutcome<T>` or wrap the error. `id` matches the object representation used by `@catch (id e)`; it erases a static type, not dynamic type or identity. Explicit `@throw [result exception];` uses the caller's ordinary exception rules. Cancellation has no payload. Accessors are synchronous and non-consuming; no accessor changes the tag or payload, but a variable can be assigned another valid Outcome. Wrong-arm reads that can be proved from the same result's branch are diagnosed. Reassignment, shadowing, or another incoming path can invalidate that proof. Otherwise the accessor checks the actual tag and terminates on a bad access, not by throwing a task exception. A `switch` on `kind` can warn about missing terminal cases without a `default`; it remains a C-style `switch`, not a mandatory exhaustive pattern match.

### Outcome ownership and storage

`T` comes from the operation's declared result type, not the runtime word representation. Use only result types already supported by ordinary `await`: `void`, integers up to the target word width (including supported enum types), C pointers and ARC object references. The result preserves type and qualifiers, does not box unsupported types, does not make a returned object immutable, and does not keep a C pointee alive.

Outcome is a local tagged value, not an `NPObject` or a task handle. Use an automatic local or supported expression temporary, initialized by observation or a valid same-`T` copy (`auto` and type aliases work). Copies own the active ARC object or original exception independently of the task's cached payload. Assignment acquires the new payload before releasing the old one, including self-assignment; scope exit releases only the active payload. This is why dropping a task handle after delivery need not invalidate a result, and why raw byte copying would be wrong.

No default or zero initialization, raw casts or byte copies, address-taking, arrays, aggregate fields, static/global/thread storage, escaping capture, ordinary or variadic parameters, or return signatures are supported, even in one translation unit (TU). `sizeof` is not a layout or ABI promise. An operation can be declared in a shared header and compiled in another TU; the consumer still constructs and uses the Outcome locally. For C interop, explicitly extract a tag and concrete values with the interface's usual ownership rules, not the private Outcome representation.

### Cooperative cancellation and delivery

`[task cancel]` synchronously requests cancellation on an `NPTask` handle and returns `void`. The request is idempotent, not a forced stop, a rollback, or confirmation of a cancelled terminal state. A same-named method on an ordinary object remains an ordinary message. `[NPTask checkCancellation];` is an explicit statement in an async context: it checks the **current** task without yielding or throwing. If it accepts a request it exits through cleanup instead of continuing at that point. Cancellation may also be accepted before entry or at an `await` boundary; there is no implicit check on each loop iteration. A task can finish normally if it never accepts a request, and a late request does not rewrite a published terminal state.

- A wait checks before evaluating its operand and again on the startup path after evaluation. If cancellation wins before evaluation, there are no receiver or argument side effects. If it wins after evaluation but before startup commits, existing side effects are not undone, but this wait does not start the target. An exception raised while evaluating the operand follows the exception path, not a successful startup.
- If a waiting task accepts its own cancellation, a **direct** wait (including `outcomeOf:`) requests cancellation of an unfinished child and still waits for its cleanup. A non-cooperating child can delay the parent. A **shared** wait (including `outcome`) detaches just that waiter: it neither cancels the target nor affects other waiters. Explicit cancellation of the target remains available; no separate shielding operator is needed for shared waits.
- Waking a waiter just schedules a recheck, not delivery. If the waiter accepts its own cancellation before delivery commits, it gets no payload and no task exception. After delivery commits, a later request waits for another eligible checkpoint. A pending wait holds the target until delivery or detachment, takes ownership of the payload before releasing the target, and must not deliver twice even if cancellation and completion both wake it. This is ordering within the scheduler, not a guarantee of safe manipulation from arbitrary threads or of waiter wake order.
- If it is the **child** that finishes cancelled, ordinary `await` in the body exits the waiter as cancelled after the child's cleanup, without a value or `@catch`, even if nobody requested cancellation of the waiter. Explicit Outcome observation can instead return the child's cancellation as a branch. Neither form turns the waiter's own accepted cancellation into a value.

These distinctions follow cooperative request APIs such as Cocoa `Operation`, but Tuzo's check does not throw Swift's `CancellationError`; cancellation is an independent exit reason. The design separates a shared waiter's lifetime from the underlying task, rather than adding a general `shield` API or adopting another runtime's exception or scheduling rules.

### Async cleanup

An accepted cancellation still runs registered `@defer` and applicable `@finally`; suspension alone does not. A return expression is evaluated before its exit cleanup. In cleanup the current task defers accepting new requests against itself; its checkpoint returns normally, and a fresh wait can evaluate and suspend without inheriting that task's prior cancellation. If user execution will continue, a pending request remains for an eligible checkpoint outside cleanup; a late request in terminal cleanup does not retroactively replace an exit. The direct child from the wait that *caused* cancellation must finish before the parent starts its cancellation cleanup.

| Reason for entering cleanup | Cleanup succeeds or handles its own failure | Exception escapes cleanup | Ordinary `await` delivers child cancellation |
| --- | --- | --- | --- |
| Normal flow, including pending return | Resume original flow | Replace it with the exception | End this cleanup body and exit as cancelled |
| Existing exception | Preserve original exception | Replace it with the new exception | End this cleanup body and preserve the original exception |
| Accepted cancellation | Preserve cancellation | End this cleanup body, preserve cancellation and report the exception separately | End this cleanup body and preserve cancellation without a failure report |

Remaining outer cleanup still runs; an interrupted cleanup does not restart. An ordinary failed wait can be caught inside cleanup where supported; observing the child explicitly instead delivers a value and does not trigger either exceptional column. Direct source `@throw` inside `@defer` remains unsupported, and these rules do not permit control-flow jumps otherwise forbidden in cleanup. The cleanup behavior described here is for the tested hosted checked path, not a parity claim for older backends or all combinations of jumps and suspensions.

An exception that escapes cancellation cleanup is reported once per escape, in order, even if nobody waits. Diagnostics preserve the original object and available throw location, independently of the task frame; the hosted scheduler reports and releases them outside the cleanup body. A handled error, observed failure or cancelled child does not generate such a report. Diagnostics do not replace the cancellation, become Outcome payloads, or get reported again per waiter. Output format is not a language contract. Future freestanding support would need to consume and release those records before returning idle, even if the platform has no visible output.

### Future receiver, handle, and ABI contracts

**Not implemented or not yet guaranteed as a whole.** The [receiver and cancellation design](../../plans/async_receiver_cancellation_design.md) separates these from the shipped local Outcome and cancellation paths:

- **Value receiver borrowing.** The proposal allows `- async (int)read const` on a struct, directly awaited or used inside direct `outcomeOf:` (redundant parentheses are fine). Borrow the original addressable local or by-value parameter exactly once, without copying or boxing. No temporary, `register`/`volatile`, borrowed `self`, external pointee or field projection initially. No exposed handle or escape through a result, exception, global, callback or `spawn`; reject unprovable lifetimes. On any terminal path, child cleanup must finish before ending the borrow or leaving the parent. Suspension and timeout are not grounds to end it early. This gives a narrow structured borrow, not Rust's general lifetime system or mutable async aliasing. `const` still does not freeze other aliases across suspension.
- **Object receiver lifetime and handle phases.** The proposed full contract retains the original `self` before publishing or queuing, independent of the caller's variable and of `const`, override or `super` dispatch. An unstarted task may be discarded without entering the body or running unregistered cleanup. Start commits once; after startup the scheduler holds execution resources through suspension and cleanup even if the external handle is released, not as an implicit cancel. Cancel-before-entry skips the body. At completion, finish cleanup and callbacks that use `self`, ensure the final result or exception has independent ownership, and release the execution hold before publication. A retained terminal handle then keeps only the cache; a delivered Outcome has its own payload ownership. The cache need not keep `self` unless the payload does, and an object holding its own task can form a cycle. This is the target contract, not permission to save the result of a bare async call or a promise of every capture/dispatch lifetime combination now.
- **Cross-TU Outcome ABI.** A later phase may admit direct by-value calls via shared declarations after a managed final link can prove compatibility of target, normalized `T`, tag/size/alignment, calling convention and active-payload ownership, with the actual selected implementation. Equivalent typedefs do not create a distinct type; a same-width result or same symbol is not enough. It would not open indirect calls, aggregate fields, pointers to Outcomes or shared storage. See the [proposed qualifier/link checks](../objects/README.md#future-object-qualifier-and-linkage-design); ordinary cross-TU `await` on `T` does not require an Outcome ABI.
- **Not provided by this design:** result polling, implicit timeouts, general cancellation masking, resumable `@catch(cancelled)`, arbitrary thread-safe task mutation, or exposed cancellation-diagnostic accessors.
