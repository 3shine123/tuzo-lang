# `autotype` 类型推导规范

> 状态：已实现（2026-11-14）。规范正文保持冻结；实现说明见 §9。
>
> 本文冻结 `autotype` 的用户可见语义和跨目标原则。实现位于 `crates/checker`（`resolve_autotype`），由 `crates/tuzoc/src/pipeline.rs` 在 ARC 之前调用；LSP 分析路径同样执行。

## 1. 目标与术语

`autotype` 是 Tuzo 提供的局部变量类型推导标记。它占据声明中的**类型位置**，由变量初始化表达式推导出完整静态类型。它不是 Objective-C 的 `instancetype`：后者是方法类型模型中的内建类型，`autotype` 则根据 initializer 确定变量类型。

保留 C 的 `auto` 存储类别原义；不得把它重新解释成类型推导标记。`autotype` 不引入后置返回类型，也不改变函数或方法返回类型规则。

## 2. 语法与适用位置

```tuzo
autotype count = 42;
autotype text = [NPString stringWithUTF8String:"hello"];
autotype callback = ^(int value) { return value + 1; };
```

首版仅允许 `autotype` 用于**有 initializer 的块作用域局部变量声明**，包括普通复合语句和 `for` 初始化声明。它不用于全局/文件作用域变量、静态存储期变量、ivar、参数、typedef、函数/方法返回类型或字段声明。

`autotype` 是类型拼写，不是无条件保留的 lexer 硬关键字。仅当 parser 已处于声明的类型位置，且 `autotype` 后续 token 形状符合类型声明时，才识别此标记；其他位置仍按普通标识符处理。该规则需使既有 C/Tuzo 标识符用法不被无关改动破坏。具体 parser 判定须以正反例测试冻结，不能依赖“看到单词就改 token 种类”。

不支持 `const autotype`、`autotype *`、`autotype[]` 等在推导类型上再施加声明符的组合；也不支持多个 declarator 共用一个 `autotype` specifier（例如 `autotype a = x, b = y;`）。首版每条声明恰有一个声明符和一个 initializer。需要限定或转换时，由 initializer 的表达式类型决定；之后的普通赋值仍按推导出的变量类型进行 checker 检查。

## 3. 推导规则

1. 对 initializer 执行与普通表达式相同的语义分析，取得其 checker 静态类型；该类型作为变量类型，不施加 `auto` 式的隐式引用/顶层限定符剥除规则。
2. 推导覆盖类型系统能够表达且 initializer 能确定的完整类型，不限于 C 算术标量。包括整数与浮点类型、指针、具名 struct/union/enum、Tuzo 类对象指针、Block、`id`、`instancetype`、`nullptr_t`、C23 `_BitInt`，以及已经具体化且可表示的泛型实例和嵌套类型。
3. 若表达式类型只表示擦除/通配类型（如 `id` 或当前模型中的 `instancetype`），推导结果就是该类型，不反向猜测实际动态类。若泛型类型在该处仍是类型参数，保留该类型参数；不得猜测某次运行时对象的具体类。消息接收者的类在静态上已知时，`instancetype` 按该接收者类解析为该类指针（这是 checker 的表达式类型，不是对运行时类的猜测，例如 `[[Foo alloc] init…]` 推导为 `Foo *`）；接收者本身已擦除时保留 `id`。
4. 仅当 initializer 分析能给出确定、完整、可作为变量类型的静态类型时推导成功。无类型表达式、未解析类型、函数/数组表达式经调整后仍不适合作为对象变量类型的情形，必须诊断并要求显式声明类型；不得回退到 `int`、`id` 或其他猜测类型。
5. `nil`、无目标类型的空花括号 initializer、仅凭目标类型才能定型的表达式不提供独立推导依据，诊断为无法从 initializer 推导类型。用户可改写为显式类型声明。
6. 推导类型按现有类型模型和 C 兼容规则保留 pointee const/volatile、指针层级、Block 签名、数组/函数调整后的实际表达式类型以及泛型实参。`autotype` 本身不制造引用、所有权、nullability 或新的动态类型语义。函数设计符（以及 `&function`）按 C 的函数到指针转换推导为函数指针，参数与返回类型取声明签名（含 `...`），参数形状按 C17 6.7.6.3p7 调整（`int a[3]` → `int *`）；`&block` / `&函数指针变量` 需要当前类型模型无法拼写的指针层级，按无法推导诊断。仅由 C 透传头文件声明、模型中没有 Tuzo 可见签名的名字（例如 `#include <stdio.h>` 后直接写 `printf`）不参与推导——checker 对这类名字的 `int` 只是逃逸占位，不是可推导类型，须显式声明。

## 4. Owned object 与 ARC

推导本身只决定静态类型。若结果属于 Tuzo 对象指针，ARC 对局部变量的初始化、赋值和销毁沿用该类型下显式声明变量的既有规则；不得因类型由 `autotype` 得到而改变 retain/release、weak、autoreleasing 或逃逸行为。Block 同理，采用现有 Block 声明和捕获规则。

checker、ARC、EH、async、defer、pattern、codegen 与 LSP 对该局部变量都必须观察到推导后的真实类型，不能把用户变量的类型留作 `autotype` 占位符或 GNU `__auto_type` 名称。编译器内部 lowering 继续使用 `__auto_type` 不等于用户语言层支持 GNU 声明，也不构成该规范的实现。

## 5. 目标与裸机规则

推导语义与目标模式无关：同一源表达式在 hosted 与 `-ffreestanding` 下具有相同的推导类型。目标模式不得把类型降级成 `int`、`id` 或其他替代类型。

推导到高级 Tuzo 类型不自动保证该类型在每个目标可用。类型检查先按源语言规则得出类型；之后由既有目标能力/运行时约束决定该类型及其操作是否可用。若目标缺少该类型所需的运行时、ABI 或平台实现，应给出目标相关诊断，而不是改变推导结果。不得仅因 `-ffreestanding` 就一概拒绝对象指针、Block 或泛型：只有存在明确的目标限制或缺失设施证据时才能拒绝。当前项目尚无完整的 freestanding 高级类型支持矩阵，实施者不得把“未列入裸机示例”推断为“禁止”。

## 6. 错误与恢复

以下情况均为编译期错误：缺失 initializer、多 declarator、类型不完整/无法确定、推导结果不能作为变量类型、或目标能力检查确认所需表示不可用。诊断需指出变量名和原因，并在声明末尾恢复，使后续声明继续分析。

`-fno-checker` 下不承诺接受无法确定类型的 `autotype` 声明；若 codegen 无法得到具体类型，前端仍须拒绝，不得生成含未解析占位类型的 C。

## 7. 明确不在首版范围内

- 函数或方法返回类型推导；不新增后置返回类型。
- 文件作用域、静态变量、ivar、参数、typedef 或字段的推导。
- 多 declarator、引用类型、推导占位符上的限定符/指针/数组修饰。
- 从多条控制流路径或后续赋值反向推导/合并类型；只看该声明 initializer 的静态类型。
- 从 `nil`、无目标类型的空集合/aggregate initializer 推测类或容器元素类型。
- 自动推断对象的运行时派生类、协议符合关系或未具体化泛型实参。

## 8. 验收矩阵

实现至少覆盖以下正反例，并比较 hosted 与 freestanding 下的推导类型：

- 标量、指针、const pointee、具名 aggregate、Block、`id`、`instancetype`、`nullptr_t`、`_BitInt`。
- Tuzo 对象指针和 ARC 初始化/离开作用域；Block 变量和捕获。
- 已具体化泛型实例、类型参数上下文及 `id`/`instancetype` 擦除行为。
- `nil`、无目标类型空 initializer、未定型表达式、缺 initializer、多个 declarator、全局/ivar/参数/返回类型中的非法使用。
- 变量名为 `autotype` 的既有非类型位置，以及 C `auto` 存储类别行为不变。
- checker 关闭时不产生错误类型 C；目标缺少必需运行时能力时给出目标诊断，且不改变推导类型。
- 回归基线：`cargo test --workspace`、`./test_all.sh -j8`、`tests/multi_tu/run_multi_tu.sh` 与受影响 ARC/Block/泛型专项测试。

## 9. 实现说明

- **时机**：`Checker::resolve_autotype` 在 `transpile` 中位于 desugar 之后、ARC 之前，所有后续 pass（ARC、trace、async、checker、codegen）只看到推导后的真实类型；LSP 的 `finish_analysis` 在 async 预分析前执行同一入口，且不受 `-fno-checker` 影响。
- **推导方式**：对 initializer 做克隆后的诊断抑制探测（`probe_expr_type`），真实 AST 不会被探测重写；Block 字面量直接按其签名/返回语句构造 Block 类型。
- **函数设计符**：由签名表（参数、返回类型、变参标志）组装函数指针类型；参数取 `function_designator_params`，即收集签名时已按 C17 6.7.6.3p7 调整过的形状（数组参数 → 指针、函数参数 → 函数指针），因为 `AstType::from_cst_type` 不保留数组形状。签名不完整、或名字只来自 C 透传头文件（无 Tuzo 可见的签名表项）时拒绝，不回退。
- **对象与泛型**：`instancetype` 按 §3.3 解析；消息发送的泛型实参按既有替换规则保留；字符串字面量推导为模型的擦除对象类型 `id`。
- **声明符拼接**：Block、函数指针、指向数组的指针把变量名写入 `block_name`，保证生成 C 的抽象声明符合法。
- **非法位置**：全局/静态/`const`/`__block`/`__weak`/ivar/属性/参数/返回类型/typedef/struct 字段均报错并继续分析后续声明。
- **测试**：`crates/tuzoc/tests/autotype.rs`（标量、指针、数组退化、函数指针、Block 推导与捕获、对象/泛型、`_BitInt`/`nullptr_t`、非法位置、标识符兼容、`-fno-checker`）；`tests/autotype_test.tuzo` 为 end-to-end 集成用例（Foundation 对象、ARC 生命周期、泛型、Block 捕获、`for` 初始化与作用域嵌套）。
