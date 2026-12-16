# Tuzo 语言指南

[English](language-guide.md) · [项目 README](../README_CHINESE.md)

Tuzo 兼顾 C 互操作，采用 Objective-C 风格的消息语法，并拥有自己的对象模型和自动引用计数（ARC）。对于名为 `Foo` 的类，`Foo` 表示对象引用，`Foo *` 表示指向该引用的指针；结构体值、显式 C 标签、ARC 所有权和 `alloc` 语义保持不变。本指南假定你熟悉 C。先[从源码构建](../README_CHINESE.md#快速开始)，再试下面的示例。

## 章节

1. [文件、导入与编译](language/getting-started/README.zh.md)
2. [对象、类型推导与泛型](language/objects/README.zh.md) · [统一的值与引用声明](language/objects/README.zh.md#对象引用与值类型) · [值语义与值类方法](language/objects/README.zh.md#值语义与值类方法)
3. [Foundation 与标准输入输出](language/foundation/README.zh.md) · [输出格式](language/foundation/README.zh.md#标准输入输出) · [NPScanf](language/foundation/README.zh.md#用-npscanf-读取标准输入) · [NPScanner](language/foundation/README.zh.md#用-npscanner-解析字符串)
4. [控制流](language/control-flow/README.zh.md)
5. [ARC、异常与异步](language/runtime/README.zh.md)
6. [命名空间、模块与 C 链接](language/interop/README.zh.md)
7. [工具与延伸阅读](language/tooling/README.zh.md)
