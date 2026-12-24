# Control flow

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Control flow

Tuzo retains C control flow and adds enumeration, ranges, and switch patterns. `for (T item in collection)` declares a typed binding, `for (auto item in collection)` infers the binding type, and `for (item in collection)` assigns to an existing variable.

```tuzo
for (int i in 1...3) {                 // 1, 2, 3
    NPPrintln(@"{}", i);
}
for (int i in [NPStride from:6 through:0 by:-2]) {  // 6, 4, 2, 0
    NPPrintln(@"{}", i);
}
```

### Ranges and strides

`...` includes the upper bound and `..<` excludes it. Both lower directly to scalar loops without creating a Foundation object. Use `NPStride` when you need an explicit step, including a negative step for descending traversal.

- `to:` excludes the endpoint. `through:` allows the endpoint but yields it only if the step lands on it. For example, both `[NPStride from:1 through:8 by:2]` and `[NPStride from:1 through:7 by:2]` yield `1, 3, 5, 7`.
- A zero step or a step pointing away from the endpoint produces an empty sequence. If the start equals the endpoint and the step is nonzero, `to:` yields nothing and `through:` yields the start once.
- `strideFrom:end:by:inclusive:` is the public general-purpose factory. Use it when endpoint inclusion is decided at runtime (`YES` works like `through:`, `NO` like `to:`); otherwise prefer the named forms.

`NPStride` is an ordinary heap-allocated `NPObject` subclass, not an inline value type. Its factory methods return autoreleased object references. The loop computes elements on demand and does not materialize an array; `for-in` evaluates the stride expression once. An integer binding takes an unboxed `long long`. Binding to a narrower integer type follows the same conversion as initializing a variable of that type from a `long long`, or assigning to it if the variable already exists. `for-in` adds no range check; use `long long` to avoid narrowing. An `NPNumber` binding receives a boxed value instead. Where collection `auto` bindings are supported, `auto` infers `long long` for `NPStride`.

**One traversal syntax does not require one execution strategy.** The current stride path requires the resolved static class to be exactly `NPStride`. A subclass in its own static type does not qualify merely by inheritance, and erasing the type to `id` does not qualify either. There is no iteration protocol or built-in capability marker involved. The compiler sends `strideHasIndex:` and then `longLongAtIndex:` or `strideObjectAtIndex:` through normal method dispatch, without reading instance fields directly or depending on their layout for traversal. Ordinary indexed objects use `count` and `objectAtIndex:`. See the [range and stride examples](../../../tests/golden/30_for_in/for_in_test.tuzo).

### Switch patterns and deferred cleanup

Object-value and type patterns in `switch` use Foundation comparisons alongside ordinary C `case` labels where supported. `@defer { ... }` schedules cleanup when the enclosing scope exits.
