# 62_c23_constexpr — C23 `constexpr` 与 `typeof_unqual`

`constexpr` 是 C23 的对象存储类说明符（ISO/IEC 9899:2024 6.7.1）：隐含 `const`，
初始化器必须是常量表达式，不能与 `extern` / `_Thread_local` 组合，不能是
volatile / `_Atomic` 类型；`constexpr` 指针只能用空指针常量初始化。本目录同时
覆盖 `typeof_unqual`（6.7.3.6）的声明形式。

## 实现要点

- 只有 `-std=c23` 才把 `constexpr` / `typeof_unqual` / `__typeof_unqual__` 作为
  关键字；C17 下它们仍是普通标识符（`int constexpr = 3;` 合法）。
- 前端按 clang 21 的约束诊断：对象位置之外（函数、形参、结构体成员、typedef）
  一律报错；常量初始化器、空指针规则、顶层 volatile / `_Atomic` 逐条检查；
  逗号声明链按每个 declarator 分别校验并登记。
- 常量登记让后续声明可以引用前面的 `constexpr` 对象（文件级扁平近似，与既有
  枚举常量表同一口径）。
- 生成 C 逐字保留 `constexpr` 说明符（C99 无等价写法）；显式 `const` 落在基类型
  （`constexpr const char *p` 不会丢掉 pointee 的 `const`）。`-std=c23` 时后端
  也用 C23 编译，`typeof_unqual`、`nullptr` 等拼写因此合法。
- `_Thread_local` 拼写现在与 GNU `__thread` 走同一存储类通道，因此
  `constexpr _Thread_local` 的组合诊断可达；生成 C 统一写作 `__thread`。

## 已知限制

- `constexpr` 常量表是文件级扁平结构，块作用域内的同名对象可能遮蔽外层常量而
  不被建模（与 `enum_consts` 的既有近似一致）。
- `typeof_unqual` 仍按原始拼写透传（与 `typeof` 相同），不做类型推导；`sizeof`
  作用于 `typeof(...)` 的类型名形式仍受既有 typeof 限制。
- 差分对照见 `crates/parser/tests/c23_constexpr.rs`、
  `crates/tuzoc/tests/c23_constexpr.rs` 与
  `docs/plans/c23_constexpr_evidence.md`。
