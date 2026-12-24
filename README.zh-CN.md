[English](README.md)

<div align="center">

<img src="docs/assets/logo/tuzo_tree_rings.svg" alt="Tuzo 标志" width="160">

# Tuzo编程语言

Tuzo 是一门以 Objective-C 语法为基础、可与 C 互操作的静态编译语言。它沿用熟悉的对象与消息写法，并在此基础上扩展了现代语言特性。Tuzo 也有选择地借鉴了 C++、Java、C#、Swift 和 Go 的部分语法与语义模型。

[语言指南](docs/language-guide-zh.md) · [示例](examples/) · [路线图](ROADMAP.md)

</div>

## Tuzo 是怎么来的

我一直在想：**能不能把 Objective-C 式的消息语法带进更底层的系统开发？** 我甚至幻想过用这套语法给开发板写裸机程序。那还只是一个设想；目前我实际验证过的是用 Tuzo 开发操作系统内核。

我喜欢 Objective-C 的方括号，不只是因为它长得不一样。消息一眼就能看出是发给谁的，选择子还能把参数的意思直接写在调用处。比如，想象一下内核在准备启动一个进程（这里的接口仅作语法示意）：

```tuzo
[process setName:"init"];

[[process addressSpace] mapPage:stackPage
                             at:stackTop - pageSize
                    permissions:PageRead | PageWrite];

[scheduler enqueue:[process mainThread] withPriority:NormalPriority];
```

第一句一眼就能看出是给哪个对象起名字。第二句从里往外读：先取得进程的地址空间，再把栈页映射进去；地址计算和按位或用的还是普通的 C。第三句把一条消息的返回值直接用作另一条消息的参数：取得进程的主线程，再把它加入调度队列。

可看着 Objective-C 逐渐淡出主流，我总觉得有点可惜。有些语法明明还可以变得更顺手，而它那套为动态性而生的运行时，对我想写的底层系统代码来说又太重了。我反复琢磨：能不能保留这种好读的消息语法，把该现代化的地方重新设计一遍，又不用带上整套动态运行时？

想来想去，最后索性「一气之下」，自己设计了 Tuzo。

**Tuzo 是一门编译型、静态类型的 C 超集语言。它保留 Objective-C 式的消息表达力，但方法调用在编译期确定，不依赖庞大的动态运行时。** 大部分合法的 C 代码也是合法的 Tuzo 代码；`tuzoc` 可以直接编译 C 源文件，也能自行解析 C 头文件。尽可能完整地支持 C23，是 Tuzo 持续推进的目标。

## Hello, Tuzo!

```tuzo
#include <stdio.h>
@import Foundation;

int main(void) {
    char name[64];
    printf("请输入你的名字：");
    if (scanf("%63s", name) != 1) return 1;
    NPPrintln(@"你好，{}！", name);
    return 0;
}
```

构建和运行方法见[快速开始](#快速开始)。

## 看一眼 Tuzo

下面的程序累加 1 到 3 并打印结果。在普通的 C `main` 中，可以用 `@using` 引入的短名 `Counter` 来引用 `Demo::Counter`，另一个类则直接写成全名 `Demo::Reporter`。

```tuzo
#import <Foundation/Foundation.htu>

@namespace Demo
    @interface Counter : NPObject {
        int _total;
    }
    - (int)add:(int)amount;
    @end

    @implementation Counter
    - (int)add:(int)amount {
        _total += amount;
        return _total;
    }
    @end

    @interface Reporter : NPObject
    + (void)printTotal:(int)total;
    @end

    @implementation Reporter
    + (void)printTotal:(int)total {
        NPPrintln(@"Total: {}", total);
    }
    @end

@endns

@using Demo::Counter;

int main(void) {
    Counter counter = [[Counter alloc] init];
    auto total = 0;
    for (int n in 1...3) {
        total = [counter add:n];
    }
    [Demo::Reporter printTotal:total];
    return 0;
}
```

将这个示例保存为 `counter.tuzo`。[构建编译器](#快速开始)后，在仓库根目录运行以下命令。程序会输出 `Total: 6`。

```sh
./tools/build-foundation-lib.sh
target/debug/tuzoc run counter.tuzo
```

## 语言亮点

- **对象与协议。** 用 `@interface` 和 `@implementation` 定义类，用 `@protocol` 描述接口契约；类别可以为现有类添加方法，属性可以声明访问器。类名如 `Counter` 表示对象引用，`Counter *` 表示指向该引用的指针。不允许覆写的方法可标记为 `final`。[对象指南](docs/language/objects/README.zh.md)
- **静态类型推导与泛型。** 用 `auto` 从初始化表达式推导类型，用 `NPArray<NPString>` 这样的容器保留元素类型，也可以定义在编译期特化的泛型。[对象与泛型指南](docs/language/objects/README.zh.md)
- **区间循环与清理。** 用 `for … in` 遍历集合或区间：`1...3` 包含 `3`，`1..<3` 则不包含。用 `@defer` 在离开作用域时执行清理。[控制流指南](docs/language/control-flow/README.zh.md)
- **ARC、Blocks 与异步。** 对象引用有强弱之分，Blocks 可以捕获外部值；函数和方法都能使用 `async`、`await`，托管环境还支持异步 `main`。Tuzo 也支持 checked 异常处理。[运行时指南](docs/language/runtime/README.zh.md)
- **C 互操作与模块。** 可导入 C 头文件，把 C 和 Tuzo 代码链接到同一个程序。用命名空间、命名模块和显式导出组织 Tuzo API，需要 C 链接的接口可声明为 `extern "C"`。[互操作指南](docs/language/interop/README.zh.md)
- **Foundation 与开发工具。** Foundation 提供字符串、集合、JSON 和任意精度整数。项目还提供 VS Code 扩展、语言服务器和 LLDB 调试辅助工具。[Foundation 指南](docs/language/foundation/README.zh.md) · [工具指南](docs/language/tooling/README.zh.md)

## 快速开始

**构建依赖**

- **稳定版 Rust 和 Cargo**：从源码构建 `tuzoc` 编译器。
- **Clang 和系统 C 工具链**：需要 C 标准库头文件、链接器和归档工具 `ar`。Cargo 会一并编译 Tuzo 的 C 运行时 `libtuzo.a`。Apple Silicon 上默认由内嵌 LLVM 生成机器码，由系统链接器生成可执行文件。macOS 上可用 `xcode-select --install` 安装系统 SDK 和命令行工具；Linux 上安装 Clang 及发行版提供的 C 开发工具和 libc 头文件。
- **Bash**：用于运行 Foundation 构建脚本。`hello.tuzo` 不需要 Foundation；`counter.tuzo` 则需要先用 `./tools/build-foundation-lib.sh` 单独构建 Foundation 静态库。

确认 `rustc`、`cargo` 和 `clang` 已加入 `PATH`。将上面的 Hello 示例保存为仓库根目录下的 `hello.tuzo`，再从该目录运行：

```sh
cargo build
target/debug/tuzoc run hello.tuzo
```

`cargo build` 会生成 `target/debug/tuzoc`。`run` 会编译并运行示例，输出 `Hello, Tuzo!`。要生成独立的可执行文件，可以运行 `target/debug/tuzoc hello.tuzo -o hello`，再执行 `./hello`。

在 Apple Silicon macOS 上，`cargo build` 默认把 LLVM 23 静态链接进 `tuzoc`。从源码构建需要 LLVM 23 开发文件和 `llvm-config`。构建脚本会查找 Homebrew 的 `llvm@23` 或 `PATH` 中的 `llvm-config`，也可以通过 `LLVM_CONFIG` 指定路径。Homebrew 构建通过 `pkg-config` 查找 zstd 静态库。生成的 `tuzoc` 无需单独安装 LLVM。默认的本机编译和 `run` 由内嵌 LLVM 处理，无需链接或调用 Clang。显式选择旧版生成 C 路径时仍使用外部 C 编译器。普通本机程序仍需要 macOS SDK、Apple 工具链头文件和系统链接器，调试包由 `dsymutil` 生成。可用 `cargo build -p tuzoc --no-default-features` 构建外部驱动版本。发布版构建和安装方法见[构建与安装指南](docs/language/getting-started/README.zh.md)。

### 从仓库一键安装

在 macOS 或 Linux 上装好上述依赖后，可运行[根目录安装脚本](install.sh)。以下命令不需要管理员权限，也不会把头文件复制到系统目录：

```sh
./install.sh "$HOME/.local/tuzo" "$HOME/.local/tuzo/include"
export PATH="$HOME/.local/tuzo/bin:$PATH"
tuzoc run hello.tuzo
```

脚本会构建发布版编译器和 Foundation，并安装 `tuzoc`、两个静态库、头文件和 Shell 补全文件。直接运行 `./install.sh` 默认使用 `/opt/tuzo` 和 `/usr/local/include`，安装前缀须可写。发布包自带的同名脚本直接安装打包产物，不从源码构建。

## 仓库工具

- [构建 Foundation](tools/build-foundation-lib.sh)：`./tools/build-foundation-lib.sh -j 8` 生成 `target/foundation/libtuzofoundation.a`，供导入 `Foundation.htu` 的程序链接。先构建 `tuzoc`，或通过 `TUZOC` 指定编译器。
- [启动 VS Code 扩展开发宿主](tools/run-vscode-extension.sh)：`./tools/run-vscode-extension.sh` 另开一个窗口，加载当前检出的 Tuzo 扩展。需要 VS Code 的 `code` 命令和 Cargo。
- [用 LLDB 调试](tools/tuzo_lldb.py)：用 `tuzoc -pipeline legacy -g -np-map app.tuzo -o app` 构建，从仓库根目录在 LLDB 中打开可执行文件。运行 `command script import tools/tuzo_lldb.py` 和 `tuzo-load app.tuzo.map` 后，用 `tuzo-breakpoint app.tuzo:12` 设置源码断点。
- [更新 C 属性表](tools/scrape_clang_gcc_attrs.py)：`python3 tools/scrape_clang_gcc_attrs.py` 获取 Clang 和 GCC 文档并重新生成编译器属性表。`--offline` 使用缓存。这是维护工具，普通构建不需要运行。

## 对象引用与 C 指针

Tuzo 现在统一用普通的 `类型名 变量名` 声明值和对象引用。旧写法下，接手陌生类型时容易遇到两个问题：读代码时要弄清它是值语义还是引用语义，写声明时还得据此决定要不要加 `*`。现在用 `Counter counter` 声明对象引用，显式的 `*` 统一表示多一层指针，例如 `Counter *slot`。结构体值和 C 指针的含义不变。详见语言手册的[对象引用与值类型](docs/language/objects/README.zh.md#对象引用与值类型)，其中包含迁移示例。

## Objective-C 语法与消息派发

Tuzo 兼容 Objective-C 的类声明、协议声明和方括号消息发送等语法形式，并有自己的运行时和对象模型。

编译器为虚方法调用确定虚表槽位，运行时从接收者的虚表取出该槽位上的实现。这样既支持方法覆写，也省去了运行时的选择子查找。部分依赖这种查找的 Objective-C 动态派发特性因此不可用。[对象指南](docs/language/objects/README.zh.md)

## 探索项目

- [JSON 编辑器](examples/01_JSONEditor/)和 [LibUI 示例](examples/03_LibUI/)展示了如何调用 C 图形界面库，[ncurses 示例](examples/02_ncurses/)展示了如何使用 C 终端库。[SDL2 图片查看器](examples/05_SDL2/)用 Tuzo 对象管理窗口与纹理，用值类型计算预览尺寸，直接读取 SDL2 公共头文件，无需 C 桥接。安装 SDL2 后，可运行 `bash examples/05_SDL2/run_sdl2_image.sh` 查看样图，也可传入自己的 BMP 路径。
- 编译器默认使用 LLVM。可以用 `tuzoc -rewrite-tuzo` 查看生成的 C，也可以用 `tuzoc -S -emit-llvm` 查看 LLVM IR。[编译指南](docs/language/getting-started/README.zh.md)
- Tuzo 仍在开发中，目前支持部分 C23 特性，各编译路径的功能覆盖也有差异。[TUIR 待支持清单](docs/tuir_pending_support.md) · [路线图](ROADMAP.md)

## 项目如何开发

作者与 AI 都参与了 Tuzo 的语法设计和技术决策。个人能投入的实现精力有限，作者借助 AI 把这些语言设计想法做成了可以运行的编译器。项目的实现工作几乎都由 AI 完成。

欢迎更多开发者参与人工代码审查，尤其是核对编译器和运行时的行为。发现问题可以提交 Issue，也欢迎贡献修复、测试或新功能。

## 许可证

[Apache License 2.0](LICENSE) · [版权声明](NOTICE) · [源码来源记录](PROVENANCE_CHINESE.md)
