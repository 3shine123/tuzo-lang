# golden/41 — `switch` 模式匹配（M1）

## 语法

```objc
switch (subject) {
    case NPString *s:      // 类型绑定 → isKindOfClass:
        ...                //   体内 `s` 已是 (NPString *)subject
    case > 100:            // 悬空比较 → `subject > 100`
    case > 0 && < 100:     // 区间
    case @"literal":       // 对象字面量 → isEqual:（值语义）
    case @42:              // 装箱字面量 → isEqual:
    case T *x when x.count > 3:   // when guard（上下文关键词）
        ...
    default:
        ...
}
```

## 落地方式

parser 识别 `case` 标签形态 → 含任一模式臂时整个 switch 降级为
`SwitchPat`（平面臂表）→ `crates/pattern`（pipeline Step 3.95）在 checker
之前改写成 `goto`/`if` 状态机 + C 标签。**codegen 零改动**。

```
{ NPObject *__tuzo_sw = (NPObject *)subject;      /* 对象 subject */
  __auto_type __tuzo_sw = subject;                /* 标量 subject */
  if (<arm0 test>) goto __tuzo_case_0_1;
  ...
  __tuzo_case_0_1: { ... } goto __tuzo_sw1_end;
  __tuzo_case_0_d: { ... }
  __tuzo_sw1_end: ; }
```

- **每个降级 switch 有独立标签命名空间**（`__tuzo_sw{id}_*`）——C 标签是
  函数作用域的，嵌套模式 switch 否则会发重复标签名（硬 C 错误）。
- **subject 只求值一次**；`break` 作用域感知改写为 `goto __tuzo_sw{id}_end`，
  arm 体内的嵌套循环/内层 switch 的 `break` 不受影响。
- **fallthrough 保持 C 语义**：臂体末尾不追加隐式跳转，无 `break` 即落入下
  一臂（用例 7 验证 `t7=11`）。
- **对象 subject 声明为 `NPObject *`**（不是 `__auto_type`）：本 pass 跑在
  checker 之前，静态类型未知，`__auto_type` 会继承指针类型并被 checker
  判为"对象初始化标量"。标量 subject 保持 `__auto_type`（eh pass 先例）。

## 模式分类判据（parser `parse_case_pattern`）

| 形态 | 判据 | 降级测试 |
|------|------|----------|
| `T *name`（T 为已注册类型名） | 源切片扫描：标识符 `*` 标识符（+ 可选 `when` guard）→ `:` | `tuzo_isKindOfClass(...)` + 臂内 `(T *)subject` 别名声明 |
| `>` / `<` / `>=` / `<=` 开头 | 悬空比较 → 表达式树里替换 subject | `subject OP <expr>` |
| `@"..."` / `@N` / `@YES` / `@'c'` / `@(expr)` | `is_object_literal`（与 `crates/pattern` 的 `is_object_literal_expr` **必须一致**） | `[subject isEqual:<lit>]` |
| `when <expr>` | 上下文关键词（lexer 不硬编码） | 追加 `&& <expr>` |
| 其他 | 普通 C 常量 | `subject == <const>` |

## M1 限制（如实记录）

- **非恒定标签被拦截**：`case [obj msg]:` / `case f():` / `case a = b:` 报
  `case label is not a constant expression`（负例
  `tests/negative/switch_case_msg_send.tuzo`）。此前会原样透传进生成的 C，
  报错指向生成代码、无法对应源码。
- **嵌套模式**未做跨层 case 作用域（内层 switch 的 `case` 归内层）——C 与
  Tuzo 语义一致，未验证。

## M2（已落地）：常量臂与模式臂混用

普通常量臂与模式臂**可以共存于同一个 switch**，常量臂降级为
`subject == <const>`，按源码顺序参与派发（首个命中者胜出）。堵住的只是
「常量臂会把 subject 当指针比较」的退化组合：

| 组合 | 结果 |
|------|------|
| 标量 subject：`case 1:` + `case > 10:` | 合法（用例 8/9，`t8=1`、`t9=10`） |
| `case 1:` + 对象字面量臂 / 类型绑定臂 | 报 `switch mixes a plain constant 'case' arm ... with a type-binding or object-literal arm`（负例 `tests/negative/switch_mixed_arms.tuzo`） |
| `case 1:` + 语法上确定为对象的 subject | 报 `switch subject is an object but a plain constant 'case' arm ...` |

**全常量 switch 仍然走普通 C 路径**（`has_pattern_arm` 判据），所以它的
fallthrough、`-Wswitch` 行为与 checker 的枚举穷尽性检查完全不受影响；
`case <enum const>:` 也照旧零回归。

裸标签紧跟模式臂（`case 7:` 下面直接 `case > 3:`）视为 **fallthrough**：
链尾的模式臂是下一个臂，不是常量臂的 body。

## M2 穷尽性（保守口径，已落地）

只在**同时满足**以下条件时报错：

1. subject 的静态类型是本 TU 可见的枚举（`enum Tag`、`typedef enum {...} Alias`，
   或经由 `enum_alias_tags` 解析的别名）；
2. 每个臂都是**已知枚举成员的普通常量臂**（`case RED:`）；
3. 没有 `default:`。

缺成员时报
`switch over enum '<T>' does not cover member(s): '<M>' — add the missing case(s) or a default arm`。

以下形态一律视为**不确定、不检查**（避免误报合法代码，方向与 checker 其余部分一致）：

- 类型绑定臂（`case T *x:`）、悬空比较臂（`case > 10:`）、对象字面量臂；
- 任一臂带 `when` guard；
- 非常量成员标签（整数字面量、宏、`A | B` 等表达式）；
- subject 不是可见枚举（标量、`id`、只在 `#include` 头里声明的枚举）。

落点说明：全常量 switch 不进入 `SwitchPat`，因此上述规则由 checker 的普通
`Switch` 路径执行（`check_switch_exhaustiveness`）。`SwitchPat` 在 checker
之前已被 pattern pass 降级，checker 里同口径的 `SwitchPat` 分支是防御性的：
若未来 pass 顺序变化，它仍会检查而不是静默跳过。

回归：

- 正例/不误报：`enum_exhaustiveness_test.tuzo`（完整覆盖、tag/typedef 两种拼写、
  `default:`、非成员常量、混入模式臂各一条）；
- 负例：`enum_missing_member-F.tuzo`（typedef 枚举缺 `TZ_BLUE`）；
- 单测：`crates/checker` 的 `switch_pat_enum_exhaustiveness_*` 覆盖
  `SwitchPat` 防御分支的报告与全部放行形态。

## 后续候补

- `case is` / `case as` 模式（as 需类型转换语义）。
- 或模式（`case NPString *s, NPNumber *n:`）。
- 完整穷尽性（对象类型族、绑定后的可达性分析）需要 checker 接管 `SwitchPat`
  或把 pattern 降级移到 checker 之后；当前保守口径刻意不做。
