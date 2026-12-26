# 命名空间、模块与 C 链接

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 命名空间、模块与 C 链接

用 `@namespace Name` 和 `@endns` 定义命名空间，用 `Name::member` 引用成员，或用 `@using` 把命名空间中的名字引入作用域。`.tuzomodmap` 负责把头文件和实现源归入点分模块；源码继续用 `@import Support.Values;` 导入模块。

```text
package Acme {
    module Core {
        header "Core/Core.htu"
        source "Core/Core.tuzo"
        export *
    }
    module Tools {
        header "Tools/Tools.htu"
        source "Tools/Inspect.tuzo"
        use Core
        export Core
    }
}
```

路径相对于清单文件。`header` 提供可导入接口，`source` 是实现编译输入；`private header`、`textual header`、`umbrella header` 和 `exclude header` 用于细分头文件处理。`use` 声明当前模块的依赖；`export *` 重导出所有依赖，`export Core` 只重导出指定依赖。包名是显式身份，同包兄弟模块不会因此自动互相依赖。编译已映射 source 时，`tuzoc` 会加入同一模块的其他实现源并按物理文件去重，不会混入兄弟模块；最终构建目标应显式组合所需模块。命名空间仍由源码控制。校验规则见[模块映射契约](../../plans/package_identity_design.md)，解析与导出示例见[模块测试](../../../crates/tuzoc/tests/modules.rs)。

`extern "C"` 控制链接方式，与模块可见性无关。可以引入 C 声明，并按需传入 `.o` 或 `.a`。生成 C 的路径可用 `-emit-bridge-header` 生成供 C 调用的包装。编译器 ABI 变化时，应一起重建生成的头文件和库。

### C23 声明与兼容性

Tuzo 默认采用 C23，使用 `-std=c17` 可选择 C17。以下遵循 C 的声明规则，不是 Tuzo 的接收者或任务规则。依赖特定后端或目标前，请参考[前端能力矩阵](../../plans/c_frontend_capability_matrix.md)。

- **枚举与声明符。** `enum Mode : unsigned char { Off, On } current, next;` 定义一个类型，并在所在作用域声明两个对象。匿名形式 `enum : unsigned char { Idle, Busy } state;` 同样为 `state` 保留枚举类型。尾随对象遵循正常的块作用域遮蔽。固定底层类型决定表示；同一标签的后续声明必须一致，不能混用固定与非固定形式。固定底层类型语法需要 C23。
- **弃用枚举项。** 枚举项可写 `[[deprecated]]`，如 `enum Mode { Old [[deprecated]], New };`。使用处会告警，也包括受检查的常量表达式，如 `constexpr` 初值、数组界限、`case`、`static_assert` 和其他枚举项初值。告警跟随绑定，同名局部变量 `Old` 不会继承属性，名字本身不保留。
- **`constexpr` 对象。** `constexpr int count = 7;` 需要常量初始化器，对象隐含 `const`。编译器能判定结果时，会检查初值能否用目标类型精确表示；已覆盖受支持的整数运算、默认舍入下有限 `float`/`double` 的四则运算，以及读取 `constexpr` 聚合中已知、已初始化的标量成员。先按表达式的 C 转换规则求值，再检查目标类型；花括号和指定初始化符决定检查哪个子对象。这不是完整的翻译期浮点或整数常量表达式支持。
- **`typeof` 与 `typeof_unqual`。** `typeof` 保留顶层限定符；`typeof_unqual` 去掉操作数类型顶层的 `const`、`volatile` 和 `restrict`，不去掉指针内层限定或新声明上显式写出的限定符。操作数不能直接指定位域；由位域计算普通值的表达式不受此规则禁止。块内 typedef 按使用位置绑定，遵循 C 的遮蔽规则。在 LLVM 支持的自动 VLA 声明中，`typeof` 可以复用已捕获的界限，但不共享原数组的存储；变长修饰类型的操作数可求值，非变长修饰类型的表达式操作数不求值。支持范围取决于声明符形态。这是 C 类型限定，不是对象级不可变保证。
