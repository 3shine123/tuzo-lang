# `auto` 类型推导

`autotype` 已改名为 `auto`，旧拼写不再触发推导，可作普通标识符。推导由共享前端在 ARC 之前执行，不是后端语法。

| 源语言与标准 | 块内 `auto int x = 1;` | `auto x = expr;` | `auto` 返回类型 |
|---|---|---|---|
| 默认 / `-x tuzo`，C89–C23 | C 存储类别 | Tuzo 对象推导 | Tuzo 函数、实例方法和类方法 |
| `-x c`，C89–C17 | C 存储类别 | 不推导 | 不推导 |
| `-x c -std=c23` | C 存储类别 | C23 对象推导 | 不推导 |

纯 C 模式各方言另接受 GNU `__auto_type` 的对象推导。GNU 扩展和 C23 推导共享实现，但各自的约束不同。上述矩阵描述模式边界，不代表已通过完整 C23 一致性验证；说明符顺序、限定符转换、存储与链接约束，以及复杂表达式类型仍需专项覆盖。

## 历史规范（改名前）

> 以下保留 2026-11-14 的冻结记录；若与上面的现行矩阵冲突，以上文为准。
>
> 本文冻结 `autotype` 的用户可见语义和跨目标原则。实现位于 `crates/checker`（`resolve_autotype`），由 `crates/tuzoc/src/pipeline.rs` 在 ARC 之前调用；LSP 分析路径同样执行。

## 1. 目标与术语

`autotype` 是 Tuzo 的静态类型推导标记。局部变量、实例字段和实例方法返回类型分别由 initializer 与方法体的 `return` 表达式推导完整静态类型。它不是 Objective-C 的 `instancetype`：后者是方法类型模型中的内建类型，`autotype` 则依据编译期可见表达式类型推导。

保留 C 的 `auto` 存储类别原义；不得把它重新解释成类型推导标记。`autotype` 不引入后置返回类型。

## 2. 语法与适用位置

```tuzo
autotype count = 42;
autotype text = [NPString stringWithUTF8String:"hello"];
autotype callback = ^(int value) { return value + 1; };

@interface Counter : NPObject {
    autotype _value = 41;          // instance field default
}
@end

@implementation Counter
static autotype _bump = 1;         // file-level static field
@end
```

`autotype` 可用于有 initializer 的块作用域局部变量声明（包括 `for` 初始化声明）、`@interface` 花括号内的实例字段（ivar）声明、`@implementation` 内的文件级 `static` 字段声明，以及具有方法体的非虚、非协议实例方法返回类型。方法返回推导须有至少一条有值返回；所有有值返回的静态类型必须一致，且不得出现无值返回、递归调用或类型不完整的返回表达式。接口声明可写 `autotype`，但必须在同一翻译单元中有对应的可推导方法实现；单独导入的头文件应写显式返回类型。普通 C 函数、类方法、虚/协议方法、属性、参数、typedef 和 struct/union 字段暂不支持。构造函数赋值不反向推导字段类型；无 initializer 的字段不推导。块作用域内的 `static autotype` 仍然拒绝（其 initializer 必须是 C 常量表达式，推导会掩盖该约束）；文件级 `static autotype` 的 initializer 在类初始化钩子中执行，无常量表达式限制。显式类型字段也可以带 initializer，同样由该钩子执行。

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

实例字段的 initializer 不是 C 静态初始化，而是由 `tuzo_alloc` 在零初始化实例上执行的普通赋值；因此不受“文件级 static initializer 必须是常量表达式”的限制。它沿用现有 ivar 赋值语义（不额外插入 retain），字段的释放仍由类 dealloc wrapper 负责。

checker、ARC、EH、async、defer、pattern、codegen 与 LSP 对该局部变量都必须观察到推导后的真实类型，不能把用户变量的类型留作 `autotype` 占位符或 GNU `__auto_type` 名称。编译器内部 lowering 继续使用 `__auto_type` 不等于用户语言层支持 GNU 声明，也不构成该规范的实现。

## 5. 目标与裸机规则

推导语义与目标模式无关：同一源表达式在 hosted 与 `-ffreestanding` 下具有相同的推导类型。目标模式不得把类型降级成 `int`、`id` 或其他替代类型。

推导到高级 Tuzo 类型不自动保证该类型在每个目标可用。类型检查先按源语言规则得出类型；之后由既有目标能力/运行时约束决定该类型及其操作是否可用。若目标缺少该类型所需的运行时、ABI 或平台实现，应给出目标相关诊断，而不是改变推导结果。不得仅因 `-ffreestanding` 就一概拒绝对象指针、Block 或泛型：只有存在明确的目标限制或缺失设施证据时才能拒绝。当前项目尚无完整的 freestanding 高级类型支持矩阵，实施者不得把“未列入裸机示例”推断为“禁止”。

## 6. 错误与恢复

以下情况均为编译期错误：缺失 initializer、多 declarator、类型不完整/无法确定、推导结果不能作为变量类型、或目标能力检查确认所需表示不可用。诊断需指出变量名和原因，并在声明末尾恢复，使后续声明继续分析。

`-fno-checker` 下不承诺接受无法确定类型的 `autotype` 声明；若 codegen 无法得到具体类型，前端仍须拒绝，不得生成含未解析占位类型的 C。

## 7. 明确不在首版范围内

- 函数或方法返回类型推导；不新增后置返回类型（实例方法返回推导见 §2）。
- 属性、参数、typedef 或 struct/union 字段的推导。
- 文件作用域非 `static` 变量、块作用域 `static` 变量的推导。
- 多 declarator、引用类型、推导占位符上的限定符/指针/数组修饰。
- 从多条控制流路径或后续赋值反向推导/合并类型；只看该声明 initializer 的静态类型。
- 从 `nil`、无目标类型的空集合/aggregate initializer 推测类或容器元素类型。
- 自动推断对象的运行时派生类、协议符合关系或未具体化泛型实参。

## 8. 验收矩阵

实现至少覆盖以下正反例，并比较 hosted 与 freestanding 下的推导类型：

- 标量、指针、const pointee、具名 aggregate、Block、`id`、`instancetype`、`nullptr_t`、`_BitInt`。
- Tuzo 对象指针和 ARC 初始化/离开作用域；Block 变量和捕获。
- 已具体化泛型实例、类型参数上下文及 `id`/`instancetype` 擦除行为。
- `nil`、无目标类型空 initializer、未定型表达式、缺 initializer、多个 declarator、全局非 `static`/块作用域 `static`/参数/返回类型中的非法使用；实例字段与文件级 `static` 字段的正例（含生成 C 的 `init_instance` 钩子与类型落点）。
- 变量名为 `autotype` 的既有非类型位置，以及 C `auto` 存储类别行为不变。
- checker 关闭时不产生错误类型 C；目标缺少必需运行时能力时给出目标诊断，且不改变推导类型。
- 回归基线：`cargo test --workspace`、`./test_all.sh -j8`、`tests/multi_tu/run_multi_tu.sh` 与受影响 ARC/Block/泛型专项测试。

## 9. 实现说明

- **时机**：`Checker::resolve_autotype` 在 `transpile` 中位于 desugar 之后、ARC 之前，所有后续 pass（ARC、trace、async、checker、codegen）只看到推导后的真实类型；LSP 的 `finish_analysis` 在 async 预分析前执行同一入口，且不受 `-fno-checker` 影响。
- **推导方式**：对 initializer 做克隆后的诊断抑制探测（`probe_expr_type`），真实 AST 不会被探测重写；Block 字面量直接按其签名/返回语句构造 Block 类型。
- **函数设计符**：由签名表（参数、返回类型、变参标志）组装函数指针类型；参数取 `function_designator_params`，即收集签名时已按 C17 6.7.6.3p7 调整过的形状（数组参数 → 指针、函数参数 → 函数指针），因为 `AstType::from_cst_type` 不保留数组形状。签名不完整、或名字只来自 C 透传头文件（无 Tuzo 可见的签名表项）时拒绝，不回退。
- **对象与泛型**：`instancetype` 按 §3.3 解析；消息发送的泛型实参按既有替换规则保留；字符串字面量推导为模型的擦除对象类型 `id`。
- **声明符拼接**：Block、函数指针、指向数组的指针把变量名写入 `block_name`，保证生成 C 的抽象声明符合法。
- **非法位置**：全局非 `static`、块作用域 `static`、`const`/`__block`/`__weak`、属性/参数/返回类型/typedef/struct 字段均报错并继续分析后续声明。
- **实例字段**：parser 接受 ivar 声明末尾的 `= <assignment expr>`，CST/AST 的 `Ivar` 保存 `initializer`。checker 在 ivar 上按 §3 推导并就地替换 `ivar_type`；无 initializer 或无法推导时诊断锚定该 ivar 自己的声明行（不再使用 `@interface` 行的 `{`）。codegen 为拥有 `@implementation` 的类合成 `static void <flat>__tuzo_init_instance(NPObject *self)`，逐字段生成 `((struct <flat> *)self)->_x = <expr>;`，并把函数指针写进 `NPClass.init_instance`（静态元数据与 `tuzo_metaInit` 回填两处）。`tuzo_alloc` 在 `calloc`/清零并设置 isa 后沿 `superclass` 链 root→derived 调用各层钩子，因此子类可覆盖父类默认值且不依赖 `+alloc` 覆写。仅持有实现的 TU 生成该函数；声明侧客户端留空。推导结果同时写回 checker 的 ivar 类型表（class 限定项与唯一名回退），否则方法体中的 `return _value;` 会探测到推导前的占位符而报“no resolved type”。
- **静态字段**：`@implementation` 内的 `static autotype x = <expr>;` 走既有 `Variable` 推导路径（新增 `!local_scope && is_static` 例外），codegen 无需特殊处理——它本来就是文件级 `static` 变量。块作用域 `static` 仍按 §2 拒绝。
- **编辑器提示**：推导替换 marker 之前，`resolve_autotype` 把“推导为指针”的局部变量/静态字段/ivar 的声明名 span 记入 `Checker::autotype_pointer_spans`，`Pipeline::Analysis` 原样转交；LSP 的 `textDocument/inlayHint` 在该名字起始处渲染类型提示 `*`（显示为 `autotype *p = …`）。AST 在推导后只剩真实类型，无法再回答“这里是否写了 `autotype`”，所以该记录是唯一来源。Block 的声明符标记是 `^`，不记录；`id` 等源码本身不写 `*` 的擦除对象类型也不记录。提示只对当前编辑文档的 span 发出，导入头文件中的声明留给该头文件自己的标签页。
- **失败传播**：推导结果仍含 `autotype` 占位时（如 ivar 推导失败后方法体 `return _value;`）按无法推导处理，诊断锚定在方法实现体并说明返回表达式没有已解析类型；只要同一单元存在该方法的定义，接口声明侧不再重复报“缺少可见定义”，只有确实没有定义时才报该错。
- **测试**：`crates/tuzoc/tests/autotype.rs`（标量、指针、数组退化、函数指针、Block 推导与捕获、对象/泛型、`_BitInt`/`nullptr_t`、ivar/静态字段、非法位置、标识符兼容、`-fno-checker`）；`crates/lsp/src/lib.rs::autotype_pointer_declarations_get_a_star_type_inlay` 覆盖编辑器 `*` 提示（ivar、`[[Probe alloc] init]` 消息发送、标量与 Block 反例）；`tests/standalone/autotype_test.tuzo` 为 end-to-end 集成用例（Foundation 对象、ARC 生命周期、泛型、Block 捕获、`for` 初始化与作用域嵌套）。
