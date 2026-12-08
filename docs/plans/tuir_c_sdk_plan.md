# TUIR / LLVM 后端 macOS C SDK 表达力计划

> 状态：草案。**C1 已于 2026-11-16 冻结并实现**；C1 的规范契约在 `docs/plans/tuir_spec.md` §8.10，本文 §5 C1 只是切片摘要，冲突时以 §8.10 为准。**C2（C2a–C2e）已于 2026-11-16 全部实现**：C2a 头文件外部函数声明导入、C2b variadic 直接调用与默认实参提升、C2c 枚举常量与 enum 类型、C2d opaque struct 指针与头文件外部对象、C2e 头文件 `static` 函数、属性分类与外部函数指针参数（契约依次见 §8.11–§8.15）。**C3 已于 2026-11-17 全部实现**：C3a 头文件聚合布局导入 + 定长数组字段、C3b 局部数组对象/`array.decay`/数组形参调整、结构体函数指针字段（仅布局，用户点名切片）、C3c 静态存储对象与初始化器、C3d union/位域/packed-aligned/柔性数组与完整聚合布局（契约见 §8.16–§8.20）：`struct stat` 按值可用、布局与 clang `sizeof`/`offsetof` 差分一致，局部数组/数组字段下标、退化传参与多维逐级下标与 clang C23 差分一致，`z_stream` 形状的函数指针字段进入布局但访问显式拒绝，文件作用域/静态局部对象、`_Thread_local`、字符串数组与聚合（含 designated）初始化器端到端可用，union/位域/packed/FAM/匿名聚合与 clang 布局逐项一致；C4–C6 仍待逐切片冻结。
>
> 目标读者：TUIR builder、LLVM backend、preprocessor/header import 的维护者。
>
> 相关契约：`docs/plans/tuir_spec.md`（§3 类型与零成本、§8.5 整数、**§8.10 C1 标量**、§9.2 target/ABI、§9.4 全局数据、§9.6 结构与布局）、`docs/plans/tuzo_ir_llvm_backend_plan.md`（总体迁移）、`docs/plans/c_frontend_capability_matrix.md`（前端能力）。
>
> 本文只讨论 **C 层 SDK**：系统 C 头文件、libc/libSystem、以及以 C ABI 暴露的框架 API。Apple Objective-C SDK（Foundation/AppKit/objc runtime ABI、`objc_msgSend`、Apple 类元数据）**不在本计划内**：Tuzo 对象模型是静态 vtable，与 Apple ObjC runtime 的 ABI 是两套体系；若将来需要，另行冻结 ObjC 互操作契约。

## 1. “独立编译 macOS SDK”的验收定义

“独立”指不依赖 C 后端，也不把语义交给外部 C 编译器：

```text
.tuzo/.htu + #import <SDK header>
  → tuzoc 预处理 / 解析 / 语义
  → TUIR（verifier 通过，text roundtrip 一致）
  → LLVM IR
  → object
  → 链接 libSystem / SDK stub
  → 可执行文件，行为与 clang 参考程序一致
```

允许 clang/LLVM 出现在两处：链接与运行差分 oracle；不允许把源码或头文件重新交给 clang 做语义前端，也不允许 TUIR→C 兜底。

验收梯度（从下往上，每层都是硬门槛）：

| 层 | 内容 | 通过标准 |
|---|---|---|
| L0 | 最小 SDK 探针：`printf`、`malloc`/`strlen`、`sqrt`、`struct stat`、`pthread_create` | TUIR/LLVM 路径编译运行；stdout/exit code 与等价的 clang `-O0` 参考程序一致 |
| L1 | 单头文件族：`<stdio.h>`、`<stdlib.h>`、`<string.h>`、`<math.h>`、`<sys/stat.h>`、`<unistd.h>`、`<dirent.h>`、`<time.h>`、`<pthread.h>`、`<zlib.h>`、`<sqlite3.h>` | 每个头一个以上真实调用程序，全部由 TUIR 路径构建并运行 |
| L2 | 真实 C 项目：一个使用 SDK 头文件的多文件 C 程序/小型库（如 zlib 的公开 API 使用方、sqlite3 客户端） | 不以 C 后端回退；只通过 TUIR 路径构建；差分运行一致 |
| L3 | 头文件一致性扫描：选定 SDK C 头清单，声明全部进入 typed 模型 | 被引用的声明必须精确建模；未引用的声明允许“已解析、未 lower”，但不得静默丢弃；不支持项必须在 codegen 前给出带位置的具名 capability error |

“编译 SDK”不等于重新编译 Apple 的二进制；验收对象是 **使用 SDK 头文件和 C ABI 的程序**，以及头文件声明模型的完整性。

## 2. 现状取证（2026-11-16）

用已构建的 TUIR 路径逐个探测（`-pipeline tuir -tuir-backend llvm`）：

| 探针 | 源 | 当前结果 | 根因 |
|---|---|---|---|
| p1 | `#import <stdio.h>` + `printf("hello %d\n", 7)` | `direct call \`printf\` requires a declared TUIR function` | 头文件声明只抽名字（`header_index::extern_names`），CST 被丢弃，未进入 AST/TUIR |
| p2 | `<stdlib.h>`/`<string.h>` + `malloc`/`strcpy`/`strlen`/`free` | 同上（`malloc`） | 同上 |
| p3 | `<math.h>` + `double x = sqrt(16.0)` | `type is outside the TUIR minimum slice` | TUIR 只有 i8/i32/i64/bool，无 f32/f64 |
| p4 | `<sys/stat.h>` + `struct stat st; stat("/", &st)` | `struct \`stat\` has no complete definition in the TUIR struct slice` | 头部 aggregate 布局未导入；本地按值聚合也不支持 |
| p5 | `<CoreFoundation/CoreFoundation.h>` + `CFSTR`/`CFStringGetLength` | `call to undeclared function 'CFSTR'`（checker） | CF 头里的宏/builtin 边界尚未建模；属于 L1 后期 |
| p6 | `<pthread.h>` + `static void *worker(void *)` | `function linkage, effects or attributes are outside the TUIR slice` | builder 直接拒绝 `static` 函数（内部链接本身已有 `Linkage::Internal`）；opaque 指针 typedef 链也未导入 |

> 注：上表是切片前的取证快照。p1/p2/p3 的声明入口已由 C2a–C2b 打通，p6 的 opaque 指针 typedef 链已由 C2d 覆盖、其 `static` 函数入口已由 C2e 明确为“头文件 `static` 在 C 路径可内联、TUIR 按引用报显式能力错误”；p4 的头部布局导入已由 C3a 覆盖（`struct stat` 按值、字段访问与布局差分通过）。

结论：当前缺口不是“再补几个指令”，而是三层结构性缺口：

1. **头文件声明/类型/布局没有进入 TUIR 的输入模型**（最大缺口）；
2. **C 标量/聚合类型系统不完整**（宽度、符号、浮点、数组、union、位域、enum、variadic）；
3. **C 值语义/ABI 不完整**（提升与转换、sizeof/alignof、按值聚合传参/返回、全局数据/TLS、va_list、switch/goto）。

## 3. 差距清单（按层）

### 3.1 头文件导入

- `Pipeline::c_type_names` 把解析出的 `TranslationUnit` 只用于 `typedef_names`/`extern_names`，随后丢弃；checker 只得到名字，TUIR builder 完全看不到声明。
- 需要一个新的“已解析头文件模型”：保留一次解析产物，向 checker 提供现有名字/声明，向 TUIR builder 提供按需 lower 的声明（函数、对象、enum 常量、typedef、tag/布局）。
- 规则：头文件声明永远是 **declaration-only**，不发射定义；只有被主 TU 引用的实体才进入 TUIR functions/globals。未被引用且无法建模的声明不得阻塞编译，但必须在 `-emit-tuir --header-report` 中列为 unsupported（L3）。
- 头文件里被引用的 `static inline` 函数：需要单独能力（C5），不能静默当成外部符号。

### 3.2 类型系统

- TUIR `Type` 当前仅 `Void/I32/I64/I8/Bool/Pointer/Block/Function/Struct`；`I64` 的数值运算也未开放。
- 缺：`i1/i8/i16/i32/i64` 的 signed/unsigned 身份、`f32/f64`（Darwin arm64 的 `long double` = f64；x86_64 的 x87 80-bit 单独决策）、数组（定长/柔性）、union、位域、匿名 aggregate、`_Atomic`/vector 的能力策略、`_BitInt(N)`。`enum` 已由 C2c 覆盖为底层整数（含 C23 固定底层类型）；未折叠枚举值与匿名 enum 作为类型仍拒绝。
- C 的 `char` 符号性按 target 固定；`_Bool` 与整数的转换必须显式。
- C1 已冻结的解法（§8.10）：signed/unsigned 与 kind/rank 由 `c_char`/`c_int`/… 身份承载，浮点由 `c_float`/`c_double`/`c_longdouble` 承载；不新增 `iN`/`fN` 作为 C 源类型，机器 `i8/i32/i64` 仅供 v0.1/ABI。
- 任何类型进入 TUIR 必须携带或引用显式布局（size/align/字段偏移/位域布局），LLVM backend 不重新实现 C 布局规则。

### 3.3 值与运算

- 整数提升、通常算术转换、有符号/无符号的 div/rem/shift/compare 必须按 C 语义 lowering；不能共用一套 `sdiv`/`ashr`。
- 缺 `sizeof`/`_Alignof`、浮点字面量与常量、完整 cast（含指针/函数指针）、数组退化、指针差、复合字面量、designated initializer、字符串数组初始化。
- 全局对象：带重定位的初始化器、`const` 数据、`_Thread_local`（头文件外部对象与其宏别名已由 C2d 覆盖）。
- variadic 调用与定义：C 默认实参提升；`<stdarg.h>` 的 `va_list`/`va_start`/`va_arg`/`va_end`。

### 3.4 聚合与 ABI

- 按值 struct/union 参数与返回的 target ABI（arm64 的寄存器/内存分类、sret/byval；x86_64 SysV 的 Eightbyte 分类）必须在 TUIR 中有显式标记，LLVM backend 只执行。
- 位域布局、packed/aligned、柔性数组成员、嵌套/匿名 aggregate。
- 数组参数按指针调整（C 6.7.6.3p7）、函数参数按指针调整。
- 调用约定：先 `c`/`ccc`，Darwin arm64 单目标；`swiftcall` 等 SDK 属性先拒绝并具名报告。

### 3.5 控制流与表达式

- 缺 `switch`（含 fallthrough/重复 case/默认）、`goto`/label、`do/while`（builder 已有部分路径需核实）、逗号表达式、`++/--` 的完整语义、`&&/||` 副作用顺序（现有切片已覆盖一部分）。
- 表达式求解必须保留源码 span 与短路求值顺序。

### 3.6 声明属性与能力边界

- 现有 gate 直接拒绝任何 `attributes`/`std_attributes`；SDK 头大量使用 `__attribute__((...))`、availability、nullability、`noreturn`、`nonnull`、`deprecated`。
- 策略：区分 **ABI/语义相关**（packed/aligned、noreturn、returns_twice、nonnull 影响诊断、vector_size、swiftcall）与 **可安全忽略**（deprecated、availability、unused）。前者必须进入模型或明确拒绝；后者记录但不阻塞。
- `_Atomic`/`_Generic`/statement expression/typeof/VLA/内联汇编按“声明可解析、可执行语义按需建模”的原则逐项给 capability 状态；不允许静默 drop。

## 4. 架构决策

1. **一次解析，两个消费者**：头文件 CST/类型环境由 `Pipeline::prepare` 一次产出，checker 与 TUIR builder 共享；禁止为 TUIR 再解析一遍头文件。
2. **惰性 lower**：头文件声明只登记；主 TU 的调用/引用触发精确签名与布局的 lower。引用到不支持的实体时，报 `span + capability` 错误。
3. **显式布局**：新建/复用 `tuzo_layout` 的 target-aware 布局，TUIR 类型表携带布局引用；禁止 LLVM backend 用 ABI 猜测 C 布局。
4. **显式转换**：builder 只接受 checker 已认证的转换；提升/转换在 TUIR 中以显式 `cast`/`conv` 表示，后端不做隐式推断。
5. **零成本**：新增类型/指令必须 1:1 映射 LLVM（整型/浮点/聚合/指针）；不引入 boxed 表示或运行期类型查询。C 语义确实需要的辅助（如 128-bit 除法）只允许具名 libcall。
6. **差分 oracle**：每个切片以手写 clang C 参考程序（不是生成 C）做 stdout/exit code/符号差分；未定义行为不作为差分要求。
7. **不修改 C 路径语义**：新增模型只服务 TUIR 路径；C 后端行为与现有测试保持不变。
8. **C kind 身份，target 解析表示**：TUIR typed 阶段保留 C kind/rank 与 signedness（`c_int`、`c_uint` 等，拼写见 spec §8.10），宽度/对齐/plain-char signedness 只在显式 target-aware 阶段解析；不把源类型提前归一为定宽机器类型，也不从 host 猜 target。机器 `iN` 只服务已冻结的 v0.1 切片与对象 ABI 字段，与 C 类型是不同身份。
9. **显式提升与显式转换**：C 整数提升、通常算术转换、赋值/实参/返回/条件转换全部由 builder 以显式 `int.convert`/`fp.convert`/`int.to_fp`/`fp.to_int`/`fp.to_bool` 表示；verifier 不补转换。新增语法落地时文本版本升至 `tuir 0.2`，0.1 保持可读。

## 5. 分阶段切片

每个切片独立冻结契约、独立验收；前一刀未全绿不进入下一刀。

### C1 — C 标量完整性与显式转换（**已冻结并实现**）

契约：`docs/plans/tuir_spec.md` §8.10。本文只列切片摘要；类型/指令细节、target 表、verifier 义务与验收矩阵以 §8.10 为准。

范围：

- 类型：C 整数 kind/rank + signedness（`c_char`/`c_schar`/`c_uchar`、`c_short`/`c_ushort`、`c_int`/`c_uint`、`c_long`/`c_ulong`、`c_longlong`/`c_ulonglong`）、`bool`（`_Bool`）、`c_float`/`c_double`/`c_longdouble`。保留的 `i8`/`i32`/`i64` 是机器/ABI 类型，不是 C 源类型；两者身份不同，混用需显式转换。
- 表示：typed 阶段保留 C kind；显式 target-aware 阶段解析宽度/对齐/plain-char signedness。首批只冻结 Darwin LP64；`c_longdouble` 仅 arm64 有值语义，x86_64 只允许布局/`sizeof`。
- 常量：整数常量携带前端确定的源类型（进制/后缀/候选类型/可表示性）；浮点常量按 target 格式正确舍入；C1 不接受 hex float、NaN/Inf 常量。
- 指令：`add/sub/mul`、`sdiv/udiv`、`srem/urem`、`shl/ashr/lshr`、`and/or/xor/not/ineg`、10 种整数 `cmp`、`fadd/fsub/fmul/fdiv/fneg`、6 种 `fcmp`、`int.convert`、`fp.convert`、`int.to_fp`、`fp.to_int`、`fp.to_bool`、`size.of`/`align.of`。
- 语义：C 整数提升与通常算术转换由 builder 插入显式转换；有符号溢出按 UB 降低（`nsw`）、无符号按模回绕；有符号右移为算术右移；浮点无 fast-math，`fcmp.ne` 用 unordered-or-not-equal 匹配 NaN 语义。
- 不包含：header/外部声明、variadic、聚合/数组/union/位域、按值 ABI、`va_list`、`switch/goto`、`_BitInt`/128-bit/`_Complex`/atomic、ObjC SDK；不新增指针能力（既有字符串/指针切片保留，只迁移 pointee 的 C 标量类型，指针算术与指针/整数互转仍在后续切片）。
- 文本版本升至 `tuir 0.2`；0.1 保持可读。C 源 lowering 从机器 `i32`/`i64`/`i8` 迁移到 `c_*`（含既有字符串/指针 pointee，如 `ptr<i8>` → `ptr<c_char>`）会更新 golden；这是类型迁移，不新增字符串/指针能力。
- 验收：手写 clang C oracle 的标量差分（可通过 C harness 链接 Tuzo 标量函数，或比较 `main` 返回/退出码；C1 尚无 header extern，不要求 stdout）；TUIR text roundtrip；verifier 正负例；O0 与 O2 行为一致；既有 v0.1/对象元数据回归不变。

### C2 — SDK 头文件声明导入 + variadic 调用 + 枚举 + 外部对象 + 属性/static（C2a–C2e 已实现）

C2a 已实现（2026-11-16，契约：`tuir_spec.md` §8.11）：

- 头文件只解析一次，产物同时供 checker 与 TUIR builder；builder 按引用把外部函数原型 lower 成精确的 `external "c"` 声明，未引用不发射。
- `static` 函数为 `Linkage::Internal`；`restrict` 不进入类型身份；`size_t` 等 typedef 解析到底层 C kind。
- 当时明确拒绝 variadic 调用（由 C2b 放开）与按值 struct 签名（C4）。
- 验收：`c2_header_externs_match_clang_c`、`c2_header_externs_declare_only_referenced_functions`、`c2_static_function_keeps_internal_linkage`。

C2b 已实现（2026-11-16，契约：`tuir_spec.md` §8.12）：

- 头文件 `...` 进入 `FunctionType.variadic`；`printf` 等可变参数直接调用按 C 默认实参提升（整数提升、`float` → `c_double`）校验与生成，文本升级为 `tuir 0.3`。
- C2b 切片限于外部声明和直接调用。variadic 函数定义、间接调用与函数地址见 C4c；`TUIR → C` 后端显式拒绝 variadic。
- LLVM 直接调用打印显式函数类型 `call T (params, ...) @f(...)`，保证 Darwin AArch64 的可变实参走栈；字符串字面量由 builder 解码 C 转义后物化字节。
- 验收：`c2_variadic_printf_matches_clang_c`（O0/O2 对 clang 参照的 exit/stdout/stderr）；`round_trips_variadic_declarations_and_promoted_extras`（roundtrip 与未提升实参/间接调用/定义/0.2 文本的显式拒绝）。

C2c 已实现（2026-11-16，契约：`tuir_spec.md` §8.13）：

- enum 不进入 TUIR 类型：tag、typedef 别名与 `enum Tag *` 按底层整数解析（C23 固定底层类型优先，否则按枚举值选 `c_int`/`c_uint`/`c_long`）；枚举量引用降为 `int.const`，不发射任何 enum 声明或全局。
- 主 TU 与头文件 enum 同一路径；未引用枚举完全不出现在 `-emit-tuir`；依赖 `sizeof` 的未折叠枚举量保持未建模并报错。
- 头文件自解析改为跟随 TU 的 `-std` 方言：此前固定 C17，一个 C23 `enum E : T` 会让整个头文件索引失效。
- 验收：`c2_enum_constants_and_types_match_clang_c`（O0/O2 对 clang C23 参照；常量类型、enum 形参/局部、未引用 enum 不泄漏、roundtrip）；`enum_common_type_follows_c23_range_rules`。

C2d 已实现（2026-11-16，契约：`tuir_spec.md` §8.14）：

- 新增 `Type::Opaque(tag)`（`tuir 0.4`）：只携带 tag 身份，仅可作为指针 pointee（`ptr<opaque "FILE">`）；`FILE` → `struct __sFILE` 的 typedef 链因此可解析，按值使用、解引用、成员访问与 opaque alloca 均显式拒绝。
- 头文件 `extern` 对象按引用 lower 为 `extern @gN "name"`（如 `__stdoutp`）。C-header 宏表达为头文件宏表（`HeaderDeclarations.macros` → builder）：`stdout` 别名 `__stdoutp`、`errno` 的 `(*__error())` 直接 lower；其余宏形状（`EOF` 等常量）引用时报显式能力错误，不猜值。
- 验收：`c2d_external_objects_and_opaque_streams_match_clang_c`（O0/O2 对 clang C23 参照；`tuir 0.4`、`opaque "__sFILE"`、`__stdoutp` 为 `ptr<opaque>` 外部对象、`__error` 外部声明、宏名不泄漏、roundtrip）；`c2d_opaque_and_macro_rejections_are_explicit`。

C2e 已实现（2026-11-16，契约：`tuir_spec.md` §8.15）：

- 头文件 `static` 函数（含 `static inline` 定义）在 C 路径随头文件文本内联；TUIR 只登记名字，任何引用报 `requires inline compilation` 显式能力错误，绝不发射外部符号或与同名 extern 混淆。（C5b 已改为按引用编译为 internal 定义，见 §8.24；本行保留为 C2e 历史记录。）
- 头文件属性按名字惰性分类：诊断/优化/内联提示（含文档化的 `noreturn` 例外）可忽略；ABI 相关（`vector_size`、`pass_object_size`、`ms_abi`…）与未知拼写按 §3.6 报带名字的能力错误。C23 `[[...]]` 与 GNU `__attribute__` 同规则；参数属性单独报告。
- 外部函数声明允许函数指针形参（`qsort` 比较器、`pthread_create` 入口），text 类型表出现 `func(...) -> ...`，LLVM 打印 `ptr`；TUIR verifier 白名单相应放开 `Type::Function(_)` 形参。
- 验收：`c2e_header_static_and_attributes`（C 路径 O0/O2 对 clang 参照的 `static inline` 差分；属性声明 extern 化且不泄漏；static inline/static 原型/`vector_size`/参数 `pass_object_size`/未知拼写各自显式拒绝且不产出 `.tuir`）；`c2e_extern_function_pointer_parameters`（`qsort` O0/O2 对 clang 参照，roundtrip 与 verifier）。

C2 完成状态：

- C2a–C2e 打通 p1/p2/p3/p6 的声明入口（p4 的头部布局由 C3a 覆盖）；`-emit-tuir` 中 extern 声明与调用签名精确、未引用声明不发射、`tuzo_llvm_backend` 生成的 LLVM 声明可由 clang 接受。
- 后续头文件声明建模（数组值语义、聚合初始化器、union/位域、全局数据）统一在 C3 其余子切片逐一切片冻结。

### C3 — 头部聚合/布局 + 数组/union/位域/全局数据

C3a 已实现（2026-11-16，契约：`tuir_spec.md` §8.16）：

- 头文件中完整可建模的 struct 定义按其真实布局导入（与主 TU 同名 tag 时主 TU 定义优先）；无完整定义或不可建模的 tag 继续沿用 C2d 的 opaque 指针规则。
- 新增 `Type::Array { element, length }`（`tuir 0.5`，text `array<N, %tM>`）：C3a 仅允许作为 struct 字段（`struct stat` 的 `__int64_t st_qspare[2]`），长度为正常量、元素为更早的完整值类型；LLVM 为 `[N x T]`，TUIR→C 后端显式拒绝。数组对象、退化、下标与初始化器属 C3b。
- 带 GNU `__asm("...")` 标签的头文件声明（如 `stat$INODE64`）由解析器消费并丢弃；实测 `_stat` 兼容别名链接成立，asm 标签建模留待 C5。
- 验收：`c3a_header_stat_layout_matches_clang`（p4：O0/O2 对 clang C23 参照；`tuir 0.5`、`struct "stat"` 18 字段、`st_qspare` 为 `array<2, c_longlong>`、`stat` extern 精确；按 TUIR 类型表计算的 `sizeof(struct stat)`、`offsetof(st_size)`、`offsetof(st_qspare)`、`sizeof(struct timespec)` 与 clang 运行输出逐一相等；roundtrip 与 verifier）；`c3a_header_aggregate_rejections_are_explicit`（union 字段、位域字段、柔性数组字段、符号长度数组字段按值引用时各自报具名错误且不产出 `.tuir`）。

C3b 已实现（2026-11-16，契约：`tuir_spec.md` §8.17）：

- `Type::Array` 从“仅字段布局”扩展到**局部数组对象 + 退化 + 数组形参**：`int a[3]; a[i] = …; sum(a, 3); s.a[i]` 与多维逐级下标同模型可用。
- 新增 `Instruction::ArrayDecay`（`tuir 0.6`，text `%v = array.decay %addr`）：操作数 `ptr<array<N,T>>`、结果 `ptr<T>`，LLVM 为 `getelementptr inbounds [N x T], ptr %addr, i64 0, i64 0`；数组实际 load/store 由 verifier 拒绝，TUIR→C 后端显式报 unsupported（C 后端仍冻结在已验收切片）。
- 形参 `int a[3]` / `int a[][3]` 按 C 6.7.6.3p7 调整为 `int *` / `int (*)[3]`，签名中永不出现数组类型；`AstType::from_cst_type` 丢弃数组形状的既有行为不改（checker 依赖它），builder 在 `param_cst_type` 中按 subtype 链恢复数组面。
- 解析器的数组后缀链是 C 维度顺序的逆序（`int m[2][3]` 存为 `{3, {2, int}}`）；builder 的 `field_type_id` 统一按 C 顺序重建 `array<2, array<3, c_int>>`，C3a 的多维 struct 字段一并受益。
- 拒绝面保持具名：整数组赋值、`sizeof`/`_Alignof` 数组操作数（数组初始化器与 `static` 局部数组已由 C3c 打开）。
- 验收：`c3b_local_arrays_and_decay_match_clang`（局部 `int`/`char` 数组、数组字段下标、退化传参、`int a[][3]` 形参与多维逐级下标；O0/O2 对 clang C23 参照；`tuir 0.6`、`array.decay`、数组 `alloca`、形参为 `ptr<T>`、C 后端显式拒绝、roundtrip 与 verifier）；`c3b_array_rejections_are_explicit`（四类具名错误且不产出 `.tuir`）。

结构体函数指针字段（仅布局，用户点名不可遗漏的切片）已实现（2026-11-16，契约：`tuir_spec.md` §8.18）：

- 主 TU 与头文件导入都允许 `Type::Function` 字段按目标指针大小进入 struct 布局；`(void)` 形参表按 C 6.7.6.3p10 归一为空参数。文本格式无新增，LLVM 将函数指针字段降为 `ptr`。
- 仅布局：字段读/写/取址/调用在 builder 报 `function-pointer struct fields are layout-only`，不产出 `.tuir`；含函数指针字段的 struct 仍可按字段读写其它标量。
- 解析器把 `is_array` 与 `is_fn_ptr` 放在同一 AST 节点（`int (*fns[2])(void)`，其 `subtype` 是函数返回类型）：`field_type_id` 将其还原为 `array<N, func<...>>` 供检测，避免静默退化成 `array<N, int>`；struct 字段、局部对象、形参与头文件导入各自具名拒绝。
- 头文件 `struct __sFILE` 因此完整导入（20 字段，`FILE *` 指向真实布局），`struct __sFILEX` 保持 opaque；union、位域、柔性数组与函数指针数组仍走 C2d identity-only 规则。
- 验收：`fnptr_struct_fields_layout_matches_clang`（O0/O2 clang 差分 + `sizeof`/`offsetof` 差分 + roundtrip/verifier + C 后端拒绝）、`fnptr_struct_field_rejections_are_explicit`；C2d 的 `FILE` 用例随能力提升更新。

C3c 已实现（2026-11-17，契约：`tuir_spec.md` §8.19）：

- 主 TU 文件作用域对象（定义、暂定定义、`extern`、`static`）与函数内 `extern` 声明进入 TUIR；`_Thread_local`（全局与静态局部）由 `thread_local` 标记，LLVM 走 `llvm.threadlocal.address.p0`。
- `GlobalItem` 增加 `F32`/`F64`/`Aggregate`，文本升至 `tuir 0.7`；静态初始化器为常量表达式求值（整数/浮点/地址重定位），聚合初始化支持嵌套、designated、字符串数组与无长度数组推断，未提及成员零填充。
- 局部聚合/字符串数组初始化为逐项 store（含函数指针字段的 null 零填充）；静态局部对象变为内部全局，仅接受常量初始化器。
- 明确拒绝动态静态初始化、地址算术/字段地址重定位、brace elision、VLA 初始化与头文件 `static` 对象；TUIR→C 后端继续拒绝全局数据。
- 验收：`c3c_static_globals_and_initializers_match_clang`（O0/O2 对 clang C23 参照；`tuir 0.7`、roundtrip、verifier、C 后端拒绝）、`c3c_initializer_rejections_are_explicit`；C2d/C3b 用例随能力提升保持全绿。

C3d 已实现（2026-11-17，契约：`tuir_spec.md` §8.20）：

- union 成员访问（同一基址，成员偏移 0）、位域读写（`BitfieldLoad`/`BitfieldStore`，有符号扩展，零宽匿名位域）、`struct __attribute__((packed))`、结构体/字段 `aligned(N)`、柔性数组成员（`array<0>` 末字段，仅贡献偏移/对齐）与嵌套/匿名 aggregate 的完整布局。
- `Type::Struct` 增加 `is_union`/`packed`/`align`，`StructField` 增加 `bit_width`/`align`；文本升至 `tuir 0.8`。布局由唯一的 `tuir::layout` 引擎回答，builder/verifier/LLVM 共用；LLVM 对非平凡聚合发射显式填充骨架并用字节偏移 GEP 取址。
- 静态初始化器支持 union 成员选择、具名位域与嵌套聚合（含匿名聚合整体花括号初始化）。省略的结构体成员零初始化，静态非空 FAM 显式拒绝。
- 明确拒绝位域取址、越界位宽、FAM 非末字段或位于 union、匿名成员非聚合类型。
- 验收：`c3d_aggregates_match_clang_layout_and_output`（O0/O2 运行 + `sizeof`/`_Alignof`/`offsetof` 与 clang 及布局引擎逐项差分、`tuir 0.8` roundtrip/verifier、C 后端拒绝）、`c3d_layout_rejections_are_explicit`、`c3d_header_aggregates_are_modeled`；C3a 的头文件拒绝用例随能力提升收窄为仅符号长度数组。

C3 其余范围：

- C3 已全部完成；后续按 C4–C6 继续。
- 验收：p4（已过）；`zlib` 的 `z_stream`/`gzFile` 初始化与调用；`sqlite3` 句柄/结构体声明；布局与 clang `sizeof`/`offsetof` 差分。

### C4 — 按值聚合 ABI + va_list + 控制流补齐

**状态（2026-11-18）：C4a 控制流与表达式补齐已冻结并实现（`tuir_spec.md` §8.21）；C4b 按值聚合 ABI 已冻结（§8.22）并实现、验收通过；C4c variadic 定义、`va_list` 与聚合 variadic 实参/取参已冻结（§8.23）并实现、验收通过（独立手写 Clang C oracle，O0/O2）。C4 整体完成。C5 能力边界已冻结（§8.24：C5a 篱笆、C5b header static inline、C5c `_Atomic` 标量子集、C5d CoreFoundation）；C5a、C5b 的实现与复审状态见下节。C5c 细则已冻结。**

范围：

- struct/union 按值传参/返回的 arm64 Darwin ABI（HFA 走向量寄存器、整数 coercion、sret/间接指针），由后端按 target 与布局唯一推导（§8.22）。
- variadic 函数定义、直接调用、带原型的 variadic 函数地址及间接调用、`va_list` 指令（Darwin arm64 LLVM，C4c 文本要求 `tuir 0.9`）。固定契约见 `tuir_spec.md` §8.23。默认实参提升沿用 C2b；聚合 varargs 使用独立于 §8.22 固定参数的 Darwin variadic ABI 分类，未经 Clang oracle 覆盖的聚合形状保持拒绝。
- `switch`/`goto`/label/`do-while`/逗号/`++/--` 等剩余 C 语句与表达式。
- 函数指针/variadic 函数指针的完整类型与调用。
- 验收：按值聚合 C↔Tuzo 差分；`switch`/`goto` 回归；`pthread` 回调、`qsort` 比较器、`atexit`。

### C5 — 头文件 inline/属性/原子/扩展能力边界

**状态（2026-11-19）：§8.24 契约已冻结；C5a 专项验收通过（具名能力拒绝、无静默降级，主 TU 即时 / 头文件惰性）；C5b 主验收通过（header static/static inline 按引用编译为 internal 定义、`tuir 0.10`、惰性可达闭包、体/引用双位置诊断），复审发现的三项缺口已于 2026-11-19 修复并补测：同一 TU 的重复 header static 定义与 header static/主 TU 同名冲突改为在头文件合并时诊断（两处位置），真实 C `.h` 的 C5a `declared at` 改用 header `SourceMap`，reader 恢复接受旧版 internal 函数文本（printer 仍输出 `0.10`）。详见 §8.24。C5c `_Atomic` 标量 `seq_cst` 子集与 C5d CoreFoundation/`CFSTR` 子集已实现，并通过 Darwin arm64 上 `-O0` / `-O2` 的独立 Clang C 差分；C5c 另通过 LLVM 后端专项、TUIR 往返与 verifier 测试。SDK 路线下一阶段为 C6。**

范围：

- 头文件 `static inline` 函数按引用编译（C5b，已实现：惰性可达闭包、internal 定义、`tuir 0.10`），仅声明无体的 static 与体内越界能力具名拒绝。
- `_Atomic` 访问语义、vector types、`_Complex`、`_BitInt(N)`、内联汇编、`__builtin_*` 的 capability 清单（C5a 篱笆；`_Atomic` 标量 seq_cst 子集由 C5c 开放，`tuir 0.11`）。
- CoreFoundation C 子集（`CFSTR` 的 builtin/常量字符串边界、CF 类型与函数）作为独立验收块（C5d）。
- 未建模能力必须在 TUIR 入口以 `file:line: capability` 拒绝，不允许 passthrough；主 TU 即时拒绝，头文件声明惰性拒绝（使用点 + 声明点）。

### C6 — SDK 验收工具与 CI

范围：

- `tests/sdk/` 语料：每个程序含源码、clang 参考输出、期望 stdout/exit；仅用 TUIR 路径构建。
- `-emit-tuir --header-report`：头文件声明建模率与 unsupported 清单。
- 专项 runner 接入 `test_all.sh -j8` 与既有 multi_tu/EH/ARC 基线。
- L2 真实项目验收脚本。

## 6. C1 冻结结论

C1 于 2026-11-16 冻结，规范文本在 `docs/plans/tuir_spec.md` §8.10。选择先冻结 C1 的理由：

- 它不依赖头文件导入的架构改动，风险最低；
- `p3`（浮点）与所有后续算术都依赖它；
- C1 的类型/指令 schema 一旦定下，C2-C4 只需增量扩展，避免反复改类型表；
- 标量函数可先由 C harness 做差分，不必等 `printf` 头文件导入。

冻结后的最小 schema（摘要，细节见 §8.10）：

```text
类型：bool
      c_char/c_schar/c_uchar, c_short/c_ushort, c_int/c_uint,
      c_long/c_ulong, c_longlong/c_ulonglong
      c_float/c_double/c_longdouble
      i8/i32/i64（legacy 机器有符号，非 C 源类型）
指令：add/sub/mul sdiv/udiv srem/urem shl/ashr/lshr and/or/xor not/ineg
      cmp.{eq,ne,slt,sle,sgt,sge,ult,ule,ugt,uge}
      fadd/fsub/fmul/fdiv/fneg fcmp.{eq,ne,lt,le,gt,ge}
      int.const/float.const int.convert fp.convert int.to_fp fp.to_int fp.to_bool
      size.of/align.of
```

已解决的原待决策项：

1. **整数源类型**：采用 §8.5 的 C kind/rank 身份，不采用定宽 `Int { bits, signed }`；机器 `iN` 仅服务 v0.1 与对象 ABI。
2. **`long double`**：arm64 等同 binary64，开放值语义；x86_64 仅布局/`sizeof`，值/常量/算术/转换全部 capability error。
3. **`_BitInt(N)`/`i128`**：不进 C1，留到 C5 能力边界。
4. **格式版本**：C1 使用 `tuir 0.2`，reader 继续接受 `0.1`。

## 7. 待决策项

1. ~~C2 头文件声明导入的精确声明模型~~：已定——extern 函数按引用 `declare`（§8.11），enum 常量与 enum 类型按底层整数（§8.13）；外部对象与 opaque tag 仍待 C2 剩余切片。
2. ~~C2 variadic 调用与 C 默认实参提升的 TUIR 表示~~：已定（§8.12，`FunctionType.variadic` + 默认实参提升，`tuir 0.3`）。
3. 头文件未引用声明：建议“登记但不 lower，允许 unsupported 报告”，需确认 L3 的严格度。
4. C2 的头部属性白名单：`noreturn/nonnull/returns_twice/packed/aligned` 哪些首期进入语义。
5. L2 真实项目选型（zlib 客户端 / sqlite3 客户端 / 自写文件工具）。
6. CoreFoundation 的归属（C5 还是独立后续计划）。
