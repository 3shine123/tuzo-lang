# 60_autotype — `autotype` 局部类型推导

`autotype` 是**类型位置**的推导标记（C 的 `auto` 存储类保持原语义不变）。这里
覆盖块作用域局部变量与 `for` 初始化变量：完整静态推导，无 `int`/`id` 回退。

## 实现要点

- 推导源是 checker 对初始化表达式的静态类型：标量、`const` 指针、数组退化、
  函数指示符、带捕获的 block 字面量、字符串字面量、消息发送结果。
- 函数指示符按 C17 6.7.6.3p7 调整参数形状：`int sum3(int a[3])` 的
  `autotype fsum = sum3;` 得到 `int (*)(int *)`（checker 单独记录调整后的签名，
  因为 `AstType::from_cst_type` 会丢弃数组形状）。
- `instancetype` 初始值按静态已知接收者类解析（`[[Counter alloc] initWithValue:]`
  → `Counter *`）；无法静态定位的擦除接收者类型保持 `id`。
- 推导在 ARC 注入之前完成，因此 ARC/后续 pass 看到的都是已解析类型；生成 C 中
  不残留 `autotype` 标记。
- 无法推导时**报错**而不是猜测：取 `&block`/`&fnptr`、来自 C 头文件且没有
  Tuzo 可见类型的名字（如 `printf`）都被拒绝。

## 已知限制

- 只支持带初始化器的单声明（`autotype a = x;`），不引入后置返回类型，也不做
  函数返回类型推导。
- 规范与差分见 `docs/plans/autotype_design.md`、
  `crates/tuzoc/tests/autotype.rs`、`tests/autotype_test.tuzo`。
