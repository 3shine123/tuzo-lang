# C23 前端语义与实施契约

> 状态：语义/接口冻结草案，2026-11-13。本文冻结实施边界与验收规则，不代表任何未实现特性已获支持。逐特性实现状态以 `docs/plans/c_frontend_capability_matrix.md` 的探针更新为准。C23 规范基线采用 ISO/IEC 9899:2024；具体条款号及勘误须在每个切片实施前按可用规范文本核对，不凭记忆填写。

## 1. 目标与非目标

目标是逐步提供可由 Tuzo 前端自身解析、建立语义并诊断的 C23 子集，同时维护 Tuzo 与 C 的互操作性及既有源代码兼容性。兼容性是重要设计目标，但不构成不允许任何语言扩展或拼写冲突的绝对保证；每项可能改变 C 解释的扩展都必须有明确范围、dialect 行为、诊断及迁移说明。仅被解析后原样发射给 Clang/GCC 的构造必须标为 passthrough，不得计为前端语义支持。

本阶段不承诺一次性完整实现 ISO C23，不承诺所有标准库、所有系统头、所有实现定义行为或所有 ABI target；不以生成 C 编译器的成功替代 tuzoc 的语义实现；不将未知语法塞入 RawLine；不把 TUIR/LLVM 后端纳入 C23 parser 切片。TUIR 尚无通用 C 前端承载契约，涉及新类型或操作时须先提出 IR 扩展决议，不得在此文默认为已有能力。

## 2. 标准模式及兼容性

1. 增加/确认显式 C dialect 选择，至少区分项目当前默认兼容模式、C17 与 C23。默认值在任何行为变更前必须由独立决议确认；本契约不授权悄然改变现有默认解析行为。**2026-11-14 决议**：默认方言改为 C23（`Pipeline::new()` / `tuzoc` 均以 C23 起步，生成 C 以 `-std=c23` 编译），`-std=c17` 显式回退到 C17 兼容前端；切换时以完整回归套件验证，golden 目录不再需要各自的 `tuzoc.flags` 选择方言。
2. C23 专属语法只在 C23 模式启用；已支持的公共 C 构造应在各模式尽量保持可用。确需改变既有 C 解释时，须记录受影响的语法形状、dialect/迁移策略和诊断；C 标准诊断不得意外改变 Tuzo 扩展的解析分支。
3. Feature matrix 每行记录 `lexed / parsed / represented / checked / lowered / emitted / passthrough / tested`，不得用单个“支持”标志折叠层级。
4. 不认识或尚未实现的标准构造在其语法边界上给出明确诊断；不得静默丢弃、误解析为其他合法构造或不加区分地透传。

## 3. 冻结的内部接口原则

### 3.1 词法与预处理

Lexer 输出带 token kind、原始拼写、规范化值（若适用）及 SourceSpan 的 token。数字分隔符等词法扩展须保留原拼写并产生独立数值表示；非法拼写由前端诊断，不延后给后端。

Preprocessor 接收 dialect、宏环境和目标配置，输出 token/源码映射及预处理诊断。条件表达式必须显式定义整数宽度/有符号性策略；在实现完整标准规则前，不得宣称完整 C23 预处理兼容。新增 directive（包括 `#elifdef/#elifndef`、`#embed`）独立列能力项；`#embed` 的资源读取、限制与输出表示须单独通过边界审查，不得默认为 RawLine。

### 3.2 CST、AST 与来源

CST 保留语法区分和 token 来源；AST 表示经过语法消歧后的语义构造。新增节点必须携带既有 SourceSpan；合成节点标为 synthetic 并保留可用的起源 span。诊断和 LSP 只经既有 SourceSpan 投影，不另造行列模型。

声明符继续用结构化递归类型表达，不以拼接类型字符串替代指针/数组/函数层级、限定符或属性。标准属性采用属性组 → 属性项 → 可选命名空间 → 参数 token tree 的结构，并逐组/逐项记录 span；参数 token tree 保留 token 边界，语义化参数在 checker 阶段解析。GNU `__attribute__` 是独立兼容语法，迁移不得改变其既有行为。

### 3.3 类型与常量表达式

类型模型须结构化表达 C23 新增类型类别及类型限定信息，并让类型兼容、整数转换、限定符、数组/函数派生类型和声明身份由 checker/type layer 决定。`_BitInt(N)` 的宽度是类型身份的一部分；合法宽度范围、整数排名、表示/溢出行为及 ABI lowering 必须在实现前按规范与 target ABI 探针冻结。

`constexpr` 对象/函数相关语法、常量求值、存储期、链接性、可修改性及可用于常量表达式的位置分别建模；禁止把 `constexpr` 简化为普通 `const`。`nullptr` 使用独立的空指针常量语义，不得只替换为整数 0 或未经验证的 void pointer。`typeof`/`typeof_unqual` 的求值次数、类型限定符处理及 VLA 交互需由独立语义测试冻结。

固定底层类型 enum 必须把底层类型、枚举兼容类型、枚举常量值范围和 ABI 信息纳入语义/布局模型；不得只保留 enum 拼写。属性是否影响类型兼容性、声明兼容性、对齐、布局或诊断须逐个属性分类，未知 vendor 属性保留语法与原 token，但不推断其语义。

### 3.4 ABI、layout 与 codegen

所有影响 sizeof/alignof、成员偏移、bit-field、整数传参/返回或调用约定的特性，必须经过显式 target layout/ABI 接口；不允许 checker 自设 host 常量替代 target 数据。目标 ABI 未实现时，对相关语义报明确 unsupported-target/unsupported-feature 诊断。

C99 codegen 仅在有可证明等价的降级时发射；不得通过 C 编译器私有扩展掩盖内部类型语义缺失。无法无损降级的语法应在前端拒绝并给出诊断。新增 AST/type/op 对未来 TUIR 的要求需同时记录，但只有独立批准的 TUIR schema/verification 变更才能标记 IR supported。

## 4. 许可与来源硬门槛

1. 默认实现方法是依据书面行为规格独立编写 Rust，并用黑盒差分 fixture 验证。参考实现仅作行为/测试参考，不因行为一致自动产生衍生关系。
2. 若翻译、改编或复制 pycparser 代码，合并前必须对**每个受影响文件**记录确切上游路径、版本/commit、代码关系和版权归属；保留适用的 BSD-3-Clause 版权声明、许可文本及再分发义务，并完成许可审查。不得只在 NOTICE 汇总而遗漏逐文件标注。
3. 若来源无法确认、授权/许可不清或文件混合多个来源，停止移植，先审查；不得让实现模型自行判断可忽略许可义务。
4. slimcc、Clang、chibicc 可用于行为研究和差分设计；未经单独文件级来源和许可审查，不移植其实现代码。来源账本更新遵循 `PROVENANCE.md`。

## 5. 实施阶段与退出条件

### Phase 0：基线与语义规格

冻结规范版本、dialect/default 行为、目标 target/ABI 组合、Clang/GCC 版本与命令。逐特性运行最小前端探针，更新 capability matrix。每个项目须附标准条款、接受/拒绝例、AST/type 预期、诊断 span、codegen/ABI 影响、差分结果。退出条件：未验证项明确标记，不能以参考项目 README 推断本仓库行为。

### Phase 1：token 与预处理

按独立特性实现 C23 token、条件指令与资源嵌入边界。退出条件：lexer/preprocessor 单测覆盖合法、非法、宏展开、源位置和 dialect 差异；外部编译器仅作为 oracle，不承担 tuzoc 的正式判定。

### Phase 2：声明和表达式语法及结构化 AST

实现属性组、`_BitInt`、固定底层 enum、`nullptr`、`typeof_unqual`、`auto` 等经 Phase 0 确认纳入的语法。退出条件：AST 不丢信息、round-trip/parse tests 稳定、C17/default 兼容性基线通过；尚无语义的节点显式标记 unsupported，不发射伪正确代码。

### Phase 3：类型、constexpr 与约束

按类型依赖顺序实现 `_BitInt`、nullptr 转换、enum 底层类型、constexpr 和属性语义。退出条件：正反例、边界宽度/常量、诊断位置、作用域/兼容性测试齐全；与选定 Clang oracle 的差异有标准依据和记录。

### Phase 4：target ABI、布局和 C99 降级

接入目标驱动的 layout/ABI 查询，逐项验证类型布局及调用边界。退出条件：至少一个声明支持的 target 上，尺寸、对齐、偏移、参数/返回行为和 Clang 对照一致；其他 target 未验证时明确限制；不支持的 lowering 产生前端诊断。

### Phase 5：TUIR 契约与端到端回归

仅在 TUIR schema 独立审定后表达新增类型/操作。退出条件：IR verifier 拒绝非法形态，端到端结果与 C99 路径一致，SourceSpan 不丢失；若 TUIR 尚无承载能力，则该能力状态仍为 `tuir=无`，不能阻挡或伪称前端语义完成。

### 每阶段验收门

每个纵向切片必须同时提交：标准依据、最小正反例、单元测试、C differential fixture、能力矩阵更新、源位置验证、C99 输出/拒绝策略，以及相关许可审查记录。共享前端变化需跑 `cargo test --workspace`、`./test_all.sh -j8`、`./tests/multi_tu/run_multi_tu.sh` 和受影响专项测试；范围过大时阶段报告须列出未跑基线，不得宣称全绿。

## 6. 首批切片顺序

首批实现限定为**结构化 C23 属性模型**：属性组/项/命名空间/参数 token tree/span，先解析为封闭语义 kind，再由语义重新生成规范 C23 `[[...]]` 输出（参数按语义规范化，不做 GNU 文本替换，也不透传源 token）；使用属性时生成 C 需要 C23，无属性的翻译单元仍可输出 C99；GNU attribute 行为不变；标准属性 checker 语义另开切片。完成后优先推进 `_BitInt` 类型链（lexer/parser/type/checker/target ABI/codegen），因为它贯穿整数模型与 ABI，是验证 C23 类型契约的关键切片。`constexpr` 与 TUIR 的依赖更广，排在类型表示和常量表达式设施之后。`#embed` 暂缓到资源边界和预处理接口评审通过。

## 7. 冻结决策记录

- D1：目标是逐步实现 C23 前端语义子集，不以最终 C 编译器兜底；任何 passthrough 单独标示。
- D2：C23 语法、AST/type、checker、layout/ABI、codegen、TUIR 分层验收；RawLine 不作为通用 C23 表示。
- D3：优先维护 C 互操作性与现有默认行为，但允许经明确决策的 Tuzo 扩展改变特定 C 拼写的解释；此类变化须记录适用范围、冲突与迁移策略。改变 dialect 默认值仍须另行决策。
- D4：先结构化属性模型，再推进 `_BitInt` 纵向切片；标准属性语义不与语法模型捆绑宣称完成。
- D5：pycparser 任何代码翻译/改编均须逐文件来源、版权/许可保留及 BSD-3-Clause 审查；无审查不得移植。
- D6：规范条款号、target ABI、差分工具版本以 Phase 0 的可核实材料为准；本文不猜测未核验的条款细节或实现状态。
