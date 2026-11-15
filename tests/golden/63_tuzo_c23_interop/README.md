# 63_tuzo_c23_interop — Tuzo 与 C23 语法共存

本目录是"Tuzo 语法和 C23 会不会打架、tuzoc 够不够聪明"的正式回归用例：同一份
翻译单元里混用 Tuzo 的消息发送/ivar/实例方法、Tuzo 的 `autotype`，以及 C23 的
属性、声明说明符、`constexpr`、`typeof_unqual`、`_BitInt`、`_Generic`、`nullptr`、
`#elifdef`、二/十进制分隔符字面量。

最尖锐的冲突是 `[[`：它既可以是 C23 属性说明符 `[[deprecated]]`，也可以是嵌套
消息发送 `[[InteropBox alloc] init]` 的开头。解析器用 `at_c23_attribute_specifier`
的向前看规则区分二者，本用例两种拼写都出现，且 `[[maybe_unused]] int x;` 出现在
语句位置（不是声明开头）。

## 覆盖矩阵

| C23 / Tuzo 特性 | 写法 | 结果 |
|---|---|---|
| 属性 vs 嵌套消息发送 | `[[InteropBox alloc] init]` / `[[maybe_unused]]` | 均正确解析 |
| 属性的三种位置 | 声明前导、语句前导、结构体成员 | 均保留 |
| 标签上的属性 | `typedef struct [[gnu::packed]] Packed {...} Packed;` | `sizeof(Packed)==5` |
| 枚举标签属性 + 固定底层类型 | `enum [[deprecated]] E : unsigned char {...}` | 枚举成员不丢失 |
| ivar 上的 `alignas` | `alignas(32) int aligned;` | 生成 `__attribute__((aligned(32)))` |
| ivar 上的 C23 属性 | `[[maybe_unused]] int tagged;` | 前缀原样输出 |
| ivar 上的 `typeof_unqual` | `typeof_unqual(const int) mirror;` | 直接作为成员类型 |
| 文件级 `constexpr` + `static_assert` | `constexpr int kSlots = 3; static_assert(kSlots == 3, ...);` | 生成 C 顺序正确（断言在常量定义之后） |
| 块作用域 `static_assert` / `constexpr` | `main` 内 | 通过 |
| `_BitInt(12)` | 局部变量 | 通过 |
| `typeof(expr)` / `typeof_unqual(type)` | 局部声明、函数参数 | 通过 |
| `_Generic` | 关联表达式 | 通过 |
| `nullptr` | 作为消息参数 | 通过 |
| `bool` / `true` | 局部变量 | 通过 |
| C23 字面量 | `0b1010`、`1'000` | 通过 |
| `#elifdef` | `shared.htu` 与主文件 | 通过（`__TUZO__` 分支生效） |
| C `auto` 存储类 | `auto int acc = 0;` | 通过（保持 C 语义） |
| Tuzo `autotype` | `autotype deduced = kSlots;` | 通过（推导为 `int`） |
| Tuzo 类 + 跨方法 ivar 访问 | `@interface/@implementation`、`box->aligned` | 通过 |

期望输出（`interop.out`）：

```text
lang=tuzo score=13 null=0/1 kind=2 packed=5 c=a i=7 generic=10 copy=15 local=4 binary=10 big=1000 tiny=5
tuzo+c23 interop: ALL OK
```

## 本轮修复的问题

- **未加前缀的 `alignas` / `alignof` 被当成普通标识符**：C23 模式下漏词法登记，
  导致 `alignas(16) int x;` 被整条静默丢弃。现在与 `_Alignas` / `_Alignof` 同路。
- **C23 `auto` 推导被静默吞掉**：`auto count = 5;` 之前零声明、零诊断。设计上
  C 的 `auto` 存储类语义不重解释（推导标记是 `autotype`），现在明确报错并恢复。
- **枚举标签属性吞掉枚举成员**：`enum [[deprecated]] E { A, B }` 之前只留下空枚举。
- **结构体标签属性 + 声明符**：`struct [[gnu::packed]] S {...} g;` 之前丢属性
  （`sizeof` 变 8），修复后生成合法拼写且 `sizeof` 为 5；同时修正了
  `split_array_type` 把 `[[` 误判为数组后缀的问题。
- **文件级 `static_assert` 被提前到 `constexpr` 之前**：文件级 RawLine 曾随结构体
  提前到 Section 5，断言引用的 `constexpr` 常量尚未定义。现在断言留在变量之后。
- **ivar 上的属性/对齐被丢弃**：属性通道只覆盖了结构体字段与变量；现在类布局
  结构体逐 ivar 输出 `[[...]]` 前缀与合法 GNU 属性，内部 `__tuzo_*` 标记不外泄。

## 已知限制（不属于本用例的静默错误）

- `typeof(expr)` 的 expr 若是**对象指针**类型（如 `NPString *`），checker 仍把
  `typeof(...)` 当成标量处理而报错；`typeof_unqual(type)` 与标量 `typeof(expr)` 正常。
- C23 `auto` 类型推导**故意不支持**，会给出明确诊断；请用 `autotype`。
- `[[likely]]` / `[[unlikely]]` 会原样输出，但 clang 21 的 `-std=c23` 仍报
  "unknown attribute ... ignored"（clang 自身尚未实现，非 tuzoc 丢弃）。
- `thread_local`（`_Thread_local` 的 C23 小写别名）尚未登记。