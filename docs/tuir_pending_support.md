# TUIR 待支持清单

本清单面向默认 **TUIR → LLVM**。纯 C 按 ISO C 和 GNU / Clang 扩展区分；Tuzo 部分记录语言和运行时集成缺口。legacy 生成 C 与旧标量范围的 TUIR → C 均不作为 LLVM 的验收回退路径。

## legacy 生成 C 重编译（Darwin arm64）

以 `tests/standalone/snake_game.tuzo` 经 `tuzoc -rewrite-tuzo` 生成的 C 为复现输入，再用默认 TUIR → LLVM 编译。历史 `tests/reference_outputs/snake_game.c` 的 KVC wrapper 使用了未声明的 `id`。当前生成器使用运行时 ABI 类型 `tuzo_id_t` 和 `tuzo_SEL`，纯 C 仍可自行声明 `id` 和 `SEL`。

- [x] 外部 C 函数的 `_Bool` 参数和返回值，Darwin ABI 使用 `zeroext i1`。
- [x] 保留字段及间接调用的返回类型、支持静态回调表和显式函数指针转换。
- [x] LLVM 支持 GNU 语句表达式中的声明、表达式、嵌套复合语句、`if`/`else`、`while`、`do`、`for` 及其内部的 `break`/`continue`。默认优先级的 GNU `constructor` 属性可写在函数定义上，也可写在同一翻译单元中先于定义的函数声明上（TUIR 0.30）。构造器在 `main` 之前执行，同一函数只登记一次。
- [x] 新生成的 Snake C 通过 TUIR → LLVM 在 `-O0` 和 `-O2` 下编译运行。独立 `.c` 没有原 Tuzo 的 Foundation 导入信息，需显式链接静态库：

  ```sh
  target/debug/tuzoc -rewrite-tuzo tests/standalone/snake_game.tuzo -o /tmp/snake-regenerated.c
  target/debug/tuzoc -O2 /tmp/snake-regenerated.c -ltuzofoundation -o /tmp/snake-regenerated
  printf q | /tmp/snake-regenerated
  ```

- [x] LLVM 支持 GNU `constructor` 和 `destructor` 的显式整数常量表达式优先级。macOS arm64 已验证启动和退出顺序、同优先级析构顺序及默认优先级；TUIR 0.31 保留优先级和析构记录。
- [x] LLVM 支持 GNU 语句表达式内的 `switch`，包括嵌套、贯穿和内部 `break`；禁止外层 `switch` 跳入表达式内的 `case` 或 `default`。
- [x] LLVM 支持 GNU 语句表达式内的标签、局部 `goto`、跳出表达式和函数 `return`，禁止从外部或兄弟表达式跳入。TUIR → C 适配器仍不支持 GNU 语句表达式。
- [x] macOS arm64 SDK fortified `memcpy` 使用 `__memcpy_chk` 检查目标容量。`__builtin_object_size` 支持固定数组、字符串、常量偏移和结构体成员的 whole-object/subobject 大小，未知指针使用对应模式的未知值，静态查询不求值其参数。`-O0`、`-O2` 对照 Clang 验证正常复制和越界终止。

## 2026-12-08 C23 专项审计（Darwin arm64）

首轮覆盖 120 个源文件、900 条观察；另做 26 个定向探针、208 条观察。观察数不是通过数。对照为 Homebrew Clang 23.1.5（`arm64-apple-darwin27.3.0`）和 GCC 16.2.0；Tuzo 测默认 LLVM 和 `-pipeline legacy`，未测 TUIR → C。此前 `./test_all.sh -j8` 为 278 通过、7 预期失败、0 意外失败，SDK 4/4；专项只重建了编译器，未重跑工作区或集成全量。结论仅覆盖实测输入和目标，不代表完整 ISO C23 合规。

将各探针分别保存为 `probe.c`；正向预期退出 0，分别用 `O=0` 和 `O=2`。刻意覆盖初始化的 Clang 探针附加 `-Wno-initializer-overrides`。负向用例检查编译是否拒绝，不把程序非零退出码当成诊断。

```sh
O=0
clang -std=c23 -pedantic-errors -O"$O" probe.c -o probe-clang && ./probe-clang
gcc-16 -std=c23 -pedantic-errors -O"$O" probe.c -o probe-gcc && ./probe-gcc
target/debug/tuzoc -std=c23 -O"$O" probe.c -o probe-llvm && ./probe-llvm
target/debug/tuzoc -pipeline legacy -std=c23 -O"$O" probe.c -o probe-legacy && ./probe-legacy
```

### 共享前端和预处理

| 待支持项 | 复现及边界 |
|---|---|
| 枚举初始化中的 `constexpr` | **默认 LLVM 已修复。** `constexpr unsigned n=13; enum {X=n+1,Y};` 得到 14、15。`-std=c23`、`-std=gnu23` 在 `-O0`、`-O2` 与 Clang 一致，覆盖文件和块作用域、后续成员引用、固定底层类型及越界诊断。`-std=c99`、`-std=c11`、`-std=c17` 不接受此 C23 用法，普通枚举仍通过。legacy 不在此次变更范围内。 |
| 编码字符串及标识符中的通用字符名 | 下方四个独立探针，两套参考通过，两条 Tuzo 路径拒绝。普通窄字符串 `"\u00e9"` 的字节检查和 `u8'a'` 的类型检查通过；`u8"a" "b"` 拼接失败。 |
| `_Generic` 与 VLA 操作数下标 | [原探针](#generic_vla_member_size) 两套参考通过，Tuzo 两条路径报 `expected ';' after return statement`。确认组合复现，尚未定位到具体语法产生式。 |
| `_Generic` 与 bit-precise 类型组合 | `int main(void){return _Generic(127wb,_BitInt(8):0,default:1);}`。两套参考通过，两条 Tuzo 路径报 `_Generic` 中缺逗号；尚未隔离是 `wb` 字面量还是关联中的 `_BitInt(8)` 类型语法。 |
| 带存储类的复合字面量 | [块内 `(static int){7}`](#compound_static) 和 `static_assert((constexpr int){4}==4); int main(void){return 0;}`：GCC 通过，实测 Clang 和两条 Tuzo 路径均拒绝。WG14 N3220 §6.5.3.6 将这两种存储类纳入复合字面量语义。 |
| `#line` 文件名及源码续行 | **默认 LLVM 已修复下方两个探针。** `__FILE__` 使用宏展开位置的文件名，支持 `#line`、文件名转义和头文件切换。普通源码续行按标记所在行展开 `__LINE__`。预处理指令操作数中的续行位置仍待覆盖。 |

```c
/* Each line below is a separate translation unit. */
int main(void){const unsigned char *p=u8"\u00e9";return p[0]!=195||p[1]!=169;}
int main(void){return u"\U0001F600"[0]!=0xd83d||u"\U0001F600"[1]!=0xde00;}
int main(void){return U"\U0001F600"[0]!=0x1f600;}
int main(void){int \u03b1=3;return \u03b1!=3;}
```

```c
#line 300 "virtual.c"
int main(void){return __FILE__[0]!='v';}
```

```c
#line 100
int main(void){return \
 __LINE__ != 101;}
```

### 默认 LLVM 独有缺口

除注明的 GCC 链接失败外，下列正向探针在两套参考及 legacy 均通过。

| 待支持项 | 复现及边界 |
|---|---|
| 文件作用域数组界限折叠 | **已修复。** `constexpr`、枚举常量和常量表达式均可用于文件作用域数组界限。Clang 与默认 LLVM 在 `-O0`、`-O2` 均通过，覆盖多维数组和由初始化器推断外层长度；非常量与零长度界限仍被拒绝。枚举初始化中引用 `constexpr` 是独立缺口。 |
| `nullptr` 作为可变实参 | **已修复。** 保留 `nullptr_t` 类型并复用 LLVM 指针 ABI。Darwin arm64 的 Clang/Tuzo 双向链接在 `-O0`、`-O2` 均通过，覆盖 `va_arg(ap, nullptr_t)`、`va_arg(ap, void *)` 和后续整数参数。 |
| `constexpr` 复数初始化 | **已支持实数常量初始化。** 覆盖文件作用域、复数数组和两种局部存储期，虚部初始化为零。`==`、`!=` 也已按实部和虚部分别比较。含复数字段的结构体和复数常量表达式求值仍待支持。 |
| `volatile` 位域 | **默认 LLVM 已支持符合 Darwin 存储单元约束的位域。** 专项回归覆盖嵌套聚合的花括号初始化、读写和复合赋值。不支持的布局及整聚合表达式复制仍会报错。 |
| 原子类型及操作覆盖 | **Darwin arm64 默认 LLVM 支持 SDK 标量原子的常量和运行时内存序。** 覆盖加载、存储、交换、fetch、强/弱 CAS 和 `volatile atomic_flag`。`consume` 降为 `acquire`；直接读写 `_Atomic` 对象仍用 `seq_cst`。`ATOMIC_FLAG_INIT` 的自动初始化保留 `volatile`，不施加原子内存序。`atomic_thread_fence` 和 `atomic_signal_fence` 支持常量及运行时内存序；后者只约束同一线程与信号处理程序。`atomic_is_lock_free` 支持已覆盖的标量原子类型。SDK 宏按 `sizeof` 规则处理参数，固定大小的对象指针表达式不求值。直接使用内建函数查询运行时大小时调用 Darwin 的 `__atomic_is_lock_free`。原子聚合和浮点类型仍待支持。 |
| `<stdckdint.h>` | **默认 LLVM 已接入。** Darwin arm64 SDK 的 `ckd_add`、`ckd_sub`、`ckd_mul` 可运行。在 `-O0`、`-O2` 与 Clang 对照验证了混合符号、窄目标类型、溢出后写回及单次求值。通用内建函数另支持 `bool` 目标并按一位结果写回。宏展开后的调用目前沿用通用内建函数的类型检查，C23 宏专属的类型诊断仍待支持。 |
| 块内独立标签声明 | **默认 LLVM 已支持独立的 `struct` / `union` 标签声明。** 回归覆盖前向声明后补全、嵌套遮蔽、文件作用域类型保持原有布局，以及同一作用域的标签种类冲突。此项不代表已覆盖所有内联标签定义或标签引用形式。 |
| `_BitInt` 后端宽度覆盖 | **默认 LLVM 已支持 Darwin arm64 的 1–128 位范围。** 128 位无符号算术与移位、signed 右移、函数参数/返回、结构体布局和 128 位对象初始化均与 Clang 在 `-O0`、`-O2` 对照通过。129 位仍按目标 `BITINT_MAXWIDTH=128` 拒绝。非 arm64 目标的宽 `_BitInt` 按 ABI 能力边界拒绝。 |
| 预定义标识符 | **默认 LLVM 已支持。** Darwin arm64 在 `-O0`、`-O2` 对照 Clang 验证了 `__func__` 下标访问、`sizeof __func__` 和 `sizeof __FILE__`。普通窄字符串字面量的 `sizeof` 回归也覆盖相邻拼接、空串和转义字节。 |

```c
#include <stdarg.h>
int f(int n,...){va_list a;va_start(a,n);void *p=va_arg(a,void *);va_end(a);return p!=0;}
int main(void){return f(0,nullptr);}
```

```c
/* Each main below belongs in a separate translation unit. */
struct S{int x;}; _Atomic(struct S) s;
int main(void){struct S x={3};s=x;x=s;return x.x!=3;}

#include <stdatomic.h>
static atomic_flag f=ATOMIC_FLAG_INIT;
int main(void){if(atomic_flag_test_and_set(&f))return 1;if(!atomic_flag_test_and_set(&f))return 2;atomic_flag_clear(&f);return atomic_flag_test_and_set(&f);}

_Atomic(float) x;
int main(void){x=1;x+=2;return x!=3;}
```

### 负向诊断、legacy 和环境边界

- **负向诊断**：首轮所选 15 个负向用例均未被默认 LLVM 接受；新增的空枚举探针曾被默认 LLVM 接受，现已在共享解析器修复。C17、C23 和 GNU23 的普通空枚举，以及 C23 和 GNU23 的固定底层类型空枚举，均在右花括号处报错。`int main(void){const int x=1;int *p=&x;return *p;}` 被两套严格参考拒绝，但两条 Tuzo 路径均完成构建；尚未确认是否已有非致命告警。对 `constexpr` 对象赋值则被两条路径拒绝。首轮至少一个 legacy 负向用例触发 CLI 选项冲突，不计为语义诊断通过。
- **legacy 独有**：`auto p=nullptr` 的 `_Generic` 类型检查返回 1；无固定形参的变参入口、`va_start(ap)`、`__STDC_VERSION__`、`__has_c_attribute(nodiscard)` 和一例 `#if` 续行中的 `__LINE__` 探针失败，默认 LLVM 均通过。
- **SDK 或目标限制**：两套参考都找不到 `<stdbit.h>`；`printf("%w16d", ...)` 四条路径均未达到预期运行结果，尚不能归因给编译器。Clang 和 Tuzo 此目标的 `_BitInt` 上限为 128 位，不把 129 位拒绝列为缺陷。十进制浮点 `_Decimal64 x=0.1dd;` 仅 GCC 通过，单列为未覆盖的可选能力。
- **尚不定性**：两套参考拒绝的 `constexpr` 指针／数组静态断言中，有些被 Tuzo 接受，需拆分核对约束。两套参考也拒绝了实测 `auto *p=...`、`_BitInt` 枚举底层类型及限定式／命名转义，不计为已证实的正向缺口。`auto` 多声明器仅 Clang 接受；历史 VLA 求值和位域布局也有参考差异。

### 已通过的旧缺口

基本 C23 `auto`、普通块内复合字面量及取址、文件作用域复合字面量取址、局部显式超对齐均已复测通过。字符串初始化后覆盖单个元素在文件作用域标签下通过。Darwin arm64 的 `long double _Complex` 已有混合 Clang/Tuzo 调用回归；不代表复数变参、其他目标 ABI 或本节的 `constexpr` 情形已覆盖。`#embed` 的 `limit(2)` 字节探针四条路径均通过。下方旧表保留历史记录，与本节冲突处以本节为准。

## 默认 LLVM 全量回归基线

独立 `TMPDIR` 下，`cargo test --workspace` 通过（TUIR CLI 163/163），默认 `./test_all.sh -j8` 为 **1221/1320 通过、92 失败、7 预期失败**，退出码 92。其中 `.tuzo` 用例 185/283 通过（91 失败、7 预期失败），示例 0/1，macOS SDK 验收 4/4。复跑方式：

```sh
cargo build
TMPDIR="$(mktemp -d "${TMPDIR:-/tmp}/tuzo-workspace.XXXXXXXX")" cargo test --workspace
TMPDIR="$(mktemp -d "${TMPDIR:-/tmp}/tuzo-integration.XXXXXXXX")" ./test_all.sh -j8
```

弱 `__block` 修复后再用两个独立 `TMPDIR` 复跑。`cargo test --workspace` 退出 0，共 1043 项通过，其中 TUIR CLI 171/171。`./test_all.sh -j8` 退出 83，其中 82 项编译失败（81 个用例、1 个示例），与上一轮 82 项失败清单逐项相同，另有 1 项来自脚本内置 `cargo test` 的 900 秒超时。7 项预期失败、26 项 ARC → MRC 重试通过、macOS SDK 4/4。

后续默认 LLVM 全量运行退出 76，汇总为 **203/286 通过、76 失败、7 预期失败**，其中 75 项具名编译失败，另 1 项为脚本内置 Rust 工作区测试的 900 秒超时。ARC → MRC 重试通过 27 项，macOS SDK 通过 4/4。按入口与前一次 78 项具名失败的运行比较，`arc_extreme_test`、`golden/22_c_superset/member_call_receiver`、`super_alloc_test` 已通过，无新增具名失败。

本轮修复前的独立 `TMPDIR` 基线为 **1327/1350 通过、16 失败、7 预期失败**。Rust 工作区 1065 项通过，multi-TU 19/19，强元数据 10/10，macOS SDK 4/4。16 个集成失败按入口去重后，纯 C 与扩展占 5 项（内联 `asm` 3 项、`_Pragma` 和 `_Complex` 各 1 项），Tuzo 侧占 11 项（Foundation 实现导入 10 项和语法汇测 1 项）。

默认 LLVM 上，语法汇测的嵌套 `typeof`、`respondsToSelector:` 变参调用和 `await` 接收者同名方法返回类型错误已逐项复测消失。该用例在 ARC 和 MRC 下仍停于 Tuzo 的 `@synchronized` 及 GNU 内联 `asm` 两处。

Tuzo 自包含模式已通过单类 `NPObject.tuzo` 探针。导入类的方法和元数据在当前 TU 发射，导入类使用弱符号，主文件实现仍使用强符号。`@implementation` 内的记录 typedef 和 C helper 已通过独立 Clang C17 与 Tuzo 对照。`NPJSONSerialization` 的 `for (;;)` 已消除虚构的退出边。`NPPredicate` 的 `sizeof(elems[0])` 用作整数除数时现在能找到局部数组类型，且固定大小的操作数不会求值。`NPDecimalNumber` 的结构体成员按值读取诊断也已消失。

随后一次全量运行记录 **1328/1345 通过、10 失败、7 预期失败**，含 35 次 ARC → MRC 重试通过，macOS SDK 4/4。这个运行横跨源码编辑，只用于定位失败。10 项中 1 项是当时的 Rust CLI 测试入口错误，修正后的定向测试已通过。其余 9 个入口如下，TOML Editor 按原始入口的 MRC 重跑归类。

| 首个有效诊断 | 入口 |
|---|---|
| GNU 内联汇编 | `asm_inline_test`、`golden/23_asm/asm_inline`、`golden/24_asm_fusion/asm_fusion` |
| `_Pragma` 函数作用域诊断 | `golden/38_macros/pragma_passthrough`。运算符是 ISO C，`pack` 和 `clang diagnostic` 的语义由实现定义。 |
| ISO C `_Complex` | `golden/39_complex/complex_test` |
| Tuzo `@synchronized` | `full_syntax_test`，后续还有 GNU 内联汇编。 |
| Foundation 自包含导入中的 GNU 原子内建 | `category_method_dispatch_test`、`golden/40_nparray_generic/nparray_generic_test`。修复 Scanner、Expression 和 Notification 的强字段写入后，两入口在 ARC 和 MRC 的首错均为 `NPLock.tuzo:15:12` 的 `__atomic_exchange_n`。 |
| Foundation `NPPredicate.tuzo:724` 的指针转换 | `TOMLEditor/toml_editor`。ARC 首先拒绝显式引用计数，MRC 首错出现在 `pred_re_group_end` 的指针结果赋值。 |

默认 LLVM 已支持 Block 与 `void *`、`const void *` 的双向转换，Clang C17 `-fblocks` 对照在 `-O0`、`-O2` 均通过。`NPTimer` 改为用 Block ABI 管理回调副本。自包含探针验证了创建函数退出后仍可读取捕获值，以及回调内 `invalidate`，ARC／MRC 和两档优化均通过。完整 Foundation 仍有 ARC 返回、强字段写入及其他指针转换等缺口。

2026-12-06 的独立临时目录复跑记录 **1329/1346 通过、10 失败、7 预期失败**，macOS SDK 4/4。10 项含 1 个 Rust CLI 文本回读失败和上表的 9 个集成入口。该结果来自本轮修复期间，作为定位记录。multi-TU 19/19，强元数据专项通过。

- **ISO C / macOS SDK**。默认 LLVM 已补齐头文件递归记录的类型身份。独立 `addrinfo.ai_next` 探针与 Clang C17 在 `-O0`、`-O2` 均通过。`sizeof(p->array)` 保留定长数组类型，且不会执行有副作用的接收者。工作区中的异步测试另暴露了递归记录的 TUIR 文本回读限制。
- **Tuzo / Foundation**。`NPSortDescriptor` 使用 `void *` 保存显式持有的 Block 副本。`NPTimer` 已验证重复定时器在回调内自取消后不会重新入队。两个 Foundation 自包含入口的当前 ARC 首错移到 `NPScanner` 的强字段写入。补全 C 标签后，两个 MRC 入口均越过 `timespec` 布局诊断。`NPNotificationCenter` 改用由 BlocksRuntime 持有的回调副本，默认 LLVM 的独立 MRC 探针在 `-O0`、`-O2` 均验证了注册函数返回后读取捕获值以及回调自注销。两个 MRC 原始入口的新首错均为 `NPLock.tuzo:15:12` 的 GNU `__atomic_exchange_n`，随后还有对象条件表达式等诊断。TOML Editor 的 MRC 首错仍是 `NPPredicate` 的指针转换。

随后一轮工作区测试共通过 1070 项（TUIR CLI 194/194），全量集成记录 **1339/1355 通过、9 失败、7 预期失败**，35 次 ARC → MRC 重试通过，示例 1/1，macOS SDK 4/4。集成运行横跨源码编辑，9 个入口与上表相同，当时 Scanner 的 ARC 首错为 `NPScanner.tuzo:11:29` 的强字段条件分支中的显式 `tuzo_retain`。修正 Scanner 后，独立生命周期探针在默认 LLVM 的 ARC／MRC 与 `-O0`／`-O2` 四种组合下通过，自赋值保留最后一个引用，置空和析构各释放一次。重建 Foundation 库后，声明式客户端验证了默认空白跳过和置空关闭跳过。两个自包含原始入口的 ARC 首错已移到 `NPExpression.tuzo:33:13` 的 `@noarc` 强字段赋值，MRC 首错仍为 `NPLock.tuzo:15:12` 的 GNU 原子内建。

GNU 标量原子内建、对象条件表达式的共同基类推导、Foundation 强字段及泛型数组工厂修正后，`category_method_dispatch_test` 和 `golden/40_nparray_generic/nparray_generic_test` 均在默认 LLVM 的 ARC／MRC 与 `-O0`／`-O2` 四种组合下编译、链接并运行通过。自包含模式由 `NPString` 实现提供字面量链接符号，同内容字面量的指针身份及长度通过验证。`NPKeyedUnarchiver` 在相同四种组合下均能在内部 autorelease pool 清空后读取归档值。

TOML Editor 的 MRC 原始入口在默认 LLVM 的 `-O0`、`-O2` 下已通过编译、链接、无输入退出和读写回环。checked EH 保留 C 指针返回值，`NPObject` 的分配方法实现与头文件统一为 `instancetype`。运行时类型检查之后，TOML 编辑器和 Foundation JSON 序列化使用具体接收者类型分派同名方法。真正的 `id` 接收者仍拒绝 ABI 不兼容的同名方法。`@synchronized` 已接入 TUIR 作用域清理，独立探针覆盖普通退出、`return`、`break`、`continue`、`goto` 和 checked EH 异常。`full_syntax_test` 现在首先停在 GNU 内联 `asm`。锁表达式中的可抛直接调用使用 TUIR 签名的返回类型建立 checked EH 临时变量，对象结果仍走 ARC 局部清理。专项回归在 ARC、MRC 和 `-O0`、`-O2` 下验证了成功及抛异常分支、每次只求值一次和退出后可重新加锁。LLVM IR 中的异常标志检查位于加锁调用之前。

另一轮独立全量回归记录 **1345/1358 通过、6 失败、7 预期失败**，36 次 ARC → MRC 重试通过，macOS SDK 4/4。首错是 4 个 GNU 内联汇编入口（含 `full_syntax_test`）、1 个 ISO C `_Complex` 入口和 1 个 pragma 入口。随后默认 LLVM 修复了文件作用域 `pack(1)` 及其 push/pop/reset 栈，并接受函数内的 `clang diagnostic push/pop`。`pragma_passthrough` 和独立布局探针在 Clang C17 与默认 LLVM 的 `-O0`、`-O2` 均通过，覆盖 `#pragma` 与 `_Pragma`、普通字段和已定义记录成员的偏移、对齐、读写及恢复默认布局。块作用域 `pack`、其他上限、命名栈、位域及带显式字段对齐的 `pack(1)` 记录仍缺支持。Clang 与 Tuzo 分别编译的两个 TU 在 `-O0`、`-O2` 均可双向传递记录指针并读写成员。按值探针在 Tuzo 调用侧被外部 C 声明的按值聚合限制拒绝，跨编译器按值 ABI 待验证。

修复后单独重跑集成、示例和 SDK 阶段，共 **273/285 通过、5 失败、7 预期失败**。pragma golden 通过，余下 4 个内联汇编入口和 1 个 `_Complex` 入口。独立 multi-TU 19/19，强元数据 10/10。

两个独立剩余探针均通过 Homebrew Clang 23.1.5 的 GNU17 `-O0`、`-O2`。内联汇编探针覆盖 `nop`、命名读写寄存器和 `asm goto`，Clang 分别生成带 `sideeffect` 的调用、约束 `=r,0` 与 `callbr`（标签约束 `!i`）。默认 LLVM 在 `nop` 报 C5 能力诊断。复数探针覆盖带虚数字面量的构造、按值调用与返回、加法和 `creal`/`cimag`。在 Darwin arm64，Clang 的 `double _Complex` 参数是 `[2 x double]`，返回值是 `{ double, double }`。默认 LLVM 在函数签名的 `_Complex` 报 C5 能力诊断。

默认 LLVM 已支持基本内联 `asm`、单个整数寄存器输出、`r` 输入、`cc`／`memory` clobber 和无输出的 `asm goto`。`asm_inline_test`、`golden/23_asm/asm_inline`、`asm_link_test`、`full_syntax_test`、`golden/24_asm_fusion/asm_fusion` 用默认 LLVM 在 `-O0` 和 `-O2` 均通过，带预期输出的用例已比对。CLI 的 `-asm` 可链接配套汇编文件；`run` 在源文件之后、程序实参之前接收该选项。GNU 扩展仍待支持文件作用域汇编、多输出、内存和通用约束、带输出的 `asm goto`，以及没有操作数或 clobber 的扩展模板。TUIR 0.26 的 `asm.goto` 已验证可导出、读回并稳定重印。Darwin arm64 的独立探针在 `-O0` 和 `-O2` 验证了普通返回和汇编跳转出作用域均释放 ARC 局部对象。默认 LLVM 的 `asm goto` 现在只执行目标边离开的 `@defer`，按后注册先执行，且保留注册位置的变量绑定；跳入尚未注册的 `@defer` 区域会诊断。默认 LLVM 的普通 `goto` 复用同一清理逻辑，已验证同区域不触发、跨多层按 LIFO 执行、保留注册位置的变量绑定、忽略源点之后的注册，以及拒绝跳过注册。legacy 生成 C 路径的普通 `goto` 和 `asm goto` 清理仍未处理。

默认 LLVM 的 `golden/39_complex/complex_test` 已在 `-O0`、`-O2` 通过。Darwin arm64 的 `float _Complex` 和 `double _Complex` 支持局部值、定参按值传递与返回，以及该回归所需的转换和算术。Clang 与 Tuzo 分别编译后双向调用通过，含复数乘法和除法。TUIR 0.27 的复数类型及分量地址可往返。修复后的独立 Rust 工作区 1076 项通过，默认 LLVM `./test_all.sh -j8` 共 1354/1361 通过、0 失败、7 预期失败，multi-TU 19/19，强元数据 10/10。`long double _Complex`、GNU 整数复数、复数变参 ABI、十六进制虚数字面量和 TUIR C 适配器仍待支持。

生成 C 的 EH 矩阵在 `scene_freestanding` 以 11 提前退出，花括号内的 `exit 11` 会结束整个脚本。独立复现中，`golden/25_freestanding/freestanding.tuzo:96` 的 legacy 分支把 `BareMetal__NPIoError *` 直接赋给 `tuzo_id_t`，Clang 拒绝。独立执行后续裸机用例还发现 `baremetal_test.tuzo:524` 的泛型类方法接收者被生成为 `NPObject *`，但函数声明要求 `NPClass *`，checked 和 legacy 均复现。

默认 LLVM 已支持 `<stddef.h>` 的 `offsetof`。Darwin arm64 的 C17 对照回归在 Clang 23.1.5 和 Tuzo 的 `-O0`、`-O2` 均通过，覆盖 typedef 同名成员、匿名 union、嵌套数组成员、静态断言、全局初始化及 `case`。Clang 扩展的运行时下标只求值一次，`sizeof` 内不求值；位域和不存在的成员均报错。枚举值和文件作用域数组界限未在本轮验证。

生成 C 的 SJLJ 专项中，`tuzoc -pipeline legacy run -eh legacy tests/eh_diff/04_rethrow.tuzo` 在本机 Clang 下编译失败。生成的 `__tuzo_exception_value = e` 把 `Err *` 赋给 `tuzo_id_t`（`NPObject *`），被 `-Wincompatible-pointer-types` 拒绝。

按测试入口去重，每项只计第一个有效诊断。79 项的 ARC / MRC 首错类别一致；另 13 项的 ARC 首错是显式 `retain` / `release`，改按 MRC 首错归类。7 项预期失败和 24 次成功的 ARC → MRC 重试均不计入 92 项。**首错类别不是根因，也不代表用例的后续诊断。**

| 首错归类 | 项数 |
|---|---:|
| 纯 C：ISO C | 4 |
| 纯 C：GNU / Clang 扩展，含 Blocks 集成用例 | 12 |
| Tuzo 语法与运行时 | 37 |
| 尚不能归因 | 39 |
| **合计** | **92** |

## 纯 C 语法

### ISO C（4 项）

| 首错 | 项数 | 入口或对照 |
|---|---:|---|
| `_Complex` 超出 C5 能力边界 | 1 | `complex_test`；[核心类型探针](#complex_core) |
| `_Generic` 控制表达式不受支持 | 1 | 基线中的 `generic_selection_test` 已通过。默认 LLVM 在 `-O0`、`-O2` 与 Clang C17 输出一致，覆盖 `double`、结构体、字符转换、字符串结果和未求值的直接调用。独立探针也验证了通过 typedef 保留多级指针所指类型的限定符。默认 LLVM 已通过数组、字符串字面量、直接函数名及函数指针的 Clang C17 对照。数组退化保留元素类型的限定符；带副作用的数组下标不会求值。默认 LLVM 已支持带副作用的选中关联表达式（不使用 checked EH，且不同时启用局部 ARC 和对象模型的翻译单元），在 `-O0`、`-O2` 与 Clang C17 对照验证了自增、复合赋值、逗号表达式和丢弃 `void` 调用结果。控制表达式、未选中分支和定长 `sizeof` 操作数均不执行。默认 LLVM 还在相同条件下保留选中关联表达式的左值，Clang C17 对照覆盖赋值、取地址、复合赋值、位域自增及结构体成员写入。ARC/EH 路径和生成 C 后端不在本次支持范围内。另见[数组](#generic_array_conversion)和[字符串](#generic_string_conversion)探针。 |
| `__LINE__` | 1 | `arc_extreme_test` 已在默认 LLVM 的 MRC 路径以 `-O0`、`-O2` 通过。独立 C17 探针覆盖直接使用、宏体、跨行宏实参与字符串化。预处理条件及 `#line` 调整后的推定行号仍待支持。 |
| 不完整的 `FooTag` | 1 | 基线中的 `c_struct_extreme_test`。默认 LLVM 已支持原用例的前置声明、自引用结构体指针、函数指针成员赋值和外部 C 函数的函数指针返回类型。原用例在 `-O0`、`-O2` 均输出 `c-struct matrix ok`。 回调签名引用所在结构体的 `member_call_receiver` 也在两个优化级别与 Clang C17 一致，均输出 `11 15 17`。独立探针另确认，若 `A` 按值嵌入 `B`，而 `B` 持有 `A *`，则仍可能触发 TUIR 类型表的成员顺序限制。 |

块作用域的枚举标签与枚举常量现可在默认 LLVM 路径使用。独立探针在 Clang C17 和 Tuzo 的 `-O0`、`-O2` 均通过，覆盖内层同名枚举、后续枚举常量引用和 `case` 中的块内常量。Clang `-O0` 发出 LLVM `switch`，Tuzo 导出的 IR 使用按值比较的分支链。

### GNU / Clang 扩展（12 项）

| 首错 | 项数 | 入口或对照 |
|---|---:|---|
| 内联汇编被 C5 能力边界拒绝 | 3 | [GNU 内联汇编探针](#gnu_asm) |
| `__block` 声明超出块支持范围 | 9 | 语法属于 Clang Blocks；[纯 C byref 探针](#clang_block_byref)与 Tuzo / ARC 集成用例要分别验证，前者不能替代后者的捕获及所有权验证 |

### `__block` 修复后专项复测（默认 LLVM）

历史基线保留不变。默认 LLVM 已支持普通自动算术标量的 byref 捕获；独立 Clang C17 对照在 `-O0` 和 `-O2` 下验证了跨 TU 复制、共享更新与退出声明作用域后继续调用。作用域边界探针在两个优化级别下也与 Clang 一致：经 `break`、`continue` 和 `goto` 离开作用域后仍可调用已复制的 Block；绕过初始化的 `goto`、`case` 和 `default` 均被拒绝。两端 LLVM IR 均发出带 byref 标志 `8` 的复制和释放调用。此次未改动生成 C 的管线，也不代表 Tuzo 对象或 `weak` 的 byref 所有权已通过验收。

定长数组 byref 是 Tuzo 扩展：Clang C Blocks 不允许直接捕获数组。默认 LLVM 目前只支持不带初始化器的一维定长普通算术数组，不含 VLA、多维数组和对象数组；生成 C 管线未跟进。专项回归在 `-O0` 和 `-O2` 验证了整数组 `sizeof` 和取址、下标或赋值右侧触发跨 TU 复制后的读写，以及退出声明作用域后继续调用和释放副本。

强 ARC 对象 `__block` 已在默认 LLVM 路径通过专项验收。首次复制捕获它的 Block 时，强引用从栈槽转移到堆槽；赋值先求右值，再沿 `forwarding` 找当前槽。Darwin arm64 上的跨 TU 回归在 `-O0` 和 `-O2` 验证了迁移时赋值、自赋值、离开作用域后继续读写、最后释放副本时析构，以及未复制时的栈槽析构。暂不支持在 ARC 的 `@noarc` 区域声明或写入强槽，以及强槽取址和算术修改。旧生成 C 路径未改动，也不会作为回退路径。

MRC 下的普通对象 `__block` 也已接通。Block 复制只迁移共享槽，不自动持有其中的对象；赋值和销毁槽也不会自动释放对象。Darwin arm64 跨 TU 回归在 `-O0` 和 `-O2` 验证了右值触发迁移、离开作用域后读取，以及显式 `release` 的析构顺序。

默认 LLVM 已支持 ARC 下普通自动 Tuzo 对象的 `__block __weak`：首次复制 Block 时将弱引用登记从栈槽迁到堆槽，读写沿 `forwarding` 找当前槽，槽本身不持有对象。Darwin arm64 跨 TU 专项在 `-O0` 和 `-O2` 验证了迁移、重赋值、析构后清零、目标仍存活时释放副本，以及未复制时的作用域清理。ARC 下，初始化和独立赋值支持由方法或带 retained 返回约定的函数产生的 `+1` 右值：先登记弱槽，再释放临时所有权，不依赖 autorelease pool。赋值结果直接作为受支持的借用调用实参时，临时所有权保留到调用返回；被调函数抛出时也会释放并清零。普通借用调用仅允许无返回值、数值、布尔值或不含指针的聚合结果；声明为返回 `+1` 的函数可将该结果交给下一层 ARC 上下文。其他使用弱赋值结果的上下文仍会被拒绝。对于右值不会触发 checked EH 的弱槽赋值，直接借用调用会先写入弱槽，再求值后续可能抛出的实参；若后续实参抛出，跳过外层调用，释放临时所有权并清零。在受支持的借用函数实参中，弱槽赋值右值支持可抛出的函数调用及其嵌套调用实参，也支持普通消息发送中可抛的调用实参，以及普通实例消息中可抛的调用接收者。每层调用在可抛操作数求值后检查异常，清理本次调用中已求值的 `+1` 临时，并跳过尚未求值的实参和调用。`nil` 接收者继续跳过消息实参。异常传播到赋值时，原弱槽及其登记仍然有效。正常返回时先写弱槽，再继续外层实参求值。右值为 `choose_callee(...)(...)` 形态的间接调用时，LLVM 先求值被调表达式一次，再检查异常。若取函数指针时抛出，则保留原弱引用登记，跳过间接调用及其全部实参，外层调用也会跳过余下实参并释放已求值的 `+1` 临时。取函数指针成功后按原顺序执行调用和弱槽赋值。外层借用调用也支持 `choose_outer(...)(..., slot = rhs, ...)` 形态。取得函数指针时抛出会跳过外层调用及其全部实参，原弱引用登记继续有效。取得函数指针后，若弱槽右值抛出，则释放此前已求值的 `+1` 实参并保留原弱槽。正常调用期间，弱槽赋值的 `+1` 临时保持存活，调用返回后释放。借用函数实参中的弱槽赋值现支持带可抛接收者或实参的 `init` 系列消息。实参抛出而消息尚未发送时，已取得的 `+1` 接收者会被释放。正常发送时，接收者所有权随初始化结果交给调用点。`?:` 只求值选中的分支，`&&` 和 `||` 根据左操作数决定是否求值右操作数；异常会停止后续求值，保留原弱槽。MRC 与 ARC `@noarc` 内也支持声明及写入弱槽，弱登记照常维护，所有权仍由调用方手动管理。上述语义已在 Darwin arm64 的 `-O0` 和 `-O2` 通过跨 TU 回归。取址、算术修改、普通弱局部变量和并发弱引用语义的限制不变。`-pipeline legacy` 的 Clang Blocks 路径也会迁移和注销弱登记。跨 TU 的 MRC 专项在 Darwin arm64 上覆盖了 `-O0` 和 `-O2`，包括右值触发迁移、堆槽重新赋值、目标析构清零及栈槽和堆槽的销毁。

独立弱槽赋值也保留 `init`、`?:`、`&&` 和 `||` 右值的 checked EH 求值顺序。`init` 方法体抛出时，LLVM 会释放本次调用持有的 `+1` 接收者并保留原弱槽。独立弱赋值及受支持的借用实参中，借用接收者的 `init` 可接收 `+1` 实参。调用成功时先持有返回对象，再释放临时实参，因此即使返回对象就是该实参，弱写入及外层借用调用期间它也保持存活。

| 原基线用例 | 修复后结果 |
|---|---|
| `block_mutation_test`、`static_category_association_test`、`static_category_sequencer_test` | 默认 ARC 编译并运行通过 |
| `using_blockchain_regression_test` | 源码显式管理引用计数，MRC 编译并运行通过 |
| `block_capture_scope_test` | 标量 byref 修复后，ARC / MRC 均在 `22:49` 报标量／指针转换不支持；补齐省略 Block 返回类型后，原用例在 ARC / MRC、`-O0` / `-O2` 四种组合下均输出 `total=7`、`base=15`、`scaled=42` |
| `golden/13_foundation/15_indexset/indexset.tuzo` | 补齐 `64:5` 的定长数组 byref 后，原用例在默认 LLVM 的 ARC / MRC、`-O0` / `-O2` 四种组合下均输出 `A1 ok` 至 `A7 ok`，未修改源码或预期输出 |
| `static_generics_template_test` | ARC 拒绝显式引用计数；MRC 在 `56:16` 报找不到 `-autorelease` |
| `static_weak_reference_mirror_test`、`static_weak_reference_test` | ARC 拒绝显式引用计数；MRC 编译通过但运行收到 `SIGSEGV`，尚未归因 |

legacy 生成 C 的 ARC 路径仍有独立的强变量重赋值缺口。在同一个弱槽迁移探针中，`first = nil` 生成了 `first = NULL`，没有释放旧对象，导致析构计数断言返回 2。跨 TU 专项在 `-O0` 和 `-O2` 通过了 legacy ARC 和 MRC 的弱槽迁移、清零和注销。ARC 用例让强变量离开作用域，MRC 用例显式执行 `release`。

独立 `TMPDIR` 回归：Rust 工作区通过（TUIR CLI 164/164）；默认 LLVM 全量集成 1227/1321 通过、87 失败、7 预期失败，macOS SDK 验收 4/4，multi-TU 19/19。历史全量基线为 1221/1320 通过、92 失败、7 预期失败；总用例数不同，不能将全量净变化全部归因于 `__block`，本轮直接验证的改善以表中四项为准。

## Tuzo 语法与运行时（37 项）

| 首错 | 项数 | 入口或范围 |
|---|---:|---|
| 内联 `@implementation` 不属于当前 TU 的 owner 集合 | 11 | 区分内联实现与声明式 Foundation 导入 |
| 找不到可见的类方法 | 6 | 类方法查找 |
| 类消息接收者不是已知类 | 4 | 类接收者解析 |
| `@implementation` 内声明被统一报为 ivar | 4 | 历史分组。已确认 JSON Editor 的 `s_sharedNull` 是静态变量，TOML Editor 的 `parse_string` 是 C helper。 |
| 找不到可见的实例方法 | 4 | 实例方法查找 |
| 抛异常的方法要求同步 checked EH | 2 | 方法与 EH 的组合限制 |
| Block 数组实例字段 | 1 | `event_emitter_tool` 的 `_listeners` 是定长 Block 指针数组。放开类型限制后，实例大小计算、`NULL` 转换、非局部 Block 赋值仍失败。需要先定义字段持有与释放规则，防止保存栈 Block 后跨创建帧调用。 |
| `NPBigInteger` 公共 ivar | 1 | 历史失败。Foundation 声明客户端现按头文件构建实例字段布局。最小探针与 `big_integer` golden 在默认 LLVM 的 ARC／MRC 和 `-O0`／`-O2` 四种组合均通过，golden 输出逐字一致。 |
| 泛型父类缺失 | 1 | `bounds_subclass` |
| Foundation 根类 | 1 | 历史失败。`no_throw_plain` 不导入 Foundation，现可使用隐式根类，并在自定义 `+alloc` 中调用 `tuzo_alloc(self)`。默认 LLVM 的 ARC／MRC 和 `-O0`／`-O2` 四种组合均通过。跨 TU 探针通过 Clang 编译的 C 桥接读取 `isa->superclass`，在有无 Foundation、两种输入顺序和两档优化下均确认根元数据地址与类名。链接 Foundation 时，ARC／MRC 两种模式也确认强 owner 提供的 vtable 和 dealloc 生效。 |
| 字面量 `nil` 消息 | 1 | `nil_messaging_test` 已通过。默认 LLVM 跳过实参求值，并按返回类型产生标量或聚合零值。独立探针还覆盖丢弃结果及带副作用的实参。 |
| 类方法中的 `super` | 1 | `super_alloc_test` 已在默认 LLVM 的 `-O0`、`-O2` 通过。查找从词法父类开始，调用仍传入原类接收者。测试经父类类型的指针调用覆盖方法，确认 `[super alloc]` 创建的是子类实例。类方法里的 `[self selector]` 仍按静态类解析，单独的覆盖方法探针可复现此限制。 |

默认 LLVM 已接通 `[ClassName class]`、类方法中的 `[self class]`、实例 `class` 及带 `@selector(...)` 字面量的 `respondsToSelector:`。实例查询先求值接收者一次，非空时才读 `isa` 或实例 vtable 槽；未知 selector 返回假。独立探针及 `foundation_dispatch_test` 在 `-O0`、`-O2` 均通过。裸容器方法的 `T` 形参和返回值按对象指针降低，嵌套消息可从方法声明恢复擦除后的返回类型。赋值检查保留已检查的右操作数，因此赋值右侧也能按 `id` 接收者派发。保留检查后的左操作数曾使生成 C 的 Foundation 构建为结构体赋值插入错误的指针转换，补丁已收窄到右操作数。`json.tuzo`、`sort_descriptor.tuzo` 和裸数组取值探针在 `-O0`、`-O2` 下均通过。

默认 LLVM 通过现有全局存储路径支持 `@implementation` 中的标量静态变量和 MRC 对象指针。普通和命名空间内的计数器均在 `-O0`、`-O2` 输出 `42 43`，MRC 单例在两种优化级别均返回同一个非空对象。ARC 静态对象所有权和弱静态对象仍待支持。实现体内的 C helper 已接入 LLVM 的翻译单元函数处理。独立探针在 `-O0`、`-O2` 通过，LLVM IR 显示 `static` helper 使用 `internal` 链接。JSON Editor 的 `JSON::Null` 和 TOML Editor 的 `TOML::Parser` 在 MRC 下均已越过原先的首错，仍受 Foundation 内联实现的 owner 限制。

静态变量修复前的一轮全量集成共 216/286 通过、63 失败、7 预期失败，SDK 4/4。与同样包含 286 项的前一轮逐用例对比，编译失败从 75 项降到 61 项，无新增编译失败。原编译失败中 13 项通过，`golden/13_foundation/26_expression/expression.tuzo` 改为运行失败。总失败数还包括内嵌 Cargo 阶段的超时。

默认 LLVM 已填充 `NPClass.kvc_entries`。`NPExpression` 的最小复现经返回 `int` 的 `age` getter 读到 30，原 expression golden 在 `-O0` 和 `-O2` 下均与预期输出一致，覆盖 ARC 和 MRC。可见 `NPPredicate` 声明时，LLVM 为当前 TU 已发射的同步、非可抛、定参零实参实例 getter 生成回调。运行时沿父类链查找，对象直接返回，支持的标量由 `NPNumber` 装箱。声明缺少实现以及返回原生指针的 getter 不入表。`predicate_filter_test` 仍在 `@[...]` 数组字面量处报告表达式超出 TUIR 支持范围。

默认 LLVM 已为定义类的 TU 生成实例字段初值回调。Hosted 运行时从父类到子类执行回调，中间类即使没有初值也会继续沿继承链查找。独立的标量初值探针与 `autotype` golden 在 `-O0` 和 `-O2` 均通过，后者的标准输出与预期逐字一致。独立探针在 legacy 生成 C 的两档优化下也通过。

legacy 生成 C 的独立探针确认了以下 Tuzo 语义缺陷：对可能为空的实例发送 `class` 会直接解引用 `isa`；未知 selector 的 `respondsToSelector:` 生成常量 `0`，丢失接收者表达式的副作用；`return (a == b) ? 0 : 1;` 在 `a` 和 `b` 是同类型结构体时保留了原始 C 比较，Clang 拒绝编译。同一带括号探针在默认 LLVM 下退出 0。

默认 LLVM 的 Foundation 内联导入可用两行复现：`#import <Foundation/Foundation.tuzo>` 和 `int main(void) { return 0; }`。首错来自 `NPObject.tuzo` 的 `@implementation tuzo_root`。将同一探针的导入改为 `Foundation.htu` 后，默认 LLVM 编译和运行均通过。较新的 82 项失败基线中，有 11 项以此为首个有效诊断。归属收集器仅将主文件中的实现标为 owner，LLVM 当前拒绝由导入带入的实现。修复内联模式需要保留这些实现的弱链接语义，同时处理内联库中已经出现的实现内 ivar 和 `id` 类型诊断。

普通类也可独立复现。以 `Foundation.htu` 提供运行时声明，在 `probe.tuzo` 定义 `ImportProbe : NPObject`，公开实例方法 `answer` 在实现中调用仅在实现中声明的 `hidden`，后者返回 42。让 `main.tuzo` 与 `peer.tuzo` 都导入 `probe.tuzo`，并让 `peer.tuzo` 定义 `ImportProbe` 的子类，新增私有实例方法 `aaa`，再创建子类实例并调用 `answer`。实验中，直接允许内联实现并复用现有弱元数据发射后，两种输入顺序均能链接，但 `main.tuzo peer.tuzo` 退出 1，输入反序退出 0。弱方法可能从一个 TU 合并进另一个 TU，却继续使用原 TU 的私有槽索引，而继承它的表位于另一 TU。已撤回实验改动。后续验收需在两种链接顺序下得到 42，并核对主文件 owner 的强定义仍然胜出。

链接行为对照使用 LLVM/Clang `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/CodeGen/CodeGenModule.cpp` 中 `CodeGenModule::getLLVMLinkageForDeclarator`，其 `WeakAttr` 分支选择 `WeakAnyLinkage`。独立的 C17 探针在 Clang 23.1.5、`arm64-apple-darwin27.3.0` 的 `-O0` 和 `-O2` 均生成 `weak` 全局变量。两个弱定义合并，加入强定义后两个 TU 都读到强定义的值。这个探针只确认链接行为。参考源码适用的许可证副本为仓库根目录的 `LICENSE-CLANG`。实验没有复制、翻译或改编上游源码。

显式继承 `tuzo_root` 和省略父类的类现在都能在默认 LLVM 中使用 `+alloc`。继承链上找不到该方法时，编译器把原接收者的类元数据传给 `tuzo_alloc`，由运行时分配并执行字段初值。独立探针覆盖 ARC、MRC、`-O0`、`-O2`，同时验证显式的 `+alloc` 优先。原 `async_task_ownership_test` 和 MRC 下的 `implicit_root_class_test` 在两档优化下通过。legacy 的全局 selector 回退可以选择无关类的 `+alloc`，该行为仍在生成 C 路径中。

多维定长数组的 ivar 和 property 现在保留常量边界表达式。默认 LLVM 也支持按值存储带定长数组的原生结构体 ivar。类布局预登记类型 ID，TUIR 允许其引用稍后登记的原生结构体，并拒绝经按值字段绕回类布局的引用。`array_dims` 在默认 LLVM 和 legacy 的 `-O0`、`-O2` 均与 golden 输出逐字一致。`maze_race` 的默认 LLVM 无参数运行在两档优化下均通过。C 布局规则和独立 Clang 对照见 `PROVENANCE.md`。

MRC 弱引用崩溃源于三处存储缺口。前置 `__weak` 现进入 ivar 元数据，合成 setter 使用弱槽。普通弱局部变量会注册、重绑并在作用域退出时注销。按值 Block 捕获的栈字段与堆副本分别注册，栈字段在退出作用域时注销，堆字段由 Block dispose helper 注销。独立探针和两条 `static_weak_reference` 原用例在默认 LLVM 的 MRC `-O0`、`-O2` 均通过，ARC 探针也在两档通过。历史失败按 MRC 的 SIGSEGV 归类，ARC 的显式 retain/release 诊断仅触发重试。镜像用例的 `printf` 格式警告仍可独立复现。

最新已完成的集成日志中，Rust 1050/1050，`.tuzo` 用例 227/283 通过、49 失败、7 预期失败，SDK 4/4。全量合计 1278/1335 通过、50 失败、7 预期失败，30 项由 MRC 重试通过。该次集成运行中途观察到重建后的编译器，`array_dims`、`maze_race` 与两条弱引用用例均通过。Foundation 实例布局修复后，单独以集成 runner 重跑 283 个 `.tuzo` 测试：228 通过（含 30 个 MRC 重试）、48 编译失败、7 预期失败。逐入口对比，唯一的状态变化是 `big_integer` 从编译失败转为通过。此结果不含 Rust、examples 或 SDK 阶段；同一快照的 multi-TU 专项 19/19。隐式根类和运行时指针转换修复后，再次逐入口运行同一批 283 项，229 通过（含 30 项 MRC 重试）、47 编译失败、7 预期失败。`no_throw_plain` 是唯一状态变化的入口。对 ARC 显式引用计数诊断触发的重试，按 MRC 的编译或运行结果归类。导入实现、集合字面量和迭代、泛型、实现内 ivar、可抛 async、内联汇编和 `_Complex` 仍有失败。

默认 LLVM 现将无可见方法时的 MRC `-autorelease` 接到运行时池。独立探针在 `-O0` 和 `-O2` 验证了返回原对象、丢弃返回值仍入池、空接收者、有声明的覆盖方法优先，以及 checked EH 退出时排空池。legacy 生成 C 的独立探针可编译，但运行时没有在池退出时销毁对象，退出码为 1。

默认 LLVM 的 `async throws` 普通函数和实例方法可经 checked EH 在 `await` 调用侧捕获异常。`async_throws_await` 与 `spawn_test` 在 ARC/MRC、`-O0`/`-O2` 下输出均匹配 golden。前一个用例还覆盖将对象类型的 `await` 结果直接用作消息接收者。其中异常类 `NetErr` 现有显式实现，补上了 legacy 生成 C 的链接所需的类元数据符号。

ARC 顺序专项的 `06_throw_expr.tuzo:23` 在 MRC + `-eh legacy` 下同样复现异常指针转换遗漏。生成的 C 把 `NPString *` 直接赋给 `tuzo_id_t`，Clang 报 `-Wincompatible-pointer-types`。该用例的其余五种 ARC/MRC 与 EH 组合通过。

生成 C 的 EH 矩阵在 freestanding 行提前以 11 退出。单独重跑生成与 Clang 编译步骤确认两个缺陷。`freestanding.tuzo:96` 在 `-eh legacy` 生成未转换的 `__tuzo_exception_value = err`，Clang 拒绝将具体异常类指针赋给 `tuzo_id_t`。`baremetal_test.tuzo:524` 在默认、checked、legacy 三档均把特化类 `alloc` 的接收者作为 `NPObject *` 传给声明为 `NPClass *` 的参数。该用例在 legacy 档也复现了异常指针赋值错误。对照使用 Homebrew Clang 23.1.5、arm64 macOS，直接编译生成的 C；freestanding 的默认和显式 checked 在同条件下均可编译。

`namespace_qualified_type_test`、`static_generics_template_test` 与 `static_generics_zero_cost_test` 的 ARC 首诊断仍会触发 MRC 重试，三项均在 MRC 的两档优化下编译和运行成功。第三项在修复 `-autorelease` 后曾暴露 `@using Alias = Box<NPString*>*` 所指类型丢失，独立探针也复现了这个问题。泛型别名现在沿解析和绑定阶段保留目标类型结构，交由现有特化逻辑处理。用同一版编译器重新运行 283 个入口后，199 项直接通过，33 项经 MRC 重试通过，44 项编译失败，7 项预期失败，没有普通运行失败。逐入口对比，只有上述三项改变状态。multi-TU 专项 19/19 通过。JSON Editor 独立于这 283 项，它的 MRC 首错位于 `NPObject.tuzo`，是 `tuzo_root` 内联实现超出 owner 集合。最小探针确认数字装箱可运行，非空数组和字典字面量仍在表达式 lowering 阶段被拒绝。

LLVM 现在为只有 `@class` 声明的类保留命名空间限定的对象指针类型。独立探针和 `namespace_forward_class_test` 在 `-O0`、`-O2` 通过；调用方只见前向声明、实现方见完整类的跨 TU 参数与返回值探针也在两档通过。再次逐入口复跑 283 项，200 项直接通过，33 项经 MRC 重试通过，43 项编译失败，7 项预期失败。唯一状态变化是 `namespace_forward_class_test` 转为通过。

模式匹配 `switch` 的合成对象指针现保留所指类型，标量临时变量直接从单次求值的结果取得 TUIR 类型。嵌套 `switch` 的自增探针验证了每层只求值一次。两条 `switch_pat_test` 与 `enum_exhaustiveness_test` 均在默认 LLVM 的 `-O0`、`-O2` 运行成功，也通过了 legacy 管线对照。两条模式匹配用例的输出包含常量与模式混排、标签落入两项，已同步 golden 输出。

同一版编译器逐入口运行 283 项，203 项直接通过，33 项经 MRC 重试通过，40 项编译失败，7 项预期失败，没有普通运行失败。以上三条 `switch` 用例是唯一改变状态的入口。

命名空间中的 ivar 类型别名现在按限定名解析。独立标量探针在默认 LLVM 的 `-O0`、`-O2` 与 legacy 均通过。独立 Block 字段存储探针在 legacy 可运行，但默认 LLVM 的两档优化均拒绝 Block ivar 布局；原 `vfs_event_bus_test` 也到达同一诊断。Block 字段后续还需明确赋值、堆复制和析构的所有权语义。

legacy 生成 C 在原 `vfs_event_bus_test.tuzo:49` 独立复现另一项 Tuzo 类型降低缺陷：特化环形缓冲区的赋值把 checked EH 所生成的 `NPObject *` 临时值写入 `System__VFS__FileNode *` 元素，Clang 报 `-Wincompatible-pointer-types`。该缺陷与 LLVM 的 Block ivar 诊断无关，暂不修改生成 C。

泛型变量声明现在可用目标类型特化裸类名的 `alloc` 或 `new`，包括括号和 `init` 消息包装。独立探针和四条 `14_generics` golden 在默认 LLVM 的 `-O0`、`-O2` 均通过，现有 Rust CLI 专项也在两档验证了 `Box<int>` 与 `Box<double>` 的值和运行时类身份。重新逐入口跑完 283 项后，207 项直接通过，33 项经 MRC 重试通过，36 项编译失败，7 项预期失败。四条泛型 golden 是唯一改变状态的入口。

当前 36 项编译失败的首个有效诊断包括纯 C 或扩展 5 项（内联汇编 3、`_Complex` 1、`_Pragma` 1），Tuzo 导入实现 11 项、集合表达式 10 项、泛型裸类型或父类 2 项、实现内 ivar 2 项、Block ivar 2 项、可抛 async 2 项、协议方法解析 1 项。`full_syntax_test` 的首错仍是待缩减的类型诊断。独立的实现内标量 ivar 探针在默认 LLVM 的两档优化均报 O1 范围诊断。

Block 形参的协议限定现在参与 TUIR 消息派发，即使共享 checker 未给 Block 内普通赋值的接收者标注类型。原 `static_protocol_multi_dispatch_test` 的 MRC 重试在默认 LLVM `-O0`、`-O2` 均通过；同名局部变量遮蔽形参的独立探针也在两档通过。全量集成中 241/283 项通过（34 项经 MRC 重试）、35 项失败、7 项预期失败。Rust workspace 阶段另有 LSP 性能断言失败；隔离重测该断言时整条分析与索引路径耗时 2.06 秒并通过，尚不能据此判定全量负载下失效的原因。

JSON Editor 仍单独失败。原用例 MRC 首错是 Foundation 内联实现超出 owner 集合。临时副本仅将 Foundation 导入切到声明后，已越过擦除 `id` 的 `autorelease` 和普通指针相减两条诊断。MRC 的 `autorelease` 专项在 `-O0`、`-O2` 验证了空接收者、返回同一指针及池退出时析构。纯 C 指针相减专项与 Clang 对照，在两档优化下验证了负差、尾后指针、定长数组行及 `sizeof` / `_Generic` 的不求值语义。局部 `SEL` 数组初始化现在按完整选择子值存储，LLVM 和 legacy 专项均验证了推导长度、名称和哈希。Block 形参的源类型现在同时用于协议限定和普通 `id` 派发，MRC 专项在两档优化下覆盖了两种形参和同名局部变量遮蔽。临时副本的有效 MRC 诊断只剩 `isdigit`，另有字符解引用强转警告。仅导入 `<ctype.h>` 的探针已复现 `isdigit` 首错，头文件报告识别了 Darwin SDK 的外部链接内联定义，但将其标为不支持。Clang 23.1.5 在 C17、arm64 Darwin 的 `-O0` IR 中调用外部 `isdigit`，在 `-O2` 折叠该探针；在探针源文件中定义 `_DONT_USE_CTYPE_INLINE_` 后，默认 LLVM 通过 SDK 中的外部原型在两档均编译运行；同一宏只加到临时 JSON Editor 副本时，该副本在两档均能执行 `sel`、`quit` 并正常退出。字符强转警告可用 `(unsigned char)*p` 独立复现，Clang C17 无诊断。共享 checker 对一元解引用返回了操作数的指针类型，LLVM 实际执行的值与 Clang 一致。

`full_syntax_test` 的首个类型诊断已缩减到泛型类的 `initWith:` 返回裸本类指针。TUIR 特化现在将模板体内的本类类型引用替换成当前实例。最小对象参数复现和 `Box<int>` / `Box<double>` 的值及运行时类身份回归均在默认 LLVM `-O0`、`-O2` 通过。原用例仍失败，首诊断改为第 944 行的可抛 async 方法。独立探针中，即使方法体只有 `return value + 1`，声明与实现上的 `async` + `throws` 仍在默认 LLVM 两档优化下被拒绝；这与方法是否实际执行 `@throw` 无关。

### 默认 LLVM 基线（35 项普通用例失败）

协议派发修复后的独立 workspace 回归通过。全量集成的 Rust 阶段通过 1058/1058，普通 Tuzo 用例通过 241/283，另有 35 项编译失败、7 项预期失败。JSON Editor 单列为 0/1，SDK 验收为 4/4。按实际 MRC 重试结果记录首个有效诊断。

| 类别 | 首个有效诊断 | 项数 |
|---|---|---:|
| 纯 C 及编译器扩展 | 内联汇编、`_Complex`、`_Pragma` | 5 |
| Tuzo 语法与语义 | 导入的实现超出 owner 集合 | 11 |
| Tuzo 语法与语义 | 集合表达式或迭代 | 10 |
| Tuzo 语法与语义 | 泛型擦除或继承 | 2 |
| Tuzo 语法与语义 | 实现内 ivar | 2 |
| Tuzo 语法与语义 | Block ivar | 2 |
| Tuzo 语法与语义 | 可抛 async | 3 |

字符解引用修复随后通过默认 LLVM 专项。`(unsigned char)*p` 在 `-O0` 和 `-O2` 均编译运行成功，且 checker 不再报指针强转宽度警告。

C 头文件 inline 链接专项 3/3 通过。Darwin SDK 的 `isdigit` 无需定义 `_DONT_USE_CTYPE_INLINE_`，两档优化均可编译运行。独立 Clang C17 对照验证了 ISO 与 GNU inline 的外部定义规则、静态 inline 和跨对象文件链接，源码参考见 `PROVENANCE.md`。

JSON Editor 正式源码使用 `Foundation.htu`，默认 LLVM 的 MRC `-O0`、`-O2` 均通过 `sel` 和 `quit` 检查。生成 C 的独立对照仍有 Tuzo 类型降低缺陷。声明模式在 `json_editor.tuzo:122` 将 `NPObject *` 写入 `JSON__Null *`，在下一行又直接以 `NPObject *` 返回该子类指针，legacy EH 还在第 397 行漏掉异常指针转换。内联模式的首错位于 `NPString.tuzo:342`，生成的 `initWithString:` 函数指针将对象实参声明成 `const char *`。两种导入模式的 checked 和 legacy 产物均被 Clang C99 拒绝。EH 质量脚本的零 guard 检查通过，JSON Editor 对应的三档 Clang 编译列均为 `n/a`。

默认 LLVM 支持本翻译单元内类的 `@implementation` 实例字段块。标量专项在 `-O0` 和 `-O2` 验证了初值、写入和两个实例的独立存储，BFS 原用例也在两档通过。共享类须在接口中声明完整布局。独立双 TU 探针在两档都拒绝向共享类追加实现字段。`07_arc` 的 `_total` 已移到共享接口，multi-TU 专项 19/19 通过，布局签名校验继续生效。

命名空间方法内的显式泛型接收者现在能解析到全局模板并完成特化。`generic_ns_test` 在默认 LLVM 的 ARC 和 MRC `-O0`、`-O2` 均输出 `ns=ns`、`top=top`。ARC 在清理本地持有者前保留借用的消息结果，再于清理完成后自动释放。独立探针在两档验证了持有者先析构、返回对象在外层池退出时析构的顺序。另一个使用强字段和自定义 `dealloc` 的探针中，持有者析构后字段仍保留了对象。该析构路径需要独立验证和修复。

### LLVM 集合字面量

默认 LLVM 的 `@[...]` 和 `@{...}` 使用 Foundation 的类型化构造方法；数组按元素顺序，字典按键值对顺序求值。ARC 将元素保活到构造结束；checked EH 在元素抛出时释放已求值的临时引用，并跳过剩余元素及构造调用。独立探针覆盖 ARC/MRC 的非空字面量、空集合、嵌套、顺序、nil 元素和 ARC 异常清理。legacy 生成 C 路径和 TUIR C 适配器未增加这套 lowering。

### LLVM Block 实例字段与跨 TU 回归

默认 LLVM 支持标量和定长数组 Block 实例字段。ARC 在替换前复制新值，释放旧值，并在用户 `dealloc` 返回后清理字段。跨 TU 专项在 Darwin arm64 的 `-O0`、`-O2` 验证了继承的标量字段、数组、捕获对象保活、自赋值、置空及析构顺序。`event_emitter_tool` 的 ARC 路径和 `vfs_event_bus_test` 的 MRC 路径均在两档通过。MRC 手动管理探针通过 Clang 编译的辅助函数调用 `_Block_copy` 和 `_Block_release`，两档均通过。纯 Tuzo 中 Block 与 `void *` 的显式转换和外部 C 函数返回 Block 仍受限。跨 TU 混用 ARC 与 MRC 的字段析构约定尚未验证。

多文件菱形协议用例现在分别编译主程序和实现，通过共享 `.htu` 提供完整实例布局及跨 TU 调用所需声明。默认 LLVM 的 MRC `-O0`、`-O2` 均输出预期计数 115，集成入口也通过 MRC 重试。

### 默认 LLVM 更新基线（33 项普通用例失败）

全量集成的 Rust 阶段通过 1063/1063，普通 Tuzo 用例通过 243/283（33 项经 MRC 重试通过），33 项编译失败，7 项预期失败。JSON Editor 1/1，SDK 4/4。相较 35 项失败的基线，BFS 与 `generic_ns_test` 已通过。以下按首个有效诊断归类，触发 ARC → MRC 重试的入口以 MRC 结果为准。

| 类别 | 首个有效诊断 | 项数 |
|---|---|---:|
| 纯 C 及编译器扩展 | 内联汇编（3）、`_Complex`（1）、`_Pragma`（1） | 5 |
| Tuzo 语法与语义 | 导入实现超出 owner 集合 | 11 |
| Tuzo 语法与语义 | 集合表达式或迭代 | 10 |
| Tuzo 语法与语义 | 泛型擦除或继承 | 2 |
| Tuzo 语法与语义 | Block ivar | 2 |
| Tuzo 语法与语义 | 可抛 async（包括 `full_syntax_test` 的 MRC 首错） | 3 |

独立默认 LLVM 探针在 `-O0`、`-O2` 均复现 `Foundation.tuzo` 的 owner 拒绝；仅替换为 `Foundation.htu` 后均编译并运行成功。TOML Editor 的临时副本换成声明式导入后，两档 MRC 的首错移到 `toml_editor.tuzo:940`：接收者被解析为 `NPObject`，其上找不到 `-value`。未修改正式入口的导入，也未将该用例记为通过。

### 历史 LLVM 编译失败基线（40 项）

| 类别 | 首个有效诊断 | 项数 |
|---|---|---:|
| 纯 C 及编译器扩展 | 内联 `asm`、`_Complex`、`_Pragma` 路径 | 5 |
| Tuzo 语法与语义 | 导入实现超出 owner 集合 | 11 |
| Tuzo 语法与语义 | 表达式超出支持范围，包括集合字面量和迭代 | 10 |
| Tuzo 语法与语义 | 未知类消息接收者或未声明的泛型父类 | 5 |
| Tuzo 语法与语义 | 实例方法不可见 | 1 |
| Tuzo 语法与语义 | 实现中的 ivar 或 Block 数组 ivar | 3 |
| Tuzo 语法与语义 | 可抛 async 方法 | 2 |
| 待最小化 | 类型超出支持范围或指针缺少所指类型 | 3 |

该轮没有运行阶段失败。独立纯 C 探针拆出 `_Pragma` 的两个问题。函数内 `clang diagnostic push/pop` 在默认 LLVM 被误报为仅支持标量局部变量。文件级 `pack(push, 1)` / `pack(pop)` 可编译，但检查压缩记录大小为 5、普通记录大小为 8 的程序退出 1。两条对照在 Homebrew Clang 23.1.5 的 C17 `-O0` 均退出 0。下节保留旧基线的诊断分组。

## 尚不能归因（历史 39 项）

以下只记录诊断表现；先缩成最小用例，再判断是共享 C 语义、Tuzo 扩展，还是 IR 降低问题。不要按测试名合并根因。

| 首错 | 项数 |
|---|---:|
| 类型超出 TUIR 支持范围 | 18 |
| 表达式超出 TUIR 支持范围 | 9 |
| 转换超出标量／指针范围 | 3 |
| 数组长度不是可接受的正整数常量 | 2 |
| 指针缺少所指类型 | 2 |
| 生成的结构体相等比较辅助函数缺少声明（历史分组，`struct_eq_test` 与 `struct_eq_nested_test` 已在默认 LLVM 的 `-O0`、`-O2` 通过） | 2 |
| LLVM 指数浮点常量（`tricalc`，已修复） | 1 |
| 标量局部变量限制（`pragma_passthrough`） | 1 |
| 递归 `Counter`（`member_call_receiver`） | 1 |

## 历史纯 C 支持实测

以下保留原有能力矩阵、LLVM IR 对照和探针；它们是独立实测，不计入上面的 92 项。正文中的「默认 C 管线」指当时的生成 C 路径，不是现在的默认行为。

2026-12-01，本地 macOS arm64，`tuzoc --version` 为 0.0.7（含本轮工作树改动），Apple Clang 21.0.0 (`clang-2100.4.1.1`)。每个探针分别在 `-O0`、`-O2` 编译，并执行编译成功的程序。表格单列结果适用于两档优化。通过表示退出 0 且 stdout、stderr 为空。以下是对具体程序的实测结果，未覆盖的语法和目标平台尚待验证。

## 本轮发现

- **`register` 存储类最小语义切片已实现**。合法局部变量与形参（含 `int register a` 中置形式、`register int *p`）在默认 LLVM 和 legacy 管线均可编译运行。共享前端把 `register` 绑定到实际声明：对 register 对象直接取址（含 register 形参、register 指针自身、一维 register 数组元素、直接结构体成员）报 `address of register variable requested`，同名内层遮蔽按内层绑定判断，`&*p`/`&p[i]` 对 register 指针合法。文件作用域变量、函数和 `_Alignas` 冲突仍被拒绝。`-rewrite-tuzo` 在合法声明保留 `register`，TUIR/LLVM 按普通自动存储 lowering。共享前端也在下标（含 `0[a]`）、赋值、比较、实参等转换位置诊断直接引用的 `register` 数组，并区分 `sizeof a` 与 `sizeof(a[0])`。数组形参先调整为指针；仍不可对 `register` 形参本身取址。多维数组与已知类型的结构体数组成员取址会报错，指针成员所指对象仍可取址。重复 `register` 报警告；与 `static`、`extern`、`auto`、`typedef`、线程存储类的常见组合报错，C23 接受带显式类型的两种 `register constexpr` 顺序，C17 拒绝这两种写法，同时保留 `register int constexpr` 中的标识符用法。数组衰减诊断也覆盖列表中各项及指定初始化项。直接衰减检查采用 Clang 的直接引用边界，括号包装和成员表达式可能绕过这项诊断。探针还确认，数组 `typedef` 别名的衰减和 `__typeof__(a[0])` 内的转换当前会漏报。块字面量形参、部分复杂声明及 `__real__`/向量分量仍待覆盖。
- 多维自动 VLA 可用。声明时捕获维度，下标和 `sizeof` 复用维度，同一数组的变长行指针相减已通过实测。普通标量指针相减也已通过 Clang C17 对照回归，覆盖负差值、尾后指针和 `ptrdiff_t` 结果类型。块作用域多维 VLA `typedef` 已通过实测，直接别名和数组对象复用声明时捕获的形状。以 VLA 别名为元素的局部数组支持定长和变长外层，分配大小、下标步长和 `sizeof` 均与 Clang 对照通过。
- **局部 VLA 整对象取地址已补齐**。`&a` 保留全部维度，`&a + 1` 跨过整个数组，`a + 1` 跨过一行。`sizeof *(&a)` 使用声明时捕获的完整形状，`sizeof &a` 返回指针大小。原生 LLVM 路径也支持带多个运行时维度的局部指针声明，如 `int (*p)[n][m] = &a`。数组形参的 `&a` 取调整后的指针变量地址。
- **多维 VLA 形参已补齐**。`int a[][n][m]`、`int (*p)[n][m]`、`[*][*]` 原型以及定长与运行时内层混用均已通过。`sizeof` 和下标使用函数入口捕获的长度。带副作用的最外层长度仍被求值，行步长只取内层维度。Clang 与 TUIR 双向混编链接在 `-O0`、`-O2` 均通过。
- **逆序 C 下标已补齐**。`i[p]` 与 `p[i]` 对普通指针、固定数组和多维 VLA 均使用同一指针偏移规则；`sizeof i++[a]` 会按 VLA 行类型求值操作数，而标量 `sizeof j++[1[a]]` 不会执行 `j++`。Clang、默认 C 管线与 TUIR/LLVM 在 `-O0`、`-O2` 对照通过。
- **多维 VLA 类型名 `sizeof` 已补齐**。`sizeof(int[n][m])` 在两档优化均通过。常量与运行时维度可混用；差分测试核对了 Clang 的外层到内层求值顺序、边界只求值一次，以及条件分支未选中时无副作用。
- **无符号位域提升已修复**。`unsigned_bitfield_promotion` 中 3 位 `unsigned` 位域的值域可由 `int` 表示，减 1 前应提升为 `int`。TUIR/LLVM 初测在两档优化均退出 1，修复后复测原程序在 `-O0`、`-O2` 均退出 0，与 Clang 和默认 C 管线一致。
- **生成 C 错误**。纯省略号形参被写成 `int f(void, ...)`，多维变长行指针声明被写成 `int p[n] (*p)[m] = a`。两个程序均可由 Clang 编译执行。在 `embed` 中，生成 C 保留 `#embed` 指令，但未能在数组初始化器内提供对应的字节序列，随后宿主编译失败。
- **宿主编译器承担语义的实例**。生成 C 仍包含 GNU 语句表达式、扩展内联汇编和 `__int128` 类型。默认管线通过说明这些程序可以经宿主编译，不足以证明 Tuzo 前端已实现完整语义。
- **参考范围**。`compound_static`、`constexpr_aggregate` 的静态断言和 `gcc_nested_fn` 的 Clang 基线拒绝，表中单列。`constexpr_member` 独立验证了同个聚合的运行时字段访问。`vla_bound_order` 记录当前工具链实测的求值顺序。

## 运行时行宽的跨语言 LLVM IR 对照

在 macOS arm64 上用 Apple Clang 21.0.0 和 Apple Swift 6.4.2 编译同一个操作：读取 `row * width + col` 所在的 32 位元素，写入新值并返回旧值。C23 和 Tuzo 的参数是 `int a[][width]`，访问写作 `col[row[a]]`。C++23 用 `int *` 和 `a + static_cast<__PTRDIFF_TYPE__>(row) * width + col`；Swift 用 `UnsafeMutablePointer<Int32>` 和 `a.advanced(by: Int(row) * Int(width) + Int(col))`。对照限于有效的连续缓冲区、正行宽和范围内的索引。

| 实现 | 未优化 IR | 优化后 IR | 元素访存对齐 |
|---|---|---|---|
| Tuzo LLVM | 每次读写各计算一次行偏移，原始 `mul i64`，两级 `inbounds` GEP | `mul nsw i64`，两级 `inbounds` GEP，共用地址 | `align 4` |
| Clang C23 | 每次读写各计算一次行偏移，`mul nsw i64`，两级 `inbounds` GEP | `mul nsw i64`，两级 `inbounds` GEP，共用地址 | `align 4` |
| Clang C++23 | 源码保存元素指针，读写共用已算出的地址 | `mul nsw i64`，两级 `inbounds` GEP，共用地址 | `align 4` |
| Swift | C ABI 入口调用 Swift 函数，函数通过 `smul.with.overflow` 和 `sadd.with.overflow` 检查偏移运算 | 32 位参数扩展至 64 位后可证明乘加不溢出，检查消除，得到 `mul nsw i64` 和两级普通 GEP | `align 4` |

优化后 `update` 的核心 IR 如下。为方便对照，统一了 SSA 名称，省略了参数扩展、返回和元数据。

```llvm
; Tuzo
%offset = mul nsw i64 %row, %width
%line = getelementptr inbounds i32, ptr %base, i64 %offset
%element = getelementptr inbounds i32, ptr %line, i64 %col
%old = load i32, ptr %element, align 4
store i32 %value, ptr %element, align 4

; Clang C23 and C++23
%offset = mul nsw i64 %row, %width
%line = getelementptr inbounds i32, ptr %base, i64 %offset
%element = getelementptr inbounds i32, ptr %line, i64 %col
%old = load i32, ptr %element, align 4
store i32 %value, ptr %element, align 4

; Swift
%offset = mul nsw i64 %row, %width
%line = getelementptr %Ts5Int32V, ptr %base, i64 %offset
%element = getelementptr %Ts5Int32V, ptr %line, i64 %col
%old = load i32, ptr %element, align 4
store i32 %value, ptr %element, align 4
```

C 和 Tuzo 使用同一份源码，分别保存为 `update.c` 和 `update.tuzo`。

```c
int update(int width, int a[][width], int row, int col, int value) {
    int old = col[row[a]];
    col[row[a]] = value;
    return old;
}
```

```cpp
extern "C" int update(int width, int *a, int row, int col, int value) {
    int *element = a + static_cast<__PTRDIFF_TYPE__>(row) * width + col;
    int old = *element;
    *element = value;
    return old;
}
```

```swift
@_cdecl("update")
public func update(_ width: Int32, _ a: UnsafeMutablePointer<Int32>,
                   _ row: Int32, _ col: Int32, _ value: Int32) -> Int32 {
    let element = a.advanced(by: Int(row) * Int(width) + Int(col))
    let old = element.pointee
    element.pointee = value
    return old
}
```

```sh
tuzoc -S -emit-llvm update.tuzo -o tuzo.raw.ll
clang -S -emit-llvm -O2 tuzo.raw.ll -o tuzo.O2.ll
clang -std=c23 -pedantic-errors -S -emit-llvm -O2 update.c -o c.O2.ll
clang++ -std=c++23 -pedantic-errors -S -emit-llvm -O2 update.cpp -o cpp.O2.ll
swiftc -parse-as-library -emit-ir -O update.swift -o swift.O.ll
```

未优化版本分别使用 `-O0` 和 `-Onone`。八份 IR 分别链接到 C 调用端，在行宽 3 和 5 下的读取、写入和返回值检查均通过。Tuzo 修复前在这个 VLA 形参上发射 `align 1`。修复后重新导出并链接了两档 IR，元素读写均为 `align 4`，两组行宽的结果都通过。

## 两个运行时内层的 LLVM IR 对照

`vla_two_runtime_row_call` 读取 `a[1][n-1][m-1]`。C++23 用 `const int *`，Swift 6.4.2 用 `UnsafePointer<Int32>`，两者显式计算 `n*m + (n-1)*m + m-1`，并与 C 调用端链接执行。四种实现的元素读取均为 `align 4`。

| 实现 | 未优化 IR | 优化后 IR |
|---|---|---|
| Tuzo LLVM | 64 位乘法计算 `n*m` 和 `(n-1)*m`，分层 `inbounds` GEP | Clang 优化导出的 IR 后保留分层偏移，乘法标为 `nsw` |
| Clang C23 | `mul nuw` 计算 `n*m`，`mul nsw` 缩放下标，分层 `inbounds` GEP | 保留两段运行时步长，把末层 `m-1` 降为按元素和按字节的两个偏移 |
| Clang C++23 | 两次 `mul nsw` 和一次扁平元素 GEP | 两项乘积合并为一次乘法，末尾再偏移 `-4` 字节 |
| Swift | 检查 64 位乘法和加减法溢出，按扁平元素索引 | 乘法的溢出检查消除，加减法的检查仍保留 |

Tuzo 的 `-S -emit-llvm` 在这个用例的 `-O0` 和 `-O2` 输出相同的函数体。表里的 Tuzo 优化结果来自 `clang -O2 -S -emit-llvm` 重处理导出文件。运行验证另用 `tuzoc -O0` 和 `tuzoc -O2` 各自构建可执行文件。

## 复现

在仓库根目录构建 `cargo build`。每个用例分别保存为 `p.c` 与 `p.tuzo`。运行以下命令，然后将 `-O0` 换成 `-O2` 再运行一轮。`gnu23` 行对 Clang 使用 `-std=gnu23` 并去掉 `-pedantic-errors`。`blocks` 行使用 `-std=c23 -fblocks` 并去掉 `-pedantic-errors`。Tuzo 两条路径均使用默认方言。`embed` 需要同目录的三字节文件 `payload.bin`，内容是 `01 02 07`（十六进制）。

```sh
clang -std=c23 -pedantic-errors -O0 p.c -o oracle && ./oracle
/path/to/tuzoc -pipeline legacy -O0 p.tuzo -o via-c && ./via-c
/path/to/tuzoc -O0 p.tuzo -o via-llvm && ./via-llvm
/path/to/tuzoc -rewrite-tuzo p.tuzo -o generated.c
/path/to/tuzoc -S -emit-llvm p.tuzo -o generated.ll
```

阶段按可见的命令边界判定。C 生成前失败表示 `-rewrite-tuzo` 失败，生成 C 后失败表示可导出 C 但无法构建。LLVM IR 生成前失败表示 `-S -emit-llvm` 也失败。共享诊断表示两种导出复现同一诊断。`invalid_*` 是应当被拒绝的负向用例。

## 实测结果

### C23

| 探针 | 方言 | Clang | 默认 C | TUIR/LLVM |
|---|---|---|---|---|
| [local_vla](#local_vla) | c23 | 通过 | 通过 | 通过 |
| [vla_shape_size](#vla_shape_size) | c23 | 通过 | 通过 | 通过 |
| [vla_align](#vla_align) | c23 | 通过 | 通过 | 通过 |
| [vla_address](#vla_address) | c23 | 通过 | 通过 | 通过 |
| [vla_parameter](#vla_parameter) | c23 | 通过 | 通过 | 通过 |
| [vla_prototype_star](#vla_prototype_star) | c23 | 通过 | 通过 | 通过 |
| [vla_typedef](#vla_typedef) | c23 | 通过 | 通过 | 通过 |
| [vla_typedef_2d](#vla_typedef_2d) | c23 | 通过 | 通过 | 通过 |
| [vla_row_difference](#vla_row_difference) | c23 | 通过 | 通过 | 通过 |
| [pointer_difference](#pointer_difference) | c23 | 通过 | 通过 | 已复测：普通指针及定长数组行指针相减通过 Clang C17 `-O0`、`-O2` 对照 |
| [vla_empty_init](#vla_empty_init) | c23 | 通过 | 通过 | 默认 LLVM 支持自动存储期 VLA 的 `{}`。Clang C23 对照覆盖长度只求值一次、多维 typedef VLA 和结构体成员清零；非空初始化仍拒绝。 |
| [auto_c23](#auto_c23) | c23 | 通过 | C 生成前失败：`'auto' type inference (C23 6.7.1) is not supported; declare the type explicitly or use 'autotype'` | 共享诊断：`'auto' type inference (C23 6.7.1) is not supported; declare the type explicitly or use 'autotype'` |
| [constexpr_aggregate](#constexpr_aggregate) | c23 | Clang 拒绝：`expression is not an integer constant expression; folding it to a constant is a GNU extension [-Werror,-Wgnu-folding-constant]` | 通过 | 通过 |
| [typeof_unqual](#typeof_unqual) | c23 | 通过 | 通过 | 通过 |
| [enum_base](#enum_base) | c23 | 通过 | 通过 | 通过 |
| [bitint_width](#bitint_width) | c23 | 通过 | 通过 | 通过 |
| [nullptr](#nullptr) | c23 | 通过 | 通过 | 通过 |
| [atomic_increment](#atomic_increment) | c23 | 通过 | 通过 | 通过 |
| [volatile](#volatile) | c23 | 通过 | 通过 | LLVM 支持普通自动 C 标量的 volatile 访问；其余见下文 |
| [complex](#complex) | c23 | 通过 | C 生成前失败：`call to undeclared function 'CMPLX'; ISO C99 and later do not support implicit function declarations` | Darwin arm64 默认 LLVM 已通过 SDK `CMPLX` 最小探针 |
| [compound_literal](#compound_literal) | c23 | 通过 | 通过 | LLVM IR 生成前失败：`expression is outside the TUIR minimum slice` |
| [compound_static](#compound_static) | c23 | Clang 拒绝：`expected expression` | C 生成前失败：`expected ')'` | 共享诊断：`expected ')'` |
| [designator](#designator) | c23 | 通过 | 通过 | 通过 |
| [alignas_storage](#alignas_storage) | c23 | 通过 | 通过 | LLVM IR 生成前失败：`` local `x` carries attribute `aligned(64)`, which is outside the TUIR C5 capability fence `` |
| [label_before_decl](#label_before_decl) | c23 | 通过 | 通过 | 通过 |
| [va_start_c23](#va_start_c23) | c23 | 通过 | 生成 C 后失败：`'void' must be the first and only parameter if specified` | 通过 |
| [va_opt](#va_opt) | c23 | 通过 | 共享预处理器已实现，未单独复测生成 C | 默认 LLVM 已通过 Clang C23 对照：省略、留空、展开为空、多实参及 `#if`。可选组两端的空形参、展开为空的形参及组内外 `##` 组合已通过 Clang C23 对照。 |
| [embed](#embed) | c23 | 通过 | 共享预处理器展开资源字节 | 支持 `#embed`、`limit`、`prefix`、`suffix`、`if_empty` 和 `__has_embed`。每条指令最多展开 1 MiB；更大的资源可用 `limit()` 读取前缀。尖括号资源使用 `-I` 搜索目录。 |
| [complex_core](#complex_core) | c23 | 通过 | 通过（历史基线） | Darwin arm64：SDK `CMPLX` / `CMPLXF` 的局部和有限常量静态初始化已通过 `-O0`、`-O2`；`CMPLXL` 的 `long double _Complex` 仍不支持 |
| [constexpr_member](#constexpr_member) | c23 | 通过 | 通过 | 通过 |
| [vla_row_call](#vla_row_call) | c23 | 通过 | 通过 | 通过 |
| [vla_two_runtime_row_call](#vla_two_runtime_row_call) | c23 | 通过 | 通过 | 通过 |
| [vla_row_pointer](#vla_row_pointer) | c23 | 通过 | 通过 | 通过 |
| [vla_sizeof_comma](#vla_sizeof_comma) | c23 | 通过 | 通过 | 通过 |
| [vla_reversed_subscript](#vla_reversed_subscript) | c23 | 通过 | 通过 | 通过（修复后复测） |
| [vla_bound_order](#vla_bound_order) | c23 | 通过 | 通过 | 通过 |
| [scalar_arithmetic_conversions](#scalar_arithmetic_conversions) | c23 | 通过 | 通过 | 通过 |
| [generic_array_conversion](#generic_array_conversion) | c23 | 通过 | 通过 | 数组退化已通过 Clang C17 对照 |
| [hex_float](#hex_float) | c23 | 通过 | `-O0`、`-O2` 通过相同的 Clang 对照 | 默认 LLVM 在 `-O0`、`-O2` 与 Clang 一致，覆盖 `float`/`double` 舍入、次正规数、静态初始化及 C23 数字分隔符。`L` 沿用 binary64；超出有限范围时报错。 |
| [flexible_array](#flexible_array) | c23 | 通过 | 通过 | 通过 |
| [signed_bitfield_promotion](#signed_bitfield_promotion) | c23 | 通过 | 通过 | 通过 |
| [anonymous_union](#anonymous_union) | c23 | 通过 | 通过 | 通过 |
| [va_opt_identity](#va_opt_identity) | c23 | 通过 | 共享预处理器已实现，未单独复测生成 C | `__VA_OPT__(__VA_ARGS__)` 已通过 Clang C23 对照。 |
| [c23_empty_init](#c23_empty_init) | c23 | 通过 | 通过 | 通过 |
| [c23_unnamed_arg](#c23_unnamed_arg) | c23 | 通过 | 通过 | 通过 |
| [c23_digit_separator](#c23_digit_separator) | c23 | 通过 | 通过 | 通过 |
| [vla_nested_sizeof](#vla_nested_sizeof) | c23 | 通过 | 通过 | 通过 |
| [vla_typedef_as_element](#vla_typedef_as_element) | c23 | 通过 | 通过 | 通过 |
| [vla_multidim_goto_exit](#vla_multidim_goto_exit) | c23 | 通过 | 通过 | 通过 |
| [generic_qualifier_conversion](#generic_qualifier_conversion) | c23 | 通过 | 通过 | 通过 |
| [generic_string_conversion](#generic_string_conversion) | c23 | 通过 | 通过 | 普通字符串字面量退化为 `char *`，已通过 Clang C17 对照 |
| [unsigned_bitfield_promotion](#unsigned_bitfield_promotion) | c23 | 通过 | 通过 | 通过（修复后复测） |
| [bitint_small_promotion](#bitint_small_promotion) | c23 | 通过 | 通过 | 通过 |
| [bool_postincrement](#bool_postincrement) | c23 | 通过 | 通过 | 通过 |
| [pointer_truth](#pointer_truth) | c23 | 通过 | 通过 | 通过 |
| [compound_scalar_address](#compound_scalar_address) | c23 | 通过 | 通过 | LLVM IR 生成前失败：`expression is not a TUIR lvalue` |
| [array_init_override](#array_init_override) | c23 | 通过 | 通过 | 默认 LLVM 已支持。Clang C17 双优化级别对照覆盖数组元素、嵌套花括号初始化、联合体成员切换和跳过被覆盖的表达式。对整体表达式或字符串初始化后仅覆盖其中一部分，仍不支持。 |
| [bitfield_union_layout](#bitfield_union_layout) | c23 | 通过 | 通过 | 通过 |
| [generic_vla_member_size](#generic_vla_member_size) | c23 | 通过 | C 生成前失败：`expected ';' after return statement` | 共享诊断：`expected ';' after return statement` |

### GNU 和 Clang 扩展

| 探针 | 方言 | Clang | 默认 C | TUIR/LLVM |
|---|---|---|---|---|
| [gnu_statement_expr](#gnu_statement_expr) | gnu23 | 通过 | 通过 | 本次修复支持直线声明和表达式；包含控制流的语句表达式仍待支持 |
| [gnu_computed_goto](#gnu_computed_goto) | gnu23 | 通过 | C 生成前失败：`expected expression` | 共享诊断：`expected expression` |
| [gnu_case_range](#gnu_case_range) | gnu23 | 通过 | C 生成前失败：`expected ':'` | 共享诊断：`expected ':'` |
| [gnu_range_designator](#gnu_range_designator) | gnu23 | 通过 | C 生成前失败：`expected ']'` | 共享诊断：`expected ']'` |
| [gnu_int128](#gnu_int128) | gnu23 | 通过 | 通过 | LLVM IR 生成前失败：`` `__int128` is outside the TUIR C5 capability fence `` |
| [clang_block_byref](#clang_block_byref) | blocks | 通过 | 通过 | LLVM IR 生成前失败：`` `__block` declarations are outside the TUIR block slice `` |
| [gcc_nested_fn](#gcc_nested_fn) | gnu23 | Clang 拒绝：`function definition is not allowed here` | 生成 C 后失败：`non-void function 'main' should return a value [-Wreturn-mismatch]` | LLVM IR 生成前失败：`only scalar local variables are supported in this TUIR slice` |
| [gnu_binary_conditional](#gnu_binary_conditional) | gnu23 | 通过 | C 生成前失败：`expected expression` | 共享诊断：`expected expression` |
| [gnu_asm](#gnu_asm) | gnu23 | 通过 | 通过 | LLVM IR 生成前失败：`` asm is outside the TUIR C5 capability fence (inline assembly, including `asm goto` and extended constraints) `` |

### 非法程序

| 探针 | 方言 | Clang | 默认 C | TUIR/LLVM |
|---|---|---|---|---|
| [invalid_vla_jump](#invalid_vla_jump) | c23 | Clang 拒绝：`cannot jump from this goto statement to its label` | 生成 C 后失败：`cannot jump from this goto statement to its label` | LLVM IR 生成前失败：`` goto to `done` enters a variable-length array's scope `` |
| [invalid_atomic_array](#invalid_atomic_array) | c23 | Clang 拒绝：`_Atomic cannot be applied to array type 'A' (aka 'int[3]')` | C 生成前失败：`_Atomic cannot be applied to array type 'A'` | 共享诊断：`_Atomic cannot be applied to array type 'A'` |

## 探针源码

### local_vla

```c
int main(void){ int n=2,m=3; int a[n][m]; a[1][2]=7; return a[1][2]!=7 || sizeof a!=6*sizeof(int); }
```

### vla_shape_size

```c
int main(void){ int n=2,m=3; return sizeof(int[n][m])!=6*sizeof(int); }
```

### vla_align

```c
int main(void){ int n=2,m=3; return _Alignof(int[n++][m++])!=_Alignof(int) || n!=2 || m!=3; }
```

### vla_address

在 macOS arm64 上，对照程序向独立编译的观察函数传入数组起始地址、整数组尾后地址、第二行地址、数组大小和指针大小。C23 和 Tuzo 使用 `int a[n][m]`。C++23 使用 `std::make_unique_for_overwrite<int[]>(n*m)`，Swift 6.4.2 使用 `UnsafeMutablePointer<Int32>.allocate`，两者显式计算整数组偏移 `n*m` 和行偏移 `m`。八份 IR 分别链接执行，在 `2×3` 和 `4×7` 上均通过偏移、大小及 `a[1][2]` 写入检查。

| 实现 | 未优化 IR | 优化后 IR |
| --- | --- | --- |
| Apple Clang C23 | `n*m` 个 `i32` 的动态 `alloca`，整数组和行各自计算 GEP | 保留动态 `alloca`，复用维度乘积计算整数组偏移和字节数 |
| TUIR/LLVM | 同样使用动态 `alloca`，以声明时捕获的维度计算两种偏移 | 对导出的 IR 应用 Clang `-O2` 后复用乘积，生成按 `n*m` 和 `m` 索引的 `i32` GEP |
| Apple Clang C++23 | 堆分配路径包含字节数溢出检查，通过指针显式计算偏移 | 保留 `operator new[]` 和释放，偏移直接落到 `i32` GEP |
| Swift | 通过 `UnsafeMutablePointer` 分配和偏移，显式检查整数乘加溢出 | 保留堆分配及字节数范围检查，对 `Int32` 元素生成 GEP |

四种实现在两档 IR 中都按 `align 4` 写入 32 位元素。

```c
int main(void){ int n=2,m=3; int a[n][m]; return (void*)&a!=(void*)a; }
```

### vla_parameter

{% raw %}
```c
int f(int n,int m,int a[n][m]){return a[1][2];} int main(void){int a[2][3]={{0},{0,0,7}};return f(2,3,a)!=7;}
```
{% endraw %}

### vla_prototype_star

```c
int f(int n,int a[*]); int f(int n,int a[n]){return a[n-1];} int main(void){int a[2]={3,7};return f(2,a)!=7;}
```

### vla_typedef

```c
int main(void){int n=3;typedef int A[n++]; A a; return n!=4 || sizeof a!=3*sizeof(int); }
```

### vla_typedef_2d

```c
int main(void){int n=2,m=3;typedef int A[n][m]; A a;return sizeof a!=6*sizeof(int); }
```

### vla_row_difference

```c
int main(void){int n=2,m=3; int a[n][m];return (a+1)-a!=1;}
```

### pointer_difference

```c
int main(void){int a[4];return &a[3]-a!=3;}
```

### vla_empty_init

```c
int main(void){int n=3;int a[n]={};return a[2];}
```

### auto_c23

```c
int main(void){auto value=7;return value!=7;}
```

### constexpr_aggregate

```c
struct S{int x;}; constexpr struct S s={.x=7}; static_assert(s.x==7); int main(void){return s.x!=7;}
```

### typeof_unqual

```c
int main(void){const int x=7;typeof_unqual(x) y=x;y++;return y!=8;}
```

### enum_base

```c
enum E : unsigned char { A=7 }; int main(void){return sizeof(enum E)!=1 || A!=7;}
```

### bitint_width

```c
int main(void){unsigned _BitInt(19) x=524287; x++; return x!=0;}
```

### nullptr

```c
int main(void){int *p=nullptr;return p!=nullptr;}
```

### atomic_increment

```c
int main(void){_Atomic(int) x=3; int before=x++;return before!=3 || x!=4;}
```

### volatile

The default LLVM path preserves volatile loads and stores for supported automatic C scalars. TUIR text uses version 0.28 when these operations are present. Volatile globals, qualified typedefs, aggregates, and volatile atomic accesses remain outside this slice. The TUIR C adapter rejects volatile memory instructions. The legacy generated-C path is tracked separately.

```c
int main(void){volatile int x=3;x+=4;return x!=7;}
```

### complex

```c
#include <complex.h>
int main(void){double _Complex z=CMPLX(3.0,4.0); return creal(z)!=3.0 || cimag(z)!=4.0;}
```

### compound_literal

```c
struct P{int x;}; int main(void){return ((struct P){.x=7}).x!=7;}
```

### compound_static

```c
int main(void){int *p=&(static int){7};return *p!=7;}
```

### designator

```c
int main(void){int a[]={[4]=7,[1]=2};return sizeof a!=5*sizeof(int)||a[1]!=2||a[2]!=0||a[4]!=7;}
```

### alignas_storage

```c
int main(void){_Alignas(64) int x=7;return ((unsigned long)&x & 63)!=0 || x!=7;}
```

### label_before_decl

```c
int main(void){goto label; label: int x=7; return x!=7;}
```

### va_start_c23

```c
#include <stdarg.h>
int f(...){va_list ap;va_start(ap);int x=va_arg(ap,int);va_end(ap);return x;} int main(void){return f(7)!=7;}
```

### va_opt

```c
#define VALUE(x,...) (x __VA_OPT__(+ __VA_ARGS__))
int main(void){return VALUE(7)!=7||VALUE(3,4)!=7;}
```

### embed

```c
unsigned char a[]={
#embed "payload.bin"
};
int main(void){return sizeof a!=3||a[2]!=7;}
```

### gnu_statement_expr

```c
int main(void){return ({int x=7;x;})!=7;}
```

### gnu_computed_goto

```c
int main(void){void *p=&&label; goto *p; return 1; label: return 0;}
```

### gnu_case_range

```c
int f(int n){switch(n){case 2 ... 4:return 7;default:return 0;}} int main(void){return f(3)!=7;}
```

### gnu_range_designator

```c
int main(void){int a[5]={[1 ... 3]=7};return a[0]||a[2]!=7||a[4];}
```

### gnu_int128

```c
int main(void){unsigned __int128 x=1; x<<=100; return (x>>100)!=1;}
```

### clang_block_byref

```c
int main(void){__block int x=3; void (^b)(void)=^{x+=4;};b();return x!=7;}
```

### gcc_nested_fn

```c
int main(void){int x=7; int f(void){return x;}return f()!=7;}
```

### invalid_vla_jump

```c
int main(void){int n=3;goto done;int a[n];done:return sizeof a==0;}
```

### invalid_atomic_array

```c
typedef int A[3]; _Atomic(A) x; int main(void){return 0;}
```

### complex_core

```c
int main(void){ double _Complex z=3.0; return z!=3.0; }
```

### constexpr_member

```c
struct S{int x;}; constexpr struct S s={.x=7}; int main(void){return s.x!=7;}
```

### vla_row_call

```c
int get(int n,int a[][n]){return a[1][n-1];} int main(void){int n=2,m=3;int a[n][m];a[1][2]=7;return get(m,a)!=7;}
```

### vla_two_runtime_row_call

```c
int get(int n,int m,int a[][n][m]){return a[1][n-1][m-1];} int main(void){int n=2,m=3;int a[2][n][m];a[1][1][2]=7;return get(n,m,a)!=7;}
```

### vla_row_pointer

```c
int main(void){int n=2,m=3; int a[2][n][m]; int (*p)[n][m]=a; p[1][1][2]=7; return a[1][1][2]!=7;}
```

### vla_sizeof_comma

```c
int main(void){int n=2,m=3,i=0;int a[n][m];return sizeof *(i++,a)!=3*sizeof(int)||i!=1;}
```

### vla_reversed_subscript

```c
int main(void){int n=2,m=3;int a[n][m];a[1][2]=7;return 2[1[a]]!=7;}
```

### vla_bound_order

```c
int first(int *p){*p=2;return 2;} int next(int *p){return *p;} int main(void){int n=3;int a[first(&n)][next(&n)];return sizeof a!=4*sizeof(int);}
```

### scalar_arithmetic_conversions

```c
int main(void){int i=-1;unsigned u=1;return (i<u)!=0;}
```

### generic_array_conversion

```c
int main(void){int a[3];return _Generic(a,int *:0,default:1);}
```

### hex_float

```c
int main(void){double x=0x1.8p+1;return x!=3.0;}
```

### flexible_array

```c
struct S{ int n; unsigned char data[]; }; int main(void){return sizeof(struct S)!=sizeof(int);}
```

### signed_bitfield_promotion

```c
struct S { signed int x:3; }; int main(void){struct S s={.x=-2};return (s.x+1)!=-1;}
```

### anonymous_union

```c
struct S { union { int x; unsigned y; }; }; int main(void){struct S s={.x=7};return s.x!=7;}
```

### gnu_binary_conditional

```c
int main(void){int x=7;int y=x++ ?: 4;return x!=8||y!=7;}
```

### gnu_asm

```c
int main(void){int x=7;__asm__ volatile("" : "+r"(x));return x!=7;}
```

### va_opt_identity

```c
#define PICK(...) (0 __VA_OPT__(+ 7))
int main(void){return PICK()!=0||PICK(x)!=7;}
```

### c23_empty_init

```c
int main(void){int a[3]={};return a[0]||a[2];}
```

### c23_unnamed_arg

```c
int f(int,int y){return y;} int main(void){return f(2,7)!=7;}
```

### c23_digit_separator

```c
int main(void){int x=1'000;return x!=1000;}
```

### vla_nested_sizeof

```c
int main(void){int n=2,m=3,k=4,i=0;int a[n][m][k];return sizeof a[i++][1]!=4*sizeof(int)||i!=1;}
```

### vla_typedef_as_element

```c
int main(void){int n=3,m=2;typedef int Row[n];Row a[m];a[1][2]=7;return sizeof a!=6*sizeof(int)||a[1][2]!=7;}
```

### vla_multidim_goto_exit

```c
int main(void){int n=2,m=3;{int a[n][m];a[1][2]=7;if(a[1][2]==7)goto done;return 1;}done:return 0;}
```

### generic_qualifier_conversion

```c
int main(void){const int x=1;return _Generic(x,int:0,default:1);}
```

### generic_string_conversion

```c
int main(void){return _Generic("x",char *:0,default:1);}
```

### unsigned_bitfield_promotion

```c
struct S{unsigned x:3;};int main(void){struct S s={.x=0};return (s.x-1<0)?0:1;}
```

### bitint_small_promotion

```c
int main(void){unsigned _BitInt(3) a=7,b=1;return a+b!=0;}
```

### bool_postincrement

```c
int main(void){_Bool b=1;int before=b++;return b!=1||before!=1;}
```

### pointer_truth

```c
int main(void){int a=7;int *p=&a;return !p||!&a;}
```

### compound_scalar_address

```c
int main(void){int *p=&(int){7};*p+=1;return *p!=8;}
```

### array_init_override

```c
int main(void){int a[2]={[0]=1,[0]=7};return a[0]!=7||a[1]!=0;}
```

### bitfield_union_layout

```c
union U{unsigned x:3;unsigned y;};int main(void){union U u={.x=7};return u.y!=7;}
```

### generic_vla_member_size

```c
int main(void){int n=2,m=3,k=4,i=0;int a[n][m][k];return sizeof (_Generic(i,int:a,default:a))[i++]!=12*sizeof(int)||i!=1;}
```
