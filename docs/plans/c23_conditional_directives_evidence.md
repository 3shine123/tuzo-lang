# C23 `#elifdef` / `#elifndef` 切片证据记录（Phase 0/1）

> 对应契约：`docs/plans/c23_frontend_contract.md` §3.1（预处理）、§5 Phase 1、§6。
> 本文件冻结该切片的规范依据、dialect 决策、Clang 探针、实现边界与测试。
> 未在此列出的行为一律视为未验证。

## 1. 规范依据

基线：ISO/IEC 9899:2024（C23），6.10.1 Conditional inclusion。语法上
`#elifdef identifier` / `#elifndef identifier` 与 `#ifdef` / `#ifndef` 并列，
语义等价于 `#elif defined identifier` / `#elif !defined identifier`。

未验证项：本轮所用的 N3220 HTML 镜像只返回目录，PDF 镜像无法在本地提取文本，
因此**没有逐字引用 6.10.1 原文**；操作数必须是单个宏名、不得宏展开、跳过组
不处理，这些行为均由 Clang 21 黑盒探针确认（§3）。逐字条款待取得可检索文本后补。

## 2. Dialect 决策

- `#elifdef` / `#elifndef` 是 C23 指令，但 Clang 在 C17/GNU17 下只发
  `-Wc23-extensions` 警告，`-pedantic-errors` 才升级为错误。
- tuzoc 的预处理器没有警告通道（`Preprocessor::process` 只返回 `Result<_, String>`），
  若在 C17 下硬报错，会与 Clang 的默认行为相悖，并可能拒绝依赖该写法的系统头。
- 决策：**所有 dialect 都接受**，与当前工作树的既有行为一致（D3 默认不变）。
  该偏差记录在能力矩阵；将来加入警告通道时，可在此处改为 C17 警告。

## 3. Clang 21 探针（arm64-apple-darwin27.2.0）

| 输入 | `-std=c17` | `-std=c23` |
|---|---|---|
| `#ifdef A … #elifdef B … #endif` | 警告 `use of a '#elifdef' directive is a C23 extension [-Wc23-extensions]`；`-pedantic-errors` 下为错误 | 通过 |
| `#define B` + `#elifdef B` | — | 选中该分支（操作数不宏展开，测的是宏名本身） |
| `#if 0 / #elifdef 1 / #endif` | — | 错误 `macro name must be an identifier` |
| `#if 0 / #elifdef / #endif` | — | 错误 `macro name missing` |
| `#if 0 / #else / #elifndef B / #endif` | — | 错误 `#elifndef after #else` |
| 无匹配 `#if` 的 `#elifdef X` | — | 错误 `#elifdef without #if` |
| `#if 1 / #elifdef 1 / #endif` | — | **不诊断**（已选中分支后的组整段跳过） |
| `#if 0 / #ifdef 1 / #endif / #endif` | — | **不诊断**（父组跳过，嵌套指令不处理） |
| `#if 0 / #elif 1 + / #endif` | — | 错误 `expected value in expression`（当前组会被求值） |
| `#elifdefX B` | — | 警告 `invalid preprocessing directive, did you mean '#elifdef'?`（按未知指令处理） |
| `#ifdef X Y` | — | 警告 `extra tokens at end of #ifdef directive`（不是错误） |

结论：操作数校验只在指令**真正被处理**时发生——新开条件（`#ifdef` 系）要求父组
活跃；`#elif` 系要求父组活跃且尚未有分支命中。tuzoc 按同一规则实现。

## 4. 实现

- `crates/preprocessor/src/preprocessor.rs`
  - `split_directive`：按完整标识符切分指令名，`#iffy`、`#elifdefX`、`#ifdefX`
    不再被当成 `#if` / `#elifdef` / `#ifdef` 的前缀匹配（此前 `#elifdefB` 会在 `B`
    已定义时误选分支）。
  - `macro_name_operand` / `macro_name_operand_at`：操作数缺失 → `macro name missing`；
    首字符不是标识符起始 → `macro name must be an identifier`；尾随 token 按
    Clang 的警告级处理，忽略。
  - `#ifdef` / `#ifndef` / `#if` 以当前全部外层组（`active`）判定是否处理；
    `#elifdef` / `#elifndef` 复用 `#elif` 的条件栈、`#else` 顺序检查与
    `poison_top_guard` 语义，操作数在 `parent_active && !any_met` 时才求值。
- `crates/preprocessor/src/c_headers.rs`（C 头文件自解析路径）使用同一
  `macro_name_operand`，诊断措辞与 `.tuzo` 路径一致；两条路径共享已有测试 fixture。
- 源位置：错误串沿用预处理器既有 `file:line: message` 投影，不另造行列模型。

## 5. C99 输出 / 拒绝策略

条件指令不进入生成 C：`#if/#elifdef/...` 在 tuzoc 内求值，只把选中的分支内容
交给后续阶段。因此没有 passthrough，也没有伪降级；未知指令（如 `#elifdefX`）
在活跃区域按既有规则转交 C 编译器，由它给出最终诊断。

## 6. 测试

- `crates/preprocessor/src/c_headers.rs`
  - `c23_conditional_branches_match_in_headers_and_tuzo_source`（既有：分支选择、
    头文件与 `.tuzo` 两条路径、stray/after-`#else` 拒绝）
  - `c23_conditional_operands_are_diagnosed_like_clang`（新增：缺失/非标识符；
    跳过组与已命中分支不诊断）
  - `conditional_directive_names_are_whole_identifiers`（新增：`#elifdefB` 不选中
    分支、`#ifdefX` 不建立条件帧）
- `cargo test -p tuzo-preprocessor`：34 passed。

## 7. 已知限制

- 没有 clang 的 `-Wunknown-directives` / `-Wextra-tokens` 警告：跳过组里的未知
  指令被丢弃，尾随 token 被忽略。
- 诊断只有 `file:line`，没有 clang 的 caret 列；源位置投影仍走既有的
  `SourceMap` 模型，没有新增行列机制。
- 该切片只覆盖条件包含；`#embed` 按契约仍暂缓。
