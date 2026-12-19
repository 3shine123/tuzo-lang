# Tuzo IR 与 LLVM 后端迁移计划

> 状态：设计计划，尚未开始实现 LLVM 后端。
>
> 本文定义从当前“Tuzo/C 前端 → C99 → clang”渐进演进到“Tuzo 自解析/自语义前端 → TUIR → C99 / LLVM IR 双后端”的边界、阶段、ABI 规则和验收标准。目标不是一次性重写前端，而是让每类源语言能力逐步由 Tuzo 解析、建模并进入 TUIR；在过渡期，能力矩阵必须准确标记尚未建模且仍由 C 编译器兜底的部分。C99 与 LLVM 后端长期并行维护；C99 同时承担嵌入式工具链集成、差分测试和无 LLVM 开发库环境的构建路径。裸机支持是目标平台、链接和运行时能力，不以 C 后端为必要条件。
>
> 相关事实来源：
>
> - `docs/plans/architecture.md`：当前 Tuzo 语义、vtable、owner、multi-TU 和 ABI 规则。
> - `docs/plans/source_locations_debug_lsp_plan.md`：SourceSpan、source map、`#line` 和调试适配现状。
> - `AGENTS.md`：C 兼容性原则、pipeline 顺序、跨平台和验证纪律。
- `docs/plans/tuir_spec.md`：TUIR schema、来源模型、verifier、dump 和 lowering 边界；实现前必须先冻结。

## 1. 目标与非目标

### 1.1 目标

1. 保留 Tuzo 的 C 互操作目标：C 代码仍由 Tuzo 自己的 lexer/parser/semantic pipeline 解析和检查，不把 C 代码重新交给 clang 作为唯一语义前端；语言扩展与兼容边界按明确决策记录。
2. 保留 Objective-C 风格语法和 Tuzo 自己的静态语义：消息发送继续在编译期解析为静态 vtable 槽位，不引入 `objc_msgSend`。
3. 增加一个以 Tuzo 语义为中心的中间表示，供 C99 和 LLVM 两个后端使用。C 前端参考实现与 TUIR lowering 分离：chibicc 可帮助校对 C declarator/type/表达式规则，但不提供可直接复用的 Tuzo IR；从 Tuzo AST/HIR 到 TUIR 的适配器、来源信息和 verifier 由 Tuzo 独立实现。
4. 增加 LLVM IR 后端，最终支持：
   - 原生 LLVM 优化流水线；
   - 直接生成 DWARF 调试信息；
   - Tuzo 源级函数、方法、局部变量和类型信息；
   - 更可靠的 async frame、ARC、EH 和表达式位置描述。
5. 保留现有 C 后端作为：
   - LLVM 后端早期的正确性 oracle；
   - C ABI/legacy 集成路径；
   - freestanding 和没有 LLVM 开发库的平台上的 fallback；
   - 生成代码可读性和跨编译器回归基线。
6. 让 C 与 Tuzo 的边界稳定、可文档化、可测试，而不是把内部 LLVM 符号直接暴露成公共 API。

### 1.2 非目标

本计划不承诺：

- 一次性重写整个 C 前端；
- 将 Clang/LLVM 当作 Tuzo 前端的运行时解析器或语义代理；
- 未经许可证审查直接复制 Clang/LLVM 源码；
- 立刻删除 `crates/codegen`；
- 引入 Objective-C runtime 或 `objc_msgSend`；
- 在第一个 LLVM 里一次实现完整 C23、全部 Clang target extensions 和全部平台 ABI；
- 让 LLVM 自动替 Tuzo 解决语义、ARC、vtable 或 async 设计；
- 在没有最小可运行 LLVM slice 之前改写 Foundation 全部构建脚本。

## 2. Objective-C 方法模型：借鉴什么，不照搬什么

用户所说的“学习 Objective-C 方法名”，重点不是把当前 Tuzo 名字改成 Rust 风格，而是理解 Objective-C 如何区分源级方法、selector、实现入口和调试显示名。

### 2.1 Objective-C 的四个不同概念

以源代码为例：

```objc
@interface Widget
- (int)compute:(int)x with:(int)y;
+ (id)make;
@end
```

Objective-C 中至少有四个不同层次：

| 层次 | 示例 | 作用 |
|---|---|---|
| 源级方法声明 | `-[Widget compute:with:]` | 人和编译器前端识别的方法身份 |
| selector | `compute:with:` | 方法名本身，包含所有冒号；运行时消息查找的键 |
| 实现入口/IMP | 某个编译器和 ABI 生成的函数符号 | 实际执行方法体的机器代码入口 |
| 调试显示名 | `-[Widget compute:with:]` | 调试器、崩溃报告和 IDE 显示给人的名字 |

实例方法 `-` 与类方法 `+` 是不同的方法种类。selector `compute:with:` 不包含 `-` 或 `+`，因此实际方法身份通常需要同时携带：

```text
(receiver class, method kind, selector)
```

不能只用 selector 字符串作为全局唯一方法身份。

### 2.2 Objective-C 的关键设计是 selector，不是某一种符号拼写

Objective-C 生态可以使用运行时 selector 表和 IMP 表，把：

```text
-[Widget compute:with:]
```

映射到一个实现入口。不同平台、runtime、编译器选项和链接模式下，底层符号拼写可能不同。调试器显示的 `-[Widget compute:with:]` 也不应当被误解为目标文件中唯一、必须照抄的链接符号。

Tuzo 应学习的是：

1. selector 保留完整冒号：`compute:with:`；
2. 方法种类独立记录：instance/class；
3. owner class 独立记录；
4. 源级显示名与链接名分离；
5. 调试器可以按源级方法名设置断点；
6. C 通过生成的 bridge header 调用完整分段名称加 `_bridge` 的 wrapper；wrapper 隐藏 `SEL` 和实现入口的其他细节，只接收 receiver 与源方法参数。目标语义是 receiver-vtable 派发并遵循 Tuzo 的 override/nil 规则。

Tuzo 不照搬的是：

1. 不引入 `objc_msgSend`；
2. 不把 selector 作为运行期全局动态派发的唯一实现机制；
3. 不依赖 Objective-C runtime 的类注册和 IMP swizzling；
4. 不把 Objective-C 的平台 ABI 当作 Tuzo 的 ABI。

### 2.3 Tuzo 的方法身份

Tuzo 方法的规范身份定义为：

```text
MethodId {
    owner: TypeId,
    kind: Instance | Class,
    selector: SelectorId,
    signature: FunctionTypeId,
    specialization: Option<GenericArgs>,
}
```

例如：

```text
owner         = TestGeneric::Max<int>
kind          = Class
selector      = max:b:
signature     = (int, int) -> int
specialization= <int>
```

selector 必须保留完整冒号，不能用“去掉所有冒号后的字符串”作为唯一语义身份。当前代码生成中去冒号的名字适合 vtable member/index 和某些 C 辅助名，但 IR 必须保留原始 selector。

### 2.4 命名基线：以根目录 NAMING.md 为准

实现符号沿用 `NAMING.md` §5.1，不另起一套 `tuzo_impl_v1_`、长度编码前缀或扁平公开方法 ABI。LLVM 后端的加入不要求改名：LLVM 能表示现有 `$` 分段符号；平台对象格式修饰由后端处理。

当前规则：

| 段 | 含义 |
|---|---|
| `N_name` | 一层命名空间 |
| `F_name` | 命名空间自由函数 |
| `CL_name` | 方法所属类 |
| `IM_base` | 实例方法 selector 首段 |
| `CM_base` | 类方法 selector 首段 |
| `A_n` | selector 的冒号总数，零参数也有 `A_0` |
| `A_label` | 第二个及以后参数的 selector 标签，空标签保留为空 |

各段用单个 `$` 连接；实现符号不添加 `tuzo_`。原始下划线保留，形参变量名不参与符号。普通全局 C 函数和 `main` 保留原名。类型、metadata、selector 常量仍遵循各自既有规则，不因为方法符号改变而统一改名。

当前 C bridge 按 `NAMING.md` §10 生成外部 wrapper：名字为 §5.1 完整方法实现符号加 `_bridge`，例如 `CL_Container$IM_sum$A_2$A_with_bridge`；原方法实现符号保持不变。C 端只传实例 receiver 和源方法参数，wrapper 经 receiver vtable 派发，遵循 override 和 nil 语义，并隐藏 `_cmd`；类方法绑定命名类对象。定义由请求桥接输出的 owner/specialization TU 发射，头文件只声明。独立 C 调用方回归覆盖 override、nil、类方法、checked EH 和 TU 内符号冲突。variadic wrapper 及最终结构化泛型身份编码仍未实现。

#### Tuzo 原写法、实现符号与 C wrapper

以下方法实现链接名来自当前 `NAMING.md` §5.1。非 variadic 方法的 `_bridge` 命名及简单参数 wrapper 已实现：

| Tuzo 声明身份 | 当前实现链接名 |
|---|---|
| 全局 `int add(int a, int b)` | `add` |
| `TestGeneric::hello` | `N_TestGeneric$F_hello` |
| `-[C hello]` | `CL_C$IM_hello$A_0` |
| `+[C hello]` | `CL_C$CM_hello$A_0` |
| `-[C hello:]` | `CL_C$IM_hello$A_1` |
| `-[C hello:add:]` | `CL_C$IM_hello$A_2$A_add` |
| `-[C hello:add:withB:]` | `CL_C$IM_hello$A_3$A_add$A_withB` |
| `+[C hello::]` | `CL_C$CM_hello$A_2$A_` |
| `-[A::B::C hello_world]` | `N_A$N_B$CL_C$IM_hello_world$A_0` |

例如 Tuzo 源码：

```tuzo
@interface Container : NPObject
- (int)sum:(int)a with:(int)b;
@end

@implementation Container
- (int)sum:(int)a with:(int)b {
    return a + b;
}
@end
```

方法体的 C 形态（省略元数据、ARC 和运行时定义）为：

```c
int CL_Container$IM_sum$A_2$A_with(NPObject *self, SEL _cmd, int a, int b) {
    return a + b;
}
```

C 头文件声明参数简单的 bridge wrapper；方法实现符号保持不变：

```c
int CL_Container$IM_sum$A_2$A_with_bridge(
    Container *self,
    int a,
    int b
);
```

其概念实现如下（实际生成代码还需按 Tuzo ABI 处理 ARC、异常和派发）：

```c
int CL_Container$IM_sum$A_2$A_with_bridge(
    Container *self,
    int a,
    int b
) {
    SEL cmd = tuzo_sel_register_name("sum:with:");
    return CL_Container$IM_sum$A_2$A_with(
        (NPObject *)self,
        cmd,
        a,
        b
    );
}
```

C 调用方只需传 receiver 和源方法参数：

```c
#include "container_bridge.h"

int total(Container *container) {
    return CL_Container$IM_sum$A_2$A_with_bridge(container, 10, 20);
}
```

命名关系：

```text
Tuzo 方法：       -[Container sum:with:]
实现入口：         CL_Container$IM_sum$A_2$A_with
C bridge 入口：    CL_Container$IM_sum$A_2$A_with_bridge
C 实际调用：       CL_Container$IM_sum$A_2$A_with_bridge(container, 10, 20)
```

两者是不同函数符号：实现入口保留现有 ABI；`_bridge` 明确表示 C 适配层，隐藏 `_cmd`，并只暴露 receiver 和源参数。wrapper 名仍完整编码类、方法种类、selector 基名、arity 和各标签。当前 `_bridge` wrapper 按 receiver 动态 class 的 vtable slot 派发，并遵循 override 与 nil-message 规则；类方法绑定命名类对象。生成头和 TUIR 函数签名必须保持一致。

对类方法，假设 Tuzo 声明：

```tuzo
@interface Counter : NPObject
+ (int)add:(int)a to:(int)b;
@end
```

对应符号和 C 调用形式为：

```c
/* 类方法实现入口，由编译器生成。 */
int CL_Counter$CM_add$A_2$A_to(
    NPClass *self,
    SEL _cmd,
    int a,
    int b
);

/* C bridge 入口，隐藏 SEL；绑定 Counter 类对象。 */
int CL_Counter$CM_add$A_2$A_to_bridge(int a, int b);

int sum = CL_Counter$CM_add$A_2$A_to_bridge(10, 20);
```

类方法 wrapper 将接收者绑定为 `&TUZO_CLASS_$_Counter`。如果将来需要由 C 调用者传入动态 class receiver，应另行设计明确的 API。

`$` 是 GNU C identifier extension，支持目标需使用接受该扩展的 C 工具链；不能声称严格 ISO C 编译器均接受此头文件。生成头应提供 `SEL`/selector 所需 runtime 声明，不要求 C 用户手工构造 selector 结构。

当前代码生成器已输出完整分段实现符号加 `_bridge` 的外部包装，并检查 checked EH；头文件只提供声明，定义由 owner TU 发射。variadic wrapper、最终泛型身份编码和全域跨 TU 冲突诊断仍待后续完善。

### 2.5 安全性判断与待加固边界

这套分类分段设计有实际价值，不应退回 `TestGeneric_Max_int_class_max_b` 那种纯扁平拼接。例如 `A::B` 与单个命名空间 `A__N_B` 的编码不同，`foo` 与 `foo:` 由 `A_0`/`A_1` 区分，同名 +/- 方法由 `IM`/`CM` 区分。

但当前实现符号规范不能宣称对所有合法声明全域无碰撞，根目录文档已明确指出：

1. 源码名称允许 `$`，原样输出会和段分隔符混淆；需定义可逆转义或其他结构化编码，并处理转义标记本身。
2. 泛型名称仍有扁平化规则，不能仅凭 `Max_int` 断定原名是 `Max<int>` 还是名为 `Max_int` 的普通类；需保存结构化特化身份。
3. metadata、selector 常量和 slot key 有自己的派生规则，不能只加固实现函数名后就宣称所有生成符号安全。
4. `_bridge` 名在完整方法身份无碰撞时可与实现符号明确区分；仍需检测其与全局 C 符号、其他 bridge 和编译器生成函数的外部链接冲突。
5. 当前 `$` 分段方案对常见无泛型名称保留了结构信息，但源码 `$` 转义与泛型类型身份仍未定稿；在这两项补完前，不能承诺实现名及其 `_bridge` 名对所有合法 Tuzo 声明无碰撞。

泛型目标示意（未实现、非当前 ABI）：

```text
Max<int>        → T_Max$G_1$B_int$E_G
Max_int         → T_Max_int
Max<float>      → T_Max$G_1$B_float$E_G
Pair<int,float> → T_Pair$G_2$B_int$B_float$E_G
```

`G_n` 标记类型参数个数，`B_` 区分 builtin type，`E_G` 结束该层参数列表；嵌套泛型递归使用同一结构。这个具体拼法需和 `$` 转义一起经 roundtrip、历史 ABI 兼容及跨 TU 测试后冻结，不应现在当作已采纳编码。

决策：**保留现有分类分段风格，在独立规范中补足这些边界，并以 roundtrip、反例和跨 TU 测试验收。** 任何改变现有链接名的转义/泛型编码都属于 ABI 变更，须显式版本化并重建 Foundation、对象库和桥接头；不在 LLVM 后端里单方面换名。

C 公共包装可以继续可读，但不能把它当作所有 Tuzo 实体的自动唯一编码。有歧义的导出必须定位报错，要求明确别名映射；显式别名语法/manifest 仍待设计，不假定当前已存在 `@export_name`。

### 2.6 C 互操作与调试契约

- **实现符号**：C 与 LLVM 后端使用同一符号身份和既定分段规则。`$` 是 GNU C 标识符扩展，不能承诺包含这些声明的旧 bridge header 适用于所有严格 ISO C 编译器。
- **C bridge 现状**：C 头声明完整分段方法实现符号加 `_bridge` 的外部 wrapper；实例 wrapper 只接收 receiver 和源方法参数，类方法绑定命名类对象，定义由 owner TU 发射。GNU `$` identifier extension 是目标 C 工具链要求，不能承诺严格 ISO C 编译器兼容。
- **C bridge 约束**：variadic wrapper、最终泛型身份编码和全域跨 TU 冲突诊断仍待完善。
- **调用语义**：默认 wrapper 表示正常 Tuzo 方法调用，应按 receiver 的 vtable 派发并遵循 nil-message 规则；不能直接调用 owner 的实现而绕过 override。类方法 wrapper 绑定静态类 receiver；若将来需要动态 class receiver，另行定义 API。
- **目标 ABI**：两后端统一 target/layout、aggregate 传参与返回、variadic promotion 和调用约定。LLVM `ccc` 不会自动替前端完成所有 C ABI lowering。
- **所有权**：C 不执行 ARC；头文件和 manifest 必须记录借用/consume、结果 +0/+1 及 retain/release 使用方式。
- **异常**：当前 checked EH bridge 在调用后检查 flag，未捕获异常走 uncaught-abort；不允许静默吞异常。可恢复 status/error-out API 另行设计。
- **定义归属**：`_bridge` wrapper 是独立外部入口，定义由 owner TU 唯一强发射；头文件仅声明，不生成 `static inline` 实现，避免各 client 各自定义或绕过同一派发语义。泛型特化遵循实例化归属规则。
- **调试**：源级显示名使用 `-[Class selector:]` / `+[Class selector:]`；LLVM debug metadata 的 linkageName 使用实际分段符号。调试显示不要求改变链接 ABI。
- **demangler**：保留 namespace、owner、kind、arity、完整 selector；历史泛型扁平化已经丢失的信息不能凭名字猜回，必要时使用 manifest。

验收包括编码/解码、含 `$` 和下划线的名称、空 selector 标签、泛型/普通类同名反例、bridge 冲突、C↔Tuzo 链接执行、多 TU、返回 aggregate、ARC 和 EH 边界。跨库未知的同名 C 导出仍由库命名空间和链接检查管理，不能承诺全生态绝不重名。

> 名称：Tuzo IR 的正式缩写为 **TUIR**，不扩成 Transitional 或 Semantic。crate 暂定 `tuzo-ir`。

## 3. 总体架构

### 3.1 目标 pipeline

```text
.tuzo/.htu + C include/import
  → Preprocessor
  → Lexer
  → CST
  → Parser
  → Elaborator
  → Binder / SymbolTable
  → Checker / Ownership / CFG
  → Tuzo IR (TUIR)
       ├─ C99 backend
       └─ LLVM backend
            → LLVM IR
            → LLVM optimization pipeline
            → object / bitcode / executable
```

`TUIR`（Tuzo IR）不是 LLVM IR 的简单 Rust 包装。它要保留 Tuzo 语义信息，使两个后端都能看到：

- `MethodId` 和完整 selector；
- owner 和 class metadata；
- vtable public/private segment；
- source span 和 synthetic origin；
- ARC ownership action；
- checked EH effect；
- async state/frame；
- C ABI boundary；
- 生成变量与源变量的关系。

### 3.2 现有 crate 的接入点

初始建议新增：

```text
crates/ir/
```

包名建议：

```toml
name = "tuzo-ir"
```

初始依赖只允许依赖基础语义类型：

```text
tuzo-cst
tuzo-ast
tuzo-symbol
```

`tuzo-ir` 不依赖 `tuzo-codegen`、LLVM、clang 或平台 linker。

后续可新增：

```text
crates/ir_builder/       # AST/HIR → TUIR
crates/llvm_backend/     # TUIR → LLVM IR/object
```

第一阶段不要把 `llvm-sys` 直接加进 `tuzo-ir`。LLVM 依赖必须隔离在 backend crate，避免 LSP、C backend 和纯前端测试被 LLVM 安装拖住。

### 3.3 Pipeline API

建议将 pipeline 中与后端无关的部分拆成：

```rust
pub struct SemanticUnit {
    pub ast: AstUnit,
    pub symbols: SymbolSnapshot,
    pub source_map: SourceMap,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lower_to_ir(
    unit: &SemanticUnit,
    options: &IrOptions,
) -> Result<IrModule, IrDiagnostics>;
```

后端统一使用：

```rust
pub trait Backend {
    type Output;
    type Error;

    fn emit(
        &self,
        module: &IrModule,
        options: &BackendOptions,
    ) -> Result<Self::Output, Self::Error>;
}
```

现有 C backend 可以先通过 adapter 接入，逐步把直接读取 AST/Cg metadata 的逻辑移入 TUIR builder。迁移期间允许存在旧路径，但新代码不能继续向 Cg AST 增加新的 Tuzo 语义特判。

## 4. Tuzo IR（TUIR）设计

### 4.1 设计原则

1. **类型安全**：不使用所有东西都是字符串的 IR。
2. **源位置一等公民**：每条用户语义指令都有 `SpanId`；synthetic 指令必须有 origin 或明确标记无 origin。
3. **显式控制流**：不要把复杂表达式依赖 GNU statement expression 表达。
4. **显式 ownership**：retain/release/borrow/consume 是 IR action，不靠后端猜。
5. **显式 vtable**：selector、slot、signature 和 receiver class 都是结构化字段。
6. **后端中立**：不出现 C 语法字符串、LLVM `ValueRef` 或 C 变量名作为语义真相。
7. **可验证**：IR 有 verifier，在进入 C/LLVM backend 前检查结构不变量。
8. **可调试**：IR 的变量、scope、source span、生成类别可导出为稳定 debug sidecar。
9. **可增量演进**：IR schema 版本化，测试使用结构化 dump，不比较指针地址。

### 4.2 Module 层

```rust
pub struct IrModule {
    pub schema: IrSchemaVersion,
    pub target: TargetInfo,
    pub source_files: Vec<IrSourceFile>,
    pub types: TypeTable,
    pub selectors: SelectorTable,
    pub classes: Vec<IrClass>,
    pub functions: Vec<IrFunction>,
    pub globals: Vec<IrGlobal>,
    pub externs: Vec<IrExtern>,
    pub debug: DebugTable,
    pub metadata: IrMetadata,
}
```

`IrModule` 表示一个编译单元或一个明确的 multi-TU link unit。不要把跨 TU owner 合并偷偷塞进普通函数列表；owner/weak/strong metadata 需要显式表达。

### 4.3 类型系统

初始类型节点：

```rust
pub enum IrType {
    Void,
    Bool,
    Integer { bits: u16, signed: bool },
    Float { bits: u16 },
    Pointer { pointee: TypeId, address_space: u32 },
    Array { element: TypeId, len: Option<u64> },
    Struct { layout: LayoutId },
    Union { layout: LayoutId },
    Function { params: Vec<TypeId>, ret: TypeId, variadic: bool },
    Object { class: ClassId, nullability: Nullability },
    Id { protocols: Vec<ProtocolId>, nullability: Nullability },
    Block { signature: FunctionTypeId },
    OpaqueExtern { spelling: String },
}
```

类型布局必须来自独立的 `LayoutId`，不能由 C backend 的字符串渲染结果反推。布局包含：

- size/alignment；
- field/ivar offset；
- base class layout；
- ABI pass/return classification；
- layout signature；
- source declaration span。

这直接承接当前 R4 `__layout_sig` 规则。

### 4.4 Selector 与方法

```rust
pub struct Selector {
    pub id: SelectorId,
    pub spelling: String,       // 完整冒号，例如 "setObject:atIndex:"
    pub parts: Vec<String>,
    pub arity: u32,
}

pub struct IrMethod {
    pub id: MethodId,
    pub owner: ClassId,
    pub selector: SelectorId,
    pub kind: MethodKind,
    pub signature: FunctionTypeId,
    pub link_name: LinkName,
    pub debug_name: DebugName,
    pub slot: Option<VtableSlot>,
    pub visibility: MethodVisibility,
    pub body: Option<FunctionBodyId>,
}
```

注意：`selector` 保留原始 `:`；`slot_name`、C field name 和 LLVM link name 是派生视图，不能反过来替代 selector。

### 4.5 Class metadata 与 vtable

```rust
pub struct IrClass {
    pub id: ClassId,
    pub name: QualifiedName,
    pub superclass: Option<ClassId>,
    pub layout: LayoutId,
    pub methods: Vec<MethodId>,
    pub public_slots: Vec<VtableEntry>,
    pub private_slots: Vec<VtableEntry>,
    pub owner: OwnerKind,
    pub metadata_linkage: Linkage,
    pub layout_signature: LayoutSignature,
    pub vtable_signature: VtableSignature,
}
```

规则：

- public segment 仍由共享 `.htu` 声明集决定；
- private segment 只在 owner TU 内追加；
- owner TU 生成 strong metadata；
- declaration-only client 生成 weak stubs；
- `__sig` 只覆盖 public segment；
- `__layout_sig` 继续保护跨 TU ivar layout；
- LLVM backend 不能因为 LLVM global/linkonce 行为而改变 R1-R4 语义。

### 4.6 Function 与基本块

```rust
pub struct IrFunction {
    pub id: FunctionId,
    pub name: QualifiedName,
    pub link_name: LinkName,
    pub debug_name: DebugName,
    pub signature: FunctionTypeId,
    pub linkage: Linkage,
    pub calling_convention: CallingConvention,
    pub params: Vec<IrParam>,
    pub blocks: Vec<IrBlock>,
    pub locals: Vec<IrLocal>,
    pub source: SourceOrigin,
}

pub struct IrBlock {
    pub id: BlockId,
    pub params: Vec<IrValueId>,
    pub instructions: Vec<IrInst>,
    pub terminator: IrTerminator,
    pub source: SourceOrigin,
}
```

第一版指令集至少需要：

```rust
pub enum IrInst {
    Const,
    Copy,
    Load,
    Store,
    Alloca,
    AddressOf,
    FieldAddress,
    ArrayAddress,
    Cast,
    IntegerOp,
    FloatOp,
    Compare,
    Call,
    VtableCall,
    DirectCall,
    Retain,
    Release,
    Autorelease,
    Phi,
    Select,
    DebugValue,
    SyntheticMarker,
}
```

terminator 至少需要：

```rust
pub enum IrTerminator {
    Return(Option<IrValueId>),
    Branch(BlockId),
    CondBranch { cond: IrValueId, yes: BlockId, no: BlockId },
    Switch { value: IrValueId, cases: Vec<(ConstValue, BlockId)>, default: BlockId },
    Unreachable,
}
```

### 4.7 消息发送

```rust
pub struct IrVtableCall {
    pub receiver: IrValueId,
    pub receiver_static_type: TypeId,
    pub owner_class: ClassId,
    pub selector: SelectorId,
    pub slot: VtableSlot,
    pub method: MethodId,
    pub args: Vec<IrValueId>,
    pub nil_behavior: NilMessageBehavior,
    pub source: SourceOrigin,
}
```

生成规则：

```text
[receiver selector:arg]
  → resolve receiver static class/protocol/unknown id
  → resolve selector + method kind
  → resolve vtable slot and exact function signature
  → emit IrVtableCall
```

LLVM backend 可以把它降为：

```text
load receiver->isa
load class metadata -> vtable
load slot
bitcast/call exact function type
```

或者在可证明 receiver 类型时做 devirtualization。无论是否优化，语义上都是 vtable dispatch，不是 `objc_msgSend`。

### 4.8 ARC ownership

ARC action 必须进入 IR：

```rust
pub enum OwnershipAction {
    Retain { value: IrValueId, reason: RetainReason },
    Release { value: IrValueId, reason: ReleaseReason },
    Consume { value: IrValueId },
    BorrowBegin { value: IrValueId, scope: ScopeId },
    BorrowEnd { value: IrValueId, scope: ScopeId },
    WeakLoad { slot: IrValueId },
    WeakStore { slot: IrValueId, value: IrValueId },
}
```

C backend 把它渲染成 runtime 函数调用；LLVM backend 把它发射为 runtime call、属性和必要的 lifetime marker。后端不能自行猜某个对象是否 owned。

### 4.9 checked EH

不要在 TUIR 中生成 `__tuzo_eh_flag` 字符串变量。表达为：

```rust
pub struct IrExceptionContext {
    pub flag: IrValueId,
    pub value: IrValueId,
    pub propagation: Vec<EhEdge>,
}
```

`@throw e` 变成显式控制流：

```text
store exception value
set exception flag
branch function exit/handler propagation block
```

C backend 仍可把它降成当前 checked 形式；LLVM backend 可以选择：

- 第一阶段保持 checked flag ABI，以确保语义一致；
- 后续在目标和 runtime 支持稳定后，评估 LLVM native invoke/landingpad，但不能改变 Tuzo 的可观察 EH 语义。

### 4.10 async

```rust
pub struct IrAsyncFunction {
    pub function: FunctionId,
    pub frame_type: TypeId,
    pub states: Vec<AsyncState>,
    pub locals: Vec<AsyncLocal>,
    pub await_sites: Vec<AwaitSite>,
}

pub struct AsyncLocal {
    pub source_name: String,
    pub type_id: TypeId,
    pub lifetime: StateRange,
    pub storage: FrameFieldId,
    pub debug_variable: DebugVariableId,
}

pub struct AwaitSite {
    pub id: AwaitSiteId,
    pub source: SourceOrigin,
    pub suspend_state: AsyncStateId,
    pub resume_state: AsyncStateId,
    pub awaited_type: TypeId,
}
```

第一版 LLVM backend 继续使用当前 runtime task/frame ABI，不先改 scheduler。改进点是：

- frame field 由 IR 显式定义；
- Tuzo 局部变量绑定到 frame field；
- await site 有稳定 ID 和 source span；
- debug sidecar 可以恢复逻辑 async 链；
- 后续再实现 LLVM coroutine intrinsic 或其他优化，不把运行时模型和后端优化绑死。

## 5. C 前端与 Clang/LLVM 的借鉴边界

### 5.1 选择方案 A

采用方案 A：

```text
Tuzo/C 前端：Tuzo 自己实现和维护
C/LLVM 优化：借鉴 Clang/LLVM 的架构和公开实现，使用 LLVM 作为后端基础
Tuzo 语义：由 Tuzo 自己定义
```

这意味着：

- lexer/parser/CST/AST 的语言契约仍由 Tuzo 维护；
- C 类型、声明符、表达式、控制流和诊断继续由 Tuzo pipeline 负责；
- LLVM 负责 IR、目标机、寄存器分配、机器码和标准优化基础设施；
- Clang 的优化/诊断/AST 设计可作为工程参考，但不是 Tuzo 的语义真相。

### 5.2 借鉴等级

| 等级 | 行为 | 计划处理 |
|---|---|---|
| A | 阅读公开文档、论文、源码结构和测试思路 | 允许，记录来源 |
| B | 使用 LLVM/Clang 官方库和 API | 允许，保留许可证和 NOTICE |
| C | 参考算法并用 Tuzo 代码重新实现 | 允许，注明参考来源，避免逐字复制 |
| D | 复制或修改具体源码文件 | 仅在许可证审查、版权头、修改说明和分发义务确认后进行 |
| E | 把 Clang 的实现当成 Tuzo 语言语义 | 禁止，必须经过 Tuzo 语义层 |

### 5.3 许可证和说明要求

LLVM/Clang 相关代码、库和生成工具进入仓库或发行包时，必须：

1. 保留 Apache License 2.0 with LLVM Exceptions 文本；
2. 保留原始版权和 NOTICE 要求；
3. 对复制/修改过的文件注明修改；
4. 在项目 NOTICE/第三方清单中列出 LLVM/Clang 版本和组件；
5. 检查 transitive dependencies 的许可证，不能只看 LLVM 主许可证；
6. 不声明 Tuzo 得到 LLVM/Clang 官方背书；
7. CI 检查发布包包含所需许可证文本；
8. 对纯参考实现也保留来源链接和版本记录，方便后续审计。

本计划不提供法律意见。正式发布前仍需按实际依赖、链接方式、复制文件和发行模式做许可证审查。

### 5.4 C 前端的分阶段实现

不要一开始宣称“完整 C 兼容”。先建立兼容性矩阵：

1. C99 核心：声明符、函数、struct/union/enum、数组、指针、函数指针；
2. C11：`_Generic`、原子、匿名结构和标准新增语法；
3. GNU C：`typeof`、statement expression、attributes、labels-as-values 等实际需求；
4. Clang extensions：blocks、builtins、target attributes；
5. 平台系统头和 ABI：Darwin、Linux、Windows 分别验收。

每个能力都必须有：

- parser test；
- semantic/type test；
- C backend output test；
- LLVM backend output/runtime test；
- plain C compatibility test（如果该语法属于 C 轨道）。

### 5.5 Clang 借鉴与实现边界

允许并鼓励参考本地 LLVM/Clang 源码（包括 Lexer、Preprocessor、Parser、Sema、AST、CodeGen）、文档、测试及运行结果，以理解算法、边界条件和兼容行为。参考 Clang 不改变实现责任：Tuzo 必须自行预处理、解析、建立作用域和类型、执行语义检查并生成 TUIR；Clang AST、`libclang`、Clang 驱动或外部 C 编译器不得成为 Tuzo 正式前端的语义来源。差分测试中的 Clang 是 oracle，不是 Tuzo pipeline 的一环：

```text
Clang/公开 C 编译器实现：规范、算法、边界案例和测试参考
tuzoc lexer/preprocessor/parser/sema：Tuzo 自己实现和维护
TUIR：唯一的 Tuzo 语义边界
C99 backend / LLVM backend：只消费 TUIR，不重新解释源码
```

优先参考顺序：

1. Clang Internals、C 标准、Clang language extensions 和 Blocks ABI 文档；
2. Clang 的 Lexer/Preprocessor、Parser/Sema、AST 和 CodeGen 测试；
3. chibicc、8cc 等小型 C 编译器，用于理解 declarator、类型转换、表达式实现和测试组织；它们的 AST/codegen 不能直接充当 TUIR schema 或 lowering；
4. LLVM backend 示例，用于 target layout、ABI lowering、debug metadata 和 object emission。

禁止把未经许可证审查的 Clang 源文件逐字复制进项目。若复制或修改第三方源代码，必须保留版权头、许可证和修改说明，并更新 `NOTICE` 与第三方依赖清单。参考算法后用 Rust 重写时，也要记录来源版本和对应测试。

### 5.6 C 前端自解析迁移顺序

当前 C 轨道仍允许明确标记的 passthrough，但新能力必须优先进入自解析前端和 TUIR。按依赖关系逐步推进；前端补齐与最小 TUIR/LLVM 切片可以并行，不要求先完成全部 C 兼容：

1. **预处理基础**：token、来源位置、`#define` object-like/function-like/variadic 宏、参数展开、字符串化、token paste、`#if` 条件、`#include` 搜索和 include guard；
2. **C 声明与类型**：typedef 作用域、声明符、函数指针、数组、限定符、attribute、struct/union/enum 和目标布局；
3. **C 表达式与语句**：整数常量、转换、指针、复合字面量、statement expression、GNU labels-as-values 和 `_Generic` 的受支持子集；
4. **Blocks**：`^` 语法、捕获变量、`__block`、逃逸、copy/dispose、ARC 规则和 block 调用 ABI；
5. **系统头边界**：先以标准头建立自预处理和自解析覆盖，再扩展平台 SDK 头；翻译单元内所有有效声明都参与作用域和语义分析，只有需要发射的实体进入可执行 TUIR，逐步移除 `cc -E` 类型探测；
6. **透传收口**：每一项仍未自解析的 C 语法必须有显式 feature 状态；C99 backend 可暂时保留兼容输出，LLVM backend 对没有 TUIR 表示的内容必须报清晰错误；
7. **裸机目标**：target triple、数据布局、freestanding runtime、启动入口、链接脚本、volatile/MMIO、内联汇编和无 libc 运行时分别验收。

每个能力按同一迁移门槛推进，不以 parser 接受作为完成标准：

```text
源码与 token 来源可追踪
→ Tuzo CST/AST 有结构化表示
→ Tuzo 作用域、类型和约束语义可独立判定
→ 需要执行的语义进入可验证 TUIR
→ C99 adapter 与 LLVM backend 分别正确消费 TUIR
→ 对应正例、负例、运行/ABI 差分测试通过
```

声明/类型、表达式/语句、头文件导入、Blocks 和 target ABI 可按依赖拆成小批次；TUIR core 的最小纵向切片可与前端工作并行，但任何未建模的可执行语义不得静默进入 LLVM 路径。每批在能力矩阵中记录 parsed、semantic、C99、TUIR、LLVM、passthrough 和验证证据；Clang 差分用于发现偏差，C 标准与 Tuzo 已冻结的语言决策负责最终裁定，未定义行为不作为要求两编译器一致的 oracle。

`#define` 的目标不是把宏定义本身变成运行时 TUIR 指令，而是让预处理器在进入 AST/TUIR 前完成语义等价展开，并保留定义点、调用点和参数展开的 SourceSpan。只有明确属于 C 轨道、尚未建模且需要交给下游 C 编译器的定义才可以暂时保留在生成 C 中。

C 头文件也不应长期依赖“调用外部 C 预处理器后扫描 typedef 名称”。短期可以继续作为兼容探测；中期应由 tuzoc 自己维护目标平台的声明导入、宏环境和类型环境，或者提供可缓存、可版本化的 header import artifact。系统头中无法安全导入的扩展必须明确列为 unsupported，而不是静默透传到 LLVM backend。

各阶段的验收表如下；以下均为待实施或待重新取证的目标，不代表当前能力已全部具备：

| 阶段 | 可验证产物 | 必须覆盖的反例或边界 |
|---|---|---|
| 预处理 | 宏展开 token 与来源映射测试，对受支持的标准/GNU 行为与 Clang 差分 | 递归抑制、空参数、`#`/`##`、重定义/undef 时序、跨文件宏、无效指令 |
| 声明与类型 | tuzoc 自解析头文件中的声明，AST/类型与目标布局可检查 | typedef 遮蔽、嵌套函数指针、匿名 aggregate、位域、packed/aligned |
| 表达式与语句 | AST → TUIR → C/LLVM 的行为一致性 | signed/unsigned、整数提升、短路副作用、指针运算；不把未定义行为当差分 oracle |
| Blocks | 捕获及生命周期模型进入 TUIR，C/LLVM 与 C Blocks caller 互操作 | `__block` 共享、嵌套捕获、逃逸、对象 retain/release、copy/dispose 和释放顺序 |
| 系统头 | 按 target/sysroot/语言模式建立头文件兼容矩阵 | Darwin/Linux/Windows 头文件扩展、builtins、缺失头、错误目标宏；停用外部 typedef 探测的测试 |
| 透传收口 | 逐项记录 parsed/semantic/TUIR/C/LLVM 支持状态 | LLVM 请求遇到不透明可执行 RawLine 必须定位报错；现有合法 C 路径不被新增检查破坏 |
| 裸机 | 明确 target 的无 libc 链接及模拟器或实机探针 | 启动入口、段布局、volatile/MMIO、汇编约束、编译器辅助函数和异常终止 hook |

共同门槛：复用现有 SourceSpan/SourceMap，解析一次供编译与 LSP 消费；新增或合成节点保留来源。每阶段执行项目规定的工作区、全量集成和受影响专项基线；跨平台或硬件无法验证时明确记录未验证项，不标为完成。先盘点已有实现，避免把现有宏展开或 Blocks 支持重写成另一条平行链。

参考入口：

- [Clang Internals Manual](https://clang.llvm.org/docs/InternalsManual.html)
- [Clang Blocks Language Specification](https://clang.llvm.org/docs/BlockLanguageSpec.html)
- [Clang Blocks ABI](https://clang.llvm.org/docs/Block-ABI-Apple.html)
- [LLVM Language Reference](https://llvm.org/docs/LangRef.html)

### 5.7 LLVM 依赖边界

LLVM 依赖只放在后端 crate，不进入 lexer、preprocessor、parser、checker、TUIR core、C99 backend 或 LSP 的默认依赖图：

```text
tuzo frontend + tuzo-ir + C99 backend   # 无 LLVM SDK 也能构建和测试
tuzo-llvm backend                       # 可选 LLVM SDK / llvm-sys / Inkwell
```

第一阶段可以让 TUIR 输出 textual LLVM IR，调用外部 `llc`/`clang` 做实验验证；正式后端再选择 `llvm-sys`、Inkwell 或稳定的 C API。LLVM 版本、target components、静态/动态链接方式和发行包策略必须在实现前冻结。LLVM 不负责解析 C 头文件、Blocks 或 Tuzo 语义，不能通过引入 SDK 来替代前端工作。

## 6. LLVM backend 阶段计划

### 阶段 0：架构冻结和基线

产物：

- 本计划文档；
- 当前 C backend 输出和运行结果的 baseline manifest；
- ABI 名称、selector、bridge header 的规范测试；
- LLVM 版本策略和可选依赖策略；
- §5.6 的前端能力矩阵：逐项记录现有解析、语义、透传、TUIR 和两后端支持状态及最小探针，作为后续迁移任务依据；
- 固定所参考 Clang/其他编译器的版本、源码路径和差分用例来源。

验收：

- `cargo test --workspace`；
- `./test_all.sh -j8`；
- Foundation、多 TU、EH、ARC、async 专项 suite 都记录 baseline；
- 现有生成 C 结果不变。

### 阶段 1：新增 `tuzo-ir` crate 和 IR verifier

范围：

- `IrModule`、类型表、函数、基本块、指令、terminator；
- `MethodId`、`SelectorId`、`ClassId`、`VtableSlot`；
- `SourceOrigin`、`SyntheticOrigin`、`DebugVariable`；
- IR schema version；
- verifier 和稳定 textual dump。

首批 IR 只支持：

```text
整数/浮点/指针
局部变量
函数参数和返回
load/store
算术和比较
条件分支
直接函数调用
return
```

验收：

- IR 单元测试；
- invalid IR 都被 verifier 拒绝；
- textual dump 不含指针地址；
- source span 可以回到 `.tuzo` 原文件；
- 不引入 LLVM 依赖。

### 阶段 2：AST/HIR → TUIR 最小纵向切片

输入：

```tuzo
int add(int a, int b) {
    int result = a + b;
    return result;
}
```

产物：

```text
tuzo-ir-dump app.tuzo
```

输出包含：

- function signature；
- blocks；
- locals；
- source spans；
- return value；
- debug variable identity。

验收：

- C backend 和 TUIR dump 结果可对照；
- `int add`、局部变量、分支、return 全部正确；
- parser/checker diagnostics 与现有 CLI 一致。

### 阶段 3：TUIR → C backend adapter

目标是让 C backend 尽量消费 TUIR，而不是直接从 AST/Cg metadata 取 Tuzo 语义。

范围：

- 普通函数；
- C 类型；
- struct/array/pointer；
- if/while/for/switch；
- 直接调用；
- C 外部声明。

验收：

- 新 C backend adapter 与旧 C backend 的 golden 输出或语义结果一致；
- 不改变 `#line`、bridge header 和现有 ABI；
- C 后端仍可单独构建。

### 阶段 4：LLVM 最小 backend

推荐实现选择：

- LLVM C API、C++ API 或 Rust bindings 只出现在 `tuzo-llvm-backend`；
- LLVM 版本固定在 workspace/构建文档中；
- 没有 LLVM 开发环境时，`cargo test -p tuzo-ir` 和 C backend 仍可运行；
- backend 生成 `.ll`、`.bc` 或 object，具体命令保持可测试。

范围：

- `add` 示例；
- `main`；
- integer/float arithmetic；
- branch/return；
- external C function declaration；
- target triple/data layout；
- object emission。

验收：

```text
.tuzo → TUIR → LLVM IR → object → executable
```

并验证：

- exit code；
- stdout；
- symbols；
- arm64 macOS；
- 至少一个非 macOS target 或明确记录不可用原因。

### 阶段 5：类型、布局和 C ABI

范围：

- struct/union/enum；
- array/pointer/function pointer；
- ABI return/argument lowering；
- C extern/import；
- `-emit-bridge-header`；
- `extern "C"` 等价的 Tuzo boundary policy；
- symbol visibility/linkage。

验收：

- C→Tuzo 自由函数；
- Tuzo→C helper；
- C→Tuzo bridge method；
- struct by value/pointer；
- variadic C function（若当前前端支持）；
- macOS/Linux/Windows calling convention 设计和至少目标实现。

### 阶段 6：类、vtable、selector 和 Foundation

范围：

- `IrClass`；
- owner/strong/weak metadata；
- public/private vtable segment；
- slot manifest；
- layout signature；
- instance/class method；
- nil message behavior；
- generic specialization；
- Foundation static library。

验收：

- `tests/multi_tu/` 全部通过 LLVM backend；
- `tests/strong_metadata/` 通过；
- `tests/multi_tu/18_lib_template` 和 `19_ptr_layout` 通过；
- selector 完整冒号、method kind 和 slot 不丢失；
- C bridge 调用实例方法和类方法都能工作；
- C backend 与 LLVM backend 输出行为一致。

### 阶段 7：ARC、EH、defer、pattern

顺序：

1. ARC retain/release/weak；
2. defer 出口；
3. checked EH 显式控制流；
4. pattern branch/bind；
5. legacy EH 兼容策略。

原则：

- ARC/EH 先进入 TUIR，再由 backend 发射；
- 不在 LLVM backend 里读取 C 文本猜 ownership；
- 生成的 release/guard synthetic 指令有 origin span；
- checked EH 的行为优先保持当前 runtime ABI；
- LLVM native unwind 是后续优化，不作为初版语义替换。

验收：

- `eh_diff`；
- `eh_matrix`；
- `arc_order`；
- `strong_metadata`；
- ASan/UBSan 或平台等价工具；
- throw、return、defer、ARC 交互路径。

### 阶段 8：Blocks 和 async

范围：

- block capture；
- `__block`；
- block ABI 边界；
- async frame；
- await state；
- task parent/await link；
- frame local debug variable；
- logical async stack metadata。

初版不改变 runtime scheduler。先将当前状态机语义结构化到 TUIR：

```text
AsyncFunction
  → FrameType
  → State0/State1/...
  → AwaitSite
  → ResumeBlock
```

验收：

- `tests/async_task_ownership_test.tuzo`；
- async stress hosted/freestanding；
- 跨 await 局部变量值正确；
- frame cancellation/completion ARC 正确；
- 调试器能够显示 Tuzo 局部变量名和 await site；
- `bt` 之外提供逻辑 async stack 的结构化输出。

### 阶段 9：原生 Tuzo DWARF 和调试器接入

范围：

- LLVM debug metadata；
- Tuzo `DISubprogram`/lexical scopes；
- `DILocalVariable` 和 `dbg.value`；
- source-level method name；
- demangled stack；
- source-level variable formatter；
- `.tuzo.map` 与 binary UUID/build ID；
- DAP integration；
- LLDB Python 变成可选增强，而不是基础依赖。

验收：

- `lldb` 普通断点；
- Tuzo 方法断点；
- source-level locals；
- `NPString`/常用 Foundation 类型 formatter；
- async frame locals；
- stale binary/map 明确拒绝；
- path remapping；
- VS Code F5/debug panel；
- 没有 Python 时基础 DAP 仍能启动、断点和查看普通调用栈。

### 阶段 10：优化和默认后端迁移

只有阶段 4-9 有稳定回归后，才讨论：

- LLVM backend 成为默认；
- C backend 改为 `--backend=c`；
- LLVM optimization level；
- inlining/devirtualization；
- ARC retain/release pair elimination；
- dead code elimination；
- LTO/ThinLTO；
- bitcode cache；
- C backend deprecated policy。

默认切换条件：

- 所有必要专项 suite 在两后端通过；
- C/LLVM 差分无未解释差异；
- ABI/bridge compatibility 有迁移说明；
- debug build 不依赖生成 C 临时文件；
- freestanding 和至少两个 hosted target 有明确支持状态。

## 7. Debug info 设计

### 7.1 SourceOrigin

每个 TUIR function/block/instruction 都有：

```rust
pub struct SourceOrigin {
    pub primary: Option<SpanId>,
    pub origin: Option<SpanId>,
    pub kind: OriginKind,
}

pub enum OriginKind {
    User,
    Desugared,
    Arc,
    Eh,
    Defer,
    Pattern,
    Async,
    Metadata,
    Runtime,
}
```

区别：

- `primary` 是当前生成指令显示的位置；
- `origin` 是触发它的原始 Tuzo 节点；
- `kind` 告诉 debugger 这是用户代码还是 lowering 辅助。

### 7.2 Variable mapping

```rust
pub struct DebugVariable {
    pub id: DebugVariableId,
    pub source_name: String,
    pub type_id: TypeId,
    pub scope: ScopeId,
    pub lifetime: SourceRange,
    pub storage: DebugStorage,
}

pub enum DebugStorage {
    RegisterOrStack,
    Alloca(IrValueId),
    FrameField { frame: TypeId, field: FieldId },
    Multiple(Vec<DebugLocation>),
    OptimizedOut,
}
```

C backend可以用 sidecar/变量注释近似实现；LLVM backend 使用 DWARF location list。

### 7.3 不再依赖 `#line`

迁移期间：

- C backend 继续使用 `#line`；
- LLVM backend 直接生成 LLVM debug metadata；
- source map 仍保留，作为多站点、synthetic origin、async logical stack 和 DAP 适配的语言级索引；
- 当 LLVM backend 的 DWARF 覆盖足够后，C backend 的 `#line` 仍不删除，因为 C 诊断和 C 生成物可读性仍需要它。

因此目标不是“删除所有 `#line`”，而是：

```text
LLVM backend：Tuzo debug metadata 是主信息，sidecar 是补充
C backend：#line + clang DWARF 是主信息，sidecar 是补充
```

## 8. 调试回归矩阵

### 8.1 IR 层

- 稳定 dump；
- verifier 正例/负例；
- selector 保留冒号；
- MethodId 区分 instance/class；
- generic specialization 不碰撞；
- source origin 不丢失。

### 8.2 后端层

- C/LLVM arithmetic differential；
- C/LLVM branch differential；
- struct layout differential；
- function ABI differential；
- vtable slot differential；
- ARC action differential；
- EH control-flow differential；
- async state/frame differential。

### 8.3 调试层

- source line breakpoint；
- source column/expression location；
- imported `.htu`/`.tuzo` location；
- synthetic origin display；
- demangle roundtrip；
- method/class-method breakpoint；
- ordinary local variable；
- object formatter；
- async frame local；
- logical async stack；
- stale map/binary UUID；
- path remapping；
- DAP launch without Python。

### 8.4 运行平台

至少分别记录：

- arm64 macOS / Apple clang or LLVM;
- x86_64 Linux or a supported Linux target;
- Windows target policy and first supported calling convention;
- freestanding target where runtime and linker are supplied by user。

不支持的组合必须输出明确的 capability error，不能静默回退到错误 ABI。

## 9. CLI 和配置草案

第一阶段可以不公开全部选项，只保留实验性开关：

```text
tuzoc --backend c app.tuzo
tuzoc --backend llvm app.tuzo
tuzoc --emit-ir app.tuzo -o app.tuzo.ir
tuzoc --emit-llvm app.tuzo -o app.ll
tuzoc --emit-bridge-header app.h app.tuzo
tuzoc --demangle 'N_TestGeneric$CL_Max_int$CM_max$A_2$A_b'
```

正式稳定前不引入 `-fstrong-metadata` 之类破坏当前 owner 规则的旗标。backend 选择不能改变：

- owner/strong/weak；
- vtable slot manifest；
- selector identity；
- generic specialization；
- C ABI bridge contract；
- SourceSpan semantics。

## 10. 风险和决策门

### 风险 1：TUIR 过早复制 LLVM IR

应对：TUIR 保留 Tuzo 语义，使用 basic block，但不暴露 LLVM `Value`。

### 风险 2：C backend 和 LLVM backend 语义分叉

应对：同一 TUIR、差分测试、禁止 backend 私自猜语义。

### 风险 3：完整 C 兼容范围失控

应对：C feature matrix、每个能力独立验收、先支持项目实际使用的 C/Clang 子集。

### 风险 4：符号 ABI 迁移破坏 Foundation

应对：第一版 LLVM 保留现有 link name；C bridge header 使用已验证的分段 `_bridge` ABI，并通过 ABI manifest 校验；Foundation 必须用同一版本 backend 重建。

### 风险 5：LLVM 依赖让普通构建不可用

应对：backend crate 隔离；提供 feature/构建探测；IR/C frontend 单测不需要 LLVM；没有 LLVM 时给出清晰错误或使用 C backend。

### 风险 6：许可证和供应链遗漏

应对：第三方清单、LICENSE/NOTICE、版本锁定、构建产物扫描、复制源码逐文件审查。

### 决策门

在每个阶段结束时，只允许三种结果：

1. 通过并进入下一阶段；
2. 保持实验性，继续 C backend 默认路径；
3. 发现 IR 边界错误，回退设计而不是在 backend 里加入语义特判。

## 11. 第一批实施任务

计划获批准后，第一批实际代码范围应限制为：

1. 新建 `crates/ir`，加入 workspace；
2. 定义 `IrModule`、`IrType`、`IrFunction`、`IrBlock`、`IrInst`、`IrTerminator`；
3. 定义 `SelectorId`、`MethodId`、`ClassId`、`VtableSlot`；
4. 定义 `SourceOrigin` 和 `DebugVariable`；
5. 实现 verifier；
6. 实现稳定 textual dump；
7. 实现一个 `int add(int,int)` 的 AST/HIR → TUIR builder；
8. 增加 `tuzoc --emit-ir` 实验性命令；
9. 为现有方法符号实现结构化 demangle 的纯函数和单测；
10. 不修改现有 C codegen 输出，不修改 Foundation ABI；第一批 TUIR core 不引入 LLVM 依赖，LLVM 仅在后续可选 backend crate 中接入。

第一批完成的定义是：

```text
能把最小函数转换成可验证、可打印、带 SourceSpan 的 Tuzo IR；
现有 C 后端和全部现有测试行为不变；
Objective-C 风格的 selector/method kind/owner 信息在 IR 中不丢失；
```

这一步完成后，再开始 LLVM 最小 backend，而不是把 IR、LLVM、Foundation 和调试器一次性绑在一起。

## 12. 执行流水线：文件、参考、检查与模型分工

本节是实际执行顺序。每一步完成后必须先检查，再决定是否切换模型；没有通过当前步骤的验证，不进入下一步，也不以模型自评代替测试结果。

模型角色固定如下，后续各步骤中的“模型”均指这两个角色：

| 角色 | 模型 | 职责 |
|---|---|---|
| 强模型 | **GPT-6.1 Sol** | 现状取证与结论、语义/ABI/TUIR schema 决策、Blocks/ARC/EH/跨 TU/target 边界、反例审查和每步最终复核 |
| 中等模型 | **DeepSeek V4.1 Flash** | 在接口、语义和反例冻结后，执行局部实现、fixture、测试补全、机械重构和文档整理 |

规则：中等模型不得独立决定 C 标准语义、C ABI、TUIR schema、Blocks/ARC/EH 生命周期、跨 TU 规则、target layout 或 LLVM 版本策略；遇到这些内容必须回到强模型。模型选择器只显示运行时实际可用的模型，若指定模型不在当前模型目录中，应由使用者显式切换，不能用一个不可用模型的输出充当该角色结果。

### 步骤 0：建立当前能力矩阵

**目标**：先确认现有代码已经实现什么，禁止重复实现或依据旧注释下结论。

**主要文件**：

- `crates/preprocessor/src/preprocessor.rs`
- `crates/cpp/src/lib.rs`
- `crates/lexer/src/lexer.rs`、`crates/lexer/src/token.rs`
- `crates/parser/src/parser.rs`
- `crates/checker/src/lib.rs`
- `crates/tuzoc/src/pipeline.rs`
- `crates/codegen/src/codegen.rs`
- `crates/ast/src/`、`crates/cst/src/`
- `tests/unit/test_preprocessor.c`、`tests/*.tuzo`、`tests/stress/`

**参考资料**：Clang Internals Manual、C99/C11 相关标准章节、Clang Blocks Language Specification、项目 `AGENTS.md`、`docs/plans/architecture.md`。

**执行方式**：为 `#define`、`#include`、typedef、函数指针、复合字面量、GNU statement expression、Blocks、`__block` 各建立最小探针；记录 parser、checker、C 输出、运行结果和是否仍依赖外部 `cc -E`。

**检查**：

```bash
cargo test --workspace
./test_all.sh -j8
```

另运行受影响的专项测试，不以全量测试通过掩盖某个能力没有实际覆盖。产物是 `docs/plans/c_frontend_capability_matrix.md`；矩阵每行必须包含 `parsed / semantic / c99 / tuir / llvm / passthrough / test` 状态。

**模型**：GPT-6.1 Sol 负责第一次取证、矩阵结构和结论。此步骤不建议切换到较快模型，因为错误的现状判断会污染后续全部阶段。完成后若只需整理表格，可切换到 DeepSeek V4.1 Flash；涉及行为判断仍切回 GPT-6.1 Sol。

### 步骤 1：冻结预处理器与来源映射契约

**目标**：使宏和头文件处理在进入 AST/TUIR 前可重复、可诊断、可映射。

**主要文件**：

- `crates/preprocessor/src/preprocessor.rs`
- `crates/cpp/src/lib.rs`
- `crates/cst/src/source_map.rs`
- `crates/cst/src/source_map_file.rs`
- `crates/lexer/src/lexer.rs`
- `tests/unit/test_preprocessor.c`
- `crates/*/tests/` 中的 source-map 测试

**参考资料**：Clang `Lexer`/`Preprocessor` 设计、C 预处理器规则、Clang preprocessor tests。参考顺序先看行为和测试，不直接复制实现。

**实现范围**：object-like、function-like、variadic 宏，参数预展开，`#`、`##`、递归抑制、`#if`、`#ifdef`、`#include`、include guard、`#undef`、重定义诊断和宏展开 SourceSpan。普通 C 宏可继续进入 C 输出，但必须同时有 tuzoc 自己的宏表和展开结果。

**检查**：

```bash
cargo test -p tuzo-preprocessor -p tuzo-cpp
cargo test --workspace
```

再用 Clang 对同一组宏探针做 token/输出差分；递归、空参数、跨文件宏和错误指令必须有负例。检查生成 C 时不得重复累积 `#line` 或破坏源映射。

**模型**：GPT-6.1 Sol 设计宏语义和 SourceSpan 边界；DeepSeek V4.1 Flash 可实现独立的测试补充和机械重构。若出现宏行为与 Clang 不一致，换回 GPT-6.1 Sol 分析，不让中等模型猜测标准语义。

### 步骤 2：完成 C 声明、类型和目标布局的自解析

**目标**：头文件中的有效声明进入 tuzoc 的 CST/AST/类型环境，不再只靠外部 `cc -E` 扫 typedef 名称。

**主要文件**：

- `crates/parser/src/parser.rs`
- `crates/ast/src/`
- `crates/cst/src/`
- `crates/binder/src/`
- `crates/checker/src/lib.rs`
- `crates/layout/src/lib.rs`
- `crates/tuzoc/src/ctype_probe.rs`、`crates/tuzoc/src/pipeline.rs`
- `tests/unit/test_parser.c`、`tests/unit/test_ast.c`、`tests/unit/test_layout.c`

**参考资料**：Clang Parser/Sema/AST、chibicc 的 declarator/type 实现、C ABI 和目标平台布局文档。chibicc 只用于理解实现，不作为 ABI 规范。

**实现顺序**：typedef 作用域和遮蔽 → 指针/数组/函数指针声明符 → struct/union/enum 与匿名 aggregate → bit-field/packed/aligned → 属性和目标布局 → 头文件声明导入缓存。保留 `ctype_probe` 作为过渡和对照，不能让它继续成为 LLVM 路径的语义来源。

**检查**：parser、binder、checker、layout 单测；对 Darwin/Linux/Windows 的最小头文件 fixture 做 `clang -Xclang -ast-dump` 或等价布局对照；检查 typedef 遮蔽、嵌套函数指针、匿名结构体和位域反例。每次改变共享类型函数前，先看 `find_references` 和 `blast_radius`。

**模型**：GPT-6.1 Sol 负责类型模型、ABI 和跨平台决策；DeepSeek V4.1 Flash 适合按已冻结设计补 parser 分支、fixture 和单测。类型规则或布局有争议时不得由中等模型单独决定。

### 步骤 3：建立 TUIR core 和最小纵向切片

**目标**：先得到与 LLVM 无关、可验证、带来源的 TUIR，并让现有 C99 后端通过 adapter 消费它。

**主要文件**：

- 新建 `crates/ir/`，包名 `tuzo-ir`
- 新建 `crates/ir_builder/`
- `Cargo.toml`、`Cargo.lock`
- `crates/tuzoc/src/pipeline.rs`
- 后续 adapter：`crates/codegen/src/` 或独立 `crates/c_backend/`

**参考资料**：本计划 §4、`docs/plans/architecture.md`、`docs/plans/source_locations_debug_lsp_plan.md`、LLVM LangRef 只用于对比，不照搬 LLVM 的 Value 模型。

**最小范围**：`int add(int,int)`、局部变量、算术/比较、load/store、条件分支、直接调用、return、SourceOrigin、稳定 textual dump 和 verifier。TUIR 必须保留 Tuzo 的 selector、MethodId、owner、ownership、EH 和 synthetic origin 扩展位，即使首个切片还不实现全部扩展。

**检查**：

```bash
cargo test -p tuzo-ir -p tuzo-ir-builder
cargo test --workspace
tuzoc --emit-ir tests/<minimal>.tuzo -o target/<minimal>.ir
```

验证 malformed IR 会被拒绝、dump 不含地址、SourceSpan 可回到源文件；C99 adapter 与旧 codegen 做行为差分。第一阶段不引入 LLVM SDK。

**模型**：GPT-6.1 Sol 负责 IR schema、verifier 和 pipeline 边界。DeepSeek V4.1 Flash 可实现 textual dump、serde/fixture、简单 builder 和单测，但必须严格按冻结的 IR 设计执行。TUIR schema 一旦出现争议，切回 GPT-6.1 Sol。

### 步骤 4：补齐 C 表达式、语句和 Blocks

**目标**：将 C/Blocks 语义建模为 AST/HIR/TUIR，而不是仅让生成 C 的编译器兜底。

**主要文件**：

- `crates/parser/src/parser.rs`
- `crates/elaborator/src/elaborator.rs`
- `crates/checker/src/lib.rs`
- `crates/ast/src/`
- `crates/ownership/src/`、`crates/arc/src/`
- `crates/codegen/src/codegen.rs`
- 新增或扩展 `crates/ir_builder/`
- `tests/` 中 block、ARC、EH、C superset fixture

**参考资料**：Clang Blocks Language Specification、Clang Block ABI、Clang ARC 文档、现有 `docs/plans/architecture.md` 中的 owner/strong/weak/EH 规则。不要只测试 `^ {}` 的语法解析。

**实现顺序**：表达式转换和短路语义 → block literal 和 block pointer 类型 → 捕获变量 → `__block` 共享存储 → 逃逸与 copy/dispose → 对象捕获 ARC → block 调用 ABI → checked EH/defer 交互。

**检查**：每个能力必须有 parser、checker、C99 行为、TUIR verifier 和运行回归；覆盖嵌套捕获、空捕获、`__block` 读写、返回/存储导致逃逸、对象 retain/release、copy/dispose 顺序、异常路径释放。与 Clang 只比较已定义行为，不把 UB 差异当错误。

**模型**：GPT-6.1 Sol 负责 Blocks ABI、ARC、EH 和 TUIR 语义。DeepSeek V4.1 Flash 可补独立 fixture、测试和已定稿的局部 parser 代码。Blocks 生命周期和 ABI 不建议交给较快模型单独实现或审查。

### 步骤 5：最小 LLVM backend 与可选 SDK 接入

**目标**：从 TUIR 生成可验证 LLVM IR；不让 LLVM 依赖进入普通前端和 C99 构建。

**主要文件**：

- 新建 `crates/llvm_backend/`
- `Cargo.toml` workspace 和 feature 配置
- `crates/ir/src/`
- `crates/tuzoc/src/main.rs`、`crates/tuzoc/src/pipeline.rs`
- `tools/` 中的 target/link test 脚本

**参考资料**：LLVM LangRef、LLVM Kaleidoscope tutorial、LLVM target triple/data layout 文档、Clang CodeGen ABI 实现。不要把 LLVM `Value` 或 LLVM builder API 泄漏进 `tuzo-ir`。

**接入顺序**：先 textual `.ll` emitter 和外部 `llc`/`clang` 验证；再根据目标平台选择 `llvm-sys`、Inkwell 或 LLVM C API。固定 LLVM 版本、target components、静态/动态链接和发行策略后，才加入 SDK 探测。

**检查**：无 LLVM SDK 时 `cargo test --workspace` 和 C99 路径仍可用；有 SDK 时运行 `llvm-as`/`llc`/目标编译、TUIR verifier、C99/LLVM 行为差分和 `llvm-dis` round-trip。缺失 SDK 必须产生 capability error，不得静默回退为错误 ABI。

**模型**：GPT-6.1 Sol 负责 LLVM 接入边界、ABI lowering 和 target 策略。DeepSeek V4.1 Flash 可实现 textual emitter、CLI glue 和构建探测。正式 `llvm-sys`/Inkwell 接入前，回到 GPT-6.1 Sol 做依赖与版本审查。

### 步骤 6：裸机、系统头导入和透传收口

**目标**：使 freestanding 目标成为明确能力，而不是由宿主 C 编译器偶然兜底。

**主要文件**：

- `crates/tuzoc/src/ctype_probe.rs`、`pipeline.rs`
- `crates/llvm_backend/`
- `include/tuzo/runtime_freestanding.c`
- `tools/`、`tests/stress/`
- 新增 target fixture、linker script 和 capability manifest

**参考资料**：Clang cross-compilation/freestanding 文档、LLVM target 文档、目标芯片 ABI、链接脚本和 BSP 文档；`AGENTS.md` 的 Windows 与跨平台约束。

**实现顺序**：target triple/data layout → 目标宏和 sysroot → 标准/平台头导入 → 无 libc runtime → 启动入口与链接脚本 → volatile/MMIO/内联汇编 → 模拟器或实机探针。未自解析的 RawLine 在 LLVM backend 必须报出文件、行号和 capability 名称。

**检查**：至少一个 arm64 freestanding 目标和一个非 Darwin 目标；无 libc 链接、符号/段检查、反汇编检查、模拟器或实机最小启动；C99 与 LLVM 结果做 ABI 差分。不能验证的板级能力记录为未验证。

**模型**：GPT-6.1 Sol 负责 target/ABI/runtime 和透传收口决策。DeepSeek V4.1 Flash 可补 target matrix、脚本、linker fixture 和报告生成。涉及真实芯片 ABI、链接脚本或 runtime 生命周期时切回 GPT-6.1 Sol。

### 每一步结束时的换模规则

1. 先由当前主模型阅读实现和测试结果，写出本步的“已实现 / 未实现 / 未验证”结论。
2. 只有在接口、语义和反例已经冻结后，才把局部实现或测试补全交给 DeepSeek V4.1 Flash。
3. DeepSeek V4.1 Flash 的改动必须经过 GPT-6.1 Sol 复核，至少检查 diff、调用链、反例和受影响测试；不能只看编译通过。
4. 涉及 TUIR schema、C ABI、Blocks/ARC/EH、跨 TU、target layout、裸机 runtime 或 LLVM 版本锁定时，保持 GPT-6.1 Sol，不切换为 DeepSeek V4.1 Flash。
5. 每一步完成后再次运行受影响专项测试；跨阶段迁移完成后运行 `cargo test --workspace`、`./test_all.sh -j8` 和相关 multi-TU/EH/ARC/interop suite。
6. 当前 AtomCode 运行环境只能使用其实时挂载的模型列表。模型选择器或账号池中新增的模型不会自动对本会话可见；只有出现在实时模型目录后，才能由委派工具显式选择。
