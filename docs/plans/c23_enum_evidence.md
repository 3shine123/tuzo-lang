# C23 固定底层类型 enum 切片证据记录

> **2026-11-14 更新**：默认方言已改为 C23，显式 `-std=c17` 才回退旧行为；
> 下文探针记录保持取证当时（C23 需 `-std=c23` opt-in）的口径。

> 对应契约：`docs/plans/c23_frontend_contract.md` 冻结条款
> “固定底层类型 enum 必须把底层类型、枚举兼容类型、枚举常量值范围和 ABI
> 信息纳入语义/布局模型；不得只保留 enum 拼写”，以及 §3.1（保留原始拼写）、
> §3.4（C99 输出/拒绝策略）、§6 切片验收。
> 本文件冻结该切片的规范依据、dialect 决策、Clang 探针、实现边界与测试。
> 未在此列出的行为一律视为未验证。

## 1. 规范依据

基线：ISO/IEC 9899:2024（C23），文本取自 N3220 公开草稿
（<https://port70.net/~nsz/c/c23/n3220.html>，2026-11-13 核对）。逐字引用如下
（换行按原文合并）。

### 6.7.3.3 Enumeration specifiers — 语法

> enum-specifier:
>        enum attribute-specifier-sequenceopt identifieropt enum-type-specifieropt
>                             { enumerator-list }
>        enum attribute-specifier-sequenceopt identifieropt enum-type-specifieropt
>                             { enumerator-list , }
>        enum identifier enum-type-specifieropt
>
> enum-type-specifier:
>        : specifier-qualifier-list

### 6.7.3.3p2

> All enumerations have an underlying type. The underlying type can be explicitly
> specified using an enum type specifier and is its fixed underlying type. If it is
> not explicitly specified, the underlying type is the enumeration’s compatible
> type, which is either char or a standard or extended signed or unsigned integer
> type.

### 6.7.3.3p3（Constraints，常量值范围）

> For an enumeration with a fixed underlying type, the integer constant expression
> defining the value of the enumeration constant shall be representable in that
> fixed underlying type. If the value of an enumeration constant without a
> defining constant expression for an enumeration with fixed underlying type is
> obtained by adding 1 to the previous enumeration constant, the value of that
> previous enumeration constant shall not be the maximum value of the underlying
> type.

### 6.7.3.3p5（Constraints，底层类型本身）

> If an enum type specifier is present, then the longest possible sequence of
> tokens that can be interpreted as a specifier qualifier list is interpreted as
> part of the enum type specifier. It shall name an integer type that is neither
> an enumeration nor a bit-precise integer type. The underlying type of the
> enumeration is the unqualified, non-atomic version of the type specified by the
> type specifiers in the specifier qualifier list.[135]
>
> 135) The specifier qualifier list is not a context listed in 6.7.6 as permitted
> for alignment specifiers, so the presence of an alignment specifier in the list
> violates a constraint.

### 6.7.3.3p6（Constraints，独立声明形式）

> An enum specifier of the form
>                          enum identifier enum-type-specifier
> may not appear except in a declaration of the form
>                          enum identifier enum-type-specifier ;
> unless it is immediately followed by an opening brace, an enumerator list (with
> an optional ending comma), and a closing brace.

### 6.7.3.3p7、p8（Constraints，重复声明一致性）

> 7 If two enum specifiers that include an enum type specifier declare the same
> type, the underlying types shall be compatible.
>
> 8 An enumeration with a fixed underlying type shall be defined with an enum
> type specifier. No enum specifier for an enumeration without a fixed underlying
> type shall include an enum type specifier.

### 6.7.3.3p12、p16（语义：枚举常量类型与兼容性）

> 12 During the processing of each enumeration constant in the enumerator list,
> the type of the enumeration constant shall be:
>        — the previously declared type, if it is a redeclaration of the same
>          enumeration constant; or,
>        — the enumerated type, for an enumeration with fixed underlying type; or,
>        — int, if …（无 `=` 的首个常量等）
>
> 16 The enumeration member type for an enumerated type with fixed underlying
> type is the enumerated type. The enumerated type is compatible with the
> underlying type of the enumeration. After possible lvalue conversion a value of
> the enumerated type behaves the same as the value with the underlying type, in
> particular with all aspects of promotion, conversion, and arithmetic. Conversion
> to the enumerated type has the same semantics as conversion to the underlying
> type.[141]

脚注 141 说明：兼容类型为 `bool` 时枚举值行为与 `bool` 完全相同
（成员只能是 `false`/`true`）。

### 6.4.4.4p2（枚举常量的类型，与上面的 p12/p16 呼应）

> An identifier declared as an enumeration constant for an enumeration without a
> fixed underlying type has either type int or the enumerated type, as defined in
> 6.7.3.3. An identifier declared as an enumeration constant for an enumeration
> with a fixed underlying type has the associated enumerated type.

## 2. Dialect 决策

- `enum E : T` 仅在 `-std=c23` 下解析为固定底层类型。默认方言（gnu17）下
  `:` 紧跟 enum tag 不是任何合法 C 声明的一部分，因此**明确拒绝**：
  `enumeration types with a fixed underlying type are a C23 extension; pass -std=c23`，
  并在声明末尾恢复（跳过类型拼写与配平的 `{…}`），不静默丢弃声明。
- 修复前（本切片之前）默认方言会把 `enum E : T { … };` 当成声明说明符路径，
  静默丢掉整条 enum 声明且不报错；即使兼容性允许经决策引入语法差异，静默误解析
  仍不可接受，本切片一并修正。
- 生成 C 原样保留 `enum E : T`，后端在 `-std=c23` 时以 `-std=c23` 编译
  （`crates/tuzoc/src/main.rs` 的方言开关已经如此），属于 **passthrough**，
  不是私有扩展变通。

## 3. Clang 21 探针（Apple clang 21.0.0 / arm64-apple-darwin27.2.0）

命令形如 `clang -std=<dialect> -fsyntax-only p.c`（C17 拒绝项用
`-pedantic-errors` 观察方言报错）。

| 输入（`-std=c23`） | Clang 结果 | tuzoc 结果 |
|---|---|---|
| `enum E : unsigned char { A = 1, B = 255 };` | 通过 | 通过（`run` 值一致） |
| `enum E : short;` + `enum E : short { A = 1 };` | 通过 | 通过 |
| `enum : int { A = 3 };`（匿名固定 enum） | 通过 | 通过 |
| `typedef unsigned char uc; enum E : uc { A = 255 };` | 通过 | 通过（生成的 C 展开为 `unsigned char`，见 §5） |
| `enum E : const unsigned char { Z = 3 };` | 警告 `'const' qualifier in enumeration underlying type ignored [-Wunderlying-cv-qualifier-ignored]`，继续 | 接受，底层类型去限定 |
| `enum E : _Atomic(short) { … };` | 错误 `'_Atomic' qualifier ignored; operations involving the enumeration type will be non-atomic` | 同文诊断 |
| `enum A : _Atomic short { … };` | 同上 | 同文诊断 |
| `enum F : float { FA };` | 错误 `non-integral type 'float' is an invalid underlying type` | 同文诊断 |
| `enum L : long double { … };` | 同上（`long double`） | 同文诊断 |
| `enum B : _BitInt(8) { X = 1 };` | 错误 `'_BitInt(8)' is an invalid underlying type` | 同文诊断 |
| `enum I : __int128 { A };` | 通过（扩展整数类型） | 接受（宽度未建模，值范围不折叠校验） |
| `enum B : _Bool { X = 2 };` | 错误 `enumerator value is not representable in the underlying type 'bool'` | `enumerator value 2 is not representable in the underlying type 'bool'` |
| `enum B : _Bool { X = 1 };` | 通过 | 通过 |
| `enum R : unsigned char { RA = 256 };` | 错误 `enumerator value 256 is not representable in the underlying type 'unsigned char'` | 同文诊断 |
| `enum A : unsigned char { X = -1 };` | 通过（N 位补码范围 `-2^(N-1)..2^N-1`） | 通过 |
| `enum C : char { X = -129 };` | 错误 `enumerator value -129 is not representable in the underlying type 'char'` | 同文诊断 |
| `enum E : unsigned short { X = 65535 };` | 通过 | 通过 |
| `enum F : int { X = -2147483649 };` | 错误（不可表示） | 同文诊断 |
| `enum G : unsigned char { X = 255, Y };` | 错误 `enumerator value 256 is not representable in the underlying type 'unsigned char'` | 同文诊断（自增折叠后同样校验） |
| `enum E : int x;` | 错误 `non-defining declaration of enumeration with a fixed underlying type is only permitted as a standalone declaration; missing list of enumerators?` | 同文诊断 |
| `enum E : int { A = 1 };` + `enum E : short { B = 2 };` | 错误 `enumeration redeclared with different underlying type 'short' (was 'int')` | 同文诊断 |
| `enum E;` + `enum E : short;` | 错误 `enumeration previously declared with nonfixed underlying type` | 同文诊断 |
| `enum E : short;` + `enum E;` | 错误 `enumeration previously declared with fixed underlying type` | 同文诊断 |
| `enum F : int { A = 1 }; _Generic(A, int: 1, default: 3)` | 选 `int`（兼容） | passthrough，Clang 选 `int` |
| `_Generic(A, int: 1, enum F: 2, …)`（`enum F : int`） | 错误 `type 'enum F' in generic association compatible with previously specified type 'int'` | passthrough，由后端报同错 |
| `sizeof(enum E)`（`: unsigned char`）、`_Alignof(enum W)`（`: unsigned long long`） | 1 / 8 | 1 / 8 |
| `struct S { char c; enum E e; }`（`: unsigned char`） | `sizeof == 2` | `sizeof == 2` |

C17 对照：`clang -std=c17 -pedantic-errors` 对
`enum E : unsigned char { … };` 报
`enumeration types with a fixed underlying type are a C23 extension [-Werror,-Wc23-extensions]`；
tuzoc 默认方言给出同义诊断（§2）。

差分 fixture（`crates/tuzoc/tests/c23_enum.rs::c23_enum_run_matches_clang`）
实际运行同一程序：`tuzoc -std=c23 run` 与 `clang -std=c23` 的 stdout 逐字节一致
（`_Generic` 选择、`sizeof`、`_Alignof`、枚举值）。

## 4. 实现

- `crates/cst/src/cst.rs`、`crates/ast/src/ast.rs`
  - `CstDeclData::Enum` / `AstDeclData::Enum` 新增
    `underlying: Option<Box<…Type>>` 与四字段来源 span
    （`underlying_line/col/end_line/end_col`）。
- `crates/parser/src/parser.rs`
  - 独立形式判定：tag 后的 `:` 一律交给 `parse_enum`（C23 解析底层类型，
    C17 报方言诊断并恢复），不再走声明说明符路径。
  - `parse_enum` 用 `parse_type_full` 读取底层类型（可识别 `_Atomic(T)` 应用形式）；
    记录类型 token 起点与结束位置；`enum E : T;` 前向声明、`{ … }` 定义、
    匿名 `enum : T { … }` 三条路径都携带底层类型。
  - 6.7.3.3p6：非定义形式不得带声明符，按 Clang 同文诊断并恢复到 `;`。
- `crates/binder/src/binder.rs`：enum 模式忽略新字段，成员仍按
  `SymbolKind::Variable` 登记。
- `crates/elaborator/src/elaborator.rs`：底层类型与 span 原样转入 AST。
- `crates/checker/src/lib.rs`
  - 新表 `enum_underlyings`（tag → 底层类型）、`enum_const_types`
    （枚举常量 → 底层类型）、`enum_plain_tags`（无固定底层类型的 tag）。
  - 6.7.3.3p5：`_Atomic`（限定符与应用形式）报 Clang 同文错误；`_BitInt(N)`
    单独措辞；其余非整数报 `non-integral type 'T' is an invalid underlying type`；
    `const`/`volatile` 去掉后存储。
  - 6.7.3.3p7/p8：同一 tag 的固定底层类型必须一致；固定/非固定混用双向拒绝。
  - 6.7.3.3p3：折叠后的枚举常量值按 N 位补码范围
    `[-2^(N-1), 2^N-1]` 校验（与 Clang 实测一致），spans 指向值表达式。
  - 枚举常量的类型：`enum_const_types` 命中时优先于既有 `int` 建模
    （`VarRef` 推断路径）。
- `crates/layout/src/lib.rs`
  - 固定底层 enum 以 tag 名登记为同尺寸/对齐的布局项，struct 字段布局经既有
    `Engine` 解析；普通 enum 不登记（保持原行为）。
- `crates/codegen/src/codegen.rs`
  - `CgDeclData::Enum` 携带 `underlying` 与 `is_forward`；重发射
    `enum Name : T;` / `enum Name : T { … };`（含属性位置）。
  - Section 4 把 enum 提升到 typedef 之前（ivar 列表可能引用 enum 类型），
    因此底层类型若拼写为本地 typedef，发射时按 typedef 链展开为其整数拼写
    （`enum E : uc` → `enum E : unsigned char`，类型等价）。

源位置：底层类型 span 来自类型 token 区间；值范围诊断用值表达式的
`line/col/end_*`；全部经既有 `check_error_over` 走 `SourceSpan`/`SourceMap`
投影，没有新增行列机制。

## 5. C99 输出 / 拒绝策略

- **passthrough（显式）**：生成的 C 原样保留 `enum E : T`，tuzoc 在
  `-std=c23` 下以 `-std=c23` 调用后端。无法用 C99 拼写表达同一 ABI，
  故不做降级；默认方言不生成代码（前端拒绝）。
- **typedef 底层类型展开**：enum 被提升到 typedef 之前发射，若底层类型是
  本地 typedef，生成 C 用 typedef 的真实整数拼写；6.7.3.3p5 规定底层类型是
  named type 的 unqualified 版本，二者类型相同，属于可证明等价。
- **前端拒绝**（不生成 C）：非整数/`_Atomic`/`_BitInt` 底层类型、值不可表示、
  非独立声明形式、底层类型不一致的重复声明、固定/非固定混用、以及默认方言下
  使用 `:` 语法。

## 6. 测试

- `crates/parser/tests/c23_enum.rs`（`cargo test -p tuzo-parser --test c23_enum`，
  7 passed）：底层类型与 span 保留、前向声明、匿名固定 enum、typedef 拼写与
  `_Atomic(T)` 应用形式、非独立声明诊断、默认方言诊断与恢复、普通 enum 在两种
  方言下不变。
- `crates/tuzoc/tests/c23_enum.rs`（`cargo test -p tuzoc --test c23_enum`，
  5 passed）：
  - `fixed_enum_spelling_survives_to_the_generated_c`：typedef 底层类型展开、
    前向/定义拼写、枚举值保留；
  - `constraint_violations_use_the_clang_diagnostics`：float、`_BitInt(8)`、
    `_Atomic`、越界值、`_Bool` 越界、底层类型不一致、固定/非固定混用逐字匹配；
  - `representable_values_and_qualifiers_are_accepted`：补码范围边界、
    `const`/`volatile` 忽略；
  - `default_dialect_rejects_the_fixed_underlying_type`；
  - `c23_enum_run_matches_clang`：与 `clang -std=c23` 的 stdout 逐字节比较
    （无 clang 时显式跳过并打印原因）。
- `crates/layout/src/lib.rs` 的 `c23_enum_layout_tests`（3 项）：enum 自身
  size/align、struct 字段偏移与尾部对齐、普通 enum 不登记。

## 7. 已知限制

- **typedef 底层类型按整数信任**：checker 不解析 file-scope typedef 的真实类型
  （与既有 `builtin_prim_type` “typedefs stay Named — never guesses” 一致），
  因此 `typedef float fl; enum E : fl` 会被接受并交由后端报错；值范围也无法
  对 typedef 底层类型校验（宽度未知）。生成的 C 会展开为真实拼写，错误不会被
  静默吞掉。
- **小写 `bool` 不是关键字**：lexer 只把 `BOOL`/`_Bool` 映射到 `TypePrim::Bool`；
  `enum B : bool { X = 2 }` 中的 `bool` 若来自用户 typedef 则按未解析整数处理
  （不做范围校验）。`_Bool` 拼写走 1 位补码规则。
- **`__int128` 等扩展整数**：被视为整数底层类型，但 128 位范围未折叠校验。
- **不透明的枚举常量值**：值为 `sizeof(...)` 等依赖布局的表达式时 parser 保留
  原文、不折叠，本切片无法对其做范围校验（与既有 opaque enum 行为一致）。
- **enum 与 struct/union 同 tag 名**：C 允许 `struct E` 与 `enum E` 并存，而
  layout crate 的布局表只按裸名索引；两者同时出现时 LSP 悬停尺寸可能取错条目
  （仅影响 LSP 展示，不影响生成 C）。
- **enum 定义后的尾随声明符**（`enum E { A } e;`、`enum E : short { A } e;`）：
  parser 的独立形式路径不接声明符，`e` 不会登记为变量——这是普通 enum 的既有
  限制，本切片未扩大范围，也未引入静默误编译（使用 `e` 会报未声明）。
- **不跟踪完整性**：`enum E : short;` 之后是否最终定义不做 in-complete 检查
  （C 允许前向声明；仅跟踪底层类型一致性）。

## 8. 回归基线（2026-11-13）

- `cargo test --workspace`：92 个 test target 全部 `ok`，649 passed，0 failed。
- `./test_all.sh -j8`：896/911 passed，0 failed，10 canceled、5 expected-fail、
  34 ARC→MRC retry。
- `./tests/multi_tu/run_multi_tu.sh`：19 passed，0 failed。
- 专项：`cargo test -p tuzo-parser --test c23_enum` 7 passed、
  `cargo test -p tuzoc --test c23_enum` 5 passed（含 clang 差分）、
  `cargo test -p tuzo-layout` 13 passed（其中 3 项为本切片新增的 ABI 对照）。
