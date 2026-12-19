# C23 `nullptr` 切片证据记录

> **2026-11-14 更新**：默认方言已改为 C23，显式 `-std=c17` 才回退旧行为；
> 下文探针记录保持取证当时（C23 需 `-std=c23` opt-in）的口径。

> 对应契约：`docs/plans/c23_frontend_contract.md` §3.1（保留原始拼写与独立值/类型）、
> §3.4（C99 输出/拒绝策略）、§5 Phase 1、§6 切片验收，以及冻结条款
> “`nullptr` 使用独立的空指针常量语义，不得只替换为整数 0 或未经验证的 void pointer”。
> 本文件冻结该切片的规范依据、dialect 决策、Clang 探针、实现边界与测试。
> 未在此列出的行为一律视为未验证。

## 1. 规范依据

基线：ISO/IEC 9899:2024（C23），文本取自 N3220 公开草稿
（<https://port70.net/~nsz/c/c23/n3220.html>，2026-11-13 核对）。逐字引用如下
（换行按原文合并）。

### 6.4.4.6 Predefined constants

> The keywords false and true are constants of type bool with a value of 0 for false and 1 for
> true.
>
> The keyword nullptr represents a null pointer constant. Details of its type are described in 7.21.2.

### 7.21.2 The nullptr_t type

> `#include <stddef.h>`
> `typedef typeof_unqual(nullptr) nullptr_t;`
>
> The `nullptr_t` type is the type of the `nullptr` predefined constant. It has only a very limited
> use in contexts where this type is needed to distinguish `nullptr` from other expression types.
> It is an unqualified complete scalar type that is different from all pointer or arithmetic types
> and is neither an atomic or array type and has exactly one value, `nullptr`. Default or empty
> initialization of an object of this type is equivalent to an initialization by `nullptr`.
>
> The size and alignment of `nullptr_t` is the same as for a pointer to character type. An object
> representation of the value `nullptr` is the same as the object representation of a null pointer
> value of type `void *`.

该节 NOTE 列出 `nullptr_t` 可出现的上下文：`alignas`/`sizeof`/`typeof` 操作数、到指针
类型的隐式/显式转换、`nullptr_t` 对象的赋值/初始化、`nullptr_t` 形参或可变参数、
void 表达式、到 `bool` 的转换、`_Generic` 主表达式操作数、`!`/`&&`/`||`/条件运算符
操作数，以及 `if`/循环的控制表达式。

### 6.3.2.3 Pointers

> An integer constant expression with the value 0, such an expression cast to type `void *`, or
> the predefined constant `nullptr` is called a **null pointer constant**. If a null pointer
> constant or a value of the type `nullptr_t` (which is necessarily the value `nullptr`) is
> converted to a pointer type, the resulting pointer, called a null pointer, is guaranteed to
> compare unequal to a pointer to any object or function.

即：`nullptr` 是空指针常量，但**不是**整数 0；`nullptr_t` 与任何指针类型都不兼容
（7.21.2 明确 “different from all pointer or arithmetic types”）。

### 6.5.2.1 Generic selection

> The type of the controlling expression is the type of the expression as if it had undergone an
> lvalue conversion, array to pointer conversion, or function to pointer conversion. That type
> shall be compatible with at most one of the types named in the generic association list. If a
> generic selection has no default generic association, its controlling expression shall have type
> compatible with exactly one of the types named in its generic association list.
>
> The controlling expression of a generic selection is not evaluated. If a generic selection has a
> generic association with a type name that is compatible with the type of the controlling
> expression, then the result expression of the generic selection is the expression in that generic
> association. Otherwise, the result expression of the generic selection is the expression in the
> default generic association.

脚注 89 明确 lvalue conversion 丢弃类型限定符，因此 `const nullptr_t` 关联永远不会被
选中（Clang 以 `-Wunreachable-code-generic-assoc` 警告，选择仍落到 `default`）。

## 2. Dialect 决策

- `nullptr` 仅在 `-std=c23` 下是关键字；默认方言（gnu17）中它是普通标识符，
  `void *p = nullptr;` 仍由 checker 报 `use of undeclared identifier 'nullptr'`。
  这是该切片选择的方言策略（D3）：默认模式保留既有解释，C23 模式显式启用新语义。
- `_BitInt` 与 `nullptr` 共用同一条关键字门控：`lookup_keyword(s, c23)` 只在 C23
  方言返回关键字，否则按标识符处理。

## 3. Clang 21 探针（Apple clang 21.0.0 / arm64-apple-darwin27.2.0）

命令形如 `clang -std=<dialect> -fsyntax-only p.c`。

| 输入 | `-std=c17` | `-std=c23` |
|---|---|---|
| `void *p = nullptr;` | `use of undeclared identifier 'nullptr'` | 通过 |
| `_Bool b = nullptr;` | 未声明标识符 | 通过（`-Wnull-conversion` 警告，值 0） |
| `int x = nullptr;` | 未声明标识符 | `initializing 'int' with an expression of incompatible type 'nullptr_t'` |
| `int x; x = nullptr;` | 未声明标识符 | `assigning to 'int' from incompatible type 'nullptr_t'` |
| `(long)nullptr` | 未声明标识符 | `cannot cast an object of type 'nullptr_t' to 'long'` |
| `(int)nullptr` | 未声明标识符 | `cannot cast an object of type 'nullptr_t' to 'int'` |
| `(void *)nullptr` | 未声明标识符 | 通过 |
| `take_int(nullptr)`（`int` 形参） | 未声明标识符 | `passing 'nullptr_t' to parameter of incompatible type 'int'` |
| `[Foo takeInt:nullptr]`（`int` 形参） | 未声明标识符 | `sending 'nullptr_t' to parameter of incompatible type 'int'` |
| `int f(void) { return nullptr; }` | 未声明标识符 | `returning 'nullptr_t' from a function with incompatible result type 'int'` |
| `void f(void) { return nullptr; }` | 未声明标识符 | `void function 'f' should not return a value` |
| `typedef void *Handle; Handle h = nullptr;` | 未声明标识符 | 通过（typedef 目标按指针接受） |
| `_Generic(nullptr, void *: 1, default: 0)` | 未声明标识符 | 值 `0`（`void *` 不匹配） |
| `_Generic(nullptr, nullptr_t: 2, default: 0)` | 未声明标识符 | 值 `2` |
| `_Generic(nullptr, void *: 1)` | 未声明标识符 | `controlling expression type 'nullptr_t' not compatible with any generic association type` |
| `_Generic(nullptr, const nullptr_t: 4, default: 0)` | 未声明标识符 | 值 `0`；警告 `association of type 'const nullptr_t' will never be selected` |
| `sizeof(nullptr)` | 未声明标识符 | `8`（arm64） |
| `nullptr == 0` / `!nullptr` | 未声明标识符 | 合法，值 `1` |

差分 fixture（`crates/tuzoc/tests/c23_nullptr.rs`）实际运行同一程序，
`tuzoc -std=c23 run` 与 `clang -std=c23` 输出逐字节一致。

## 4. 实现

- `crates/lexer/src/token.rs`、`crates/lexer/src/lexer.rs`
  - 新增 `KeywordKind::Nullptr`，仅在 C23 方言下分类（与 `_BitInt` 同门控）。
- `crates/cst/src/cst.rs`
  - 新增 `CstExprKind::Nullptr`；载荷为 `CstExprData::Integer(0)`，使既有
    “空指针常量”判定沿用数值 0，类型由 elaborator 附加。
- `crates/parser/src/parser.rs`
  - `parse_primary` 在 `NULL` 之后识别 `nullptr` 关键字，生成独立 kind，
    不经过标识符路径（因此默认方言下仍是普通标识符）。
- `crates/ast/src/ast.rs`
  - 新增 `AstExprKind::Nullptr`；`AstType` 新增 `is_nullptr_t` 标记与
    `AstType::nullptr_t()` 构造器（`TypePrim::Void` + `is_pointer = true` +
    `is_nullptr_t = true`，因此指针宽度、`sizeof`、指针比较天然正确）。
- `crates/elaborator/src/elaborator.rs`
  - `CstExprKind::Nullptr` → `AstExprKind::Nullptr`，`expr_type = nullptr_t()`，
    `data = AstExprData::Int(0)`。
- `crates/checker/src/lib.rs`
  - 表达式推断：kind 为 `Nullptr` 时类型为 `nullptr_t`（不被 `Int` 分支降级）。
  - 初始化：`init_ptr_scalar_mismatch` 对 `nullptr_t` 只放行指针与 `_Bool`；
    聚合初始化（`InitList`/`DesignatedInit`）跳过，元素由 aggregate 自身规则处理。
    标量目标报 `initializing 'T' with an expression of incompatible type 'nullptr_t'`。
  - 赋值：`check_assign_family` 对 `nullptr_t` 只放行指针与 `_Bool`；
    标量目标报 `assigning to 'T' from incompatible type 'nullptr_t'`。
  - 强制转换：`check_cast_types` 只放行指针与 `_Bool`；否则报
    `cannot cast an object of type 'nullptr_t' to 'T'`。
  - 统一判定：`nullptr_converts_to`（指针类、Block、`_Bool`）与
    `nullptr_incompatible_with`（前者之外，且目标拼写可判定）。`nullptr_t`
    目标为未解析的 `Named`（可能是指向指针的 typedef，如
    `typedef void *Handle;`）或泛型 `Param` 时不诊断——前端无法判定，按
    clang 的接受行为放行，避免误报。
  - 返回值：函数/方法/Block 字面量检查时记录 `current_return_type`；
    `check_nullptr_return` 对不兼容目标报
    `returning 'nullptr_t' from a function with incompatible result type 'T'`，
    `void` 目标报 `void function 'f' should not return a value`（Clang 同文）。
  - 实参：C 函数调用与 Block 调用对不兼容形参报
    `passing 'nullptr_t' to parameter of incompatible type 'T'`；Objective-C
    消息发送报 `sending 'nullptr_t' to parameter of incompatible type 'T'`
    （Clang 同文）。泛型容器形参（`Param`）与未知 typedef 同上放行。
  - `arg_type_ok` 接受 `nullptr_t` 实参到指针/Block/`_Bool` 形参。
  - `type_display` 渲染 `nullptr_t`（诊断不再显示 `void *`）。
  - `_Generic`：控制表达式为 `nullptr`（可带括号）且既无 `default` 也无
    未限定 `nullptr_t` 关联时，按 Clang 同文报错。
- `crates/codegen/src/codegen.rs`
  - `AstExprKind::Nullptr` 发射 C17 空指针常量 `((void *)0)`；
    `ast_type_to_c_str` 把 `nullptr_t` 渲染为 `void *`。
  - `_Generic` 控制表达式为 `nullptr` 时，由 tuzoc 直接解析并发射选中的关联
    表达式（未限定 `nullptr_t` 优先，其次 `default`）；C17 后端无法命名
    `nullptr_t`，若原样透传会把 `((void *)0)` 误匹配到 `void *` 关联。
- `crates/ownership/src/ownership.rs`：`AstExprKind::Nullptr` 归入
  `Ownership::Unretained`（与 `nil`/`NULL` 一致）。

源位置：`nullptr` 节点沿用关键字 token 的 line/col/end_*；新增诊断全部通过
`check_error_over` 使用既有 `SourceSpan`/`SourceMap` 投影，没有新增行列机制。

## 5. C99 输出 / 拒绝策略

- **降级（可证明等价）**：`nullptr` 在 C17 中由空指针常量 `((void *)0)` 表示：
  - `sizeof` 与指针对齐一致（7.21.2 规定与 `char *` 相同）；
  - 到任意指针类型的转换得到该类型的空指针（6.3.2.3p3/p4）；
  - 到 `_Bool` 的转换为 0；
  - 指针比较、`!`、`&&`/`||`、条件运算符语义一致。
- **`_Generic` 编译期选择**：`nullptr_t` 是 C17 无法命名的类型，原样透传会
  改变选中分支。tuzoc 在 codegen 阶段按源语义选择关联并只发射结果表达式；
  C 语义保证未选中分支不求值（6.5.2.1p3），因此这是等价降级。
- **前端拒绝**（不生成 C）：标量初始化/赋值、标量强制转换、不兼容的返回值
  （含 `void` 目标）、不兼容的函数/Block 形参与消息发送实参、无匹配
  `_Generic`。目标拼写为无法解析的 typedef/泛型 `Param` 时不诊断，交给
  生成 C 的编译器判定。
- **当前实现**：当 `<stddef.h>` 的头文件索引提供 `nullptr_t` typedef 时，TUIR 原生路径可声明与传递其对象，并将类型保留为独立 `nullptr_t`；LLVM 后端以指针宽度的空指针值表示。`const nullptr_t` 对象的 lvalue conversion 与 `_Generic` 由 LLVM-vs-Clang 差分覆盖。

## 6. 测试

- `crates/parser/tests/c23_nullptr.rs`（`cargo test -p tuzo-parser --test c23_nullptr`，
  3 passed）：
  - `nullptr_parses_to_its_own_expression_kind`：kind/载荷/未附加类型；
  - `nullptr_is_an_ordinary_identifier_without_the_c23_dialect`；
  - `nullptr_keeps_its_kind_inside_larger_expressions`：`_Generic` 控制表达式、
    `sizeof` 操作数、二元运算左操作数、cast 操作数。
- `crates/tuzoc/tests/c23_nullptr.rs`（`cargo test -p tuzoc --test c23_nullptr`，
  6 passed）：
  - `nullptr_lowers_to_a_c17_null_pointer_constant`：静态/局部初始化、
    `sizeof`、`_Generic` 选择（0/2/0）与 `_Generic` 不残留；
  - `default_dialect_does_not_accept_nullptr`；
  - `scalar_conversions_are_rejected_with_clang_wording`：初始化/赋值/转换三条
    诊断逐字匹配，指针与 `_Bool` 接受；
  - `return_and_argument_conversions_match_clang`：返回值（含 `void` 目标）、
    C 函数实参、Block 实参与消息发送实参的诊断逐字匹配；指针/函数指针/
    Block/`_Bool` 目标、typedef 指针目标（`Handle h = nullptr;`）与
    `(Handle)nullptr` 接受；`struct S` 值形参拒绝（诊断拼写为 `'S'`，
    见 §7）；
  - `generic_selection_without_a_matching_association_is_rejected`；
  - `c23_nullptr_run_matches_clang`：`tuzoc -std=c23 run` 与
    `clang -std=c23` 可执行文件 stdout 逐字节比较（无 clang 时显式跳过并打印原因）。

## 7. 已知限制

- `nullptr_t` 作为 `<stddef.h>` typedef 可用于对象、参数与类型转换；依赖头文件索引提供此 typedef。`_Generic(nullptr, nullptr_t: ...)` 的控制表达式分支仍按关联类型拼写特殊处理；声明对象的普通 `_Generic` 已进入 TUIR 路径，并覆盖 `const nullptr_t` lvalue conversion。若用户自行 typedef 同名类型，将按其实际 typedef 语义处理。
- 无法解析的目标拼写按“已知可接受”放行：`typedef void *Handle;` 的
  `Handle h = nullptr;`、泛型容器形参 `T` 不产生前端诊断。若别名实际是
  标量，错误由生成 C 的编译器报告（措辞含 `void *`），不会被静默误编译。
- 间接调用（经函数指针变量的 `fp(nullptr)`）尚未按被调类型检查形参，
  由生成 C 的编译器报告。
- 诊断中的类型拼写沿用 `type_display`：`_Bool` 显示为 `BOOL`，`struct S`
  显示为 `S`，与 Clang 原文不完全一致；诊断种类与触发条件一致。
- `_Bool b = nullptr;` 不发射 clang 的 `-Wnull-conversion` 警告；语义值 0 正确。
- 未建模 `nullptr_t` 对象的“唯一值”不变量（7.21.2p2 的默认初始化为 `nullptr`），
  因为尚不能声明该类型对象。
- `sizeof(nullptr)` 依赖 LP64 目标（arm64/x86_64 同为 8）；与仓库既有指针宽度
  假设一致。
- 可变参数 `printf("%p", nullptr)` 按 `void *` 传递，ABI 与 `nullptr_t`
  （同指针大小/表示）一致，但 `_Generic` 之外的 va_arg 类型身份不区分。

## 8. 回归基线（2026-11-13）

- `cargo test --workspace`：92 个 test target 全部 `ok`，650 passed，0 failed。
- `./test_all.sh -j8`：897/912 passed，0 failed，10 canceled、5 expected-fail、
  34 ARC→MRC retry。
- `./tests/multi_tu/run_multi_tu.sh`：19 passed，0 failed。
- 专项：`cargo test -p tuzo-parser --test c23_nullptr` 3 passed、
  `cargo test -p tuzoc --test c23_nullptr` 6 passed（含 clang 差分与转换族诊断）。
