# C 标准判错对照矩阵（c_standard_diagnostics_plan Phase 1）

`tests/negative/c_std/` 是逐语料族的双侧对照 probe：`.c` 用真 clang 编译，
`.jeti` 用 jetic 编译，判罚（报/不报、severity、caret 位）逐条对齐。
无 main 的模块文件不会被 test_all 自动运行——它们是语料，不是可执行测试。

## cast_family（6.5.4 / 6.3.2.3，2026-10-18 测量）

| # | 语句 | clang（默认） | jetic checker | 一致 |
|---|------|--------------|---------------|------|
| ① | `(char *)x`（变量 int） | warn `-Wint-to-pointer-cast` | warn `cast to 'char *' from smaller integer type 'int'` | ✓ 同位同措辞 |
| ② | `(char *)123`（字面量） | silent（字面量特判） | silent（同规则） | ✓ |
| ③ | `(int)(void *)&x` | warn `-Wvoid-pointer-to-int-cast` | warn `cast to smaller integer type 'int' from 'void *'` | ✓ |
| ④ | `(int)&x` 直接 | warn `-Wpointer-to-int-cast` | warn `cast to smaller integer type 'int' from 'int *'` | ✓ |
| ⑤ | `(long)&x` 同宽 | silent | silent | ✓ |
| ⑥ | `(int (*)(int))f`（函数设计符） | silent | silent | ✓ |

测量命令（行为可能随 clang 版本漂移，重测请留档）：
- `/usr/bin/clang -x c -fsyntax-only tests/negative/c_std/cast_family.c`
- `./target/debug/jetic tests/negative/c_std/cast_family.jeti -rewrite-jeti -o /tmp/x.c`

同步测出的附加裁决（探针已跑，全_syntax_test.jeti 1.21/1.22 夹具）：
- `(long)` / `(unsigned)` / `(int)` 浮点截断、int↔int 收窄：双侧 silent
- `size_t` 与指针同宽：`(int)[arr indexOfObject:…]`（size_t → int）双侧 silent
- `&` 操作数的静态类型是 `T *`（checker 修复：此前把 `&x` 按 `int` 推导，
  造成 `(void *)&x` 的误报）
- async / eh 降级注入的 cast 保留 origin span（合成标记），checker 通过
  `__jeti_` 内部引用识别跳过，绝不把编译器自己的 codegen 误报给用户

## undecl_family（6.5.1，2026-10-18 测量）

| # | 语句 | clang（默认） | jetic checker | 一致 |
|---|------|--------------|---------------|------|
| ① | `x`（未声明变量，值位） | error `use of undeclared identifier 'x'`，caret 在名 | 同文同位 error | ✓ |
| ② | `ghost_fn(1)` | error `call to undeclared function 'ghost_fn'; ISO C99 and later do not support implicit function declarations` | 同文同位 error | ✓ |
| ③ | `known(2)`（本 TU 已定义） | silent | silent | ✓ |

实现要点：checker 的"已声明"判定走 binder 符号表。binder 曾把**任何提及**
的 `Ident` 自动注册为无类型 Variable（提及即注册），毒化 symtab 使检查恒静默；
已移除（真实声明仍经 bind_decl/params/协议成员登记）。头文件表面的豁免见
下"stdlib 豁免"。

## call_family（6.5.2.2，2026-10-18 测量）

| # | 语句 | clang（默认） | jetic checker | 一致 |
|---|------|--------------|---------------|------|
| ⑦ | `two_args(1)` | error `too few arguments to function call, expected 2, have 1`，caret 在 `)` | 同文同位 | ✓ |
| ⑧ | `one_arg(1, 2)`（单参） | error `too many arguments to function call, expected single argument 'a', have 2 arguments` | 同文；assign 值位 caret 差 1 列（span 把 `;` 计入） | ✓ 措辞/位 |
| ⑨ | `three(1,2,3,4)`（多参） | error `too many arguments to function call, expected 3, have 4` | 同文 | ✓ |
| ⑩ | `not_fn(1)`（int 变量调用） | error `called object type 'int' is not a function or function pointer`，caret 在 `(` | 同文同位 | ✓ |
| ⑪ | 正确 arity | silent | silent | ✓ |
| ⑫ | variadic 任意 argc | silent | silent（variadic 位跳过） | ✓ |
| ⑬ | block / fn-ptr 变量调用、typedef 别名（`IntFn f1; f1(9)`） | silent | silent（block_alias_names 登记 block 与 fn-ptr typedef） | ✓ |

测过的补裁决：`(void)` 参数列表按 0 参数计（clang 同）；跨 TU/文件内后置
声明经 collect_signatures 先行登记不误报。

## assign_family（6.5.16，2026-10-18 测量）

| # | 语句 | clang（默认） | jetic checker | 一致 |
|---|------|--------------|---------------|------|
| ① | `cp = &v`（`int *const cp`） | error `cannot assign to variable 'cp' with const-qualified type 'int *const'`，caret 在 `=` | 同文 error（caret 覆盖整句赋值节点） | ✓（措辞/行同） |
| ② | `p = c`（`int *` ← `char *`） | warn `incompatible pointer types assigning to 'int *' from 'char *'` | 同文 warning | ✓ |
| ③ | `v = p` | error `…pointer to integer conversion…; dereference with *` | 同文 | ✓ |
| ④ | `v = &v` | error `…; remove &` | 同文 | ✓ |
| ⑤ | `p = v` | error `…integer to pointer conversion…; take the address with &` | 同文 | ✓ |
| ⑥ | `s = v`（struct ← int） | error `assigning to 'struct S' from incompatible type 'int'` | 同文 | ✓ |
| ⑦ | `s = t`（struct ← 异名 struct） | error `…from incompatible type 'struct T'` | 同文 | ✓ |
| ⑧ | `p = 0` / `v = 2` / `void *` 双向 | silent | silent | ✓ |

ObjC 对象指针（`probe_objc.m` 测得，jeti 侧同规则）：
- 子类值 → 父类目标：silent（上转型）
- 父类值 → 子类目标 / 无关类：warn `incompatible pointer types assigning…`
- `id`/`instancetype`/`Class`/`SEL`/`NPObject *` 双向：silent
  （与 codegen `obj_wildcard_cast` 同一策略）

实现要点：目标类型**只信 scope frames 里的真实声明**（宽松回退把 `self`、
ivar 读都答成 `int`，曾把 `self = [super init]` 全线误报）；值侧 Binary/
Ternary/下标/成员读不判定（模型塌成 int，指针算术会误报）；`&x` 值经包装
成 `T *` 后可判定。

## switch_family（6.8.4.2，2026-10-18 测量）

| # | 语句 | clang（默认） | jetic checker | 一致 |
|---|------|--------------|---------------|------|
| ① | `switch (pv)`（指针主体） | error `statement requires expression of integer type ('int *' invalid)`，caret 在 `switch` | 同文同位 | ✓ |
| ② | `case 1:` 重复 | error `duplicate case value '1'`，caret 在重复值 | 同文同位 | ✓ |
| ③ | `case 1.5:` | error `integer constant expression must have integer type, not 'double'` | 同文 | ✓ |
| ④ | 第二个 `default:` | error `multiple default labels in one switch` | 同文 | ✓ |
| ⑤ | `default:` 之后的 `case` | silent | silent | ✓ |
| ⑥ | `switch (dir)`（enum 主体） | silent（穷尽性另行检查） | silent | ✓ |
| ⑦ | `case RED:`（enum 成员与字面量同值） | error `duplicate case value: '1' and 'RED' both equal '1'`，caret 在 RED | 同文同位（`enum_member_values` 折叠） | ✓ |

`switch (*p)`（`char *p`）：silent —— 解引用链经 `deref_subject_type` 折叠
（宽松 Unary 推导不解引用，曾误报指针主体）。

## stdlib 豁免（`#include`/`#import <C头>` passthrough 门）

`#include <x.h>` / `#import <x.h>` 由 preprocessor 收进 `pre.c_headers`，
pipeline 经 `Checker::feed_included_headers` 喂给 checker：
- **函数**表：逐头门定（`printf` 需 stdio.h 在场），C17 库条目手工策展，
  只作白名单门、不发明类型；
- **绑定**表（`errno`、`stdin`、`STDIN_FILENO`、`ECHO`、`INT_MAX`…）：
  传递性表面（termios.h 拉 unistd 的 FD 常数），门为"任一含绑定的已审计头
  在场即全表生效"——漏报是 passthrough 按设计工作，误报不可接受；
- 引号 `#include "x.h"` 在场时整个未声明函数检查关闭（不可审计的外部面）。

## 语法层：`to match this '('/'['/'{'` note（2026-10-18 落地）

mismatched closer 的 consume 失败现在附带 clang 同形 note，指在开括号上
（`advance()` 括号栈，与 `expr_paren_depth` 同一"speculative 不穿越括号"
不变式）；note 是 NOTE 级——不计错误、不锁 panic mode；去重全表扫描
（error-then-note 交替时 repeats_last 会漏，一个未闭合大括号只出一条）。
EOF 场景（文件尾未闭合 `}`）与 `a[1 = 2;` 场景双侧核对一致。

## unused_family（clang `-Wall` 族，2026-11-08 测量）

jetic 的 `-Wall` 是**自有旗标**（`crates/jetic/src/main.rs` → `Pipeline::wall`
→ `Checker::wall`），**不转发给 clang**：后端编译的是 jetic 生成的 C，其合成
局部已清洗，clang 永远给不出这一族。默认静默。

| # | 语句 | clang（`-Wall`） | jetic checker（`-Wall`） | 一致 |
|---|------|------------------|--------------------------|------|
| ① | `int x;`（从不出现） | warn `unused variable 'x'`，caret 覆盖名 | 同文同位 | ✓ |
| ② | `int y = 0; y = 1;`（写不读） | warn `variable 'y' set but not used` | 同文同位 | ✓ |
| ③ | `int z = 0;` 后 `z + 1;` | silent（读过） | silent | ✓ |
| ④ | `&z` 取址传入 | silent（读） | silent | ✓ |
| ⑤ | `for (int v in arr)` 不读 | warn `unused variable 'v'`（不是 set-but-not-used） | 同文（binding 标记） | ✓ |
| ⑥ | 宏实参里的局部 | silent（jetic 不展开宏体，但实参算读） | silent | ✓ |
| ⑦ | `a == b;`（丢弃位置裸相等比较） | warn `equality comparison result unused [-Wunused-comparison]`，caret `~~^~~~` 覆盖整条 | 同文 warning，span 覆盖整条（见缺口 3） | ✓ 措辞/行同 |
| ⑧ | `a < b;` | warn `relational comparison result unused` | 同文 | ✓ |
| ⑨ | `(a == b);` | warn `expression result unused [-Wunused-value]`（**另一族**） | silent（本族不接管） | ✓ |
| ⑩ | `c = a == b;` / `if (a == b)` / `while (a == b)` | silent（值被用） | silent | ✓ |
| ⑪ | `for (; ; a == b)`（丢弃的递增位） | warn 比较族 | 同文 | ✓ |
| ⑫ | `a == b, c = 1;`（逗号非末位） | warn 比较族 | 本族不接管（漏报，见缺口 4） | 漏报 |

语料：`unused_cmp_family.c` / `unused_cmp_family.jeti`；
`/tmp/unused_probe.jeti`（变量族）、`/tmp/unused_cmp_probe.c`（比较族）。

范围（刻意的豁免，均与 clang 行为一致或按"漏报可接受、误报不可"取舍）：
ivar / property / 方法、结构体字段、枚举成员、头文件 `#define`、**形参**
（clang 连 `-Wall` 都不报 `-Wunused-parameter`，需显式开启）。

## unused_typedef_static（6.9 / 6.7.4 `-Wunused-local-typedef`、`-Wunused-function`，2026-11-08 测量）

| # | 语句 | clang `-Wall` | jetic checker | 一致 |
|---|------|--------------|---------------|------|
| ① | `typedef int file_scope_t;`（文件作用域、未使用） | silent | silent | ✓ |
| ② | `static int never_called(...)`（定义、无调用） | warn `unused function 'never_called'`，caret 在名 | 同文同位 | ✓ |
| ③ | `static int proto_then_def(int);` + 定义 | warn 一次，位置在**定义** | 同文同位（登记升级到定义） | ✓ |
| ④ | `static inline int inline_unused(...)` | warn `unused function 'inline_unused'` | 同文同位 | ✓ |
| ⑤ | `int main(void) { int (*fp)(int) = via_ptr; ... fp(1) ... }` | silent（函数指针读数） | silent（`FuncCall` 的裸名按读取计入） | ✓ |
| ⑥ | 块内 `typedef int inner_t;` 未使用 | warn `unused typedef 'inner_t'`，caret 单 `^` 在别名 | 同文同位 | ✓ |
| ⑦ | 块外（函数体顶层）`typedef int local_t;`、`typedef unsigned long pt_t;` | 同 ⑥ | 同 ⑥ | ✓ |
| ⑧ | `typedef struct Pair { ... } pair_t;`（聚合别名、未使用） | 同 ⑥，caret 在 `pair_t` | 同 ⑥ | ✓ |
| ⑨ | `typedef long sz_t;` 经 `sizeof(sz_t)` 使用 | silent | silent（`Sizeof`/`Alignof` 的类型拼写计入使用） | ✓ |
| ⑩ | `typedef short cast_t;` 经强转 `(short)(cast_t)1` 使用 | silent | silent（类型拼写走类型位置判定） | ✓ |
| ⑪ | 定义内被宏调用（`#include "mac.h"` 里的 `#define CALL_IT(n) ...`） | 由宏展开决定，不能静态判定 | 整个单元抑制（出现未知被调用者即不出该族） | 漏报（按设计） |

测量命令（clang 版本漂移请重测留档）：
- `clang -Wall -fsyntax-only tests/negative/c_std/unused_typedef_static.c`
- `./target/debug/jetic -Wall tests/negative/c_std/unused_typedef_static.jeti -rewrite-jeti -o /tmp/x.c`

已冻结的细节：
- 措辞与 clang 一致（`unused typedef 'x'` / `unused function 'x'`），jetic 侧不追加
  `[-W...]` 标签（本族其它行同样不追加）。
- caret 只是一个 `^`，但**必须**落在别名/函数名上，不能退化成整条声明起点。
  别名位置由 parser 在 typedef 构造点记录 `alias_span`（`SourceSpan`），
  elaborator 原样带到 AST，checker 只经 `SourceSpan` 取值，不自造位置。
- `static` 函数"未使用"判定在**所有函数体走完**后才下定论；登记以定义为优先、
  同名去重（原型 + 定义报定义处，仅原型报声明处）。
- `static inline` 曾因 parser 把 `static inline int f(...)` 拆成 `static` /
  `inline` / `int f(...)` 三段而丢失 `static` 标志（整族漏报）。修复点在
  `parse_decl_qualifiers`：`inline` 必须被限定符循环吸收，不能留在原地。
- 顺序差异：clang 按源码序输出，jetic 按诊断产生顺序（typedef 在块结束时判定、
  函数在全部走完后判定），所以同一文件里两族的相对顺序可能不同；单族内部保序。

## 已知缺口（余量，按计划推进）

1. 赋值值位调用的 caret 差 1 列（span 把 `;` 计入）。
2. 点位级 const 差异（`char *p = constCharPtr`）clang 有
   `-Wdiscarded-qualifiers` 族——未测量，未实现；顶层 const 读取
   （`int *q = constPtr`）按 C 静默，已对齐。

已修复的原缺口（2026-10-18）：
- `int *const cp` / `int const w` declarator：解析器曾把 declarator 位
  `const` 误读为变量名（上下文关键字表含 Const）导致声明整体丢失；
  star 后与前导位均消费 `const`/`volatile`（前导 const 走 decl 级标志，
  codegen convert_decl 折叠进类型串回显；star 后 const 落在指针层，
  type_str 按 `int * const` 回显）。checker scope 入口折叠 decl 级
  is_const。
- `case RED` 同值重复：`enum_member_values` 表（解析器本就为每个成员
  携带显式/隐增值）折叠枚举成员，clang 双拼写措辞原样复刻。
- 赋值值内嵌套调用：`check_call_family_deep` 深遍历 target/value 克隆
  子树（真实子树从不单独走 checker 主链，克隆树每节点恰好一次）。
