# 文件、导入与编译

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 构建与安装

`cargo build` 生成 `target/debug/tuzoc`。要构建优化版编译器，运行 `cargo build --release`，使用 `target/release/tuzoc`。构建会在可执行文件旁生成 `install.sh`，在该目录运行它即可安装编译器、运行时库和头文件。默认安装前缀是 `/opt/tuzo`，也可用 `./install.sh "$HOME/.local"` 指定其他前缀。将安装后的 `bin` 目录加入 `PATH`，或在下文命令中直接使用构建目录里的编译器。

## 文件、导入和编译

用 `.tuzo` 编写实现和可执行代码，用 `.htu` 共享类接口、协议、`typedef` 和结构体等声明。用 `#import` 导入 Tuzo 头文件；`.htu` 不单独编译。也可以用 `#include` 引入 C 头文件，并链接 C 目标文件和库。

普通编译和 `tuzoc run` 默认使用 TUIR 和 LLVM。用 `-pipeline legacy` 显式选择生成 C 的编译路径，用 `-rewrite-tuzo` 查看它生成的 C，或用 `-S -emit-llvm` 查看 LLVM IR。两条路径的功能和目标平台覆盖不完全相同。

```sh
tuzoc main.tuzo helper.tuzo -o app
tuzoc -pipeline legacy main.tuzo -o app
tuzoc -rewrite-tuzo main.tuzo -o main.c
tuzoc -S -emit-llvm main.tuzo -o main.ll
```

默认源语言方言是 C23；用 `-std=c17` 选择 C17 兼容解析。目前已覆盖部分 C23 特性，包括 `_BitInt`、`nullptr`、固定底层类型的枚举和 `constexpr`。具体语义和后端覆盖见 [C 语法实测与 TUIR 待支持清单](../../tuir_pending_support.md)和[前端能力矩阵](../../plans/c_frontend_capability_matrix.md)，目标限制与构建细节见[架构文档](../../plans/architecture.md)。
