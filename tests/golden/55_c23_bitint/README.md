# 55_c23_bitint — C23 `_BitInt(N)`

位精确整数类型：宽度与符号性是类型身份的一部分，生成 C 逐字保留拼写（C99 没有
等价写法），本目录同时验证 clang 布局规则下的 `sizeof`。

## 实现要点

- 支持 `_BitInt(N)` / `unsigned _BitInt(N)`，可出现在 typedef、struct 字段、局部
  声明与 `sizeof` 中；N 由前端校验（1..=BITINT_MAXWIDTH）。
- 尺寸判据对齐 clang：17 位 → 4 字节、33 位 → 8 字节、9 位 → 2 字节
  （按声明宽度向上取整到 2 的幂个字节）。
- 默认方言（C17）拒绝该拼写并报告 C23 扩展要求；本目录通过 `tuzoc.flags` 固定
  `-std=c23`。

## 已知限制

- tuzoc 自有布局引擎不推导 `_BitInt` 的宽度；涉及 `sizeof`/字段偏移的判据由生成
  C 经 clang 编译后求值（本测试即此路径）。需要编译期常量折叠的场景暂按不透明
  类型处理。
- 差分对照见 `crates/tuzoc/tests/c23_bitint.rs` 与
  `docs/plans/c23_bitint_evidence.md`。
