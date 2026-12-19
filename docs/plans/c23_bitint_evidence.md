# C23 `_BitInt` 切片证据记录（Phase 0）

> **2026-11-14 更新**：默认方言已改为 C23，显式 `-std=c17` 才回退旧行为；
> 下文探针记录保持取证当时（C23 需 `-std=c23` opt-in）的口径。

> 对应契约：`docs/plans/c23_frontend_contract.md` §5 Phase 0、§6 首批切片顺序。
> 本文件冻结 `_BitInt(N)` 实现前的规范依据、dialect 决策、clang 探针结果、
> ABI/布局模型与 codegen 策略。未在此列出的行为一律视为未验证。

## 1. 规范依据

基线：ISO/IEC 9899:2024（C23），文本取自 N3220 公开草稿
（<https://port70.net/~nsz/c/c23/n3220.html>，2026-11-13 核对）。
以下为逐字引用（换行按原文断行合并）。

### 6.7.3.1 语法与约束

> type-specifier: … `_BitInt ( constant-expression )` …

> The parenthesized constant expression that follows the `_BitInt` keyword shall be an
> integer constant expression N that specifies the width (6.2.6.2) of the type. The value
> of N for `unsigned _BitInt` shall be greater than or equal to 1. The value of N for
> `_BitInt` shall be greater than or equal to 2. The value of N shall be less than or equal
> to the value of `BITINT_MAXWIDTH` (see 5.2.5.3.2).

### 6.2.5p5（有符号位精确类型）

> A bit-precise signed integer type is designated as `_BitInt(N)` where N is an integer
> constant expression that specifies the number of bits that are used to represent the
> type, including the sign bit. Each value of N designates a distinct type.

脚注 30：

> Thus, `_BitInt(3)` is not the same type as `_BitInt(4)`.

### 6.2.5p8（无符号位精确类型）

> In addition to the unsigned integer types that correspond to the bit-precise signed
> integer types there is the type `unsigned _BitInt(1)`, which uses one bit to represent
> the type.

### 6.3.1.1（转换等级，本切片只记录、不实现）

> The rank of a bit-precise signed integer type shall be greater than the rank of any
> standard integer type with less width or any bit-precise integer type with less width.

> The rank of any unsigned integer type shall equal the rank of the corresponding signed
> integer type, if any.

> The rank of any standard integer type shall be greater than the rank of any extended
> integer type with the same width or bit-precise integer type with the same width.

### 5.2.5.3.2（BITINT_MAXWIDTH）

> The macro `BITINT_MAXWIDTH` represents the maximum width N supported by the declaration
> of a bit-precise integer (6.2.5) in the type specifier `_BitInt(N)`. The value
> `BITINT_MAXWIDTH` shall expand to a value that is greater than or equal to the value of
> `ULLONG_WIDTH`.

结论：N 是类型身份的一部分；`_BitInt(N)` 默认有符号，`signed _BitInt(N)` 等价；
`unsigned _BitInt(N)` 最低 1 位，有符号最低 2 位；上限是 target 的
`BITINT_MAXWIDTH`，不是本前端可自行设定的常量。

## 2. Dialect 决策

`_BitInt` 在 C17 中是合法标识符（`int _BitInt = 3;`），无条件识别为关键字会破坏
现有默认行为（契约 D3）。因此：

- 默认模式（C17 兼容基线）**不识别** `_BitInt`，行为与现状完全一致；
- 新增显式 opt-in 的 C23 模式（`-std=c23`），只在该模式下把 `_BitInt` 词法为关键字；
- 不做“看后面是否跟 `(`”的启发式解析——那会把 `_BitInt(8)` 形式的合法 C99
  函数调用/声明歧义化。

`-std=c17` 与缺省值等价；`-std=c23` 是当前唯一改变 dialect 的取值。默认值未被
修改，符合 D3。

## 3. Clang 探针（Phase 0 oracle）

环境：

- Apple clang version 21.0.0 (clang-2100.4.1.1)
- Target: arm64-apple-darwin27.2.0
- 默认 `__STDC_VERSION__` = 201710L（未传 `-std=`）；`_BitInt` 在默认模式下作为
  extension 被接受。

### 3.1 宽度约束

| 输入 | arm64 结果 |
| --- | --- |
| `unsigned _BitInt(0)` | error: unsigned _BitInt must have a bit size of at least 1 |
| `signed _BitInt(1)` | error: signed _BitInt must have a bit size of at least 2 |
| `_BitInt(1)` | error: signed _BitInt must have a bit size of at least 2 |
| `int _BitInt(8)` | error: cannot combine with previous 'int' declaration specifier |
| `unsigned _BitInt(8388608)` (x86_64 目标) | ok |
| `unsigned _BitInt(8388609)` (x86_64 目标) | error: unsigned _BitInt of bit sizes greater than 8388608 not supported |
| `unsigned _BitInt(129)` (arm64 目标) | error: unsigned _BitInt of bit sizes greater than 128 not supported |

`BITINT_MAXWIDTH`（探针测得）：arm64 / arm64-linux = 128；x86_64 = 8388608。

### 3.2 sizeof / alignof（arm64，同时适用于 x86_64 的 N ≤ 128）

| N | sizeof | alignof |
| --- | --- | --- |
| 8 | 1 | 1 |
| 17 | 4 | 4 |
| 33 | 8 | 8 |
| 64 | 8 | 8 |
| 65 | 16 | 16 |
| 128 | 16 | 16 |
| 1（unsigned） | 1 | 1 |

规则：`bytes = next_pow2(ceil(N/8))`，`size = align = bytes`。

### 3.3 超过 128 的 x86_64 布局（本前端暂不建模）

| N | sizeof | alignof |
| --- | --- | --- |
| 129 | 24 | 8 |
| 200 | 32 | 8 |

规则：`size = round_up(ceil(N/8), 8)`，`align = 8`。与 arm64 的规则不同，因此
本切片的 layout 模型只覆盖 N ≤ 128；更大的宽度在 checker 阶段报
unsupported-target/unsupported-feature 诊断，而不是猜测布局。

### 3.4 转换等级

`_Generic` 探针结果（clang 21，arm64）：

| 表达式 | 结果类型 |
| --- | --- |
| `_BitInt(8) + int` | `int` |
| `_BitInt(33) + int` | `_BitInt(33)` |
| `_BitInt(65) + int` | `_BitInt(65)` |
| `_BitInt(8) + _BitInt(17)` | `_BitInt(17)` |
| `unsigned _BitInt(8) + _BitInt(8)` | `unsigned _BitInt(8)` |
| `_BitInt(33) + long long` | `long long` |

这些结果与 6.3.1.1 的等级规则一致。TUIR 的 usual arithmetic conversions 与 `_Generic`
unevaluated result type 按这些案例选择相同的 C 类型；运行时溢出诊断仍不在本切片范围。

## 4. 本切片实现边界

| 层 | 本切片状态 |
| --- | --- |
| lexed | C23 模式下 `_BitInt` 为关键字；默认模式仍为标识符 |
| parsed | `_BitInt(N)` / `signed _BitInt(N)` / `unsigned _BitInt(N)`；N 用现有常量折叠器求值 |
| represented | `CstType`/`AstType` 携带 `is_bitint` + `bitint_width`（可选）+ 原文拼写 |
| checked | 常量性、N≥1/2、N≤BITINT_MAXWIDTH（按 target）、与 `int`/`long` 等混用报错 |
| lowered | TUIR 支持 `_BitInt` 标量算术、比较与 usual arithmetic conversions；类型由位宽和符号性标识 |
| emitted | passthrough：生成 C 直接写 `_BitInt(N)` / `unsigned _BitInt(N)`；记录在能力矩阵 |
| ABI | layout 模型覆盖 N ≤ 128（arm64 与 x86_64 一致区段）；更大宽度显式拒绝 |
| 算术/转换 | TUIR 支持标量 usual arithmetic conversions；运行时有符号溢出诊断仍未实现 |

Codegen 策略说明：`_BitInt` 没有 C99 等价降级，按契约 §3.4 不得伪造等价类型；
本切片把它作为**显式标记的 passthrough** 发射给 clang（clang 21 在默认
gnu17 模式下把 `_BitInt` 作为扩展接受）。前端自身完成语法、类型身份、宽度约束
与支持边界判定，未把语义判定交给后端；能力矩阵中 `emitted=passthrough`。

## 5. 诊断计划

| 场景 | 诊断 |
| --- | --- |
| 默认 dialect 下 `_BitInt(...)` | 不识别为关键字（按标识符处理，后续由既有语法规则报错） |
| N 不是整数常量表达式 | `bit-precise width must be an integer constant expression` |
| `unsigned _BitInt(0)` | `width of 'unsigned _BitInt' must be at least 1` |
| `_BitInt(1)` / `signed _BitInt(1)` | `width of signed '_BitInt' must be at least 2` |
| 超过 target `BITINT_MAXWIDTH` | `width N exceeds BITINT_MAXWIDTH (M) for target T` |
| 129 ≤ N ≤ BITINT_MAXWIDTH（布局未建模） | `bit-precise layout for width N is not modeled for target T` |
| 与 `int` / `long` / `short` / `char` 等组合 | `cannot combine '_BitInt' with other type specifiers` |

`sizeof` 等依赖类型布局的宽度表达式（`_BitInt(sizeof(int)*8)`）由现有折叠器
判为 opaque：保留原文并 passthrough，上限检查跳过；能力矩阵记录为已知限制。

## 6. 验收清单

- 标准依据：本文件 §1。
- 正反例：`crates/parser/tests/c23_bitint.rs`（语法/类型/诊断/默认模式不识别）。
- codegen：`crates/tuzoc/tests/c23_bitint.rs`（生成 C 拼写）。
- clang 差分：同一 fixture 用 clang 编译并运行，输出与 tuzoc 产物一致。
- 源位置：诊断 span 落在 `_BitInt` 关键字与宽度表达式上。
- 能力矩阵：`docs/plans/c_frontend_capability_matrix.md` 新增行。
- 回归：`cargo test --workspace`、`./test_all.sh -j8`、`./tests/multi_tu/run_multi_tu.sh`。

## 7. 实现与验证记录（2026-11-13）

- 方言开关：`tuzoc -std=c17|c23`，取值必须用 `=` 连接（与 clang 一致；`clang -std c23`
  同样报 unknown argument）。`c2x`/`gnu2x` 等价于 `c23`，`c17`/`c18`/`gnu17`/`gnu18`
  等价于默认；`-std` 后不带 `=` 时报错并提示 `-std=c23` 写法。解析在
  `Parser::set_c23_mode` 中只重分类当前 token；默认路径行为不变。多 TU 子进程
  （`TuPass`）转发 `-std=c23`。
- C 后端方言不随 `-std=c23` 改变：clang 21 在默认 gnu17 下以扩展接受 `_BitInt`，
  因此不向 C 编译器传 `-std=`（避免牵连 runtime.c 与既有生成代码）。
- 编辑器：`tuzo-lsp` 的 `AnalysisOptions.c23` 从服务器参数或项目的
  `compile_commands.json` / `compile_flags.txt` 读取，`analyze_for_editor` 设置
  `Pipeline::c23`；`crates/lsp/tests/session.rs::the_c23_dialect_reaches_the_analysis`
  以真实 stdio 会话验证。
- 实测：`tuzoc -std=c23 run` 的 `bitint_smoke` 输出 `-3 300 5 511 4 8`，其中
  `sizeof(_BitInt(17))=4`、`sizeof(_BitInt(33))=8`，与 clang 21 arm64 一致；
  9 位加法 `200 + 100` 得 `-212`（9 位回绕），与 C 语义一致；多 TU 探针同样通过。
- 回归：`cargo test --workspace` 全绿；`./test_all.sh -j8` 852/868 passed（0 failed，
  其余 canceled/expected-fail 与基线一致）；`./tests/multi_tu/run_multi_tu.sh`
  19 passed；`cargo test -p tuzo-lsp` 148 + 5 passed。
