# Tuzo 当前架构

> 本文是当前架构的**唯一事实来源**，面向新贡献者。
> 历史决策与迁移过程见：`docs/plans/stable_slots_plan.md`（stable slots / multi-TU 迁移史）、`docs/plans/arc_intern_uaf.md`（ARC intern UAF 修复记录）。
> 用户向文档见 `README.md` / `README.zh-CN.md`。

> **Tuzo = Objective-C 语法 + C++ 式静态编译+ ARC。** 动态派发的缺席是特性而非缺失：所有消息在编译期解析为 vtable 槽位，`id` 上的鸭子派发靠**全程序统一 vtable 布局**实现。这个身份决定了一切后续规则：vtable 的稳定槽位（R1）、owner/弱 stub（R2）、启动期 `__sig` 校验（R3）、ivar 布局签名（R4）、`.slots` 清单（R6）都不是"奇怪的规矩"，而是这个静态模型的直接推论。

## 1. 编译流程

普通编译和 `run` 默认使用 TUIR → LLVM；构建失败不会自动回退。`-pipeline legacy` 显式选择生成 C 路径，`-rewrite-tuzo` 仍直接输出该路径的 C。`-tuir-backend c` 和 `-emit-c` 使用的是另一个能力较窄的 TUIR → C 适配器。两条主路径尚未达到功能和目标平台对等。`./test_all.sh -j8` 显式使用 TUIR → LLVM 编译集成用例。

macOS arm64 上，启用进程内 LLVM 的 `tuzoc` 默认直接调用 Apple `ld` 生成本机可执行文件。源码使用默认目标和工具链时走这条路径。显式 `TUZO_CC` 或 `-backend` 保留 C 驱动选择，`-native-link` 可强制使用原生链接。独立 `-x tuir` 与 `-x llvm-ir` 的可执行文件也直接由 Apple `ld` 链接。原生链接接受 `-e <symbol>`，并在 `-ffreestanding` 下接受 `-static`。

生成 C 路径的流水线（Rust，`crates/`）：

```text
.tuzo/.htu 源文件
  → 预处理（#import 内联、C 轨道分离）
  → lexer / parser → CST
  → elaborator（@interface/impl 匹配、协议合并）
  → binder（符号表、selector 注册、协议方法传播）
  → 各降级 pass（eh desugar → defer splice → pattern-switch → autotype 解析 → ARC 注入 → checker）
  → codegen → C99
  → C 编译器（clang/gcc）→ .o → 链接 libtuzo.a (+ libtuzofoundation.a)
```

要点：

- **无运行时消息派发**——没有 `objc_msgSend`，全部方法是静态 vtable 派发，选择子在编译期解析为槽位索引。
- checker 默认开启（协议一致性、类型兼容、格式串检查等）；`-fno-checker` 可关。
- EH 默认后端 `checked`（见 §9）。
- 链接期自动带上 `libtuzo.a`（运行时）与 `libtuzofoundation.a`（若找到，见 §7）。
- 初期 TUIR 实验快照（下文为历史能力记录，不是当前支持清单）：`-pipeline tuir -tuir-backend c|llvm` 从共享前端生成标量 TUIR，再输出 C 或 LLVM IR，并通过本机工具链生成对象或可执行文件；`-emit-c` / `-emit-llvm` 只输出后端文本，`-c` 只输出对象。当前支持单源 TU、i32/bool 局部值、分支、普通/递归调用及受限外部 C 函数，可链接独立 `.o/.a`；支持 `while` / `do/while` / `for`、嵌套 `break` / `continue` 与 `&&` / `||` 短路 CFG；`int.convert` 显式表达 i32 ↔ i8 ↔ bool 转换（i8 为有符号 8 位：`sext`/`trunc`；整数转 bool 按非零归一，bool 转整数零扩展），cast、条件、短路操作数、赋值、实参与返回都在 builder 阶段显式插入。plain `char` 局部/形参/返回、字符常量与字符串下标值已接入（读取与算术按 C 提升 `sext` 到 i32，赋值/返回截断；`-x` 展开为 `0 - x`），`unsigned char` 与 `u8'c'` 字面量明确拒绝。另支持普通指针切片（含 `void *`）：指针局部变量、`&局部变量`、`*p` 读写、指针形参/返回、指针相等与同型指针关系比较、指针加减整数与 `p[i]` 下标（`ptr.offset` 直接落为 `getelementptr inbounds`，无边界检查）、`ptr<void>`、`null.ptr` 空指针常量与 `ptr.cast`（`void *` ↔ 对象指针的隐式转换及源码显式指针强转；指针作条件按 C 语义与 null 比较），以及 i32/指针签名（含 `void *` 参数与指针结果）的外部 C 调用（指针差值与 `void *` 算术仍拒绝）。函数地址与间接调用已接入：函数设计符与 `&f` 在 builder 中成为 `fn.address`（LLVM 侧直接使用裸符号，不产生指令），函数指针局部/形参/初始化/赋值/实参、同签名相等比较、空指针比较与 `call.indirect` 已差分验证；仅 LLVM，C 后端显式拒绝。O1 对象消息切片（仅 LLVM）已接入：声明式 Foundation（`#import <Foundation/Foundation.htu>`）+ 预编译库模式，本 TU 拥有 `@implementation` 的 class 输出强 metadata 与 weak 方法定义，非 owner class 引用库中的 `extern` 强定义；对象消息降低为 nil 保护 + `isa` + `NPClass.vtable` + 槽 `3 + slot` + `call.indirect`（静态槽派发，无按名查找），`nil` 接收者只求值接收者表达式、实参与非 nil 分支一起留在调用块内（与 C 的条件求值一致）；`SEL` 按值传 `{ ptr<i8>, i32 }`，`id`/`instancetype` 映射为 root class 指针；槽序优先采用 `--slots` manifest（预编译库冻结前缀），无 manifest 时公共段在前、段内按去冒号键排序。`+` 方法实现、`super` 发送、property/`@synthesize`、category、ARC、EH/async/defer、结构体/浮点 ivar、variadic 与 unity 模式（`Foundation.tuzo`）均显式拒绝。O1 Block 捕获切片（仅 LLVM）已接入：块字面量在创建函数内构造 clang Blocks ABI 子集（32 字节头、`_NSConcreteStackBlock`、无 signature/copy-dispose 的 descriptor `{0, size}`），按值捕获 i32/i8/bool/指针（含对象指针与 `self`），每个 literal 生成 internal invoke thunk；`call.block` 从偏移 16 取 invoke 并静态签名调用，void 结果只允许语句位置；`__block`、struct/Block 捕获、嵌套 literal、返回/存入 ivar 或全局、async block 显式拒绝，不生成 `_Block_copy`/`_Block_release`。与 clang `-fblocks` 参考程序（含经 `_Block_copy` 的跨语言回调）差分一致；C 后端继续拒绝 Block 类型与 `call.block`。新增抽象切片须满足 `docs/plans/tuir_spec.md` §3.6 的零成本准入契约。C 字符串字面量以 `i8` 静态字节段（`data @gN bytes [...]`）与 `global.address` 接入，可赋给 `const char *` 局部或作为 `ptr<i8>` 实参（`puts("…")` 已差分验证）；`unsigned char`、更宽整数、`sizeof` 与 mixed-signedness 转换仍未接入。命名 struct（非 union、非匿名 typedef）以 `Type::Struct { name, fields }` + `field.address` 接入：局部结构体、指向结构体的指针、`.`/`->` 字段读写与嵌套字段地址可用，LLVM 后段输出 `%tN = type { ... }` 与字段 GEP（clang 差分已验证）；union、匿名 typedef 结构体、位域/字段属性、数组/函数指针字段、结构体初始化器、整体结构体赋值、按值结构体函数签名与递归布局均明确报错。完整的 C 整数种类（char 提升、long/unsigned、usual arithmetic conversions、target layout）、高级对象语义、一般指针、EH/async 及跨目标仍未接入，能力不足时明确报错。新增能力优先落在 LLVM 后端；`TUIR → C` 保留已验收切片，暂不扩展。TUIR 链接模式与 C 路径采用同一自动链接策略：优先链接预编译 `libtuzo.a`，声明式 Foundation 客户端自动链接 `libtuzofoundation.a`（`Foundation.tuzo` 内联实现的 TU 不自动链接；用户显式 `-ltuzo`/`-ltuzofoundation` 时不重复）。完整扩展契约见 `docs/plans/tuir_spec.md` §9。

### 1.1 入口 ABI：`async int main`

- **签名**：`async int main(void)`，或 hosted 的 `async int main(int argc, char **argv)`（`char *argv[]` 按 C 参数调整规则等价）。返回类型必须是 `int`；参数只接受这两种形状且必须具名，变参与 `throws` 拒绝。
- **仍是同步 C 入口**：生成的 `main` 保持 `int main(void)` / `int main(int argc, char **argv)` 的 C ABI，编译器在入口内用宿主调度器把根任务驱动到完成，再以根任务的 `int` 结果作为进程退出码（`tuzo_task_await_consume`）。没有第二套入口约定。
- **argc/argv 传帧**：启动前把 `argc` 与 `argv` 指针按值写进根任务帧，任务体里的形参即普通局部值。宿主参数存储活到进程结束，不做深拷贝，也不会悬垂。
- **已验证**：TUIR LLVM 在 `-O0`/`-O2` 下 await 链、`argc`、`argv[i]` 内容、`argv[argc] == NULL`、退出码；`legacy` 生成 C 路径同样支持；普通同步 `main` 的 ABI 与 C11 落空返回 0 不变。
- **freestanding 拒绝**：`-ffreestanding` 下 `async main` 直接报错——裸机调度泵归用户，保留"同步 `main` + 用户显式驱动任务"的契约，不静默回退。
- **重复入口**：同一 TU 出现两个 `main` 定义时，前端在任何状态函数合成之前报两条源位置诊断（后一个 `duplicate definition of the entry point`，前一个 `previous definition ... here`），不再产生 `tuzo_async_state___function_main` 之类的合成符号级噪音；跨 TU 的重复定义仍按链接期重复符号拒绝（每个 TU 独立分析）。

### 1.2 TUIR 的 `-ffreestanding`

`-ffreestanding` 是受支持的编译模式（`Pipeline::no_libc`），与 `legacy` 裸机路径同一契约：

- 编译与链接参数对齐 legacy：`-ffreestanding -fno-builtin -fno-stack-protector -fno-pic -fno-pie -fno-asynchronous-unwind-tables`；x86_64 目标追加 `-mno-sse -mno-mmx -mno-red-zone`。`-nostdlib` **只在链接可执行文件时**加入，`-c`/`-S` 对象/汇编输出不加。
- 跳过 Foundation 与 `libtuzo` 的自动链接（用户自备运行时），显式 `-L`/`-l` 仍原样传递。
- `-c` 对象与 `-S` 汇编可直接产出；实测纯 Tuzo 程序的对象 `nm -u` 为空，引用 `extern` 函数时只留该用户的未定义符号；macOS arm64 上用 `ld -static -e _start start.o probe.o` 可完成**零库**真实链接。macOS 拒绝**运行**静态可执行文件（OS 限制），Linux 可执行链接与运行未在本机验证。
- 明确拒绝：`-ffreestanding` + TUIR C 适配器（`-emit-c` / `-tuir-backend c`）——适配器不保证无 libc；`-ffreestanding` 下异步入口（见 §1.1）；`-arch` 仍未进入 TUIR。
- **目标限制**：原生宿主目标仍包括 Darwin LP64 和 GNU AArch64 LP64。显式 `-target aarch64-none-elf -ffreestanding -c` 支持单源 LLVM ELF 对象；采用 AAPCS64 布局和通用寄存器，不支持浮点运算或浮点 ABI。不进行自动链接、运行或回退至生成 C；启动代码、链接脚本和运行时由调用方提供。ARM64 QEMU 示例使用该目标；其它交叉目标（包括 i386 裸机）不在此支持范围。

## 2. `.htu` / `.tuzo` 语义

| 扩展名 | 角色 | 说明 |
|---|---|---|
| `.htu` | Tuzo 头文件 | 声明：`@interface`、`@protocol`、typedef、struct。只经 `#import` 内联，从不直接编译。 |
| `.tuzo` | Tuzo 实现文件 | 定义：`@implementation`、函数、`int main`。两种用法：① **独立 translation unit 编译**（multi-TU 模式）；② 在 self-contained 模式下被 `#import` **内联**进主文件。 |

`#import` 支持 Tuzo 与 C 头文件：`.htu`/`.tuzo` 在主源预处理中递归内联；C 头文件的 `#include`/`#import` 指令保留给生成的 C，同时由 Rust header 预处理器递归读取，交给 Tuzo parser 建立部分声明索引——typedef 名进入 parser 的类型名表，外部函数原型、非 static 对象与枚举常量进入 checker 的已声明集合（替代对 `-I` 头文件逐个维护白名单）。header 预处理器中的 `#import` 按规范化路径只导入一次，并支持与 `#include` 混用；从 `.htu` 收集的本地引号 C 头文件保留其实际查找路径。宏展开产生的输出保留行/列来源映射，`#line`/`# <n> "file"` 行标记会重编号后续行。当前尚未覆盖所有系统头文件扩展，也未把完整声明类型（参数表、结构布局）注入 checker，索引不标记为完整。tuzoc 总是定义 `__TUZO__` 宏，供需要同时被纯 C 编译器使用的头文件做 `#ifdef` 分支。

`.htu` 头文件在 multi-TU 模式下**必须保留完整 struct 布局**（ivar 区）——因为 Tuzo 面向 C 互操作，`@public` ivar 直访、struct 字段访问、成员函数指针调用都是受支持的用户代码，客户端 TU 需要完整布局，不能把 opaque struct 当默认规则。

### 2.1 值语义 struct 与 Objective-C 风格消息

先声明 `struct EventRing`，再用 `@implementation struct EventRing` 直接定义它的值方法，不需要单独的 `@interface`。编译器按同一限定名匹配此前独立声明的结构体标签；方法定义同时提供当前编译单元可见的签名。`+` 方法通过类型名发送，例如 `[EventRing emptyRing]`；`-` 方法绑定到结构体值，例如 `[ring size]`。普通结构体保留 C 布局、聚合初始化和按值复制。内嵌数组随聚合复制，指针字段复制地址。

- Elaborator 将值实例方法降低为函数，保留方法源位置和结构体标签、选择子元数据。Checker 按接收者的静态类型和选择子解析消息，将接收者地址作为首个参数。值消息使用直接函数调用，省去对象派发、装箱和接收者的 ARC 操作。
- 值实例方法需要可取地址的接收者，`register` 和 `volatile` 接收者会被拒绝。尾随 `const` 使隐式 `self` 为指向只读结构体的指针；可变方法要求可写接收者。同一值方法的声明与定义须使用一致的签名和接收者限定。新布局把已存在的 `final`（仅声明适用）和 `async` 放在返回类型前，签名后放 `const` 与 `throws`；`const` 限定只作用于实例方法 receiver，对象与值语义实例方法均支持。
- LSP 从同一次编译器分析读取值方法和源码位置，显示原选择子、所属结构体与接收者 `const`。源码签名只显示显式参数。

#### 同名值接口契约

- 跨编译单元调用时，在共享 `.htu` 中先定义 `struct EventRing` 的布局，再用 `@interface struct EventRing` 声明公开方法。实现文件导入该头文件，并用 `@implementation struct EventRing` 定义方法。仅在实现里定义的 `+` 和 `-` 方法只供当前编译单元发送。迁移时，在值方法的 `@interface` 和 `@implementation` 后加上 `struct`。更早使用 `for` 的代码还需要删除 `for` 后缀，并统一使用结构体名。
- 同名形式中，`EventRing` 和 `struct EventRing` 在类型位置表示同一个结构体，`EventRing *` 是普通结构体指针。`[EventRing emptyRing]` 通过同名接口查找 `+` 方法；`[ring size]` 仍按值接收者的静态类型查找 `-` 方法。消息接收者位置的同名局部变量或参数按值表达式解析。结构体布局、按值复制和接收者限定沿用既有规则。
- 同一个限定名只能声明一个消息接口。结构体标签可以与绑定到它的值接口同名；同一限定名上的普通对象接口（包括 `@class` 前置声明）与值接口冲突。每个结构体标签仍只绑定一个值接口。多个模块向同一个结构体添加独立接口留待后续设计。
- 声明和实现沿用现有选择子、签名和 `const` 一致性规则。同名接口的 `+` 方法直接调用 `ST_…$CM_…` 函数，只传显式参数；方法体中的 `[self selector]` 静态绑定到当前结构体类型。`-` 方法仍调用 `ST_…$IM_…` 函数。两种结构体方法都不生成对象类元数据或 vtable。接口和实现分离时，两边按相同限定名生成链接符号。

参见[值语义指南](../language/objects/README.zh.md#值语义与值类方法)和 [EventRing 示例](../../tests/golden/67_value_methods/value_receiver.tuzo)。

## 3. self-contained 与 multi-TU 的区别

### self-contained / unity mode

```tuzo
#import <Foundation/Foundation.tuzo>   // 自包含伞头：声明 + 实现全部内联
```

- Foundation 的实现被 `#import` 内联进你的 TU，**无需任何库**。
- 内联进来的实现**不是 main 文件**，其类元数据是**弱符号**（R2 规则，见 §4）。
- 适合单文件、快速试验、兼容旧构建方式。缺点：每个使用 Foundation 的 TU 都复制一份实现，编译慢、体积大。

### precompiled Foundation / multi-TU mode（推荐工程模式）

```tuzo
#import <Foundation/Foundation.htu>   // 纯声明伞头：零实现内联
```

```bash
./tools/build-foundation-lib.sh                    # 构建一次 → libtuzofoundation.a
tuzoc app.tuzo -o app                                # tuzoc 自动找到并链接库
# 或显式：
tuzoc app.tuzo -I include -L target/foundation -ltuzofoundation -o app
```

- Foundation 只在库里存一份；你的 TU 只生成自己的代码 + 弱占位元数据。
- 多个 TU 时用多输入：`tuzoc main.tuzo lib.tuzo -o app`（`.o`/`.a` 也可直接作输入）。
- auto-link 规则：仅**纯声明客户端**自动链库；TU 内联了 Foundation 实现（`Foundation.tuzo`，直接或经导入的 `.htu` 传递）时跳过，避免库的强 vtable 赢得弱合并而触发 `__sig` 中止。

## 4. owner / strong / weak metadata 规则（R2）

「owner」= **该类的 `@implementation` 位于本 TU 的 main 文件**（不是经 `#import` 带进来的）。

| TU 角色 | 生成的类元数据（vtable / meta vtable / `TUZO_CLASS_$_X` / getClass） |
|---|---|
| owner TU | **强符号**（真实表） |
| 纯声明客户端 / 内联方 | **弱桩**（槽位保留，未实现的方法槽为 NULL） |

后果：

- 两个 TU 都在各自 main 文件实现同一个类 → **链接期 duplicate symbol**（这是故意的、清晰的错误；不是运行期错位）。
- 链接时库/owner 的强表胜出，客户端弱桩被合并掉——这就是"纯声明客户端保持弱，正是正确"的原因。
- **不需要任何手动旗标**：`-fstrong-metadata` 已从编译器删除，归属由"谁的 main 文件持有 `@implementation`"自动推导。

## 5. vtable 公共段、私有段与 `__sig` / `__layout_sig`（R1/R3/R4，已完成）

每个类一个 uniform `struct tuzo_vtable`（函数指针数组），布局分两段：

```text
[公共段] 该类在 #import 展开后（即共享 .htu）声明的方法，字母序
[私有段] 仅在本 TU main 文件出现的方法，字母序，追加在尾部
```

- **R1**（字段顺序）：公共段内任意方法的槽位偏移在所有 TU 中一致；私有段只影响自己 TU 的尾部。
- **私有方法**只能在 owner TU 内派发（跨 TU 没有槽位）——把要跨 TU 调的方法写进共享 `.htu`。
- 对象方法的 `@private` / `@protected` / `@public` / `@internal` / `@package` 访问控制，以及 `@internal` ivar 检查，遵循[成员访问契约](method_visibility_contract.md)。访问级别是编译期权限，不改变公共/私有 vtable 段、槽位或跨 TU ABI；`.htu` 声明仍决定跨 TU 可见性。
- `.tuzomodmap` 是 package/module 身份、接口归属、依赖/重导出边和同模块 source 构建输入的事实来源；它不定义库产物或自动链接。完整语法与模块图不变量见[包身份与模块映射契约](package_identity_design.md)。
- `[[tuzo::arc_cleanup]]` 仅用于启用 ARC 的 TUIR → LLVM 主对象接口；它在现有 `dealloc` 调用链返回后按继承层级与字段逆序释放本类强引用字段。该属性不继承，生成 C 与关闭 ARC 的构建拒绝它；用户语义见[ARC 清理指南](../language/objects/README.md#arc-cleanup-after-a-custom-dealloc)。
- **R3**（`__sig` 校验）：启动期签名校验只覆盖**公共段**（本 TU 见到的声明集），允许尾部私有段差异。签名不一致（例如某 TU 的 `.htu` 过期）会大声 abort 并打印双方方法集，而不是静默读错槽位。类别新增协议通过 category TU 的幂等注册合并进 owner 的 `NPClass`；类别方法声明仍必须出现在共享 `.htu`。
- **R4**（`__layout_sig` 校验，ivar 段）：每个类的 vtable 实例额外携带该类的 ivar 段指纹与原始拼写（`. __layout_sig` / `.__layout_text`，结构体里紧跟在 `__sig` 后）。`struct <Class>` 是**扁平** C 结构体（祖先 ivar 按声明顺序内联），所以某个 TU 用过期 `.htu` 编译时，同一个字段在两边偏移不同、读出来是垃圾值。启动期校验把"链接胜出的实例指纹"与"本 TU 编译时的指纹"逐类比较，不一致即 abort 并打印两边的 ivar 列表（如 `Widget < NPObject | int _a | int _b` vs `... | short _a | int _b | int _c`）。
  - 该检查刻意是**运行期**而非链接期：Tuzo 允许"只声明、无任何 `@implementation`"的纯数据类（`tests/golden/01_basics/hello.tuzo` 的 `Student`），链接期无法区分"链接里没有 owner"与"头过期"，会误报；逐类比较只发生在同一个类被两个 TU 同时链接时，因此零误报。
  - 只比较自身 ivar 段 + 超类拼写：祖先的 ivar 由祖先自己的条目比较（能同时见到某个类，就必然同时见到它的超类）。泛型实例同样逐类参与，只被一个 TU 实例化时不产生比较。
- **R2**（实例归属）见 §4。R1/R2/R3/R4 均已落地：多 TU 行为由 `tests/multi_tu/`（19 用例）与 `probes/x5_layout/` 守护，R4 的指纹/发射另有 codegen 单测覆盖。
- **R5**（预编译库如何满足新特化：随包模板清单）：归档里只有它构建时自己 TU 要求的特化。库把模板源码随包分发 —— `tools/build-foundation-lib.sh` 在 `.a` 旁写 `libtuzofoundation.templates`（`root` / `surface` / `template <Class> <Params> <源>.tuzo` / `defined <flat>`）—— 驱动在链接前读 `lib<name>.templates`，对"库已 `defined` 之外"的 demand 以 `--instantiate-only` 只编译该特化（**裸类弱、特化强**，避免客户端空弱桩赢得弱合并），再把生成的 C 一起链接。
  - 没有清单就等于回到旧行为（只能用库里烘焙好的特化），不会新增失败模式。
  - 模板 TU 用与库相同的 `surface`（声明伞头）编译，公共段与 `__sig` 因此与归档一致；这也解释为什么"客户端自己加类方法 + 只 import `.htu`"会撞 R3：那是段差异，与 R5 无关。
  - 验收：`tests/multi_tu/18_lib_template/`（预编译 `.a` + `Bin<NPString>` 跨 TU 自动实例化，抽掉清单即段错误）与 `probes/x6_lib_template/`。
- **R6**（预编译库冻结槽位：随包 `.slots`）：`struct tuzo_vtable` 是**每个 TU 一份统一布局**，所以归档的 selector→槽位分配必须能被客户端复现；否则客户端自己的类一加 selector 就可能移动库类的槽位。这是"静态派发 + 统一布局"的固有代价（C++ 每类独立 vtable 没有这个放大效应，ObjC 靠运行期按名查表绕开），不是实现缺陷。
  - 库构建（`tools/build-foundation-lib.sh`）用 `--slots` 编译每个 TU，并在 `.a` 旁产出 `libtuzofoundation.slots`；驱动在 `-L` 目录发现 `lib<name>.slots` 后，以**只读种子**（`--slots-seed` → `Pipeline::slots_seed`）注入主 TU 与所有子 TU（兄弟 TU、模板实例子进程）。用户不传任何旗标。
  - 语义：种子是**冻结前缀**，客户端新增 selector 一律追加其后；回写只发生在用户自己传 `--slots` 的路径，安装位文件永不被改写（`Pipeline` 只在 `slots_manifest` 上写回，`slots_seed` 只读）。
  - `__sig` 只覆盖"清单 ∩ 本 TU 公共段"（`vtable_sig_segment`），所以追加的尾部 selector 不制造误报；真正无种子的客户端（只带预编译 Foundation、且归档未 pin）仍按 R3 abort —— 预期行为。
  - 验收：`tests/multi_tu/19_ptr_layout/`（库 pin 布局 + 客户端自有类，客户端零布局旗标）与 `probes/x6_lib_template/`（预编译 Foundation + 客户端自有类；抽掉 `.slots` 即 abort 134，补回即 `boxed=hi`）。

### 5.1 实现函数的链接符号 ABI

实现函数链接名以单个 `$` 连接带类别的段，不在整段名称两侧添加 `$`：`N_name` 表示每一级命名空间，`F_name` 表示命名空间函数，`CL_name` 表示所属对象类，`ST_tag` 表示值方法所属的结构体，`IM_base` / `CM_base` 分别表示实例方法 / 类方法的 selector 基名。不加 `tuzo_` 前缀。全局 C 函数与 `main` 保留原名。

源码名称原样保留，包括所有原始下划线：`-[A::B::C hello_world]` 生成 `N_A$N_B$CL_C$IM_hello_world$A_0`。命名空间路径 `A::B` 与单个命名空间 `A__N_B` 现在分别编码为 `N_A$N_B` 与 `N_A__N_B`，两者不同。但不能据此保证全部编码无碰撞：源码 lexer 允许 `$`，含 `$` 的源码名需要额外策略，当前不作保证；泛型名称扁平化也保留既有规则。

每个方法追加 `A_n`，其中 `n` 是总参数数（selector 冒号数），无参方法也带 `A_0`。第二个及以后的每个参数追加 `A_label`，使用原样保留的 selector 标签；后续空标签编码为 `A_`。首个参数不另设空段，因为它的标签已经是 selector 基名。形参变量名不参与 ABI。

| 源码符号 | 实现函数链接名 |
|---|---|
| `TestGeneric::hello` | `N_TestGeneric$F_hello` |
| `A::B::hello` | `N_A$N_B$F_hello` |
| `-[A::B::C hello]` | `N_A$N_B$CL_C$IM_hello$A_0` |
| `+[A::B::C hello]` | `N_A$N_B$CL_C$CM_hello$A_0` |
| `-[C hello]`（全局类） | `CL_C$IM_hello$A_0` |
| `+[C hello]`（全局类） | `CL_C$CM_hello$A_0` |
| `-[C hello:]`（全局类） | `CL_C$IM_hello$A_1` |
| `+[C hello:]`（全局类） | `CL_C$CM_hello$A_1` |
| `-[C hello:add:]`（全局类） | `CL_C$IM_hello$A_2$A_add` |
| `-[C hello:add:withB:]`（全局类） | `CL_C$IM_hello$A_3$A_add$A_withB` |
| `+[C hello::]`（全局类） | `CL_C$CM_hello$A_2$A_` |

定义、原型、调用、函数取地址、vtable 中的实现地址以及桥接头内部实现声明与调用统一使用此编码。C 类型名、metadata 名称与 vtable 槽位继续使用既有规则，包括原有的 `$_`。C 桥接包装保留可读的 `tuzo_Class_selector` 名称；命名空间自由函数的桥接自动导出尚未实现。

C 标识符中的 `$` 是 GNU 扩展，不属于严格 ISO C。clangd 可在 `.clangd` 中加入以下配置，精准关闭美元标识符扩展警告：

```yaml
CompileFlags:
  Add: [-Wno-dollar-in-identifier-extension]
```

本次 ABI 变更后，必须用同一版编译器重建 Foundation 与相关对象文件、库和桥接头，不能混用不同实现符号 ABI 的产物；全局类的方法也在重建范围内。`NPClass` 结构体新增字段（如 `init_instance`）同样是 ABI 变更，必须重建预编译库。

## 6. class metadata：静态初始化

- owner TU 通过**静态 `NPClass` 定义初始化**类元数据（编译期常量，`__data` 段），不依赖运行期构造调用。
- `tuzo_metaInit` 保留为**兼容路径的幂等回填**：仅 self-contained 单 TU 构建（`#import "*.tuzo"` 伞形内联）中，弱合并后真正被执行的那份会补齐静态初始化没覆盖的部分。正常 owner / multi-TU 路径**不依赖**它。
- **字段默认值（`NPClass.init_instance`）**：带 ivar initializer（`autotype _x = ...;` 或显式类型）的类由 owner TU 合成 `static void <flat>__tuzo_init_instance(NPObject *)`，静态 `NPClass` 与 `tuzo_metaInit` 回填都写入 `.init_instance`（回填是整结构体赋值，漏写会清零指针）。`tuzo_alloc` 在 calloc/清零并设置 isa 后沿 `superclass` 链 root→derived 调用；子类默认值可覆盖父类。纯声明客户端不发该函数，字段留 NULL。钩子是普通运行期代码，initializer 不必是 C 常量表达式。

## 7. Foundation 构建方式

预编译库由 `tools/build-foundation-lib.sh` 以**逐 TU wrapper** 方式构建：

1. 对每个 Foundation 类实现（`NPObject.tuzo` … `NPError.tuzo`），脚本生成一个 wrapper TU = `#import <Foundation/Foundation.htu>`（声明面）+ 该 `.tuzo` 全文（实现）；
2. 逐个转译、C 编译成 `.o`——每个 wrapper 的 main 文件就是该 `.tuzo` 本身，所以 R2 判定每个类都是 owner，元数据为**强符号**；
3. `ar` 归档为 `libtuzofoundation.a`，`nm` 校验强符号（9/9）。

细节：伞头 `Foundation.tuzo` 不是类，被构建脚本显式跳过（归档它会重复内联全部实现）；库经 tuzoc auto-link 自动链接（查找顺序：二进制旁 → `target/foundation` → `/opt/tuzo/lib` → `/usr/local/lib/tuzo` → 用户 `-L`），仅对纯声明客户端生效；`-ffreestanding`、shared 模式、显式 `-ltuzofoundation` 均抑制自动链接。

### 7.1 体积：方法名表按 TU 共享（已落地）

每个 TU 的启动期布局校验原本把**整张选择器名表**（Foundation 规模约 5 KB）内嵌在**每个类**的调用点里。预编译 Foundation 归档是 52 个 TU，一个 hello-world 链接进去就是 52 × 54 份 ≈ 15.2 MB 的 `__cstring`，占二进制 94%。

现在每个 TU 只发一份 `static const char *const __tuzo_vtable_method_list_<fnv1a>`：**指针**形式而非 `const char[]` 数组，字面量因此落在 `__cstring`，由链接器**按内容去重**（数组落在 `__TEXT,__const`，链接器不合并）。校验函数随之改名为 `tuzo_verify_vtable_layout(winner, mine, method_list, class_name, tu_name)`，把类名/TU 名拆成独立短参数，诊断文本逐字不变（改动前后同一探针的 abort 输出 `cmp` 完全相同）。

实测：Foundation hello-world **16.1 MB → 879 KB**（静态）；`libtuzofoundation.a` 26 MB → 11 MB。回归：`test_all.sh` 591/602、`multi_tu` 19/19，与改动前逐项一致。

**dead_strip 默认开启**（`-fno-dead-strip` 关闭）：Tuzo 的链接模型会拉入**整个归档成员**（纯声明客户端引用它见到的每个类），所以链接进去的 Foundation 有相当部分永远到不了。macOS 用 `-Wl,-dead_strip`，ELF/Windows 用 `-ffunction-sections -fdata-sections -Wl,--gc-sections`（实测 macOS 880 KB → 674 KB，−23%；Linux 5.13 MB → 4.18 MB，−19%）。freestanding 与 shared 模式**跳过**：前者由用户掌握链接脚本，后者导出符号可能被宿主调用。

**符号剥离（`strip`/`-Wl,-x`）刻意不做**：相对 dead_strip 仅再省 2–3%，却牺牲可调试性，与 `source_locations_debug_lsp_plan.md` 的方向冲突。

**下一步（未实现）**：把跨 TU 校验与 stub 发射收窄到"实际引用"的类，预计再降到 200–350 KB。方案、语义边界与验证矩阵见 `docs/plans/vtable_check_scope_plan.md`。

### 7.2 共享库（实验性，默认关闭）

`tools/build-foundation-lib.sh` 可在 `.a` 旁额外产出动态库（`.dylib` / `.so` / `.dll`，`FOUNDATION_SHARED=1` 才构建），库内**一并包含 runtime**。原型实测：客户端 879 KB → 230 KB。

**但它默认关闭，且 tuzoc 不链接它** —— 链接共享库会破坏 KVC 驱动的代码：`NPPredicate` 过滤恒返回 0 命中，**连纯 Foundation 对象也一样**（`@[ @1, @2, @3 ]` 用 `intValue > 1` 过滤得到 0）。根因：纯声明客户端对**非自有类**的 `NPClass` 元数据发的是**零值 tentative 定义**（其 `.kvc_entries` 按设计为 NULL，见 codegen 中 "KVC table pointer — owner static metadata only" 一段）。静态链接时归档的**强定义**赢得弱合并，客户端对象因此带着真实 KVC 表；动态链接时客户端对象指向的是它**自己**的那份零值定义，库里的 `tuzo_kvc_value` 走 isa 链查不到表 → 返回 NULL。

因此启用它需要先设计元数据的**跨模块插入（interposition）**方案，不是加个链接旗标。脚本在默认路径下会**删除**遗留的动态库：`-ltuzofoundation` 在有 `.so`/`.dylib` 时会优先选共享库，陈旧产物会把客户端静默拖到这条路径上。细节见 `crates/tuzoc/src/main.rs` 中 `foundation_shared_name` 的 KNOWN ISSUE 注释与 `probes/layout_mismatch/README.md`。

## 8. 泛型：单态化为主，裸拼写擦除兼容

- **主模型是编译期单态化**：`Box<T>` / `NPArray<T>` / `NPDictionary<K,V>` 等泛型类按使用点实例化（专属结构体、方法副本、vtable/元数据，`T` 以 `TypePrim::Param` 哨兵按参数名替换）；checker 把接收者的 `type_args` 代入方法签名做元素类型检查。
- **裸容器拼写保留擦除兼容行为**：不带实参的 `NPArray`（无 `<...>`）按 `id` 擦除处理，行为与历史版本一致、零迁移；裸 → 特化赋值会发 warning（`-Werror` 可升级），特化 → 裸静默。
- `@[...]` 字面量全元素同型时推断为 `NPArray<X>`，混合回退裸 `NPArray`。
- **协议约束（`T : Proto`）**：类级 bound，编译期强制。接受 ObjC 拼写 `T : id<Summable>`（剥 `id<>` 按裸协议名存储）、裸名 `T : Summable`、类指针 bound `T : NSObject *`。checker 在**显式特化的实例化点**（变量声明）验证实参：违约报 error（一次报齐）；逃逸通道——`id`/`instancetype`/嵌套类型参数槽/未解析类（forward 壳）/无法解析的 bound 名——一律放行（漏报优于误报）。继承规则：子类必须重申父类 bound（显式拼写，`.htu` 读者看到全部约束）、不得弱化（重申的 bound 须相等或更具体：协议在父 bound 继承链上 / 类是父 bound 子类）；实例化沿类链检查可证明位置的祖先 bound。裸拼写（无 type_args）永不触发（擦除兼容）；`-fno-checker` 关闭；**bound 不进 codegen，golden 输出逐字节不变**。不支持方法级约束。设计定稿见 `docs/plans/generic_bounds_plan.md`。

## 9. 异常处理：checked 默认，legacy 回退

| 后端 | 旗标 | 机制 | 限制 |
|---|---|---|---|
| `checked`（**默认**） | `-eh checked`（默认即开启） | 显式错误旗标 + 调用点检查链，零 `setjmp/longjmp`；ARC 每帧正常结算 | `@throw` 只能作整条语句；守卫密度由异常效果分析收窄（零 `@try` 程序零守卫） |
| `legacy` | `-eh legacy`（别名 `-eh sjlj`） | 旧 SJLJ：`setjmp/longjmp` + TLS 异常槽 | 跨函数 `@throw` 会跳过中间帧的 scope-end release（中间帧 owned 对象泄漏） |

## 10. 当前已知限制（如实）

- **legacy EH 跨帧泄漏**：见 §9；需要跨帧异常安全用默认 checked。
- **裸泛型只有 warning**：裸容器拼写是擦除兼容行为（无元素类型检查），真正的元素检查需要显式 type args。
- 类别追加协议要求类别方法声明位于共享 `.htu`；类别 TU 通过启动期注册补入 owner metadata（详见 `tests/multi_tu/16_category_protocol`）。
- **泛型类方法返回类型的实例化**不完整（`ROADMAP.md`）。
- **无 Tuzo 自己的 DWARF**：调试信息由 clang 的 `-g -O0` 生成，Tuzo 侧提供的是 `#line` 映射与 `-np-map` sidecar。
- **TUIR 裸机边界**：`-ffreestanding` 只支持 LLVM 后端（TUIR C 适配器明确拒绝）；TUIR 只为 host target 生成代码，IR 目标模型仅 Darwin LP64，i386/`*-none-elf` 交叉裸机仍只走 legacy，不接受 ABI 近似；`-arch` 仍未进入 TUIR；macOS 宿主无法链接/运行无 libSystem 的动态可执行文件（可用 `ld -static` 验证零库链接，但系统拒绝运行静态二进制）。

源码位置已统一：CST/AST 节点带半开区间 `[start, end)`，codegen 发射 `#line`，`-g` 调试构建与 `-np-map` sidecar 均已落地；
诊断、LSP（诊断/大纲/跳转定义/悬停/补全/签名提示）、生成 C 的映射都消费同一套 SourceSpan/SourceMap 模型。
细节与阶段计划见 `docs/plans/source_locations_debug_lsp_plan.md`。

## 11. 推荐命令示例

```bash
# 构建 tuzoc（Rust，debug 二进制在 target/debug/tuzoc）
cargo build --release

# 单测 + 全量集成测试（test_all.sh 是 test_all.py 的并行包装）
cargo test --workspace
./test_all.sh -j8

# 看 tuzoc 生成的 C（排查第一步）
tuzoc -rewrite-tuzo app.tuzo -o app.c

# self-contained 模式（单文件、快速试验）
tuzoc run hello.tuzo

# multi-TU（多个 tuzo 源 + .o/.a 混合输入）
tuzoc main.tuzo lib.tuzo -o app

# 预编译 Foundation 库（推荐工程模式）
./tools/build-foundation-lib.sh      # 构建一次
tuzoc app.tuzo -o app                  # 纯声明客户端：auto-link

# 其他常用
tuzoc -trace-refcount app.tuzo         # 引用计数静态追踪
tuzoc app.tuzo -emit-bridge-header app.h -o app.c   # C 桥接头
tuzoc -ffreestanding kernel.tuzo       # 裸机（自备运行时）
tuzoc -ffreestanding -c kernel.tuzo -o kernel.o  # TUIR 裸机对象
tuzoc -ffreestanding kernel.tuzo -o kernel          # 链接（-nostdlib）
```

## 12. KVC 与 NPPredicate（谓词 / 过滤）

谓词引擎**全部在 Foundation 库的 C 里**（`NPPredicate.tuzo`）；tuzoc 从不解析格式串，它只负责发射键值访问表。

### KVC 访问表（`TUZO_KVC_$_X`）

- **门控**：TU 的展开导入集中出现 `NPPredicate` 时才发射（`#import <Foundation/NPPredicate.htu>`，或经 `NPArray.htu` / `NPSet.htu` 传递性带入）。
- **归属**：表随类元数据走 —— owner TU 发**强**表（写进静态 `NPClass` 的 `.kvc_entries`），纯声明客户端发弱桩，链接期强表胜出；与 §4 的 R2 是同一套合并规则（`tests/multi_tu/13_kvc_predicate` 守护）。
- **条目 = 零参实例 getter**（ObjC getter 约定）：排除运行时/基础设施方法（`init`/`copy`/`retain`/`release`/`class`/`description`/`isEqual:`/`hash`/`self` …），私有方法只在 owner TU 中出现。
- **包装分类**（按声明返回类型；判据先看指针拼写）：
  - 内建标量 → 走 `NPNumber` 装箱的包装 getter；
  - `id`/`instancetype`/指向非内建类型的指针 → 对象路径（直接返回 `id`）；
  - **按值 struct/union（如 `NPRange`）与指向内建类型的指针（`int *`/`char *`/`void *`）不发表条目** —— 前者 `(id)` 转换非法，后者会把指针当整数装箱（`-Wint-conversion`）；这类键保持未注册，查键按"未命中"处理。
- **查键**：`tuzo_kvc_value(receiver, "key")` 按点号分段走链，任一段未命中即返回 `NULL`。`-valueForKey:` 对未命中**大声 abort**；谓词求值路径把未命中当 `nil`（比较为假、`= nil` 为真）——不会静默误命中。
- self-contained 伞头构建中 `tuzo_metaInit` **幂等回填** `.kvc_entries`（§6）；owner / multi-TU 路径不依赖它。

### NPPredicate DSL

格式串**运行时**解析，支持：比较 `= == != <> < > <= >=`；连接 `AND && OR || NOT !`；字符串 `BEGINSWITH ENDSWITH CONTAINS LIKE MATCHES`（`[c]` 忽略大小写、`[d]` 接受并忽略）；`IN {...}` 与 `BETWEEN {a, b}`（聚合字面量同时接受数字与引号字符串）；量词 `ANY` / `ALL` / `NONE <数组键>`，其中**元素是隐式主语**（`ANY tags = 'dev'`、`ANY tags LIKE '*dev*'`）。`%@` 占位符在解析前替换，`predicateFormat` 回读的是替换后的串。完整语法与语义以 `include/Foundation/NPPredicate.htu` 为准。

### 宿主过滤 API

`NPArray -filteredArrayUsingPredicate:` / `-indexOfObjectMatchingPredicate:`、`NPMutableArray -filterUsingPredicate:`、`NPSet -filteredArrayUsingPredicate:`（Set 子类经 `NPSet.htu` 公共段继承该槽位）；`nil` 谓词 = 恒等（不过滤）。这些方法落在**公共段**，新库因此带新的 `__sig`：升级后需重建 `libtuzofoundation.a` 并重编客户端；不新增 ivar、不改存储布局。

### 回归

`tests/standalone/predicate_filter_test.tuzo`（自检 38 项：DSL / 占位符 / 量词 / KVC 类链与未命中 / 宿主 API）+ `tests/multi_tu/13_kvc_predicate`（跨 TU 强弱表合并）+ `tests/standalone/nil_messaging_test.tuzo`（按值 struct 返回不得发表条目）。

## 13. NPTimer 与运行期 timer 层

`include/Foundation/NPTimer.htu/.tuzo` 是 block 形态 NSTimer 的移植（`+scheduledTimerWithTimeInterval:repeats:block:` / `+timerWithTimeInterval:…` / `-fire` / `-invalidate` / `-isValid` / `-timeInterval`，单位秒——NSTimeInterval 对齐）。底座是 `include/tuzo/runtime.h` 的 **timer 调度层**，与任务就绪队列并行的第二张注册表，同一套"机制层零策略"纪律：

- **结构**：按 deadline 排序的侵入式单链表；无锁、零 libc（`runtime_freestanding.c` 同步一份完整实现）。
- **时钟可注入**：`tuzo_sched_set_clock`。hosted 默认内建单调毫秒时钟（`clock_gettime(CLOCK_MONOTONIC)`）；freestanding **无默认时钟**——未注入前任何 timer 永不到期（`poll` 直接返回），时钟源与泵一样归裸机持有者。
- **泵**：`tuzo_sched_poll()` 非阻塞触发全部到期 timer；`tuzo_sched_run()` 先 poll 再清就绪队列；`tuzo_sched_has_work()` 是退出条件。**Foundation 面是 `NPRunLoop`**（`+mainRunLoop` / `-run`（包 `tuzo_sched_run_loop`，**hosted only**，freestanding 无定义）在 deadline 之间 nanosleep，注册表与队列全空才返回——`[[NSRunLoop mainRunLoop] run]` 的形态；`-poll`（包 `tuzo_sched_run()`）给 GUI/嵌入式宿主每轮事件循环驱一泵）。**用户代码不出现 `tuzo_sched_*`**——那是机制层，只服务 GUI 宿主与裸机主循环；Tuzo 无 run loop mode。**同名选择子按接收者类解析**：`run` 与用户类自己的 `- async (void)run`/`+ (void)run` 同名共存合法——选择子的 `+`/`-` 种类（checker `method_kinds_by_class`）与调用点强转签名（codegen 按接收者静态类 + `LOCAL_VAR_CLASS`）都沿接收者的类链解析；`__sig` 的 async 标记只在全 TU 声明一致时写入（`async_sig_marks`）。
- **语义（ObjC 对齐）**：一次性 fire 完 `isValid` 归 0；`-fire` 不改排程节奏；回调前节点先摘表——回调内 add/cancel（含自我 cancel）安全；重复 timer 沿**原 cadence** 重排，错过的拍收敛为一次迟到触发、不漂移不补发（NSTimer 模型）。句柄在 fire/cancel 后仍可查询（节点不回收，量级 = timer 个数）。
- **诚实边界**：Tuzo 无 run loop mode；排程中的 timer 不被运行期 retain，排程期间调用方须持有对象；NPTimer 的 block ivar 因块指针 ivar 的解析器缺口（NPNotificationCenter 同款）以 `id` 存储并在调用点强转。
- **回归**：`tests/golden/13_foundation/13_timer/`（虚拟时钟驱动 A1 一次性 / A2 逐拍重复 / A3 fire / A4 未排程 + B 真实时钟阻塞泵）+ 探针 `probes/x7_nptimer/`。新方法进公共段，`libtuzofoundation.slots` 从 135 条增至 **141 条**（NPTimer 4 + NPRunLoop 2），升级后需重建库并重编客户端。
