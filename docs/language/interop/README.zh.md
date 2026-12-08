# 命名空间、模块与 C 链接

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 命名空间、模块与 C 链接

用 `@namespace Name` 和 `@endns` 定义命名空间，用 `Name::member` 引用成员，或用 `@using` 把命名空间中的名字引入作用域。`.tuzom` 模块用 `@module Support.Values;` 声明点分模块名，用 `@import Support.Values;` 导入，用 `@export` 公开受支持的声明或命名空间。模块与命名空间彼此独立。解析和导出示例见[模块测试](../../../crates/tuzoc/tests/modules.rs)。

`extern "C"` 控制链接方式，与模块可见性无关。可以引入 C 声明，并按需传入 `.o` 或 `.a`。生成 C 的路径可用 `-emit-bridge-header` 生成供 C 调用的包装。编译器 ABI 变化时，应一起重建生成的头文件和库。
