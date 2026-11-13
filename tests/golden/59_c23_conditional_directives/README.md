# 59_c23_conditional_directives — `#elifdef` / `#elifndef`

C23 条件指令，与 `#if`/`#elif` 共用条件栈。本目录不加 `-std=c23`：tuzoc 在两个
已建模方言中都接受它们（clang 仅以 `-Wc23-extensions` 警告），与预处理契约一致。

## 实现要点

- 指令名按完整标识符匹配：`#elifdefX` 是未知指令，不会按 `#elifdef` 前缀命中。
- 操作数是单个标识符，**不做宏展开**（C23 规定），判据是宏是否已定义；
  `#elifdef 1` 之类的非标识符操作数会报诊断。
- 只有被选中的分支进入生成 C；与 `#else`、嵌套 `#ifdef` 的交互在本测试的
  `first/second/nested` 三个值上固定下来。

## 已知限制

- 差分对照见 `crates/tuzoc/tests/c23_conditional_directives.rs` 与
  `crates/preprocessor/src/c_headers.rs` 的单元测试。
