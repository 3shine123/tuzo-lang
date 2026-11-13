# TUIR 规范

<!-- status: core design decisions frozen; schema and complete semantic model remain open -->

> 本文件区分已冻结的核心设计决议、尚未冻结的完整 schema，以及实验切片。当前 Rust 实现及其中的 `tuir 0.1` 文本格式不是已批准的标准；实现与提案不一致的部分不能推定为语言语义。
>
> TUIR（Tuzo IR）是 Tuzo 前端语义与后端之间的 typed、可验证边界，不是 LLVM IR 包装，也不是生成 C 的字符串容器。它必须保留 Tuzo/Objective-C 风格语言的静态派发、类/协议元数据、Block 闭包、ARC 和异常语义，直到各语义被显式 lowering。

## 1. 目标、边界与版本

TUIR 的目标是形成可分阶段验证的 Tuzo 语义表示：前端将已解析、已绑定和已类型检查的程序变为 typed IR；各 lowering 阶段逐步消除高层语义；后端只接收满足目标阶段契约的 module。它既不是完整源 AST 的复制品，也不是过早降到 C/LLVM 的低层 IR。

进入 TUIR 前，Tuzo 前端必须完成语法解析、名称解析、C/Tuzo 类型兼容性检查及本阶段要求的语义分析。builder 不得通过猜测源代码拼写补全语义。当前阶段无法表达的源节点必须报带来源位置的 capability error，不得丢弃或降成原始 C 文本。

本文的核心架构决议与 §8.2–§8.9 明确标注为已审定的源语义决议已冻结：TUIR 是分阶段验证的 Tuzo 语义边界；类型身份区分结构类型与名义类型；验证按文本、结构、操作类型、CFG/SSA、数据流和阶段职责分层；来源完整性由 builder 契约加强；语义 lowering 前必须验证并保留必要信息。完整对象模型、文本/二进制 schema、阶段集合、尚未完成独立契约的语言能力，以及 target ABI/runtime/debug 映射仍待设计。当前 `tuir 0.1` 与 Rust crate 是实验切片；不能用它们限制 Tuzo 目标语义。后端只消费通过对应阶段 verifier 的 module，不重新做源语言类型检查，也不猜测未编码的语义。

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
}

pub struct FunctionType {
    pub params: Vec<TypeId>,
    pub result: TypeId,
}
```

`TypeId` 是 module 类型表索引。当前切片按定义顺序编号且引用只能指向已定义类型；这只是 v0.1 文本与内存模型的限制。Block 是函数值类型，signature 包含固定参数类型列表与结果类型，不包含 variadic 标志。

当前切片中，`void` 只可作为函数或 Block 的结果类型，不可作为值、参数、pointer pointee、运算数或 block 参数类型。`Block` 的参数不得为 `void`；Block 结果可以为 `void`。目标模型的类型引用不以声明顺序决定合法性：schema 必须先登记声明身份，再解析跨引用；不存在的引用须拒绝。允许哪些递归类型由各类型构造及布局规则限定，非法递归须由类型/布局验证拒绝。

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

每个 value 有唯一类型和唯一位置定义：函数参数、非入口 block 参数或产生结果的指令。指令结果必须在所属指令位置定义；所有 value 使用都必须由同函数内的支配定义提供。常量 operand 是内嵌的 `i32` 十进制值或 `bool` 字面量，不占 value ID。

function 持有固定签名、参数 value、有序 blocks 和可选来源。每个 function 至少有一个 block；第一个 block 是入口且不得有参数。每个 block 恰有一个 terminator；terminator 是 block 的最后一个文本元素。block 参数是 SSA 参数，不是独立的 Phi 指令；每条入边必须按位置传递相同数量、相同类型的 operand。

### 3.4 来源

来源模型分为两类，不得混为 SSA value 的单一 origin：

- **语义节点 origin**：文件、半开 SourceSpan 与 synthetic 标记，附于声明、基本块、操作和 terminator。lowering 合成节点继承其源操作的 provenance 并标记 synthetic；没有来源时保持 unknown，不得伪造位置。
- **源码变量/debug scope 映射**：把用户可见变量、参数、Block capture 和 lexical scope 映射到一个或多个 IR place/value。优化后映射允许变化或不可用；它不是运行时语义，也不能反向覆盖操作 origin。

builder 必须通过现有 SourceMap/SourceSpan 投影，不能在下游重复计算列或把预处理展开位置当原文件位置。初始 schema 可序列化单一主 SourceSpan；macro expansion、多段 span、desugared parent 链作为明确版本化扩展，不以丢失来源为由虚构 span。

### 3.5 实验指令与目标语义要求

现存切片指令仅有：

- `add`：两个 i32 operand，产生 i32。此 opcode 尚未编码 Tuzo/C 源类型的整数提升、宽度、符号、溢出及 sanitizer 语义，因此不得把其当前简化行为推广为通用整数规则；builder 只有在可证明源操作语义与该 opcode 一致时才可发射，否则必须拒绝。目标 schema 应以显式类型和算术属性表达这些差异，不能默认 wrapping 或统一宣称 signed overflow UB；
- `cmp.eq`：两个相同类型的 i32、bool 或 Pointer operand，产生 bool；Block 值比较不属于当前实验切片；
- `load`：从 `ptr<T>` 读取并产生 T，T 不得为 void；
- `store`：将 T operand 写入 `ptr<T>`，T 不得为 void；
- `call @fN(...)`：调用当前 module 中先前定义的 function（仅限现存文本切片）；
- `call.block %vN(...)`：调用 Block 值。

终结符仅有 `return [operand]`、`jump edge` 和 `branch bool, edge, edge`。边为 `^bN`，或 `^bN(operand, ...)`。

实验切片中，直接调用的目标必须已经定义；参数数量和类型必须符合 function 签名。void 函数调用不带结果，非 void 调用必须带结果且结果类型与签名一致。Block 调用遵循同一规则，callee operand 必须是 Block 类型。切片没有隐式整数/布尔转换；由于没有显式 cast opcode，builder 不得假定转换已发生，遇到不能与 IR operand 精确对应的源表达式必须报 capability error。完整 schema 需另行定义转换语义。

当前实验切片没有全局变量、局部变量声明、函数地址构造、Block literal、capture 环境、闭包构造、variadic 函数/Block、异常、ARC ownership 操作、async 状态、selector/class/vtable、原子操作、浮点和 aggregate 值。它们是 Tuzo 目标 IR 的设计义务，不代表 Tuzo 语言不支持或应放弃这些语义。

## 4. 实验文本格式（非规范）

### 4.1 作用和版本边界

现存文本格式用于实验 crate 的测试、人工检查与实现差异记录；它不是已批准的稳定交换表示。它不是 Rust `Debug` 输出，也不是后端输入的隐式 C/LLVM 片段。

以下语法仅描述当前 `tuir 0.1` 实验 parser/printer 的目标子集。未来规范格式须在 Tuzo 类型、linkage、dispatch、ownership、closure、EH 和 provenance 模型确定后再版本化。未定义的 opcode、类型、属性或 backend payload 必须拒绝，不能以未知文本透传给后端。

当前实验文本第一行是：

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
```

- 空白和 `#` 到行尾的注释在 token 间可出现。
- 关键字和 opcode 使用小写 ASCII；用户名称使用 quoted string，避免名称与关键字冲突。
- ID 仅在所属表内唯一。`%t0`、`%v0`、`^b0`、`@f0` 是不同命名空间。
- 文本中出现的 ID 必须与定义顺序一致：v0.1 不允许前向引用，除了控制流目标可以引用后续基本块；此限制仅属于该实验文本语法。
- 所有整数按十进制解析；数值超出目标字段范围是语法错误，而不是截断。

### 4.3 顶层文法

以下 EBNF 使用 `[...]` 表示可选，`{...}` 表示重复：

```text
file       = header, module ;
header     = "tuir", "0.1" ;
module     = "module", string, [target], types, {function} ;
target     = "target", string ;
types      = "types", "{", {type_def}, "}" ;
type_def   = "type", type_id, "=", type_expr ;
function   = "function", func_id, string, "(", [param_list], ")", "->", type_ref,
             [origin], "{", block, {block}, "}" ;
block      = "block", block_id, ["(", [block_params], ")"], [origin], "{" ,
             {instruction}, terminator, "}" ;
```

- `target` 缺省表示 host-independent TUIR；后端在没有明确 target 时必须拒绝生成目标代码。
- `types` 必须出现在所有 function 之前。
- function、block 和 instruction 的定义顺序就是稳定 dump 顺序。
- v0.1 的 function 名称是 quoted string；`@fN` 仅是稳定 function ID，不承担 link name 语义。

### 4.4 类型、参数和来源

```text
type_expr    = "void"
             | "bool"
             | "i32"
             | "ptr", "<", type_ref, ">"
             | "block", "(", [type_list], ")", "->", type_ref ;
type_list    = type_ref, {",", type_ref} ;
type_ref     = type_id ;
param_list   = param, {",", param} ;
param        = value_id, ":", type_ref ;
block_params = param, {",", param} ;
origin       = "origin", string, ":", INTEGER, ":", INTEGER,
               ["synthetic"] ;
```

`block(%t1, %t2) -> %t3` 的参数可为空，例如 `block() -> %t0`。在 v0.1 文本中，类型引用只能指向此前定义的 type，printer 必须保持 module 类型顺序；该语法限制不定义目标 schema 的引用顺序。`void` 作为 Block/function 结果有效，但不能作为参数或 pointer pointee。

当前文本 origin 只编码单一文件/行/列与 synthetic 标记；文本可省略来源，builder 出口必须检查本阶段要求来源完整的节点。目标 schema 应表达半开 SourceSpan，并区分 operation provenance 与变量/debug-scope 映射；macro expansion、多段 span 和 desugared parent 链尚未定义。已有来源必须有非空路径和有效 1-based 位置。

### 4.5 指令和终结符

```text
instruction    = [value_id, "=",] operation, [origin] ;
operation      = "add", operand, ",", operand
               | "cmp.eq", operand, ",", operand
               | "load", operand
               | "store", operand, ",", operand
               | "call", func_id, "(", [argument_list], ")"
               | "call.block", operand, "(", [argument_list], ")" ;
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
return %v5 origin "add.tuzo":4:3
jump ^b1
branch %v3, ^b1, ^b2
```

- instruction 的结果 ID 必须与 module value table 中唯一的定义对应；无结果指令不能带 `value_id`。
- `call @fN(...)` 的目标必须是先前定义的 function；`call.block operand(...)` 的 operand 必须是 Block typed value。
- void 调用不得有结果 ID；非 void 调用必须有结果 ID，且结果类型等于被调签名的结果类型。
- 调用参数数量和类型必须逐项等于签名；任何源语言隐式转换必须在 builder 阶段显式建模，不能由 verifier 猜测。
- `load`、`store` 和调用的完整类型不在指令中重复书写，由 operand 和签名推导；verifier 必须检查推导结果。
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

当前实现按 Rust crate 分层：`tuzo-ir` 持有类型、值、指令、terminator、verifier 和文本 reader/writer；`tuzo-ir-builder` 从受限 AST 构造 IR。Rust API 和 `tuir 0.1` 文本均为实验实现。调试用 `Module::dump` 不是实验文本格式，也不属于未来交换契约。

已覆盖的测试包括 add 样例往返、pointer load、来源往返、控制流边参数与支配关系，以及 Block 类型/`call.block` 往返。以下仍是实现与已冻结核心决议或实验切片契约的差异；未实现不改变设计决议，也不代表完整 schema 已可冻结：

- verifier 缺少全类型表验证、规范类型去重和 void 使用位置约束；
- direct call 未完整验证 void/non-void 的结果规则，内存 module 的函数引用顺序未与文本约束统一；
- `cmp.eq` 当前接受范围比本提案宽；
- origin 的通用有效性验证、builder 出口来源检查和 SourceMap 投影尚未闭合；
- printer 会丢失内部 block name 与部分 value origin，需要明确这些为派生信息并测试语义往返；
- builder 的实参类型转换能力、声明拒绝规则、真实源输入和 unsupported-form 测试仍不完整。

以上是规范差异记录，不表示本轮已修复对应代码。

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

1. 类型引用未解析/不唯一、非法递归布局，或 `void` 出现在非结果位置；
2. function 无入口 block、入口 block 带参数、block 缺失 terminator 或有多余 terminator；
3. block target 不存在、branch 条件不是 bool、边参数数量/类型不匹配；
4. value 定义缺失/重复、value metadata 与其实际定义位置不一致、跨函数使用或不被支配；
5. `add`、`cmp.eq`、`load`、`store` 的 operand/result 类型不匹配；
6. direct call 目标不存在、参数数量/类型不匹配或结果与 void/non-void 签名不符；
7. Block call callee 不是 Block typed value、签名参数引用无效、参数数量/类型不匹配或结果与签名不符；
8. return operand 与函数结果不匹配，void function 返回值或 non-void function 缺少返回值；
9. 文本含未知类型/opcode、非法 ID 顺序或超出数值范围的整数。

当前切片的 pointer 只允许指向已定义且非 void 的类型；load/store 的 element 类型必须与结果/值一致。上述清单只覆盖切片已有构造。目标阶段 verifier 还必须分别验证 class/protocol identity 与 owner/linkage、selector 到稳定 vtable 槽的静态 dispatch、Block capture 与调用签名、ARC strong/weak/borrowed 操作及路径结算、checked EH 控制流、defer/finally 清理顺序、async 状态转换和 target layout。每项语义须在 lowering 前保持显式并有负例；不得把它们当作与 Tuzo 无关的“未来优化”。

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

1. 整数源类型/运算见 §8.5；浮点/复数、指针算术、aggregate layout 与 atomic/volatile 操作仍需独立契约及显式 target layout。
2. 函数 identity、声明/定义与 effects/ABI 属性边界见 §8.3；具体 calling-convention/attribute 矩阵及编码仍待设计。
3. Tuzo object model、owner metadata、静态派发与 slot 的语义规则见 §8.4；稳定 schema 编码仍待设计。
4. Block 签名、capture 快照/byref cell、escape/lifetime 与资源结算见 §8.6–§8.7；具体 ABI、capture schema 与目标 copy/dispose 映射仍待设计。
5. ARC ownership、路径结算与清理优先级见 §8.7–§8.8；runtime 原子性/内存序与目标 API 映射仍属运行时契约。
6. checked EH、cleanup 全序、首版不可取消 NPTask 与 await 所有权见 §8.8；EH/async schema、状态机和 runtime lowering 仍待设计；不支持的目标能力必须拒绝。
7. provenance 必须可追溯，debug variable mapping 独立且可 unavailable，见 §8.9；序列化、调试格式和 sidecar/build identity 细节仍待设计。

每项契约必须给出对象模型、文本表示、阶段 verifier 不变量、lowering 义务、后端义务和正负样例，之后才能进入相应实现。不得用“保留任意字符串”、backend payload 或隐式 C 行为绕过 schema。

**冻结状态**：§8.3/§8.4 identity 与调用 contract、§8.7/§8.8 cleanup/异常/任务所有权、§8.6/§8.7/§8.8 Block 与跨挂起保活的源语义决议已在本轮收敛；target ABI、runtime 与 debug 投影，以及 TUIR schema 本身不因此自动冻结。Target-specific 名字编码、Block descriptor、ARC runtime calls、DWARF 版本与 location 编码属于后续映射选择，只要不改变已冻结语义即可留给 backend.

跨章节重复事项由语义所有者维护：Block capture 的资源结算由 §8.7 负责；任务完成/失败与 await ownership 由 §8.8 负责；区域清理顺序由 §8.8 负责。未完成目标映射的后端能力必须拒绝或显式标为不支持，不得用弱化行为冒充完整 TUIR 语义。

### 8.3 函数与 module linkage 契约（identity/effects 边界已审定；schema 待设计）

本节只定义函数符号与 module 声明解析契约。类 owner、vtable、selector 槽位和 metadata 属于 §8.4 Tuzo object-model 契约，不在此重复展开。下列 identity 与声明职责为已审定决议；语法、linkage 属性枚举、跨语言 ABI 兼容矩阵仍未冻结。

**对象模型**

- function declaration 与 definition 是同一 symbol 的两种实体状态：声明有规范签名及 linkage 属性、无 body；定义有相同 identity/signature 并携带 body 与来源。一个 symbol 可在多个 module 中被声明、在链接输入集合中至多有一个强定义；递归/前向调用按 identity 引用，不依赖文本定义顺序。弱定义、common、alias 等选择规则不在本契约中定义.
- Callable contract 包含源级参数/结果类型、variadic 属性及 `may_throw`/`may_suspend` 效果；这些效果必须在声明与定义间完全一致，并由调用点验证。Effects 不属于 external symbol identity，也不单独改变目标 ABI；若某 ABI 属性确实改变调用约定、参数/结果传递或符号解析，则它是独立的 ABI/linkage 属性，必须进入声明兼容检查及 ABI lowering，但仍不改变源级 symbol identity。不得把 `async` 的返回任务语义误当作仅有 `may_suspend`：其 `NPTask<T>` 结果类型本身就是 callable contract 的一部分.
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

### 8.5 整数类型与整数运算契约（源语义已审定；扩展与 schema 待设计）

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
type %t1 = u32            # 显式定宽
%v1 = sext %v0 : c_char -> c_int
%v2 = zext %v1 : c_int -> u32
%v3 = add %v2, %v2 : u32
%v4 = sdiv %v1, %v0 : c_int
%v5 = icmp.slt %v1, 0 : c_int -> bool
```

示意只说明三件事：源/目标类型都显式、转换是独立操作、运算按 signedness 区分。它不冻结具体类型拼写、语法或是否允许 `c_char` 这类种类名。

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
| 整数转 bool | target-neutral verifier / lowering | 非 0 → 1，不直通 | `bool_conversion_normalizes` | 待 opcode |
| target-neutral 延迟 | target-neutral verifier | 无 target 时不声称已验证宽度性质 | `targetless_skips_width_checks` | 待 target 字段 |
| 宽度 lowering | lowering | 无 target 拒绝执行 | `width_lowering_requires_target` | 待 lowering |
| 后端补全 | backend | 不静默插入提升/截断 | `backend_no_implicit_promotion` | 待 backend |
| v0.1 回归 | verifier | 实验切片 i32 行为不变 | 既有 round-trip/verifier 测试 | 已覆盖 |

当前唯一落地的检查是 `crates/ir/src/lib.rs` 的 `rejects_add_with_non_i32_operand`：v0.1 只有 `i32`，因此用“拒绝 `bool` 操作数”代理验证“不自动插入转换”。其余测试待类型/opcode schema 扩展后落在 `crates/ir` 与 `crates/ir_builder` 的内联单测，稳定后再补 `tests/` 集成 fixture。

### 8.6 Block 契约（语义边界已审定；schema/目标 ABI 待设计）

本节定义 Block 类型身份、literal/capture、调用与生命周期在 TUIR 中必须保留的语义。async Block 的挂起/恢复与任务状态机属于 §8.8；对象 ARC ownership 的通用规则属于 §8.7，本节只规定 Block 自身必须显式化的部分。

**现状边界**：v0.1 切片只有 Block 值类型与 `call.block`，可验证“已存在 Block 值的调用”；没有 Block literal、capture 环境或闭包构造（§3.5）。当前 C 后端直接发射 Clang `^` block 语法并把 `__block` 捕获重写交给生成 C，freestanding runtime 仅声明 `_Block_copy`/`_Block_release`；这些是现有实现事实，不是 TUIR schema。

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

**目标映射待实现项**

- schema 中 capture source、ownership、lifetime、escaping region 与共享 cell 的精确编码；builder 输入自由变量映射的来源与校验方式。
- strong/weak/unretained 捕获在各目标上的 copy/dispose lowering，以及 `__block` cell 持有被捕获对象时的析构规则，须服从 §8.7 的逐路径结算决议。
- 目标 Block ABI/runtime 能力描述及其与非逃逸栈表示、堆提升和函数指针互操作的映射。
- async Block/NPTask 状态机按 §8.8 处理：capture 活跃值进入任务帧，任务完成/失败结算；首版无取消。
- 块指针 ivar 的现有解析缺口（NPTimer/NPNotificationCenter 以 `id` 存储再强转）只是实现限制，不进入语义模型。

### 8.7 ARC 契约（ownership 与区域交互已审定；schema/runtime ABI 待设计）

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
- **dealloc 合成**：Tuzo 当前规则是仅当类没有用户定义的 `dealloc` 时合成；按声明逆序结算本类拥有型 ivar，weak storage 在销毁前失效/注销。现有实现只自动处理特定单级对象指针，排除 `NPObject **`、函数指针、Block 与 C 标量指针；这是现行支持边界，目标 schema 必须显式标明可自动管理的 storage 类型，不应由指针拼写猜测。存在用户 `dealloc` 时不叠加当前合成释放规则；未来若引入显式析构链，须另行定义互操作契约。MRC 模式下不产生 ARC 合成释放。
- weak 引用在存储时注册、覆盖或销毁时注销，目标销毁时归零；对归零 weak 的读取得到 `nil`。weak 只适用于对象指针。
- MRC 是模块级模式：启用 MRC 的 module 不携带 ARC 操作；verifier 不得把 MRC 代码按 ARC 路径结算。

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
- dealloc 验证：合成与用户 dealloc 互斥；ivar 释放顺序为声明逆序；排除类型不得被当作 owned 对象释放；MRC 模块不得出现合成释放。
- lowering 必须保留求值顺序与结算点，不得跨调用、异常边或清理边重排 release；不得根据方法名以外的启发式补插 retain/release。
- 后端只消费显式 ownership 与 ARC 操作；运行时函数名与 weak 表实现属于目标 ABI，不得反向定义源语义。

**正负样例（草案）**

- 正例：`id x = [[C alloc] init]; use(x);` 在最后一次使用之后、作用域退出时 release。
- 正例：`return x;` 转移所有权，该路径不再 release。
- 正例：`return [x autorelease];` 通过 pool 转移。
- 正例：`return [x text];` 先求值返回值，再结算该退出路径上 `x` 对应的 +1；若返回值或其他别名另有独立保活，结算 `x` 不撤销该独立保活。
- 正例：weak ivar 在目标销毁后读取为 `nil`。
- 负例：只在一条分支 release，另一条路径泄漏 → 路径结算拒绝。
- 负例：先 release 再求值读取该值的返回表达式 → 顺序验证拒绝。
- 负例：release borrowed 值、重复结算同一 +1，或通过无独立保活的别名在对象销毁后访问 → 拒绝。
- 负例：合成 dealloc 与用户 dealloc 同时释放同一 ivar → 拒绝。
- 负例：对非对象存储 weak、或跳入嵌套作用域第一条语句之后 → 拒绝。

**边界决议与待实现项**

- `borrowed`、`weak`、`autoreleased` 与 `unretained` 是不同状态；`unsafe_unretained` 映射为无保活保证的 `unretained`，不得映射为 borrowed。`autoreleasing` 是调用边界上的临时写回约定，不是可跨任意存储传播的 ownership 类别；在 ABI 属性契约完成前，builder 遇到此类参数必须拒绝。`ns_consumed`/`ns_returns_retained` 等外部属性须由前端归一为显式 transfer/ownership，不能留给 backend 猜测；未支持属性拒绝。
- legacy EH 是显式弱保证模式：TUIR 必须标注 module 的 EH mode；启用 legacy 时，不允许跨帧异常越过含需清理资源的帧，除非调用者显式接受该既有弱保证并将其作为编译配置记录。不得把 legacy module 声称为 checked-equivalent。首个完整 TUIR verifier 默认拒绝此类跨帧路径。
- 引用计数操作的并发/内存序属于 runtime contract，不改变 ARC ownership 语义；在 Tuzo 单线程协作 async 下，不因挂起自动要求原子 retain/release。需要跨线程共享对象的目标能力必须有显式 runtime/ABI 契约；当前 TUIR 后端若无法保证对象模型要求，拒绝该能力，不得由 host 原子实现偶然决定语言语义。
- 全局/静态拥有型 storage 的 +1 由 module 生命周期持有，在进程/运行时终止时结算；若目标没有可验证的终止清理机制，则其资源视为进程期常驻，不得伪造逐作用域释放。intern 表持有独立的表级 +1，条目移除/表销毁时结算；借由 intern 返回的引用不取得表项所有权，除非前端另显式 retain。
- Block capture 的 capture mode 决定其存储语义；capture ownership 决定是否为环境建立独立 +1。Block dispose 必须逐项结算其实际持有的捕获资源，不能把 Block copy 等同于对象 retain，也不能重复结算外部独立 +1。精确编码与目标 copy/dispose helper 是 schema/ABI 工作，不改变该规则。
- async 跨挂起保活的拥有型值归任务帧；完成或失败的路径各自结算一次。首版不可取消，因此不存在取消清理路径；取消不能由 backend 私自模拟。NPTask 句柄的 await consume/borrow 规则由 §8.8 固定。

### 8.8 控制流效果契约（源语义已审定；schema 与 lowering 待设计）

本节定义异常（`@throw`/`@try`/`@catch`/`@finally`）、作用域清理（`@defer`）与 async 挂起/恢复在 TUIR 中必须保留的效果语义。ARC 资源结算规则见 §8.7，Block 捕获与 async Block 的构造见 §8.6，函数签名与 linkage 见 §8.3。目标运行时 API、setjmp 布局、任务结构体布局与调度器策略属于目标 ABI/lowering，不由本节规定。

**现状边界**：checked 后端把 `@throw` 降为错误标志赋值加提前返回，在每个调用点后插入 guard，`@catch` 按 isa 匹配并清零标志，`@finally` 落在自然汇合点；该降级发生在 ARC 之前。checked 当前还限制 `@throw` 只能作为整条语句，且块字面量内不得 `@throw`；这些是能力边界，不是目标语义。legacy（sjlj）后端保留 setjmp/longjmp，`@finally` 以独立的提前返回 splice 实现；跨帧 throw 会跳过中间帧的 ARC/defer/finally 清理，这是已记录的非完全异常安全模式。`@defer` 注册到最内层 compound，按 LIFO 在该块每次退出时执行（自然结束、任意深度的 `return`、离开该块的 `break`/`continue`、同函数 `@throw`），循环体每次迭代重新注册；当前限制是 defer 体内不得 `return`/`break`/`continue`/`@throw`，且不作捕获或复制。async 以 `async` 签名能力与显式 `await` 挂起点降级为任务状态机，跨挂起点的局部提升到任务帧；legacy 的 `jmp_buf` 不能跨挂起存活，因此跨 `await` 的 `@try` 在该后端被拒绝；spawn 句柄所有权与取消语义尚未冻结。以上均为实现事实与能力边界，不是 TUIR 语义定义。

**效果模型**

- 可调用体携带两个正交效果：`may_throw`（可能以异常退出）与 `may_suspend`（可能挂起）。源级 async 声明与方法体的 `@await` 对账遵循 `async_nptask_plan.md`：async 方法体没有 `@await` 是错误；IR 的 `may_suspend` 则表示可能挂起，不要求每条执行路径都实际挂起。优化后挂起点可被消除，但不得据此更改公开 callable contract。效果是签名契约的一部分：函数体不得产生未声明效果，调用点必须按被调方效果履行义务。Effects 不参与 external symbol identity；会改变调用约定、参数/结果传递或链接的 ABI 属性独立记录并参与声明兼容检查（§8.3）。
- 异常是携带值的显式退出，不是“任意控制转移”或 C `longjmp` 语义。Typed IR 必须把可能失败的操作表示为带 normal/error 后继的显式边（或等价的可验证结构）；不允许把错误藏进返回值、全局标志或 backend payload 让后端猜测。未捕获异常必须终止于显式 terminator 或显式运行时失败边，不得是未定义行为。
- catch 绑定在 handler 执行期间是 borrowed 的 in-flight 值，不因捕获而获得 +1；rethrow 保持异常 identity。类型化 catch 按目标类型做 isa 匹配；不匹配时继续向外交付，而不是吞掉。lowering 必须保证 in-flight 值在 handler 完成前保持有效（可保留运行时保活），但不得因此把 catch 绑定计为 +1。
- **清理栈**：每个词法区域拥有有序清理项（该区域已登记的 defer 与拥有型资源结算），每个 `@try` 区域另有 finally 项。区域退出按最内层优先展开；每个区域中按 defer 逆登记序执行该区域内已登记的用户清理，离开 try 时先完成匹配 catch（若有）再执行对应 finally；用户清理完成后结算该区域拥有型资源。同区域与跨区域的次序都必须由语言契约及 IR 显式表达，不能依赖 C 语句顺序或代码生成时的偶然拼接次序。
- **throw 的展开上界**：throw 只展开从抛出点到捕获它的 handler 之间实际退出的区域；同一帧内未被退出的区域（handler 恢复执行后仍然有效的局部）不结算。若本帧无 handler，则展开整个帧并向调用方传播；跨帧传播在 checked 表示中是普通返回路径，在 legacy 中不得声称具有相同清理保证。
- **finally**：目标语义要求每次进入 `@try` 区域后，无论正常落出、catch 完成、`return`、`throw`、`break`/`continue`/`goto` 离开，finally 都恰好执行一次，且内层 finally 先于外层；不具备该保证的后端按下方能力契约降级或拒绝。catch 先于 finally；finally 完成后才离开受保护区域。finally 自身的退出覆盖待决结果：其中的 `return`/`break`/`continue`/`goto` 以该退出为准，其中的 `throw` 替换待决异常；待决异常链/抑制（chaining/suppression）当前不定义，若未来支持必须另行建模，不能靠后端偶然行为。
- **defer**：defer 在控制流实际到达注册语句时登记，条件未到达则不登记；执行栈与登记块相同，看到的是当时变量的当前值而非快照；同一块内按登记逆序执行；循环体每次迭代独立登记与展开；离开该块的所有路径（含跳出、return、throw）都执行其全部已登记 defer。本契约要求 defer 体自身不得退出或抛出，且任何 cleanup 都不得包含挂起点。defer 与 finally 都是用户可见 cleanup：对同一 try 区域，先执行该 try 的 catch（若匹配），再执行 finally；defer 按其词法区域退出顺序和登记逆序执行，finally 按 try 嵌套逆序执行，之后才结算对应区域的 ARC +1。遇到多个嵌套区域时，严格按由内到外逐区域展开；每个区域先完成其用户 cleanup，再结算该区域资源。defer 不得使异常逃出其执行体；finally 仍可按上一条规则抛出替代异常。两者都不得挂起；首版不定义异常合并/抑制或可恢复展开语义。当前实现对清理项之间的相对顺序未必全部满足此规则；实现未对齐前不得宣称符合该契约。
- **async 与挂起**：`await` 是显式挂起点，只允许出现在 async 上下文中。纯挂起不是异常，不触发 finally/defer/资源结算；区域清理只在真正退出该区域时发生。失败的 await 是错误边：它必须在挂起点后传播到最近 handler 或显式失败 terminator，不得被忽略。`throws` 与 `async` 相互独立，可同时存在。
- **跨挂起的状态约束**：挂起期间必须保持有效的值只能位于任务帧、拥有型存储或显式保活位置；不得把调用方栈地址、短期借用或未提升的临时量跨挂起点保存。跨 `await` 的 `@try` 要求后端具备可跨挂起保存/恢复的异常状态；不具备该能力的后端必须拒绝，不能把 `jmp_buf` 跨挂起使用。清理区域当前不得包含挂起点（cleanup 必须非挂起），以保证展开过程确定且不可重入。
- **任务结算**：被提升到任务帧的拥有型值在任务完成/失败的汇合路径结算，且每条路径恰好一次；首版任务不可取消，取消不是异常，也不建模取消边。NPTask 按 lazy 句柄语义：创建任务本身不执行；显式 start 或 await 驱动它，重复 await 句柄合法并读取缓存结果。await 当前表达式新创建的任务（async 调用或 async Block thunk）拥有并 consume 该任务；await 变量/字段等既存句柄不消费，仍可再次观察。未启动且被丢弃的任务不得静默当作已执行；其诊断及逃逸判定由源语言 checker 负责。任务失败在 await 处沿错误边传播；若失败任务从未被 await，首版不承诺异步错误自动浮出，checker/runtime 必须按现有 NPTask 契约诊断或显式终止，不能静默伪装成功。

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
- 首版不支持取消；NPTask 是 lazy、不可取消的任务句柄。新创建任务在同一 await 表达式中被 consume；已存在句柄的 await 不消费且可重复；未 await 任务的诊断由 checker 执行，async 失败只在 await 处传播，不承诺自动浮出。首版无 spawn/detach 语义，若源节点表达了脱离所有者的任务运行，builder 必须拒绝。
- legacy EH 的弱保证按 §8.7 处理；TUIR 默认只接受能满足路径清理语义的 checked EH。legacy 构建只有在显式记录弱保证并拒绝无法结算的跨帧资源路径时可接受，不得静默编译出清理缺失。
- Block capture/escape 的环境与资源结算遵循 §8.6/§8.7；跨挂起值按任务帧存活并在完成/失败汇合路径结算。模式匹配/switch 只要能保留这些显式边与 cleanup 次序即可使用，不能以语法 lowering 绕过验证。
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
