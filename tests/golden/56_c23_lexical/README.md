# 56_c23_lexical — C23 词法（0b / 数字分隔符 / `u8'c'`）

三类 C23 词法新增：二进制常量、整数与浮点字面量中的 `'` 分隔符、`u8'c'` 字符
常量（类型是 `unsigned char`）。生成 C 一律降级为 C17 等价拼写。

## 实现要点

- `0b1010'0101` 归一为十进制值；`1'000'000`、`0x1'FF`、`1'234.5` 去掉分隔符；
  `u8'q'` 生成 `(unsigned char)'q'`，因此 `_Generic(u8'q', unsigned char: …)`
  选中 `unsigned char`，`sizeof(u8'q') == 1`。
- 非法拼写（`0b102`、`0b`、`1''000`、`08`）在字面量自身 span 报
  `invalid numeric literal ...`，默认方言不接受这些写法。
- `tuzoc.flags` 固定 `-std=c23`；同一 fixture 在
  `crates/tuzoc/tests/c23_lexical.rs` 与 clang `-std=c23` 做差分。

## 已知限制

- 生成 C 中不得残留 `0b` / `1'` / `u8'`（测试断言），因此 C17 编译器也能消费输出。
