# 57_c23_nullptr — C23 `nullptr` 与 `nullptr_t`

`nullptr` 是独立的 `nullptr_t` 类型的常量，不是 `void *`。可隐式转换为任意对象
指针类型和 `_Bool`，生成 C 时降级为 C17 空指针常量。

## 实现要点

- `void *p = nullptr;`、`int *q = nullptr;`、`_Bool b = nullptr;`（得 0）都合法。
- `_Generic(nullptr, void *: …)` 必须**不**选中 `void *`（C23 6.3.2.3：`nullptr_t`
  与 `void *` 是不同类型），本测试以 `generic=0` 为判据。
- `sizeof nullptr == sizeof(void *)`；`p == nullptr` / `q != nullptr` 走空指针比较。
- 默认方言拒绝 `nullptr` 并提示 C23 扩展；本目录用 `-std=c23`。

## 已知限制

- 差分与语义边界见 `crates/tuzoc/tests/c23_nullptr.rs` 和
  `docs/plans/c23_nullptr_evidence.md`。
