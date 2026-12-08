# ARC, exceptions, and async

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## ARC, blocks, and exceptions

ARC inserts object retain and release operations. Use `@autoreleasepool` to bound the lifetime of autoreleased values and `@noarc` when a scope explicitly manages reference counts. Raw C allocations follow their own lifetime rules.

Blocks use `^` and can capture surrounding values. A simple block is `int (^square)(int) = ^int(int x) { return x * x; };`. Escaping blocks, captures, and ARC interactions depend on backend support.

`@throw expr;` raises an exception. Use `@try`, `@catch`, and `@finally` to handle it. A trailing `throws` or `throws(ErrorType *)` declares that a function or method can allow an exception to escape. The default checked exception backend propagates exceptions through compiler-inserted checks. The legacy source-to-C pipeline offers `-eh legacy` for setjmp/longjmp. See the [exception backend documentation](../../plans/architecture.md).

## Async functions and methods

Declare a function as `async int compute(int n)` or a method as `- (async int)compute:(int)n`. The declared result is the value obtained by `await`. A body may complete without suspending. Await async calls or use the explicit task APIs where supported. Parenthesize an `await` expression used as a message argument or receiver.

```tuzo
async int twice(int n) {
    return n * 2;
}

async int main(void) {
    int result = await twice(21);
    return result != 42;
}
```

Hosted `async int main` also accepts `(int argc, char **argv)` and preserves the ordinary C entry ABI. Its result becomes the process exit status. Async `main` is unavailable in freestanding builds. See [async semantics](../../plans/async_semantics_v1.md) and the [entry-point contract](../../plans/architecture.md).
