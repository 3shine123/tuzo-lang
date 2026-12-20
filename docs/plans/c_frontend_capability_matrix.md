# C 前端能力矩阵（步骤 0 取证）

> 取证日期：2026-11-12（C23 nullptr 行与 C23 固定底层类型 enum 行按 2026-11-13 取证；Alignas 行按当前工作树近期测试更新；其他行仍沿用 2026-11-11 取证，须按阶段复核）。2026-11-14 新增 golden 用例 `54_c23_attributes`–`62_c23_constexpr` 与 C23 `constexpr` / `typeof_unqual` 行，各行“证据”列已补路径。此文记录当前工作树观察到的行为，不是完整 C 兼容声明。能力状态来自源码路径、现有测试和最小探针；`tuir` / `llvm` 列描述各项能力在对应后端的实际覆盖，不能将“无”解释为仓库不存在后端。当前普通 LLVM 原生路径为 TUIR → LLVM；C99/C23 列描述生成 C 适配路径。
>
> 状态约定：`是` = 有源码/测试或本次探针支持；`部分` = 有明确限制或语义链不完整；`否` = 未见实现或探针失败；`丢失` = 能解析/接受但生成物中语义被丢弃；`未验证` = 本次未执行行为探针；`N/A` = 不属于该阶段职责。

## 总览

| 能力 | parsed | semantic | c99 | tuir | llvm | passthrough | test / probe |
|---|---|---|---|---|---|---|---|
| 普通静态位域初始化 | 是 | 部分，TUIR 按已支持的标量常量求值和隐式转换规则处理，拒绝非常量初值 | 由 C 编译器处理 | 是，覆盖文件作用域、静态局部和 union 成员选择 | 是，按位宽截断并按共享布局打包 | 否 | `c3d_static_bitfields_match_clang`、`c3d_layout_rejections_are_explicit` |
| object/function/variadic 宏、`#`、`##`、`#if` | 是 | 预处理展开 | 是 | 无 | 无 | 否 | `cargo test --workspace`；`tests/golden/38_macros/{macros_test,macro_edges,multiline_call}.tuzo` 运行成功；`01_macros.tuzo` 转译并运行成功 |
| `#include` 系统头 | tuzoc 不解析头文件 | 仅外部 typedef 名称探测 + builtin/形状回退 | 是，头文件原样交给 C 编译器 | 否 | 否 | 是 | `02_types.tuzo` 在启用和 `TUZO_NO_CTYPE_PROBE=1` 两种模式下都运行成功（stdout `9`） |
| C23 `#elifdef` / `#elifndef` | 是；指令名按完整标识符匹配（`#elifdefX` 不是 `#elifdef`），与 `#elif` 共用条件栈，操作数不宏展开 | 预处理层实现；`#elifdef NAME` ≡ `#elif defined(NAME)`；操作数缺失/非标识符按 clang 措辞诊断，仅在被处理时校验（跳过组与已命中分支后不诊断）；无警告通道，C17 下也接受（clang 仅 `-Wc23-extensions`） | 是，条件指令不进生成 C，只展开选中分支 | 无 | 无 | 否 | `crates/preprocessor/src/c_headers.rs` 的 `c23_conditional_branches_match_in_headers_and_tuzo_source`、`c23_conditional_operands_are_diagnosed_like_clang`、`conditional_directive_names_are_whole_identifiers`；Clang 21 `-std=c23` 探针与取证见 `docs/plans/c23_conditional_directives_evidence.md`；golden `tests/golden/59_c23_conditional_directives/` |
| typedef、函数指针、嵌套声明符 | 是 | 部分；typedef 环境存在作用域限制 | 是 | 否 | 否 | 否 | `02_types.tuzo` 的 block typedef shadow、函数指针返回与调用运行成功；file-scope `static` 函数现保留内部链接，双 TU 同名 helper 探针通过 |
| struct/union/enum、bit-field、packed/aligned | 部分 | 部分；layout crate 覆盖常见布局 | 部分 | 否 | 否 | attribute 文本部分保留 | `05_layout.tuzo`：普通 bit-field struct 正常；packed aggregate 的 attribute-before-tag 与 packed/aligned 组合已覆盖 parser/layout 单测，`struct __attribute__((packed))` 运行探针（`sizeof == 5`）通过；typedef aggregate 的端到端生成仍需 probe 验证 |
| `volatile` | 是，CST/AST 各类型层级有表示 | 是，CST→AST→elaborator 保留基础类型与指针层限定符 | 是 | 否 | 否 | 否 | `15_volatile_levels.tuzo` 覆盖 `volatile int`、`int * volatile`、`volatile int *`、组合及多级指针；生成 C 经 Clang syntax check 通过 |
| `_Atomic` | 是；`_Atomic(type)` wrapper 与 `type _Atomic` qualifier 分层保留，指针层级及 `_Atomic(...)` 内数组后缀已覆盖 | 部分；已实现 array/qualified/atomic/incomplete/function applied-type 诊断（参照 Clang `BuildAtomicType`），原子访问/内存序语义未实现 | 是，合法拼写透传给 C 编译器 | 否 | 否 | 仅类型拼写 passthrough | ASCII `atomic_forms.tuzo` 覆盖五种类型/指针层级，`crates/tuzoc/tests/atomic_applied_types.rs` 覆盖拒绝/接受形式；生成 C 经 Clang C11 编译；这不代表原子操作语义由 tuzoc 实现 |
| designated initializer、compound literal | 是 | 有节点和 checker 路径 | 是 | 否 | 否 | 否 | `02_types.tuzo` 的 designated compound literal 运行成功 |
| GNU statement expression | 是 | 部分 | 是 | 否 | 否 | 否 | `04_stmt_expr.tuzo` 运行成功；生成 C 为 `({ int t = 2; (t * 3); })`，结果值链已修复 |
| VLA | 普通变量、数组指针声明、数组形参、块作用域数组 typedef 和 `sizeof` 数组类型名保留长度表达式及源码范围 | 部分；TUIR 检查整数长度、自动存储和控制流入口 | 是 | 部分；支持自动局部数组、局部 `T (*p)[n]`、形参入口长度求值、`sizeof` 类型名的多维运行时长度求值，以及块作用域数组 typedef 捕获和复用长度 | 部分；LLVM 支持数组形参及显式行指针形参的运行时行宽。同步、无 checked EH 运行时的 LLVM 路径支持 typedef 别名链、`sizeof`、自动数组对象和行指针。局部变长行指针可包含定长内层数组，兼容的变长行指针可相减 | 默认 C 管线在函数定义、typedef 和 `sizeof` 类型名中发射长度表达式 | `13_vla.tuzo`、`c3b_local_vla_matches_clang`、`c3b_variable_row_pointers_match_clang`、`c3b_array_parameter_bounds_match_clang`、`c3b_variable_row_parameters_match_clang`、`c3b_sizeof_vla_type_matches_clang`、`c3b_vla_typedef_matches_clang`、`c3b_variable_row_difference_matches_clang`、`c3b_local_variable_rows_with_fixed_inner_arrays_match_clang` |
| `va_arg` / `<stdarg.h>` | 是，include 透传 | 部分 | 是 | 否 | 否 | 部分 | `14_va_arg.tuzo` 运行成功；`va_list/va_start/va_arg/va_end` 原样输出 |
| Blocks `^` 与 block pointer | 是 | 部分；无显式 capture model | 是 | 否 | 否 | 否 | `09_blocks.tuzo` 运行成功；`__block` 生成 byref struct，普通捕获仍由生成 C 里的 clang `^` 完成 |
| `__block` | 是 | 部分；未见独立 byref 语义检查 | 是 | 否 | 否 | 否 | 同 `09_blocks.tuzo`；现有四个 `tests/block_*.tuzo` 均可转译 |
| `typeof` / `__auto_type` | 部分/形状回退 | 部分/无 | 原拼写透传给 C | 否 | 否 | 部分 | `08_typeof.tuzo` 运行成功；生成 `__typeof__(x) y`，类型语义未进入 tuzoc |
| `auto` 类型推导 | Tuzo 各方言支持；纯 C 只在 C23 启用对象推导；显式类型的 `auto` 仍是存储类别 | 共享 checker 在 ARC 前推导并写回 AST；Tuzo 另支持函数和实例/类方法结果；尚未完成 C23 一致性验证 | 已有生成显式类型的回归覆盖 | 使用前端推导后的类型 | LLVM 模式矩阵已有运行测试 | 否（非透传） | `crates/tuzoc/tests/autotype.rs` 的 `llvm_auto_language_modes`；模式矩阵见 `docs/plans/autotype_design.md` |
| `_Generic` | 是；CST/AST 保留控制表达式与关联列表（`type-name : expr` / `default : expr`），关联类型支持指针、struct/union 与函数指针 | 部分；按 Clang 同文拒绝重复 `default` 与完全相同类型名的关联；完整 C 类型兼容性（typedef 别名、`signed int` 与 `int`）交由生成 C 的编译器判定 | 是，`_Generic(...)` 原样发射，控制表达式不求值（6.5.1p3）由 C 语义保证 | 否 | 否 | 是（C11 语法透传） | `crates/parser/tests/generic_selection.rs` 5 项、`crates/tuzoc/tests/generic_selection.rs` 4 项通过；`tests/standalone/generic_selection_test.tuzo` 运行输出 `int long double other char` / `10 42 0` / `1 2` |
| `restrict` | 是，CST/AST 各指针层有 `is_restrict`；参数数组括号内限定符按 C99 6.7.5.2 退化为限定指针 | 是，按 C99 6.7.3p2 只允许指针类型，并拒绝函数指针与数组 typedef（参照 Clang 探针）；括号限定符只允许最外层 | 是，合法拼写透传（`int * restrict`、`int (*restrict a)[3]`） | 否 | 否 | 是 | `07_restrict.tuzo` run 成功；`crates/tuzoc/tests/restrict_qualifiers.rs` 覆盖指针接受、非指针/函数指针拒绝、数组参数接受与原型外/非最外层拒绝；`crates/parser/tests/restrict_types.rs` 覆盖层级；`crates/parser/tests/restrict_array_params.rs` 覆盖 `[restrict]`、`[static restrict N]`、`[restrict static N]`、`[restrict][N]`、`[restrict *]` |
| `_Alignas` / `_Alignof` | 是；`_Alignas(type-name\|constant-expression)` 作为声明说明符在基类型前/后及 struct 字段解析；指针星号后的声明符位置报语法错误；`_Alignof` 复用 `Alignof` 关键字 | 部分；拒绝 typedef、函数、参数、bit-field、`register` 组合；支持整型常量表达式子集、枚举常量与 typedef type-name；检查非零对齐为正 2 的幂、不得弱于已知自然对齐；自然对齐目前使用 checker 内置类型规则，尚非完整 target-aware ABI 查询 | 是，降级为既有 attribute 管线（`aligned(N)` / `aligned(__alignof__(T))`）；`_Alignas(0)` 不生成 attribute | 否 | 否 | 否 | `crates/parser/tests/alignas.rs` 覆盖指针后语法错误；`crates/tuzoc/tests/alignas.rs` 13 项覆盖常量表达式、枚举/type-name、字段、逗号声明符及约束；与 Clang C11 对照仍需扩展跨 target ABI fixture |
| C23 标准属性 `[[...]]` | 是；CST 结构化 attribute group → attribute → namespace → 参数 token tree，并解析为封闭语义集合（`StdAttrKind` 包含标准属性、布局扩展和未知项；GNU `nonnull` 仅作为 vendor 扩展处理，不是 ISO C23 标准属性）；声明、声明符、语句、标签及参数位置可解析；GNU `__attribute__` 保持独立路径 | 部分；`deprecated` 对函数和枚举项发出使用处告警（枚举项遵守同名遮蔽，覆盖 `constexpr` 初值、数组界限、`case`、`static_assert` 和枚举项初值；尚无 Clang 风格的声明注记）、`nodiscard` 丢弃结果告警、`fallthrough` 位置检查、`maybe_unused` 抑制、`noreturn` 函数适用性/参数校验及显式 return 告警、布局属性已有语义；`[[gnu::nonnull]]` 函数级与形参级、指定索引、空指针实参告警已实现；其他属性语义仍待核验 | 条件 C23：结构化属性按语义重新生成规范 `[[...]]`，布局属性进入 Tuzo 布局，tag 属性位置特殊处理；有属性的 C 输出需要 C23，无属性翻译单元可输出 C99 | 否 | 是（LLVM-native 对应非空调用诊断） | 否（结构化 + 语义化，不是 RawLine） | `crates/tuzoc/tests/c23_attributes.rs` 覆盖规范化与函数/参数级 GNU nonnull 检查；`crates/tuzoc/tests/tuir_cli.rs::c23_gnu_nonnull_parameter_attribute_reaches_native_diagnostics`；golden `tests/golden/54_c23_attributes/` |
| C23 `_BitInt(N)` | 是；C23 方言（默认）下为关键字；`-std=c17` 时是普通标识符，CST/AST 保留 `is_bitint`、折叠宽度与原始拼写，`unsigned _BitInt(N)` 与 `_BitInt(N) unsigned` 两种顺序均接受 | 部分；宽度按 6.7.3.1 要求整数常量表达式，unsigned N≥1、signed N≥2，拒绝与其它类型说明符组合，并按目标 `BITINT_MAXWIDTH` 与 layout 建模上限 128 诊断；TUIR 标量 usual arithmetic conversions 按宽度/符号性选择结果类型，但 整数目标间的 `_BitInt` 转换按 C 整数转换规则接受（不是不兼容类型错误） | 否，C99 无对应拼写：`_BitInt(N)` 显式透传；layout crate 对 N≤128 建模 | 是；TUIR 整数类型和 usual arithmetic conversions；覆盖 arithmetic `_Generic` 类型检查 | 是；LLVM backend 发射 TUIR bit-width 整数 | 是（显式透传，非降级） | parser/tuzoc 测试及 `tuir_cli::c23_bit_precise_literals_and_file_scope_typeof_unqual`：六组 `_Generic` 转换结果与 Clang 23.1.5 arm64 一致；布局探针见 `docs/plans/c23_bitint_evidence.md` |
| C23 `nullptr` | 是；C23 方言（默认）下为关键字；`-std=c17` 时是普通标识符，CST/AST 有独立 `Nullptr` kind（载荷 0），类型由 elaborator 附加为 `nullptr_t` 标记 | 部分；按 6.3.2.3p2 只允许到指针（含 Block/函数指针）与 `_Bool` 的转换：标量初始化/赋值/强制转换、不兼容返回值（含 `void`）、函数/Block 形参与消息发送实参按 clang 同文拒绝；无法解析的 typedef 目标与泛型 `Param` 不诊断（交给后端）；`nullptr_t` 尚不可作为类型名 | 是，降级为 C17 空指针常量 `((void *)0)`（`sizeof`、指针转换、`_Bool` 转换语义等价）；`_Generic` 控制表达式为 `nullptr` 时由 tuzoc 按 `nullptr_t`/`default` 编译期选择，避免误匹配 `void *`；无匹配关联前端报错 | 否 | 否 | 否（可证明等价降级，非 passthrough） | `crates/parser/tests/c23_nullptr.rs` 3 项、`crates/tuzoc/tests/c23_nullptr.rs` 6 项（含 clang 差分 fixture 与转换族诊断）；Clang 21 探针与边界见 `docs/plans/c23_nullptr_evidence.md`；golden `tests/golden/57_c23_nullptr/` |
| C23 固定底层类型 enum（`enum E : T`） | 是；C23 方言（默认）解析 `enum E : T` / `enum E : T { … }` / `enum : T { … }`，且定义后可跟逗号分隔的对象声明符；CST/AST 保留底层类型与来源 span；匿名枚举对象用来源偏移构成的合成 tag 保留枚举类型身份；enum 定义组尾随对象声明被展开为同作用域 sibling，覆盖逗号链与 block shadow；纯非固定 enum forward 声明跟踪用于后续 fixed/nonfixed 一致性诊断；`-std=c17` 时按方言要求明确拒绝并恢复 | 部分；按 6.7.3.3 校验底层类型（拒绝 `_Atomic`/`_BitInt`/非整数，去 `const`/`volatile`）、常量值补码范围、独立声明形式、重复声明底层类型一致性与固定/非固定混用；枚举常量按底层类型建模，ABI 进入 layout（size/align）；typedef 底层类型递归解引用本地 file-scope 别名；未知的外部 typedef 按整数信任（宽度未知）；枚举定义组的 trailing variables 扩展到同一作用域并保持 block shadow | 显式透传：生成 C 保留 `enum E : T`，`-std=c23` 时后端同样以 C23 编译；底层类型若为本地 typedef 则展开为其整数拼写 | 否 | 否 | 是（显式透传，非降级） | `crates/parser/tests/c23_enum.rs` 7 项、`crates/tuzoc/tests/c23_enum.rs` 8 项（新增 anonymous/named enum trailing declarators 与 shadowing），`crates/layout` 的 `c23_enum_layout_tests` 3 项；Clang 21 探针与边界见 `docs/plans/c23_enum_evidence.md`；golden `tests/golden/58_c23_enum_underlying/` |
| C23 词法：二进制常量、数字分隔符、`u8` 字符常量 | 是；C23 方言（默认）识别 `0b`/`0B`、数字序列内的 `'` 与 `u8'c'`；CST 保存折叠后的数值/字符值，`u8'c'` 预置 `unsigned char` 类型；非法拼写产生 `InvalidNumber`/`InvalidCharConstant` token，由 parser 在完整拼写 span 上报诊断 | 部分；`u8'c'` 按 `unsigned char` 建模（尚无独立 `char8_t`），分隔符只校验“位于同一数字序列两数字之间”，非 ASCII UTF-8 c-char 与 `u8` 字符串不在范围 | 是，降级为 C17 合法拼写（`0b1010'0101`→`165`、`1'234.5`→`1234.5`、`u8'c'`→`(unsigned char)'c'`）；非法拼写前端拒绝，无 passthrough | 否 | 否 | 否（数值折叠 + 可证明等价降级） | `crates/lexer/src/lexer.rs` 5 项、`crates/parser/tests/c23_lexical.rs` 5 项、`crates/tuzoc/tests/c23_lexical.rs` 4 项（含 clang 差分 fixture）、`crates/preprocessor` 的 `if_accepts_c23_binary_constants_and_digit_separators`；Clang 21 探针与边界见 `docs/plans/c23_lexical_evidence.md`；golden `tests/golden/56_c23_lexical/` |
| C23 `constexpr` | 是；C23 方言（默认）下为关键字；`-std=c17` 时是普通标识符，CST/AST 变量声明保留 `is_constexpr`，说明符可位于基类型前后，逗号声明链逐 declarator 校验 | 部分；按 6.7.2p2/p5/p6 实现对象位置（函数/形参/成员/typedef 拒绝）、隐含 `const`、常量初始化器子集、空指针初始化器规则、`extern`/`_Thread_local`/`volatile`/`_Atomic` 组合拒绝，并登记整型常量供后续声明引用；checker 与 TUIR 共用数值精确表示规则，checker 对已知标量字面量及由 32 位 `int` 或 `unsigned int` 的字面量、已求值命名 `constexpr` 绑定组成的 `+ - * / %` 表达式，按通常算术转换求值，再沿 brace elision/designator/comma-declarator 定位目标子对象并诊断；可直接读取同一翻译单元中已求值的命名标量 `constexpr`，按词法作用域处理遮蔽和 `for` 退出；未知表达式保持静默；TUIR 路径支持从已求值对象读取成员和定长数组元素；前端有 `__LONG_WIDTH__` 时按目标宽度检查 `long`，已与 Clang 对照 LP64、LLP64、ILP32；这不代表 TUIR 支持跨目标输出。此整数求值子集尚未覆盖窄类型提升、更宽的整数等级或 `_BitInt` 运算。完整常量表达式与翻译期浮点环境仍有缺口 | 生成 C 保留 `constexpr`，显式 `const` 落入基类型（`constexpr const char *p`），以 `-std=c23` 编译 | 部分；覆盖全局、自动局部和静态局部标量与花括号聚合初始化。支持从同类型已求值对象或子对象复制 struct/union、静态 constexpr 位域、union 指定非首成员；诊断直接写入 constexpr 对象及其成员和数组元素 | 部分；发射已求值的全局初始化器和局部常量存储 | 生成 C 路径保留 `constexpr`；TUIR LLVM 路径发射求值结果 | `crates/parser/tests/c23_constexpr.rs`、`crates/tuzoc/tests/c23_constexpr.rs`；`crates/tuzoc/tests/tuir_cli.rs` 的 `c23_constexpr_aggregate_subobjects_match_clang` 用独立 Clang C23 对照 LLVM `-O0` / `-O2` 与拒绝用例；范围见 `docs/plans/c23_constexpr_evidence.md`；golden `tests/golden/62_c23_constexpr/` |
| C23 `typeof_unqual` | 是；C23 方言（默认）下为关键字，`typeof_unqual` / `__typeof_unqual` / `__typeof_unqual__` 与 `typeof` 共用原始拼写捕获，并进入所有声明/类型起始关键字集合 | 部分；共享 checker 在普通变量赋值时检查已解析的 `typeof` 限定符：`typeof` 保留 `const`，`typeof_unqual` 去除操作数顶层 CVR（保留外层显式限定符）。赋值检查覆盖表达式及文件作用域 typedef。按 6.7.3.6p3 拒绝直接指定位域的 `typeof` / `typeof_unqual` 操作数（也适用于 C17 下既有的 `__typeof__` 扩展，不改变关键字识别），覆盖已解析的匿名成员、字段与参数声明、函数指针参数、typedef、cast、`sizeof` 类型名及 `_Generic` 关联类型；不拒绝由位域计算出的值。共享 checker 在声明处绑定 `typeof` / `typeof_unqual` 的块作用域 typedef 类型名操作数，已验证标量别名、别名链和遮蔽；parser 按最近声明区分块内普通变量、普通函数形参与 typedef，并在复合块和 `for` 退出时恢复外层分类；枚举常量与复杂形参声明符的完整普通名字空间、VLA 操作数求值及完整嵌套类型名覆盖仍有缺口 | 显式透传：生成 C 原样发射 `typeof_unqual(...)`，依赖 `-std=c23` 后端 | 部分；支持已建模的标量和定长数组 `typeof`，块作用域非 volatile 整数、浮点、`bool`、`nullptr_t` 别名在声明处降低；内层标量别名遮蔽外层数组别名；直接引用（含括号）的 VLA 对象可用于声明新的自动数组，沿用已捕获的多维长度且不共享存储；VLA 行下标及已解析的变长指针表达式求值一次，非变长操作数不求值；自动局部声明支持 VLA 类型名、VLA typedef 和指向 VLA 的类型名，逗号声明共享已捕获的类型；支持在 VLA 类型外再加普通指针或完整数组维度，指向 VLA 的指针可作为定长或变长数组的元素，并保留目标行宽；外层长度先于 `typeof` 操作数或内部类型名长度求值，已与 Clang 差分验证；自动局部声明支持最外层指针的 `volatile`，原生差分用例验证运行行为和 LLVM volatile 读写；嵌套 volatile 限定及其他类型名上下文仍待实现 | 部分；发射已解析的类型 | 生成 C 路径保留原始拼写；原生路径降低已支持的子集 | `crates/parser/tests/c23_constexpr.rs`、`crates/tuzoc/tests/c23_constexpr.rs`；`crates/tuzoc/tests/tuir_cli.rs` 的 `c23_local_typeof_pointer_and_array_declarators_match_clang` 覆盖块级标量别名与遮蔽；golden `tests/golden/62_c23_constexpr/` |
| computed goto / `&&label` | 否 | 否 | 否 | 否 | 否 | 否 | `10_computed_goto.tuzo` parse failed |
| RawLine / pragma | 特定形式可解析 | 原始文本不做 C 语义分析 | 原位发射 | 否 | 否 | 是 | Rust codegen 测试覆盖 raw text / source-token marker；不是通用 passthrough |

## 探针发现（按严重度）

1. **`_Atomic` 类型层与 applied-type 约束已实现，原子语义未实现**。`_Atomic(type)` wrapper、`type _Atomic` qualifier 和指针层级经 CST/AST 保留并透传；checker 参照 Clang `Sema::BuildAtomicType` 拒绝 array/qualified/atomic/incomplete/function 值类型，并对 qualifier 形式按 `BuildQualifiedType` 先剥离 CV 再判定。合法拼写仍交给生成 C 中的 Clang 编译；原子访问/内存序语义不能视作 tuzoc 已实现。
2. **statement expression 已修复**。`({ int t = 2; t * 3; })` 生成 `({ int t = 2; (t * 3); })`，运行返回 0；解析与结果值链由既有回归覆盖。
3. **aggregate attribute 布局仍需扩展验证**。`struct __attribute__((packed)) Packed { ... };` 的 attribute-before-tag 丢失问题已修复并由 parser 与 clang 运行探针覆盖；packed/aligned 的其他放置形式、typedef 组合和 Darwin/Linux 布局差异仍需单独验证。
4. **Blocks 捕获部分外包给 clang**。`__block` 由 tuzoc 生成 byref struct 和 `__forwarding->__value` 改写；普通变量捕获保留为生成 C 中的 clang `^` 表达式，由最终 C 编译器捕获。`09_blocks.tuzo` 运行成功，但不能据此声称 tuzoc 已拥有完整 capture/copy/dispose 语义模型。

## 分项证据与边界

### 预处理与 include

- 宏实现位于 `crates/cpp/src/lib.rs`：object-like、function-like、variadic 宏、参数展开、stringize、token paste 与递归抑制均有实现和单测。实现是文本/字节扫描，不是完整 C token preprocessor；token paste 结果没有完整 retokenize/合法性验证。宏 definition site 没有进入 MacroDef span，调用行/列来源映射比参数 token 来源更完整。
- `#if/#elif/#else/#endif`、`defined`、`#ifdef/#ifndef`、`#undef` 在 `crates/preprocessor/src/preprocessor.rs`；表达式求值是受限 i64 evaluator，不具备完整标准整数类型/unsigned 规则。宏重定义目前未见诊断。
- `#import` 的 Tuzo 文件由 tuzoc 解析并内联；普通 C `#include` 保留给后续 C 编译器。系统头不进入 tuzoc AST。`crates/tuzoc/src/ctype_probe.rs` 通过外部 C 编译器预处理 runtime.h 与透传 include，提取 typedef 名称供 parser 消歧；它不导入声明 AST、函数签名、宏环境或布局。
- 本次 `02_types.tuzo` 在 `TUZO_NO_CTYPE_PROBE=1` 下也能运行，说明当前程序里的 `int32_t` 走非探测路径也能成立（builtin/形状回退 + clang 编译）。这不能推广为“所有系统 typedef 都已不依赖外部探测”。
- `crates/codegen/src/codegen.rs` 在生成 C 的 include 区保留 C include。C99 路径的系统头兼容性主要由最终 clang/gcc 提供；未来 LLVM backend 不能直接消费这些未解析的头文件声明。

### C 声明、类型与布局

- Parser 中声明符递归可表达 pointer/array/function/function-pointer 等组合；AST 使用结构化 `AstType` 字段。函数指针、variadic function pointer、数组和匿名 aggregate 均有测试或专门测试文件。
- typedef 声明进入 AST；parser 的 type-name 登记存在全局/累积式管理迹象。本次只验证了 block 内 typedef shadow 的运行成功，不足以判定完整 C 作用域、遮蔽、复合声明和声明符结合顺序。
- struct/union/enum 有 AST 表示；部分匿名 aggregate 内容以文本保留。layout crate 有 struct/union、packed、bit-field 等单测，但 attribute 的解析、语义、布局和 codegen 覆盖范围不同。GNU `__attribute__` 仍是原始字符串列表；C23 `[[...]]` 已有独立的 group/namespace/参数 token tree 结构化模型（见上表），但两者都不进入 layout/ABI 计算。
- 复合字面量通过 cast/init-list 形态进入 AST；本次组合探针成功。VLA 与 `va_arg` 的原生覆盖范围见 TUIR 规范的 C3b、C4c。

### Blocks 与 `__block`

- Parser/AST 对 block literal、block pointer type、block 参数/返回类型有专门表示。`__block` 进入变量标志；codegen 使用 byref struct 及名字导向的文本改写。捕获集合、逃逸分类、copy/dispose 不是一个完整且后端中立的语义模型。
- codegen 有 ptuzoble Blocks 与 clang Blocks 输出路径；本次 `-rewrite-tuzo` 产物使用 clang 原生 `^`，所以普通捕获由 clang 实现。Blocks ABI/捕获/生命周期需要强模型审查并补探针后才能判定完整性。
- 四个已有 `tests/standalone/block_capture_scope_test.tuzo`、`tests/standalone/block_mutation_test.tuzo`、`tests/standalone/block_return_test.tuzo`、`tests/standalone/block_void_params_test.tuzo` 均通过 `-rewrite-tuzo`；本次只额外执行了 `09_blocks.tuzo` 的简单运行探针。

### AST、RawLine 与后端边界

- 当前 pipeline 为 preprocessor → lexer/CST/parser → elaborator/binder/checker/各 lowering → `crates/codegen` 输出 C99。workspace 中未发现 `tuzo-ir`、IR builder 或 LLVM backend crate；TUIR/LLVM 状态因此为“未实现”。
- `RawLine` 是 pragma 等特定声明/语句的原文携带机制，带有 CST/AST 节点位置并由 C codegen 原样输出；它不是未知 C 语法的通用逃生舱，也不是可供 LLVM backend 解释的语义节点。
- AST/CST 有节点级行列/范围；source map 支持宏展开和 LSP 边界映射。但 codegen 的不同节点保留精度不一，合成节点及宏参数的来源映射仍要逐项确认。

## 代码证据索引

以下路径均相对仓库根目录；行号对应本次取证时的工作树：

- 预处理指令、条件表达式与 include 处理：`crates/preprocessor/src/preprocessor.rs:174-245`、`:283-335`、`:402-439`、`:481-827`。
- 宏定义/参数替换、variadic、stringize、token paste 与测试：`crates/cpp/src/lib.rs:179-213`、`:515-561`、`:633-653`、`:689-720`、`:763-799`、`:801-1094`。
- typedef 外部探测与降级：`crates/tuzoc/src/ctype_probe.rs:155-170`、`:209-276`、`:284-354`；pipeline gate：`crates/tuzoc/src/pipeline.rs:179-221`。
- Parser 声明符与函数指针：`crates/parser/src/parser.rs:1281-1677`；block pointer type：`:1443-1489`；block literal：`:2898-3053`；statement expression：`:4877-4892`；typedef/aggregate：`:5429-5473`、`:5894-5957`、`:6222-6392`。
- C 类型 AST：`crates/ast/src/ast.rs:463-506`；表达式/Blocks/RawLine 节点：`:236-256`、`:534-535`。
- `__block` 声明路径：`crates/parser/src/parser.rs:5870-5891`、`crates/ast/src/ast.rs:483-493`；byref 和捕获相关 C 发射：`crates/codegen/src/codegen.rs:2818-2822`、`:3240-3242`、`:7049-7120`、`:8257-8288`、`:8579-8607`。
- RawLine 解析/原文提取：`crates/parser/src/parser.rs:5216-5289`、`:5410-5413`；AST 与 C codegen 传递：`crates/ast/src/ast.rs:534-535`、`crates/codegen/src/codegen.rs:8248-8256`、`:8519-8525`。
- C include 与文件级 C 输出：`crates/codegen/src/codegen.rs:8862-8925`。
- Blocks codegen 路径选择：`crates/codegen/src/codegen.rs:197-199`、`:7891-7935`。
- 源码跨度与生成 C 位置：`crates/cst/src/source_map.rs:269-284`、`:366-390`、`:438-460`；生成 C `#line`：`crates/codegen/src/codegen.rs:56-117`。
- 项目当前 pipeline 与 `.htu/.tuzo`/C include 契约：`docs/plans/architecture.md:9-40`；步骤 0 目标和矩阵字段：`docs/plans/tuzo_ir_llvm_backend_plan.md:1336-1365`。

## 本次验证记录

所有探针位于 `/tmp/tuzo_c_probes/`，未写入仓库：

| 探针 / 命令 | 结果 |
|---|---|
| `01_macros.tuzo` 转译 + run | 成功，退出码 0 |
| `02_types.tuzo` run（启用 typedef 探测） | 成功，stdout `9`，退出码 0 |
| `02_types.tuzo` run（`TUZO_NO_CTYPE_PROBE=1`） | 成功，stdout `9`，退出码 0 |
| `03_volatile.tuzo` run | 后续已由限定符链路修复；详见各级限定符探针 |
| `04_stmt_expr.tuzo` run | 退出码 0；生成 C 为 `({ int t = 2; (t * 3); })` |
| `05_layout.tuzo` run | packed attribute-before-tag 已修复；`struct __attribute__((packed))` 运行探针（`sizeof == 5`）退出码 0 |
| `06_generic.tuzo` run | 已支持：`_Generic` 结构化解析并原样发射；重复 `default`/重复类型名按 Clang 同文诊断 |
| `generic_selection.rs`（parser） | `cargo test -p tuzo-parser --test generic_selection`：5 项通过；关联顺序、指针/函数指针类型名、重复 default、重复类型名、缺右括号 |
| `generic_selection.rs`（tuzoc） | `cargo test -p tuzoc --test generic_selection`：4 项通过；标量/默认、struct/指针/函数指针接受，重复 default 与重复类型名拒绝 |
| `tests/standalone/generic_selection_test.tuzo` run | 退出码 0；宏内 `_Generic`、struct/指针/函数指针类型名、控制表达式不求值（`calls == 0`）均覆盖 |
| `07_restrict.tuzo` run | 退出码 0；生成 C 保留 `int *restrict` 并经 Clang C11 通过；非指针/函数指针位置被 checker 拒绝 |
| `08_typeof.tuzo` run | 退出码 0；`__typeof__(x)` 原样输出 |
| `09_blocks.tuzo` run | 退出码 0；byref `__block` + clang `^` 捕获 |
| `10_computed_goto.tuzo` run | 拒绝，parse failed |
| `_Alignas` 近期测试（tuzoc） | `cargo test -p tuzoc --test alignas`：13 项通过；覆盖常量表达式/移位、枚举与 typedef type-name、自然对齐下限、字段、逗号声明符及非法声明位置 |
| `_Alignas` 近期测试（parser） | `cargo test -p tuzo-parser --test alignas`：12 项通过；新增指针星号后声明符位置语法错误回归 |
| `c23_bitint.rs`（parser） | `cargo test -p tuzo-parser --test c23_bitint`：8 项通过；宽度/符号/两种说明符顺序、枚举与 `8 + 9` 折叠、`sizeof` 宽度保留原文、unsigned 1 位与 signed 1 位、非整型常量表达式、组合拒绝、`BITINT_MAXWIDTH` 与超 128 未建模、`-std=c17` 下标识符回退 |
| `c23_bitint.rs`（tuzoc） | `cargo test -p tuzoc --test c23_bitint`：3 项通过；typedef/struct 字段/局部变量/`sizeof` 操作数全部按 `_BitInt(N)` 重发射，`-std=c17` 下拒绝该拼写，约束诊断经 analyze 路径可见 |
| `_BitInt` 运行探针 | `tuzoc run` 输出 `-3 300 5 511 4 8`：`sizeof(_BitInt(17))=4`、`sizeof(_BitInt(33))=8`，与 Clang 21 arm64 `-std=c23` 一致；`-arch x86_64` 时 129 位报“未建模”，arm64 时 129 位报 `BITINT_MAXWIDTH (128)` |
| `c23_lexical.rs`（parser） | `cargo test -p tuzo-parser --test c23_lexical`：6 项通过；二进制/分隔符整数值、分隔符浮点值、虚数后缀去分隔符、`u8'c'` 的 `unsigned char` 类型、非法拼写诊断、`-std=c17` 拒绝 |
| `c23_lexical.rs`（tuzoc） | `cargo test -p tuzoc --test c23_lexical`：4 项通过；C17 降级拼写（`165`/`1000000`/`511`/`1234.5`/`(unsigned char)'q'`）、run 模式值、clang 差分 stdout 一致、`-std=c17` 拒绝与诊断 span |
| `c23_enum.rs`（parser） | `cargo test -p tuzo-parser --test c23_enum`：7 项通过；底层类型与 span 保留、前向声明、匿名固定 enum、typedef 与 `_Atomic(T)` 拼写、非独立声明诊断、`-std=c17` 诊断与恢复、普通 enum 两种方言不变 |
| `c23_enum.rs`（tuzoc） | `cargo test -p tuzoc --test c23_enum`：5 项通过；生成 C 拼写与 typedef 展开、Clang 同文约束诊断、补码范围边界与 cv 忽略、`-std=c17` 拒绝、clang 差分 stdout 一致 |
| `c23_enum_layout_tests`（layout） | `cargo test -p tuzo-layout`：13 项通过（新增 3 项）；固定 enum 自身 size/align、struct 字段偏移与尾部对齐、普通 enum 不登记 |
| `c23_constexpr.rs`（parser） | `cargo test -p tuzo-parser --test c23_constexpr`：11 项通过；标志/隐含 const、显式 const 层级、常量初始化器族、非常量拒绝、空指针规则、非对象位置、存储类/限定符组合、逗号声明链、C17 标识符回退、`typeof_unqual` 拼写捕获 |
| `c23_constexpr.rs`（tuzoc） | `cargo test -p tuzoc --test c23_constexpr`：13 项通过；生成 C 保留 `constexpr`、`typeof_unqual` 与 32 位 `unsigned int` 字面量类型；共享 checker 检查混合整数运算、默认舍入下有限 `float` / `double` 的四则运算及初始化精确表示，并支持直接读取命名 `constexpr` 结构体或联合体中显式初始化的已知数值成员（包括嵌套、聚合复制与覆盖）。数组下标仍只由 TUIR 求值；翻译期浮点环境、超额精度和扩展浮点类型仍有缺口 |
| `62_c23_constexpr` golden | `tuzoc run` 输出 `n=3 m=10 bytes=4 ratio=1.5 pair=10,20 sum=6 copy=6` 与 `constexpr: ALL OK`；覆盖全局/静态/局部/数组/聚合/指针/`nullptr`/`typeof_unqual` |
| C23 词法单元测试 | `cargo test -p tuzo-lexer` 22 passed（5 项新增）；`cargo test -p tuzo-preprocessor` 35 passed（`#if` 二进制/分隔符 1 项新增） |
| `_Alignas` 发射边界 | `_Alignas(0)` 不生成 `aligned(0)`；合法值降级为 GNU `aligned` attribute；完整 target-aware 自然对齐及完整 C 整数常量表达式语义仍未实现 |
| `atomic_forms.tuzo` run | 覆盖 `_Atomic(type)`、`type _Atomic`、atomic pointer 与 pointer-to-atomic；生成 C 经 Clang C11 编译并运行通过；原子操作语义仍未由 tuzoc 实现 |
| `atomic_applied_types.rs` | `cargo test -p tuzoc --test atomic_applied_types`：7 项通过；wrapper/qualifier 的 array、qualified、atomic、incomplete、function 拒绝与指针/数组接受形式均覆盖 |
| `restrict_qualifiers.rs` | `cargo test -p tuzoc --test restrict_qualifiers`：7 项通过；指针形式接受，非指针、数组 typedef、函数指针拒绝，`_Atomic(int *restrict)` 报 qualified；`int a[restrict]` 等 9 种参数拼写接受，原型外与非最外层报 Clang 同文诊断 |
| `restrict_types.rs` | `cargo test -p tuzo-parser --test restrict_types`：4 项通过；`int *restrict`、`*const restrict`、多级指针、非指针与函数指针形态均覆盖 |
| `restrict_array_params.rs` | `cargo test -p tuzo-parser --test restrict_array_params`：7 项通过；括号限定符退化为 `int * restrict`，`[restrict][3]` 退化为 `int (*restrict a)[3]`，未限定数组保持数组形态，原型外、非最外层与无尺寸 `static` 均报 Clang 同文诊断 |
| `restrict_arr_probe.c` / 本地 Tuzo 探针 | Clang C11 接受 `[const]`、`[volatile]`、`[_Atomic]`、`[restrict]`、抽象 `[restrict]`、`[static const restrict 4]`、`[restrict *]`；拒绝 `[const static restrict 4]` 与非最外层限定符。Tuzo `-rewrite-tuzo` 生成 `int * restrict a` / `int (*restrict a)[3]`，Clang `-Wall -Wextra -Werror` 通过，`tuzoc run` 退出码 0 |
| `13_vla.tuzo` run | 退出码 0；VLA 原样输出 |
| `14_va_arg.tuzo` run | 退出码 0；`stdarg` 原样输出 |
| 四个 `tests/block_*.tuzo` 的 `-rewrite-tuzo` | 均成功；未执行生成程序 |
| qualifier/linkage targeted tests | `cargo test -p tuzo-ast -p tuzo-elaborator -p tuzo-codegen` 通过；codegen 27 tests passed |
| `cargo test --workspace` | `_Atomic` 函数类型、`restrict` 与数组参数限定符、`_Alignas`/`_Alignof`、`_Generic` 修复后通过；497 passed、0 failed；既有 Rust warnings |
| `./tests/multi_tu/run_multi_tu.sh` | 19 passed、0 failed |
| `./test_all.sh -j8` | 747/758 passed、0 failed、6 canceled、5 expected-fail；主 NP 集成项 250/260 passed、0 failed、5 canceled、5 expected-fail |

## 需要强模型（GPT-6.1 Sol）决策的点

以下内容触及 C 标准语义、ABI 或 Blocks 生命周期，当前不据局部证据下结论：

1. typedef 作用域/遮蔽在 cast、参数、for-init、aggregate field 及跨 include 情形下的完整性；声明符结合顺序与函数指针 ABI。
2. `_Atomic` 的访问语义与内存序边界；类型层与应用约束已实现，但不能以类型拼写保留替代原子语义。
3. attribute 放置规则（前置/后置 typedef、packed/aligned）、字段/参数 attribute，以及 Darwin/Linux 布局对照。
4. Blocks 捕获、`__block` 共享存储、逃逸、嵌套 block、对象 retain/release、copy/dispose 顺序及 checked EH/defer 交互。
5. `#include` 的真实职责边界与 cc typedef probe 的必要性；系统头声明导入何时进入自解析前端、何时允许 passthrough。
6. computed goto / `&&label` 的纳入优先级与显式 capability error 设计（`_Generic` 已实现）。
7. 冻结 clang/gcc 版本、target triple、Clang reference revision 和最小 C differential fixture。
8. `_Alignas` 的来源信息通过内部 marker 保留：parser 在指针星号后的声明符位置报语法错误；checker 拒绝 `_Alignas` 与 `register` 组合，并对受支持类型执行自然对齐下限检查；codegen 过滤内部 marker，`_Alignas(0)` 不生成 `aligned(0)`。自然对齐规则尚未接入 target-aware layout，常量表达式 evaluator 也只是子集，因此不能据此宣称完整 C11 常量表达式或跨平台 ABI 支持。近期 Clang C11 对照覆盖 `_Alignas(1) int`、非 2 次幂、`register` 及指针后非法位置；更多 target/layout 对照待补。

步骤 0 的初始取证已完成；volatile、`_Atomic` 类型层、`restrict` 限定符（含 `int a[restrict]` 参数拼写）、`_Alignas`/`_Alignof`、`_Generic`、statement expression 结果值、packed attribute-before-tag、file-scope static 函数内部链接、C23 `constexpr` 与 `typeof_unqual` 均已在后续修复并验证。矩阵仍记录未解决的前端缺口（computed goto 等）；TUIR 与 LLVM 列按各项能力的实际覆盖填写，普通 LLVM 原生路径已存在。
