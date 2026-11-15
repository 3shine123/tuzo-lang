# C23 `constexpr` / `typeof_unqual` 切片证据记录

> **2026-11-14 更新**：默认方言已改为 C23，显式 `-std=c17` 才回退旧行为；
> 下文探针记录保持取证当时（C23 需 `-std=c23` opt-in）的口径。

> 对应契约：`docs/plans/c23_frontend_contract.md`。本文件冻结这两个切片的规范
> 依据、dialect 决策、Clang 21 差分探针、实现映射与边界。未在此列出的行为一律
> 视为未验证。

## 1. 规范依据

基线：ISO/IEC 9899:2024（C23），文本取自 N3220 公开草稿
（<https://port70.net/~nsz/c/c23/n3220.html>，2026-11-14 核对）。

### 6.7.2p2（可组合的存储类）

> At most, one storage-class specifier may be given in the declaration specifiers in a
> declaration, except that:
>
> — thread\_local may appear with static or extern,
>
> — auto may appear with all the others except typedef, and
>
> — constexpr may appear with auto, register, or static.

### 6.7.2p5（对象约束）

> An object declared with storage-class specifier constexpr or any of its members, even
> recursively, shall not have an atomic type, or a variably modified type, or a type that
> is volatile or restrict qualified. An initializer of floating type shall be evaluated
> with the translation-time floating-point environment. The declaration shall be a
> definition and shall have an initializer. The value of any constant expressions or of
> any character in a string literal of the initializer shall be exactly representable in
> the corresponding target type; no change of value shall be applied.

### 6.7.2p6（初始化器种类）

> If an object or subobject declared with storage-class specifier constexpr has pointer,
> integer, or arithmetic type, any explicit initializer value for it shall be null, an
> integer constant expression, or an arithmetic constant expression, respectively.

脚注 127 明确：constexpr 指针对象对应的命名常量是值为 null 的指针常量表达式，
即使类型为 `void *` 也不是空指针常量。本切片只实现指针对象的初始化器规则
（空指针常量），未实现“该对象可再初始化其它 constexpr 指针”的跨声明指针传播。

### 6.7.2p16（隐含 const）

> An object declared with a storage-class specifier constexpr has its value permanently
> fixed at translation-time; if not yet present, a const-qualification is implicitly added
> to the object's type. The declared identifier is considered a constant expression of the
> respective kind, see 6.6.

### 6.7.3.6p1、p5（`typeof_unqual`）

> typeof-specifier:
>     typeof ( typeof-specifier-argument )
>     typeof\_unqual ( typeof-specifier-argument )

> The result of the typeof\_unqual operator is the non-atomic unqualified version of the
> type that would result from the typeof operator. The typeof operator preserves all
> qualifiers.

结论：`constexpr` 只能声明对象，隐含 `const`，必须是带初始化器的定义；不能是
atomic / volatile / 可变修改类型；指针初始化器只能是空指针常量。`typeof_unqual`
与 `typeof` 的语法完全同形，差别只在结果类型的限定符剥离。

## 2. Dialect 决策

`constexpr`、`typeof_unqual`、`__typeof_unqual`、`__typeof_unqual__` 在 C17 中都是
合法标识符。无条件识别会破坏默认方言（契约 D3），因此：

- 默认方言（C17 兼容基线）**不识别**这些拼写，`int constexpr = 3;`、
  `int typeof_unqual = 4;` 与现状一致；
- `-std=c23` 下才把它们词法为关键字（`crates/lexer/src/lexer.rs:165-171` 的
  C23 关键字表）；
- 生成 C 中的 `constexpr` / `typeof_unqual` 在 C99 无等价写法，属于显式透传：
  `tuzoc` 在 TU 使用 `-std=c23` 时把 `-std=c23` 传给后端 C 编译器
  （`crates/tuzoc/src/main.rs:1296`），因此透传拼写合法且语义由 C23 编译器保证。

`_Thread_local` 拼写此前完全未被前端识别（任意前缀标识符会被静默丢弃）。
本切片把 `_Thread_local` 接入既有 `__thread` 存储类通道
（`crates/parser/src/parser.rs:8966`），使 `constexpr _Thread_local` 的规范约束
可达；生成 C 统一写作 `__thread`（`crates/codegen/src/codegen.rs:12622`）。

## 3. Clang 21 探针（oracle）

环境：

- Apple clang version 21.0.0 (clang-2100.4.1.1)
- Target: arm64-apple-darwin27.2.0
- 命令：`clang -std=c23 -fsyntax-only`
- C17 对照：`clang -std=c17 -fsyntax-only`

### 3.1 接受的形式

| 探针 | 结果 |
|---|---|
| `constexpr int n = 3; constexpr int m = n * 2 + 4;` | 接受 |
| `constexpr unsigned long s = sizeof(int);` | 接受 |
| `constexpr double d = 1.5;` | 接受 |
| `constexpr struct Pair p = { 1, 2 };` | 接受 |
| `constexpr int arr[3] = { 1, 2, 3 };` | 接受 |
| `constexpr int *np = 0; constexpr int *nul = nullptr;` | 接受 |
| 块作用域 `static constexpr int l = 4;` | 接受 |
| `typeof_unqual(ci)` / `typeof_unqual(const int)` / `__typeof_unqual__(volatile int)` | 接受（C23） |
| `int constexpr = 3; int typeof_unqual = 4;` | C17 接受（普通标识符） |

### 3.2 拒绝的形式与 clang 措辞

| 探针 | clang 诊断 |
|---|---|
| `constexpr int x;` | `constexpr variable 'x' must be initialized by a constant expression` |
| `void f(void) { int n = 1; constexpr int x = n; }` | 同上（`'x'`） |
| `constexpr int f(void);` | `'constexpr' can only be used in variable declarations` |
| `void f(constexpr int x);` | `function parameter cannot be constexpr` |
| `struct S { constexpr int x; };` | `type name does not allow constexpr specifier to be specified` |
| `typedef constexpr int T;` | `typedef cannot be constexpr` |
| `extern constexpr int g = 1;` | `cannot combine with previous 'extern' declaration specifier` |
| `constexpr _Thread_local int g = 1;` | `cannot combine with previous '_Thread_local' declaration specifier` |
| `constexpr volatile int v = 1;` | `constexpr variable cannot have type 'const volatile int'` |
| `constexpr _Atomic(int) a = 1;` | `constexpr variable cannot have type 'const _Atomic(int)'` |
| `constexpr _Atomic int b = 2;` | 同上 |
| `constexpr int *q = (int *)4;` | `constexpr pointer initializer is not null` + 常量表达式错误 |
| `constexpr int a = 1, b;` | `constexpr variable 'b' must be initialized by a constant expression` |

本实现采用同义措辞（如 `cannot combine 'constexpr' with 'extern' in one
declaration`、`constexpr variable 'v' cannot be volatile-qualified`），诊断类别与
clang 一一对应。

## 4. 实现映射

### 4.1 前端

- 词法：`crates/lexer/src/lexer.rs:165-171`（`constexpr` 与 `typeof_unqual`
  三个拼写，均只在 C23 方言生效）。
- CST/AST：变量声明新增 `is_constexpr`
  （`crates/cst/src/cst.rs:690`、`crates/ast/src/ast.rs:860`），随既有
  CST→AST 转换传递。
- Parser 状态：`constexpr_tok`（本声明待归属的说明符 token）与
  `constexpr_consts`（文件级常量值表）
  （`crates/parser/src/parser.rs:149`、`:154`）。
- `parse_decl_qualifiers` 识别 `constexpr`，并支持基类型之后的
  `int constexpr n`（`crates/parser/src/parser.rs:8953`）。
- 校验入口 `finish_constexpr_decl`（`crates/parser/src/parser.rs:9111`）：
  - `extern` / `_Thread_local` 组合；
  - 顶层（含数组元素层）`volatile` / `_Atomic`（`is_atomic` 与 `_Atomic(T)`
    的 `is_atomic_type`）；
  - 缺少初始化器、非常量初始化器、非空指针初始化器；
  - 登记可折叠的整数常量供后续声明引用。
- 常量表达式判定 `is_constexpr_constant`（`:9026`）：字面量、先前枚举常量与
  `constexpr` 对象、`sizeof`/`_Alignof`、括号/强制转换、一元/二元/条件运算符、
  聚合初始化器；运行时求值形状一律拒绝。空指针判定
  `is_null_pointer_constant`（`:9069`）覆盖 `0`、`nullptr`、括号/转换、值为 0 的
  常量标识符与可折叠为 0 的表达式。
- 非对象位置：函数（`:8670`、`:8686`）、形参（`:7287`、`:7294`）、
  结构体/联合体成员（`:9992`）、typedef（`:9229`、`:9541`）。
- 显式 `const` 落入基类型 `mark_base_const`（`:9093`），保证
  `constexpr const char *p` 的 pointee `const` 不丢失。
- `typeof_unqual` 复用 `typeof` 的原始拼写捕获
  （`crates/parser/src/parser.rs:1748`），并加入所有声明/类型起始关键字集合，
  使块作用域声明形式可用。

### 4.2 生成 C

- `convert_decl` 把 `is_constexpr` 折叠进类型拼写：`constexpr <type>`，且不再重复
  添加 decl 级 `const`（`crates/codegen/src/codegen.rs:6664`）。
- 逗号声明的后续 declarator 分别加 `constexpr` 前缀（`:6700`）。
- 语句级与文件级两个发射器都跳过 `constexpr` 类型的 `const ` 前缀
  （`:12947`、`:13007`、`:13747`、`:13786`）。
- `typeof_unqual(...)` 作为 `TypePrim::Named` 原样发射；C23 后端保证合法性。

### 4.3 后端方言

`compile_to_binary` 新增 `c23` 参数，TU 使用 `-std=c23` 时向 clang 传
`-std=c23`（`crates/tuzoc/src/main.rs:1296`）。run 与 compile 两条调用链都传入
同一个值。

## 5. 测试与 golden

| 入口 | 覆盖 |
|---|---|
| `crates/parser/tests/c23_constexpr.rs`（11 项） | 标志/隐含 const、显式 const 层级、常量初始化器族、非常量拒绝、空指针规则、非对象位置、存储类/限定符组合、逗号声明链、C17 标识符回退、`typeof_unqual` 拼写捕获 |
| `crates/tuzoc/tests/c23_constexpr.rs`（4 项） | 生成 C 中的 `constexpr`/`typeof_unqual`、约束经 analyze 路径可见、合法声明无诊断、C17 拼写回退 |
| `tests/golden/62_c23_constexpr/` | 端到端 `tuzoc -std=c23 run`：全局/静态/局部/数组/聚合/指针/`nullptr`/`typeof_unqual`，输出 `n=3 m=10 bytes=4 ratio=1.5 pair=10,20 sum=6 copy=6` 与 `constexpr: ALL OK` |

差分对照：本实现的 13 类拒绝探针与 §3.2 的 clang 21 输出逐条对应；接受形式的
运行输出与 clang 编译同一程序一致。

## 6. 已知限制

- **常量表达式子集**：`is_constexpr_constant` 是语法形状 + 既有枚举常量折叠，
  不是完整的 C 常量表达式求值器。`sizeof(typedef-name)` 等需要布局或类型推导的
  形状按不透明常量接受；浮点/复数/十进制浮点的精确可表示性（6.7.2p5 末句）与
  翻译期浮点环境未实现。
- **常量表作用域**：`constexpr_consts` 按 compound-statement 作用域快照并恢复，
  同名普通对象会遮蔽可见 constexpr 常量；`enum_consts` 仍按 C 的文件作用域处理。
  `constexpr` 对象的值只对整数/字符/布尔标量折叠。
- **指针常量传播**：6.7.2p6 脚注 127 的“constexpr 指针对象可作为其它 constexpr
  指针初始化器”未实现——`constexpr int *q = p;`（`p` 是 constexpr 空指针）不会
  折叠为 0，仍按非常量拒绝。
- **`typeof_unqual` 无类型推导**：与 `typeof` 一致按原始拼写透传给 C23 后端；
  bit-field 操作数约束、VLA 操作数求值、嵌套 typeof 求值顺序都交给 C 编译器，
  前端不诊断。
- **C17 下的保留拼写**：clang 在 C17/gnu17 仍接受 `__typeof_unqual__` 作为扩展，
  但本前端按契约把三个拼写一律视为普通标识符；由于它们都是保留名，这不影响
  合规的 C17 程序。
- **`register constexpr` / `auto constexpr`**：clang 21 接受 `register constexpr`
  （仍受 `register` 地址约束）；拒绝 `auto constexpr`，前端也诊断该组合。C23 `auto`
  类型推断拼写与 `constexpr` 的混用仍由 `autotype` 独立语法路径处理。
- **`_Thread_local` 的其它位置**：只接入了声明说明符前缀；基类型之后的
  `int _Thread_local x;` 仍按既有行为处理，未纳入本切片的组合诊断。
