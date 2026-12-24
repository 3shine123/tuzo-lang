# 控制流

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 控制流

Tuzo 保留 C 的控制流，并提供枚举、区间和 `switch` 模式。`for (T item in collection)` 声明指定类型的变量，`for (auto item in collection)` 推导变量类型，`for (item in collection)` 给已有变量赋值。

```tuzo
for (int i in 1...3) {                 // 1, 2, 3
    NPPrintln(@"{}", i);
}
for (int i in [NPStride from:6 through:0 by:-2]) {  // 6, 4, 2, 0
    NPPrintln(@"{}", i);
}
```

### 区间与步长

`...` 包含上界，`..<` 不包含上界。两者都直接生成标量循环，不创建 Foundation 对象。需要显式指定步长时，使用 `NPStride`；降序遍历使用负步长。

- `to:` 排除终点。`through:` 允许取到终点，但只有步进恰好到达终点才会产生该值。例如，`[NPStride from:1 through:8 by:2]` 和 `[NPStride from:1 through:7 by:2]` 都产生 `1, 3, 5, 7`。
- 零步长或步长方向背离终点时，结果为空序列。起点等于终点且步长非零时，`to:` 不产生元素，`through:` 只产生一次起点。
- `strideFrom:end:by:inclusive:` 是公开的通用工厂。需要在运行时决定是否包含终点时可用它：`YES` 对应 `through:`，`NO` 对应 `to:`；否则优先使用这两个命名更明确的入口。

`NPStride` 是普通的堆分配 `NPObject` 子类，不是内联值类型；工厂方法返回自动释放的对象引用。循环按需计算元素，不会物化数组。`for-in` 只求值一次步长序列表达式。整数绑定直接取未装箱的 `long long`。绑定到更窄的整数类型时，遵循用 `long long` 初始化该类型变量的普通转换规则；若绑定已有变量，则遵循普通赋值的转换规则。`for-in` 不额外检查范围；要避免窄化，可使用 `long long`。绑定到 `NPNumber` 时则取得装箱后的对象。在支持集合 `auto` 绑定的路径上，`NPStride` 的 `auto` 推导为 `long long`。

**统一遍历语法，不要求统一底层执行策略。** 当前只有解析后的静态类恰好为 `NPStride` 才会走步长遍历分支。静态类型是子类时，不会仅凭继承进入该分支；擦除成 `id` 也不会进入。这里没有使用迭代协议或内建能力标记。编译器按普通方法派发调用 `strideHasIndex:`，再调用 `longLongAtIndex:` 或 `strideObjectAtIndex:`，不直接读取实例字段，遍历也不依赖这些字段的布局。普通可索引对象则走 `count` 和 `objectAtIndex:`。参见[区间与步长示例](../../../tests/golden/30_for_in/for_in_test.tuzo)。

### Switch 模式与延迟清理

在支持的路径上，`switch` 可以用 Foundation 比较实现对象值和类型模式，也可继续使用普通 C `case`。`@defer { ... }` 在所在作用域退出时执行清理。
