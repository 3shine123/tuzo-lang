# 54_c23_attributes — C23 标准属性 `[[...]]`

`-std=c23` 下解析并原样保留标准属性组，生成 C 仍交给 clang 应用语义（本目录用
`[[gnu::packed]]` 的 `sizeof` 和 `[[deprecated]]` 的保留位置做判据）。

## 实现要点

- 属性是结构化 CST 模型（`CstAttributeGroup`），不是原始文本：声明前缀、`struct`
  关键字之后（`struct [[gnu::packed]] T`）、`typedef` 之前、语句内声明都合法。
- 属性只影响生成的 C；`packed` 的布局由 clang 在编译生成 C 时施加，
  `sizeof(struct Packed) == 5` 验证 ABI 没有被写丢。
- **坑（本目录暴露并已修复）**：`typedef` 的终止 `;` 就是声明边界。旧实现会在
  `;` 之后继续解析属性组，结果把下一条声明的 `[[...]]` 抢给 typedef（重复
  `[[deprecated]]`，且下一条 `struct` 丢掉 `packed`，属于静默 ABI 错误）。现在
  尾随属性只在 `;` 之前解析，并绑定到最后一个 declarator；回归见
  `crates/tuzoc/tests/c23_attributes.rs`。

## 已知限制

- 语义（哪些属性合法、冲突诊断）由 clang 负责；tuzoc 只保证位置和拼写不丢。
- 生成 C 不带 `-std=c23` 编译，clang 会给出 `-Wc23-extensions` 警告，属预期。
