# C23 词法收尾切片证据记录（二进制常量、数字分隔符、`u8` 字符常量）

> **2026-11-14 更新**：默认方言已改为 C23，显式 `-std=c17` 才回退旧行为；
> 下文探针记录保持取证当时（C23 需 `-std=c23` opt-in）的口径。

> 对应契约：`docs/plans/c23_frontend_contract.md` §3.1（词法保留原始拼写与独立数值）、
> §3.4（C99 输出/拒绝策略）、§5 Phase 1、§6 切片验收。
> 本文件冻结该切片的规范依据、dialect 决策、Clang 探针、实现边界与测试。
> 未在此列出的行为一律视为未验证。

## 1. 规范依据

基线：ISO/IEC 9899:2024（C23），文本取自 N3220 公开草稿
（<https://port70.net/~nsz/c/c23/n3220.html>，2026-11-13 核对）。逐字引用如下
（换行按原文合并）。

### 6.4.4.2 Integer constants

> An integer constant begins with a digit, but has no period or exponent part. It may
> have a prefix that specifies its base and a suffix that specifies its type. An optional
> separating single quote character (`'`) in an integer or floating constant is called a
> **digit separator**. Digit separators are ignored when determining the value of the
> constant.

> A binary constant consists of the prefix `0b` or `0B` followed by a sequence of the
> digits `0` or `1`.

> The value of a decimal constant is computed base 10; that of an octal constant, base 8;
> that of a hexadecimal constant, base 16; that of a binary constant, base 2. The
> lexically first digit is the most significant.

标准语法（6.4.4.2 及附录 A.2.5）把分隔符限制在“两个数字之间”：

```text
decimal-constant: nonzero-digit | decimal-constant 'opt digit
octal-constant:   0 | octal-constant 'opt octal-digit
binary-constant:  binary-prefix binary-digit | binary-constant 'opt binary-digit
```

即分隔符只能出现在同一数字序列的两个数字之间：`1'000`、`0x1'FF`、`0b1010'0101`
合法；`1.'5`、`0x'FF`、`1''000`、尾随 `1'` 不合法。标准示例
（6.4.4.2 EXAMPLE 1）明确 `0x'FFFF'FFFF` 是“invalid hexadecimal constant
(`'` cannot appear after `0x`)”。

### 6.4.4.4 Character constants

> A UTF-8, UTF-16, or UTF-32 character constant shall not contain more than one
> character.

脚注 73：

> For example `u8'ab'` violates this constraint.

> A UTF-8 character constant has type `char8_t`.

`char8_t` 在 C23 中是无符号整数类型（`<uchar.h>` 定义）。clang 21 的
`_Generic(u8'a', unsigned char: 1)` 选中 `unsigned char`，本仓库因此把它建模为
`unsigned char`（尚无独立 `char8_t` 类型身份，见 §7）。

未验证项：本轮没有逐字核对 6.4.4.2 关于“分隔符必须位于数字之间”的约束句
（N3220 只用语法产生式表达），`1.'5` / `0x'FF` 等边界以语法产生式与 Clang 探针
为准。

## 2. Dialect 决策

- 三项词法扩充都只在 `-std=c23` 下生效（D3：默认方言行为不变）：
  - 默认方言下 `0b1010` 仍是整数 `0` + 标识符 `b1010`，`1'000` 仍是整数 + 字符常量，
    `u8'a'` 仍是标识符 `u8` + 字符常量，最终由既有语法规则报错；
  - 这与改动前一致，不新增默认方言的接受或拒绝。
- Clang 在 C17 下把二进制常量当扩展接受（`-pedantic-errors` 才报
  `-Wc23-extensions`），`u8'a'` 在 C17 下是 `u8` 标识符。tuzoc 选择“需要显式
  `-std=c23`”，比 clang 更严格；偏差记录在能力矩阵。
- `08` 的行为修正：旧实现把 `08` 当作十进制 8 静默接受；现在所有方言都报
  `invalid numeric literal`。这只改变**非法 C** 的处理，不改变任何合法程序。

## 3. Clang 21 探针（Apple clang 21.0.0 / clang-2100.4.1.1，arm64-apple-darwin27.2.0）

命令形如 `clang -std=<dialect> [-pedantic-errors] -fsyntax-only p.c`。

| 输入 | `-std=c17` | `-std=c23` |
|---|---|---|
| `0b1010` | 接受为扩展；`-pedantic-errors` 下 `binary integer literals are a C23 extension [-Wc23-extensions]` | 通过 |
| `0B11` | 同上（`0b`/`0B` 等价） | 通过 |
| `1'000` | `missing terminating ' character [-Winvalid-pp-token]` | 通过 |
| `1'000.5` | `missing terminating ' character` | 通过 |
| `0x1'FF` | `missing terminating ' character` | 通过 |
| `0b1010'0101` | `binary integer literals are a C23 extension`（`-pedantic-errors`） | 通过 |
| `0b` / `0b2` | `invalid digit 'b' in octal constant` | 同左（`0b` 后无二进制数字不构成二进制常量） |
| `0b102` | `invalid digit '2' in binary constant` | 同左 |
| `1''000` | `empty character constant [-Winvalid-pp-token]` | 同左（拒绝） |
| `1.'5` | `missing terminating ' character` | `digit separator cannot appear at start of digit sequence` |
| `1'`（尾随） | `missing terminating ' character` | 同左（拒绝） |
| `0x'FF` | `invalid suffix 'x' on integer constant` | `invalid suffix 'x'FF' on integer constant` |
| `08` | `invalid digit '8' in octal constant` | 同左 |
| `u8'a'` | `use of undeclared identifier 'u8'` | 通过 |
| `u8'ab'` | `use of undeclared identifier 'u8'` | `Unicode character literals may not contain multiple characters` |
| `u8''` | `empty character constant` | `empty character constant` |

类型与值探针（`-std=c23`，arm64）：

| 探针 | 结果 |
|---|---|
| `_Generic(u8'a', unsigned char: 1, default: 0)` | `1` |
| `_Generic('a', int: 1, default: 0)` | `1` |
| `sizeof(u8'a')` / `sizeof('a')` | `1` / `4` |
| `u8'\xE9'` 的值 | `233` |
| `0b1010` / `1'000'000` / `0x1'FF` / `1'234.5` 的值 | `10` / `1000000` / `511` / `1234.5` |

结论：tuzoc 的接受/拒绝集合与 clang `-std=c23` 一致；诊断措辞统一为
`invalid numeric literal \`...\`` / `invalid character constant \`...\``，不复制
clang 的具体错误分类（后续可按需细化）。

## 4. 实现

- `crates/lexer/src/token.rs`
  - 新增 `TokenKind::InvalidNumber` / `TokenKind::InvalidCharConstant`：词法器拒绝
    给出错误数值，由 parser 在该 token 的 span 上报诊断，避免旧实现的“静默 0/8”。
- `crates/lexer/src/lexer.rs`
  - 二进制分支：`0b`/`0B` 后必须至少一个 `0`/`1`（含分隔符）；`2`–`9`、非法分隔符
    或空序列 → `InvalidNumber`。
  - 十六进制、十进制/八进制与浮点路径共用 `separator_is_legal`：`'` 两侧必须是
    同一数字序列的数字；`1.'5`、`1.'`、`0x'FF`、`1''000` → `InvalidNumber`。
  - `octal_spelling_is_valid`：以 `0` 开头且含 `8`/`9` 的整数拼写（`08`）→
    `InvalidNumber`（所有方言）。
  - `scan_char_literal(start, line, col, utf8)`：`u8'...'` 必须恰含一个 c-char，
    否则 `InvalidCharConstant`；普通 `'ntlm'` 仍保留多字符打包值。
  - `scan_int_suffix` 统一 `u/U/l/L` 后缀，二进制常量与其它进制得到相同
    `int_suffix` 位。
- `crates/parser/src/parser.rs`
  - `parse_int_literal_text` 先去掉 `'`，再按 `0b`/`0x`/八进制/十进制求值；
    浮点 arm 去分隔符后 `parse::<f64>`。
  - `parse_primary` 对 `InvalidNumber` / `InvalidCharConstant` 立即报错并消费整个
    token（span 覆盖完整拼写），不产生表达式节点。
  - `u8'c'` 的 primary 预置 `expr_type = unsigned char`，让类型穿过 elaborator。
- `crates/elaborator/src/elaborator.rs`：字符常量 arm 把 CST 的 `expr_type`
  传到 AST。
- `crates/checker/src/lib.rs`：字符常量推断保留预置的 unsigned-char 类型；
  普通字符常量沿用既有 `char` 建模（C 标准为 `int`，本仓库既有行为未变）。
- `crates/codegen/src/codegen.rs`：类型为 `unsigned char` 的字符常量发射
  `(unsigned char)'c'`，这是 C17 合法拼写，不需要后端方言开关。
- `crates/preprocessor/src/preprocessor.rs`：`#if` 常量表达式分词把 `'` 纳入
  数字序列（`1'000`、`0b1010'0101`），再在求值前过滤；二进制求值本已支持。

源位置：字面量诊断由 parser 用 token 的 line/column 与 `end_col` 直接产生，
沿用既有 `SourceSpan`/`SourceMap` 投影，没有新增行列机制。

## 5. C99 输出 / 拒绝策略

- 二进制常量与数字分隔符只影响**前端取值**：AST 保存 `i64`/`f64` 值，codegen
  发射普通十进制/浮点拼写（`0b1010'0101` → `165`，`1'234.5` → `1234.5`），
  生成 C 中不再出现 `0b`、`'` 或 `u8'`。
- `u8'c'` 没有 C17 等价类型拼写：降级为 `(unsigned char)'c'`。对 ASCII c-char
  与 `\xNN`/八进制转义，值与 clang 一致；因此是**可证明等价的降级**，不是
  passthrough。
- 非法拼写在 parser 阶段拒绝并给出 span；`-rewrite-tuzo` 不生成 C。
- 已知不支持（不静默接受）：
  - `u8` 字符串字面量与 `u`/`U`/`L` 字符/字符串前缀（词法仍按旧路径，可能报
    标识符错误）；
  - 多字节 UTF-8 字符的 `u8'é'`（按字节计数，被误判为多字符 → 拒绝）；
  - 十六进制浮点常量（`0x1.8p1`）；
  - 分隔符在 `#if` 中与方言无关地接受（见 §7）。

## 6. 测试

- `crates/lexer/src/lexer.rs` 单测（`cargo test -p tuzo-lexer`，22 passed）：
  `c23_binary_and_separator_literals_lex`、
  `separators_and_binary_stay_c17_lexing_without_the_dialect`、
  `malformed_c23_literals_are_invalid_tokens`、
  `c23_utf8_character_constants_are_one_token`、
  `utf8_character_prefix_needs_the_c23_dialect`。
- `crates/parser/tests/c23_lexical.rs`（`cargo test -p tuzo-parser --test c23_lexical`，
  6 passed）：值、浮点值、虚数后缀去分隔符、`u8` 类型、非法拼写诊断、默认方言拒绝。
- `crates/tuzoc/tests/c23_lexical.rs`（`cargo test -p tuzoc --test c23_lexical`，
  4 passed）：C17 降级拼写、run 模式值、clang 差分 fixture、默认方言拒绝；
  诊断 span（line/col/end_col）逐项断言。
- `crates/preprocessor/src/preprocessor.rs`：
  `if_accepts_c23_binary_constants_and_digit_separators`（35 passed）。
- Clang 差分 fixture：`c23_literals_run_matches_clang` 把同一源程序分别交给
  `clang -std=c23` 与 `tuzoc -std=c23 run`，逐字节比较 stdout；本机输出
  `10 165 511 1234.5 113 1 1`，两者一致。无 C 编译器时该测试显式跳过并打印原因。

## 7. 已知限制

- `char8_t` 尚未成为独立类型身份：`u8'c'` 建模为 `unsigned char`，赋值兼容
  诊断按 `unsigned char` 处理。clang 的 `_Generic(u8'a', char8_t: ...)` 需要
  `<uchar.h>` 的 typedef，本仓库尚未引入该区分。
- `u8` 常量按字节计数判断“一个字符”，因此非 ASCII 的 `u8'é'`（UTF-8 两字节）
  被拒绝；`\xE9`/`\351` 转义形式正常。
- 预处理 `#if` 的二进制常量与分隔符接受与 `-std` 无关：`Preprocessor` 没有
  dialect 参数，`1'000 == 1000` 在所有方言下求值为真。clang C17 会对
  `1'000` 报 invalid pp-token；本偏差记录在能力矩阵，后续把 dialect 接入预处理
  时再对齐。
- 分隔符只做“位置合法性”检查，不校验同一数字序列内部进制一致性之外的
  clang 细节（如 `0x1'g` 的报错分类）；统一落到 `invalid numeric literal`。
- 无后缀整数常量的类型选择沿用既有规则（默认 `int`，后缀决定 `long`/
  `long long`/`unsigned`）；C23 6.4.4.2 的“按值选择首个可表示类型”对超大
  二进制常量（如 `0b1` 后接 40 个 `1`）未完整建模，与既有十进制路径一致。
- `u8`/`u8` 字符串字面量与 `u`/`U`/`L` 前缀不在本切片范围。

## 8. 回归基线（2026-11-13）

- `cargo test --workspace`：88 个 test target 全部 `ok`，0 failed。
- `./test_all.sh -j8`：873/888 passed，0 failed（10 canceled、5 expected-fail、
  34 ARC→MRC retry 与基线一致）。
- `./tests/multi_tu/run_multi_tu.sh`：19 passed，0 failed。
- 专项：`cargo test -p tuzo-lexer` 22 passed、`cargo test -p tuzo-preprocessor`
  35 passed、`cargo test -p tuzo-parser --test c23_lexical` 6 passed、
  `cargo test -p tuzoc --test c23_lexical` 4 passed。
