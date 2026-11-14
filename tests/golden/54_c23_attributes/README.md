# 54_c23_attributes — C23 标准属性 `[[...]]`

`-std=c23` 描述 **Tuzo 源方言**：tuzoc 自解析标准属性组为语义 kind，
再根据语义重新生成规范 C23 `[[...]]` 输出。既不做 `__attribute__` 文本替换，
也不把源 token 原样透传；**使用属性时生成 C 需要 C23**（无属性的翻译单元
仍可输出 C99）。本目录用 `[[gnu::packed]]` 的 `sizeof` 做行为判据。

## 实现要点

- 属性是结构化 CST 模型（`CstAttributeGroup`），不是原始文本：声明前缀、`struct`
  关键字之后（`struct [[gnu::packed]] T`）、`typedef` 之前、语句内声明都合法。
- 语义解析（`crates/attrs/src/std_attr.rs`）：`[[...]]` 先解析为封闭的
  `StdAttrKind`，后续阶段不再按文本拼写判断属性。
- 输出规则：每个属性都从 `StdAttrKind` 重新生成规范 C23 拼写，参数按语义
  规范化（例如 `aligned(N)` 输出解析后的整数），而不是复制源 token：
  - 标准属性保持标准名字：`[[deprecated]]`、`[[maybe_unused]]`、
    `[[nodiscard]]`、`[[noreturn]]`、`[[fallthrough]]`、`[[nonnull]]`、
    `[[likely]]`、`[[unlikely]]`、`[[unsequenced]]`、`[[reproducible]]`。
  - 布局属性输出命名空间形式：`[[gnu::packed]]`、`[[gnu::aligned(N)]]`；
    其布局语义同时由 tuzoc 的 layout crate 独立计算。
  - 厂商属性按其解析后的命名空间/名字重新生成；未知属性保留结构化
    命名空间、名字与参数，由 C23 编译器按其规则处理。
  - 完全不生成 `__attribute__((...))` 文本；该 GNU 路径只服务源码中本来就
    写的 GNU attribute，与 C23 属性无关。
- `packed` 的语义（去 padding、对齐 1）由 tuzoc 的 layout crate 计算；
  输出同时保留 `[[gnu::packed]]` 交给 C23 编译器施加。`sizeof(struct Packed) == 5`
  验证布局没有被写丢。彻底不依赖 C23 的显式字节布局 lowering 是后续
  TUIR/codegen 步骤。
- 语句级属性同样自解析并重新生成：`[[fallthrough]];`、`[[likely]] if (...)`、
  `[[maybe_unused]] label:`；属性声明与属性前缀语句都保留在 C23 输出中。
- **坑（本目录暴露并已修复）**：`typedef` 的终止 `;` 就是声明边界。旧实现会在
  `;` 之后继续解析属性组，结果把下一条声明的 `[[...]]` 抢给 typedef（重复
  `[[deprecated]]`，且下一条 `struct` 丢掉 `packed`，属于静默 ABI 错误）。现在
  尾随属性只在 `;` 之前解析，并绑定到最后一个 declarator；回归见
  `crates/tuzoc/tests/c23_attributes.rs`。

## 已知限制

- 诊断类属性（deprecated 使用告警、nodiscard、nonnull、fallthrough 位置检查）
  的 checker 实现尚未落地；当前只完成语义解析与规范的 C23 输出。
- 输出依赖 C23 编译器识别这些属性；布局属性由 tuzoc layout crate 建模，
  但生成 C 仍把 `[[gnu::packed]]`/`[[gnu::aligned]]` 交给后端施加。
  `packed`/`aligned` 的显式字节布局 lowering 留给后续后端步骤。
