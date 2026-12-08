# Control flow

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Control flow

Tuzo retains C control flow and adds enumeration, ranges, and switch patterns. `for (T item in collection)` declares a typed binding, `for (auto item in collection)` infers the binding type, and `for (item in collection)` assigns to an existing variable.

```tuzo
for (int i in 1...3) {                 // 1, 2, 3
    NPPrintln(@"%d", i);
}
for (int i in [NPStride from:6 through:0 by:-2]) {  // 6, 4, 2, 0
    NPPrintln(@"%d", i);
}
```

`..<` excludes the upper bound. `NPStride` uses `to:` for an exclusive endpoint and `through:` for an inclusive endpoint. See [range and stride examples](../../../tests/golden/30_for_in/for_in_test.tuzo). Object-value and type patterns in `switch` use Foundation comparisons alongside ordinary C `case` labels where supported. `@defer { ... }` schedules cleanup when the enclosing scope exits.
