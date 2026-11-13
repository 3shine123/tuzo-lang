# 58_c23_enum_underlying — C23 固定底层类型枚举

`enum E : T` 让底层类型决定枚举的宽度、对齐和枚举常量的类型；生成 C 逐字保留
该拼写，交给 C23 编译器应用。

## 实现要点

- `enum E : unsigned char`：`sizeof(enum E) == 1`，`struct S { char c; enum E e; }`
  为 2 字节；枚举常量 `A` 的类型是 `unsigned char`（`_Generic` 选中
  `unsigned char`）。
- `enum W : unsigned long long`：`sizeof`/`_Alignof` 均为 8，常量 `WA` 类型为
  `unsigned long long`。
- typedef（`typedef enum E E2;`）与普通枚举别名路径共用；默认方言（C17）拒绝
  `: 类型` 并报告 C23 扩展要求。

## 已知限制

- 枚举值的常量折叠仍由前端完成；超出底层类型范围时的诊断与 clang 的差分见
  `crates/tuzoc/tests/c23_enum.rs` 与 `docs/plans/c23_enum_evidence.md`。
