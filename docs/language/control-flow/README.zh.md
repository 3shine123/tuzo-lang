# 控制流

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 控制流

Tuzo 保留 C 的控制流，并提供枚举、区间和 `switch` 模式。`for (T item in collection)` 声明指定类型的变量，`for (auto item in collection)` 推导变量类型，`for (item in collection)` 给已有变量赋值。

```tuzo
for (int i in 1...3) {                 // 1, 2, 3
    NPPrintln(@"%d", i);
}
for (int i in [NPStride from:6 through:0 by:-2]) {  // 6, 4, 2, 0
    NPPrintln(@"%d", i);
}
```

`..<` 不包含上界。`NPStride` 的 `to:` 不包含终点，`through:` 包含终点。参见[区间与步长示例](../../../tests/golden/30_for_in/for_in_test.tuzo)。在支持的路径上，`switch` 可以用 Foundation 比较实现对象值和类型模式，也可继续使用普通 C `case`。`@defer { ... }` 在所在作用域退出时执行清理。
