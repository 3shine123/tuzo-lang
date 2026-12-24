# TUIR 规范

<!-- status: core design decisions frozen; schema and complete semantic model remain open -->

> 本文件记录已冻结的核心设计决议、已实现的实验切片以及仍在设计中的完整 schema。实验文本 reader 支持 `tuir 0.1` 至 `0.38`，printer 按 module 用到的能力选择版本。`0.37` 引入 `i128 <无符号十进制位模式>` 全局初始化项，适用于 65 至 128 位 `_BitInt`，位模式不得超出目标宽度。`0.38` 允许 `int.const` 使用超过 `i128::MAX` 的无符号十进制值，仍须符合目标整数的位宽和符号性。各切片的冻结契约见 §8，稳定交换格式仍待设计。
>
> TUIR（Tuzo IR）是 Tuzo 前端语义与后端之间的 typed、可验证边界，不是 LLVM IR 包装，也不是生成 C 的字符串容器。它必须保留 Tuzo/Objective-C 风格语言的静态派发、类/协议元数据、Block 闭包、ARC 和异常语义，直到各语义被显式 lowering。

## 1. 目标、边界与版本

TUIR 的目标是形成可分阶段验证的 Tuzo 语义表示：前端将已解析、已绑定和已类型检查的程序变为 typed IR；各 lowering 阶段逐步消除高层语义；后端只接收满足目标阶段契约的 module。它既不是完整源 AST 的复制品，也不是过早降到 C/LLVM 的低层 IR。

进入 TUIR 前，Tuzo 前端必须完成语法解析、名称解析、C/Tuzo 类型兼容性检查及本阶段要求的语义分析。builder 不得通过猜测源代码拼写补全语义。当前阶段无法表达的源节点必须报带来源位置的 capability error，不得丢弃或降成原始 C 文本。

本文的核心架构决议与 §8.2–§8.9 明确标注为已审定的源语义决议已冻结：TUIR 是分阶段验证的 Tuzo 语义边界；类型身份区分结构类型与名义类型；验证按文本、结构、操作类型、CFG/SSA、数据流和阶段职责分层；来源完整性由 builder 契约加强；语义 lowering 前必须验证并保留必要信息。完整对象模型、文本/二进制 schema、阶段集合、尚未完成独立契约的语言能力，以及 target ABI/runtime/debug 映射仍待设计。Rust 实现与版本化文本覆盖各实验切片，具体能力和验收范围见 §8。后端只消费通过对应阶段 verifier 的 module，不重新做源语言类型检查，也不猜测未编码的语义。

版本规则（拟议）：

- 每个文本/二进制 module 必须携带明确 schema 版本；
- 改变既有类型、opcode 或 verifier 含义属于不兼容变更；
- minor 扩展只能增加有明确定义且不会改变旧 module 解释的能力；
- 未识别的类型或 opcode 必须拒绝，不允许静默忽略；
- 内存 API 可以随实现演进，但不得绕开文本 schema 的语义契约。

### 1.1 设计依据与 Tuzo 取舍

本设计参考 Swift SIL 与 Rust MIR 的公开规范方法，不复制其指令集或语言语义：

- Swift SIL 表明面向语言实现的 SSA IR 可以保留高层语义，并通过阶段标记和 verifier 区分 raw、canonical 等不同不变量；其 ownership 信息在失去意义之前显式存在。Tuzo 借鉴“分阶段契约”和“语义 lowering 前必须可验证”，但不照搬 Swift 的值所有权、类派发或 ABI。
- Rust MIR 表明类型显式化、无嵌套表达式、CFG terminator 和独立源码 debug scope 有利于数据流分析与代码生成。Tuzo 借鉴显式类型/控制流/来源映射；不采用 Rust 的 move、borrow、drop-check 或 trait dispatch 作为 Tuzo 规则。
- Tuzo 的语义基线来自本仓库 `docs/plans/architecture.md`、checker、ownership/EH/async 等实现契约。静态 selector 到稳定 vtable 槽位的解析、owner TU 的强 metadata 与客户端弱 stub、ARC strong/weak 规则、checked EH、Block capture/ABI 和 async/defer 均须由 Tuzo 自己定义。

据此，TUIR 采用“高层语义可见、逐阶段显式 lowering”的边界。不能因为 LLVM/C 后端方便而提前抹去类/selector 身份、owner 与 linkage、ownership 转移、异常边或闭包环境。也不要求每个源码拼写都在 IR 中保留：已完成且语义无损的 desugaring 可以消除语法差异，但必须保留足以实现运行时行为、跨 TU 契约、诊断和调试的信息。

### 1.2 目标阶段边界

以下是目标阶段模型，具体 schema 与阶段名仍待定：

1. **Typed Tuzo IR**：保留类型、词法作用域、显式控制流、函数/外部符号、Tuzo class/protocol、selector 与静态 dispatch 目标、Block literal/capture、ARC ownership、异常效果与 defer/finally、async 状态，以及可追溯来源。源语言检查已完成；verifier 检查 IR 结构和这些语义约束。
2. **Lowered Tuzo IR**：按有序 pass 消除或展开 class/vtable、Block closure ABI、ARC 操作、checked EH/defer 和 async 状态。每个 pass 声明输入/输出阶段、保留的可观察语义和 verifier。
3. **Backend IR**：只含目标后端可直接实现的调用、数据布局、内存和控制流；目标 ABI/layout 必须显式提供，不能由 host 偶然决定。

高层和低层表示可以是同一 IR 的不同合法阶段，不要求一开始就创建多个 crate 或多个文本格式。若低层 lowering 会丢失 ownership/来源/dispatch 信息，必须在消除前完成相应验证，并按需要保留 side table，不可声称低层 IR 仍携带已丢弃语义。

## 2. 编译流水线与 builder 边界

```text
source -> preprocess -> lexer/parser -> CST -> elaborator/binder/checker
       -> typed Tuzo IR builder -> stage verifier -> lowering passes -> backend adapter
```

builder 接收已完成相应语义分析的前端表示，只能发射它完整支持的节点；无法表达的语义必须报带来源位置的 capability error。TUIR 不依赖旧 C codegen 的文本或临时 metadata。跨 translation unit 的类/协议声明、owner-TU 归属和链接信息必须进入显式 module/linkage 模型，不能依赖生成 C 的扫描结果。

## 3. 实验切片与目标对象模型

本节描述现存 `tuir 0.1` 实验切片，便于记录实现差异；它不是完整 TUIR schema，也不限制目标语义。完整对象模型需在具体化每个阶段前继续设计并冻结相应契约。

### 3.1 Module 与 ID（实验切片）

当前文本实现的 module 包含名称、类型、值和函数；ID 命名空间及连续编号规则仅描述现有切片。目标 schema 应区分函数声明、函数定义和外部符号，使递归及前向调用不依赖文本定义顺序。外部声明需显式携带调用约定、linkage/import 名称等后端可见属性；这些字段的精确语法与属性合法组合尚待设计，不能以现有 `@fN` 推断其已定义。

target 缺省可表示 target-neutral 的高层语义。依赖 ABI 的 lowering/backend 必须接收明确 target 与 layout 描述，禁止以 host 默认值补全。Tuzo owner-TU metadata 的强定义/客户端弱 stub、跨 TU class/protocol identity 与 selector/vtable 槽位语义，须由 module/object-model 模型显式表达并经 verifier 检查；对应 schema 尚待设计，当前切片尚无此模型。

### 3.2 类型

现存实验切片的类型：

```rust
pub enum Type {
    Void,
    I32,
    Bool,
    Pointer(TypeId),
    Block(FunctionType),
    Function(FunctionType),
}

pub struct FunctionType {
    pub params: Vec<TypeId>,
    pub result: TypeId,
}
```

`TypeId` 是 module 类型表索引。当前切片按定义顺序编号且引用只能指向已定义类型；这只是 v0.1 文本与内存模型的限制。Block 是闭包值类型，`Function` 是裸函数地址值类型；二者 signature 都包含固定参数类型列表、结果类型及 variadic 标志。Block 走 `call.block`（携带环境）；Function 走 `fn.address` + `call.indirect`（无环境，LLVM 两个类型都映射为 `ptr`）。variadic Block 仍由 C4c 明确拒绝；Darwin arm64 与 Linux AArch64 的带原型 variadic Function 地址和间接调用属于 C4c，Linux 只承诺标量默认提升与标量/指针 `va_arg`。

当前切片中，`void` 只可作为函数或 Block 的结果类型或 `ptr<void>` 的 pointee，不可作为值、参数、运算数或 block 参数类型。`Block` 的参数不得为 `void`；Block 结果可以为 `void`。目标模型的类型引用不以声明顺序决定合法性：schema 必须先登记声明身份，再解析跨引用；不存在的引用须拒绝。允许哪些递归类型由各类型构造及布局规则限定，非法递归须由类型/布局验证拒绝。

目标类型模型保留影响行为的整数宽度/符号、浮点语义、pointer/address space、aggregate、对象/Block 类型及 ownership/nullability 约束；volatile、atomic、restrict 等信息应在其生效的类型、内存操作或参数契约上显式编码。typedef 的拼写可留在 debug 表，兼容性检查在 builder 前完成；不能把影响别名分析、内存顺序或生命周期的信息一起擦除。当前切片未具备这些结构，遇到无法准确表示的类型或操作必须拒绝。

**已冻结的类型身份规则**：

- 基础标量及明确规定为结构类型的构造，以规范化结构相等决定身份；pointer identity 包含其 pointee identity 与 address space 等影响语义的属性，函数/Block identity 包含完整签名及所有影响调用语义的属性。builder 可 interning 结构类型，verifier 拒绝重复的规范结构类型。
- class、protocol、C struct/union/enum 等由声明引入的类型采用名义身份。身份由声明实体决定，不由拼写、布局相等或底层表示相等决定；匿名声明同样有独立身份。typedef 是别名，不创建新的名义身份。跨 module 的声明身份必须由显式 linkage/import identity 连接；仅凭同名不得合并。
- 结构类型可以引用名义类型；递归引用必须经过名义声明锚定。按值布局形成的无限递归（例如 struct S 内含 struct S）非法；经不完整类型指针形成的递归可表达（例如 struct S 内含 struct S *）。其它递归构造的合法性必须由相应类型与布局规则明确规定，不能由 parser 偶然接受。
- 目标 schema 的类型解析采用声明登记与引用解析分离的模型，因此不要求类型按拓扑顺序书写；所有引用都必须解析到唯一声明或结构类型，且最终类型/布局图必须通过阶段 verifier。v0.1 仍可保留其仅向前引用限制。
- 类型表不必固定包含 void/i32/bool，编号不承载语义。i32 literal 范围为 -2147483648 至 2147483647，bool literal 只有 true/false；更完整整数类型与 literal 语义属于类型/运算扩展契约。

**Target layout 边界**：类型 identity 描述语言级类型，不由当前 host 的 size/alignment 决定。依赖 ABI 的 pass 必须消费显式 target 与 data-layout 描述；target-neutral 阶段不得猜测大小、对齐、字段偏移、指针宽度或调用约定。结构字段顺序及 packed 等源语义属于类型定义，具体偏移/对齐属于目标布局结果；layout verifier 必须拒绝无法布局或违反该类型规则的图。

**类型身份正反例**（仅示例，不新增规则）：

- 正例：两个位置各自书写 `ptr<i32>`，指向同一结构类型；builder interning 后应合并为同一类型条目。
- 正例：`typedef struct S S;` 后 `S` 与 `struct S` 是同一名义身份；typedef 不产生新身份。
- 正例：`struct S { struct S *next; }` 经不完整指针形成递归，可表达并可布局。
- 正例：两个 TU 各自匿名 struct 布局相同，但未经显式 linkage identity 连接，仍视为不同身份。
- 反例：`struct S { struct S next; }` 按值无限递归，类型/布局 verifier 必须拒绝。
- 反例：两个 module 各声明 `class Widget`，仅凭同名合并身份，必须拒绝；须显式 import/identity 连接。
- 反例：同一 module 中两个结构类型条目规范化后相等（如两个 `ptr<i32>` 条目），verifier 必须拒绝，要求 interning。
- 反例：任何类型引用解析不到唯一声明，或最终类型图未通过阶段 verifier，必须拒绝。

### 3.3 Values、functions 与 blocks

每个 value 有唯一类型和唯一位置定义：函数参数、非入口 block 参数或产生结果的指令。指令结果必须在所属指令位置定义；所有 value 使用都必须由同函数内的支配定义提供。支配要求只作用于**可达块**：不可达块不会执行，其中的 use 允许引用同函数内任意值（§8.21 C4a 的 `dead` 块）。常量 operand 是内嵌的 `i32` 十进制值或 `bool` 字面量，不占 value ID。

function 持有固定签名、参数 value、有序 blocks 和可选来源。每个 function 至少有一个 block；第一个 block 是入口且不得有参数。每个 block 恰有一个 terminator；terminator 是 block 的最后一个文本元素。block 参数是 SSA 参数，不是独立的 Phi 指令；每条入边必须按位置传递相同数量、相同类型的 operand。

### 3.4 来源

来源模型分为两类，不得混为 SSA value 的单一 origin：

- **语义节点 origin**：文件、半开 SourceSpan 与 synthetic 标记，附于声明、基本块、操作和 terminator。lowering 合成节点继承其源操作的 provenance 并标记 synthetic；没有来源时保持 unknown，不得伪造位置。
- **源码变量/debug scope 映射**：把用户可见变量、参数、Block capture 和 lexical scope 映射到一个或多个 IR place/value。优化后映射允许变化或不可用；它不是运行时语义，也不能反向覆盖操作 origin。

builder 必须通过现有 SourceMap/SourceSpan 投影，不能在下游重复计算列或把预处理展开位置当原文件位置。初始 schema 可序列化单一主 SourceSpan；macro expansion、多段 span、desugared parent 链作为明确版本化扩展，不以丢失来源为由虚构 span。

### 3.5 实验指令与目标语义要求

现存切片指令仅有：

- `add`：两个 i32 operand，产生 i32。此 opcode 尚未编码 Tuzo/C 源类型的整数提升、宽度、符号、溢出及 sanitizer 语义，因此不得把其当前简化行为推广为通用整数规则；builder 只有在可证明源操作语义与该 opcode 一致时才可发射，否则必须拒绝。目标 schema 应以显式类型和算术属性表达这些差异，不能默认 wrapping 或统一宣称 signed overflow UB；
- `cmp.eq`：两个相同类型的 i32、bool、Pointer 或 Function operand，产生 bool；Block 值比较不属于当前实验切片；
- `cmp.slt`：两个相同类型的 i32 或 Pointer operand，产生 bool；i32 按有符号比较，Pointer 按 C 地址序比较（LLVM `icmp ult`），不做运行期检查；Block、Function 与不同类型 pointer 不在切片内；
- `ptr.offset`：`base` 必须是 pointee 非 void 的 Pointer，`index` 为 `i32`，从 `tuir 0.23` 起也允许 `c_ulong`，结果类型等于 base 的 Pointer 类型；语义是 C 指针算术，按完整 pointee 的元素大小缩放，直接落为 LLVM `getelementptr inbounds`，无边界检查、无辅助函数；
- `null.ptr`：产生指定 Pointer 或 Function 类型的空值；目标为 Pointer 时 pointee 可为 void；
- `ptr.cast`：pointer 到 pointer 的显式/隐式转换，源与目标都必须是 Pointer；当前仅用于 void* 与对象指针之间的桥接及源级显式强转，不承载数值转换，也不承载函数指针转换；
- `load`：从 `ptr<T>` 读取并产生 T，T 不得为 void；
- `store`：将 T operand 写入 `ptr<T>`，T 不得为 void；
- `call @fN(...)`：调用当前 module 中已声明的 function；canonical 文本在所有函数体前输出 `declare @fN "name" (%tA, ...) -> %tR` 签名区，允许前向、自递归与互递归；
- `call.block %vN(...)`：调用 Block 值；
- `fn.address @fN`：产生被调函数签名对应的 Function 值。语义是函数设计符/`&f` 的地址，不承载环境；LLVM 后端不发射指令，使用处直接替换为函数符号（零成本），因此结果可以 store 到局部、load、比较或作为实参传递；
- `call.indirect %vM(...)`：通过 Function 类型值间接调用；callee 必须是 Function value，参数/结果规则与 `call @fN` 相同，LLVM 落为普通 `call`；Block 值必须走 `call.block`，不得混用；
- `global.address @gN`：产生指向静态字节段 `data @gN bytes [...]` 的 `ptr<c_char>`（旧版 TUIR 的 `ptr<i8>` 仍可读）；字节段非空、以零结尾，内容来自已解码的 C 字符串字面量。当前只读，不承载可变全局、TLS 或异常初始化；
- `int.convert`：在 i32、i8 与 bool 之间显式转换。整数转 bool 语义为“非零 → true”，bool 转整数零扩展为 0/1；i8 是有符号 8 位，i8→i32 为符号扩展（LLVM `sext`），i32→i8 为二进制补码截断（LLVM `trunc`），与 C 的“按目标类型转换”一致；源/目标相同的显式转换合法但 builder 不发射。目标 plain-char 无符号的平台与 `unsigned char` 不在切片内，builder 必须拒绝而不是猜符号。

终结符仅有 `return [operand]`、`jump edge` 和 `branch bool, edge, edge`。边为 `^bN`，或 `^bN(operand, ...)`。

实验切片中，直接调用目标可以是 module 内定义，或显式外部 C 声明。外部声明使用 `declare @fN "display" (...) -> %tR external "c" "canonical_link_name" "c"`，三个字符串依次编码 linkage domain、链接名和调用约定；其后可带 origin。外部项没有 SSA 参数或 body，当前接受 i32/pointer 参数与 i32/void/pointer 结果及默认 C 调用约定；bool、variadic、其他 ABI、属性及效果不在外部切片内。普通声明仍必须有同 ID、同名、同规范签名的定义。声明 ID 连续且显示名称唯一，链接名冲突须拒绝；builder 合并兼容原型并拒绝签名冲突。无声明区的旧实验文本仍按先前定义解析；printer 始终输出声明区。参数数量和类型必须符合 function 签名。void 函数调用不带结果，非 void 调用必须带结果且结果类型与签名一致。Block 调用遵循同一规则，callee operand 必须是 Block 类型。切片没有隐式整数/布尔转换；builder 必须在需要时显式发射 `int.convert`（i32 ↔ i8 ↔ bool），不得假定转换已发生；遇空指针常量、`void *` 与对象指针互转及源码显式指针强转时，builder 必须发射 `null.ptr` / `ptr.cast`，verifier 不替它猜转换；遇到不能与 IR operand 精确对应、且不在 i32/i8/bool/pointer 转换范围内的源表达式必须报 capability error。完整整数种类转换见 §8.5 与 §9.2。

当前实验切片支持 `i32`/`bool`/`char` 局部变量（plain `char` 映射为有符号 `i8`，`unsigned char` 与 `u8'c'` 字面量明确拒绝）、指针局部变量（含 `void *`）、`alloca`、`load`/`store`、取局部地址、解引用赋值、指针相等与同型指针关系比较、指针加减整数（`p + n` / `p - n` / `n + p`）及 `p[i]` 下标（含 `&p[i]` 与 `p[i] = ...`）、空指针常量、`void *` 与对象指针的隐式互转及源码显式指针强转（仅 LLVM 后端落地；C 后端显式拒绝）、函数地址与函数指针（函数设计符/`&f` 产生 `fn.address`，函数指针局部/形参/实参/初始化/赋值、同签名的 `==`/`!=`、与空指针常量的比较及 `call.indirect` 间接调用；仅 LLVM 后端落地，C 后端显式拒绝）、C 字符串字面量经 `i8` 静态字节段与 `global.address` 接入（`const char *` 局部变量与 `ptr<i8>` 形参/实参可用）。`char` 值按 C 规则参与：字面量是 i32 常量，赋值/实参/返回按目标类型截断（`int.convert` + `trunc`），读取、比较与算术先符号扩展到 i32（`sext`），`s[i]` 因而可直接与字符常量或整数运算；一元负号展开为 `0 - x`。仍没有指针差值（`p - q`）、`void *` 算术、不同签名函数指针之间的转换或比较、variadic 函数/函数指针、Block literal、capture 环境、闭包构造、异常、ARC ownership 操作、async 状态、selector/class/vtable、原子操作、浮点、aggregate 值与 `sizeof`；更宽整数（`short`/`long`）、`unsigned char` 与 mixed-signedness 转换也未接入。它们是 Tuzo 目标 IR 的设计义务，不代表 Tuzo 语言不支持或应放弃这些语义。

### 3.6 零成本准入契约（硬约束）

每个新抽象切片进入默认路径前，必须先给出其**零成本降级形态**。判定标准：同一语义的手写 C 在 `-O2` 下不应存在该切片引入的额外调用、堆分配或检查；TUIR 降级后的 IR 也不得包含它们。语义本身要求的状态（多态目标、堆对象、一次性的引用计数）不算抽象税，但不能超出语义所需。

| 切片 | 零成本形态 | 默认路径不允许的形态 |
|---|---|---|
| 函数、控制流、标量 | 直接指令与 SSA；`alloca` 可被 mem2reg 提升 | 解释循环、隐式装箱 |
| 泛型 | 单态化，每个实例独立代码 | 运行期类型擦除 + 装箱（裸拼写擦除兼容须显式标注为兼容路径） |
| 指针算术、下标、比较 | `getelementptr inbounds` / `icmp`，无边界检查 | 运行期 bounds check、辅助函数 |
| char/i8 值语义 | `i8` load/store + `sext`/`trunc`/`icmp`；C 提升与截断在 SSA 中显式可见 | 运行期范围检查、字符/字符串辅助调用 |
| 结构体字段 | 字段 GEP，无元数据查找 | 按名字查表 |
| 函数地址、间接调用 | 函数地址即裸符号（LLVM 不产生指令），间接调用就是普通 `call` | 运行期函数查找、包装 thunk、按名分发 |
| 对象消息 | 接收者静态类型已知且目标未被覆写（或 `final`）时发**直接调用**；只有多态语义要求时才发槽位 load + 间接调用 | 一律运行期找槽、无条件间接调用、无条件 msgSend 形态 |
| Block | 非逃逸块栈分配或内联；只有逃逸才 heap + copy | 一律堆分配 |
| ARC | 内联引用计数快路径；可证明局部无逃逸时消除配对动作 | 每步不可内联的 runtime 调用 |
| EH | `invoke` + `landingpad`/personality 表驱动，非抛异常路径零指令 | 每个调用点旗标检查、`setjmp` |
| async | 状态机 lowering，无每任务栈 | 每任务 `ucontext` 栈 |

例外只能以显式、可观测的 opt-in 存在（例如 `-tuir-costly=<capability>`），并须在本表与相应切片中登记；不得成为默认路径。C 后端只保留已验收的零成本切片，其余明确报错。

## 4. 实验文本格式（非规范）

### 4.1 作用和版本边界

现存文本格式用于实验 crate 的测试、人工检查与实现差异记录；它不是已批准的稳定交换表示。它不是 Rust `Debug` 输出，也不是后端输入的隐式 C/LLVM 片段。

以下语法仅描述当前 `tuir 0.1` 实验 parser/printer 的目标子集。未来规范格式须在 Tuzo 类型、linkage、dispatch、ownership、closure、EH 和 provenance 模型确定后再版本化。未定义的 opcode、类型、属性或 backend payload 必须拒绝，不能以未知文本透传给后端。

本节的 `0.1` 样例首行为：

```text
tuir 0.1
```

`major.minor` 与 module schema 版本相同。major 变化表示 verifier 或语义不兼容；minor 变化只允许增加具有明确默认语义的可选结构。

### 4.2 词法约定

```text
IDENT    = [A-Za-z_][A-Za-z0-9_.$]*
INTEGER  = [0-9]+
STRING   = 双引号字符串，支持 `\\`、`\\"` 和 `\\n`
TYPE_ID  = `%t` INTEGER
VALUE_ID = `%v` INTEGER
BLOCK_ID = `^b` INTEGER
FUNC_ID  = `@f` INTEGER
GLOBAL_ID = `@g` INTEGER
```

- 空白和 `#` 到行尾的注释在 token 间可出现。
- 关键字和 opcode 使用小写 ASCII；用户名称使用 quoted string，避免名称与关键字冲突。
- ID 仅在所属表内唯一。`%t0`、`%v0`、`^b0`、`@f0` 是不同命名空间。
- 值 ID 与基本块 ID 必须按定义顺序出现；函数 ID 由 types 后的连续 `declare` 签名区先行建立，function body 按相同 ID 顺序给出定义并跳过 external 项，因此调用可前向、自递归、互递归或引用外部声明。
- 所有整数按十进制解析；数值超出目标字段范围是语法错误，而不是截断。

### 4.3 顶层文法

以下 EBNF 使用 `[...]` 表示可选，`{...}` 表示重复：

```text
file       = header, module ;
header     = "tuir", "0.1" ;
module     = "module", string, [target], types, {data}, {declaration}, {function} ;
data       = "data", global_id, "bytes", "[", [byte_list], "]", [origin] ;
byte_list  = INTEGER, {",", INTEGER} ;
declaration = "declare", func_id, string, "(", [type_list], ")", "->", type_ref,
              ["external", string, string, string, [origin]] ;
target     = "target", string ;
types      = "types", "{", {type_def}, "}" ;
type_def   = "type", type_id, "=", type_expr ;
function   = "function", func_id, string, "(", [param_list], ")", "->", type_ref,
             [origin], "{", block, {block}, "}" ;
block      = "block", block_id, ["(", [block_params], ")"], [origin], "{" ,
             {instruction}, terminator, "}" ;
```

- `target` 缺省表示 host-independent TUIR；后端在没有明确 target 时必须拒绝生成目标代码。
- 本节 EBNF 描述当前 `tuir 0.1`。C1 的 `tuir 0.2` 类型、常量与指令文法在 §8.10 冻结；落地前不得由 reader/printer 静默接受这些拼写。
- `types` 必须出现在所有 function 之前。
- function、block 和 instruction 的定义顺序就是稳定 dump 顺序。
- v0.1 的 function 名称是 quoted string；`@fN` 仅是稳定 function ID，不承担 link name 语义。

### 4.4 类型、参数和来源

```text
type_expr    = "void"
             | "bool"
             | "i32"
             | "i8"
             | "ptr", "<", type_ref, ">"
             | "block", "(", [type_list], ")", "->", type_ref
             | "func", "(", [type_list], ")", "->", type_ref
             | "struct", string, "{", [field_list], "}" ;
field_list   = string, ":", type_ref, {",", string, ":", type_ref} ;
type_list    = type_ref, {",", type_ref} ;
type_ref     = type_id ;
param_list   = param, {",", param} ;
param        = value_id, ":", type_ref ;
block_params = param, {",", param} ;
origin       = "origin", string, ":", INTEGER, ":", INTEGER,
               ["synthetic"] ;
```

`block(%t1, %t2) -> %t3` 的参数可为空，例如 `block() -> %t0`；`func(%t1, %t2) -> %t3` 同理。在 v0.1 文本中，类型引用只能指向此前定义的 type，printer 必须保持 module 类型顺序；该语法限制不定义目标 schema 的引用顺序。`void` 作为 Block/Function 结果或 `ptr<void>` 的 pointee 有效，但不能作为值、参数或 block 参数。

当前文本 origin 只编码单一文件/行/列与 synthetic 标记；文本可省略来源，builder 出口必须检查本阶段要求来源完整的节点。AST builder 接收前端同次分析的 SourceMap，通过 `span_from_node` 投影节点起点（列已是源字节列，不再次做宏列修正）；导入文件和能力诊断遵循相同映射。缺失节点结束位置、不可映射位置及 builder 合成的 CFG 基本块/汇合跳转标记 synthetic，并保留可用的触发位置。此切片仍不序列化完整半开区间、宏展开链或所有 value 的来源，不能视为完整 provenance/debug 契约已经实现。目标 schema 应表达半开 SourceSpan，并区分 operation provenance 与变量/debug-scope 映射；macro expansion、多段 span 和 desugared parent 链尚未定义。已有来源必须有非空路径和有效 1-based 位置。

### 4.5 指令和终结符

```text
instruction    = [value_id, "=",] operation, [origin] ;
operation      = "add", operand, ",", operand
               | "cmp.eq", operand, ",", operand
               | "cmp.slt", operand, ",", operand
               | "load", operand
               | "store", operand, ",", operand
               | "call", func_id, "(", [argument_list], ")"
               | "call.block", operand, "(", [argument_list], ")"
               | "call.indirect", operand, "(", [argument_list], ")"
               | "fn.address", func_id
               | "global.address", global_id
               | "field.address", operand, ",", INTEGER
               | "null.ptr", type_ref
               | "ptr.cast", operand, "to", type_ref
               | "ptr.offset", operand, ",", operand
               | "int.convert", operand, "to", type_ref ;
argument_list  = operand, {",", operand} ;
operand        = value_id | ["-"], INTEGER | "true" | "false" ;
terminator     = "return", [operand], [origin]
               | "jump", edge, [origin]
               | "branch", operand, ",", edge, ",", edge, [origin] ;
edge           = block_id, ["(", [argument_list], ")"] ;
```

v0.1 的具体形式包含：

```text
%v2 = add %v0, %v1 origin "add.tuzo":2:10
%v3 = cmp.eq %v2, 0 origin "add.tuzo":2:10
%v4 = load %v0 origin "add.tuzo":3:5
store %v0, %v1 origin "add.tuzo":3:5
%v5 = call @f1(%v2, 1) origin "add.tuzo":4:3
%v6 = call.block %v0(%v1) origin "apply.tuzo":4:3
%v6b = fn.address @f1 origin "fnptr.tuzo":5:14
%v6c = call.indirect %v6b(%v2) origin "fnptr.tuzo":6:5
%v7 = global.address @g0 origin "hello.tuzo":2:10
%v8 = field.address %v0, 1 origin "point.tuzo":3:5
%v9 = null.ptr %t2 origin "null.tuzo":2:16
%v10 = ptr.cast %v9 to %t3 origin "null.tuzo":3:14
%v11 = ptr.offset %v10, 2 origin "walk.tuzo":4:12
%v12 = cmp.slt %v10, %v11 origin "walk.tuzo":5:9
return %v5 origin "add.tuzo":4:3
jump ^b1
branch %v3, ^b1, ^b2
```

- instruction 的结果 ID 必须与 module value table 中唯一的定义对应；无结果指令不能带 `value_id`。
- `call @fN(...)` 的目标必须是声明区中的 function，并具有匹配的 module 内定义或显式 external C 声明；`call.block operand(...)` 的 operand 必须是 Block typed value；`call.indirect operand(...)` 的 operand 必须是同一签名的 Function typed value（Block 与 Function 不得混用）。三者都要求结果 ID 与签名结果类型逐项一致。
- `fn.address @fN` 的目标必须是声明区中的 function，结果类型必须恰好是该签名对应的已 intern Function 类型；它不携带外部 C 声明没有的额外语义，也不引入运行期表。
- void 调用不得有结果 ID；非 void 调用必须有结果 ID，且结果类型等于被调签名的结果类型。
- 调用参数数量和类型必须逐项等于签名；任何源语言隐式转换必须在 builder 阶段显式建模，不能由 verifier 猜测。
- `load`、`store` 和调用的完整类型不在指令中重复书写，由 operand 和签名推导；verifier 必须检查推导结果。
- `global.address @gN` 产生指向该静态字节段的 `ptr<c_char>`（旧版 `ptr<i8>` 仍可读）；verifier 检查 global 存在、结果类型是该 module 已 intern 的 `ptr<c_char>` 或 `ptr<i8>`，且 global 字节非空并以零结尾。`data` 字节段只读，当前不支持可变全局、初始化器表达式或 relocation。
- `field.address base, N` 的 base 必须是 `ptr<struct ...>`，N 是该 struct 类型定义中的字段序号；结果类型是对应字段的 `ptr<T>`，且该指针类型必须已 intern。struct 类型条目要求名称非空、至少一个字段、字段名非空且唯一，字段类型必须引用更早的类型条目（这条“只能引用更早定义”的规则使按值无限递归直接不可表达），字段不得为 void。
- `null.ptr %tN` 的 `%tN` 必须是 Pointer 或 Function 类型（pointee 可为 void），结果类型等于该目标类型；它是唯一的空值常量表示，operand 位置不接受整数 `0` 冒充空指针。
- `ptr.cast %vM to %tN` 的源 operand 与目标都必须是 Pointer 类型；结果类型等于目标 Pointer。该 opcode 只表达指针表示之间的转换（含 `void *` 桥接与源码显式强转），不表达整数 ↔ 指针转换。
- `ptr.offset %vBase, %vIndex` 的 base 必须是 pointee 非 void 的 Pointer，index 为 `i32` 或 `c_ulong`（后者要求 `tuir 0.23`），结果类型等于 base 的 Pointer 类型；语义按 C 指针算术缩放。`void *` 算术与指针减指针不在切片内（后者需要独立的 `ptr.diff` 与 target `ptrdiff` 类型）。
- `cmp.eq` 接受两个同型 i32、bool、Pointer 或 Function；Function 只支持同签名相等/不等比较。与空指针常量的比较由 builder 先把 `0` 换成同型 `null.ptr`，verifier 不接受整数冒充空值。
- `cmp.slt` 只接受两个同型 i32 或两个同型 Pointer；i32 为有符号比较，Pointer 为地址序比较。不同类型 Pointer 的关系比较必须由 builder 拒绝，不能靠隐式 `ptr.cast` 绕过；Function 不参与关系比较。
- `int.convert operand to %tN` 的 operand 与目标都必须是 i32、i8 或 bool；i8 为有符号 8 位，i8→i32 为 `sext`，i32→i8 为 `trunc`，bool 参与时按“非零 → true / 零扩展为 0 或 1”处理。i8 与 i32 的混合算术不得由 verifier 自动提升：builder 必须先显式插入 `int.convert`。
- 每个 block 必须恰有一个 terminator，且 terminator 必须是 block 的最后一个语法元素。
- `return` 的 operand 省略表示 void 返回；非 void function 不能省略。
- branch/jump 的 block ID 可以前向引用，但必须在同一 function 内定义。
- block 参数是该块入口处的 SSA 定义，按位置接收每条入边的实参；不再额外发射 Phi 指令。
- 入口块禁止 block 参数，函数入参只在 function 参数列表中声明。
- 每条入边的实参数量和类型必须与目标块参数逐一匹配；实参的定义必须支配发出该边的终结符。
- 条件分支的两条边独立传参，即使指向同一块也可携带不同值。
- 空边实参可以写 `^b1` 或 `^b1()`，规范 printer 输出 `^b1`；非空实参输出 `^b1(%v0, 1)`。循环回边使用同一规则。

例如两条分支在汇合块选择不同的值：

```text
block ^b0 () { branch true, ^b1(1), ^b1(2) }
block ^b1 (%v0: %t0) { return %v0 }
```

其中 `%t0` 必须已定义为 `i32`。block 参数在本块以及被本块支配的块中可用。

### 4.6 最小合法样例

```text
tuir 0.1
module "add"
target "aarch64-apple-darwin"

types {
  type %t0 = i32
}

function @f0 "add" (%v0: %t0, %v1: %t0) -> %t0 origin "add.tuzo":1:1 {
  block ^b0 () origin "add.tuzo":1:1 {
    %v2 = add %v0, %v1 origin "add.tuzo":1:10
    return %v2 origin "add.tuzo":1:10
  }
}
```

作为实验测试，parser/printer 可要求该样例解析为 typed module，重新打印后保持切片语义等价和稳定顺序；缺 terminator、错误类型、未知 opcode、重复 ID、越界引用和非法来源信息应失败。当前 printer 可能省略内部 block label 与部分 value origin；这些行为只说明实验 round-trip 的比较范围，不定义未来完整 schema 的来源保留规则。

### 4.7 实现状态与未来冻结条件

`tuzo-ir` 持有类型、值、指令、终结符、verifier 和文本 reader/printer。`tuzo-ir-builder` 从已检查的 AST 构造实验 IR。`Module::dump` 是独立的调试输出。

`Module::verify` 检查类型表、调用与返回规则、CFG/SSA 及现有来源记录的有效性。builder 接收共享 SourceMap，头文件声明及按需编译的函数体使用头文件 SourceMap（§8.24）。各切片的新增验证、显式转换、具名拒绝和文本往返要求见 §8。完整 provenance、调试映射和交换格式的冻结条件仍见下文及 §8.9。

本提案尚未完成所有对象模型与 schema 的设计。任一阶段的 schema 冻结前必须：

1. 对照本节 EBNF 检查 parser/printer 的接受集合完全一致；
2. verifier 覆盖类型表、签名、result 规则、支配、控制流边和 pointer element 类型；
3. 定义并测试 source origin 缺省与 synthetic 规则；
4. builder 对合法切片产生可验证 IR，对所有超出切片的节点给出带位置错误；
5. 每个 opcode/type 至少有合法 golden、round-trip 和关键非法输入测试；
6. 确认任何后端都只消费验证通过的 IR。

### 4.8 Parser、printer 和 verifier 的边界

以下职责划分是已冻结的设计决议；具体 verifier API、阶段名称与 schema 编码仍未冻结。

- **文本解析**负责词法、语法、ID 命名空间、字符串和数值范围；不负责 C 类型兼容性或目标 ABI 推导。
- **对象结构验证**负责引用完整性、类型声明/签名合法性、定义唯一性及函数/块基本结构。
- **操作类型验证**负责每类操作的 operand/result 类型、调用签名与 return 契约。
- **CFG/SSA 验证**负责边目标、block 参数、唯一定义、同函数约束和支配关系。
- **数据流验证**负责 ARC 路径结算、异常/清理路径等跨操作、跨边性质；不得以局部 op verifier 代替控制流分析。
- **阶段验证**负责当前阶段仍应成立的 Tuzo 语义。lowering 消除某语义前必须验证该语义，并把后续仍需的信息落实到目标表示或 side table；不得要求后续阶段保留已合法消除的高层节点。
- **Builder 出口检查**负责源语义可表达性及本阶段要求的来源完整性；手写 IR 的通用 verifier 可接受 unknown origin。已提供的 origin 必须有效，synthetic 节点保留可追溯 provenance 并标记 synthetic；变量/debug-scope 映射独立于操作 origin。
- printer 只打印已经通过相应 verifier 的 module；malformed module 不得生成看似合法的 TUIR 文件。
- 文本格式不允许嵌入原始 C、LLVM IR、指针地址、哈希值或未解析的 backend-specific payload。
- machine serialization 可以另行定义；它必须携带同一个 schema 版本，不能改变本节的语义。

## 5. 实验切片 verifier 与目标 verifier 契约

verifier 必须拒绝以下情况：

1. 类型引用未解析/不唯一、非法递归布局，或 `void` 出现在非结果且非 `ptr<void>` pointee 的位置；
2. function 定义无入口 block、入口 block 带参数、block 缺失 terminator 或有多余 terminator；external 声明携带 body/SSA 参数、具有不支持的 domain/调用约定/签名或链接名冲突；
3. block target 不存在、branch 条件不是 bool、边参数数量/类型不匹配；
4. value 定义缺失/重复、value metadata 与其实际定义位置不一致、跨函数使用或不被支配（可达块内；不可达块的 use 不要求支配，见 §8.21）；
5. `add`、`cmp.eq`、`cmp.slt`、`ptr.offset`、`int.convert`、`load`、`store`、`null.ptr`、`ptr.cast` 的 operand/result 类型不匹配；
6. direct call 目标不存在、参数数量/类型不匹配或结果与 void/non-void 签名不符；
7. Block call callee 不是 Block typed value、签名参数引用无效、参数数量/类型不匹配或结果与签名不符；
8. `fn.address` 目标不存在或结果类型不是该签名对应的 Function 类型；`call.indirect` callee 不是 Function typed value、参数数量/类型不匹配或结果与签名不符；
9. return operand 与函数结果不匹配，void function 返回值或 non-void function 缺少返回值；
10. 文本含未知类型/opcode、非法 ID 顺序或超出数值范围的整数。

按 §8.22，domain 为 `c` 的外部声明允许完整的聚合参数/结果；聚合的 `load`/`store` 合法（数组仍只允许 `array.decay`），聚合按值调用的 ABI 一致性由 target 阶段验证。

当前切片的 pointer 只允许指向已定义的类型（pointee 可为 void）；`null.ptr` 的目标与 `ptr.cast` 的两端必须是 Pointer；`ptr.offset` 的 base 必须是 pointee 非 void 的 Pointer、index 为 i32、结果类型等于 base 类型；`cmp.slt` 的两侧必须同为 i32 或同型 Pointer；`cmp.eq` 的 Function 两侧必须同签名；`int.convert` 的源与目标必须同为 i32/i8/bool；load/store 的 element 类型必须与结果/值一致，且不得为 void（不得通过 `void *` 直接 load/store）。上述清单只覆盖切片已有构造。目标阶段 verifier 还必须分别验证 class/protocol identity 与 owner/linkage、selector 到稳定 vtable 槽的静态 dispatch、Block capture 与调用签名、ARC strong/weak/borrowed 操作及路径结算、checked EH 控制流、defer/finally 清理顺序、async 状态转换和 target layout。每项语义须在 lowering 前保持显式并有负例；不得把它们当作与 Tuzo 无关的“未来优化”。

verifier 错误应尽可能定位到 function/block 与语义节点 origin。已有 origin 必须有非空文件路径、有效的 1-based 位置；通用 verifier 可允许来源缺失，以支持手写 IR，但 builder 阶段契约须对源节点完整性另行检查。builder 必须通过现有 SourceMap/SourceSpan 投影，不能把预处理展开位置伪装成原文件位置。synthetic 节点沿用可追溯的源 provenance 并标记 synthetic；debug 变量映射独立处理。parser 拒绝 malformed 文本，printer 只打印通过相应阶段 verifier 的 module。

parser 负责未知 token、ID 字面量及整数范围等文本错误；verifier 负责已构造 module 的引用、类型、签名与 CFG 不变量。完整目标 verifier 还须按阶段验证 Tuzo dispatch/linkage、Block、ARC、EH、defer/async 和 target layout 约束；每项规则须与所处阶段匹配，不能要求已合法消除的高层节点仍存在。

## 6. 文本交换与序列化原则

未来稳定 schema dump 的要求：

- 第一行输出 schema header，target 有值时在 module 声明后单独输出；
- module/function/block/value 使用稳定的定义顺序和编号；
- 类型和 origin 显式打印；
- 不打印内存地址、哈希随机顺序或 Rust Debug 实现细节；
- source path 使用规范化形式，必要时由 fixture 设置路径根；
- 经冻结的 schema 文本用于人读、golden fixture 和机器交换；当前实验文本与 `Module::dump` 均不构成稳定交换契约；
- malformed module 不得 dump 成看似有效的 backend 输入，必须先 verifier。

## 7. Lowering 与后端边界

### 7.1 前端到 Typed Tuzo IR

builder 将已完成所需语义分析且在当前阶段支持范围内的节点转换为 typed Tuzo IR：

- 缺少确定类型、语义属性或必要来源的节点不得发射；
- 不支持或无法无损表达的语义返回包含文件、行、列和能力名称的错误；
- 不允许静默丢弃节点、改写成整数占位或拼接原始 C；
- 现有 C codegen 不参与 TUIR 的类型、ownership、异常或控制流决定。

### 7.2 阶段 lowering

每个 lowering pass 必须声明输入/输出阶段、消除的语义、保持的可观察行为、来源/debug 信息处理方式及 verifier。Tuzo-specific 元数据只有在其约束已经由 verifier 检查、并被目标表示或 side table 保留后才可消除。多 TU 静态 dispatch 的稳定槽位和 owner metadata 必须在目标 ABI lowering 中显式落实。

### 7.3 后端

后端 adapter 只能消费通过其输入阶段 verifier 的 IR；对未支持的能力显式报错，不得重新解析源代码或猜测源语言类型、Block ABI、ownership、EH、selector/vtable 或目标布局。C99/LLVM backend 可作为 adapter，但不得反向定义 Tuzo 语义。

## 8. 分阶段验收与待设计项

### 8.1 初始实验切片验收

当前 scalar/CFG/Block-value-call 切片的验收样本可继续作为 builder/parser 的局部测试，但通过它不构成 TUIR 标准冻结或 Tuzo 语义覆盖证明：

```c
int add(int a, int b) { return a + b; }
int invoke(int (^f)(int), int x) { return f(x); }
```

第一项验证标量表达式与直接函数建模；第二项仅在前端当前支持该 Block 声明形态时验证“已存在 Block 值的调用”，不要求 builder 构造 Block literal 或捕获环境。

验收必须证明：

1. 正常 Tuzo 前端产生具备来源位置的输入 AST；
2. builder 仅对受支持子集成功，输出经 verifier 接受的 typed TUIR；
3. verifier 对每一类 v0.1 opcode、类型、签名、return 和 CFG 边有非法样例；
4. 实验 parser/printer 的合法样例 round-trip 稳定，非法语法拒绝；
5. 未支持节点返回带源位置的 capability error，不静默丢弃；
6. 不宣称 C99 adapter 已取代现有 codegen，除非完成独立等价性验证。

### 8.2 完整 schema 与语义扩展门槛

以下源语义决议已冻结；稳定 schema 与具体实现仍须满足各自章节的 verifier/lowering 契约。未冻结的 C 语法/类型能力在契约完成前必须 capability error，不得借助宿主 C 编译器补语义：

1. 整数源类型/运算见 §8.5；C1 的整数、`_Bool`、`float`/`double`/`long double` 类型与显式转换 schema 已在 §8.10 冻结；复数、指针算术、aggregate layout 与 atomic/volatile 操作仍需独立契约及显式 target layout。
2. 函数 identity、声明/定义与 effects/ABI 属性边界见 §8.3；具体 calling-convention/attribute 矩阵及编码仍待设计。
3. Tuzo object model、owner metadata、静态派发与 slot 的语义规则见 §8.4；稳定 schema 编码仍待设计。
4. Block 签名、capture 快照/byref cell、escape/lifetime 与资源结算见 §8.6–§8.7；O1 目标 ABI（按值标量捕获、栈 literal、descriptor 子集、仅 LLVM）已在 §8.6 冻结，byref cell、copy/dispose 与通用 capture schema 仍待设计。
5. ARC ownership、路径结算与清理优先级见 §8.7–§8.8；runtime 原子性/内存序与目标 API 映射仍属运行时契约。
6. checked EH、cleanup 全序、首版不可取消 NPTask 与 await 所有权见 §8.8；EH/async schema、状态机和 runtime lowering 仍待设计；不支持的目标能力必须拒绝。
7. provenance 必须可追溯，debug variable mapping 独立且可 unavailable，见 §8.9；序列化、调试格式和 sidecar/build identity 细节仍待设计。

每项契约必须给出对象模型、文本表示、阶段 verifier 不变量、lowering 义务、后端义务和正负样例，之后才能进入相应实现。不得用“保留任意字符串”、backend payload 或隐式 C 行为绕过 schema。

**冻结状态**：§8.3/§8.4 identity 与调用 contract、§8.7/§8.8 cleanup/异常/任务所有权、§8.6/§8.7/§8.8 Block 与跨挂起保活的源语义决议已在本轮收敛；§8.6 的 O1 Block ABI 子集（clang 布局、`_NSConcreteStackBlock`、flags=0 descriptor、internal thunk、栈 literal 生命周期、拒绝清单）已冻结为可执行切片；§8.10 的 C1 标量契约已于 2026-11-16 冻结并实现（builder、LLVM 后端、verifier 与差分 oracle 均已落地）；§8.11/§8.12 的 C2a/C2b 头文件外部函数切片同日实现（按引用声明、`static` 内部链接、`restrict` 擦除、variadic 直接调用与默认实参提升；variadic 定义/间接调用/函数地址见 C4c §8.23），§8.13 的 C2c 枚举常量与 enum 类型同日实现（enum 按底层整数表示、常量降为 `int.const`、头文件自解析跟随 TU 方言）。其余 target ABI、runtime 与 debug 投影，以及 TUIR 通用 schema 本身不因此自动冻结。Target-specific 名字编码、签名串/copy-dispose 映射、ARC runtime calls、DWARF 版本与 location 编码属于后续映射选择，只要不改变已冻结语义即可留给 backend.

跨章节重复事项由语义所有者维护：Block capture 的资源结算由 §8.7 负责；任务完成/失败与 await ownership 由 §8.8 负责；区域清理顺序由 §8.8 负责。未完成目标映射的后端能力必须拒绝或显式标为不支持，不得用弱化行为冒充完整 TUIR 语义。

### 8.3 函数与 module linkage 契约（identity/effects 边界已审定；schema 待设计）

本节只定义函数符号与 module 声明解析契约。类 owner、vtable、selector 槽位和 metadata 属于 §8.4 Tuzo object-model 契约，不在此重复展开。下列 identity 与声明职责为已审定决议；语法、linkage 属性枚举、跨语言 ABI 兼容矩阵仍未冻结。

**对象模型**

- function declaration 与 definition 是同一 symbol 的两种实体状态：声明有规范签名及 linkage 属性、无 body；定义有相同 identity/signature 并携带 body 与来源。一个 symbol 可在多个 module 中被声明、在链接输入集合中至多有一个强定义；递归/前向调用按 identity 引用，不依赖文本定义顺序。弱定义、common、alias 等选择规则不在本契约中定义.
- Callable contract 包含源级参数/结果类型、variadic 属性及 `may_throw`/`may_suspend` 效果；这些效果必须在声明与定义间完全一致，并由调用点验证。Effects 不属于 external symbol identity，也不单独改变目标 ABI；若某 ABI 属性确实改变调用约定、参数/结果传递或符号解析，则它是独立的 ABI/linkage 属性，必须进入声明兼容检查及 ABI lowering，但仍不改变源级 symbol identity。源级 async callable 的结果是完成时的 `T`，不隐式改为可供用户保存的 `NPTask<T>`；任务句柄由显式 spawn 产生（`async_semantics_v1.md`）。lowering 内部的任务返回 ABI 必须与源级 callable contract 分开记录。
- **函数符号 identity（决议）**：具有 external linkage 的引用通过显式 symbol identity 解析；其链接键由 linkage domain 与目标 ABI 下的 canonical link name 组成，不由 module-local ID 确定。internal/private identity 限于所属 module/TU。mangling 是 lowering 将已确定 identity 映射为目标符号名的机制，不反向定义源语言 identity。当前 Tuzo 方法 ABI 使用 `N_`/`T_`/`IM_`/`CM_` 等分段编码，C 全局函数与 `main` 保留原名；现行方法编码不保证对所有合法源码名无碰撞（含 `$` 名称目前无保证），故不能直接把现有字符串 mangling 当作通用 canonical identity。无碰撞编码/冲突诊断策略仍待设计。
- **声明兼容性（决议）**：源语言 C/Tuzo 的声明兼容与转换在 builder 前完成；同一个 TUIR external identity 的多处声明必须具有相同规范化 IR signature 与 linkage/calling-convention 属性，定义必须与该签名一致。不能在 IR 中以“相似”签名合并；未完成源语言兼容性判定的节点不得由 builder 猜测接受。variadic、属性、TLS/visibility 等具体字段的兼容矩阵待设计。
- 外部符号（C 函数、系统 ABI 入口）显式携带调用约定、canonical link name/import identity；未声明的符号不得凭空生成。linkage 种类与属性组合仍待定义。

**文本表示（草案，示意非冻结）**

```text
declare @s0 (i32, i32) -> i32 symbol (domain "c", link "add")
define  @s1 (i32) -> i32 symbol (domain "tuzo", link "N_math$F_rec") { ... }
call @s0(1, 2)
```

`@sN` 是 module-local handle；`symbol(domain, link)` 才表示 external identity。示意只表达 identity 与实体状态分离，不冻结具体语法、C ABI 属性或 Tuzo 无碰撞 mangling。

**解析与验证契约**

- module 内先收集 symbol declaration，再解析所有调用/地址引用；因此定义可晚于引用，也可递归引用自身。module-local ID 只用于文件内引用，不参与跨 module identity。
- module verifier 检查同一 identity 在本 module 中的规范签名、linkage domain、canonical link name 与调用属性一致，所有引用解析唯一，且定义与声明签名完全一致。
- link-set verifier/linker 检查多个 module 中同一 identity 的声明一致性及强定义唯一性。若编译阶段没有完整 link set，module verifier 不得声称验证了全程序唯一性；现有强符号重复定义由 linker 拒绝。
- C/Tuzo 源声明兼容由前端判定并先于 builder；TUIR 不重复实现 C composite type 兼容算法，也不接受仅靠相似 IR 类型合并的声明。

**lowering 与后端义务（草案）**

- lowering 将已解析的 symbol identity 与调用约定映射到目标符号引用；同一 identity 在所有使用点必须映射一致。若目标符号编码可能碰撞，lowering 必须报错，不能静默合并不同 identity。
- 后端只消费显式解析的 symbol reference、linkage 与调用约定；不得从源码显示名或 module-local ID 猜测外部 identity。

**正负样例（草案）**

- 正例：module-local ID 不同，但 domain 与 canonical link name 相同、规范签名相同的声明/引用解析到同一 external identity。
- 正例：C 全局符号 `add` 的目标 link name 保持 `add`；Tuzo namespaced function 的 link name 由其确定的 identity 经目标 lowering 产生。
- 负例：同一 identity 的声明与定义具有不同规范签名或调用约定 → module/link-set validation 拒绝。
- 负例：不同 identity 经 mangling 得到同一目标符号名 → lowering 报 identity collision，不得合并。
- 负例：只凭相同源码拼写、没有相同 linkage domain/canonical link name 的两个 external declaration → 不得合并。

### 8.4 Tuzo object-model 契约（核心语义承接现有架构；schema 待设计）

本节规定 class/protocol/method 声明、静态派发槽和 owner metadata 在 TUIR 中必须表达的语义。跨模块函数符号仍由 §8.3 负责；本节不重述函数 external identity，也不把当前 C codegen 的字符串拼写规定为 TUIR schema。

**对象模型**

- class 与 protocol 是名义类型实体，不因源码显示名或结构相同而自动合并。跨 module 的引用必须解析到同一显式声明 identity；仅同名不足以建立身份。class 的 superclass 与 protocol 的父协议/conformance 是有向引用，必须解析到唯一实体；继承环和非法重复关系由 object-model verifier 拒绝。
- method declaration 描述所属 class、method kind（instance/class）、完整 selector、规范化签名及其来源；implementation 是该声明的 body-bearing 实体。method identity 至少区分 owner class identity、method kind 与完整 selector。参数标签、selector 冒号和异步/variadic 等影响调用语义的信息不得只靠去冒号的显示名恢复。
- **派发行为承接既有架构**：instance message 在编译期解析为 receiver 静态 class 对应的签名与 uniform instance-vtable slot，不存在运行时按名查找。相同 selector 可在不同 class 有不同签名，因此 slot identity 不取代 method signature；调用必须由静态 receiver class 选择兼容的 method contract。class method 通过独立 meta-vtable/类方法路径表达，不占 uniform instance-vtable 槽。
- instance slot 的跨 TU 稳定规则承接 R1/R6：共享声明形成公共段，TU-local 声明形成仅本 TU 可用的私有尾；预编译库提供的 slot manifest 是冻结前缀，新 selector 只能追加，不能重编号。TUIR 必须显式表达 slot identity、分段/可见性与适用的 manifest 约束，不能依赖 module-local 顺序或后端遍历顺序。
- 当前实现将 selector 的所有冒号剥除后作为实例 slot key，并以该键形成全局槽表；目标 schema 尚未冻结此编码。若两个不同完整 selector 映射到同一 slot key，builder/verifier 必须拒绝歧义或使用无碰撞的显式 slot identity，不能静默合并。实现链接名 mangling 与 slot identity 是不同概念。
- **owner 与 metadata 承接 R2**：class owner 是其 `@implementation` 位于 translation unit main file 的 TU；owner 产生真实强 metadata，声明-only client 产生弱 stub，多个 owner 的重复强定义由 linker 拒绝。类别实现不取得 class metadata ownership，只能提供其声明允许的 method body/关联信息。owner 归属必须由 module 输入显式记录或可验证地推导，不得由链接顺序或源显示名猜测。
- **protocol conformance** 是 class metadata 上的显式关系；父协议关系递归可查询。协议方法进入可派发接口前必须确定其对 class method set/slot layout 的影响；protocol declaration 的传播/归一化不能由后端隐式扫描源码完成。具体协议方法槽与可选方法编码在 schema 中仍待定。

**文本表示（草案，示意非冻结）**

```text
class @c0 symbol @s_class { superclass @c_base; conforms @p0 }
protocol @p0 symbol @s_proto { inherits @p_base }
method @m0 owner @c0 kind instance selector "setObject:atIndex:"
       signature (ptr<object>, i32) -> void slot @slot0 visibility public
owner @c0 in module @m_impl
```

`@cN`、`@pN`、`@mN`、`@slotN` 只是说明类型实体、方法实体与槽位实体应可区分；该示意不冻结句法、selector mangling、布局或 metadata 编码。

**验证与 lowering 契约**

- object-model verifier 检查名义引用唯一且完整、继承/conformance 图合法、method owner/kind/selector identity 唯一、声明与实现签名及调用属性一致，并验证每个静态 dispatch 目标对应接收者静态类型下唯一且签名兼容的方法/槽。
- module verifier 检查 owner 归属与 metadata definition kind：每个有 owner 的 class 至多一个强 metadata definition；非 owner 的声明视图只能产生约定的 weak stub；仅有声明而无实现的 class 不得因此被错误判为缺失 owner。跨 module 的强定义唯一性仍由 link-set verifier/linker 检查。
- slot verifier 检查共享公共段在同一 link set/manifest 下具有相同 identity、顺序与 ABI 签名；private slot 不得被另一 module 引用。manifest 是输入约束，不得被 verifier 或编译器重写。若没有完整 link set，静态 verifier 不得声称完成了运行期布局一致性保证。
- `__sig`（R3）负责运行期发现公共派发段不一致，私有尾差异合法；`__layout_sig`（R4）负责运行期发现 ivar 布局不一致。TUIR verifier 与 lowering 必须保留足够的公共方法/签名和 ivar 布局信息生成这些检查，不能以 module verifier 取代它们，也不能把两种签名混为一项。
- lowering 将经过验证的 method/slot/owner identity 转成目标 vtable、meta-vtable、metadata 与符号引用；所有调用点必须保持相同的静态派发目标和 ABI 签名。目标符号名碰撞必须诊断，不得把不同 method identity 合并。
- 后端只消费显式 class/protocol/method/slot/owner 关系及已验证的布局义务，不得从显示名、module-local ID、源码扫描顺序或 C 结构体偶然布局推断这些语义。

**正负样例（草案）**

- 正例：两个 module 对同一 class/protocol import identity 的引用解析为同一名义实体，即使本地 ID 不同。
- 正例：两个 class 声明同一 instance selector，但各自具有不同合法签名；selector 可共享全局槽位，调用按 receiver static class 使用各自已验证的签名。
- 正例：library manifest 中已有的公共槽保持原位，client 新增 selector 追加；私有方法只在其 owner TU 内派发。
- 正例：owner TU 输出强 class metadata，声明-only client 输出弱 stub；整个 link set 只有一个 owner。
- 负例：只凭 class/protocol 同名合并两个未关联的 nominal identity → 拒绝。
- 负例：同一 class、同一 method kind 与 selector 出现不兼容声明/多个冲突实现，或不同完整 selector 经 slot-key 编码碰撞 → 拒绝，不能静默覆盖/合并。
- 负例：非 owner TU 定义强 metadata，或私有 slot 被跨 module dispatch 引用 → module/link-set validation 拒绝。
- 负例：公共 slot/signature 或 ivar layout 不一致 → 保留相应 `__sig`/`__layout_sig` 运行期失败义务；不得静默运行。

**O1 冻结切片（对象消息，仅 LLVM）**

下列组合描述第一个对象切片冻结时的范围，后续支持见 O1 实现记录。O1 不引入 `Type::Object`/`msg.send`：对象模型身份与槽位验证发生在 builder，IR 只承载已降低的静态槽派发（`field.address` + `load` + `call.indirect`），与 §3.6 的零成本要求一致；语义级 schema 仍按本节目标另行设计。

- **目标模式**：声明式 Foundation（`#import <Foundation/Foundation.htu>`）+ 预编译 `libtuzofoundation.a` / `libtuzo.a`。本 TU 独占拥有其 main file 中 `@implementation` 的 class（R2，metadata 强符号）；非 owner class 不输出 weak stub，直接引用库中的强定义。
- **类型映射**：每个 class 对应一个 `struct` 类型，字段顺序为祖先 ivar 展平后接自身 ivar；root class 隐含 `isa: ptr<NPClass>`、`retain_count: i32`。对象指针 `Foo *` = `ptr<struct Foo>`；`id`/`instancetype` = `ptr<struct NPObject>`；`Class` = `ptr<struct NPClass>`；方法第二个参数 `SEL` 按值传 `struct { ptr<i8>, i32 }`；`BOOL` 按 C `int` 映射为 `i32`。O1 支持 i32 与指针类型的 ivar；其它 ivar 类型拒绝。
- **方法函数**：实现符号沿用现有链接名 `T_<flat>$(IM|CM)_<首标签>$A_<冒号数>[$A_<标签>...]`，参数为 `(self, SEL, ...)`，返回类型取声明签名；方法体函数为 weak 定义。`self` 静态类型是其 owner class 的对象指针。
- **槽表**：优先采用 CLI 传入的 manifest（预编译库冻结前缀，只追加不重编号）；无 manifest 时按去冒号键排序，公共方法（本 TU 通过导入看到的声明）排在私有段之前。slot key 仍是“全冒号剥除”的 selector；两个不同完整 selector 映射到同一 key 时 builder 拒绝。
- **派发**：instance 消息按 receiver 静态 class（`expr_type` 的 `class_ref` 或命名指针）解析方法并取 slot；只有接收者静态 class 及其祖先可见的方法可派发，私有方法仅其 owner TU 可见。降低为：nil 保护 → 读 `isa`（class struct 字段 0）→ 读 `NPClass.vtable`（字段 3）→ 取 vtable 槽 `3 + slot` → `call.indirect`。无运行期按名查找。class method 消息按现有架构静态解析为对实现符号的直调。
- **`final` 方法（冻结的源语言契约）**：仅在普通 `@interface` 声明的返回类型括号之前写 `- final (int)readValue;` 或 `+ final (int)readValue;`。可与 `async` 一起使用。实现处不重复修饰符；旧后缀拼写、协议、category、实现定义和普通 C 风格函数上的修饰符均不合法。`final` 不是全局保留字。
- **继承**：子类不得声明或实现祖先的同类、同完整选择子的 `final` 方法；`+` 与 `-` 独立。category 不得替换 `final` 方法。检查属于共享前端，对可见祖先声明生效；跨 TU 应通过共享 `.htu` 导入契约，不新增链接期检查。
- **派发与 ABI**：`final` 不改变方法签名、实例槽位或类方法的静态解析。实例调用保留 nil 语义；LLVM 可在 owner TU 比较实际槽目标与已知方法地址，相同才走直调，否则仍走该槽。类方法不因 `final` 增加槽位。后端对方法体的其他能力限制与此契约无关。
- **metadata**：owner class 输出 `NPClass` 全局（name/superclass/instance_size/vtable/class_vtable/protocols/protocol_count/dealloc/kvc_entries/init_instance 字段布局与 `runtime.h` 一致）与 uniform vtable 全局。vtable 头三字段 `__sig`/`__layout_sig` 在 O1 置 0、`__layout_text` 置空：本切片不生成 R3/R4 运行期校验调用；继承槽填 owner 的实现符号（库中 weak 定义），本 class 声明但无实现的槽填 null。`class_vtable`/`dealloc`/KVC/init hook 在 O1 为 null（class method 直调不依赖 meta-vtable）。
- **全局数据**：符号全局允许 `internal|external|weak` 链接性与重定位初始化（函数/全局地址、i32/i64 常量、zero）；LLVM 后端输出对应 `internal`/`global`/`weak` 定义；C 后端遇到符号全局显式拒绝。
- **实例 `super`**：从当前实例方法所属类的直接父类开始查找 selector，调用最近声明该方法的祖先并传入原来的 `self` 和 selector。本 TU 持有并实现的虚方法通过祖先 vtable 槽和 `call.indirect` 调用；非虚 `direct` 方法及外部 owner（包括预编译 Foundation）通过 `method` 域符号直调。无新增 opcode。类方法 `super` 仍显式拒绝。

- **O1 边界（builder 显式拒绝）**：`+` class method 的实现；类方法 `super`；property/`@synthesize` 合成；category/protocol 方法注入；ARC retain/release 插入（切片不产生引用计数操作，程序依赖后续 ARC 切片）；EH/async/defer；结构体/浮点 ivar 与非标量方法参数（SEL 除外）；非 64 位目标。
- **验证**：builder 负责名义引用、方法签名、槽位唯一性和可见性检查；IR verifier 负责全局初始化形状、指针/符号引用与调用 ABI 签名一致性。

**O1 实现记录（已接通 LLVM，C 后端显式拒绝）**

- **外部符号域**：verifier 现接受两个 external domain。`c` 域保持原规则（i32/pointer 参数，i32/void/pointer 结果）；新增 `method` 域供预编译库的方法实现使用——参数额外允许 `i8`/`bool`/按值 struct（`SEL`），结果额外允许 `i8`/`bool`。两个域都要求 symbol 无 body。
- **非 owner class**：不生成 weak stub，class metadata 与 vtable 均以 `extern` 全局引用库中的强定义（与 R2 的“所有权派生”一致）；owner class 的 class metadata/vtable 为强定义，方法体为 weak 定义。
- **SEL 全局**：每个 selector 一个 internal 数据全局 `__tuzo_sel_<去冒号、非字母数字换 _>`，初始化 `{ address <名字字符串>, i32 fnv1a(name) }`；消息发送处 `global.address` + 展开为两个标量值后按 `struct SEL` 传参。
- **nil 语义**：slot 临时、零值、null 比较与分支都放在接收者所在块；SEL 载入、实参求值与调用全部位于非 nil 块，因此 `nil` 接收者只求值接收者表达式，实参副作用被跳过（与 C `recv ? call(...) : 0` 一致，差分测试覆盖）。
- **CLI**：`-pipeline tuir -tuir-backend llvm` 链接模式自动链接 `libtuzo.a` 与声明式 Foundation（与 C 路径同策略）；`--slots` manifest 可用于 TUIR 模式；`-emit-tuir` 文本经 `parse_text`/`print_text` 往返后仍可由 LLVM 后端编译执行（测试覆盖）。
- **测试**：`crates/tuzoc/tests/tuir_cli.rs` 的 `object_*` 用例以手写 clang C 参考程序做差分（Counter 计数 `42`；继承覆盖 + nil 接收者 + nil 跳过实参），并覆盖实例 `super` 跨过未声明该方法的中间父类、保留实参副作用、直调 Foundation `NPObject -init`，以及 unity 模式的显式拒绝。
- **同步类方法与变参方法**：TUIR LLVM 已支持同步 `+` 方法定义和跨 TU 调用。类方法的 `self` 为 `NPClass *`，`[self selector]` 按当前类静态解析方法并传入实际 `self`。变参方法沿用 C 变参 ABI，`self` 和 `SEL` 属于固定参数，变参实参遵循 C 默认提升。Darwin arm64 的双后端验收覆盖类消息、虚派发实例消息和实例 `super`。类方法中的 `super` 仍显式拒绝。

### 8.5 整数类型与整数运算契约（源语义已审定；C1 schema 见 §8.10）

本节只覆盖整数类型、整数常量、整数转换与整数运算。浮点/复数、指针算术与地址空间、aggregate、qualifier/atomic 不在本节；§8.2 第 1 项因此仍保持未完成状态，本节只是其整数子集。

**对象模型**

- Typed Tuzo IR 的源级整数类型保留 C 基本整数种类（`char`/`short`/`int`/`long`/`long long` 及 signed/unsigned；`_Bool` 单独）。种类/rank 是语言类型信息，宽度与对齐由明确的 target data layout 决定；target-neutral 阶段不得写死表示宽度。`int32_t` 等标准定宽拼写是 typedef，前端解析后使用其底层类型 identity，不另造源级身份（承接 §3.2）；lowering 可在 target 已知时使用定宽机器类型。
- `char` 的符号性由目标决定，必须由前端或明确 target layout 给出；IR 不得默认 signed。同一宽度的 signed 与 unsigned 是不同身份；宽度相同但 C 种类/rank 不同（某些目标 `long` 与 `int` 同宽）仍是不同 C 类型身份，不能仅凭宽度合并。
- 整数常量必须携带前端按 C 规则（进制、后缀、候选类型序列与可表示性）确定的源级整数类型；IR 不得自行用“默认 int”或“能装下就用最小类型”重新推断。常量是否可由该类型表示，需在 target data layout 已知时验证；不得静默截断。
- 转换必须显式：IR 不承载隐式整数转换。整数提升与 usual arithmetic conversions 由前端完成，并以显式转换操作表示。verifier 不重新推导 rank/宽度，遇到 operand 类型不匹配必须拒绝，不得自动插入转换。
  - 符号扩展、零扩展、截断、同宽 signed/unsigned 重解释是不同操作，不得合并为单一 `cast`。
  - `_Bool` 与整数互转必须显式；整数转 `_Bool` 的结果语义是“不等于 0 → 1”，不得把任意整数直接当作 `bool` 使用。
- 运算语义按符号性区分：
  - add/sub/mul 的位级操作相同，但溢出语义不同。signed 溢出在 C 中是未定义行为；unsigned 溢出按 2^N 取模。IR 必须保留该区别，不得把 signed 运算规范化为 wrapping。
  - div/rem 的 signed 与 unsigned 是不同操作；常量除数为 0 必须拒绝，运行时除零仍是 UB，不得由 verifier 或 lowering 定义结果。
  - shift 按方向与 signedness 区分（算术右移 vs 逻辑右移）；移位量为负或 >= 位宽是 UB，常量情形 verifier 必须拒绝，运行时情形 lowering 不得插入隐式掩码。
  - 比较产生 `bool`；signed/unsigned 比较语义不同，不得因位宽相同而互换。
  - 位运算 and/or/xor/not 的位结果与 signedness 无关，但结果类型必须等于前端决定的类型。
- 指针算术、浮点/复数、atomic/volatile 访问不在本节；相应契约完成前，builder 遇到这些形式必须报 capability error。
- 当前 v0.1 的 `add`/`cmp.eq` 只是 i32 实验切片，不定义上述通用语义（承接 §3.5）；不得把其简化行为推广为通用整数规则。

**文本表示（草案，示意非冻结）**

```text
type %t0 = c_int          # 宽度由目标 layout 决定
type %t1 = c_uint
%v1 = int.convert %v0 to %t0
%v2 = int.convert %v1 to %t1
%v3 = add %v2, %v2 : %t1
%v4 = sdiv %v1, %v1 : %t0
%v5 = cmp.slt %v1, 0 : %t0
```

示意只说明三件事：源/目标类型都显式、转换是独立操作、运算按 signedness 区分。C1 已在 §8.10 冻结规范拼写（`c_int`/`c_uint` 等）与指令名（`cmp.slt`，不是 `icmp.slt`）；本段示例只示意语义。`int.convert` 是 target-neutral 的源整数转换；target-aware lowering 按两端宽度和 signedness 选择扩展、截断或同宽重解释，不能把 signed int 到 unsigned int 一律称为 `zext`。

**验证与 lowering 契约**

- builder 前置条件：前端必须已完成 C 整数提升、usual arithmetic conversions、字面量定型与 typedef 归一。未完成或无法确定的节点必须报 capability error；builder 不得默认 signed int，也不得按当前 host 宽度补全。
- 整数 verifier 检查：operand/result 均为整数（比较结果为 `bool`）；转换的源/目标类型合法且显式；同一指令内不存在隐式转换；常量位于其声明类型范围内；常量除零与常量移位越界被拒绝；signed/unsigned 专用操作与 operand 类型一致。
- verifier 不执行 C 类型兼容算法：它只检查 IR 已声明的类型与操作是否自洽，不判断 `int` 与 `long` 在某个目标上是否应合并。
- 需要宽度/对齐/rank 的验证或 lowering 必须收到明确 target 与 data layout；target-neutral 阶段只检查结构一致性，不得声称已验证目标宽度语义。
- lowering：同一整数类型的位宽与 signedness 在所有使用点必须一致。不得为适配后端而把 signed 运算改成 wrapping、把 UB 移位改成掩码、或把 unsigned 比较改成 signed 比较；目标不支持某个宽度时必须报错，不得静默提升。
- 后端只消费显式整数类型、显式转换与显式 signedness，不得根据 C 编译器默认值或 host 类型重新推断。

**正负样例（草案）**

- 正例：`unsigned a = 1; a - 2` 产生该目标的 unsigned int 减法，结果按 2^N 取模；IR 保留 unsigned 身份，不插入 signed 转换。
- 正例：`char c; c + 1` 在 char 有符号时表示为 `sext c_char -> c_int` 后做 `c_int` 加法；char 无符号时用 `zext`。选择由目标与前端决定，IR 不猜。
- 正例：`int32_t x` 经前端解析为其底层 typedef 类型后，与该底层类型是同一身份；不能把 typedef 拼写当成新的 IR 整数类型。若某目标无法满足 `int32_t` 的标准宽度要求，target-aware 阶段拒绝，而不是换用近似类型。
- 负例：`add` 的 operand 分别为 `i8` 与 `i32` 且没有显式转换 → 拒绝，不得自动提升。
- 负例：把 signed 溢出规范化为 wrapping，或把常量除零/移位越界折叠成某个值 → 拒绝。
- 负例：仅因宽度相同就合并 signed 与 unsigned，或合并 `long` 与 `int` → 拒绝。
- 负例：target-neutral 阶段声称已验证目标宽度/对齐，或在缺少 target 时执行依赖宽度的 lowering → 拒绝。

**已审定决议：整数表示形态**

- Typed Tuzo IR 保留 C 整数种类与 rank；target data layout 解析其宽度、对齐及实现相关表示。target-neutral module 因此可跨目标保持源级类型身份，不得提前归一为 `i32` 等机器类型。
- typedef（包括 `int32_t`）在前端解析为底层类型，不产生新整数身份。lowering 可在 target 明确后把源级整数类型映射为定宽机器类型；映射必须满足该 target 的 C data model 与 typedef 要求，不满足即报错。
- target-neutral verifier 只验证源级类型引用、显式转换和操作类别的一致性；常量表示范围、移位上界、截断位宽及其他依赖宽度的性质延至 target-aware verifier。未完成这些检查的 module 不得进入依赖宽度的 lowering/backend。
- 不采用“builder 入口一律强制 target、IR 只存定宽类型”的方案：它会破坏 §3.1 已允许的 target-neutral Typed Tuzo IR，并把目标表示过早混入语言级类型 identity。

**边界决议与待设计项**：常量表达式的语言语义与类型由前端确定；builder 保留已定型常量和显式运算，不负责改变可观察诊断。常量 folding 是可选优化，须遵循已定 C 整数语义并保留 provenance；verifier 检查 folded result 与其类型/范围自洽，不要求某个阶段必须折叠。位域的存储单元布局、分配顺序及访问 ABI 依赖 target，必须有显式 layout 才能 lowering；枚举兼容类型由前端按 C 规则确定，未实现时 builder 拒绝。`_Bool` 转换按 §8.5 规范化。指针算术、浮点/复数、atomic/volatile 各自契约冻结前，TUIR builder 不得发射近似整数/普通 load-store 表示，必须 capability error。

**验证清单与测试矩阵（拟议；1 项已落地）**

下表把本节规则映射到阶段与断言。宽度无关的规则归 target-neutral verifier；依赖宽度、对齐或表示范围的规则归 target-aware verifier 或 lowering。测试名是计划名，只有标注“已有代理测试”的项在当前 v0.1 切片可执行。

| 检查项 | 负责阶段 | 断言 | 计划测试 | 当前状态 |
|---|---|---|---|---|
| 种类身份 | target-neutral verifier | 同宽不同 C 种类不合并 | `integer_identity_kind_not_width` | 待 schema |
| typedef 归一 | builder | typedef 与底层类型同一身份 | `integer_typedef_alias_identity` | 待 schema |
| 字面量定型 | builder | literal 携带源级整数类型 | `integer_literal_typed` | 待 schema |
| 字面量可表示 | target-aware verifier | 超出该目标下类型范围即拒绝 | `integer_literal_out_of_range` | 待 target layout |
| 显式转换 | target-neutral verifier | 类型不匹配且无转换即拒绝 | `integer_add_requires_conversion` | 已有代理测试 |
| 转换种类 | parser / target-neutral verifier | sext/zext/trunc/重解释不可互换 | `integer_conversion_kinds_distinct` | 待 opcode |
| signed 溢出 | lowering | 不折叠为 wrapping | `signed_overflow_not_wrapped` | 待 lowering |
| unsigned 溢出 | target-aware verifier / lowering | 按 2^N 取模且语义显式 | `unsigned_wrap_modulo` | 待 opcode |
| 除法/取余 | target-neutral verifier | signed/unsigned 操作不可互换 | `integer_div_signedness` | 待 opcode |
| 常量除零 | target-neutral verifier | 常量除数为 0 即拒绝 | `integer_constant_div_zero` | 待 opcode |
| 负移位量 | target-neutral verifier | 常量移位量为负即拒绝 | `integer_shift_negative` | 待 opcode |
| 移位上界 | target-aware verifier | 常量移位量 >= 位宽即拒绝 | `integer_shift_ge_width` | 待 target layout |
| 比较符号性 | target-neutral verifier | signed/unsigned 比较不可互换 | `integer_compare_signedness` | 待 opcode |
| 整数转 bool | target-neutral verifier / lowering | 非 0 → 1，不直通 | `bool_conversion_normalizes` | i32/bool 已落地 |
| target-neutral 延迟 | target-neutral verifier | 无 target 时不声称已验证宽度性质 | `targetless_skips_width_checks` | 待 target 字段 |
| 宽度 lowering | lowering | 无 target 拒绝执行 | `width_lowering_requires_target` | 待 lowering |
| 后端补全 | backend | 不静默插入提升/截断 | `backend_no_implicit_promotion` | 待 backend |
| v0.1 回归 | verifier | 实验切片 i32 行为不变 | 既有 round-trip/verifier 测试 | 已覆盖 |

当前落地的检查包括 `crates/tuir/src/lib.rs` 的 `rejects_add_with_non_i32_operand`（拒绝 `bool` 操作数，代理验证不自动插入转换）与 `rejects_invalid_integer_conversions`（指针/未定义/非标量目标及结果类型不符均拒绝）；`crates/tuzoc/tests/tuir_cli.rs` 的 `scalar_conversions_match_clang_c` 用独立 clang C 参考程序在 O0/O2 差分验证整数↔bool 归一、赋值值与短路混合算术。其余测试待类型/opcode schema 扩展后落在 `crates/tuir` 与 `crates/tuir_builder` 的内联单测，稳定后再补 `tests/` 集成 fixture。

### 8.6 Block 契约（语义边界已审定；O1 ABI 已冻结，通用 schema 待设计）

本节定义 Block 类型身份、literal/capture、调用与生命周期在 TUIR 中必须保留的语义。async Block 的挂起/恢复与任务状态机属于 §8.8；对象 ARC ownership 的通用规则属于 §8.7，本节只规定 Block 自身必须显式化的部分。

**现状边界**：v0.1 切片已有 Block 值类型、`call.block`，以及本节末尾 **O1 冻结切片** 的按值捕获实现（builder 生成 literal/thunk、LLVM 按 clang Blocks ABI 降低；C 后端仍显式拒绝）。没有 `__block` 共享 cell、copy/dispose helper、逃逸 Block 的环境提升或通用 capture/ownership/lifetime schema（§3.5）。C 路径仍直接发射 Clang `^` block 语法并把 `__block` 捕获重写交给生成 C，freestanding runtime 仅声明 `_Block_copy`/`_Block_release`；这些是现有实现事实，不是 TUIR schema。通用 schema 待设计。

**对象模型**

- Block 类型是结构类型：完整签名（参数类型列表、结果类型、variadic 标志及影响调用语义的调用约定属性）决定其 identity（承接 §3.2）。Block 与函数指针是不同值类型；不得隐式互转，也不得用函数指针签名替代 Block 调用契约。
- Block 值在语义上包含可调用体与捕获环境；环境布局、invoke thunk、descriptor、copy/dispose helper 及其二进制编码属于目标 ABI，不决定源级 Block 类型 identity。schema 必须能无损表示这些 lowering 所需的信息，但不应把某一运行时的 descriptor 布局或函数指针形态规定为通用语义。
- Block literal 必须显式携带 body、签名与有序 capture 描述。每个 capture 标识源 place/value、捕获模式（按值或共享可变存储）及适用的引用 ownership/nullability 属性。builder 负责将隐式捕获具体化；后续 pass 不得从源码拼写重新推断捕获。`self`、ivar 与嵌套 Block 捕获也须归一为显式捕获关系。
- 按值捕获在构造时取得值快照；共享可变捕获通过 cell/forwarding storage 保持别名语义。cell 的实现与提升时机属于 lowering，但其生命周期必须覆盖所有仍可访问该捕获的 Block/调用路径，不能以源作用域结束作为无条件销毁点。
- 逃逸是相对于创建环境生命周期的关系，不等同于“必定执行一次显式堆复制”。Typed IR 必须使逃逸值所依赖的环境和捕获存储在每次使用时仍有效；当目标表示需要提升或复制时，lowering 必须显式产生并验证对应的 ownership/lifetime 操作。可证明不逃逸的 Block 可保持栈/局部表示；后端不得在未证明生命周期安全时仅凭优化选择栈存储。Block copy/release 与对象 capture 的 retain/release 是相关但不同的资源操作，capture/dispose 规则必须显式保留。
- 调用：callee 必须是 Block 类型；参数数量、类型与 variadic 规则按签名检查；结果规则与普通函数调用相同。立即调用的 block literal 只是“构造后调用”的语法形态，不构成特殊语义。
- 当前 v0.1 的 `Type::Block(FunctionType)` 与 `call.block` 是切片形态；目标 schema 必须补充 literal、capture 与 lifetime/ownership 表达，不能把切片当作完整 Block 模型。

**文本表示（草案，示意非冻结）**

```text
type %t0 = block (%t1) -> %t2
%v3 = block.literal @f7 : %t0 captures (%v0 byvalue strong, %v1 byref)
%v4 = call.block %v3(%v0)
%v5 = block.escape %v3 : %region1
%v6 = block.release %v5
```

示意只说明 literal 带有显式 capture 列表，且跨区域生命周期与拥有型 Block 资源必须可表示；`block.escape` 仅为生命周期边界的占位记号，不冻结 opcode。具体 schema 可用 region/lifetime、显式 copy/promote 操作或等价结构表达；目标 ABI 决定是否实际复制/提升。

**验证与 lowering 契约**

- target-neutral verifier 检查：Block 类型引用与签名完整；literal 的 body 签名与 literal 类型一致；capture 引用已定义且支配 literal 创建点；capture 列表无重复、无 `void` capture；by-reference capture 只能作用于可寻址且可变的存储；literal body 使用的自由变量必须全部出现在 capture 列表中（以 builder 提供的捕获映射为准，verifier 不重新扫描源码）。
- 调用 verifier 检查 arity、参数类型、variadic 下界与结果规则，并拒绝 callee 不是 Block 类型的调用。
- ownership/lifetime 数据流阶段检查：每个 Block 使用点的环境和共享 cell 均存活；escaping Block 不得引用已结束生命周期的栈存储；所有拥有型 Block/capture/cell 资源均在每条路径结算一次。不能把“escape”单独等同于必须有源级 `block.copy` opcode。
- lowering 必须依据显式捕获与 lifetime 信息生成目标环境、调用入口及必要的 copy/dispose 行为；必须保留各 capture 的 by-value/by-reference 和 ownership 语义。只有无捕获且调用约定完全匹配时才可能降为函数指针；带捕获 Block 不得丢失环境。
- 后端只消费显式 signature/capture/copy-release 信息，不得根据 C 源码的 `const`、变量拼写或 clang Blocks 运行时行为重新推断捕获方式。

**正负样例（草案）**

- 正例：literal 按值捕获 `int`，块内自增不影响外部变量。
- 正例：`__block int n` 按引用捕获，调用后的修改对创建方可见；cell 存活到 release。
- 正例：逃逸 Block 的环境与共享 cell 在最后一次使用前保持有效；目标 lowering 可选择堆提升/复制，并按显式所有权信息结算资源。
- 负例：callee 不是 Block、参数数量/类型或 variadic 下界不符 → 拒绝。
- 负例：capture 列表遗漏 body 使用的自由变量、重复 capture，或对非可寻址临时量按共享引用捕获 → 拒绝。
- 负例：escaping Block 引用已结束生命周期的栈对象，或拥有型环境/capture/cell 未在所有路径结算 → lifetime/ownership 验证拒绝。
- 负例：lowering 把带捕获 literal 变成裸函数指针 → 拒绝。

**O1 冻结切片（Block 捕获，仅 LLVM）**

第一个 Block 切片只承诺下列组合；其余形态由 builder 显式拒绝（不得静默降级）。O1 不新增 opcode：literal 由现有 `alloca`/`field.address`/`store`/`global.address`/`fn.address`/`ptr.cast` 构造，`call.block` 保持语义指令、由 LLVM 后端按目标 ABI 降低；C 后端继续显式拒绝 Block 类型、Block 形参与 `call.block`。

- **目标模式**：64 位 hosted 目标（Apple/Clang Blocks ABI，`_NSConcreteStackBlock` 由系统 Blocks runtime 提供），声明式 Foundation 或纯 C 入口均可；freestanding、32 位目标与 unity 模式显式拒绝。
- **类型映射**：`Block(sig)` 是指针大小的不透明值，LLVM 后端映为 `ptr`；类型身份仍由完整签名决定（§3.2），与 `fn` 不隐式互转。`ptr<Block(sig)>` 只用于本函数内的局部 Block 存储。Block 形参与 Block 局部合法；block-typed 返回值、ivar、struct 字段、全局与 `static` 局部显式拒绝。
- **literal 布局（clang ABI 子集）**：每个 literal 生成一个匿名 struct `{ ptr isa, i32 flags, i32 reserved, ptr invoke, ptr descriptor, <captures...> }`；64 位下 header 固定 32 字节，capture 从偏移 32 起按自然对齐（指针 8、i32 4、i8/bool 1）依次排布，不补尾部填充。descriptor 为 internal 全局 `{ i64 0, i64 size }`，`size` 取最后一个 capture 的结束偏移（无 capture 为 32），与 clang 一样不按结构体对齐补齐。
  - `isa` 写入 `_NSConcreteStackBlock` 的地址：以 extern 全局（内容类型 `ptr`）声明，取 `global.address` 后 `ptr.cast` 为 `ptr<i8>`，不 load 其内容。
  - `flags = reserved = 0`：O1 不生成 `BLOCK_HAS_SIGNATURE`、签名串或 copy/dispose helper，这是 Blocks ABI 的合法子集（放弃 introspection，`_Block_copy` 仅按 `size` 复制）；签名串与 helper 推迟到后续切片。
  - `invoke` 写入对应 thunk 的 `fn.address`；每个 literal 各自拥有 struct 类型、descriptor 与 thunk。无 capture 的 literal 也不提升为 global block（保留给后续优化，O1 一律栈上构造）。
- **invoke thunk**：每个 literal 一个 TU 私有（internal linkage）函数，签名 `(ptr<i8> block, <literal 形参...>) -> <结果>`，body 由 builder 作为独立 TUIR function 降低。capture 在 thunk 内以 `block` 为基址、`ptr.offset` 加字节偏移（偏移与 literal struct 字段布局一致）、`ptr.cast` 到捕获类型的指针后 `load` 读取；入口不做复制。捕获列表在 thunk body 降低时按首次使用顺序确定，literal struct 与 descriptor 在 thunk 完成后才生成（不影响已发出的字节偏移）。结果可为 void、i32、i8、bool 或指针；变参 Block 拒绝。
- **capture**：builder 在降低 literal body 时按词法作用域解析自由变量，按首次使用顺序去重（按解析到的绑定身份，不按拼写）。O1 只支持按值捕获，类型限于 i32/i8/bool/指针（含对象指针与 `self`）；在 literal 创建点求值一次并写入 capture 字段（值快照）。全局/静态变量与函数地址不进入 capture 列表。`__block` 声明（无论是否被捕获）、struct/Block 捕获、嵌套 block literal、以及在块内对捕获变量赋值 → 显式拒绝。builder 负责 capture 完整性；IR verifier 不重新扫描源码。
- **调用**：`call.block` 要求 callee 为 `Block(sig)` 并按 sig 检查参数数目/类型与结果；LLVM 降低为取 header 字段 3（偏移 16）的 invoke 指针，再以 Block 指针为隐式首参发起间接调用（与 clang 的 `invoke(block, args...)` 一致）。不做 nil 检查：空 Block 调用是 UB，与 C 一致。void 结果的 `call.block` 只允许语句位置。对象消息的 Block 实参不在此切片内（对象切片仍拒绝非标量方法参数），O1 只承诺自由函数与直接调用。
- **生命周期与逃逸**：O1 的 Block 一律是创建函数帧内的栈上 literal。允许：立即调用、作为实参传给带 Block 形参的 Tuzo 函数（外部 C 声明需头文件解析支持 `^`，不在 O1 承诺内）、存入本函数内的局部 Block 变量，以及在这些范围内继续传递（被调方调用 `_Block_copy` 时按 `flags=0`/`size` 复制是安全的）。禁止：作为返回值、存入 ivar/全局/struct 字段/非本函数 alloca。O1 不生成 `_Block_copy`/`_Block_release`，capture 的 retain/release 归 §8.7 ARC 切片。
- **函数链接性**：thunk 必须具有 module-internal 链接性；不得以 weak 或可合并的强名定义（同名不同 body 会在链接期静默合并）。TUIR function 需显式表达 internal linkage；文本格式在 `function` 头部的 linkage 位置写 `internal`（与 `weak` 同位置），对应 LLVM 的 `define internal`。这是 §8.3 待设计 linkage 的最小落点。
- **验证分工**：IR verifier 只做结构检查（类型引用完整；`ptr.cast` 允许 pointer/function → Block；`call.block` callee 为 Block 且 arity/类型/结果匹配；Block 形参与 `ptr<Block>` 局部合法）；capture 列表完整性、`__block`/嵌套/逃逸与拒绝清单由 builder 负责；LLVM 后端只消费显式签名与 `call.block`，不得依据 clang/C 源码行为反推捕获方式。既有 LLVM 整体拒绝 Block 的门禁须放宽为“Block 值按 `ptr` 处理”，而不是保留“only i32 and bool scalar values”。
- **CLI 与测试**：沿用 `-pipeline tuir -tuir-backend llvm`，无新 flag；`crates/tuzoc/tests/tuir_cli.rs` 以独立手写 clang C 参考程序（`-fblocks`）差分：按值捕获 i32 自增不影响外部、`self`/对象指针捕获、i8/bool 混合捕获的字段偏移、局部 Block 变量与立即调用、Block 形参转交与被调方调用、void Block 语句调用；另覆盖 `__block`、struct/Block 捕获、嵌套 literal、返回 literal、存入 ivar/全局、async block 的显式拒绝；`-emit-tuir` 文本往返后仍能由 LLVM 后端编译执行。

**目标映射待实现项（O1 之外）**

- schema 中 capture source、ownership、lifetime、escaping region 与共享 cell 的精确编码；builder 输入自由变量映射的来源与校验方式。
- strong/weak/unretained 捕获在各目标上的 copy/dispose lowering，以及 `__block` cell 持有被捕获对象时的析构规则，须服从 §8.7 的逐路径结算决议。
- 目标 Block ABI/runtime 能力描述及其与非逃逸栈表示、堆提升和函数指针互操作的映射。
- async Block/NPTask lowering 按 §8.8 处理：capture 活跃值由任务帧、存活协程栈或显式保活存储承载，任务完成/失败结算；首版无取消。
- 块指针 ivar 的现有解析缺口（NPTimer/NPNotificationCenter 以 `id` 存储再强转）只是实现限制，不进入语义模型。

### 8.7 ARC 契约（ownership 与区域交互已审定；析构责任已定，TUIR schema/runtime ABI 待设计）

本节定义对象引用的 ownership 分类、retain/release/autorelease/weak 操作、控制流路径结算与 dealloc 合成边界。通用对象模型见 §8.4，Block 捕获 ownership 见 §8.6，EH/defer/async 控制流见 §8.8。

**现状基线**：当前实现按 ObjC 方法族判定 +1（`alloc`/`new`/`copy`/`mutableCopy`/`init` 系列为 owned，其余为 unretained），在作用域退出、`return`/`@throw`、`goto` 与 `@finally` 处注入 `tuzo_release`/`tuzo_autorelease`；退出表达式必须先求值再释放；所有权转移只认裸局部返回或显式 autorelease；`@throw` 只释放最近 `@try` 边界内的局部；owned ivar 仅在类没有自定义 `dealloc` 时由 ARC 合成释放；MRC（`-fno-tuzo-arc`）完全不注入。运行时提供 `tuzo_retain`/`tuzo_release`/`tuzo_autorelease`、autorelease pool 与 weak 注册/清理接口。这些是已验证行为（`tests/arc_order/`、`tests/arc_intern/`），不是 TUIR schema。

**对象模型**

- ownership 是资源/存储位置的数据流属性，不能简化为 SSA 值的单一标签：同一对象可有多个别名与独立 +1，borrowed value 也可从拥有型 storage 读取。IR 必须表达 owned（持有 +1）、borrowed（借用且不转移）、unretained（无保活保证）、weak（不持有且目标销毁后归零）及 autoreleased（由 pool 约定结算）之间的区别；具体采用 value 属性、显式操作、place 状态或其组合由 schema 设计，但 lowering 前须可验证。`unsafe_unretained` 映射为 `unretained`（无保活保证），不可与 `borrowed` 互换。
- +1 的来源由前端按语言规则判定（方法族、显式 retain/alloc 等）。每个 +1 必须在每条控制流路径上恰好结算一次：release、显式转移，或 autorelease；不得泄漏、重复释放或释放 borrowed 值。
- 局部变量、参数、返回值、ivar 与 Block capture 的 ownership 必须显式记录。参数默认 borrowed；返回 +1 只在被调方显式转移时成立；ivar 可为 strong 或 weak。
- **求值顺序**：退出表达式（`return`/`@throw`）必须完整求值后才执行离开作用域的 release。IR 必须用显式顺序或临时值表达该次序，不能依赖 C 表达式的求值顺序。
- **转移点**：只有显式转移才免除 release；裸 owned 局部返回和显式 autorelease 是转移，`return [x text]` 不是。转移不得由后端或 lowering 根据表达式形状猜测。
- `@throw` 只结算被它实际退出的作用域，并以最近 `@try` 边界为上界；边界外的局部仍归当前帧，在正常退出时结算。
- `goto`/`break`/`continue` 必须结算离开作用域中的 owned 值；禁止跳入嵌套或兄弟作用域第一条语句之后（当前编译器已拒绝该形态）。
- `@finally`/defer 清理与 ARC 结算的相对顺序由 §8.8 固定：按内层到外层逐区域展开，每个区域先执行用户清理（defer 逆登记序；离开 try 时 catch 后 finally），再结算该区域的拥有型资源。
- **dealloc 与字段清理（TUIR 规范基线）**：类的动态 `dealloc` 入口是析构链节点。若本类没有用户定义的 `dealloc`，其逻辑节点先调用直接父类已经解析的析构入口，再按声明逆序释放本类 owned ivar。无本类清理义务的节点可直接沿用已解析的父类入口；即使中间类没有用户析构也不得跳过祖先的合成清理。仅最外层由运行时通过对象的 `isa` 选择入口；节点之间的调用使用父类身份解析，并传入原 `self`。根类没有父类调用。若本类定义用户 `dealloc`，ARC 不合成本类字段清理，字段责任归用户 body，且父类析构只能通过该 body 中显式的直接 `[super dealloc]` 调用进入。每个节点必须恰好进入父类一次；用户 body 的父类调用位置保留其源程序顺序，不伪装成合成 wrapper 的父先字段后顺序。此互斥与合成节点顺序承接已验证 C 路径；TUIR 现阶段尚不支持实现该规范基线。
- 用户 `dealloc` 的 super 调用次数、接收者/选择子及路径覆盖必须由 TUIR builder/verifier 在析构链切片中验证；不能证明恰好一次时拒绝编译。父类布局、析构入口或 ownership 信息不可见时拒绝，不得猜测或静默省略。外部父类只有在布局与析构义务均有明确 ABI 契约时方可接入。析构链首片仅处理同步、不会传播异常的析构路径。当前 `ArcField` 指令及 LLVM lowering 可表达替换与清空，但这些操作不能证明所有 strong ivar 写入均受管理，也不能证明析构链最终结算字段持有的 +1。合成 `dealloc` 需要同时满足字段写入和析构链的验证义务。
- 候选自动管理范围沿用 C 路径已验证子集：仅显式归类为 owned 的单级对象指针；排除 `NPObject **`、函数指针、Block 与 C 标量指针。分类必须来自前端/IR 的 ownership 与 storage 属性，不能由指针拼写猜测。无用户 `dealloc` 时的合成清理与用户 `dealloc` 互斥；MRC 模式不产生 ARC 合成清理。
- **初始化边界**：C 路径的合成清理使用 nil-safe `tuzo_release`，因此其覆盖的对象字段可保持零值并安全清理；这不证明任意部分初始化对象均可析构。TUIR 只可在对象分配/初始化契约保证所有可清理 owned ivar 在析构前已初始化为 nil 或有效对象时应用完整析构链。若初始化失败可能留下未定义字段，或字段初始化状态无法证明，builder/lowering 必须拒绝该析构路径；更一般的部分初始化状态追踪仍待设计。
- **weak 生命周期**：C runtime 在调用动态 `dealloc` 前清空指向即将销毁对象的所有 weak 引用，然后调用 `dealloc`，最后释放对象存储。weak 槽覆盖或销毁时须注销，目标销毁时归零，归零 weak 读取为 `nil`；具体弱引用操作与析构的 TUIR lowering 尚未实现。weak 只适用于对象指针。
- MRC 是模块级模式：启用 MRC 的 module 不携带 ARC 操作；verifier 不得把 MRC 代码按 ARC 路径结算。

**局部 ARC 首片契约（TUIR 0.13，LLVM）**：`arc.acquire %vN` 登记一个已取得的对象指针 +1，不增加引用计数。`arc.release %vN` 结算同一 SSA 身份，降低为 `tuzo_release`。`arc.transfer %vN` 结算同一身份但不调用 runtime。入口资源集为空，可达 CFG 汇合要求活跃资源集完全一致，正常返回要求全部结算。首片只检查显式 +1 资源流；指针别名不形成新的 +1。Builder 在受支持的退出边上先生成完整返回表达式，再以声明逆序清理，裸拥有型局部返回显式转移。局部源级能力覆盖 +1 方法结果初始化、词法退出与结构化控制流。直接以消息发送作为整条表达式语句时，若结果是 +1 对象指针，则在求值完成后立即登记并释放；借用返回不产生 ARC 操作，nil 接收者仍跳过参数求值，`tuzo_release(nil)` 无效果。非结构化跳转仅允许在边源与标签目标处的活跃 ARC 槽集合一致，或沿跳转边结算源集合中目标处不再活跃的槽；跳转不得进入会绕过 ARC 槽初始化的区域，也不得在标签汇合时产生不同的活跃槽集合。每条 `goto` 边的结算序列显式位于该边的基本块中，按声明逆序执行；builder 无法静态证明源/目标槽集合关系时必须拒绝。其他表达式上下文中的临时值与资源的通用别名验证后续独立扩展。`-fno-tuzo-arc` 不产生这些操作。

**局部强槽重赋值（TUIR 0.14，LLVM）**：由已知 +1 初始化的局部对象用独立的对象指针 `alloca` 表示。`arc.slot.init` 消费已登记的 +1，开启槽的生命周期。右侧求值完成后，`arc.slot.replace_owned` 消费结果的 +1，`arc.slot.replace_borrowed` 则先 retain 新值。两种替换都先写入新值，再 release 旧值，支持自赋值和 nil。控制流汇合比较活跃槽的身份。退出时 `arc.slot.drop` 释放当前值，裸局部返回由 `arc.slot.transfer` 转移当前值。槽地址仅允许 ARC 槽操作和直接 load。源码右侧当前覆盖对象变量、消息结果和空常量。复合表达式的所有权推导待扩展。MRC 不生成槽操作。

**直接函数调用的返回约定（LLVM ARC）**：`.tuzo` / `.htu` 普通函数可用 `np_returns_retained` 和 `np_returns_not_retained` 声明对象指针结果为 `+1` 和 `+0`。同一函数的无标注声明继承显式约定，冲突时报错。直接调用的 `+1` 可以初始化或替换拥有型局部槽、在独立调用语句结束时释放，或由另一 `+1` 函数继续转移。`+0` 替换已有强槽时先 retain 再释放旧值。`+1` 函数体可返回拥有型局部、直接的 `+1` 调用或消息结果、或空指针。`+0` 函数体可返回参数、直接的 `+0` 调用或空指针，活跃强槽仍限制非空借用返回。Builder 用既有 ARC 指令表示这些操作。函数地址、C 头文件索引中的 ownership 属性和 `+1` 复合表达式仍受能力限制。未标注的外部/公开函数及一般函数指针保持 `Unspecified`，不据此改变其调用 ABI。唯一的本 TU 推导例外是 ARC 开启时的 `static` 同步函数定义：仅当其对象指针返回体是单一、顶层的 `return`，且去括号后的表达式直接发送已知返回 `+1` 的消息时，Builder 才在产生 TUIR 前将该函数签名定为 `Retained`。显式属性优先；其他控制流、组合表达式、异步函数和非内部链接函数不推导。该推导基于完整函数体，不跨翻译单元传播，也不覆盖函数取址：函数指针签名仍要求显式 `Unspecified`，对显式 ARC-annotated 函数取址沿用拒绝规则。

**TUIR callable result ownership schema（冻结，首片）**：结果 ownership 是 `FunctionType` 的一部分，而不是 `Function` 或某条直接 `Call` 的旁注；因此函数声明/定义、函数指针、Block 签名及直接/间接调用均引用同一契约。首片字段为 `result_ownership: Unspecified | Retained | NotRetained`，缺省为 `Unspecified`；它只适用于 Tuzo 对象指针结果（不适用于一般 C 指针、Block、void 或标量）。声明合并时两个显式值必须相同，`Unspecified` 可由另一个显式值补全。直接与间接调用读取签名字段，不得再按函数名推断已显式声明的约定。旧 TUIR 文本版本读取为 `Unspecified`；文本 0.15 在 callable signature 的结果类型后可写 `returns retained` 或 `returns not_retained`，Printer 仅在字段非 `Unspecified` 时发出该后缀。Builder 的 GNU 属性归一为该字段；旧的源级方法族/无标注规则继续由 builder 在产生 TUIR 前解析，不得编码成虚构的显式属性。

本首片只冻结签名编码、声明一致性、适用类型、文本往返，以及调用/返回消费者取得同一签名约定的要求；不宣称它已经证明调用参数的所有权转移或函数返回路径的 +1/+0 结算。验证 retained 返回值如何与显式 `arc.transfer` 绑定、消耗型参数、以及其跨块资源流属于后续 ownership-flow verifier 切片。在这些规则落地前，不得基于调用跨边界消除 ARC，也不得把 `Unspecified` 当作已证明的 borrowed 或 owned。

**局部 ARC 优化原型（显式调用）**：每次调用扫描一遍 TUIR，匹配同一基本块内由 `null.ptr` 定义的同一 SSA 值的 `arc.acquire` / `arc.release`。只允许跨过 `null.ptr`、整数常量和整数加减乘，其他指令（含调用和其他 ARC 操作）构成配对边界。若两个空指针对嵌套，本次只删除内层，下一次调用才可匹配外层。仅删除这对 ARC 指令，保留空指针定义及其他指令的顺序和来源，并更新受影响的值定义索引。输入和输出均通过 `Module::verify`（含 ARC 路径检查）。标准 Tuzo runtime 在修改引用计数、写入跟踪日志或执行析构前直接从 `tuzo_release(NULL)` 返回。`arc.acquire` 只登记已有 +1，因此非空指针的 acquire/release 仍须保留。原型由调用方显式运行，不改变默认流水线或文本格式。

**强槽自赋值消除（TUIR → LLVM）**：普通构建删除普通 `load` 后匹配的 `arc.slot.replace_borrowed`，条件是右侧恰好是该 load 的 SSA 结果，且 load 地址与目标强槽地址相同。匹配可跨越同一基本块内的整数常量、整数运算、整数比较和整数转换；这些指令无内存副作用且不调用用户代码。任何其他指令都会终止候选，尤其是调用、内存访问、ARC 操作及控制流边界。保留右侧求值。Verifier 保证目标是活跃且地址不逃逸的局部强槽。原槽的 +1 在候选区间持续保活，因此临时 retain/release 不会触发析构或清空 weak，完成后的槽内容和引用计数不变。此规则适用于空值与非空对象。编译器生成的临时计数操作不作为用户同步原语，普通构建的引用计数跟踪可以省略被消除的操作。`-g` 保留该操作，即使与 `-O2` 同用。变换前后运行 verifier，无须更改文本格式。原始 TUIR 导出保留优化前的指令。

**文本表示（草案，示意非冻结）**

```text
%v1 = arc.retain %v0
%v2 = arc.autorelease %v1
arc.release %v1
arc.weak.store %w0, %v0
%v3 = arc.weak.load %w0
%v4 = arc.transfer %v0
```

示意只说明 retain/release/autorelease/weak 与 transfer 等影响所有权的效果必须显式可验证；具体 opcode、ownership 标记语法与运行时 ABI 均未冻结。

**验证与 lowering 契约**

- ownership/数据流验证（跨基本块）：每个 +1 资源在每条路径上恰好结算一次；不得将 borrowed/unretained 当作 owned 释放，不得重复结算同一份 +1，也不得在对象生命周期已结束后解引用。别名值是否仍可读取取决于其独立保活来源，不能用“某 SSA 值 release 后禁止该 SSA ID 的所有使用”替代对象生命周期分析。weak 操作的类型与目标须合法。局部 op verifier 不能替代该分析。
- 顺序验证：退出表达式的求值先于该退出边所要求的清理；清理不得早于表达式可能调用用户代码或读取的对象。以 CFG/效果边表达次序，不以单一 SSA dominance 条件替代执行顺序证明。
- 异常边验证：checked EH 的正常边与异常边都必须完成相应结算；legacy EH 已知会跳过中间帧释放，TUIR 必须明确标记该模式不满足完整异常安全，不能静默宣称等价。
- 控制流边验证：结构化作用域退出、`goto` 与循环边携带的结算集合必须显式，verifier 不根据标签文本或 C 作用域推断。
- dealloc 验证：合成与用户 dealloc 互斥；合成节点先调用直接父类解析后的入口，再按声明逆序释放本类 ivar。有父类的用户节点在每条可达正常返回路径上必须恰好执行一次直接 `[super dealloc]`，根类不得执行此调用；析构不得传播异常或挂起。字段清理责任不得重叠，排除类型不得被当作 owned 对象释放，MRC 模块不得出现合成释放。
- lowering 必须保留求值顺序与结算点，不得跨调用、异常边或清理边重排 release；不得根据方法名以外的启发式补插 retain/release。
- 后端只消费显式 ownership 与 ARC 操作；运行时函数名与 weak 表实现属于目标 ABI，不得反向定义源语义。

**正负样例（草案）**

- 正例：`id x = [[C alloc] init]; use(x);` 在最后一次使用之后、作用域退出时 release。
- 正例：`return x;` 转移所有权，该路径不再 release。
- 正例：`return [x autorelease];` 通过 pool 转移。
- 正例：`return [x text];` 先求值返回值，再结算该退出路径上 `x` 对应的 +1；若返回值或其他别名另有独立保活，结算 `x` 不撤销该独立保活。
- 正例：weak ivar 在目标销毁后读取为 `nil`；对象进入动态 `dealloc` 前，所有指向它的 weak 槽已归零。
- 正例：无用户析构的父子类各自合成节点；子类节点先调用父类节点，再逆序清理本类字段，父类字段由父类节点清理。
- 正例：用户 `dealloc` 显式调用一次 `[super dealloc]` 并自行清理本类字段；系统不叠加本类字段清理，调用顺序保持源程序所写。
- 负例：用户 `dealloc` 漏调或重复调用 `[super dealloc]`，或只在部分可达路径调用 → 析构链验证拒绝。
- 负例：父类布局或析构义务不可见、类布局来自未支持的非 owner ancestor → builder 拒绝，不生成不完整析构链。
- 负例：析构链切片未实现时尝试合成 `dealloc`；或对象分配/初始化不能保证待清理字段已为 nil/有效对象 → builder/lowering 拒绝。
- 负例：只在一条分支 release，另一条路径泄漏 → 路径结算拒绝。
- 负例：先 release 再求值读取该值的返回表达式 → 顺序验证拒绝。
- 负例：release borrowed 值、重复结算同一 +1，或通过无独立保活的别名在对象销毁后访问 → 拒绝。
- 负例：合成 dealloc 与用户 dealloc 同时释放同一 ivar → 拒绝。
- 负例：对非对象存储 weak、或跳入嵌套作用域第一条语句之后 → 拒绝。

**边界决议与待实现项**

- `borrowed`、`weak`、`autoreleased` 与 `unretained` 是不同状态；`unsafe_unretained` 映射为无保活保证的 `unretained`，不得映射为 borrowed。`autoreleasing` 是调用边界上的临时写回约定，不是可跨任意存储传播的 ownership 类别；在 ABI 属性契约完成前，builder 遇到此类参数必须拒绝。外部头文件中的 ownership 信息须由前端归一为显式 transfer/ownership，不能留给 backend 猜测；未支持属性拒绝。
- legacy EH 是显式弱保证模式：TUIR 必须标注 module 的 EH mode；启用 legacy 时，不允许跨帧异常越过含需清理资源的帧，除非调用者显式接受该既有弱保证并将其作为编译配置记录。不得把 legacy module 声称为 checked-equivalent。首个完整 TUIR verifier 默认拒绝此类跨帧路径。
- 引用计数操作的并发/内存序属于 runtime contract，不改变 ARC ownership 语义；在 Tuzo 单线程协作 async 下，不因挂起自动要求原子 retain/release。需要跨线程共享对象的目标能力必须有显式 runtime/ABI 契约；当前 TUIR 后端若无法保证对象模型要求，拒绝该能力，不得由 host 原子实现偶然决定语言语义。
- 全局/静态拥有型 storage 的 +1 由 module 生命周期持有，在进程/运行时终止时结算；若目标没有可验证的终止清理机制，则其资源视为进程期常驻，不得伪造逐作用域释放。intern 表持有独立的表级 +1，条目移除/表销毁时结算；借由 intern 返回的引用不取得表项所有权，除非前端另显式 retain。
- Block capture 的 capture mode 决定其存储语义；capture ownership 决定是否为环境建立独立 +1。Block dispose 必须逐项结算其实际持有的捕获资源，不能把 Block copy 等同于对象 retain，也不能重复结算外部独立 +1。精确编码与目标 copy/dispose helper 是 schema/ABI 工作，不改变该规则。
- async 跨挂起保活的拥有型值由任务帧、存活协程栈或显式保活存储承载；完成或失败的路径各自结算一次。首版不可取消，因此不存在取消清理路径；取消不能由 backend 私自模拟。NPTask 句柄的 await consume/borrow 规则由 §8.8 固定。

### 8.8 控制流效果契约（源语义已审定；schema 与 lowering 待设计）

本节定义异常（`@throw`/`@try`/`@catch`/`@finally`）、作用域清理（`@defer`）与 async 挂起/恢复在 TUIR 中必须保留的效果语义。ARC 资源结算规则见 §8.7，Block 捕获与 async Block 的构造见 §8.6，函数签名与 linkage 见 §8.3。目标运行时 API、setjmp 布局、任务结构体布局与调度器策略属于目标 ABI/lowering，不由本节规定。

**现状边界**：checked 后端把 `@throw` 降为错误标志赋值加提前返回，在每个调用点后插入 guard，`@catch` 按 isa 匹配并清零标志，`@finally` 落在自然汇合点；该降级发生在 ARC 之前。checked 当前还限制 `@throw` 只能作为整条语句，且块字面量内不得 `@throw`；这些是能力边界，不是目标语义。legacy（sjlj）后端保留 setjmp/longjmp，`@finally` 以独立的提前返回 splice 实现；跨帧 throw 会跳过中间帧的 ARC/defer/finally 清理，这是已记录的非完全异常安全模式。`@defer` 注册到最内层 compound，按 LIFO 在该块每次退出时执行（自然结束、任意深度的 `return`、离开该块的 `break`/`continue`、同函数 `@throw`），循环体每次迭代重新注册；当前限制是 defer 体内不得 `return`/`break`/`continue`/`@throw`，且不作捕获或复制。async 以 `async` 签名能力与显式 await 建模；hosted + checked 的 M3 路径使用每任务 ucontext 栈，局部可保留在协程栈上，恢复位置就是 await 表达式。legacy/freestanding 使用 M2 同步驱动回退，legacy 必须从源码以 `__TUZO_ASYNC_M2` 构建 runtime，不能链接携带栈式调度器的预编译 runtime；跨 await 的 `@try` 在 legacy 下被拒绝。spawn 已有显式入队、持有句柄非消费 await、新鲜句柄 consume 及丢弃不隐式 join/dispose 的规则；取消不在当前契约内。以上均为实现事实与能力边界，不是 TUIR 语义定义。

**效果模型**

- 可调用体携带两个正交效果：`may_throw`（可能以异常退出）与 `may_suspend`（可能挂起）。源级 async 规则以 `async_semantics_v1.md` 为准：async 方法体没有 await 合法且不警告，裸 async 调用必须被 await；同步入口通过显式 blockOn 桥接；IR 的 `may_suspend` 则表示可能挂起，不要求每条执行路径都实际挂起。优化后挂起点可被消除，但不得据此更改公开 callable contract。效果是签名契约的一部分：函数体不得产生未声明效果，调用点必须按被调方效果履行义务。Effects 不参与 external symbol identity；会改变调用约定、参数/结果传递或链接的 ABI 属性独立记录并参与声明兼容检查（§8.3）。
- 异常是携带值的显式退出，不是“任意控制转移”或 C `longjmp` 语义。Typed IR 必须把可能失败的操作表示为带 normal/error 后继的显式边（或等价的可验证结构）；不允许把错误藏进返回值、全局标志或 backend payload 让后端猜测。未捕获异常必须终止于显式 terminator 或显式运行时失败边，不得是未定义行为。
- catch 绑定在 handler 执行期间是 borrowed 的 in-flight 值，不因捕获而获得 +1；rethrow 保持异常 identity。类型化 catch 按目标类型做 isa 匹配；不匹配时继续向外交付，而不是吞掉。lowering 必须保证 in-flight 值在 handler 完成前保持有效（可保留运行时保活），但不得因此把 catch 绑定计为 +1。
- **清理栈**：每个词法区域拥有有序清理项（该区域已登记的 defer 与拥有型资源结算），每个 `@try` 区域另有 finally 项。区域退出按最内层优先展开；每个区域中按 defer 逆登记序执行该区域内已登记的用户清理，离开 try 时先完成匹配 catch（若有）再执行对应 finally；用户清理完成后结算该区域拥有型资源。同区域与跨区域的次序都必须由语言契约及 IR 显式表达，不能依赖 C 语句顺序或代码生成时的偶然拼接次序。
- **throw 的展开上界**：throw 只展开从抛出点到捕获它的 handler 之间实际退出的区域；同一帧内未被退出的区域（handler 恢复执行后仍然有效的局部）不结算。若本帧无 handler，则展开整个帧并向调用方传播；跨帧传播在 checked 表示中是普通返回路径，在 legacy 中不得声称具有相同清理保证。
- **finally**：目标语义要求每次进入 `@try` 区域后，无论正常落出、catch 完成、`return`、`throw`、`break`/`continue`/`goto` 离开，finally 都恰好执行一次，且内层 finally 先于外层；不具备该保证的后端按下方能力契约降级或拒绝。catch 先于 finally；finally 完成后才离开受保护区域。finally 自身的退出覆盖待决结果：其中的 `return`/`break`/`continue`/`goto` 以该退出为准，其中的 `throw` 替换待决异常；待决异常链/抑制（chaining/suppression）当前不定义，若未来支持必须另行建模，不能靠后端偶然行为。
- **defer**：defer 在控制流实际到达注册语句时登记，条件未到达则不登记；执行栈与登记块相同，看到的是当时变量的当前值而非快照；同一块内按登记逆序执行；循环体每次迭代独立登记与展开；离开该块的所有路径（含跳出、return、throw）都执行其全部已登记 defer。本契约要求 defer 体自身不得退出或抛出，且任何 cleanup 都不得包含挂起点。defer 与 finally 都是用户可见 cleanup：对同一 try 区域，先执行该 try 的 catch（若匹配），再执行 finally；defer 按其词法区域退出顺序和登记逆序执行，finally 按 try 嵌套逆序执行，之后才结算对应区域的 ARC +1。遇到多个嵌套区域时，严格按由内到外逐区域展开；每个区域先完成其用户 cleanup，再结算该区域资源。defer 不得使异常逃出其执行体；finally 仍可按上一条规则抛出替代异常。两者都不得挂起；首版不定义异常合并/抑制或可恢复展开语义。当前实现对清理项之间的相对顺序未必全部满足此规则；实现未对齐前不得宣称符合该契约。
- **async 与挂起**：`await` 是显式挂起点，只允许出现在 async 上下文中。纯挂起不是异常，不触发 finally/defer/资源结算；区域清理只在真正退出该区域时发生。失败的 await 是错误边：它必须在挂起点后传播到最近 handler 或显式失败 terminator，不得被忽略。`throws` 与 `async` 相互独立，可同时存在。
- **跨挂起的状态约束**：挂起期间必须保持有效的值只能位于任务帧、仍存活的协程栈、拥有型存储或显式保活位置；不得把已失效的调用方栈地址、短期借用或没有存活证明的临时量跨挂起点保存。栈式 lowering 不要求把所有局部提升到堆帧，但必须证明任务栈在恢复前保持有效。跨 `await` 的 `@try` 要求后端具备可跨挂起保存/恢复的异常状态；不具备该能力的后端必须拒绝，不能把 `jmp_buf` 跨挂起使用。清理区域当前不得包含挂起点（cleanup 必须非挂起），以保证展开过程确定且不可重入。
- **任务结算**：被提升到任务帧的拥有型值在任务完成/失败的汇合路径结算，且每条路径恰好一次；首版任务不可取消，取消不是异常，也不建模取消边。源级裸 async 调用不产生可保存句柄；`+[NPTask spawn:<async block>]` 显式产生句柄并立即入就绪队列，在下一次调度泵执行而不抢占当前位置。await 当前表达式新创建的任务（含直接 await spawn）consume 任务；await 变量/字段等既存句柄不消费，可重复读取缓存结果，持有者最终按 runtime 契约 dispose。未 await 的 spawn 在作用域退出时不隐式 join/dispose；无人观察的失败留在任务中，仅在 await 处传播。不得为此插入新的自动 join、自动报错或自动终止语义。内部 cold-task 创建机制不是源级 lazy 调用模型。

**文本表示（草案，示意非冻结）**

```text
%v1 = invoke @f0(%v0) normal ^bb1 error ^eh1
^eh1: throw %exc
cleanup ^r0 { defer ^d0, finally ^f0, settle %v2 }
%v3 = await %task : %T
```

示意只说明错误后继、清理区域与挂起点必须是显式结构。`invoke`/`cleanup`/`await` 的具体拼写、清理项的编码方式与 handler 表示均未冻结；也不要求最终 schema 采用与示意相同的指令形状。

**验证与 lowering 契约**

- 效果验证：`may_throw`/`may_suspend` 的使用不得超过声明；await 只出现在允许挂起的上下文。async 调用产生的任务值如何 await、显式驱动、存储或丢弃，须由任务值/所有权契约规定，不能仅凭 `async` 要求立即 await；调用可能抛出的操作必须提供 error 后继；defer 体不得包含 return/throw，任何 cleanup 都不得包含挂起（finally 的退出覆盖规则见上）。
- 控制流验证：每个 error 边都到达 handler 或显式失败 terminator；handler 嵌套良构且 catch 类型合法；每个区域退出边携带完整且不重复的清理序列；不存在跳过区域内清理、重复执行同一清理项或从外部跳入受保护区域内部的边；`goto`/`break`/`continue` 的既有拒绝规则继续适用（§8.7）。
- 生命周期/所有权验证：跨挂起点仍有效的借用必须来自显式保活；throw 展开不得使 handler 仍在使用的 in-flight 值失效；finally/defer 的执行不得绕过该区域的 ARC 结算顺序；任务汇合点每条路径恰好结算一次。
- 后端能力契约：后端必须显式声明 EH 模式（checked/legacy）、是否支持可跨挂起的 EH、以及是否保证跨帧清理。能力不满足的程序必须被拒绝或明确标记为弱保证运行，不能静默按其不具备的语义编译。legacy 模式必须被记录为弱异常安全：跨帧 throw 可跳过中间帧的 defer/finally/ARC 清理，不得宣称与 checked 等价。
- lowering 义务：checked 路径把 throw 与 guard 展开为普通控制流，并在包括 await 失败点在内的每个可能失败调用后保留 guard；cleanup 必须按显式顺序落在退出路径上，且用户清理先于同区域资源结算；async 降级必须保留挂起点前后局部存活、状态跳转、错误传播与汇合点结算，不得把跨挂起借用改写成悬垂指针。legacy/checked 的差异只能在明确的模式契约内存在。
- 后端只消费显式效果、错误边、清理区域与挂起结构；不得从 C 语法、方法名或运行时偶然行为推断异常、清理或挂起语义，也不得用 backend payload 绕过 verifier。

**正负样例（草案）**

- 正例：`@throw` 前完整求值抛出表达式；handler 收到 borrowed 值；rethrow 保持同一异常对象。
- 正例：`return` 离开含 defer 的块时，该块已登记的 defer 按逆序执行，然后结算该区域资源，再离开外层区域。
- 正例：`@try` 正常落出、catch 完成、early return 与 throw 四条路径都执行 finally 一次；finally 中的 return 覆盖待决返回。
- 正例：跨挂起仍被使用的对象保存在任务帧中，恢复后继续使用并在任务汇合点结算一次。
- 负例：可能抛出的调用没有 error 后继，或 error 边直接落回普通路径 → 拒绝。
- 负例：某条退出路径跳过区域清理、重复执行同一清理项，或从外部跳入受保护区域 → 拒绝。
- 负例：把 finally 抛出的异常与待决异常静默合并或静默丢失，或 legacy 模式宣称与 checked 等价 → 拒绝。
- 负例：在 cleanup 中挂起，或在非 async 上下文 await → 拒绝。
- 负例：把调用方栈地址/未提升临时量跨挂起点保存，或在不支持跨挂起 EH 的后端让 `@try` 跨越 await → 拒绝。

**决议与待设计项**

- `may_throw`/`may_suspend` 是 callable contract 的源级效果，进入声明/定义一致性与 call verifier；不进入 external symbol identity。实际 calling convention、参数/结果 ABI 与 linkage 属性由 §8.3 单独编码。精确 schema（effect set、invoke/error edge、cleanup region、await state）的语法仍待设计，但不得弱化上述语义。
- defer 不得使异常逃出其执行体；finally 可按 §8.8 覆盖待决异常。cleanup 不得 suspend；首版不定义异常合并/抑制或可恢复展开语义。finally 中普通控制流退出覆盖待决结果；待决返回值/异常在覆盖前仍须完成必要的值求值和资源结算，之后不得重新传播被覆盖的结果。
- 类型化异常按目标类型匹配是既定语义；裸 throws 是无静态异常类型约束的传播效果。`-Wunhandled-throws` 是诊断策略，不改变 TUIR control-flow contract；前端可警告但 builder 仍需生成显式 error edge。
- 首版不支持取消；NPTask 句柄通过显式 spawn 产生，其入队、非消费/消费 await 和丢弃行为承接 `async_semantics_v1.md` §5 阶段 3。spawn 是需独立验收的 TUIR capability；尚未实现时 builder 拒绝该节点，但不得宣称源语言不支持它。detach、取消与任务组须另立契约。
- legacy EH 的弱保证按 §8.7 处理；TUIR 默认只接受能满足路径清理语义的 checked EH。legacy 构建只有在显式记录弱保证并拒绝无法结算的跨帧资源路径时可接受，不得静默编译出清理缺失。
- Block capture/escape 的环境与资源结算遵循 §8.6/§8.7；跨挂起值由任务帧、存活协程栈或显式保活存储承载，并在完成/失败汇合路径结算。模式匹配/switch 只要能保留这些显式边与 cleanup 次序即可使用，不能以语法 lowering 绕过验证。
- 效果/错误边/cleanup/await 的精确文本与内存 schema，以及目标状态机和 runtime API 映射仍是实现阶段工作；unsupported EH 或 async capability 必须给出带来源的错误。

### 8.9 来源与调试契约（来源语义已审定；debug schema 与精确优化保证待设计）

本节定义 source provenance、用户变量调试映射、synthetic/desugared 关联及其跨 lowering/target 的保留义务。它承接 §3.4 的来源模型与 `docs/plans/source_locations_debug_lsp_plan.md` 的共享 `SourceSpan` / `SourceMap` 原则；不定义具体调试格式、DWARF 编码或某一调试器的显示行为。

**对象模型**

- **operation provenance 与 variable debug mapping 是不同关系**。Operation provenance 描述 IR 声明、block、operation、terminator 对源语法的归属；它不是 SSA value 的唯一 origin，也不表示该操作运行时产生或持有了某变量。Variable debug mapping 描述源码变量、参数、capture 与 lexical scope 在某一编译阶段对应的 IR place/value、有效范围及可用状态。优化可使后一映射变更、分裂、合并或不可用，不得反向改写前者。
- 源位置使用共享的 `SourceSpan` 语义：规范化源文件 identity 与半开区间 `[start,end)`；内部行列/offset 单位遵循 `SourceSpan` 定义（当前节点列为源列，LSP byte→UTF-16 仅在协议边界投影）。行列和 target 调试格式中的位置均为投影。预处理展开行不得伪装成原文件位置；多源文件 import 必须保留各节点自己的源文件 identity。
- provenance 至少区分 source-origin 与 synthetic。source-origin 记录对应源码区间；synthetic 节点若由某源节点触发，应保留其 origin 关联并标 synthetic；无可证明来源时标记 unknown，不得复制邻近行号制造假精度。一个 lowered 节点可关联多个源 span 或 parent provenance，但必须显式表示，不得把多个来源压成一个伪造的连续区间。
- 用户变量 identity、显示名、作用域及其可见性属于 debug mapping；编译器临时变量不冒充用户变量。source-level variable 可以在不同阶段映射到多个 piece/location，也可以在优化后标记 unavailable。变量映射不是语言运行时语义，不参与类型、ownership、控制流或符号 identity。
- target 与 debug capability 是显式编译配置/产物信息，不是源码 provenance。target lowering 可将通用位置与变量映射投影到 `#line`、DWARF 或其他目标调试表示；target-specific 表达不得覆盖或重新解释源级 provenance。

**文本表示（草案，示意非冻结）**

```text
%v3 = arc.retain %v2 origin @src0:span0 synthetic parent @op17
scope @scope0 parent @scope1 source @src0:span1
variable @var0 name "item" scope @scope0
  location value %v2 range @pc0..@pc4
  location unavailable range @pc4..@pc7
```

示意区分操作来源链与变量在目标程序范围内的位置列表；`@srcN`、`spanN`、`@pcN` 仅表示有类型的引用，不冻结具体语法、范围单位或调试格式。操作的 provenance 不通过 SSA value 的 metadata 代替。

**验证与 lowering 契约**

- SourceMap 投影是源位置解析的共同边界：builder/lowering 不得自行重算列、offset 或把展开位置当源位置；LSP 的 UTF-16 转换、诊断格式化、source-map sidecar 与 target debug emission 均消费同一来源事实。每个 consumer 可做格式投影，但不得建立竞争的来源真相。
- builder 必须为要求来源完整的源语义节点提供有效 provenance；手写 IR 可依阶段契约允许 unknown。已提供的 span 必须引用存在的源文件且区间合法。合成节点必须明确标记；存在可证明触发来源时须保留关联。缺来源时发出 capability/validation error，不得静默补造。
- 每个 lowering pass 必须声明 provenance 的复制、合并、拆分、合成和丢弃规则。若一个源操作展开为多项 IR，所有可归属结果应保留来源关联；纯辅助节点标 synthetic。若转换使精确关联无法保持，必须显式降级为较粗来源或 unknown，并记录该能力边界，不得继续声称精确映射。
- debug-scope verifier 检查变量 identity、scope nesting、location 所指 value/place/piece 的合法性及其有效程序范围；在当前 IR 阶段，位置不得早于值的可用点、超出变量生命周期，或在控制流路径上引用不可用的定义。目标位置表达还须满足 target location-list 的范围与寄存器/栈位置约束。无法证明可用的区间应标 unavailable，而不是引用已失效存储。操作来源验证与变量位置验证分别进行。
- source-map/debug emission 必须携带足以识别产物与输入源版本的信息；消费陈旧或不匹配的 sidecar/debug mapping 时不得静默给出精确位置。schema 版本、source/build identity 与 target 描述必须显式可检查。
- target-aware verifier/lowering 必须接收明确 target、data layout 与目标调试能力；不得从 host 默认值推断。目标不支持所需变量位置或源码映射时，可降低调试精度或拒绝要求精确映射的模式，但必须如实标记，不得伪造 DWARF 变量位置。
- 后端只消费已验证的 provenance/debug mapping 和 target capability；不得从 C 行文本扫描、临时变量命名、源码显示名或 backend payload 猜测语言级来源/变量语义。`#line`、DWARF 与 sidecar 是投影/产物，不取代 IR 的来源关系。

**正负样例（草案）**

- 正例：一条源表达式降成多条 ARC/EH 指令，每条指令保留相同源 span 或显式 parent provenance，并区分 synthetic 辅助操作。
- 正例：一个用户变量经寄存器分配从单一位置变成多个 location range；某段优化后不可恢复时标 unavailable，operation provenance 保持不变。
- 正例：导入文件中的函数在主 TU 展开后仍映射回导入文件的 `SourceSpan`，再投影到 `#line`/DWARF 与 `.tuzo.map`。
- 正例：target 不支持变量 location 时仍保留语句级源位置，明确缺失变量调试能力。
- 负例：把 synthetic retain 标在邻近源码行但无触发来源，或把宏/预处理展开行号冒充原文件坐标 → 拒绝/标 unknown。
- 负例：优化删除变量后仍输出指向已失效 SSA value 的 location → debug-scope verifier 拒绝。
- 负例：用 value 的单一 origin 代替指令 provenance 与变量 scope，或用 `#line` 取代多段 source-map 关联 → 拒绝。
- 负例：不检查输入/build identity 就用陈旧 sidecar 回报精确源位置，或从 host target 猜 DWARF 表示 → 拒绝。

**冻结边界与待实现项**

- provenance 是语义节点来源事实，必须在 IR 内存模型及任何用于诊断/源码映射的序列化产物中可追溯；debug variable mapping 是可选的非语义 side table，缺失或优化后 unavailable 不得影响程序语义。二者不能互相替代。
- provenance 至少保留 source-file identity、半开 span、synthetic 标记及可追溯 parent；导入与 macro expansion 必须区分 spelling/source origin 与 expansion provenance，若暂不能表示多源链则 builder 对需要该信息的节点报 capability error，不可伪造单一 span。
- debug scope/variable/location 编码、DWARF 版本、await 映射和 `#line` 精度是 target/debug capability 工作。目标不支持变量位置时可标 unavailable；要求精确变量调试的模式则拒绝，不能伪造位置。
- sidecar 必须绑定 schema version、build/input identity 与 target；陈旧 sidecar 不得给出精确位置。现有 `.tuzo.map` 不自动代表已支持 TUIR 变量级映射。
- 稳定文本 schema 尚未冻结，因此精确序列化形式、排序、side table 文件布局仍待设计；一旦某产物承担 provenance 契约，往返必须保留其来源语义，不能因 printer 省略而声称等价。debug mapping 可以不随 TUIR 文本往返，但必须显式声明缺失。

### 8.10 C1 标量契约（已冻结并实现）

**状态：2026-11-16 冻结，同日落地。** 本节是 §8.5 已审定整数语义在 C1 切片中的 schema，也是 `docs/plans/tuir_c_sdk_plan.md` C1 的唯一契约。实现与本节草图冲突之处，一律以本节为准。C1 只冻结 C 标量类型、常量、运算、显式转换、整数提升后的运算及 `sizeof`/`_Alignof`；头文件声明、variadic、聚合与 ABI 属于 C2-C4，C1 明确拒绝。C1 不改变 `TUIR → C` 已验收切片的边界。

#### 8.10.1 范围与验收边界

- 覆盖：C 整数 kind/rank 与 signedness、`_Bool`、`float/double/long double` 类型身份、常量、整数/浮点运算、比较、显式转换、C 整数提升与通常算术转换之后的 IR 形式、`sizeof`/`_Alignof`、C1 target 数据模型解析。
- 不覆盖：头文件与外部声明（C2）、variadic（C2）、聚合/数组/union/位域（C3）、按值 ABI/`va_list`/`switch`/`goto`（C4）、header inline/属性/atomic/CoreFoundation（C5）、指针与整数互转、VLA、`_BitInt`、`__int128`、`_Complex`、`_Atomic`/volatile 语义、十六进制浮点字面量、ObjC SDK。C1 不新增指针算术/指针关系能力；但既有指针/字符串切片会随 C 标量类型迁移（`i32`/`i8` → `c_int`/`c_char` 等）保留，迁移不改变这些切片的运算语义。
- “C1 标量完整性”指标量表达力完整，不表示整个 C 语言可编译；未覆盖能力必须在 builder 入口以 `file:line: capability` 拒绝。

#### 8.10.2 类型模型与身份

类型表在现有类型之外增加 C 源标量类型。文本拼写冻结如下：

```text
type_expr = ...                                        // 现有 void/bool/ptr/block/func/struct
          | "c_char" | "c_schar" | "c_uchar"
          | "c_short" | "c_ushort"
          | "c_int" | "c_uint"
          | "c_long" | "c_ulong"
          | "c_longlong" | "c_ulonglong"
          | "c_float" | "c_double" | "c_longdouble"
```

Rust 枚举的具体形状不冻结：实现可以在保留现有 `I8`/`I32`/`I64` 变体的同时增加 C kind/float 变体，只要类型身份、文本拼写、转换与 lowering 与本节一致。

- `bool` 是 IR 的 `_Bool` 值类型，与所有整数类型身份不同，不参与整数算术；`cmp.*`/`fcmp.*` 的结果也是 `bool`。
- `c_char` 表示 **plain char**，其 signedness 由 target 解析，但类型身份不等于 `c_schar` 或 `c_uchar`。即使某 target 上 plain char 为有符号，`c_char` 与 `c_schar` 仍是不同类型。
- 每个 C kind 的 signed/unsigned 版本身份不同；`c_int` 与 `c_long` 即使某 data model 下同宽也不同身份；`c_long` 与 `c_longlong` 同理。typedef 别名解析为底层 C 类型身份，不创建新身份。
- `c_float`、`c_double`、`c_longdouble` 是三个不同身份，不因 target 上 `long double` 可能等于 `double` 而合并。
- 现有 `i8`/`i32`/`i64` 保留为 **机器有符号类型**，服务 v0.1 已冻结切片和对象元数据；C1 不新增 `i16`/`uN` 文本类型。机器类型与任何同宽 `c_*` 都是不同身份，混用必须显式 `int.convert`。
- 枚举值在 C1 中按其 compatible integer type 进入 TUIR（由前端按 §8.5 确定）；enum tag 只作为诊断/来源元数据，不是 C1 的 TUIR 类型身份。
- 目标无关的 typed module 保存 C kind/rank 身份。宽度、对齐、plain-char signedness 只在 target-aware 阶段解析；不得把 typed module 提前归一为定宽机器类型。

#### 8.10.3 C1 target 与数据模型

C1 的 target-aware 阶段必须接收显式 target；不得使用 host 默认值。首批冻结 **Darwin LP64**（arm64 与 x86_64）及 **GNU AArch64 LP64**（`aarch64-unknown-linux-gnu` / `aarch64-linux-gnu`）：

| C 类型 | 宽度/字节 | 对齐/字节 | 说明 |
|---|---:|---:|---|
| `_Bool` (`bool`) | 1 | 1 | 存储值规范化为 0/1 |
| `c_char`/`c_schar`/`c_uchar` | 8 | 1 | plain char 在 Darwin 为 signed |
| `c_short`/`c_ushort` | 16 | 2 | |
| `c_int`/`c_uint` | 32 | 4 | |
| `c_long`/`c_ulong` | 64 | 8 | |
| `c_longlong`/`c_ulonglong` | 64 | 8 | |
| 指针 | 64 | 8 | |
| `c_float` | 32 | 4 | IEEE binary32 |
| `c_double` | 64 | 8 | IEEE binary64 |
| `c_longdouble` (Darwin arm64) | 64 | 8 | binary64 |
| `c_longdouble` (GNU AArch64) | 128 | 16 | IEEE binary128 / `fp128` |
| `c_longdouble` (GNU/Linux x86_64) | 80 | 16 | x87 / `x86_fp80`；对象大小 16 字节 |
| `c_longdouble` (Darwin x86_64) | 80 | 16 | 仅布局/`sizeof`；值运算拒绝 |

- LP64 下 `size_t` 的底层类型为 `c_ulong`；`ptrdiff_t` 为 `c_long`。`size.of`/`align.of` 的结果类型必须使用该 target 的 `size_t` 底层 C 类型。
- `c_longdouble` 的值类型、常量、load/store、算术、转换及函数签名在 Darwin arm64 使用 binary64，在 GNU AArch64 使用 IEEE binary128，在 GNU/Linux x86_64 使用 x87 扩展精度；Darwin x86_64 仅开放布局。任何未列入目标模型的值语义都给 capability error，不得静默降级为 `double`。
- 其它 data model（LLP64、ILP32、非支持目标）在 C1 中一律拒绝，直到显式布局与 ABI 契约冻结；不得用“同宽即可”推断。
- 文本中的 `target "..."` 若存在，target-aware 阶段必须与调用方 target 一致；不一致即编译错误。它不参与 typed 类型的身份比较。

#### 8.10.4 常量、字面量与操作数

- **C 源字面量的类型由前端按 C 规则确定**（十进制/八进制/十六进制、后缀、字符常量、`_Bool`）。builder 先发射携带**源类型**的常量，再按需发射显式 `int.convert`/`fp.convert`/`int.to_fp` 到运算类型；不得让常量在 IR 内被隐式重新定型。
- 文本常量形式冻结为：

```text
%v = int.const %tN, [-]DECIMAL        // tN 必须是整数类型；DECIMAL 为任意精度十进制
%v = float.const %tN, FLOAT_LITERAL   // tN ∈ {c_float,c_double,c_longdouble}

DECIMAL_FLOAT = digits "." [digits] [exponent]
              | digits exponent
exponent      = ("e"|"E") ["+"|"-"] digits
```

  `int.const` 的值必须落在 `%tN` 的 target 可表示范围内；无符号类型不接受负号（C 的 `-1u` 由前端折叠为对应的无符号值后发射）。`float.const` 对 `c_float`、`c_double` 接受有限十进制，对 `c_longdouble` 也接受带 `p`/`P` 指数的十六进制拼写；两种拼写均不带 C 浮点后缀或数字分隔符。解析时按 target 浮点格式舍入；若舍入结果为无穷，LLVM 后端报 capability error。payload 在 target 解析前必须原样保留（不得先降成 host `f64` 再打印），以保证 target-neutral 往返与目标格式的正确舍入；`int.const` 同理保留任意精度值。
- 裸整数/浮点操作数（`Operand` 文本）只允许在上下文能唯一确定其类型时使用：C1 指令的 `: %tN` 注解、callee 签名、返回类型或 store 的 pointee 类型。上下文不能唯一确定时，builder 必须物化 `int.const`/`float.const` 并使用 value；parser/verifier 不得猜测。
- `true`/`false` 继续作为 `bool` 常量。C1 instruction 不对操作数做隐式转换；builder 负责提升与转换。

#### 8.10.5 指令集与文本形式

C1 新增/扩展以下指令（`%tN` 为操作数及结果的公共类型；`cmp`/`fcmp` 的结果为 `bool`）：

```text
%v = add|sub|mul %a, %b : %tN
%v = sdiv|udiv|srem|urem %a, %b : %tN
%v = shl|ashr|lshr %a, %b : %tN
%v = and|or|xor %a, %b : %tN
%v = not|ineg %a : %tN
%v = cmp.eq|ne|slt|sle|sgt|sge|ult|ule|ugt|uge %a, %b : %tN
%v = fadd|fsub|fmul|fdiv %a, %b : %tN
%v = fneg %a : %tN
%v = fcmp.eq|ne|lt|le|gt|ge %a, %b : %tN
%v = int.convert %a to %tN
%v = fp.convert %a to %tN
%v = int.to_fp %a to %tN
%v = fp.to_int %a to %tN
%v = fp.to_bool %a
%v = size.of %tSrc to %tSize
%v = align.of %tSrc to %tSize
```

- 结果类型规则：整数二元算术/位运算/移位与浮点二元运算的结果类型等于 `%tN`，且两个操作数在 IR 中也必须是 `%tN`；`not`/`ineg`/`fneg` 结果等于操作数类型；比较结果为 `bool`，注解的 `%tN` 是两个操作数的公共类型。
- `%tN` 注解在任一操作数为字面量、或无法从 value 操作数唯一推出公共类型时必须出现；printer 在该条件下必须输出注解，以保证往返确定性。两个同类型 value 操作数可省略注解。
- **整数提升与通常算术转换由 builder 完成。** C 源 kind 的整数算术/比较/移位只接受提升后 rank 不低于 `int` 的类型（`c_int`/`c_uint`/`c_long`/`c_ulong`/`c_longlong`/`c_ulonglong`）。`c_char`/`c_short`/`bool` 参与这些运算前，builder 必须显式 `int.convert` 到提升后的 `c_int`（或 target 规定的提升类型），不得在 IR 中留下隐式提升。机器 `i8`/`i32`/`i64` 保留 v0.1 规则，可参与既有运算；其 signedness 静态已知，不涉及 C 提升。
- 浮点二元运算同样由 builder 按 C 的通常算术转换插入 `fp.convert`/`int.to_fp`；C1 的 `fadd`/`fsub`/`fmul`/`fdiv`/`fcmp` 要求两个操作数在 IR 中同型，verifier 不做浮点提升。
- signedness-specific 指令要求类型 signedness 静态已知：`sdiv`/`srem`/`cmp.s*`/`ashr` 只接受有符号整数类型；`udiv`/`urem`/`cmp.u*`/`lshr` 只接受无符号整数类型。`c_char` 不满足该条件，必须先转换到提升类型；机器 `i8`/`i32`/`i64` 视为有符号。
- `add`/`sub`/`mul`/`shl`/`and`/`or`/`xor`/`not`/`ineg` 接受任一整数类型；signedness 只决定 target lowering 的溢出/移位标志，不改变类型身份。
- 移位指令要求移位计数与左操作数在 IR 中同型；builder 负责转换。常量移位计数为负、或 target 解析后 `>=` 位宽时，按 C 语义为 UB：target-aware verifier 可拒绝该常量情形。
- `cmp.eq`/`cmp.ne` 对整数要求两操作数同型；对 `bool` 要求两边都是 `bool`；对指针/函数指针保持 §3.5 的既有规则。`cmp.s*`/`cmp.u*` 在 C1 只接受整数，不新增指针序比较；v0.1 已有的 `cmp.slt` 指针行为仅为兼容保留。
- `int.convert` 的源/目标必须是整数类型或 `bool`，不处理浮点；`fp.convert` 只处理浮点；`int.to_fp` 的源是整数或 `bool`（`bool` 视为 0/1）、目标是浮点；`fp.to_int` 的源是浮点、目标是整数（不含 `bool`）；`fp.to_bool` 的源是浮点、结果固定为 `bool`。浮点与 `bool` 的转换必须使用 `fp.to_bool`/`int.to_fp`，不得先走 `fp.to_int`，否则 NaN → `_Bool` 会被错误地当成 UB。
- `size.of`/`align.of` 的操作数是类型引用，不是 value；C1 的 `%tSrc` 只开放 C 标量、机器标量与指针（`struct`/`union`/数组的布局属 C3），且不得为 `void`、函数类型、不完整类型或 VLA；`%tSize` 必须是 target `size_t` 的底层无符号整数类型。它们 target-aware 折叠为常量，不产生运行期调用。C 的 `sizeof`/`_Alignof` 操作数不求值（VLA 除外，C1 不支持 VLA）；builder 只能使用其类型，不得发射操作数副作用。
- 现有 `load`/`store`/`call`/`call.block`/`call.indirect`/`fn.address`/`global.address`/`field.address`/`null.ptr`/`ptr.cast`/`ptr.offset`/`int.convert`（旧形式）保持原语义。C1 的类型迁移允许这些既有形式使用迁移后的 C 标量 pointee（例如 `ptr<c_int>` 的 `load`/`store`/`ptr.offset`、C 字符串的 `ptr<c_char>`）；这继承既有指针切片的能力，不新增 pointer diff、`void *` 算术、指针 ↔ 整数或新的指针关系比较。`ptr.offset` 的 element 仍不得是 `bool`、浮点或不完整类型。

`tuir 0.32` 新增 `%v = checked.add|sub|mul[.volatile] %address, %lhs, %rhs`。两个输入独立保留整数或 `bool` 类型和符号性。通过目标指针的类型确定结果可表示范围，返回 `bool` 溢出标记，并始终把结果低位写入目标。`.volatile` 要求该写入为 volatile 访问。LLVM 后端实现这些指令。

#### 8.10.6 转换语义

| 转换 | 语义（target-aware 展开） |
|---|---|
| 整数 → 整数 | 目标更窄：截断低位；目标更宽：按**源**类型 signedness 做 sext/zext；同宽：位不变，仅类型身份/符号解释改变。不得用单一“猜测符号”的 cast 合并这些语义。 |
| 整数 → `bool` | 与 0 比较，非零为 1，零为 0。 |
| `bool` → 整数 | 0/1 零扩展后转换到目标宽度；目标为 signed 时结果仍为 0/1。 |
| 整数 → 浮点 | 按源 signedness 选择 `sitofp`/`uitofp`；默认 round-to-nearest-even。 |
| `bool` → 浮点 | `uitofp i1`，结果为 0.0/1.0。 |
| 浮点 → 整数 | 向零截断（`fptosi`/`fptoui` 按目标 signedness）；NaN 或超出目标范围属于 C UB，不额外插入运行期检查。 |
| 浮点 → `bool` | 与 0.0 比较：等于 0 为 0，否则为 1；NaN 不等于 0，结果为 1。lowering 使用 `fcmp une`。 |
| 浮点 → 浮点 | 按显式 target 的 IEEE 表示选择 `fpext`/`fptrunc`；Darwin arm64 的 `c_longdouble` 与 `c_double` 同为 binary64，互转不发射指令；GNU AArch64 的 binary128 转换保留 `fp128` 精度。 |

- 所有转换必须显式出现在 IR；verifier 不插入、也不接受隐式转换。target-neutral 阶段只检查转换类别与类型合法性；宽度相关展开、plain char signedness、常量范围与 `size.of` 值在 target-aware 阶段完成。
- C 的 implementation-defined 行为在 C1 按各首批 LP64 target 冻结：plain char 在 Darwin 为 signed；有符号右移为算术右移；超出目标 signed 范围的整数转换按二进制补码取模；浮点默认舍入为 round-to-nearest-even；`_Bool` 存储规范化为 0/1。其它 target 在契约冻结前拒绝。

#### 8.10.7 Verifier 义务

- 检查类型引用存在、操作数与结果类型符合 §8.10.5、注解与推导类型一致、signedness-specific 指令的类型类别正确、`size.of`/`align.of` 的结果类型为 `size_t` 底层无符号类型。
- 检查常量类别与注解一致；`int.const` 目标范围、`float.const` 有限性、除零/余零常量、常量移位计数在 target-aware 阶段检查。target-neutral 阶段可以记录 deferred obligation，但不得把未知宽度当作已知值。
- 任何宽度、对齐、plain-char signedness、`c_longdouble` 表示或 ABI 依赖，必须由显式 target 解析；缺少 target 时，C1 typed module 可以被解析/打印/做类别级验证，但不得标为 backend-ready，也不得发射 LLVM。
- 只含 legacy 机器类型、不含 C 类型的模块，保持 v0.1 的 target 可选行为。
- verifier 不插入 implicit promotion、implicit conversion 或常量重定型；builder 漏掉的显式转换必须报错，而不是补一个 cast。

#### 8.10.8 LLVM lowering 与零成本

LP64 Darwin 的冻结映射：

| TUIR | LLVM |
|---|---|
| `bool` | `i1`（C ABI 边界见下） |
| `c_char`/`c_schar`/`c_uchar` | `i8` |
| `c_short`/`c_ushort` | `i16` |
| `c_int`/`c_uint` | `i32` |
| `c_long`/`c_ulong`/`c_longlong`/`c_ulonglong` | `i64` |
| `c_float` | `float` |
| `c_double` | `double` |
| `c_longdouble` (Darwin arm64) | `double` |
| `c_longdouble` (GNU/Linux AArch64) | `fp128` |
| `c_longdouble` (GNU/Linux x86_64) | `x86_fp80` |

- 整数 `add`/`sub`/`mul`/`ineg`：有符号类型发射带 `nsw` 的指令（C 有符号溢出为 UB），无符号类型发射普通 wrapping 指令（无符号按模 2^N 回绕）。`sdiv`/`udiv`/`srem`/`urem`、`shl`/`ashr`/`lshr`、`and`/`or`/`xor`/`not` 直接对应 LLVM 指令；有符号 `shl` 可带 `nsw`，UB 输入不要求特定结果。
- 浮点 `fadd`/`fsub`/`fmul`/`fdiv`/`fneg` 直接对应 LLVM 浮点指令；**不得添加 fast-math、`nnan`/`ninf` 等标志**，C1 默认也不做 FP contraction（差分 oracle 用 `-ffp-contract=off` 对齐）。`fcmp.eq/lt/le/gt/ge` 使用 ordered 谓词；`fcmp.ne` 必须使用 **unordered-or-not-equal**（`une`），以匹配 C 中 NaN != x 为真。
- `int.convert` 按 §8.10.6 展开为 sext/zext/trunc 或无指令（同宽）；`bool` 转换使用 `icmp ne`/`zext i1`。`fp.convert` 使用 `fpext`/`fptrunc`；`int.to_fp`（含 `bool` 源）使用 `sitofp`/`uitofp`；`fp.to_int` 使用 `fptosi`/`fptoui`；`fp.to_bool` 使用 `fcmp une %a, 0.0`。
- `int.const`/`float.const` 发射 LLVM 常量；`size.of`/`align.of` 在 target-aware 阶段折叠为常量。所有 C1 指令必须是单条 LLVM 指令、常量或零开销 no-op；不引入 boxed 表示、运行期类型查询或 libcall。`_BitInt`/128-bit 除法不在 C1，未来若需要只允许具名 libcall。
- C1 的标量函数参数/返回按显式 ABI 映射发射；`float`/`double` 与整数参数走目标标量 ABI，但 **extern 可见的 `_Bool` 参数/返回 ABI、variadic、按值聚合 ABI 均不在 C1**，遇到必须在边界拒绝。内部 Tuzo/LLVM 调用可在 C1 使用 `i1` 值，但不得据此声称与 C ABI 等价。
- `c_longdouble` 在 x86_64 上即使类型可布局，也不得发射值运算；任何绕过该限制的 lowering 都是契约违背。

#### 8.10.9 与 v0.1 切片、文本版本的关系

- C1 落地时 experimental 文本版本升至 `tuir 0.2`；reader 继续接受 `tuir 0.1`。0.1 模块不得使用 C1 类型/指令；0.2 模块可同时包含 legacy 机器类型与 C 类型。
- C1 只维护 `TUIR → LLVM` 路径；`TUIR → C` 后端不得为非受支持的 C1 类型/指令猜测 C 输出，必须对 `c_*`、`c_float`/`c_double`/`c_longdouble` 与新增指令显式报 unsupported，既有已验收的 `TUIR → C` 切片保持不变。
- 现有 `i8`/`i32`/`i64`/`bool` 指令、对象元数据与 block/vtable 布局在 C1 中语义不变；对象元数据里的 `i32`/`i64` 是机器/ABI 字段，不是 C 源类型，C1 不改其布局。机器类型与 C 类型之间若需交换值，必须显式 `int.convert`。
- C1 实现会**有意**把 C 源级 `char`/`short`/`int`/`long`/`unsigned`/浮点等的 builder 输出从机器 `i32`/`i64`/`i8` 迁移到 `c_*`，包括既有字符串/指针切片的 pointee 类型（`ptr<i8>` → `ptr<c_char>`、`ptr<i32>` → `ptr<c_int>`）；同时更新相应 golden 与既有指针/字符串回归。这是 C1 的类型迁移，不是新增字符串/指针能力，也不是回归。迁移前已冻结的 v0.1 文本仍按 0.1 语义读取/打印。
- printer 的 C1 输出必须能被同一版本 reader 往返；注解、常量类型与 `size.of` 的目标类型不得在打印时丢失。

#### 8.10.10 验收矩阵（C1）

正例（必须与手写 clang C oracle 行为一致，优先在 O0 与 O2 同时验证）：

- 有符号/无符号的 `add/sub/mul`、`sdiv/udiv`、`srem/urem`，包含负数与非对称边界；无符号回绕、有符号不触发 UB 的边界。
- `shl`/`ashr`/`lshr`，包含符号位右移；`and/or/xor/not/ineg`。
- 10 种整数比较；`bool` 的 `eq/ne`；浮点 6 种比较，包含 NaN 的产生与比较结果。
- 转换矩阵：`c_char`（plain、signed、unsigned）↔ `c_int`；`c_int` ↔ `c_uint`；`c_int`/`c_long`/`c_longlong` 互转；窄化截断；`int` ↔ `bool`；`int`/`bool` ↔ `c_float`/`c_double`；`c_double` → 浮点 → 整数；浮点 → `bool` 含 NaN → true。
- C 整数提升与通常算术转换：`char`/`short`/`bool` 先显式提升；混合 signed/unsigned 表达式由 builder 插入显式转换。
- `sizeof`/`_Alignof` 对 C 标量、`bool`、指针；结果类型为 `size_t` 底层类型；`c_longdouble` 的布局值正确。
- 常量：十进制/八进制/十六进制/后缀的源类型与值；无符号大值（`18446744073709551615`）；`float`/`double` 常量的正确舍入。
- 文本 roundtrip：C1 类型、注解、常量、转换、`size.of`/`align.of` 原样往返。
- 既有指针/字符串切片在类型迁移后回归：`ptr<c_int>`/`ptr<c_char>` 的取地址、load/store、指针加减/下标、`void *` 桥接与字符串字面量按原语义通过（LLVM 路径）。

负例（必须明确报错，不得静默降级）：

- 不同 C kind、C kind 与机器类型之间无 `int.convert` 的混用。
- `c_char` 直接参与 `sdiv`/`udiv`/`ashr`/`lshr` 或 signed/unsigned 比较。
- 无符号类型的负常量；超范围常量；除零/余零；已知越界或负的常量移位计数。
- `bool` 参与整数算术且未先转换；`fp.to_int` 的目标为 `bool`，或用 `fp.to_int` 实现浮点 → `bool`（NaN 语义错误）。
- `size.of void`、函数类型、不完整类型、VLA，或 C1 尚未开放的 struct/union/数组；`size.of` 结果类型不是 `size_t` 底层类型。
- 在 x86_64 上使用 `c_longdouble` 的值/常量/算术/转换。
- 缺少显式 target 却发射含 C 类型的 LLVM；target line 与调用 target 不一致。
- 指针与整数互转、pointer diff、`void *` 算术等 C1 未新增的指针能力，以及任何 C2+ 能力（header extern、variadic、聚合）。
- 隐式转换：builder 未插入显式转换而 verifier 自动补全的行为一律视为 bug。

差分 oracle 使用新写的手写 C 程序（不是 Tuzo 生成的 C），由 clang 编译；C1 尚无 header extern，因此 oracle 可通过一个 C harness 链接 Tuzo 标量函数并打印结果，或直接比较 `main` 返回/退出码。UB 输入不纳入差分要求；涉及 NaN/Inf 的运行时结果按 IEEE 规则比较，不要求位级 NaN payload 相同。

#### 8.10.11 冻结决议摘要

1. C1 采用 §8.5 的 C kind/rank 身份，不采用定宽 `Int { bits, signed }` 作为源类型；机器 `iN` 仅服务 legacy/ABI。
2. 宽度、对齐、plain-char signedness、`size_t` 底层类型由显式 target 解析；首批冻结 Darwin LP64 与 GNU AArch64 LP64，且无 host 默认。
3. `int.convert` 是唯一的源级整数转换；target-aware 展开为 sext/zext/trunc/同宽重解释，语义不得合并成猜测式 cast。
4. 整数提升与通常算术转换由 builder 显式插入；IR 不做隐式提升，verifier 不补转换。
5. 有符号/无符号除法、余数、右移、比较使用不同指令类别；有符号溢出按 UB 降低（`nsw`），无符号按模回绕。
6. 浮点使用独立 `f*`/`fcmp` 指令，无 fast-math；`fcmp.ne` 按 C 的 NaN 语义使用 unordered-or-not-equal。
7. 常量携带源类型；`sizeof`/`_Alignof` 是 target-aware 折叠的显式指令；C1 不支持 hex float、NaN/Inf 常量与 `_BitInt`/128-bit。
8. `c_longdouble` 在 Darwin arm64 使用 binary64，在 GNU/Linux AArch64 使用 binary128；GNU/Linux x86_64 使用 x87 扩展精度，支持标量值与 SysV 标量调用；Darwin x86_64 仍仅支持布局。
9. C1 文本版本为 `tuir 0.2`，0.1 保持可读；C 源 lowering 从机器类型迁移到 C 类型会更新 golden，属于 C1 契约内变更。
10. C1 只开放标量；header extern/variadic/聚合/ABI、`_Bool` extern ABI 与 ObjC SDK 均明确留待后续切片。

### 8.11 C2a 头文件外部函数声明契约（已实现）

**状态：2026-11-16 实现。** C2a 是 `docs/plans/tuir_c_sdk_plan.md` C2 的第一刀，只覆盖头文件**外部函数原型**的按引用声明导入。variadic 调用见 §8.12，enum 常量与类型见 §8.13；外部对象与 header `static inline` 仍属 C2 后续切片；C1 契约（§8.10）不变。

- **一次解析，两个消费者**：`Pipeline::prepare` 的头文件解析产物（CST）同时喂给 checker 的声明名索引和 TUIR builder 的 `header_ast`。builder 不得再次解析头文件，也不得从生成 C 文本反推声明。头文件 AST 由统一的 `Binder`/`Elaborator` 转换；bind/elaborate 失败时 builder 退回“无头文件声明”，主 TU 仍按已有名字检查。
- **按引用 lower**：builder 先登记头文件 typedef（主 TU 同名优先）和所有无函数体原型；只有主 TU 实际引用的名字才在首次调用点生成 `declare`。未引用的原型不得出现在 `-emit-tuir` 中。
- **声明形式**：`declare @fN "name" (...) -> %tR external "c" "name" "c"`，即 `external.domain = "c"`、`link_name` 为源名、`calling_convention = "c"`、`Linkage::External`、无 block。签名由头文件原型逐参数 `type_id` 精确构造；typedef（如 `size_t`）解析到其底层 C kind（Darwin LP64 上 `size_t` = `c_ulong`），不做隐式转换。
- **限定符**：`restrict` 是访问承诺而非类型，C2a 在类型身份中忽略它；`volatile`/`_Atomic`/`_Complex`/`_BitInt`/`nullptr_t` 仍按 C1 拒绝。
- **`static` 函数**：定义与同 TU 原型均为 `Linkage::Internal` 且无 `external`。无函数体的 static 原型不注册（由定义 pass 负责）；定义 pass 必须保留 `declare_function` 预先写入的 linkage，不得重置为 External。
- **variadic**：头文件原型可以记录 variadic 标记；C2a 阶段在首次调用时显式拒绝，C2b（§8.12）已放开直接调用。C 默认实参提升见 §8.12；variadic 定义、间接调用与函数地址由 C4c 开放（§8.23）。
- **仍拒绝**：按值 struct 参数/返回的外部声明（C4）；`TUIR → C` 后端保持 C1 的拒绝策略，不为头文件 extern 猜测 C 输出。
- **文本版本**：C2a 自身仍为 `tuir 0.2`；含 variadic 签名的 module 按 §8.12 打印为 `tuir 0.3`。
- **验收**：`crates/tuzoc/tests/tuir_cli.rs` 中
  - `c2_header_externs_match_clang_c`：`malloc`/`free`/`strlen`/`sqrt`/`puts`，O0 与 O2 对比手写 clang C 参照的 exit/stdout/stderr；
  - `c2_header_externs_declare_only_referenced_functions`：外部集合精确等于被引用集合、签名类型精确、未引用原型不泄漏、文本 roundtrip；
  - `c2_static_function_keeps_internal_linkage`：TUIR `function ... internal` 与 LLVM `define internal`，且可执行；
  - variadic 调用的验收已由 §8.12 的 `c2_variadic_printf_matches_clang_c` 取代。

### 8.12 C2b 可变参数调用与默认实参提升契约（已实现）

**状态：2026-11-16 实现。** C2b 在 C2a 的声明导入之上开放 C 可变参数**直接调用**（首个目标是 `printf`）。C4c 另行开放 Darwin arm64 的 variadic 定义、函数地址与间接调用；本节只描述 C2b 已验收的外部声明/直接调用子集。

- **签名表示**：`FunctionType.variadic: bool` 是签名的一部分；声明、定义与函数/Block 类型都携带它。非 variadic 签名恒为 `false`，文本只在需要时打印 `...`。
- **调用校验**：直接调用可变参数函数时，实参个数必须不少于固定参数个数；前 N 个按签名逐参转换，额外的每个操作数必须已是 C 默认实参提升形式：整数提升（`bool`、`char`、`short` → `c_int`）与 `float` → `c_double`；指针、函数类型与已提升的 C 整数/浮点类型原样通过。verifier 对未提升的额外实参报 `variadic argument N is not in its default-promoted form`。
- **builder 责任**：`build_direct_call` 对额外实参执行 `promote_vararg`（`float` → `c_double`，其余走整数提升），仅当类型变化时插入转换；头文件原型的 `...` 原样写入签名。C2b 文本拒绝取 variadic 函数地址；调用非 variadic 函数传多余实参仍显式报错。
- **C2b 切片拒绝**：variadic 函数定义、`call.indirect`/`call.block` 指向 variadic 签名、`fn.address` 取 variadic 函数、按值 struct 参数/返回。
- **文本版本**：含 `...` 的 module 打印为 `tuir 0.3`；`tuir 0.2`/`0.1` reader 遇到 `...` 显式失败（`...` requires tuir 0.3），其余 module 仍按内容打印 0.2/0.1。
- **LLVM**：外部声明打印为 `declare <ret> @name(<params>, ...)`；直接调用必须打印显式函数类型 `call <ret> (<params>, ...) @name(...)`。opaque pointer 下裸 `call <ret> @name(...)` 会推导出非 variadic 类型，在 Darwin AArch64 上把可变实参放进寄存器而非栈（差分测试已证实），因此该显式签名是 ABI 正确性的一部分。
- **字符串字面量**：AST 保留源拼写供 C 后端原样输出；TUIR builder 物化 `GlobalData::Bytes` 时负责解码 C 转义（`\a` `\b` `\f` `\n` `\r` `\t` `\v`、`\\` `\'` `\"` `\?`、八进制、`\x`、`\u`/`\U`）。
- **验收**：`crates/tuzoc/tests/tuir_cli.rs::c2_variadic_printf_matches_clang_c`（O0/O2 对比 clang 参照的 exit/stdout/stderr；TUIR 声明、提升后的实参类型、`tuir 0.3`、IR 中的 `(ptr, ...)` 调用）；`crates/tuir/src/text.rs::round_trips_variadic_declarations_and_promoted_extras`（roundtrip；拒绝未提升实参、旧版本中的 variadic 间接调用及定义，以及 0.2 文本中的 variadic 声明）。

### 8.13 C2c 枚举常量与 enum 类型契约（已实现）
**状态：2026-11-16 实现。** C2c 把 C 枚举接入 TUIR：枚举本身没有独立类型，tag、typedef 别名与枚举常量都按底层整数表示。文本版本不变（不新增语法）。

- **类型模型**：类型位置上的 `enum Tag` / `enum Tag *` / `typedef` 别名解析为整数类型。有 C23 固定底层类型（`enum E : unsigned char`）时用该类型；否则按全部可折叠枚举值选公共类型：全部能用 `int` 表示 → `c_int`，否则全部能用 `unsigned` 表示 → `c_uint`，否则 `c_long`（TUIR 目标均为 LP64）。`_Bool` 作为底层类型按 `c_int` 表示（0/1 枚举量在所有表达式中都会提升）。
- **常量 lower**：枚举量引用下降为 `int.const`（其类型同上），不生成全局对象，也不生成任何 enum 声明；未被引用的 enum 完全不出现在 `-emit-tuir` 中。主 TU 与头文件的 enum 走同一路径。
- **一次解析**：主 TU 用 `unit.decls`，头文件用 `Pipeline::prepare` 已解析的 `header_ast`；builder 不再次解析头文件。未折叠的枚举量（依赖 `sizeof` 等）不是常量，引用时报 `unknown TUIR value`。
- **头文件方言**：头文件自解析现在与 TU 的 `-std` 方言一致（`-std=c17` 仍拒绝 C23 语法）。此前头文件索引固定用 C17 方言，一个 C23 `enum E : T` 就会让**整个**头文件索引被丢弃，声明-only 客户端随之丢失全部名字。
- **仍拒绝**：无 tag 且无 typedef 别名的匿名 enum 作为类型位置（`enum { A } v;` 的 `v`）；`TUIR → C` 后端对 `c_*` 类型的既有拒绝策略不变。
- **验收**：`crates/tuzoc/tests/tuir_cli.rs::c2_enum_constants_and_types_match_clang_c`（头文件 + 主 TU 常量、enum/typedef/`enum small : unsigned char` 形参和局部变量、负值与 64 位值；O0/O2 对比 clang C23 参照；TUIR 常量类型、`sum` 形参类型、未引用 enum 不泄漏、roundtrip）；`crates/tuir_builder/src/lib.rs::enum_common_type_follows_c23_range_rules`（公共类型边界）。

### 8.14 C2d opaque struct 指针与头文件外部对象契约（已实现）

**状态：2026-11-16 实现。** C2d 在 C2a–C2c 之上接入**不完整 struct 指针 typedef 链**（`FILE *`、`DIR *`）与**头文件外部对象**（`stdout`/`stderr`/`errno`）。头文件 struct 布局仍不导入，按值使用依旧显式拒绝。

- **类型模型**：新增 `Type::Opaque(String)`，只携带 C struct tag 身份，没有布局、没有大小。它唯一合法的位置是指针的 pointee（`ptr<opaque "FILE">`），对应 C 的不完整类型规则：指向不完整 struct 的指针是完整类型。verifier 对按值形参/返回、struct 字段、值、extern 对象的类型与 `alloca` 元素类型中的 `Opaque` 一律报错（`requires a complete type` / `requires a complete object type` / `cannot have an incomplete struct type` / `alloca requires a complete element type`）。
- **文本与版本**：文本形式为 `opaque "tag"`；`tuir 0.4` 是内容驱动的——module 中出现任何 `Opaque` 即打印 `0.4`（优先于 variadic 的 `0.3`），`0.1`–`0.3` 的 module 打印规则不变；旧 reader 读 `opaque` 显式失败（`type opaque requires tuir 0.4`）。
- **typedef 链**：`FILE` 经头文件 typedef 表解析到 `struct __sFILE`；指针分支以 `opaque_ok = true` 解析 pointee，只有**头文件声明过的 tag**（`Aggregate` 与 typedef 的 struct tag 集合）才降为 `Opaque`，其他缺失布局仍报 `struct ... has no complete definition`。主 TU 自己的不完整 struct 指针不借用这张表。
- **外部对象**：头文件 `extern` 对象按名字惰性登记，首次引用才生成 `extern @gN %t "name"`（`GlobalData::Extern`），类型为声明的完整类型原样（`stdout` 保持 `FILE *` 身份）；`static` 对象与带定义的对象注册为显式能力错误。LLVM 打印为 `@name = external global ptr`。
- **宏表契约**：C-header 宏从不进入 Tuzo AST（生成 C 里保持 passthrough，checker 用 curated 绑定），所以 TUIR 必须接收头文件自身定义的 object-like 宏表。来源：`Preprocessor::process_c_header_with_prelude` 导出预处理过程中头文件新增的 object-like 宏（编译器 prelude `cc -dM` 宏排除）→ `HeaderDeclarations.macros` → `Prepared/Analysis.header_macros` → `build_module_with_headers_and_macros`（`build_module_with_headers` 以空表委托）。
- **builder 只 lower 两种宏形状**：标识符别名（`stdout` → `__stdoutp`，`Alias`）与 `(*NAME())` / `*NAME()`（`errno` → `(*__error())`，`CallDeref`）。别名解析带 16 层上限防环；`CallDeref` 要求 `NAME` 是无参、返回**完整类型**指针的头文件函数，调用结果即 lvalue 地址。其余形状（`EOF`、`BUFSIZ` 等常量或任意表达式）在引用点报 `header macro ... has a form outside the TUIR C2d slice`，不静默丢弃、不猜常量值。
- **赋值**：`errno = 0` 与 `stdout = f` 都能作为赋值目标——VarRef 赋值路径在局部变量之后回退到头文件对象地址；`errno` 的地址就是 `__error()` 的返回值，load/store 通过它。
- **能力错误**：解引用或成员访问 opaque 指针报 `requires its layout, which is outside the TUIR C2d slice`；按值声明/使用报不完整类型错误；`TUIR → C` 后端对 opaque 的既有拒绝策略不变。
- **验收**：`crates/tuzoc/tests/tuir_cli.rs::c2d_external_objects_and_opaque_streams_match_clang_c`（`fputs`/`fprintf` 写 `stdout` + `fopen` 失败后读 `errno`；O0/O2 对比 clang C23 参照的 exit/stdout/stderr；TUIR 为 `0.4`、含 `opaque "__sFILE"`、`__stdoutp` 的外部对象类型是 `ptr<opaque>`、`__error` 为外部声明、宏名不泄漏为符号、roundtrip）；`c2d_opaque_and_macro_rejections_are_explicit`（按值 `FILE`、opaque 解引用、opaque 成员访问、`EOF` 宏常量四类显式拒绝）。

### 8.15 C2e 头文件 static 函数、属性分类与外部函数指针参数契约（已实现）

**状态：2026-11-16 实现。** C2e 收尾 C2：头文件 `static` 函数的名字可见性、头文件属性的分类边界，以及外部 C 声明的函数指针参数。头文件 `static` 函数体**不在**本切片编译（C5 才按引用 inline），TUIR 对引用它的代码给出具名能力错误。

- **static 函数识别**：头文件里的 `static` 函数（原型或定义，如 Darwin 的 `__DARWIN_OS_INLINE`）随头文件文本进入 TU，对 checker 是"已声明名字"——`header_index` 把它们并入传给 checker 的 header 名字集合（`feed_header_declarations`）。因此 C 后端可以直接调用头文件 `static inline` 函数（生成 C 仍包含头文件原文），不再误报 `call to undeclared function`。
- **TUIR 边界**：`static` 头文件函数单独登记（`header_static_functions`），**不再**进入外部函数原型表——旧行为会把 `static` 原型当外部符号 lower，违反 C 链接语义。C2e 期间引用它们时报
  `header static function \`X\` requires inline compilation, which is outside the TUIR C2 slice`，span 在引用点；未引用不发射、不阻塞。C5b 起改为按引用编译为 `internal` 定义（见 §8.24），仅原型无体的 static 报 `requires a definition`。
- **属性分类**：头文件函数原型与 `extern` 对象的 GNU `__attribute__((...))` 与 C23 `[[...]]` 属性进入声明模型，**惰性**分类——只有被引用时才检查，未引用的声明永不阻塞。归一化规则：取拼写的前导标识符并去掉首尾下划线（`__format__ (__printf__ , 1 , 2 )` → `format`）。
  - **可忽略**（诊断/优化提示，不改变 TUIR 语义）：`availability`、`deprecated`、`format`、`format_arg`、`always_inline`、`const`、`pure`、`malloc`、`unused`、`warn_unused_result`、`nonnull`、`sentinel`、`cold`、`hot`、`visibility`、`nothrow`、`used`、`artificial`、`flatten`、`no_instrument_function`、`no_sanitize`、`optnone`、`alloc_size`；C23：`deprecated`、`nodiscard`、`maybe_unused`、`fallthrough`、`unsequenced`、`reproducible`。
  - **`noreturn` 可忽略但记录理由**：没有 UB 的程序里调用根本不会返回，忽略该提示不改变定义行为；TUIR 不为它新增属性字段（避免在 C2 尾段升格式版本）。
  - **必须拒绝**（ABI/语义相关）：`vector_size`、`swiftcall`、`swiftasync`、`swift_context`、`swift_error`、`ms_abi`、`sysv_abi`、`aapcs`、`pcs`、`regparm`、`vectorcall`、`transparent_union`、`aligned`、`packed`、`section`、`mode`、`naked`、`interrupt`、`alias`、`ifunc`、`enable_if`（overload 选择）、`overloadable`、`asm`、`returns_twice`（寄存器假设无法忽略）→
    `header function \`X\` carries attribute \`<spelling>\`, which is outside the TUIR C2 slice`（引用点 span）。
  - **未识别拼写同样拒绝**：不静默丢弃、不猜语义。参数属性走同一分类器（`nonnull` 等可忽略；`pass_object_size`、`vector_size` 等拒绝）。
- **外部 C 声明接受函数指针参数**：verifier 的外部声明白名单加入 `Type::Function(_)`（LLVM 表示就是 `ptr`），函数指针形参/回调参数因此可以精确建模（`pthread_create` 的 `void *(*)(void *)`）。函数地址、间接调用的既有能力不变；本节验收仅覆盖非 variadic 函数指针，variadic 函数指针由 C4c 单独限定。
- **验收**：`c2e_header_static_and_attributes`（合成头文件：`static inline` 在 C 后端可运行并与 clang 参照一致；TUIR 显式拒绝且无 `.tuir`；`__noreturn__`/`__format__` 函数 TUIR 可用；`vector_size` 与未知属性显式拒绝）；`c2e_extern_function_pointer_parameters`（`int use_cb(void *(*)(void *), void *)` 的 O0/O2 clang 差分、extern 声明含 `func(...)` 参数、roundtrip）。

### 8.16 C3a 头文件聚合布局导入与定长数组字段契约（已实现）

**状态：2026-11-16 实现。** C3a 打开 C3 的第一刀：把头文件里**完整、可布局**的 struct 定义惰性导入 TUIR，新增 `Type::Array` 表达固定长度数组字段，并打通 p4（`struct stat st; stat("/", &st); st.st_size`）。本切片只做“按值局部聚合 + 字段访问”，按值传参/返回（C4）、局部/全局数组与退化下标（C3b）、聚合初始化器与全局数据对象（C3c）不在其中。

- **头文件聚合导入**：解析后的头文件 AST 里 `struct` 的完整定义（非 union、非位域、字段形式可建模）并入 builder 的结构体表，仍是**引用才解析**（`struct_type_id` 惰性 intern）。主 TU 的同名定义优先，头文件定义不覆盖它；未建模的头部 tag 保持 C2d 规则。
- **指针目标的身份不变**：
  - 头文件 tag 有可建模完整定义时，`struct stat *` / `struct stat` 都用真实 `Type::Struct`；
  - 头文件只有前向声明（`struct __sFILEX`）或定义不可建模（union、位域、字段属性、匿名聚合字段、函数指针**数组**字段、柔性/符号长度数组等）时，指针目标仍降为 `Type::Opaque`（按值使用报具名能力错误）。可建模性在导入时按字段形状**预判**，不等到引用时才失败，因此不会因头文件恰好给了完整定义就把指针变成硬错误。注：本段最初把“函数指针字段”整体视为不可建模（`__sFILE` 因此保持 opaque），该限制已由 §8.18 解除——函数指针字段现按布局导入，`__sFILE` 是真实 struct。
- **`Type::Array { element, length }`（`tuir 0.5`）**：文本 `array<N, %tM>`，`N ≥ 1`；element 必须引用更早条目，且为完整值类型（标量、指针、struct 或嵌套 array），`void`/`opaque`/裸函数类型/Block 作为元素被 verifier 拒绝。
  - **C3a 合法位置只有 struct 字段**。局部/全局/参数位置的数组仍是显式 `array types are outside the TUIR slice`（C3b 才开放数组对象、退化与下标）；字段数组本身不参与取值运算，只能作为布局的一部分（`field.address` 计算的偏移由后端按 `[N x T]` 处理）。
  - 数组长度必须是**字面常量**：`array_size <= 0`（柔性数组、VLA）与符号长度（宏/枚举常量）分别报具名错误，不猜值。
  - LLVM 映射 `[N x T]`（struct 布局交给 LLVM 的目标 data layout）；TUIR→C 后端显式拒绝数组类型。
- **GNU asm 标签边界**：头文件声明的 `__asm("...")` 符号改名仍不进入 TUIR 模型（C5 的 capability 清单）。未改名的符号名若在实际链接中不存在，会在链接期显式失败，不会静默调用错误符号。
- **验收**：
  - `c3a_header_stat_layout_matches_clang`：p4 程序在 TUIR/LLVM O0/O2 与 clang C23 参照一致（exit/stdout/stderr）；`-emit-tuir` 为 `tuir 0.5`、含 `struct "stat"` 的 18 个字段、`"st_qspare": %tN` 且 `%tN = array<2, ...>`、`stat` 的 extern 声明带 `ptr<struct "stat">` 参数；roundtrip 与 verifier 通过；按 TUIR 类型表计算的 `sizeof(struct stat)`、`offsetof(st_size)`、`offsetof(st_qspare)`、`sizeof(struct timespec)` 与 clang 运行输出逐一相等。
  - `c3a_header_aggregate_rejections_are_explicit`：union 字段、位域字段、柔性数组字段、符号长度数组字段的头部聚合按值引用时各自报具名错误且不产出 `.tuir`；头部前向声明 tag 的指针仍降为 opaque。

### 8.17 C3b 局部数组对象、数组退化与数组形参契约（已实现）

**状态：2026-11-16 实现，2026-11-30 扩展定长数组指针。** C3b 把 `Type::Array` 从“仅字段布局”扩展为**局部对象 + 退化 + 下标**：`int a[3]; a[i] = …; fill(a);` 以及 `s.a[i]`（C3a 已导入的数组字段）在同一模型下工作。数组对象可为局部、全局或静态局部（全局数据与初始化器属 C3c）。数组初始化器仍按 C3c 能力处理；具名定长数组支持布局查询。指向定长数组的对象指针（如 `int (*p)[3]`）可存储、赋值、作为形参，并用于解引用后的数组下标、`sizeof *p`、`_Alignof(int (*)[3])`；数组指针差值与关系比较仍不在本切片内。局部 VLA 的支持范围见下文。不完整数组 pointee 仍拒绝。

- **合法位置**：`Type::Array { element, length }` 可作为 struct 字段（C3a）、局部/全局对象类型以及指针 pointee；`alloca` 的元素类型允许 `Array`。**函数签名中不出现数组值类型**：C 的形参调整规则（`int a[3]` / `int a[]` → `int *`）在 builder 解析签名时完成，定义体使用调整后的指针形参；显式指向定长数组的形参（`int (*p)[3]`）保留为 `ptr<array<3, int>>`；数组返回值在 C 中非法，保持拒绝。
- **新增指令 `array.decay`（`tuir 0.6`）**：文本 `%v = array.decay %addr`。
  - 操作数类型必须是 `ptr<array<N, T>>`（来自局部数组 `alloca` 或数组字段 `field.address`）；结果类型是 `ptr<T>`，必须已在类型表中 intern。verifier 两者都检查。
  - 语义是 C 的数组到首元素指针转换（不是 `ptr.cast`）：LLVM 降为 `getelementptr inbounds [N x T], ptr %addr, i64 0, i64 0`；TUIR→C 后端显式拒绝。
  - 只由 builder 在 C 要求退化的位置插入：数组局部/数组字段在**取值上下文**（含下标基、实参、赋值右值、返回、指针比较）自动退化；`&array` 仍是 `ptr<array>`（C 的例外情形），`sizeof` 对具名定长数组保留完整数组类型，不发射操作数求值，使用现有 `size.of` 和目标布局计算总字节数。数组形参仍按调整后的指针类型查询。不完整数组仍不支持。
- **数组不可赋值、不可整体 load/store**：verifier 拒绝 `load` 结果为 `Array` 与 `store` 值为 `Array`；builder 对 `a = b` 报 `array values are not assignable in the TUIR C3b slice`。多维数组通过逐级退化实现（`a[1]` 先退化为 `ptr<[3 x i32]>` 再退化）。
- **维度顺序规范化**：解析器的数组后缀链是 C 维度顺序的逆序（`int m[2][3]` 的 AST 为 `{3, {2, int}}`，`from_cst_type` 还会丢弃数组面）；builder 的 `field_type_id` 按 C 顺序重建 `array<2, array<3, c_int>>`，`param_cst_type` 先从 CST 恢复数组面再执行形参调整。C3a 的多维 struct 字段与 C3b 的局部对象共用此规则；显式指向定长数组的形参（`int (*p)[3]`）保留为 `ptr<array>`。多维布局的正确性由 `sum(m[1], 3)` 这类跨行退化传参的 clang 差分保证，而不只是数组内自洽。
- **初始化器与存储期边界**：局部数组带初始化器（`int a[3] = {1,2,3};`、`char s[4] = "hi";`）属 C3c，报 `array initializers are outside the TUIR C3b slice`；`static` 局部数组与文件级全局数组属 C3c 全局数据，分别报具名错误。`array_size` 仍需正整数字面量（与 §8.16 相同）。
- **验收**：
  - `c3b_local_arrays_and_decay_match_clang`：局部 `int`/`char` 数组、数组字段下标（`s.a[i]`）、退化传参给 `int *`、`int a[][3]` 形调整、多维逐级下标与跨行退化（`sum(m[1], 3)`、`pick(m)`）；O0/O2 对 clang C23 参照一致（exit/stdout/stderr）；`-emit-tuir` 为 `tuir 0.6`、含 `array.decay`、数组局部 `alloca` 元素为 C 顺序的 `array<N, T>`、数组形参在签名中为 `ptr<T>` 且签名不含数组、C 后端显式拒绝；roundtrip 与 verifier 通过。
  - `c3b_array_rejections_are_explicit`：整数组赋值、未支持的变长类型及跳入 VLA 作用域各自报具名错误且不产出 `.tuir`。

**逆序下标**。普通指针、定长数组和受支持的 VLA 均允许 `i[a]`。TUIR 按源码顺序各构建一次操作数，再按退化后的指针类型选择基址；ISO C 不规定两侧的相对求值顺序。`sizeof` 类型推导沿任一侧保留 VLA 行类型，变长行操作数会求值，标量操作数不会求值。

**局部 VLA（`tuir 0.22`）**：LLVM 路径接受无初始化器的自动数组对象，支持多个运行时维度以及定长与变长维度混排（`int a[n][m]`、`int a[2][n][3]`）。声明处从外向内将每个运行时长度求值一次并保存为 `c_ulong`。连续分配保留定长内层的布局。数组退化、下标、行指针偏移与同形运行时行指针相减使用剩余维度的完整步长。`sizeof a` 使用捕获的各维长度；`sizeof` 的变长子数组操作数会求值，定长子数组操作数保持不求值。

- `%v = stack.save` 产生 `ptr<void>` 栈标记，`%v = alloca.array %tElement, <count>` 按目标对齐在当前位置分配连续元素并返回 `ptr<%tElement>`；`stack.restore <token>` 按后进先出恢复最近的栈标记。verifier 检查标记的定义、控制流汇合处的栈状态和返回前的清理。LLVM 发射动态 `alloca` 与 `llvm.stacksave.p0` / `llvm.stackrestore.p0`。使用这些指令才提升文本版本，TUIR→C 后端拒绝它们。
- 作用域退出、`break`、`continue`、`return` 和离开声明作用域的 `goto` 复用已有清理链。跳过声明进入作用域的 `goto` 或 `switch` 标签报错。
- 局部 VLA 整体取地址、Block 捕获、async 和使用 checked EH 运行时的翻译单元仍超出当前范围。包含运行时内层维度的 `sizeof` 类型名及显式多维变长行指针声明仍受各自的切片限制。
- 块作用域 VLA `typedef` 每次执行声明时，从外到内各求值一次运行时维度，保持定长维度；声明别名本身不分配数组。直接别名链、自动数组对象和 `sizeof` 复用捕获的形状，`_Alignof` 使用元素对齐。`goto` 和 `switch` 禁止跳过变长类型别名声明进入其作用域。`c3b_vla_typedef_matches_clang` 和 `c3b_multidimensional_vla_typedef_matches_clang` 在 `-O0` / `-O2` 对照默认 C 管线、TUIR→LLVM 和 Clang。
- `sizeof(T[n][m])` 在 LLVM 路径支持混合定长和运行时维度。运行时边界按 Clang 的选择从外层到内层各求值一次，捕获值与目标布局计算的定长部分相乘，不分配数组。`c3b_sizeof_vla_type_matches_clang` 在 `-O0` / `-O2` 对照默认 C 管线、TUIR→LLVM 和独立 Clang，覆盖自增、命名空间函数调用、较晚的边界修改前一维变量，以及未选中的条件分支。
- 普通函数定义中的数组形参会在进入函数体前求值最外层运行时长度，长度表达式可引用前面的形参，形参类型仍调整为指针。独立原型不触发求值。`c3b_array_parameter_bounds_match_clang` 在 `-O0` / `-O2` 对照默认 C 管线、TUIR→LLVM 和独立 Clang。LLVM 也支持运行时行宽的数组形参和显式行指针形参，行元素可含定长数组。
- `c3b_local_vla_matches_clang` 对照独立 Clang、默认 C 管线和 TUIR→LLVM 的 `-O0` / `-O2` 结果，并验证 0.22 文本读写、旧版本拒绝和缺失栈恢复的诊断。

- 自动局部数组可以用块作用域 VLA 别名作为元素类型。`Row a[2]`、`Row a[m]` 和 `typedef Row Matrix[2]` 等声明复用 `Row` 已捕获的内层长度，新运行时维度在各自声明处求值。分配按完整维度乘积计算，每层下标按剩余维度的大小缩放。`sizeof(Row[m])` 求值新的外层长度，`_Alignof(Row[m])` 只查询元素对齐。`c3b_vla_typedef_array_elements_match_clang` 覆盖定长和变长外层、嵌套别名、行指针、相邻行读写及尺寸查询。

**局部 VLA 指针（`tuir 0.23`）**：LLVM 路径支持自动局部声明 `T (*p)[n]`，其中 `T` 为受支持的完整元素类型，可以包含定长内层数组（例如 `int (*p)[n][3]` 或通过 `typedef int Row[3]; Row (*p)[n]` 声明）。声明处求值并保存可变行宽，定长内层维度在变量行元素类型中保留；后续指针重赋值不改变已捕获的行宽。行指针偏移按保存的完整行宽缩放，行下标或解引用取值时退化为行元素指针。`sizeof` 作用于变长行时求值操作数，并使用已捕获宽度乘完整行元素大小。

- builder 用合成的不透明 pointee 区分各声明，实际行偏移降为元素指针上的 `ptr.offset`。`tuir 0.23` 允许 `ptr.offset` 使用 `c_ulong` 索引，旧版本只接受 `i32`。LLVM GEP 使用实际索引类型。
- 跳过声明进入作用域的 `goto` 或 `switch` 标签报错。`c3b_variable_row_pointers_match_clang` 在 `-O0` / `-O2` 对照三条路径，并验证 0.23 文本往返和旧版本拒绝。
- LLVM 从变长行形参签名记录的元素类型查询目标 ABI 对齐，沿指针转换和行、列偏移传播到访存。若指针保存在入口块中只写一次且地址未逸出的局部槽里，后续基本块也可复用这一信息。直接访问 packed 成员时仍按实际基址和字段偏移计算对齐。
- LLVM 支持行元素类型一致且至少一侧为变长行的指针差值。同一数组内（含尾后一位）的字节差除以声明处保存的行字节数，结果是当前 LP64 目标的 `ptrdiff_t`（`c_long`）。`c3b_variable_row_difference_matches_clang` 对照正差、负差、零差、局部声明、typedef、形参和 `sizeof` 的未求值语义。

  - 指向数组的指针验收：局部/全局/struct 字段存储、typedef 数组别名、赋值、`p[i][j]`、`(*p)[i]`、`sizeof *p` 与 `_Alignof(int (*)[N])` 对 Clang C23 差分；两侧均为定长数组的指针差值仍不在本切片。
  - `c3b_sizeof_array_objects_matches_clang`：对局部、静态局部和全局定长数组及 `fgets(line, sizeof line, stdin)` 在 O0/O2 做 Clang 差分。

### 8.18 结构体函数指针字段（仅布局）契约（已实现）

**状态：2026-11-16 实现。** 用户点名不可遗漏的切片：`Type::Function`（C 函数指针）作为 struct 字段**仅参与布局**，按目标指针大小（LP64 下 8 字节、8 对齐）进入 `Type::Struct`，使 `z_stream` 的 `alloc_func`/`free_func`/`zalloc`/`zfree` 可按值建模。文本格式无需新增：类型表本就可写 `func(...) -> ...`，LLVM 后端将 `Type::Function` 降为 `ptr`；能力边界只在 builder 打开。顺序上先于任何后续 C3 子切片。

- **布局建模**：主 TU 与头文件导入都允许函数指针字段：`int (*fn)(void)`、typedef 链（`alloc_func`）以及 `(void)` 空参数表（C 6.7.6.3p10：`(void)` 是“无参数”，绝不保留 `void` 形参）。字段类型仍须引用更早类型（§8.16 规则不变）。
- **仅布局**：任何字段访问（读、写、取址、调用 `s.fn(...)`）在 builder 报 `function-pointer struct fields are layout-only: reading, writing or calling them is outside the TUIR slice`，不产出 `.tuir`。含函数指针字段的 struct 仍可局部声明并按字段读写其它标量，布局与 clang 一致。
- **函数指针数组**：`int (*fns[2])(void)` 在 AST 上把 `is_array` 与 `is_fn_ptr` 放在同一节点，`subtype` 记录函数返回类型。LLVM 路径将固定长度的文件作用域和局部数组表示为 `array<N, func<...>>`，支持初始化、从初始化列表推导长度以及通过下标选取函数指针调用。变长函数指针数组、函数指针数组形参和主 TU 的函数指针数组结构体字段仍有显式诊断。
- **头文件聚合**：`unmodelable_header_field` 不再以“函数指针”为由把聚合降级为 opaque；`struct __sFILE` 因此完整导入（20 字段，含 `_close`/`_read`/`_seek`/`_write`），`FILE *` 指向真实布局；`struct __sFILEX` 仍为 opaque（仅指针使用）。union、位域、柔性/符号长度数组、函数指针数组仍走 C2d identity-only 规则。
- **验收**：
  - `fnptr_struct_fields_layout_matches_clang`：头文件 `struct Ctx { int id; alloc_func alloc; free_func free_fn; int (*noargs)(void); long tail; }`；O0/O2 与 clang C23 参照一致（exit/stdout/stderr）；`-emit-tuir` 中三个字段均为 `Type::Function`（`(void)` 形参为空）、按 TUIR 类型表计算的 `sizeof`/`offsetof(id|alloc|tail)` 与 clang `sizeof`/`offsetof` 逐一相等；roundtrip 与 verifier 通过；C 后端显式拒绝。
  - `fnptr_struct_field_rejections_are_explicit` 与 `fnptr_array_rejections_are_explicit` 覆盖字段访问、数组字段、变长数组和形参的诊断。`fnptr_array_initializers_and_indirect_calls` 验证固定数组的 TUIR 表示与 `-O0`、`-O2` 下的执行行为。
  - C2d 更新：`c2d_external_objects_and_opaque_streams_match_clang_c` 断言 `__sFILE` 为真实 struct、`_close` 为 `Type::Function`、`__sFILEX` 仍为 opaque；`c2d_opaque_and_macro_rejections_are_explicit` 改用 `__sFILEX` 覆盖 opaque 路径，并加入函数指针字段访问的 layout-only 负例。

### 8.19 C3c 静态存储对象与初始化器契约（已实现）

**状态：2026-11-17 实现。** C3c 打开 C 静态存储数据：主 TU 文件作用域对象（定义、暂定定义、`extern` 声明、`static`）、静态局部对象与 `_Thread_local`；`GlobalItem` 扩展为可表达标量、浮点、聚合与重定位的初始化器树（`tuir 0.7`）。本切片不包含按值聚合 ABI（C4）、union/位域/柔性数组（C3d），也不放开 TUIR→C 后端。

- **全局对象**：文件作用域的 `AstDeclData::Variable` 进入 `module.globals`：
  - 定义（非 `extern`）→ `global @gN external|internal %tT "name" { ... }`；`static` 为 `internal`，其余为 `external`；`const` 不改变存储身份（写 `const` 对象在 C 中是 UB，本切片不建模只读性）。
  - 暂定定义 `int g;` → 零初始化定义；同名 `extern` 声明与定义合并；重复定义报具名错误。
  - 只有 `extern` 声明 → `extern @gN %tT "name"`，不发射定义。
  - 函数内的 `extern` 声明解析到同名外部对象（主 TU 或头文件）。
- **`_Thread_local`**：`GlobalSymbol.thread_local` / `ExternGlobal.thread_local`；文本在 linkage 后写 `thread_local`，LLVM 为 `thread_local global`。对 TLS 对象的 `global.address` 由 LLVM 后端发射 `llvm.threadlocal.address.p0` 内建（并声明该内建），绝不直接对 TLS 全局做 GEP。
- **初始化器树**：`GlobalItem` 新增 `F32(u32)` / `F64(u64)`（IEEE 位模式）与 `Aggregate(Vec<GlobalItem>)`；顶层 `init` 仍是对象自身的字段/元素列表，标量/指针/函数对象恰好 1 项，单元素 `[Zero]` 表示整体零初始化。`Aggregate` 递归匹配数组元素或 struct 字段，长度必须精确；该结构同时服务对象元数据（§O1）的既有字段列表，旧文本不变。
- **文本 0.7**：`thread_local`；`f32 1.5` / `f64 1.5`（最短十进制往返，禁止 NaN/Inf）；`f128 3fff0000000000000000000000001448`（binary128 原始位，从最高位到最低位恰好 32 个十六进制数字，用于 binary128 目标的 `c_longdouble`）；聚合用嵌套 `{ ... }`。reader 继续接受 0.1–0.6，0.6 及更早文本不得出现这些项。
- **文本 0.36**：`f80 3fff8000000000000001` 表示 x87 扩展精度原始位（恰好 20 个十六进制数字，不含对象填充），仅用于 x87 目标的 `c_longdouble`；旧版文本不接受该项。
- **静态初始化常量表达式**（全局对象与静态局部）：整数常量表达式（含枚举常量、字符/布尔、括号、cast、整数算术与移位）、浮点字面量与浮点常量算术、地址常量（字符串字面量、函数设计符/`&function`、全局对象名（数组自动退化）、`&global`）、指针目标的 `0`/`nullptr`。数值按目标 C kind 的宽度截断为位模式，verifier 做范围检查；非有限浮点与非常量表达式拒绝。
- **聚合初始化**：数组（含 `char s[4] = "hi"`、无长度 `char s[] = "hi"` / `int a[] = {...}` 推断、嵌套数组）、struct（含嵌套、designated `.field =` / `[i] =` / 链式），未提及成员按 C 6.7.9 零填充；C23 空 `{}` 接受为零填充；**花括号省略（brace elision）不实现**，聚合用标量初始化时报具名错误。
- **局部初始化器**：元素/字段逐项求值并 store，未提及成员运行时零填充（含函数指针字段写 null——这是初始化语义，不是 §8.18 禁止的字段访问）；局部字符串数组逐字节 store；局部无长度数组由初始化器推断长度。
- **静态局部对象**：`static` 局部（含数组/结构体/TLS）变为内部全局 `__tuzo.static.<fn>.<seq>.<name>`，只接受常量初始化器；声明处发射 `global.address`，加载/存储/数组退化/下标沿用全局路径。
- **明确拒绝**：静态存储的动态初始化、地址算术/字段地址重定位（`arr + 1`、`&s.f`、`&a[i]`）、花括号省略、非字面长度（VLA）初始化、`_Atomic`/`volatile` 对象初始化、头文件 `static` 对象（仍 C2d unsupported）。全部报带源码位置的具名能力错误，不产出 `.tuir`。
- **后端**：LLVM 支持本切片全部初始化器；TUIR→C 后端继续拒绝 symbol/extern 全局（冻结在已验收切片）。
- **验收**：
  - `c3c_static_globals_and_initializers_match_clang`：文件作用域定义/暂定定义/`static`/`extern`/`_Thread_local`、标量/浮点/字符串数组/指针/函数指针/struct（含 designated）初始化、`&global`、数组退化、static 局部与局部聚合/字符串数组初始化；O0/O2 对 clang C23 参照一致；`-emit-tuir` 为 `tuir 0.7`、TLS 标记、`array<...>`、`Aggregate`/`F64` 项；roundtrip 与 verifier 通过；C 后端显式拒绝。
  - `c3c_initializer_rejections_are_explicit`：动态静态初始化、地址算术、字段地址、brace elision、静态局部非常量初始化各自报具名错误且不产出 `.tuir`。
  - tuir 单元测试：0.7 文本往返（TLS/浮点/聚合）与 verifier 负例（整数宽度越界、聚合长度不符、浮点项配整数类型、重定位目标错误）。

### 8.20 C3d union / 位域 / packed-aligned / 柔性数组与完整聚合布局契约（已实现）

**状态：2026-11-17 实现（`tuir 0.8`）。** C3d 打通 C 聚合类型里此前被推迟的全部布局能力：union 成员访问、位域读写、`packed` / `aligned(N)` 修饰、柔性数组成员（FAM），以及嵌套/匿名 aggregate 的完整布局与成员提升。本切片仍不包含按值聚合 ABI（C4）与 aggregate 整体赋值（C5），也不放开 TUIR→C 后端。

- **schema（0.8）**：`Type::Struct` 增加 `is_union: bool`、`packed: bool`、`align: Option<u64>`（结构体级 `aligned`）。`StructField` 增加 `bit_width: Option<u64>`（位域，含具名与匿名）与 `align: Option<u64>`（字段级 `_Alignas`/`aligned(N)`）。字段名为空字符串表示**匿名成员**（匿名 struct/union 嵌套），其 `ty` 必须是聚合类型。FAM 建模为 `array<0, %elem>` 的**末字段**。文本：
  - `union "Name" { "f": %tN, ... }` 与 `struct "Name" { ... }` 对应；`packed ` 前缀写在 `union`/`struct` 之前；`align N` 修饰写在聚合名之后、`{` 之前（`struct "S" align 16 { ... }`）。
  - 字段修饰写在字段名之后：`"x": %tN bits 3`、`"x": %tN align 16`、`"x": %tN bits 3 align 1`。
  - `array<0, %tX>` 只允许作为聚合的**最后一个**字段；其他位置与字段之外的 `array<0>` 仍然非法。
  - reader 继续接受 0.1–0.7；0.7 及更早文本不得出现 union / packed / align / bits / `array<0>`。
- **布局引擎**：`tuir::layout` 提供单一 `aggregate_layout(module, tyid) -> Layout`（`size`、`align`、每个字段的 `offset` 与位域 `bit_offset/bit_width`），供 builder（`sizeof`/`offsetof`/FAM 校验）、verifier 与 LLVM 后端共用；任何消费方都不得各自重算。`FieldLayout.offset` 对普通字段是字段起始字节，对位域是包含首位的字节；`bit_offset` 是首位在该字节内的序号（0–7）。
  - 跟随 clang LP64 arm64 语义：对齐向上取整；`packed` 聚合字段按 1 字节对齐、位域按位打包（分配单元 8 位）；非 packed 位域的分配单元是**声明类型大小**，跨单元时换到下一个对齐单元，零宽匿名位域使 struct 的后续字段前进到单元边界，自身不抬高聚合对齐，在 union 中也不贡献大小；非位域字段可以落在前一位域单元的尾部填充里；`align N` 同时抬高字段偏移、字段对齐与聚合对齐/大小；FAM 只贡献对齐与偏移，不贡献大小（空 FAM 使 struct 大小不含该槽，但保留对齐）。
  - union：所有成员偏移 0，大小 = `max(成员大小向上取整到聚合对齐)`，聚合对齐 = `max(成员对齐, 结构体 align)`。
  - 位域只允许整数/`_Bool` 声明类型（含枚举）；宽度不得超过声明类型位宽，`_Bool` 宽度 ≤ 1，零宽位域必须匿名。FAM 必须是数组元素完整、`array<0>`、且为最后字段，不能出现在 union 中。
- **指令**：新增 `BitfieldLoad { address, ty (声明类型), bit_offset, bit_width, signed }` 与 `BitfieldStore { address, value, ty, bit_offset, bit_width }`。`address` 指向包含该位域**第一个位**的字节（由 `field.address` 加上布局偏移得到），`bit_offset` 是该位在该字节内的序号（0–7，与声明类型宽度无关）；`ty` 仍记录声明类型，`bit_width` 决定实际读写范围，可跨越多个字节乃至分配单元。读写以字节级 `i8` 访问 + 移位/掩码实现，绝不假设分配单元对齐；有符号读取做符号扩展。位域不可取地址（`&s.f` 仍是拒绝的能力错误），因此不引入位域指针。
- **成员访问**：`field.address` 用于 union 成员与普通字段一致（同一基址，偏移 0 或布局偏移）；匿名成员的字段经提升名直接查找（`s.promoted` → 逐层 `field.address` 到实际成员）；匿名成员本身不可命名访问。FAM 成员可下标/退化（`s.arr[i]`、`s.arr`），但其大小在运行期未知——`sizeof(s.arr)` 只报告 0 并以具名能力错误拒绝，`array.decay` 对 FAM 语义保持现状。
- **聚合初始化**：局部初始化器支持 union（位置式默认首成员，可指定其他成员，其余字节运行时零填充）、位域成员赋值/初始化（`BitfieldStore`）、匿名成员经提升名初始化（designated 与位置式）、FAM 只能初始化零个元素（`{}`/省略；本切片不支持静态 FAM 非空初始化）。静态 union 支持显式选择成员（见下文 0.21）；静态 `constexpr` 与普通静态具名位域均可初始化，普通静态初始化按目标整数类型执行 C 隐式转换及位宽截断；全局/静态聚合初始化器按布局引擎补齐内部与尾部填充。
- **LLVM 后端**：聚合 LLVM 类型由布局引擎生成自定义骨架，而不是逐字段直译——非 packed 普通 struct 仍用 `{ ... }` 直译（保持既有 IR 稳定），但一旦出现位域、`packed`、字段/结构体 `align`、FAM 或匿名成员，就发射带显式填充（i8 数组）、位域字节组、`<{ ... }>` packed 标记的自定义类型；union 发射为「首成员类型 + 尾部 i8 填充」的结构体。所有自定义聚合用**字节偏移 GEP**（`i8` 基址 + 常量偏移，再 `bitcast` 到字段指针类型）取址，避免 LLVM 结构体索引对显式填充敏感。`alloca`/全局/`load`/`store` 在推断出的保证对齐低于自然对齐时发射 `align N`（packed 成员、FAM 尾槽等）；`align.of` 查询走布局引擎。全局初始化器按布局补齐填充字节，FAM 槽不写入。
- **明确拒绝**（具名能力错误，不产出 `.tuir`）：位域取地址、普通静态位域的非常量初始化、静态 FAM 非空初始化、`_Atomic`/`volatile` 聚合、非字面长度的聚合（VLA struct 成员）、`sizeof`/`_Alignof` 作用于不完整类型、位域声明类型非整数、越界位宽、FAM 非末字段或位于 union、匿名成员 `ty` 非聚合、结构体自包含（非经指针直接包含自身）。
- **验收**：
  - `c3d_aggregates_match_clang_layout_and_output`：union（标量/指针/嵌套 struct/数组成员）、位域（有符号/无符号/`_Bool`、跨分配单元、零宽、匿名位域、混合声明类型、packed 位域）、`struct __attribute__((packed))`、结构体与字段 `aligned(N)`、FAM（偏移/对齐）、匿名 struct 及其成员提升；`sizeof`/`_Alignof`/`offsetof` 由同一 clang C23 参照程序与 `tuir::layout` 逐项对照，O0/O2 运行结果一致；`-emit-tuir` 为 `tuir 0.8`、含 `union`/`packed`/`bits`/`array<0>` 形式；roundtrip 与 verifier 通过；C 后端显式拒绝。
  - `c3d_static_bitfields_match_clang` 在 `-O0` 和 `-O2` 下与独立 Clang C23 程序对照成员读值和对象字节，覆盖文件作用域、静态局部、跨字节位域和 union 首成员及指定非首成员。
  - `c3d_layout_rejections_are_explicit`：位域取址、用函数调用初始化普通静态整数或 `_Bool` 位域、静态 FAM 非空初始化、越界位宽、FAM 非末字段或位于 union、匿名非聚合成员各自报具名错误且不产出 `.tuir`。
  - `c3d_header_aggregates_are_modeled`：头文件中的 union、位域、FAM 与嵌套聚合被完整建模（`tuir 0.8`），运行结果与 clang C23 在 O0/O2 一致。
  - tuir 单元测试：0.8 文本往返（union/packed/align/bits/FAM）与 verifier 负例（`array<0>` 位置、位宽越界、FAM 非末字段、union 内 FAM、匿名字段类型非聚合、align 非 2 的幂）；布局引擎单元测试对照固定 clang 测量表。

**静态初始化器扩展（`tuir 0.21`）**：`union <field-index> { <global-item> }` 在顶层作为唯一初始化项，或作为嵌套 union 的单个子对象值。索引从 0 开始，对应完整布局字段序列；verifier 校验实际成员及其初始化值。旧文本的单项 union 初始化仍指首成员，`zero` 仍可表示全零。LLVM 可为含显式选择成员的全局对象发射布局等价的 packed 存储，按共享布局保留对象大小、字段偏移、符号重定位及对齐，运行时访问继续使用原类型。静态位域项使用 `i32` / `i64`，LLVM 按位域偏移及宽度合并其低位。

### 8.21 C4 能力补齐：控制流/表达式（C4a 已冻结）、按值聚合 ABI（C4b）、variadic 与 va_list（C4c）

**状态：2026-11-17 冻结并实现 C4a；C4b 依 §8.22 冻结并已实现、验收通过（2026-11-18）；C4c 依 §8.23 冻结并已实现、验收通过（2026-11-18）。** C4 不放开 TUIR→C 后端，仍只面向 LLVM。

- **总原则**：C4a 不新增类型、指令或终结符，文本格式保持 `tuir 0.8`；所有新能力都降为既有 `Block` + `Branch`/`Jump` 与既有指令。C4b/C4c 若确需新记录，必须各自升文本版本并同步 reader/printer/verifier。

- **C4a — switch / goto / label**：
  - `switch` 控制表达式按 C 6.8.4.2p5 做整数提升；非整数控制表达式是具名错误。`case` 值必须是整数常量表达式，按提升后的控制类型转换后比较；重复 case 值、重复 `default` 报具名错误。
  - case/default 标签按**源码顺序**各建一个块（多值标签 `case 1, 2, 3:` 的每个标签各占一个空块，语义等价）；dispatch 在 switch 入口块用相等比较链（每个比较一个中间块）跳到对应标签块，未匹配跳 `default` 块，没有 default 跳 switch 结束块。fallthrough 就是相邻标签块之间的自然 `Jump`；`break` 跳结束块。
  - `break` 目标为最内层 loop 或 switch；`continue` 只指向最内层 loop，switch 不拦截 `continue`。二者分别用独立的控制目标栈记录，不再假定 loop 是唯一目标。
  - label 为**函数作用域**；label 块按需创建，前向 `goto` 先建块，后向 `goto` 直接复用。重复定义、未定义（函数构建结束时仍有悬空 goto）、`goto` 到函数外均报具名错误。
  - 局部对象仍是 `alloca` + load/store，但 alloca **统一提升到 entry 块**（C 的自动存储属于函数栈帧）：`goto`/`case` 可以直接进入声明之后才执行的块，只有 entry 提升才能让槽地址支配所有使用；表达式临时值只在同一条语句内使用，因此 goto 不引入其他 SSA 支配问题。提升后同步重建每条指令在值表里的 block/index。
  - 终止语句之后的代码（例如 `return` 后的 `case` 标签或含 label 的循环）在为该位置新建的 `dead` 块里继续构建，保证 label/case 仍被定义且块有终结符。因此 verifier 的支配检查只在**可达块**上要求支配：不可达块的 use 不会执行，允许引用同函数内任意值（与 LLVM 对不可达块的处理一致）。
  - `switch`/`case`/`default`/`goto`/label 的块名分别为 `switch.dispatch`/`switch.case.N`/`switch.default`/`switch.end`、`label.<name>`（名称仅用于可读性，语义由终结符决定）。

- **C4a — 表达式补齐**：
  - `?:`：条件按 `to_bool`；两分支各自求值，结果用入口块里的 `alloca` 槽汇合（与 `&&`/`||` 相同的做法，禁止 phi），merge 块再 `load`。结果类型按 C 6.5.15：同类型；或整数/浮点常用算术转换；或一侧指针、另一侧空指针常量（结果取该指针类型）。结构体/数组/void/block 分支显式拒绝。
  - 逗号表达式：从左到右求值，仅最后一个值可见；中间值照常发射指令后丢弃。
  - `++`/`--`：操作数须为整数或指针 lvalue（含位域）。目标地址只求值一次，读-改-写；整数按提升后加/减 1 再转回 lvalue 类型，指针按元素大小步进（`void *` 拒绝），位域用 `BitfieldLoad`/`BitfieldStore` 读改写。后缀返回旧值（lvalue 类型），前缀返回存储后的新值。
  - 复合赋值（`+= -= *= /= %= &= |= ^= <<= >>=`）：目标只求值一次；整数按常用算术转换，做除零与移位宽度检查；浮点仅 `+ - * /`；指针仅 `+=`/`-=`（整数偏移）；位域支持读-改-写。结果类型为左值类型（写入转换后的值）。
  - 明确拒绝：switch 非整数控制、非整数 case、重复 case/default、无目标的 break/continue、重复或未定义 label、三元分支类型不兼容、对非 lvalue 使用复合赋值/自增自减。

- **C4a 验收**：
  - `c4a_control_flow_matches_clang`：switch（fallthrough、嵌套 switch、default、break、多值标签）、goto（前向/后向、跳出循环、循环内跳转）、do-while、逗号、`++/--`（int/char/`_Bool`/指针/位域、前后缀）、复合赋值（整数/浮点/指针/位域）、三元（整数/浮点/指针与空指针常量）；O0/O2 与 clang C23 参照程序差分一致（`case 1, 2:` 是 Tuzo 标签列表扩展，clang 不接受，其 oracle 是等价的堆叠标签 C 程序）；`-emit-tuir` 仍为 `tuir 0.8`，roundtrip 与 verifier 通过；C 后端显式拒绝。
  - `c4a_control_flow_rejections_are_explicit`：非整数 switch/case、重复 case/default、重复/未定义 label、无目标 break/continue、三元分支类型不兼容等各自报具名错误且不产出 `.tuir`。

- **C4b — 按值聚合 ABI**：契约见 §8.22（Darwin arm64 分类表、显式 coercion、builder 值语义与验收矩阵），已实现并通过验收。

- **C4c — variadic 定义与 `va_list`（已冻结、实现并通过验收）**。Darwin arm64 LLVM 路径支持 variadic 定义和直接调用、已验收的聚合 variadic 实参及 `va_start`/`va_arg`/`va_copy`/`va_end`；Linux AArch64 LLVM 路径支持标量/指针 `va_arg` 与带原型的 variadic 函数指针间接调用，并保留聚合变参的显式拒绝。具体 schema、验证约束与验收见 §8.23。

### 8.22 C4b 按值聚合 ABI 契约（Darwin arm64 / Linux AArch64 已验证子集）

**状态：2026-11-17 冻结；2026-11-18 实现并通过验收。** 文本格式保持 `tuir 0.8`：不新增类型、指令或终结符。聚合值用既有 `Load`/`Store` 承载，ABI 分类由后端从 target 与布局推导，不在 TUIR 记录中冗余标记。TUIR→C 后端继续拒绝。

- **Schema 与表示**
  - `FunctionType.params` 与 `result` 允许 `Type::Struct`（struct 与 union）。聚合操作数是 first-class value：`load` 结构体指针产生聚合值，`store` 聚合值写入对象；`Call`/`CallIndirect` 的实参与结果、`Return` 的操作数都可以是聚合值。`Load` 的 verifier 规则不变（仍禁止数组，聚合本就允许）。
  - 按值聚合遵守 C 6.7.6.3 的值语义：调用方复制，被调方获得独立参数对象。builder 把每个聚合形参物化为 entry 块 `alloca` 槽（存入参值），参数名解析到该槽，因此可寻址、可赋值、可按字段访问；标量形参维持现状。
  - 头文件 extern 原型（`domain = "c"`）允许聚合参数与结果；verifier 的外部声明规则放行聚合。聚合 variadic 声明可带聚合**固定**参数；聚合 **variadic 实参**留给 C4c。
  - 数组不参与按值：数组形参仍按 C 6.7.6.3p7 调整为指针（§8.17）；聚合内的数组只参与布局与 ABI 分类。

- **ABI 推导（唯一来源）**
  - Darwin arm64（`arm64-apple-darwin*` / `aarch64-apple-darwin*`）与 Linux AArch64 GNU（`aarch64-unknown-linux-gnu` / `aarch64-linux-gnu`）使用各自的 target-aware layout（分别为 `DataModel::AARCH64` / `DataModel::AARCH64_LINUX`）。Linux 的原生互操作探针覆盖标量 quad、complex quad 与固定的两成员 quad HFA；该验证不外推到其他聚合形状。其它目标出现按值聚合签名时报具名错误，不做近似。
  - 分类是 `(target, FunctionType, module types)` 的纯函数，定义、声明、直接调用、间接调用共用同一份实现；调用点不得另行推导。
  - **HFA 判定**：递归分类嵌套聚合与数组，Darwin 的基类型为 `CFloat` 或 `CDouble`（Darwin `long double` 使用 double 表示）；GNU AArch64 的已验收范围另包含 `CLongDouble` 的双成员 quad HFA（LLVM 类型为 `[2 x fp128]`）。GNU AArch64 未被探针覆盖的 quad-HFA 形状不纳入当前能力承诺，不从该探针外推通用范围。对每个已支持基类型，有效成员数按对应 ABI 规则检查；struct 的成员数求和，数组按元素数相乘；union 要求每个非空候选成员都是同基类型的 HFA，成员数取候选成员的最大值，不累加重叠字段。最终要求 `size == 有效成员数 × 基类型大小`。零宽匿名位域不贡献 HFA 成员；非零宽整数位域、FAM、不完整成员或基类型不一致使分类失败。Darwin HFA 的有效成员数为 1–4；GNU AArch64 当前只承诺已验收的双成员 quad 形状。
  - **分类表**（参数与结果同表，除 HFA 结果外）：
    | 分类 | 参数 lowering | 结果 lowering |
    | --- | --- | --- |
    | HFA（1–4 float / 1–4 double） | `[N x float]` / `[N x double]` | 原 `%tN` |
    | 非 HFA，1 ≤ size ≤ 8 | `i64`（clang 对参数统一扩宽，与 size 无关） | 恰好 `size × 8` 位整数（`i8`/`i16`/`i24`/`i32`/`i40`/`i48`/`i56`/`i64`） |
    | 非 HFA，9 ≤ size ≤ 16，对齐 < 16 | `[2 x i64]` | 同参数 |
    | 非 HFA，size = 16 且对齐 ≥ 16 | `i128` | 同参数 |
    | 非 HFA，size > 16 | `ptr`（调用方复制） | `sret(%tN) align A` 隐藏首参 + `void` 返回 |
  - size 0（GNU 空结构）与不完整类型按值显式拒绝。参数与结果的小整数分类不对称由 clang `--target=arm64-apple-macos -O0` 实测确定：`struct { char a[3]; }` 的参数为 `i64`、结果为 `i24`。

- **调用 / 返回 lowering**（与 clang Darwin arm64 C23 的 ABI 兼容，暂存容量遵守下述统一规则）
  - 直接聚合实参：将聚合值存入对象槽，按下述容量规则复制到分类暂存槽，再 `load` 分类类型后传入（HFA 同样使用容量充足的槽再 `load [N x …]`）。
  - 间接聚合实参（size > 16）：`alloca` + `store` 得到独立副本，传其指针；被调方可以修改该副本。
  - 直接聚合结果：调用后用临时槽 `store` 分类值并 `load %tN`；sret 结果：调用方 `alloca %tN, align A` 作为隐藏首参，调用后 `load %tN`。
  - 函数入口：直接分类入参先 `store` 到满足容量规则的分类暂存槽，再只复制对象的 `size` 字节到 `alloca %tN, align A`，最后 `load %tN` 作为 TUIR 形参值；间接入参从调用方副本读取聚合值。
  - `return`：直接 → 临时槽 `store` + `load` 分类类型后 `ret`；HFA → `ret %tN`；sret → `store` 到 sret 指针后 `ret void`。
  - 分类暂存槽必须覆盖 `max(聚合大小, 分类类型大小)` 字节，并满足所声明的访问对齐。9–15 字节非 HFA 转为 `[2 x i64]` 时使用完整 16 字节槽，先清零，再只复制对象的 `size` 字节；反向转换也只复制 `size` 字节到对象槽。禁止从较小的 `%tN` 槽直接读取或向其写入 16 字节。其它直接分类也遵守同一容量规则。对象侧访问使用实际保证的对齐，分类槽可按分类类型自然对齐分配；`sret` 带 `align A` 属性。

- **明确拒绝**
  - 非 arm64 目标的按值聚合签名。
  - 聚合 variadic 实参（C4c）、block 签名或捕获中的聚合（Block ABI 未冻结）。
  - 含 FAM 的聚合、空聚合、不完整/opaque 聚合按值。
  - 聚合用于 `?:`、条件、逻辑、比较、算术或 `switch`（沿用 §8.21 类型规则），以及聚合 cast。

- **验收**
  - `c4b_aggregate_by_value_matches_clang`：覆盖普通 struct、嵌套聚合、union、HFA（float/double、嵌套与数组形态）、9–16 字节整数对、16 字节对齐、packed 与 >16 字节 sret；O0/O2 与 clang C23 参照程序差分一致；再用 `-emit-tuir` 的 LLVM 产物与 clang 编译的 `support.c` 双向链接（Tuzo 调用 C、C 调用 Tuzo）运行差分；`tuir 0.8` roundtrip 与 verifier 通过；C 后端显式拒绝。
  - `c4b_aggregate_rejections_are_explicit`：非 arm64、聚合 variadic 实参、block 聚合、FAM/空/不完整聚合按值等各自报具名错误且不产出 `.tuir`。

### 8.23 C4c variadic 定义与 va_list 契约（Darwin arm64 / Linux AArch64，已冻结）

**状态：2026-12-24 冻结并实现、验收通过。** `tuir 0.9` schema、LLVM lowering、Darwin arm64 variadic 定义与 `va_list` 指令、源级 `va_start`/`va_arg`/`va_copy`/`va_end` 接入、聚合 variadic 实参的调用方强制转换与聚合 `va_arg` 均已实现；后端与源级差分验收由独立手写 Clang C oracle 覆盖 Darwin arm64 的直接调用、固定参数寄存器耗尽溢出、HFA、small、pair、indirect、packed 与 16 字节对齐聚合，O0/O2 通过。Linux AArch64 另支持 IEEE binary128 `long double`、标量/指针 `va_arg`、独立 GP/FP 游标、寄存器保存区与栈溢出区，以及带原型的 variadic 函数地址和间接调用；这些 Linux 路径已在原生 Ubuntu AArch64 上与 Clang 双向链接并运行验证。Linux AArch64 也支持聚合变参实参与聚合 `va_arg`：小型直接参数、HFA、间接大聚合，以及 GP/FP 寄存器不足后各自转入栈。仅支持 `arm64-apple-darwin*` / `aarch64-apple-darwin*` 与 `aarch64-unknown-linux-gnu` / `aarch64-linux-gnu` 的 LLVM 路径；不扩展 TUIR→C。目标和 ABI 必须在 module/backend-ready 检查中显式确认，不允许在其它目标上近似运行。

- **Schema 与文本格式**
  - 变参函数继续由 `FunctionType.variadic` 表示，固定参数列表不含省略号实参。variadic 定义的 entry 参数数必须与固定参数数严格相等；定义签名末尾必须为 `...`。外部声明沿用既有 `external "c"` 表示。
  - 新增 TUIR 指令 `VaStart { list: ValueId }`、`VaArg { list: ValueId, result: ValueId }`、`VaCopy { dst: ValueId, src: ValueId }`、`VaEnd { list: ValueId }`。`VaArg` 的类型由结果值决定；游标操作数是指向专用 `Type::VaList` 的对象地址，不接受普通指针槽冒充。`VaStart` 仅允许出现在 variadic 函数定义中；固定参数身份和方言检查在前端完成，不是 IR 操作数。C 的动态游标生命周期不要求 TUIR 静态验证。`VaCopy` 产生独立游标状态；end 一侧不影响另一侧。
  - 加入 C4c 指令时提升文本版本至 `tuir 0.9`；reader/printer/verifier 同步更新。聚合 variadic 实参的调用方强制转换同属 C4c 语义，因此仅含「variadic 调用 + 聚合实参」的 module 也按 `0.9` 输出（不必先出现 `va_list`）。含 variadic `fn.address` 或 `call.indirect` 的 module 同样至少需要 `0.9`。旧版本继续按原有规则读写。
  - `va_list` 按头文件 typedef/target 类型环境导入，不将其误判成普通 `void *`。Darwin arm64 的 SDK 探针显示其对象大小/对齐为 8/8；GNU AArch64 的 AAPCS64 `va_list` 对象大小/对齐为 32/8。该事实由 target-aware 类型/布局模型提供。TUIR 指令以对象地址操作，不暴露寄存器保存区指针、偏移或溢出区字段。

- **调用与默认实参提升**
  - variadic 直接调用与带原型的间接调用共用签名规则：实参数不少于固定参数数，固定参数逐项匹配签名；省略号实参先执行 C 默认实参提升（整数提升、`float` 转 `double`、数组/函数退化），再按提升后类型验证和发射。间接调用从 callee 的完整 `FunctionType` 取得签名，LLVM 发射显式 variadic 调用签名。
  - variadic 实参允许 C4b 已支持且满足本节取参约束的完整 struct/union 值。Darwin arm64 的匿名参数分类必须独立于 §8.22 固定参数分类：普通非 HFA 聚合、HFA、packed/显式对齐聚合及超过一个机器字的聚合，可能分别按整数寄存器单元、浮点寄存器单元、对齐后的多个单元或溢出区传递。调用方与 `va_arg` 必须使用同一套 Darwin variadic ABI 分类，遵守 C ABI 的寄存器保存区/栈溢出区和对齐规则；不得直接复用固定参数的扩宽/间接参数约定，也不得将 aggregate vararg 静默降为指针。现实实现把匿名参数强制转换为对应的 LLVM 类值：HFA→`[N x float|double]`、≤8 字节非 HFA→`i64`、9–16 字节非 HFA 且对齐 <16→`[2 x i64]`、16 字节对齐聚合→`i128`、更大的非 HFA→指向私有副本的 `ptr`；除 indirect 外均经按类大小的暂存槽零初始化后存入实参，避免尾部脏字节。数组和函数表达式按 C 规则退化后参与实参提升。任何未被独立 Clang oracle 覆盖的聚合形状都保持显式拒绝。
  - 不支持把 block 当作 variadic callee；block variadic 签名仍为具名拒绝。Darwin arm64 与 GNU AArch64 之外的 variadic 定义、间接调用和 `va_*` 操作均在生成 LLVM 前报 target capability 错误。既有非聚合 variadic 外部声明/调用仅沿用当前已验收 target 行为，不因 C4c 扩张其承诺范围。

- **LLVM lowering 与语义边界**
  - `VaStart`/`VaCopy`/`VaEnd` 分别发射 `llvm.va_start`/`llvm.va_copy`/`llvm.va_end` intrinsic；Linux AArch64 的标量/指针 `VaArg` 使用 AAPCS64 的独立 GP/FP 游标、寄存器保存区和栈溢出区路径，Darwin arm64 标量 `VaArg` 继续由 LLVM intrinsic 处理。聚合 `VaArg` 不能用 LLVM `va_arg`（该指令在目标上携带聚合类型会崩溃），Darwin arm64 改为按 clang 的匿名参数遍历展开：加载游标、对 16 字节对齐聚合先用 `llvm.ptrmask` 对齐、按 `round_up(size, 8)`（indirect 为 8 字节指针槽）推进并回写、`llvm.memcpy` 拷贝到入口块分配的聚合槽、再按原聚合类型 load。Linux AArch64 按 ABI 分类选择 GP/FP 保存区或栈；HFA 的寄存器元素按 16 字节槽重组为连续对象，大聚合从单个指针槽间接读取。保留 list 的实际存储对象地址，不传递加载后的游标值；不得在 TUIR builder 中推算寄存器分配或栈偏移。
  - LLVM 负责按 ABI 处理固定参数占用、寄存器与溢出区游标、聚合分类以及对齐。TUIR verifier 检查类型/控制边界，不尝试证明所有 C 的动态游标生命周期路径。
  - `va_arg` 要求所请求类型是完整、可按值传递的对象类型，并匹配调用方经默认提升后的实际类型；不匹配遵从 C 未定义行为，不要求运行时检查。明确拒绝 void、不完整/opaque、数组、函数、block、含 FAM 的聚合以及不支持的 ABI 类型；Darwin arm64 和 Linux AArch64 均允许经各自 variadic ABI 分类器验证支持的 struct/union。C4b 的固定参数分类结果不能单独证明某聚合可用于 `va_arg`。`va_arg(ap, float)` 等因默认提升后类型不匹配仍属调用方 UB，不做隐式反向转换。
  - source-level `va_start`/`va_arg`/`va_copy`/`va_end` 必须由头文件 builtin/宏语义识别，不作为可链接外部 C 函数调用。`VaStart` 不携带 `last` 操作数：C23 允许省略 `va_start` 的第二个源级参数，旧方言的最后固定参数约束由前端在识别 builtin/macro 语义时检查并直接反映为合法性诊断，不编码成 TUIR operand。调用其后不再读取该参数的要求属于源程序语义约束；动态游标生命周期也不由 TUIR 静态证明。
  - 文本 verifier 对 variadic 定义、形参/签名一致、list 地址类型、`VaStart` 所在函数及 `VaArg` 结果类型合法性实施结构性检查；旧方言的最后固定参数约束由前端完成，不在 `VaStart` 中保留可验证的 `last` 身份。builder 转换固定实参并提升省略号实参；`Call` 和 `CallIndirect` 的 verifier 检查固定参数前缀与省略号实参的提升后类型。对动态游标生命周期误用遵循 C 约束/未定义行为，不伪造静态保证。文本 reader 对未知新指令按版本规则硬错误。

- **明确拒绝**
  - Darwin arm64 和 GNU AArch64 之外目标的 variadic 定义、间接调用与 `va_*` 操作。聚合 variadic 实参与聚合 `va_arg` 仍只支持 Darwin arm64。
  - variadic block；无完整 variadic 函数类型的间接调用；`VaStart` 在非 variadic 函数中；旧方言中不满足最后固定参数约束的源级 `va_start`；不支持/不完整 `va_arg` 类型。
  - C++ 风格/非 C calling convention 的 variadic 函数、variadic Tuzo method、将 `va_list` 当作普通函数指针/opaque pointer 别名调用。

- **验收**
  - 标量与溢出边界：`c4c_variadic_scalar_spill_matches_handwritten_clang`（`crates/tuzoc/tests/tuir_cli.rs`）覆盖 8 个整数 + 8 个双精度固定参数占满寄存器后，variadic 的 int/double/long 全部进入栈溢出区，并与同一序列手写 C reference 比较；`c4c_scalar_va_list_matches_handwritten_clang`（`crates/llvm_backend/tests/c4c_variadics.rs`）覆盖 int/double/指针 `va_arg` 与 `va_copy`。Tuzo 探针编译运行由 TUIR→LLVM 完成，不以生成 C 作为 oracle；O0/O2 对比 stdout/exit。
  - 聚合取参由 `c4c_aggregate_va_arg_matches_handwritten_clang`（`crates/llvm_backend/tests/c4c_variadics.rs`）覆盖：TUIR 文本模块对 int、S1（8B pair 前的小聚合）、S2/S3（pair/indirect）、F1/F1D（HFA）、packed P、align-16 A16 取参，并含 `va_copy` 后的独立读取；C harness 用同一序列手写 `va_arg` reference，O0/O2 比较输出，同时断言聚合不使用 `va_arg` 指令、发出 `llvm.memcpy`/`llvm.ptrmask`。
  - 源级双向验收：`c4c_source_aggregate_va_arg_matches_handwritten_clang`（Tuzo variadic 定义 ← C caller）与 `c4c_source_aggregate_vararg_calls_match_handwritten_clang`（Tuzo 调用 C variadic 函数，含 align-16 聚合）位于 `crates/tuzoc/tests/tuir_cli.rs`，均与手写 C 基线比较 stdout/exit，O0/O2 通过；LLVM IR 检查 `...` 签名、va intrinsic/agg 展开与聚合分类；`tuir 0.9` roundtrip/verifier 通过，含「仅聚合 variadic 调用」module 的 0.9 版本标记（文本单测）。
  - `c4c_variadic_rejections_are_explicit`：非 arm64、非 variadic 的 `va_start`、last 参数错误、block variadic、未知/不完整/数组/void/含 FAM 取参类型、无原型间接调用各自报具名错误且不产出 `.tuir`；TUIR→C 对 C4c 结构显式拒绝。`c4c_aggregate_va_arg_rejections_and_round_trip` 覆盖含 FAM 聚合的具名拒绝与非 arm64 目标拒绝。
  - `c4c_variadic_indirect_calls_link_with_clang` 覆盖独立 Clang C 与 Tuzo 的双向函数指针调用，以及整数、浮点默认提升和聚合实参（O0/O2）；Linux AArch64 的已验收间接调用子集覆盖标量默认提升。`c4c_indirect_variadic_call_supports_aarch64_apple_and_linux` 验证支持目标与非支持目标的 capability 边界。
  - C4c 完成后运行 `cargo test --workspace`、`./test_all.sh -j8`、`./tests/multi_tu/run_multi_tu.sh` 及受影响专项套件。

### 8.24 C5 能力边界契约（C5a 能力篱笆 / C5b header static inline / C5c `_Atomic` / C5d CoreFoundation）

**状态：2026-11-18 冻结；C5a、C5b 专项验收通过，复审缺口已于 2026-11-19 修复并补测。C5c、C5d 专项验收通过。** 只开放 LLVM 路径，TUIR→C 继续拒绝。C5a 不新增记录，文本保持 `tuir 0.9`；C5b 将已有的 internal 链接用于头文件函数定义，当前 printer 输出 `0.10`，旧文本读取回归见 C5b 复审；C5c 引入原子类型与原子指令，文本升 `0.11`；C5d 在 `0.11` 增加专用 `data @gN cfstring %tN [bytes...]` 记录，引用沿用 `global.address` 和既有全局地址重定位。实现顺序固定为 C5a → C5b → C5c → C5d，每个切片单独冻结验收，C6 在其后。

- **总原则：封闭白名单 + 绝不降级。**
  - TUIR 只接受能力清单内的构造。任何清单外构造必须在 builder 入口（`-emit-tuir`、`-pipeline tuir`，以及与 transpile 共用同一 `Pipeline` 分析的其它入口）以具名能力错误拒绝，且不产出 `.tuir`。**禁止把类型降级为近似类型继续发射**——已实测的反例：`_Complex double g` 降成 `double`、vector typedef `v4si g` 降成 `int`、变量 `aligned(32)` 降成自然对齐。近似发射比拒绝更危险：它让错误的 IR 通过 verifier。
  - 诊断沿用 `path:line:col: <message>` 前缀，`<message>` 必须含源码能力拼写本身（`_Complex`、`_Atomic`、`_BitInt`、`vector_size`、`__int128`、`typeof`、`_Generic`、`statement expression`、`asm`、`aligned`、`weak`、`__builtin_<name>`、`CFSTR`）。测试按该拼写断言，不匹配自由文本。由头文件声明引起的拒绝，消息同时给出声明点（`declared at <path>:<line>`）。
  - **主 TU 即时拒绝，头文件惰性拒绝**：主 TU 声明的清单外类型/属性即使从未使用也报错（作者代码必须可建模）；头文件中未被引用的清单外声明只登记名字、不报错（真实 SDK 头文件必须可导入），一旦被主 TU 以类型、字段、调用、取址或全局对象方式引用，就在使用点报具名错误。此规则是 C2–C4 惰性建模原则的延续，不是新例外。
  - 前端修复属于 C5a：`_Complex double g;` 的前导拼写目前被解析器**静默丢弃**（`-rewrite-tuzo` 也丢，所有后端受影响），`vector_size` 挂在 typedef 上时在 typedef 表中丢失，`_Atomic int`（限定符拼写）在自身方言里直接报 `expected '(' after '_Atomic'`。三者都必须先变成可表示的 AST 并由 TUIR 具名拒绝；C 路径保持原有拼写通过。`_Atomic` 的两种拼写都要能解析，C5c 才能同时接受、C5a 才能同时具名拒绝。

- **C5a — 能力清单**（“拒绝”= 具名能力错误且不产出 `.tuir`；“接受”= 只影响 C 声明/纯提示，不进入 TUIR）：
  | 能力 | C5 状态 | 说明 |
  | --- | --- | --- |
  | `_Complex` / 虚数字面量 | 拒绝 | 主 TU 声明与使用、头文件 typedef/字段一经使用；前导拼写丢声明的解析缺口一并修复 |
  | `_Atomic` / `_Atomic(T)` / `atomic_*` / `stdatomic.h` | C5a 拒绝，C5c 开放标量子集 | C5a 具名拒绝；C5c 只接受标量/指针的 seq_cst 子集 |
  | vector（`vector_size`/`ext_vector_type`/向量字面量/`__builtin_shufflevector`） | 拒绝 | 含 typedef/字段携带向量属性 |
  | `_BitInt(N)` | 拒绝 | 已在 `type_id_in` 拦下，消息改为具名 |
  | `__int128` / `unsigned __int128` | 拒绝 | C1 无 128 位整数 |
  | `_Float16` / `__fp16` / `__bf16` / `_Decimal32/64/128` | 拒绝 | 无表示 |
  | `typeof` / `typeof_unqual` | 拒绝（除非前端已折叠为建模类型） | AST 保留原始文本时 TUIR 无法解析 |
  | `_Generic` | 拒绝（除非已折叠为常量选择） | 未折叠的控制表达式不透明 |
  | statement expression `({ ... })` | LLVM 支持声明与表达式语句 | 使用最终表达式的值，保留块作用域；控制流以及 C 适配器仍拒绝 |
  | 函数定义上的 GNU `constructor` | hosted LLVM 支持默认优先级 | `tuir 0.30` 用 `constructor @fN` 记录启动函数，LLVM 通过 `llvm.global_ctors` 注册。优先级参数、声明传播及 `destructor` 仍拒绝 |
  | 内联汇编（`asm`/`__asm__`，含 `asm goto` 与扩展约束） | 拒绝 | 消息以 `asm` 开头，取代现有泛化“语句越界” |
  | `__builtin_*` | 白名单外拒绝 | 白名单：`__builtin_va_start/va_arg/va_copy/va_end`（C4c）、`__builtin_offsetof`（常量折叠）、`__builtin_unreachable()`（未被同名对象遮蔽的零参数独立语句仅在 TUIR 文本导出和 LLVM 路径支持；保留调用位置，终止当前基本块并由 LLVM 发射 `unreachable`，不插入 trap；在非 VLA `sizeof` 的未求值操作数中仅检查调用，不终止基本块）；直接调用 `__builtin_expect` 求值两个实参并按 `long` 转换，返回第一个转换值；用作 `sizeof` 操作数子表达式时，按整个操作数的静态结果类型计算大小（直接调用为 `long`，显式转换和逗号表达式遵循其 C 类型规则），检查其中的调用与转换诊断但不求值；预测提示暂不进入 IR；LLVM 路径的 `__builtin_clzll` 将单个实参转换为 `unsigned long long` 并返回 `int`，由 `tuir 0.36` 的 `clz64` 降低为 `llvm.ctlz.i64`。TUIR 指令在零输入时返回 64，源语言常量求值拒绝零，枚举初始化沿用 LLVM 路径的 C23 常量求值；其余按 `__builtin_<name>` 拒绝 |
  | `CFSTR` / `__builtin___CFStringMakeConstantString` | C5d 接受单个普通字符串字面量 | 非字面量提示使用 `CFStringCreateWithCString` |
  | VLA / 非字面数组长度 | 部分 | LLVM 支持多维自动 VLA，其他变长类型的范围见 C3b |
  | 变量级 `aligned(N)`/`_Alignas`、`section`、`weak`、`alias`、`ifunc`、`constructor`/`destructor`、`tls_model` | 发射该定义时拒绝 | 会改变布局或链接语义；仅被引用的外部声明旁路忽略 |
  | GNU 符号标签 `__asm("...")` | 被引用时拒绝（`asm label`） | C2e 记录的遗留项；未引用的别名声明保持忽略 |
  | 纯提示属性（`noreturn`/`format`/`unused`/`noinline`/`warn_unused_result` 等） | 接受 | C2e 既有语义：只进 C 声明，不泄漏到 TUIR |
  | block / ObjC / ARC / EH / async | 沿用各自具名拒绝 | 不属 C5 |

  复审修复（2026-11-19）：真实 C `.h` 的惰性拒绝已能用 header `SourceMap` 解析声明点，而上一版误用主 TU 映射（自定义 `.h` 的 `_Complex` typedef 报 `1:1`，SDK `<stdatomic.h>` 的 `atomic_int` 报 `:1915:1`）。`CapabilityDecl` 在登记时就把声明点解析成 `path:line:col`，诊断因此同时给出主 TU 使用点与真实头文件声明点。验收分别断言两处，且用真实 `.h` 与 `<stdatomic.h>`，不以内联 `.htu` 代替。

- **C5b — 头文件 `static` / `static inline` 按引用编译（已实现）**
  - 头文件 `static`/`static inline` 定义是 TU 私有的。主 TU 直接调用、取地址或作为回调传入时，builder 以**惰性可达闭包**把该函数体编译成按 C 名字命名的 TUIR `internal` 定义。未被引用的 static 函数体不编译，体内的 TUIR 能力检查随可达编译执行。
  - 文件作用域声明合并独立于可达性（2026-11-19 修复）。同一 TU 的同名重复定义即使签名相同也在头文件合并时诊断，合法重复声明仍按 C 合并。按 C 规则检查链接属性：主 TU 第一条声明决定链接，与头文件 `static`（内部链接）冲突的普通声明、主 TU 同名 `static` 重复定义都报错，消息给出两处声明位置。复审时这四种组合都曾被 tuzoc 接受，现由 `c5b_header_static_inline_matches_clang` 覆盖引用与未引用两种情况。
  - 只有原型没有体的头文件 `static` 函数无法按引用编译，引用时具名报错（`static function <name> requires a definition`）。体内的清单外能力在**首次可达编译**时具名拒绝，消息同时给出函数体位置与引用点；不得因“头文件来的”而豁免。
  - Schema 复用既有 `Function.linkage: Linkage` 及名称后的链接后缀 `function @fN "name" internal ...`。当前 printer 对 internal 定义选用 `0.10`。verifier 要求 internal 定义不得携带 external 信息。重名由现有 link-name 唯一性检查拒绝。internal 函数不进入跨 TU 符号表，TUIR→C 后端显式拒绝 internal 定义。
  - 文本兼容性（2026-11-19 修复）。`internal` 定义后缀早于 C5b 存在（`tuir 0.1` 的 Block thunk 已使用），因此 reader 在任何版本都接受该后缀，不再设 `0.10` 门槛；printer 仍对含 internal 定义的模块输出 `0.10`。旧 fixture 作为回归测试。

- **C5c — `_Atomic` 标量和 SDK 内存序（2026-12-11 扩展）**
  - **内存序扩展。** 默认 LLVM 支持 SDK 加载、存储、交换、fetch、强/弱 CAS 和 `atomic_flag` 的常量及运行时内存序。`relaxed` 对应 LLVM `monotonic`，`consume` 和 `acquire` 对应 `acquire`，其余对应 `release`、`acq_rel`、`seq_cst`。常量加载拒绝 release/acq_rel，常量存储拒绝 consume/acquire/acq_rel，CAS 失败序拒绝 release/acq_rel。遵循 Clang 的缺陷修正解释，失败序可强于成功序。运行时参数求值一次并分派到静态有序指令，非法运行时值使用 relaxed 默认分支。直接语言原子访问仍为 seq_cst。
  - **文本扩展。** `tuir 0.34` 增加 CAS 后缀 `order <success> <failure>` 和非 seq_cst 指针 add/sub。省略 CAS 后缀仍表示 seq_cst/seq_cst，旧文本保持可读。verifier 拒绝 release/acq_rel 失败序。指针 RMW 的初始读取和失败探测在非 seq_cst 下为 monotonic，成功 CAS 使用指定序。`tuir 0.33` 增加 `atomic.init.volatile`，初始化写使用普通 volatile 存储。原子字段地址沿用携带类型和源位置的字段地址操作。
  - **当前边界。** 支持静态和自动 volatile 原子对象、SDK `atomic_flag` 的初始化及操作、带类型的原子字段地址和参数间接访问。两种 fence、lock-free 查询、原子聚合及浮点类型仍具名拒绝。下文保留首验的 seq_cst 操作模型和当时的范围记录，上述扩展覆盖其中对应限制。
  - Darwin arm64 上已验证 TUIR 0.11、LLVM lowering、真实 `<stdatomic.h>` 的默认与显式 API、调用点宏绑定及具名拒绝用例。独立 Clang C 对照在 `-O0` 和 `-O2` 下运行原子操作并得到相同结果，跨 TU 的四线程计数均为 400000。工作区和 multi-TU 回归通过。全量脚本唯一非预期失败是自动发现的未跟踪 `tests/stats.tuzo` 在无 stdin 时返回 1。
  - **目标和类型。** 首验为 Darwin arm64 LP64，LLVM 对其余目标具名拒绝。`Type::Atomic(TypeId)` 文本为 `atomic<%tN>`。T 限 `_Bool`、已建模 C 字符/整数、枚举底层整数、普通对象指针和 `void *`。本目标下大小和自然对齐等于 T。`_Bool` 的 SSA 值为 bool，存储为 i8（0/1）。支持自动局部和本 TU 静态存储期对象（含函数内 `static`），以及不触发读取的 `sizeof`/`_Alignof`。原子按值签名、数组元素、聚合成员、TLS、外部原子对象声明、额外带 `const`/`volatile` 的原子对象、嵌套原子、原子聚合/浮点/复数/函数指针均具名拒绝。
  - **文本和操作数。** 出现原子类型或原子指令时 printer 选 `tuir 0.11`，reader 在更早版本拒绝这些记录。复用现有 operand 和 `origin` 语法。`addr` 为 `ptr<atomic<T>>`，`value` 和 `desired` 为 T，指针位移例外见表。

    | Rust variant | 文本 | 结果和语义 |
    | --- | --- | --- |
    | `AtomicInit` | `atomic.init addr, value` | 无结果。未共享对象的普通初始化写，调用方负责满足 C 初始化前提。 |
    | `AtomicLoad` | `%v = atomic.load addr` | 返回 T，seq_cst 读。 |
    | `AtomicStore` | `atomic.store addr, value` | 无结果，seq_cst 写。 |
    | `AtomicRmw` | `%v = atomic.rmw op addr, value` | 返回 T 的旧值。`xchg` 支持所有 T。字符/整数（除 bool）支持 `add/sub/and/or/xor`，加减按位宽回绕。bool 支持 `and/or/xor/xchg`。指针支持 `add/sub`，`value` 为 Darwin `ptrdiff_t` 对应的 `c_long` 有符号元素步长，pointee 须有已知非零大小。 |
    | `AtomicCmpXchg` | `%v = atomic.cmpxchg strong\|weak addr, expected, desired` | 返回 bool。`expected: ptr<T>` 指向普通可写对象，读取一次。成功时保持 `*expected`，失败时写回该次观察值。两种顺序均为 seq_cst。strong 和 weak 各尝试一次，weak 允许伪失败。 |

  - **存储和 verifier。** `atomic<T>` 只作对象存储类型。`alloca` 和 `GlobalSymbol.ty` 保留原子类型，静态 `GlobalItem` 按 T 校验和发射，零初始化使用 T 的零值。自动声明初始化和 `atomic_init` 使用 `atomic.init`，无初始化器的自动对象不补写零。禁止以 SSA 值传递原子对象。`ptr<atomic<T>>` 只能由局部槽位或全局对象取址产生，并且只能作原子指令的地址。拒绝普通 load/store、通用复制、地址保存/传参/返回和经指针转换或 `void *` 擦除绕过原子访问。Verifier 校验类型形状、地址来源与用途、操作矩阵、操作数和结果类型，无须证明对象生命周期。除普通初始化写 `atomic.init` 外，表中操作均使用系统作用域 seq_cst。TUIR→C 对原子类型与指令具名拒绝。
  - **源码 lvalue。** 两种 `_Atomic` 拼写及真实 `<stdatomic.h>` 解析出的受支持 typedef 共享前端语义。`_Atomic(int *)` 和 `int * _Atomic` 是原子指针，`_Atomic int *` 是指向原子对象的普通指针，其保存和传递超出本切片。读取发一次 load。赋值按 C 转换到 T 后发一次 store，并返回写入值。开放整数、bool 和完整对象指针的前后缀 `++/--`，以及整数和 bool 的 `+=/-=/&=/|=/^=/*=`（RHS 限整数）。首验拒绝 `/=/%=/<<=/>>=`，避免在失败的 CAS 候选上引入除零、非法移位等额外未定义行为。指针 `+=/-=` 在首验 Clang 21 C23 下拒绝。地址和 RHS 各求值一次。前缀和复合赋值返回写入值，后缀返回成功更新观察到的旧值。候选计算沿用 C 的整数提升、通常算术转换和赋回转换，bool 赋回时按非零归一。
  - **内建识别。** 开放 `atomic_init`、`atomic_load/store/exchange`、`atomic_fetch_add/sub/and/or/xor`、`atomic_compare_exchange_strong/weak`，除 init 外均开放 `_explicit`。标准拼写须在调用点解析为真实 `<stdatomic.h>` 提供的受支持宏。预处理与共享前端保留必要的宏来源和生效范围，按 C 规则处理 `#undef`、宏重定义和普通标识符绑定。支持对应 `__c11_atomic_*` 的 Clang 参数个数和顺序。除 init 外必须带内存序参数，CAS 分别校验成功与失败顺序。显式次序须为前端可证明等于 `memory_order_seq_cst` 的整数常量表达式（含 SDK `__ATOMIC_SEQ_CST`），不发射运行时代码。其他顺序、非常量、bool `fetch_add/sub`、`atomic_flag`、两种 fence、lock-free 查询和 GNU `__atomic_*` 具名拒绝。typedef 的底层类型取自头文件，未建模原子调用不得发射为 extern。
  - **LLVM lowering。** 对齐取目标布局。等价的更新使用 `atomicrmw`。用户的 weak CAS 发一次 `cmpxchg weak`。CAS 的 expected 只在失败边写回。乘法复合赋值、bool 减量等使用 seq_cst load 和 strong CAS 重试，失败用观察值重算。候选整数运算不得因 `nsw` 等标记在失败迭代产生 poison。指针 RMW 使用按元素计算的非 `inbounds` GEP 和原生指针 strong CAS 重试，步长仅缩放一次。指针 `++/--` 可复用这一更新路径。所有 `_Bool` 原子访问统一使用 i8 存储并与 SSA bool 显式转换。
  - **首验依据。** Apple Clang 21 在 Darwin arm64 上将 `_Atomic(_Bool)` 表示为 size/align 1 的 i8。weak CAS 使用单次 `cmpxchg weak`。整数 `*=` 和 bool `--` 需要原子读改写。指针 `fetch_add/sub` 按元素缩放，前后缀自增可编译，`+=/-=` 拒绝。`bool fetch_add/sub` 属本切片主动收窄的边界。

- **C5d — CoreFoundation C 子集与 `CFSTR`**
  - 真实 `<CoreFoundation/CFString.h>` 由既有头文件索引导入：`CFStringRef` 等按 C2d opaque 指针建模，`CFStringGetLength` 等按 C2a extern 声明建模；未使用的清单外声明惰性忽略，使用的未建模声明具名拒绝。
  - `CFSTR("...")` 与 `__builtin___CFStringMakeConstantString("...")` 等价内建：只接受单个字符串字面量（相邻拼接允许），变量字符串具名拒绝（给出 `CFStringCreateWithCString` 替代）。Darwin arm64 ABI 按 Apple Clang 21 探针实现：私有常量对象 `{ ptr isa, i32 flags, ptr cStr, i64 length }` 大小 32 字节、align 8，放入 `__DATA,__cfstring`，`isa` 重定位至 `__CFConstantStringClassReference`。纯 ASCII 且无内嵌 NUL 时，`flags = 1992`，载荷放入 `__TEXT,__cstring,cstring_literals`，长度按字节计算。其他有效 UTF-8 转为 UTF-16，`flags = 2000`，载荷放入 `__TEXT,__ustring`，长度按 UTF-16 码元计算。两种长度均不含追加的终止符；非法 UTF-8 具名拒绝。这些 section 仅用于 CFSTR。表达式结果类型为 `CFStringRef`（opaque 指针）。
  - 验收使用 TUIR→LLVM 产物与 clang 链接真实 CoreFoundation 框架（TUIR CLI 的单输入/无链接 flag 限制不改变）：同一程序分别由独立手写 Clang C 与 TUIR 路径构建，O0/O2 差分 `CFStringGetLength` 与 `CFStringHasPrefix`/`CFEqual` 至少两项的 stdout/exit；IR 断言 32 字节布局、1992、isa 重定位与 section；`tuir 0.11` roundtrip/verifier 通过。

- **验收**
  - `c5a_capability_fence_is_named`：表驱动的源/头文件探针，每项断言能力拼写出现且不产出 `.tuir`——`_Complex double g`（前导拼写不得再丢声明）、vector typedef 全局与局部、`_Atomic(int)` 对象、`_BitInt(40)`、`__int128`、`typeof`、`_Generic`、statement expression、`asm`、`__builtin_expect_with_probability`、变量 `aligned(32)`、`weak` 定义、头文件 complex typedef 的使用；同时断言“未被引用的头文件能力声明不报错”；前端单测断言前导 `_Complex` 进入 AST 且 `-rewrite-tuzo` 保留 `_Complex`。
  - `c5b_header_static_inline_matches_clang`：头文件含 static inline 调用链、未引用的 static inline（体内含越界构造也不报错）与仅声明的 static；O0/O2 与 clang C23 参照一致；`tuir 0.10`、internal 定义、roundtrip/verifier 通过；引用仅声明 static 与体内越界（同时给出两个位置）各自具名拒绝；C 后端显式拒绝。
  - **C5c 源码与 ABI。** `c5c_atomic_scalars_match_clang` 用独立手写 Clang C oracle 做 O0/O2 stdout/exit 差分。覆盖自动与静态初始化、直接及内建读写、全部开放的 RMW、前后缀结果、复合赋值、地址与 RHS 的单次求值、bool 的 i8 存储和指针的元素步长。CAS 用 strong 测相等时成功及 expected 保持，用不相等的值测 strong/weak 失败回写。比较相等时允许 weak 伪失败，LLVM 结构测试断言单次 `cmpxchg weak`、失败边回写和 seq_cst 两种顺序。另用独立手写 C pthread harness 调用 TUIR 导出的计数函数，4 个线程各自增 100000 次，join 后读取 400000。原子对象留在被测 TU 内。
  - **C5c SDK 与诊断。** 用真实 `<stdatomic.h>` 覆盖默认及显式顺序、typedef 底层类型以及直接 `__c11_atomic_*` 调用。验收 `#undef`、重定义和普通同名函数绑定，调用点前后的宏状态分别测试。对非 seq_cst、非常量、CAS 任一顺序不合格及清单外类型、对象位置和操作断言具名拒绝。
  - **C5c IR。** `0.11` 正例 roundtrip 与 verifier 通过，旧版本拒绝原子记录。直接构造反例验证普通 load/store、原子地址逃逸或擦除、非法 RMW 组合和 CAS `expected` 类型错误均被拒绝。LLVM IR 还须检查 `atomic.init` 为普通写、CAS 循环复用观察值以及指针步长只缩放一次。其他目标和 C 后端具名拒绝。
  - `c5d_corefoundation_constant_string_matches_clang`：真实 `CFString.h` + CFSTR 程序，O0/O2 与 Clang 参考 stdout/exit 差分，IR 断言见上；未使用声明惰性忽略。
  - 每个切片完成后运行 `cargo test --workspace`、`./test_all.sh -j8`、`./tests/multi_tu/run_multi_tu.sh` 及受影响专项套件。

### 8.25 默认 LLVM 管线兼容验收

2026-12-02 在 Darwin arm64 用当前 `tuzoc -c` 复测。以下六个程序均使用声明式 Foundation。旧报告中的 `NPObject_release` 未解析错误已消失。

| 用例 | 仍可复现的阻塞 | 验收契约 |
|---|---|---|
| `micrit_rogue` | `STDIN_FILENO`、展开缓冲区中的数组长度、`sizeof(_logMessage)` | 头文件常量与 SDK 一致；`sizeof` 保留 ivar 的完整数组类型，按目标布局求值且不读取 `self` 或字段 |
| `snake_game` | `STDIN_FILENO`、同一数组长度、`[_snake _bodyX][i]` | 无参括号式字段访问按接收者的静态类型和可见字段解析，生成字段地址，保留数组下标读写；已声明方法仍按方法解析 |
| `space_dodge` | `STDIN_FILENO`、同一数组长度 | 复用头文件宏展开和目标整数常量求值；合法定长界限按值构建数组，失败诊断指向原始声明或宏引用 |
| `flappy_bird` | 上述两个 C 头文件问题、短路右支的 `[_pipe gapY]` | 接收者类型与 CFG 位置无关；按已求值对象的类型解析实例槽位，右支仅在短路条件要求时执行 |
| `interactive_game` | `id` 参数上的 `name` 消息 | 无限定 `id` 使用 TU 中已声明的统一实例槽位及其兼容签名，保留 nil 保护；不可猜测运行时类，签名冲突须诊断 |
| `log_analyzer` | `LogBuffer<T>` 的未替换字段和方法类型 | 先按规范化实参实例化泛型类，再构建具体 ivar 布局、方法签名和 vtable。验收 `LogBuffer<LogTool::LogEntry *>` 的分配、写入、读取及其与命名空间类型的对应关系 |

C 头文件宏的识别以调用点生效的定义为准，替换后的表达式保留 C 类型和源位置。验收依次检查 `-c`、正常链接及程序行为；交互游戏用受控终端输入，C 常量和数组布局与独立 Clang 探针对照。局部对象兼容修复不改变现有 vtable 槽位规则。

Darwin arm64 的 `FD_ZERO` 通过 SDK 宏展开成 `__builtin_bzero`。LLVM 路径将其降为非 volatile 的零字节填充，长度取目标布局下的完整 `fd_set`，目标与长度各求值一次。`FD_SET` 使用 SDK 提供的 `always_inline` 函数体，保留描述符检查和位操作。直接调用可引用按需生成的 TU 内部副本，函数取地址仍使用原 C 符号。这个切片覆盖直接调用，ISO C 外部 inline 的完整声明合并与 Darwin 旧部署目标的可用性语义仍待验证。

默认 LLVM 管线在对象建模前处理当前 TU 拥有的泛型模板，从结构化的具体实参生成实例。字段布局、方法签名和方法体、分配元数据与 vtable 共享实例身份。克隆保留声明和表达式的源位置。实例方法沿用编译期 selector 槽位规则。Block 条件沿用指针判空和短路求值。当前验收覆盖同一 TU 内声明、实现和使用的具体实例，包括同一模板的 `int` 与 `double` 两种独立布局。特化展开深度上限为 64 层，单个实例的类型实参编码总长上限为 16 KiB，超限时在触发的源声明处报错。裸 `NPArray` 可使用预编译 Foundation 的擦除 ABI。本地模板的裸类型擦除、作为类型实参的本地泛型实例（如 `Box<Box<int> *>`）、跨 TU 泛型实例请求及预编译模板清单仍待接通。

默认 LLVM 管线支持声明在共享 `.htu` 的 category 实例方法。调用点编译期确定 selector 槽位并从接收者的 vtable 加载实现，类的 owner TU 发射 metadata 和 vtable，独立 category TU 提供方法实现。跨 TU 验收覆盖 weak 属性 setter 和直接 ivar 赋值、替换旧目标、目标销毁后置空，以及观察者先销毁时注销 weak 槽。`vfs_manager` 走同一默认管线，允许 `/root/usr/local/database.db`、拦截 `/root/bin/compiler`，并正常退出。

默认 LLVM 管线对前端已识别的实例属性（默认选择子）通过现有方法派发读取或写入，不把属性当作可寻址字段。`obj.p = rhs` 先求值接收者，再求值并转换 `rhs`，随后调用 setter；`obj.p += rhs` 等复合赋值在两者之间插入一次 getter 调用，并使用同一接收者调用 setter。赋值表达式结果是传给 setter 的转换值，不重新读取属性。nil 跳过访问器，复合赋值以带类型的零作为 getter 结果；右侧仍求值。这不改变显式消息发送的 nil 实参求值规则。合成访问器中的 weak 存储仍走既有 weak 写入；存在手写访问器时调用其编译好的实现。legacy 简单属性赋值仍可能直接写 backing ivar，不是此契约的参考实现。自定义访问器名称及 `@dynamic` 的禁止合成语义不在此切片；不引入运行时方法注册。

ARC 下，简单属性赋值的结果被丢弃时，直接产生 retained 对象的消息或具有 `np_returns_retained` 返回约定的调用由调用方结算。setter 借用实参，调用方在 setter 返回与 nil 跳过路径汇合后释放自己的持有。强属性保留自己的持有，weak 属性不延长对象寿命。当赋值结果直接初始化对象局部变量，或替换既有 ARC 管理的局部变量时，两条路径汇合后由该局部槽接管右侧的 `+1`，并按既有局部清理规则结算。setter 参数和局部槽可以有不同的对象指针类型，转换不产生额外持有。此切片允许属性赋值外包括号。当简单属性赋值直接作为结果被丢弃的普通函数、函数指针或 Block 调用的借用实参时，调用方在实参求值时记录 RHS 的 `+1`，在整个调用期间保持持有，并在调用返回后按实参求值的逆序释放。checked EH 的被调函数通过设置异常标志返回时，同一处清理先于调用方的标志检查。同一借用规则适用于结果由外层表达式消费的数值、布尔值或仅含这类字段的按值聚合（含嵌套聚合与定长数组），持有在内层调用结束时结算。若属性赋值实参本身不抛出，后续可抛实参在原有求值位置执行。若该实参设置异常标志，跳过剩余实参及本次调用，按逆序释放截至该点已取得的 `+1`，然后进入既有 checked EH 传播路径。可中断的值调用在合流处使用同类型的零作为异常路径占位值，后续调用或表达式经标志检查后才消费正常结果。对象结果或含指针成员的聚合结果的借用寿命，以及可能抛出的属性接收者、RHS 或手写 setter 的完整表达式清理仍待接通。

Darwin arm64 上，`micrit_rogue`、`snake_game`、`space_dodge`、`flappy_bird`、`interactive_game` 和 `log_analyzer` 均经默认管线编译、链接并退出码为 0。前四个在伪终端中启动并接收退出键，`interactive_game` 执行捕获回合倍率的攻击闭包并到达结算。`log_analyzer` 执行过滤 Block，输出 7 条记录的统计（2 ERROR、2 WARN、3 INFO）。

## 9. 扩展 schema 与 CLI 接入草案

**状态：本章保留扩展设计，已交付切片以 §8 的冻结契约及 capability tests 为准，当前 CLI 能力见 §9.9。** 下述示意语法须在对应阶段冻结时建立 parser/printer 与 Rust 数据结构的对应关系。新增语法须升实验文本版本，旧 reader 必须拒绝未知记录。

### 9.1 前端入口与阶段记录

当前 `-emit-tuir` 消费 `Pipeline::analyze_document` 的 AST；该路径在 checker 前已经执行 checked-EH、defer 和 async 的 AST desugar。标量实验可以继续使用它，但无法从这种 AST 可靠恢复原始 cleanup、await、capture 或效果结构。接受相应高级节点前必须完成以下入口工作：

- 将源语义检查与面向旧 C 输出的 AST 改写分开。共享预处理、绑定、类型推导、声明兼容与效果检查；typed builder 获取仍携带高层语义的已检查表示。checker 需要的新语义支持必须在共享前端完成，不得在 CLI/LSP/TUIR 中各写一套 checker。
- 复用同一次前端运行的 SourceMap 和语义结果；不能对同一缓冲区再解析，也不能通过去识别 `__tuzo_*` 临时量重建语义。解析错误仍可供编辑器恢复分析，但任何代码生成必须拒绝。
- module 显式记录 `stage`、格式版本、capability 集合及可选 target 描述。target-neutral typed module 可存在；依赖宽度、布局、调用 ABI 的检查通过前，不可标为 backend-ready。
- 每个 pass 提供输入/输出 stage、所需 capability、失效的分析及 provenance 规则。verifier 依据实际结构检查 stage，不能只信声明的 capability 位。

建议阶段关系为：保留语义的 typed IR → target 解析与布局检查 → 对象/闭包及挂起存活分析 → cleanup/ownership 路径检查 → 显式错误边与 async/runtime lowering → 统一 ABI/内存 lowering → backend-ready。这里是偏序而非可直接执行的 pass 清单：async 存活分析必须早于资源结算展开；EH/async 新生成退出边必须进入 cleanup 结算；全部展开后重新验证 CFG、资源和来源，再允许后端消费。任一 pass 不得提前删除下游仍需的高层信息。

### 9.2 Target、类型转换与调用 ABI

Target 描述至少包含 triple、C dialect/data model、endianness、各 C 标量与指针的宽度/对齐、地址空间、plain-char signedness、record layout policy、calling convention 和 runtime ABI version。CPU/features、sysroot 与链接工具链作为编译配置关联。LLVM data-layout 字符串是映射结果，不能代替 C 类型和 ABI 规则。当前 layout 的 LP64 实现不构成 ILP32/LLP64 支持。

Typed 阶段使用 §8.5 的 C kind/rank，backend-ready 使用解析后的机器类型并保留回溯关系。所有赋值、实参、返回、条件、cast、算术提升的转换都需显式记录；`autotype` 必须在入口前完成推导。

| 转换类别 | 草案表示与检查 | 首批范围 |
|---|---|---|
| 整数 → 整数 | `int.convert`；target-aware 展开为 sext/zext/trunc/同宽重解释，遵循源 dialect 的转换规则 | 必须 |
| 标量 → bool | 整数与零比较，指针与该地址空间 null 比较；结果为 bool | 随该标量能力开放 |
| 数组/函数衰变 | `array.decay` / `function.address`，保留元素/签名及来源 | 随指针开放 |
| 对象引用转换 | 已检查的上转型、协议视图或显式下转型记录；不得凭空增加运行时类型检查或 retain | 随对象开放 |
| 对象指针/void 指针 | `ptr.cast`，检查地址空间、限定符及源级许可；不是数值转换 | 随指针开放 |
| 指针 ↔ 整数 | 独立 `ptr.to_int` / `int.to_ptr`，标注目标实现约定；不能保证任意整数可解引用 | 延后，未映射即拒绝 |
| 浮点、复数、atomic | 独立契约含舍入、NaN、内存序及 ABI | 不包含在整数转换首批 |

示意：`%u = int.convert %s : c_int -> c_uint`，同宽时没有扩展；`%b = cmp.eq %p, %n : ptr<c_int>`（`%n` 由 `null.ptr %tN` 产生）表示指针 → bool。前者类型不匹配、后者用整数零冒充空指针或 null 的 pointee 与之不符，均由 verifier 拒绝。C1 的规范拼写与浮点转换见 §8.10；本表只列整数转换首批。

统一 ABI lowering 产出每个 callable 的源签名→目标参数/结果映射，包括直接/间接传递、扩展属性、隐藏结果指针、alignment 与 convention。C 和 LLVM adapter 必须消费同一映射。先支持已经验证的平台与固定参数标量调用，再开放 `_Bool` 外部 ABI、结构体按值与可变参数；不能因 C 编译器能接受某原型就宣布 LLVM 等价。ABI 参数布局错误属于编译错误，不留给链接成功来证明。

### 9.3 循环与短路控制流

实验 builder 已在现有 i32/bool 切片接通 while、do/while、for、嵌套 break/continue 及 `&&`/`||` 短路；采用普通 CFG 和局部存储，for continue 跳至 step。整数条件、短路操作数、cast、赋值、实参与返回通过显式 `int.convert` 转为 bool/i32（整数转 bool 非零归一，bool 转整数零扩展）。比较 `== != < <= >= >` 由 `cmp.eq`/`cmp.lt` 组合表示：`>`、`<=`、`>=` 交换操作数，`!=`、`<=`、`>=` 以与 `false` 的 `cmp.eq` 取反；一元 `!` 降为操作数与 `0`/`false` 的 `cmp.eq`（指针操作数降为与 `null.ptr` 的 `cmp.eq`）。普通指针切片已支持：指向 i32/bool/void/struct 的指针局部变量、取局部变量地址（`&x`）、解引用读（`*p`）与解引用赋值（`*p = v`）、指针形参/返回、同型指针 `==`、空指针常量与 `void *`/对象指针互转（见 §9.5）；`alloca` 表示固定函数局部槽位，C 声明与 LLVM alloca 均放在入口。指针算术、指针关系比较、指向函数的指针仍明确报 capability error；自增/复合赋值、条件运算符和完整 C 整数种类（char 提升、long/unsigned、usual arithmetic conversions、target layout）未接入。该子集无资源清理语义，不代表本节 region 契约已实现。文本输出按块顺序规范化值 ID，以保持连续定义与往返。当前扩展以 LLVM 后端为主，`TUIR → C` 保持已验收能力（指针、i8、`global.address`、`null.ptr`、`ptr.cast` 与结构体类型/`field.address` 会得到显式 unsupported 报错）；动态 alloca/VLA 不在此切片。

循环使用普通基本块和显式边表达，不增加由后端解释的原始 `for` 文本。初期可沿用 alloca/load/store 表达可变局部，无需先引入 phi；若采用 block 参数，边的实参与参数必须逐项同型且满足支配关系。

- `while`：entry → condition → body/exit；continue 回 condition。
- `do/while`：entry → body → condition → body/exit；continue 去 condition，至少执行一次 body。
- `for`：init → condition → body → step → condition；continue 去 step；省略 condition 表达恒真，init 声明的存储作用域覆盖整个循环。
- break 绑定最近合法循环/switch；continue 绑定最近循环，不能误指向 switch。嵌套目标由前端绑定为显式引用。
- `&&`、`||`、条件运算符只在被选择路径求值；不得用 eager and/or/select 执行有副作用或可能失败的另一侧。条件先按 §9.2 转为 bool。
- 每次迭代独立建立 body 清理区域；continue/break 只展开实际退出的区域。for-init 区域在离开整个循环时结算，continue 不得释放它。

文本示意为 `branch %cond, ^body, ^exit` 与 `jump ^step`，各边关联 region-exit 列表，待 cleanup lowering 展开。verifier 检查目标、支配、终结指令、作用域进入/退出及 loop target；不可达块允许存在，但不能有悬空引用或伪造的可达性证明。正例：for 的 continue 仍执行自增，零次 while 不执行 body；负例：把 continue 降到 condition 而跳过 step，或短路右侧无条件调用外部函数。

switch、goto 和带标签控制流不是循环首批的隐含支持项；接入前必须完成 §8.7–§8.8 的清理边检查。

### 9.4 字符串、静态数据与全局对象

C 字符串与 `@"…"` 对象字符串是两类不同实体，不能都用匿名指针常量代替。

- 普通 C 字符串经前端完成拼接、转义与 execution encoding 处理后成为 code-unit 数组，记录元素类型、精确 payload 和末尾终止零；嵌入零仍计入数组长度。`sizeof("a\0b")` 为四个 char 单元，传 C 字符串 API 时遇到内嵌零停止不改变存储内容。源字面量可为 char 数组类型，但修改其存储仍是 UB，不可偷偷改为可写副本或错误禁止合法 `char *` 初始化。
- 字符串有静态存储期；地址使用 `global.address`，衰变使用 `array.decay`。允许 C 规则下的字面量合并，不承诺同内容字面量地址必定相同或不同；IR 记录允许合并属性，优化不得依赖不存在的唯一地址保证。
- `@"…"` 使用 `object.string_literal`，记录已解码内容与 NPString 构造/intern 契约；不能仅以 C `strlen` 决定长度，不能把字面量对象交给普通局部 ARC 结算。现有 runtime 的具体编码与嵌入零行为需实测后列入映射表，不符合时拒绝该样本，不凭空扩展 NPString API。
- `u8/u/U/L` 前缀需要各自元素类型、编码和目标宽度规则；当前前端不完整支持的形式继续拒绝。不得将任意前缀静默按普通 UTF-8 字节串处理。

草案全局记录为 `global @g0 : array<4,c_char> storage static init units [97,0,98,0] literal mergeable`。初始化器仅允许显式类型的常量、聚合与符号地址/合法 relocation；动态初始化、TLS、tentative/common、析构登记需独立 capability。verifier 检查长度、元素范围、终止零、initializer 类型、符号引用及 relocation 约束；普通 load/store 不能丢失静态存储属性。后端需按字节/单元发射，不能重新解释源代码转义。

**当前实验落地（仅 LLVM）**：`data @gN bytes [b0, b1, ...] [origin]` 记录已解码的 NUL 结尾字节段；`Type::I8` 表示字符串字节，`global.address @gN` 产生 `ptr<i8>`。verifier 要求字节非空且以零结尾、global 存在、结果类型是该 module 已 intern 的 `ptr<i8>`。builder 把 `AstExprData::String` 的 UTF-8 字节加终止零后存入 globals，并按字节内容 interning（同内容字面量共享同一 `@gN`，符合 C 允许但不保证的合并规则）；`char *` / `const char *` 作为 `ptr<i8>` 局部与形参/实参可用。LLVM 后端发射 `@.gN = private unnamed_addr constant [N x i8] c"\XX..."` 与 `getelementptr inbounds [N x i8], ptr @.gN, i64 0, i64 0`；C 后端对 i8/指针类型与 `global.address` 显式报 unsupported。尚未接入：`char` 局部变量与算术、字符串下标、`sizeof`、内嵌零的可观察语义、`u8/u/U/L` 前缀与 `@"…"` 对象字符串。差分验证为 `crates/tuzoc/tests/tuir_cli.rs` 的 `c_strings_match_clang_output`（`puts` 与指针实参，O0/O2 比较 stdout 与退出码），文本往返为 `crates/tuir` 的 `round_trips_byte_globals_and_addresses`，verifier 负例为 `rejects_invalid_globals`。

首批正例为 `puts("hello")`、相邻字符串拼接、字符串下标、嵌入零和 sizeof；负例为长度与 payload 不符、不可表示的 code unit、未知编码及把对象字符串当普通 C 地址。C 头文件目前只有名称索引的声明不能直接作为 `puts` 的完整 callable contract；必须先获得可验证的参数、限定符及 ABI。

### 9.5 一般指针与 place 模型

草案区分“SSA 中的指针值”和“可寻址的对象/place”。place 记录根存储、元素/字段投影、限定符与生命周期；取地址可得到指针，但 store 不能向 SSA 值本身写入。初期 place 可表示为有类型的 address 指令及 side table，不要求新增一种运行时值。

当前实验切片已落地其中一小部分（扩展优先落在 LLVM 后端）：局部变量 `alloca`、`&局部变量`、`load`/`store`、指向 i32/bool/void/struct 的指针类型、字符串字节的 `ptr<i8>`（含静态 `data` 段地址，见 §9.4）、指针形参/返回、同型指针 `cmp.eq`/`cmp.slt`、空指针常量与 `void *`/对象指针互转、指针加减整数及下标（`p[i]`、`&p[i]`、`p[i] = ...`），以及函数地址与固定签名间接调用（见下）；指针差值、`void *` 算术与跨签名函数指针转换仍然拒绝。语义以 C 规则为准，并由独立 clang C 参考程序差分验证，不以现有生成 C 的行为作为真值。

**当前实验落地（仅 LLVM）**：`ptr<void>` 为合法 Pointer 类型；`null.ptr %tN` 产生该 Pointer 类型的空指针常量（LLVM `inttoptr i64 0 to ptr`）；`ptr.cast %vM to %tN` 表达 pointer→pointer 转换（LLVM `bitcast ptr ... to ptr`）；`ptr.offset %vBase, %vIndex` 表达按元素缩放的指针算术（LLVM `getelementptr inbounds <pointee>, ptr %base, i32 %index`）；`cmp.slt` 对同型指针发射 `icmp ult`。builder 在 `convert` 边界发射前两者：`0` / `NULL` / `nullptr` 在需要 Pointer 处变成 `null.ptr`；`void *` 与对象指针之间按 C 赋值转换射为 `ptr.cast`；源码显式指针强转（`(char *)p` 等）同样射为 `ptr.cast`，源/目标相同时直接复用值。指针作条件（`if (p)`、循环条件、`!p`、`&&`/`||` 操作数）按 C 语义与 `null.ptr` 比较；`p == 0` 之类与空指针常量的比较在 builder 内先把 `0` 换成同型 `null.ptr`，verifier 不接受整数冒充空指针。指针算术只接受 `指针 ± 整数` 与 `整数 + 指针`：`p - n` 先发 `sub 0, n` 再 `ptr.offset`，`p[i]` / `&p[i]` / `p[i] = v` 统一展开为 `ptr.offset` + `load`/`store`。仍拒绝对 `void *` 解引用与算术、指针减指针、不同类型指针的关系比较；C 后端对指针类型、`null.ptr`、`ptr.cast` 与 `ptr.offset` 显式报 unsupported。差分验证为 `crates/tuzoc/tests/tuir_cli.rs` 的 `void_pointers_and_null_constants_match_clang_output` 与 `pointer_arithmetic_and_subscripts_match_clang_output`（`void *` 返回/形参、`NULL`、显式与隐式转换、数组遍历、下标读写、`&p[i]`、`p ± n`、`n + p` 与指针关系比较，O0/O2 比较 stdout 与退出码），文本往返为 `crates/tuir` 的 `round_trips_null_pointers_and_pointer_casts` 与 `round_trips_pointer_offsets_and_pointer_comparisons`，verifier 负例为 `verifies_null_pointers_and_pointer_casts` 与 `verifies_pointer_offsets_and_pointer_comparisons`。

**当前函数地址与间接调用落地（仅 LLVM）**：`Type::Function(FunctionType)` 表示裸函数地址，与 `Block` 分开；`fn.address @fN` 产生签名对应的 Function 值，`call.indirect` 通过该值调用，`null.ptr` 与 `cmp.eq` 接受 Function 类型。builder 在函数设计符与 `&f`（未被局部遮蔽）处发射 `fn.address`，函数指针局部经 `alloca` + `store`/`load` 参与，形参/实参按目标类型转换，初始化与赋值都按签名检查；函数指针只支持同签名 `==`/`!=`，与 `0` 的比较先换成同类型 `null.ptr`，函数指针作条件按 C 语义与 null 比较。LLVM 后端把 Function 类型映射为 `ptr`，`fn.address` 不发射指令——其 SSA 值在每次使用时直接替换为函数符号（`store ptr @f1`、`call i32 @apply(ptr @add1, i32 6)`），`call.indirect` 落为普通 `call`，因此没有运行期查找、thunk 或额外指令；C 后端对函数类型、`fn.address` 与 `call.indirect` 显式报 unsupported。带原型的 variadic 函数指针遵循 §8.23；跨签名转换/比较与函数指针算术明确拒绝。差分验证为 `crates/tuzoc/tests/tuir_cli.rs` 的 `function_pointers_match_clang_output`（设计符与 `&f`、函数指针局部/形参/实参、重新赋值、同签名相等、`!= 0`、`!p`、`p != 0`，O0/O2 比较 stdout 与退出码），文本往返为 `round_trips_function_addresses_and_indirect_calls`。

**当前 char/i8 落地（仅 LLVM）**：plain `char` 映射为有符号 `i8`，`unsigned char` 与 `u8'c'` 字面量明确拒绝（不能默认符号）；`int.convert` 覆盖 i8↔i32（`sext`/`trunc`）与 i8↔bool（`icmp ne i8` / `zext i1`）。builder 在初始化、赋值、实参、返回处按目标类型截断，在算术与比较前把 `i8` 符号扩展到 i32，因此 C 的字符提升/截断在 SSA 中显式且无运行期开销；字符串字面量与 `s[i]` 的 `i8` load 由此可直接参与整数运算。一元负号展开为 `0 - x`，使负数常量可表达。C 后端对所有 `i8` 类型/转换显式报 unsupported。差分验证为 `char_values_and_string_subscripts_match_clang_output`（字符常量、`char` 形参/返回、`char` 初始化截断、`(char)300`、`-1` 的符号比较、`char` 作条件（i8→bool）、字符串下标读取与循环统计，O0/O2 比较 stdout 与退出码）；文本往返为 `round_trips_i8_conversions`，verifier 正例为 `verifies_i8_conversions`，builder 单测为 `promotes_and_narrows_char_values`。

建议操作族：`local.alloc`、`global.address`、`address.of`、`field.address`、`element.address`、`load`、`store`、`ptr.offset`、`ptr.diff`、`ptr.eq`、`ptr.compare`、`ptr.cast` 和目标类型的 `null`。函数地址/间接调用使用 callable 签名，Block 值仍为独立类型。

- 指针类型保留 pointee、地址空间及访问所需限定符。const 限制可修改访问；volatile 与 atomic 必须使用相应专用操作，未完成契约前拒绝，不能降成普通 load/store。`restrict` 涉及的别名约束未建模时同样拒绝，不能随意发 LLVM noalias。
- 指针偏移按完整 pointee 的元素大小缩放；不能对不完整类型、void 或函数做标准 C 指针算术。GNU void-pointer 算术须另有 dialect capability。
- 同一数组及 one-past 内的指针算术、差值和关系比较按 C 约束；one-past 可形成但不可解引用。ptrdiff 的类型由 target 决定；null 不是可做算术的数组基址。一般指针越界、对象生命周期和有效类型约束不因 TUIR 而变为运行时边界检查。
- verifier 验证类型、完整性、对齐声明与已知存储路径；只拒绝可证明不合法的常量/结构，不能声称静态证明任意 C 指针安全。alias/inbounds/nonnull/dereferenceable 属性只在有证明时附加，不能根据操作名字猜测；LLVM opaque pointer 也不能抹去 TUIR 的 pointee 检查。
- 单次读改写先求值地址一次，再按源规则 load/运算/store；自增与复合赋值的副作用、求值顺序不能因地址展开重复执行。未定序源表达式不能由两后端分别引入互相矛盾的确定语义保证。

文本示意：`%q = ptr.offset %p, %i : ptr<c_int>`、`%d = ptr.diff %q, %p : c_ptrdiff_t`。正例为数组求和、`&s.field`、函数指针调用及 one-past 后回退；负例为 void 偏移、函数/数据指针互换冒充标准 C、已知 one-past load 和未获证明却附加 inbounds。C adapter 必须避免通过强转指针进行不合法 type-punning；LLVM adapter 必须保持相同 alias/UB 条件。

### 9.6 结构体与布局

record 采用声明 identity，前向声明与完成定义关联同一实体；不能按字段结构相同合并不同 struct。字段使用 FieldId 与声明顺序，匿名字段的访问路径由前端解析，不能由后端查显示名。数组长度、完整性、递归引用、限定符与初始化方式是显式类型信息。

layout 解析产出 size、alignment、每个字段的 offset 与可寻址性；`sizeof`/`alignof`/`offsetof` 依该表求值，不得使用构建 Tuzo 的 Rust host 布局。按值递归 record 非法，指针递归合法。外部不完整 record 可作指针，但不得直接分配、按值传递或访问未知字段。

草案示意：`record @r0 "Pair" { @x:c_int, @y:c_int }`，`%a = field.address %p, @r0.@x`，`copy.value %dst, %src : record<@r0>`。聚合初始化按前端确定的字段路径和值初始化规则展开；struct 赋值复制成员值，不增加可观察的逐字段副作用。padding 不是有定义的字段值，不能用 memcmp 定义结构体相等，也不能无条件承诺 padding 清零。

首批覆盖普通非位域 struct、嵌套 struct/固定数组、字段取址及局部赋值。第二步经 ABI oracle 验证才开放独立 C TU 的 struct 参数/返回；packed/aligned、union、位域、柔性数组与 VLA 各有独立门槛。特别是非对齐字段不能发普通对齐 load，位域不是普通可取地址字段。具有对象所有权成员的 record 需资源复制/销毁规则；未经契约不得按普通 memcpy 复制 +1。

**当前实验落地（仅 LLVM）**：`Type::Struct { name, fields }` 以命名 struct 声明为身份（文本 `struct "Pair" { "x": %t1, "y": %t1 }`），字段按声明顺序编号；`field.address base, N` 从 `ptr<struct>` 产生字段的 `ptr<T>`，配合 `load`/`store` 完成 `.`/`->` 及嵌套字段读写。builder 从命名、非 union、非前向且非空的 `AstDeclData::Aggregate` 与 `struct X { ... }` 形态的 typedef 收集定义，按需 intern 类型；局部结构体、指向结构体的指针、`&局部变量` 与指针形参可用。LLVM 后端发射 `%tN = type { ... }` 与 `getelementptr inbounds %tN, ptr %p, i32 0, i32 N`；C 后端对结构体类型与 `field.address` 显式报 unsupported。尚未接入：union、匿名 typedef 结构体、位域/字段属性、函数指针字段的访问与调用、结构体初始化器、整体赋值、按值结构体参数/返回、`sizeof`/`offsetof`、packed/aligned；**指针递归**（`struct S { struct S *next; }`）也暂被拒绝——当前类型条目只能引用更早条目，按值递归因此不可表达，而指针递归要等 forward identity 进入 schema 后才能开放。差分验证为 `crates/tuzoc/tests/tuir_cli.rs` 的 `c_structs_match_clang_output`（O0/O2 比较 stdout 与退出码），文本往返为 `crates/tuir` 的 `round_trips_struct_types_and_field_addresses`，verifier 负例为 `verifies_struct_types_and_field_addresses`。

verifier 检查 FieldId 归属、布局/target 一致、分配完整性、初始化类型及声明 alignment 的真实性。正例：独立 C TU 读写同一 Pair，双向传参返回一致；负例：从另一 record 借 FieldId、未完成 record 的 sizeof、把 packed offset 当自然对齐、按值递归。C adapter 须用布局断言/受控表示证明与该表一致，LLVM adapter 按同一表和 ABI 映射发射，不自行选择“等价”字段顺序。

### 9.7 对象消息、Block 捕获与 ARC schema

这些能力沿用 §8.4、§8.6–§8.7 的语义；建议显式记录如下关系，不将当前 C 临时结构体拼写冻结为 IR ABI：

| 记录/操作族（草案） | 必须携带的信息 | lowering 与 verifier 责任 |
|---|---|---|
| class/protocol/method/slot | identity、继承/conformance、完整 selector、kind、静态 receiver、签名/effects、owner-TU、公共/私有段及 manifest | 拒绝冒号剥离碰撞、跨 TU 私有 dispatch、owner 冲突和签名不匹配；保留布局与启动签名校验 |
| `message.send` / `message.super` | receiver、已解析 method、slot、参数、结果及 nil 行为 | receiver 只求值一次；按静态 vtable/meta-vtable 或 super 规则展开；不生成按名查找 |
| `block.create` / `block.call` | callable 签名、body identity、capture 列表、escape/lifetime、同步/async 属性 | 调用带环境；禁止当普通函数地址调用；capture 转换不再推断源语法 |
| capture/byref-cell | capture identity、源变量/place、byvalue/byref、类型、ownership、初始化点 | byvalue 是创建时快照；byref 共享同一 cell；逃逸后环境与 cell 必须仍有效 |
| resource/region/action | ResourceId、place、owned/borrowed/unretained/weak/autoreleased、初始化/转移/结算及区域 | 按路径检查 +1，weak 专用操作、copy/dispose 和 dealloc 唯一性；禁止重复结算 |

O1 的 Block 切片不引入 `block.create` opcode：literal 的环境构造按 §8.6 冻结的现有指令序列表达，`call.block` 保留为语义指令；上表 `block.create`/`byref-cell` 记录形态仍属通用 schema 示意，待后续设计。O1 同样不引入 `message.send` opcode（对象切片已在 builder 展开为静态槽派发），`resource/region/action` 等待 ARC 切片。

消息 nil 接收者的结果与副作用承接现有语言行为，需要逐类返回类型的 oracle 验证；不支持的 aggregate nil 返回不得自行发明零值规则。Block 环境布局先由共同 lowering 生成，C 与 LLVM 只映射 invoke/descriptor/copy/dispose ABI。普通 C malloc 返回值不能因类型恰为指针而获得 ARC 语义；MRC 不注入 ARC 动作。

文本示意：`%b = block.create @body captures [value %x, ref @cell0]`，`resource @o place %slot owned region @r`，`transfer @o -> return`。capture/value 类型不匹配、环境保存已失效栈地址、owned 在某条退出边泄漏或释放两次均须拒绝。正例包括标量快照、共享 byref 修改、逃逸对象捕获与跨 TU 消息；负例覆盖 selector 碰撞、capture 环境提前销毁和把借用返回值擅自 transfer。

### 9.8 异常、cleanup 与 async schema

草案以 region graph 与带参数的退出边表示 pending exit：`normal`、`return(value)`、`break(target)`、`continue(target)`、`throw(exception)`；throw/invoke 的异常值是边参数，在 normal 后继不可使用。terminator 的结果可用范围须在 schema 中定义，不能把 invoke 的结果当作调用前就支配所有后继的普通 SSA 定义。

`cleanup.register` 记录实际到达的登记点与 CleanupId；`region.exit` 携带待决退出。共同 cleanup lowering 按 §8.8 的逐区域顺序展开，并为 finally 覆盖待决结果的路径结算被覆盖的值。loop 的重复注册不能把同一个动态资源误当成跨全部迭代的一次性资源。goto 进入受保护区域非法；普通内部跳转不重复执行 cleanup。

`async.call` 表示必须 await 的源调用；`await.call`、`task.spawn`、`task.await borrow/consume` 与同步边缘的 `task.block_on` 区分源级结果、句柄与内部任务 ABI。挂起操作包含 normal/error 恢复边、SuspendPointId、活跃存储与区域状态。async 没有 await 合法；非 async 上下文挂起、遗漏 await 的 async 调用、spawn plain Block 均拒绝。await 同步表达式沿用前端 warning 策略，不将 warning 擅自升级为语义错误。spawn 的创建者 parent 仅记录身份，不暗含取消或结构化 join。

M3 lowering 需要完整保存任务独立的 EH 状态与 autorelease pool，并保持 waiter 唤醒与禁止重新进入 parked task 的约束；M2 lowering 需显式 continuation/frame 和子任务关系。两者都保留 await 失败传播、缓存结果、consume/borrow 与清理次序。栈式实现的存活集合可以落在任务栈，不能机械要求全部 frame promotion；状态机实现则必须提升所有跨挂起活跃存储。target/runtime 不支持任一已验证方案时拒绝 async，不能把 await 改为普通同步调用并声称可挂起。

文本示意：`invoke @f(%x) normal ^ok(%result) error ^fail(%exc)`、`region.exit @r return %v`、`task.await %t borrow normal ^resume(%v) error ^fail(%exc)`；具体 block 参数与 region 序列化仍待实验版本实现。正例覆盖 catch/rethrow identity、finally 覆盖 return、continue 的 defer、跨 await 的对象保活及 spawn 重复 await；负例覆盖异常结果在 normal 边使用、cleanup suspend、legacy 跨 await 保存 jmp_buf、任务被重复 consume。legacy 只在显式弱保证且符合 §8.8 门槛时可启用。

### 9.9 CLI 与产物契约

普通编译和 `run` 默认使用 TUIR → LLVM。可执行文件构建支持多个 Tuzo 源文件以及已有 `.o`/`.a`。`-emit-llvm` 输出 LLVM IR，`-c` 输出对象，`-emit-c` 选择受限的 TUIR → C 适配器。`-emit-tuir --header-report` 同时生成 TUIR 文本和 JSON 头文件声明报告。`-pipeline legacy` 选择生成 C 路径，`-rewrite-tuzo` 直接输出该路径的 C。LLVM 路径支持有限的 `-g`，当前仍拒绝 `-np-map`、freestanding 和 legacy EH。外部驱动构建使用配置工具链的 native triple，由 Clang 消费 LLVM IR 并驱动链接。下表描述完整 CLI 目标。

macOS arm64 上，`cargo build` 默认将 LLVM 23 静态链接进 `tuzoc`。从源码构建需要 LLVM 的头文件和组件静态库。构建脚本优先使用 `LLVM_CONFIG`，其次查找 Homebrew 的 `llvm@23`，最后在 `PATH` 中查找 `llvm-config`。Homebrew 构建还通过 `pkg-config` 查找 zstd 静态库。默认本机编译使用进程内 LLVM 发射对象文件，由 Tuzo 提供目标预定义宏并预处理 `.S`，使用 Apple 系统链接器。使用已构建的 `tuzoc` 无需另装 LLVM。对象发射使用 LLVM 默认 triple，也接受显式的 `arm64-apple-darwin` 或 `aarch64-apple-darwin` triple 及其数字版本后缀。优化使用 LLVM 默认 pass pipeline，`-Og` 映射到 `-O1`，`-Ofast` 映射到 `-O3`。

建议使用以下独立选择。既有 `-backend clang|ptuzoble|gcc` 保持 C 工具链选择职责，不复用为 TUIR selector。

| 选项草案 | 含义与约束 |
|---|---|
| `-pipeline legacy|tuir` | 默认 tuir；legacy 显式选择生成 C 路径，与 legacy EH 独立；不支持的语法不得触发自动回退 |
| `-tuir-backend c|llvm` | TUIR adapter，显式指定时要求 tuir pipeline；初期仅现有已验证的 target/scalar capability |
| `-emit-tuir` | 保留现有实验导出入口；未来输出 stage/version，未选 target 可导出 target-neutral typed IR，不可假称 backend-ready |
| `-emit-c` / `-emit-llvm` | 输出该 TUIR adapter 的源/LLVM 文本；要求选中 tuir 和对应 backend，不调用旧 codegen |
| `-c` / `-o PATH` | 按所选 pipeline 生成对象或最终链接产物；已有选项语义冲突必须在实现时拒绝而非按参数顺序覆盖 |
| `-target TRIPLE` | 解析统一 target；未指定时 driver 明确解析工具链默认 target 并记录，不由 IR pass 读 host cfg 猜测 |

示意为 `tuzoc -pipeline tuir -tuir-backend c app.tuzo -o app` 和 `tuzoc -pipeline tuir -tuir-backend llvm -emit-llvm app.tuzo -o app.ll`。LLVM 初期可以通过已配置 clang 消费文本 `.ll` 生成对象/链接，不要求 LLVM 开发库；所用工具与 target 必须可检查。C backend 可以选择已支持的 C 编译器；LLVM backend 与 `-backend gcc/ptuzoble` 组合须诊断，不能暗中换工具。已有 `-arch` 与 target 必须解析为一致配置，冲突报错；优化、debug、EH、ARC、freestanding 及 sysroot 选项不能静默忽略。

一个命令只选择一个终端产物动作：TUIR、C、LLVM 文本、对象或可执行文件；互斥输出选项报 usage error。单输入文本使用现有默认后缀，`-o` 指定一个结果；多 TU 首期仅对象/链接模式，逐 TU 建 module，不拼 AST；多输入文本导出在目录/命名规则完成前拒绝。导入 `.htu` 不成为单独编译单元。直接 `.tuir` 输入读取、优化 IR、bitcode、汇编/JIT 不因本章 CLI 接入而自动支持。

链接仍遵守 owner、slot manifest、source import gating 及静态 Foundation 规则。runtime/预编译库必须匹配 target、EH/async 模式、ABI 与所需 capability；找不到匹配物时报错，不偷偷使用 host 归档。scalar-only 验收可以不依赖 Foundation，但不能由此宣布 Foundation 已适配。

诊断分层：usage → 前端语义 → capability/stage verifier → target/ABI → 工具链/链接。unsupported 指出能力、源位置、stage 与所选 backend/target；不得用生成 C 的报错代替缺失语义检查。原子发布最终产物：前端/verifier/后端失败不得留下本次半成品冒充成功，既有用户文件不在失败时被删除；多 TU 中间对象可保留用于诊断，但不得宣称最终链接成功。工具链退出状态需如实传递为非零；格式/版本错误在启动外部编译器前拒绝。

### 9.10 分阶段交付与双后端验收

每阶段必须同时交付数据结构、文本往返、非法 IR verifier cases、源级 capability diagnostics、来源保留与 C/LLVM 执行；表中均为待实现门槛，并非完成清单。

| 阶段 | 范围/依赖 | 共同验收样本 |
|---|---|---|
| A | CLI 接通现有 scalar 切片；先明确其 target 限制和实验 i32 类型边界 | main、局部/if、前向/递归、独立 C 外部固定参数调用；两 backend 在 O0/O2 生成并运行可执行文件 |
| B | C 整数种类、target 解析、显式转换与循环 | signed/unsigned 边界、char 提升、for continue、do/while、短路有副作用；类型/target 错误拒绝 |
| C | 全局常量、C 字符串、数组、指针与固定签名间接调用；依赖 B | 数组求和、嵌入零/sizeof、puts、字段前的普通指针运算、函数指针；无近似 header signature |
| D | 普通 struct/layout；按值 ABI 作为独立子门槛；依赖 C | 嵌套字段/数组、初始化/赋值、双向独立 C TU 传参与返回；unsupported packed/位域等拒绝 |
| E | 保留语义的前端入口、对象消息与 metadata；依赖 D 的布局基础 | owner/客户端、公共私有槽、nil/super、类别/协议、过期布局签名；沿用 multi-TU 场景 |
| F | Block 环境、byref、ARC/weak/cleanup；依赖 E 与 region 骨架 | 快照、共享捕获、逃逸和 copy/dispose、MRC、每条退出路径恰好结算；正负资源流 |
| G | checked EH 完整区域退出；依赖 F | 跨帧 throw、catch/rethrow、finally 覆盖、嵌套 defer 与 break/continue；legacy 限制显式 |
| H | async/await、blockOn/spawn、M3/M2 runtime 映射；依赖 G | 真挂起与恢复、cached await、consume/borrow、失败传播、跨挂起保活与无 await async |

阶段 A 可先于完整源整数模型落地，但只能编译当前 i32/bool/void 实验子集，明确固定 target/ABI，不能把它宣传为任意 C `int` 平台可移植性。阶段 E 所列入口工作在任何更早阶段需要未降级节点时也必须提前完成；不能用阶段顺序作为绕过入口契约的理由。资源流与 region 设计需在 F 之前定下，不能等到 G 才发现无法表达 cleanup。

差分执行使用独立 C TU ABI oracle，加现有生产 C pipeline 的有效已定义行为样本；UB 程序只验证应有静态诊断/拒绝，不能用某次运行输出确立语言语义。不确定求值顺序、指针地址和 padding 不作逐字节等价断言。除 O0/O2 外，涉及布局/调用的阶段必须至少列出一个实际验证的 target；未运行目标只标未验证，不能推定兼容。对象/ARC/EH/async 须分别检查可观察输出、资源计数、退出路径与调度顺序。

每阶段代码改动按项目要求运行 workspace、`test_all.sh -j8`、multi-TU 与受影响专用套件，顺序执行以免共享产物/清理进程干扰。文档草案本身不冒充这些运行验收。

### 9.11 实现前仍须收敛的映射

以下事项是具体实现门槛，不授权后端自行选择改变源语义：

1. 实验格式下一版本的完整 Rust enum/record 与语法表、stage/capability 编码、symbol/type/region ID 引用规则及版本拒绝策略。
2. 首批 target 白名单及统一 ABI 描述；外部 bool、aggregate、variadic、平台符号前缀/可见性的映射。未验证组合保持拒绝。
3. execution encoding 与 NPString literal 的长度、嵌入零、intern lifetime 映射；宽字符串另立契约。
4. record 特殊布局、restrict/volatile/atomic、浮点/复数与指针整数转换的目标契约；本章普通内存模型不能扩充为默认支持。
5. Block/weak/ARC runtime API、checked error transport 与 M3/M2 的目标能力表；资源/cleanup verifier 的汇合与循环不变量算法。Block 的 O1 目标 ABI（系统 Blocks runtime、`_NSConcreteStackBlock`、descriptor 子集）已按 §8.6 冻结；通用 Block schema、weak/ARC/EH 能力表仍开放。
6. 高层节点如何经过共享 checker、如何保留 frontend semantic result；在开始高级语法 builder 前完成接口验证。

相应部分收敛后才可标为已冻结或已实现；已冻结的 O1 子集以各节冻结正文为准，本节门槛约束其余开放形态。
