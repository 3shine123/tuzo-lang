# 源码来源记录

[English](PROVENANCE.md)

本文件记录本仓库所分发代码与其他项目源码的关系。仅作参考、对照测试或实现兼容行为，本身不足以认定 Tuzo 文件是该项目的衍生作品。

## `NPPrintln` 花括号格式子集

为 Tuzo 受 C++ 启发的 `NPPrintln` 格式子集，参考了 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `libcxx/include/__format/format_functions.h`（`__vformat_to`、`__handle_replacement_field`）和 `libcxx/include/__format/format_parse_context.h`（`next_arg_id`、`check_arg_id`）。这些实现用于理解替换字段、实参索引及禁止混用自动和显式索引的行为。Tuzo 独立实现文档描述的子集，包括转义花括号和经检查的格式说明，不涵盖完整 C++ 格式化 API。独立 Homebrew Clang 23.1.5 C++23 语法探针以 `arm64-apple-darwin27.3.0` 为目标，接受索引字段、转义花括号和精度示例。所参考的 libc++ 文件采用 Apache-2.0 WITH LLVM-exception。仅参考行为；未复制、翻译或改编上游源码或测试。

## Objective-C 弱 ivar

参考 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1`：`clang/lib/Parse/ParseObjc.cpp`（`ParseObjCPropertyAttribute`）将括号中的 `weak` 解析为属性修饰符；`clang/lib/Sema/SemaType.cpp`（`handleObjCOwnershipTypeAttr`）处理声明类型上的 ownership。Homebrew Clang 23.1.5 在 `arm64-apple-darwin27.3.0`、Objective-C ARC 模式下接受 `@public __weak id _target;`，拒绝 `@public (weak) id _target;`。Tuzo 移除仅用于 ivar 的括号快捷写法，保留 property 的 `(weak)`。未复制、翻译或改编上游代码或测试；所参考 LLVM 文件采用 Apache-2.0 WITH LLVM-exception。

## 第三方参考

| 范围 | 参考来源 | 关系 | 状态 |
|---|---|---|---|
| C 词法、语法分析与语义边界 | LLVM/Clang，本地修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` | 参考行为、架构和测试。目前未在源码树中发现复制的 Clang 源码 | 正在参考 |
| 源自 Objective-C 的语法和语义 | LLVM/Clang | 现有证据仅支持将其认定为行为、诊断和语义边界的参考。目前未发现语法分析器、CST、AST、 elaborator 或 binder 中有移植的上游源码 | 正在参考。认定有代码源自上游前须审查来源 |
| C 声明符、类型和语法分析测试 | chibicc，Rui Ueyama，本地 `chibicc-main` 检出版本 | 以 MIT 许可实现作为未来独立 Rust 模块的行为和实现参考。当前源码树未复制 chibicc 源码 | 计划迁移时参考 |
| TUIR 结构和验证器 | Tuzo 自有设计 | 独立实现 | 使用中 |

## LLVM 浮点字面量发射

[英文记录](PROVENANCE.md#llvm-floating-point-literal-emission)列出了上游版本、函数位置和许可。Clang 将已舍入的字面量传给 `ConstantFP::get`。LLVM 文本解析器要求十进制浮点常量含小数点。Tuzo 独立实现了按目标类型舍入后用 `bitcast` 发射位表示，并在 `-O0` 和 `-O2` 下与 Clang 对照了指数写法和负零。未复制、翻译或改编上游内容。

## LLVM 不完整与递归 C 聚合类型

[英文记录](PROVENANCE.md#llvm-incomplete-and-recursive-c-records)列出了上游版本、函数位置和许可。Clang 的 `CodeGenTypes::ConvertRecordDeclType` 在计算字段布局前建立类型身份。Tuzo 独立实现了通过指针递归引用时在原类型 ID 上补全聚合类型。前置声明、布局和成员访问探针在 `-O0` 和 `-O2` 下与 Clang 一致。未复制、翻译或改编上游内容。

## LLVM C 函数指针成员与返回值

LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/CodeGen/CGExpr.cpp` 中，`CodeGenFunction::EmitLValueForField`（5966 行）构造成员地址，`CodeGenFunction::EmitCallee`（6762 行）从左值载入函数指针作为被调目标。Tuzo 复用现有成员取址、读写与间接调用实现，并允许外部 C 函数返回 TUIR 已有的函数指针类型。独立 C17 探针在 `arm64-apple-darwin27.3.0` 上与 Homebrew Clang 23.1.5 的 `-O0`、`-O2` 结果一致，含由 Clang 单独编译并向 Tuzo 返回回调的翻译单元。没有复制、翻译或改写上游材料。参考文件采用 Apache-2.0 with LLVM exceptions，见 [LICENSE-CLANG](LICENSE-CLANG)。 布局另参考 `clang/lib/CodeGen/CGRecordLayoutBuilder.cpp` 的 `CGRecordLowering::accumulateFields`（356 行，成员类型转换在 407 行）。签名引用所在结构体的回调字段仍按指针布局，不产生按值布局依赖。独立 C17 探针和 `member_call_receiver.tuzo` 在两个优化级别覆盖此情形。

## LLVM C 泛型选择

C17 §6.5.1.1 规定按兼容类型选择关联项，且不求值控制表达式。LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Sema/SemaExpr.cpp` 中，`Sema::CreateGenericSelectionExpr`（1861 行）在未求值上下文调用 `DefaultFunctionArrayLvalueConversion`（1878 行）。Tuzo 独立实现已支持的控制表达式处理，比较指针关联项时保留所指类型的限定符。C17 对照使用 Homebrew Clang 23.1.5，目标为 `arm64-apple-darwin27.3.0`，优化级别为 `-O0` 和 `-O2`。没有复制、翻译或改编上游材料。参考源码采用 Apache-2.0 with LLVM exceptions，见 [LICENSE-CLANG](LICENSE-CLANG)。

## 类实现中的静态变量

ISO C17 §6.2.2 和 §6.2.4 规定文件作用域 `static` 的内部链接与静态存储期。LLVM/Clang `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Parse/ParseObjc.cpp` 中，`Parser::ParseObjCAtImplementationDeclaration`（1995–2012 行）收集实现体内的外部声明。`clang/lib/Sema/SemaDeclObjC.cpp` 的 `SemaObjC::ActOnFinishObjCImplementation`（2123–2145 行）保留这些声明的文件上下文，并独立处理实例字段布局。使用 Homebrew Clang 23.1.5 在 `arm64-apple-darwin27.3.0` 以 C17 模式编译独立的 Objective-C 探针，AST 显示内部链接的文件作用域 `VarDecl`。`-O0` 和 `-O2` 均发射初值为 41 的内部全局变量，两次方法调用依次得到 42 和 43，文件作用域函数也读到更新后的值。第二个探针使用 `static int count = 40, *step = &count;`，在两个优化级别均验证了方法可经 `step` 更新 `count`，且 `@end` 后仍可读取更新值。检查器沿用文件作用域声明检查来解析每个声明符。TUIR 复用既有全局变量和初始化器逻辑。Clang 的 Apache-2.0 with LLVM exceptions 许可证见 `LICENSE-CLANG`。未复制、翻译或改编上游实现。

## Tuzo 实现体内的 C 函数

LLVM/Clang `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Parse/ParseObjc.cpp` 中，`Parser::ParseObjCAtImplementationDeclaration`（第 1995–2012 行）通过 `ParseExternalDeclaration` 处理 Objective-C 实现体内的外部声明。Tuzo 将实现体内的 C 函数接入现有翻译单元函数处理流程，并沿用 ISO C17 §6.2.2 的文件作用域链接规则。Clang 源码采用 Apache-2.0 with LLVM exceptions，许可证副本见 `LICENSE-CLANG`。未复制、翻译或改编上游代码。

## LLVM 根类子类的默认分配

LLVM/Clang `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/CodeGen/CGObjC.cpp` 中，`tryGenerateSpecializedMessageSend`（第 381–424 行）将原始类接收者传给 `objc_alloc`。Homebrew Clang 23.1.5 在 `arm64-apple-darwin27.3.0` 上以 C17 模式启用 ARC，独立的 Objective-C 探针确认 `[Child alloc]` 和 `[self alloc]` 在 `-O0`、`-O2` 均传入原接收者。Tuzo 在接收者继承链上找不到可见的 `+alloc` 时使用已有的 `tuzo_alloc` 契约，显式定义和继承的方法沿用常规查找。Clang 采用 Apache-2.0 with LLVM exceptions，许可证副本见 `LICENSE-CLANG`。未复制、翻译或改编上游代码。

## LLVM 结构体值相等比较

LLVM/Clang `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Sema/SemaExpr.cpp` 中，`Sema::CheckCompareOperands`（第 13182–13693 行）用于核对 ISO C17 §6.5.9 的比较规则。Homebrew Clang 23.1.5 在 `arm64-apple-darwin27.3.0` 目标下使用 `-std=c17 -pedantic-errors -fsyntax-only`，对 `struct Point == struct Point` 报错。TUIR 按 Tuzo 已有的生成 C 逐字段比较语义实现这一扩展，定长数组成员遵循 ISO C17 §7.24.4.1 的 `memcmp` 契约。Clang 采用 Apache-2.0 with LLVM exceptions，许可证副本见 `LICENSE-CLANG`。未复制、翻译或改编上游代码。

## LLVM 块作用域枚举

ISO C17 §§6.2.1、6.2.3、6.7.2.2、6.8.4.2 规定作用域、独立的标签命名空间、枚举常量及 switch 标签。LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/Sema/SemaDecl.cpp` 的 `Sema::ActOnEnumConstant`（20972 行，21041 行插入作用域）在声明作用域注册枚举常量。Tuzo 分开跟踪标签和常量，按 `case` 的词法位置求值后生成派发。独立探针使用 Homebrew Clang 23.1.5，目标 `arm64-apple-darwin27.3.0`，在 C17 模式下通过 `-O0` 和 `-O2`。所参考文件采用 Apache-2.0 with LLVM exceptions，见 [LICENSE-CLANG](LICENSE-CLANG)。未复制、翻译或改编上游实现。

## LLVM 实例字段默认值

LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/CodeGen/CodeGenModule.cpp` 的 `CodeGenModule::EmitObjCIvarInitializations`（7969–7987 行）按需生成类自己的初始化函数，`clang/lib/CodeGen/CGObjC.cpp` 的 `CodeGenFunction::GenerateObjCCtorDtorMethod`（1771–1792 行）将表达式写入对应字段。Swift 修订 `8c1c025d6ac25de920e13e5dfb6e8ffbe4e42047` 中，`lib/SILGen/SILGenConstructor.cpp` 的 `SILGenFunction::emitMemberInitializer`（1637–1650 行）用于对照如何区分有无可执行的字段默认值。Tuzo 沿用现有 `NPClass.init_instance` 回调 ABI、运行时父类遍历及字段赋值逻辑。许可分别见 [LICENSE-CLANG](LICENSE-CLANG) 和 [LICENSE-SWIFT](LICENSE-SWIFT)。未复制、翻译或改编上游实现。

## LLVM KVC 回调表

ISO C17 §6.5.2.2 和 §6.7.9 规定函数调用类型与静态聚合初始化。参考 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中 `clang/lib/CodeGen/CGCall.cpp` 的 `CodeGenFunction::EmitCall`（5703 行）按被调函数 ABI 降低参数和结果，以及 `clang/lib/CodeGen/CodeGenModule.cpp` 的 `CodeGenModule::EmitGlobalVarDefinition`（6566 行）发射全局聚合常量。独立 C17 探针在 `arm64-apple-darwin27.3.0` 上经 Homebrew Clang 23.1.5 验证，`-O0` 和 `-O2` 的表均包含回调地址和全零结束项，调用回调均得到预期的 64 位结果。Tuzo 复用现有运行时回调签名，按 getter 和装箱方法的实际签名生成调用。参考文件采用 Apache-2.0 with LLVM exceptions，见 [LICENSE-CLANG](LICENSE-CLANG)。未复制、翻译或改编上游实现。

## LLVM 源码行号宏展开

ISO C17 §6.10.3 和 §6.10.8.1 规定宏替换及预定义宏 `__LINE__`。LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Lex/PPMacroExpansion.cpp` 中，`Preprocessor::ExpandBuiltinMacro`（1622 行）取宏展开结束位置。`clang/test/Preprocessor/builtin_line.c` 验证跨行调用取右括号所在行。Tuzo 独立实现，使用源码行映射处理普通 token、宏实参和替换文本。C17 探针在 `arm64-apple-darwin27.3.0` 上与 Homebrew Clang 23.1.5 的 `-O0`、`-O2` 结果一致。没有复制、翻译或改编上游材料。参考文件采用 Apache-2.0 with LLVM exceptions，见 [LICENSE-CLANG](LICENSE-CLANG)。

## LLVM 类方法的 `super`

LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/CodeGen/CGObjC.cpp` 中，`CodeGenFunction::EmitObjCMessageExpr`（702–713 行）将词法类与原接收者分别传给 `GenerateMessageSendSuper`。Tuzo 独立实现，从词法父类查找方法，并将读出的类接收者传给该方法。`super_alloc_test.tuzo` 在 Darwin arm64 的 `-O0` 和 `-O2` 验证父类查找与子类分配。没有复制、翻译或改编上游材料。参考源码采用 Apache-2.0 with LLVM exceptions，见 [LICENSE-CLANG](LICENSE-CLANG)。

## 弱赋值中的 ARC 初始化结果与 Blocks 许可

[英文记录](PROVENANCE.md#arc-initializer-results-in-weak-assignments)列出以下条目的上游修订号、源码位置和独立探针。Clang 的 `SemaObjC::CheckARCMethodDecl` 为有效的 Objective-C `init` 声明补充接收者消耗与持有型返回约定。`CodeGenFunction::EmitObjCMessageExpr` 在清除委托初始化的 `self` 所有权之前完成实参求值。Swift 的 `emitRawApply` 把持有型返回值放在 `try_apply` 的成功分支，`SILGenFunction::getTryApplyErrorDest` 为异常分支建立独立的清理作用域。

Tuzo 保留 `nil` 接收者跳过实参的语义。弱赋值需要使用借用接收者的 `init` 返回值时，TUIR 在释放临时实参前持有成功返回的对象。发生 checked 异常时跳过弱写入。回归在借用函数执行期间、返回之后以及独立弱赋值之后检查析构计数。生成 C 的跨 TU 回归也验证了弱槽迁移与注销，ARC 用例通过退出作用域触发析构，MRC 用例显式执行 `release`。实现和探针均独立编写，没有复制、移植或改编上游实现或测试。

仓库保留了 [LLVM](LICENSE-LLVM)、[Clang](LICENSE-CLANG)、[compiler-rt](LICENSE-COMPILER-RT)、[Swift](LICENSE-SWIFT) 的组件许可证，以及 [Apple Blocks ABI 与 BlocksRuntime](LICENSE-APPLE-BLOCKS) 的单独版权及许可声明。

## 汇编输出（`-S`）

LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了 `clang/lib/Driver/Driver.cpp` 的 `Driver::getFinalPhase` 和 `Driver::ConstructPhaseAction`，确认 `-S` 在输出目标汇编文本后停止，不进入汇编或链接阶段。`llvm/include/llvm-c/TargetMachine.h` 定义了传给 `LLVMTargetMachineEmitToMemoryBuffer` 的公开枚举值 `LLVMAssemblyFile`。这些文件采用带 LLVM 例外条款的 Apache-2.0 许可。未复制、移植或改编上游实现或测试，本次变更无需额外声明。

## LLVM 源码级调试名称

在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了 `clang/lib/CodeGen/CGDebugInfo.cpp`（`getFunctionName`、`EmitFunctionStart`）和 `llvm/docs/LangRef.md`（`DISubprogram`、`DIFile`、`DILocation`），了解源码名称与链接名称如何区分，以及源码位置如何记录。Tuzo 独立记录本语言的限定名和选择子。在 Darwin arm64 上用 Apple LLDB 2103 验证了显式指定 Tuzo 显示名称时可以省略可选的 `linkageName`。未复制、移植或改编上游源码或测试。参考文件采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## 嵌套属性实参求值中的 checked 异常处理

在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了 `clang/lib/CodeGen/CGCall.cpp`（`CodeGenFunction::EmitCallArgs`）的实参求值顺序。ISO C 不指定函数实参的求值顺序。checked 异常处理重写沿用了 TUIR builder 对这些 Tuzo 属性表达式的既有求值顺序。控制流汇合使用现有的 TUIR 分支及带类型的加载与存储操作。所参考的 Clang 文件采用带 LLVM 例外条款的 Apache-2.0 许可。未复制、移植或改编上游实现或测试。

聚合类型扩展还参考了同一修订版本的 `clang/lib/CodeGen/CGExprAgg.cpp`（`AggExprEmitter::withReturnValueSlot`、`EmitNullInitializationToLValue`）和 `clang/test/CodeGen/arm64-arguments.c`，了解带类型的聚合目标位置，以及寄存器返回与间接返回的区别。Tuzo 独立复用现有的聚合 ABI 降级，在跳过求值的控制流边上使用带类型的零初始化器。未复制、移植或改编上游实现或测试。两份上游文件均采用带 LLVM 例外条款的 Apache-2.0 许可。

## `case` 标签中的限定名枚举常量

在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了 Clang 的 `clang/lib/Parse/ParseDecl.cpp`（`ParseEnumBody`）、`clang/lib/Sema/SemaDecl.cpp`（`ActOnEnumConstant`）和 `clang/lib/Sema/SemaExpr.cpp`（`CheckCaseExpression`），了解非作用域枚举成员的查找和整数常量表达式检查。C17 6.7.2.2 和 6.8.4.2 分别规定普通枚举常量和 `case` 标签。独立编写的 C17 和 C++11 语法探针使用 Apple Clang 21.0.0，目标为 `arm64-apple-darwin27.3.0`。C++11 探针检查了用命名空间和枚举标签限定名称的两种写法。Tuzo 独立实现该行为，未复制、移植或改编上游代码或测试。参考文件采用带 LLVM 例外条款的 Apache-2.0 许可。

## 实例字段和属性的常量数组长度

ISO C17 §6.6 和 §6.7.6.2 规定数组长度的整数常量表达式及正值约束。参考 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中 `clang/lib/Sema/SemaType.cpp:2044` 的 `checkArraySize` 和 `:2134` 的 `Sema::BuildArrayType`，核对原始长度表达式如何进入语义求值。Tuzo 的实例字段和属性通过现有共享解析器保留表达式。独立的 C17 结构体探针使用 Homebrew Clang 23.1.5 在 `arm64-apple-darwin27.3.0` 通过严格语法检查。`-O0` 的 LLVM IR 将数组表示为 `[4 x [3 x i32]]`，`-O2` 中 `[3][2]` 的写入偏移为 44 字节。参考源码采用带 LLVM 例外条款的 Apache-2.0 许可，组件许可文本与 `LICENSE-CLANG` 一致。未复制、翻译或改编上游材料。

## 弱引用实例字段的声明限定符

参考 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Sema/SemaType.cpp:6875`（`handleObjCOwnershipTypeAttr`）和 `clang/lib/CodeGen/CGExpr.cpp:3010`（`CodeGenFunction::EmitStoreThroughLValue` 的弱引用分支），核对声明所有权与受管理写入的关系。Tuzo 保留前置 `__weak` 在实例字段元数据中，使现有弱写入路径能够注册槽位。源码采用带 LLVM 例外条款的 Apache-2.0 许可，见 `LICENSE-CLANG`。未复制、翻译或改编上游材料。

## LLVM 类布局中按值嵌入 C 聚合类型

ISO C17 §6.7.2.1 规定结构体成员布局，并限制嵌入包含柔性数组成员的结构体。参考同一 LLVM 修订的 `clang/lib/AST/RecordLayoutBuilder.cpp:1850`（`ItaniumRecordLayoutBuilder::LayoutField`），核对通过成员声明类型取得大小和对齐的做法。Tuzo 对定长聚合实例字段复用现有 TUIR C 聚合布局。使用同一 Clang 和目标的独立 C17 探针在 `-O0` 和 `-O2` 下均通过，验证嵌套结构体偏移为 4、后续成员偏移为 52、总大小为 56。参考源码采用带 LLVM 例外条款的 Apache-2.0 许可。未复制、翻译或改编上游材料。

## 导入的 Foundation 实例布局

LLVM builder 将 Foundation 头文件声明的实例字段纳入客户端和子类使用的记录布局，字段顺序沿用 Tuzo 的扁平类 ABI。对应 C 记录的字段顺序和填充遵循 ISO C17 §6.7.2.1。参考同一 LLVM 修订的 `clang/lib/AST/RecordLayoutBuilder.cpp:1439`（`ItaniumRecordLayoutBuilder::LayoutFields`），核对按声明顺序布局字段的行为。以 Homebrew Clang 23.1.5 为 `arm64-apple-darwin27.3.0` 编译独立 C17 探针，验证大整数数据指针偏移 16 字节、容量偏移 40 字节、总大小 48 字节。Tuzo 探针从单独编译的 Foundation 库取得对象并读取实例字段。许可见 `LICENSE-CLANG`，采用带 LLVM 例外条款的 Apache-2.0。未复制、翻译或改编上游材料。

## 多维局部变长数组（VLA）

参考了本地 `llvm-project` 检出版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中的 Clang 源码。

| 上游文件和位置 | 参考行为 |
|---|---|
| `clang/lib/Parse/ParseDecl.cpp`，`Parser::ParseBracketDeclarator` | 方括号声明符保留赋值表达式，供后续语义分析分类。 |
| `clang/lib/Sema/SemaType.cpp`，`Sema::BuildArrayType` | 区分整数常量表达式与运行时数组长度。 |
| `clang/lib/CodeGen/CodeGenFunction.cpp`，`EmitVariablyModifiedType`、`getVLASize` | 在声明处记录各维长度，将其连乘至最内层具有静态布局的元素类型。 |
| `clang/lib/CodeGen/CGDecl.cpp`，`EmitAutoVarAlloca`；`clang/lib/CodeGen/CGExpr.cpp`，`EmitArraySubscriptExpr` | 动态分配栈空间，在作用域退出时清理，下标按剩余维度缩放。 |
| `clang/lib/CodeGen/CGExprScalar.cpp`，`VisitUnaryExprOrTypeTraitExpr`、`EmitSub` | `sizeof` 对变长数组类型的表达式求值，并使用已记录的各维长度。行指针相减时，字节距离除以完整行大小。 |
| `clang/test/CodeGen/vla.c`，`f_8403108`、`test_PR8567`、`test4` | 作用域退出时恢复栈，最内层为定长数组时的 GEP，以及按多个已记录的维度缩放偏移和指针差值。 |

Tuzo 使用现有的 TUIR 栈和数组指令独立实现这些行为。未复制、移植或改编 Clang 源码或测试。已检查 Clang 和 LLVM 组件的许可证。`LICENSE-LLVM` 与上游 `llvm/LICENSE.TXT` 一致。Clang 组件文本采用相同许可条款，并保留自己的历史版权年份。Tuzo 在此处仅作参考，无需附加 Clang 组件许可文本。分发链接后的 LLVM 组件是单独的打包事项。

## C 位域的整数提升

参考了本地 `llvm-project` 检出版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中的 Clang 源码。

| 上游文件和位置 | 参考行为 |
|---|---|
| `clang/lib/AST/ASTContext.cpp`，`ASTContext::isPromotableBitField` | ISO C23 §6.3.1.1 根据位域可表示的范围选择提升后的类型，并保留相应的 `_BitInt` 类型。为兼容 GCC，Clang 也按位宽提升某些实现定义的位域类型。 |
| `clang/lib/AST/Expr.cpp`，`Expr::getSourceBitField` | Clang 跨括号、赋值、前置自增与自减以及逗号运算符右操作数追踪位域来源。显式类型转换和后置运算的结果会中断追踪。 |
| `clang/lib/Sema/SemaExpr.cpp`，`Sema::UsualUnaryConversions`、`DefaultArgumentPromotion`、`UsualArithmeticConversions`、`CheckShiftOperands` | 在确定算术和比较类型前先做提升，包括复合算术运算的左操作数，以及移位运算两个操作数各自的提升。 |
| `clang/lib/CodeGen/CGExpr.cpp`，`CodeGenFunction::EmitLoadOfBitfieldLValue` | 提取位域时先对存储的位做符号扩展或零扩展，再应用语言层面的整数提升。 |
| `clang/test/Sema/bitint-bitfield-promote.c`，一元 `+` 的 `_Generic` 断言 | C23 的一元整数提升保留声明的位精确整数类型。 |

独立 C23 探针使用目标为 `arm64-apple-darwin27.3.0` 的 Apple Clang 21.0.0（`clang-2100.4.1.1`）。LLVM 语言参考规定，同一种 LLVM 整数类型的有符号和无符号比较分别使用 `icmp slt` 与 `icmp ult`。TUIR builder 通过已有的位域加载元数据和整数转换实现这一区别。探针和实现均独立编写，未复制、移植或改编 Clang 源码或测试材料。Clang 和 LLVM 组件采用带 LLVM 例外条款的 Apache-2.0 许可，历史版权年份有所不同。`LICENSE-LLVM` 与上游 `llvm/LICENSE.TXT` 一致，仅作参考无需附加 Clang 许可文本。

## 多维 VLA 类型名的 `sizeof`

LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中的 Clang 源码用于行为参考。`clang/lib/Sema/SemaType.cpp`（`Sema::BuildArrayType`）验证长度的整数类型和元素类型的完整性。`clang/lib/CodeGen/CGExprScalar.cpp`（`VisitUnaryExprOrTypeTraitExpr`）计算大小而无需分配数组。`clang/lib/CodeGen/CodeGenFunction.cpp`（`EmitVariablyModifiedType`、`getVLASize`）先计算外层长度，再计算内层长度，并按 `size_t` 位宽将记录的值相乘。参考 `clang/test/CodeGen/vla.c`（`c`、`test_PR8567`）中的类型名查询及变长与定长的混合维度。

WG14 N3220 §6.5.4.4 和 §6.7.7.3 区分必须求值的 VLA 长度，以及可以选择不求值且不影响结果的长度。独立的 `-std=c23` 探针使用 Apple Clang 21.0.0（`clang-2100.4.1.1`），目标为 `arm64-apple-darwin27.3.0`，该目标的 `size_t` 是 `unsigned long`。检查了 AST 及 `-O0` 和 `-O2` 的 LLVM IR。Tuzo 的维度表示从最内层开始，求值时反向遍历，定长因子复用目标布局查询。Clang 给相关乘法标记 `nuw`，Tuzo 使用普通乘法。两者对可表示的对象大小给出相同结果，Tuzo 不引入 LLVM 的 poison 语义约束。未复制、移植或改编上游实现或测试材料。Clang 和 LLVM 采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## 块作用域中的多维 VLA `typedef`

WG14 N3220 §6.7.9 示例 5 规定 VLA `typedef` 的长度在该声明执行时确定，随后使用该类型名不会重新求值。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/CodeGen/CGDecl.cpp`（`EmitDecl`、`EmitAutoVarAlloca`）区分 `typedef` 求值和对象分配，`clang/lib/CodeGen/CodeGenFunction.cpp`（`EmitVariablyModifiedType`、`getVLASize`）从外到内记录并复用各维长度。另参考了 `clang/test/Analysis/cfg.c`（二维 `typedef int VLA[x][y]`）和 `clang/test/Sema/scope-check.c`（跳转绕过 VLA `typedef` 声明）。Tuzo 复用自己的局部 VLA 形状构建逻辑，只为对象生成分配与栈清理代码。独立 C23 差分测试在 LP64 Darwin arm64 上使用 Apple Clang 21.0.0（`clang-2100.4.1.1`），分别检查 `-O0` 和 `-O2`。未复制、移植或改编上游源码或测试材料。上游采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## 以 VLA `typedef` 为元素类型的数组

WG14 N3220 §6.7.7.3 和 §6.7.9 示例 5 规定了数组声明符以及如何复用 `typedef` 中已记录的长度。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/Sema/SemaType.cpp`（`Sema::BuildArrayType`）区分定长边界和变长数组类型，包括元素大小可变的数组。`clang/lib/CodeGen/CGDecl.cpp`（`EmitDecl`、`EmitAutoVarAlloca`）记录 `typedef` 各维长度并为数组对象分配存储。`clang/lib/CodeGen/CodeGenFunction.cpp`（`EmitVariablyModifiedType`、`getVLASize`）复用此前求得的内层长度。`llvm/docs/LangRef.md` 定义了降级所用的 GEP 缩放和栈保存、恢复内建函数。

独立的严格 C23 探针使用 Apple Clang 21.0.0（`clang-2100.4.1.1`），目标为 `arm64-apple-darwin27.3.0`。对比了 `-O0` 和 `-O2` 的可执行文件。两种优化级别的 Clang IR、Tuzo 生成的 IR 及经 Clang `-O2` 优化的 Tuzo IR 均确认了各维长度按声明顺序只求值一次、存储展平分配、索引按已记录的行宽缩放。Tuzo 组合现有的 VLA 形状，并复用自己的栈清理和布局规则。未复制、移植或改编上游源码或测试材料。上游采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## C 下标操作数反写

WG14 N3220 §6.5.3.2 将 `E1[E2]` 定义为 `*((E1)+(E2))`。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/Sema/SemaExpr.cpp`（`Sema::CreateBuiltinArraySubscriptExpr`）执行转换并按类型选定基址。`clang/include/clang/AST/Expr.h`（`ArraySubscriptExpr::getBase`）区分语义上的基址与操作数的书写位置。`clang/lib/CodeGen/CGExpr.cpp`（`CodeGenFunction::EmitArraySubscriptExpr`）按书写顺序生成操作数，并按行大小缩放 VLA 偏移。`clang/test/CodeGen/vla.c`（`test_PR8567`、`test4`）提供了常规下标写法的参考用例，覆盖 GEP 在定长和运行时维度上的缩放。`llvm/docs/LangRef.md` 定义了 GEP 的元素缩放和 `inbounds` 约束。

Tuzo 独立复用自己的指针偏移和 VLA 形状降级。未复制、移植或改编上游代码或测试材料。参考的 Clang 和 LLVM 源码采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## VLA 形参访问的对齐

在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/CodeGen/CGExpr.cpp`（`EmitPointerWithAlignment`、`CodeGenFunction::EmitArraySubscriptExpr`）对普通类型化指针使用所指类型的自然对齐，并将该信息经运行时行偏移传播。`clang/test/CodeGen/vla.c`（`test_PR8567`）覆盖 VLA 步长，`clang/test/CodeGen/AArch64/ABI-align-packed.c` 覆盖 packed 数据访问时降低的对齐要求。`llvm/docs/LangRef.md` 规定了 `load` 和 `store` 的地址对齐保证。Tuzo 按 VLA 形参签名中记录的元素类型查询目标布局，并通过现有的指针来源分析传播对齐信息。未复制、移植或改编上游代码或测试材料。上游采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## 多维 VLA 形参

在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/AST/ASTContext.cpp`（`ASTContext::getAdjustedParameterType`、`ASTContext::getSignatureParameterType`）实现 C 的数组形参调整。`clang/lib/CodeGen/CodeGenFunction.cpp`（`StartFunction`、`EmitVariablyModifiedType`、`getVLASize`）在函数入口对原声明符求值，并将记录的维度相乘。`clang/lib/CodeGen/CGExpr.cpp`（`CodeGenFunction::EmitArraySubscriptExpr`）用乘积缩放指针索引，参考用例为 `clang/test/CodeGen/vla.c`（`test_PR8567`）。`llvm/docs/LangRef.md` 定义了指针索引及加载、存储的对齐约束。

Tuzo 将调整后的形参表示为单个指针，在现有的不透明行类型编码中记录内层维度，并通过局部 VLA 降级重建嵌套形状。独立使用 Apple Clang 21.0.0（`clang-2100.4.1.1`，arm64 macOS），在 `-O0` 和 `-O2` 下对比了 C23 运行行为、LLVM IR 及混合链接对象文件时的 ABI。未复制、移植或改编上游代码或测试材料。参考源码采用带 LLVM 例外条款的 Apache-2.0 许可，现有 `LICENSE-LLVM` 已包含上游许可文本，仅作参考无需额外声明。

## 对局部 VLA 整体取址

WG14 N3220 §§6.3.2.1、6.5.4.2、6.5.4.4 和 6.5.7 规定了数组到指针的转换、取地址与间接访问、`sizeof` 和加减运算符。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/Sema/SemaExpr.cpp`（`CheckAddressOfOperand`）生成指向操作数类型的指针。`clang/lib/CodeGen/CGExprScalar.cpp`（`VisitUnaryAddrOf`、`VisitUnaryExprOrTypeTraitExpr`、`emitPointerArithmetic`）复用现有左值地址，并按记录的数组形状缩放偏移和大小。`clang/test/CodeGen/vla.c`（`test_PR8567`、`test4`）展示了运行时维度和定长维度混合时的缩放。LLVM `getelementptr` 的约束见 `llvm/docs/LangRef.md`。

Tuzo 独立记录展平栈分配所对应的完整逻辑类型，对局部指针声明符和整个对象的取址表达式均复用自己的 VLA 形状降级。独立的 C23 探针使用 Apple Clang 21.0.0（`clang-2100.4.1.1`，`arm64-apple-darwin27.3.0`），检查了 AST 类型、运行行为以及 `-O0` 和 `-O2` 的 IR。未复制、移植或改编上游源码或测试材料。参考文件采用带 LLVM 例外条款的 Apache-2.0 许可，现有 `LICENSE-LLVM` 已包含相关文本，仅作参考无需额外声明。

## 生成 C 中的多维数组指针声明符

WG14 N3220 §§6.7.7.2–3 规定指针分组和数组声明符。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了 `clang/lib/AST/TypePrinter.cpp`（`printPointerBefore`、`printPointerAfter`、`printVariableArrayBefore`、`printVariableArrayAfter`），确认名称和限定符放在指针分组内部，而数组长度放在分组之后，并从最外层开始排列。参考 `clang/test/Sema/vla.c` 和 `clang/test/CodeGen/vla.c`（`test_PR8567`、`test4`）中的定长与变长混合维度及索引规则。`llvm/docs/LangRef.md` 记录了验证生成 IR 时使用的 `getelementptr` 缩放约束。

Tuzo 的 C 生成器将自身从最内层开始的类型表示按 C 源码顺序输出，并在生成语句时保留声明符分组。独立 C23 探针使用 Apple Clang 21.0.0（`clang-2100.4.1.1`，`arm64-apple-darwin27.3.0`），检查声明类型，对比 `-O0` 和 `-O2` 下的行为及 LLVM 指令，包括从 Clang 单独编译的翻译单元发起的调用。未复制、移植或改编上游代码或测试材料。参考的 Clang 和 LLVM 文件采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## 通过 TUIR 使用 Darwin SDK 的 `fd_set`

WG14 N3220 §§6.5.4.4、6.7.7.3 和 6.7.5 分别描述不求值的 `sizeof` 操作数、数组长度和内联函数说明符。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了 `clang/lib/Lex/Preprocessor.cpp`（`Preprocessor::HandleIdentifier`）的宏展开、`clang/lib/Sema/SemaType.cpp`（`Sema::BuildArrayType`）的常量数组长度、`clang/lib/CodeGen/CGBuiltin.cpp`（`CodeGenFunction::EmitBuiltinExpr`、`BI__builtin_bzero`）的清零操作，以及 `clang/lib/CodeGen/CGExprScalar.cpp`（`CK_PointerToIntegral`）的函数地址转换。另参考 `clang/lib/CodeGen/CodeGenModule.cpp`（`CodeGenModule::shouldEmitFunction`）、`clang/lib/AST/Decl.cpp`（`FunctionDecl::isInlineDefinitionExternallyVisible`）和 `clang/lib/AST/ASTContext.cpp`（`basicGVALinkageForFunction`），区分编译可调用的函数体与生成外部定义。`llvm/docs/LangRef.md` 规定了 `llvm.memset` 和 `ptrtoint`。

独立探针在 C23 下使用 Apple Clang 21.0.0（`clang-2100.4.1.1`，`arm64-apple-darwin27.3.0`），覆盖 `-O0` 和 `-O2`。检查了 SDK 中 128 字节的 `fd_set` 布局、`FD_ZERO` 目标只求值一次，以及 `FD_SET` 跨 32 位字边界时的位位置。SDK IR 探针的目标是 `arm64-apple-macosx27.2.0`。Tuzo 将 SDK 中受支持的内联函数体编译为内部函数，供直接调用，取址则绑定到原先的外部符号。参考的 LLVM 和 Clang 文件采用带 LLVM 例外条款的 Apache-2.0 许可。Tuzo 独立实现该行为，未复制、移植或改编上游源码或测试材料。现有 `LICENSE-LLVM` 已包含上游许可文本。

## 定长字符数组带花括号的字符串初始化器

ISO C11 6.7.9p14（C99 6.7.8p14）允许用字符串字面量初始化字符类型数组，字符串字面量可以用一对可选的花括号包围（`char s[4][5] = { {"abcd"}, ...}`）。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了 `clang/lib/Sema/SemaInit.cpp`（`InitListChecker::CheckArrayType` 去除该层花括号，`CheckStringInit` 检查长度），以及 `clang/test/Sema/array-init.c`（`test2` 接受 `{ "weird stuff" }`，`test3`/`c2` 检查多余元素，`c3`/`c4` 检查恰好容纳和超长，`r5` 检查省略行花括号，`r9` 检查超长）。再包一层花括号会被当成标量外多余的花括号而拒绝。独立 C 探针使用 Apple Clang 21.0.0（`clang-2100.4.1.1`，`arm64-apple-darwin27.3.0`），检查 `-std=c89 -pedantic-errors -fsyntax-only`，并对比 `-O0` 与 `-O2` 的运行输出。Tuzo 复用现有的 `InitNode::Bytes` 路径和零填充，新判定逻辑位于 `crates/tuir_builder/src/globals.rs`（`Builder::build_init_node`、`Builder::initializer_string_bytes`）。未复制、移植或改编上游代码或测试材料。参考的 Clang 文件采用带 LLVM 例外条款的 Apache-2.0 许可，现有 `LICENSE-LLVM` 已包含相关文本，仅作参考无需额外声明。

最左侧维度省略时，仍按用于初始化整个对象的字符串长度推导。`char a[] = {"abcd"}` 有 5 个元素，内嵌 NUL 同样计入长度（`char e[] = {"a\0b"}` 有 4 个元素）。上述 Clang 参考（`InitListChecker::CheckArrayType`、`CheckStringInit`、`clang/test/Sema/array-init.c`）也涵盖了省略长度和多余元素诊断。省略每行花括号时，也允许用不改变语义的圆括号包围每个行字面量（`char r[][5] = {("ab"), ("cd")}`），与 Clang 将带圆括号的表达式视为透明的基本表达式，以及 Tuzo 的 `Builder::build_init_node` 去除圆括号的行为一致。Tuzo 的 `Builder::infer_array_length` 和 `Builder::build_array_init_items`（`crates/tuir_builder/src/globals.rs`）沿用 `Builder::build_init_node` 的规则，适用于字符类元素、可选的一对花括号和不改变语义的圆括号。如果字面量后还有元素，就按元素数量处理。因此 `{"abcd", 1}` 仍在第二个元素的源码位置报告 `excess elements in char array initializer`。使用同一 Clang 的独立探针覆盖了文件作用域、自动和局部静态存储期、`sizeof`、末尾及内嵌字节、整数组和省略行花括号时的圆括号、字符指针数组、数值数组，以及 `char rows[][5]` 的外层行数推导。Clang 和 Tuzo 在 `-O0` 与 `-O2` 下的 IR 给出了相同的全局对象形状和字节。

## TUIR 中带整数类型转换的宏

ISO C11 6.3.1.3 规定了整数类型转换中的保值和模 2 的位宽次幂规则，6.10.1 规定以替换列表替换对象式宏。以 Apple Clang 21.0.0（`clang-2100.4.1.1`，`arm64-apple-darwin27.3.0`，C23）作为黑盒参照。`clang -E` 和 `clang -dM -E` 给出的 `CLOCKS_PER_SEC` 为 `((clock_t)1000000)`，`clang -Xclang -ast-dump` 将带括号的表达式标为 `'clock_t':'unsigned long'`，并给出 `IntegralCast`。独立探针在 `-O0` 与 `-O2` 下确认 `sizeof(CLOCKS_PER_SEC) == sizeof(unsigned long) == 8`，其值为 `1000000`。SDK 中的 `clock_t` 经 `__darwin_clock_t` 解析为 `unsigned long`。

Tuzo 识别头文件中形如 `((TYPE)LITERAL)` 的对象式宏（外层括号可选），通过现有头文件 `typedef` 链或标准整数关键字解析 `TYPE`，按目标类型的位宽和符号性规范化字面量，然后降级为 `int.const`。指针、浮点、仅加括号而无类型转换的形式（如 `EOF`）等仍会明确报出 C2d 能力范围错误。实现位于 `crates/tuir_builder/src/lib.rs`（`macro_header_global`、`cast_integer_literal`、`integer_cast_type`、`integer_constant_text`、`Builder::emit_header_cast_integer`）。未复制、移植或改编上游源码或测试材料。上游采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## `long double` 浮点常量后缀

ISO C23 6.4.4.2 规定浮点常量的 `f`/`F` 和 `l`/`L` 后缀分别表示 `float` 和 `long double`，整数后缀 `u`/`U` 和 `l`/`L` 仅适用于整数常量。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/Lex/LiteralSupport.cpp`（`NumericLiteralParser` 构造函数的 `l`/`L` 分支）接受浮点常量上的 `l`/`L` 并设置 `isLong`，拒绝浮点常量的重复后缀 `ll`/`LL`。`clang/lib/Sema/SemaExpr.cpp`（`Sema::ActOnNumericConstant` 的浮点字面量分支）在 `isLong` 为真时选择 `LongDoubleTy`。`clang/test/Lexer/rdr-6096838.c` 和 `clang/test/Lexer/rdr-6096838-2.c` 涵盖带 `L` 后缀的十六进制浮点常量，`clang/test/Sema/builtins.c` 与 `clang/test/Sema/constant-builtins-2.c` 使用了 `1.0L`。当常量写法已经含小数点或指数时，Tuzo 的词法分析器将 `l`/`L` 读作浮点后缀并生成不带后缀的 `Float` 词法单元。整数的 `L`/`l` 仍走整数后缀路径。前端仍以 `Double` 表示 `long double`（`crates/parser/src/parser.rs` 中已有的近似表示），该字面量的值和类型遵循这一模型。

独立 C23 探针使用 Homebrew Clang 23.1.5（`arm64-apple-darwin27.3.0`），在 `-O0` 和 `-O2` 下对比 Clang、TUIR LLVM 后端与旧的生成 C 路径，覆盖文件作用域和局部静态 `long double` 初始化器及表达式。未复制、移植或改编上游源码、测试或测试材料。上游采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## `_Bool` 关系运算和按位取反操作数的整数提升

ISO C23 6.3.1.1p2 规定，如果 `int` 能表示 `_Bool`、字符类型和短整数类型的所有值，则整数提升应将这些类型转换为 `int`。6.5.8p3 规定对关系运算的操作数应用通常算术转换，6.5.3.3p1 规定在一元 `~` 和 `-` 之前应用整数提升。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，`clang/lib/Sema/SemaExpr.cpp` 通过 `Sema::UsualUnaryConversions` 实现提升，`Sema::CreateBuiltinUnaryOp` 的 `UO_Not` 分支调用该函数，`Sema::CheckCompareOperands` 经 `checkArithmeticOrEnumeralCompare` 调用 `Sema::UsualArithmeticConversions`。`clang/test/Sema/warn-bitwise-negation-bool.c` 接受对 `_Bool b` 执行 `i = ~b;`，`clang/test/Sema/bool-compare.c` 涵盖布尔表达式的关系和相等比较。Tuzo 的 TUIR builder 对含 `_Bool` 操作数的关系比较使用已有的整数提升路径，替代直接发射 `cmp.slt` 的快速路径。`~` 接受 `_Bool` 并先将其提升为 `c_int`。`==`、`!=`、一元 `-` 以及其他整数类型沿用原有路径。

独立 C23 探针使用 Homebrew Clang 23.1.5（`arm64-apple-darwin27.3.0`），在 `-O0` 和 `-O2` 下对比 `_Bool` 的 `<`、`<=`、`>`、`>=`、`~`、`==`、`!=`、一元 `-`，以及和 `int`、`unsigned`、`signed char` 混合的情况。TUIR 生成的 LLVM IR 显示了提升后的 `i32` 比较和 `xor i32 -1`。未复制、移植或改编上游源码、测试或测试材料。上游采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## ISO C 的 `register` 存储类

ISO C23 6.7.1p6 的脚注规定，不能计算 `register` 对象任何一部分的地址，无论是用一元 `&` 显式取址，还是通过数组到指针的隐式转换，因此 `sizeof` 是唯一可用于 `register` 数组的运算符。6.5.3.2p1 规定 `&` 要求操作数为非 `register` 对象的左值，6.9p2 规定外部声明不得使用 `auto` 或 `register`。在 LLVM 修订版本 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中，参考了以下位置。

- `clang/lib/Sema/SemaExpr.cpp` 的 `getPrimaryDecl`（第 15172 行）、`Sema::CheckAddressOfOperand`（第 15265 行）及设置 `AddressOfError = AO_Register_Variable` 的 `SC_Register` 分支（第 15441 行）。第 15234 行通过 `diag::err_typecheck_address_of` 在运算符位置报告错误。
- `clang/lib/Sema/Sema.cpp` 的 `Sema::ImpCastExprToType` 中的 `CK_ArrayToPointerDecay` 分支（第 823–852 行），在 `E->getExprLoc()` 处拒绝 `register` 数组退化。
- `clang/lib/Sema/SemaDecl.cpp` 对文件作用域 `SC_Auto`/`SC_Register` 的拒绝（第 7935–7943 行），以及 `getFunctionStorageClass` 的 `SC_Register` 分支（第 9665–9675 行）。诊断使用 `clang/include/clang/Basic/DiagnosticSemaKinds.td`（第 7976–7985 行）的 `err_typecheck_sclass_fscope` 和 `err_typecheck_sclass_func`。

`clang/test/Sema/expr-address-of.c` 给出了接受边界。`register` 对象的 `&x[10]`、`&y` 及 `x0` 的数组退化会被拒绝。对 `register` 指针，`&(*x0)` 和 `&(*(x1 + 1))` 可用。`sizeof(x0)` 是允许的 `register` 数组用法。Tuzo 的独立实现位于 `crates/parser/src/parser.rs`（在类型说明符之间读入存储类、声明开头的 `allow_register_spec`、形参的 `is_register`）、`crates/cst/src/cst.rs`（`CstParam::is_register`）、`crates/checker/src/lib.rs`（`lookup_scope_var_binding`、`addr_operand_is_register`、`expr_base_is_register_array` 以及 `check_decl` 对作用域和函数的检查）和 `crates/codegen/src/codegen.rs`（`emit_attrs_prefix`、`convert_decl` 的形参与定义前缀）。专项测试在 `crates/tuzoc/tests/register_storage.rs`。

独立探针使用 Homebrew Clang 23.1.5（`arm64-apple-darwin27.3.0`），以 `-fsyntax-only` 检查 C23 和较早方言。覆盖了存储类说明符逆序、重复 `register`、文件作用域和函数上的用法、`register` 数组和指针、`&*p` 与 `&p[i]`、结构体成员和嵌套数组的取址、与 `_Alignas` 的冲突以及形参调整。C17 6.3.2.1p3 和 C23 6.3.3.1p3 将 `register` 数组转换归为未定义行为，这与一元 `&` 的约束有别。Clang 对直接引用声明的情况报硬错误，属于诊断策略，标准并未要求诊断所有此类情况。后续 C11、C17 和 C23 探针区分了 `sizeof` 内部发生的转换与整个数组作为操作数的情况，也区分了数组形参调整与数组对象转换。它们还区分了 `&a[0]`（在 `a` 处诊断转换）和 `&s.field[0]`（对 `register` 结构体的数组成员显式取址，在 `&` 处诊断）。对说明符顺序和 C23 兼容性，还参考了同一修订版本中的 `clang/lib/Sema/DeclSpec.cpp`（`DeclSpec::SetStorageClassSpec` 第 637 行、`DeclSpec::SetStorageClassSpecThread` 第 699 行）和 `clang/test/Sema/constexpr.c`（第 52–54 行）。checker 在值转换上下文中接入直接引用检查，并使用聚合字段的声明类型，在显式取址时区分数组子对象和经指针间接访问的存储。仅凭新增的直接引用检查无法拒绝带括号表达式或成员表达式的数组退化。该实现尚未覆盖 Block 字面量形参、少见的声明符位置，以及 `__real__` 或向量分量操作数。未复制、移植或改编上游源码、测试或测试材料。上游采用带 LLVM 例外条款的 Apache-2.0 许可，仅作参考无需附加许可文本。

## C 头文件宏的可见性

ISO C17 6.10.2 和 6.10.3（含 6.10.3.4 的重扫描和 6.10.3.5 的定义期限）要求按预处理顺序处理头文件和宏。在 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1`，`clang/lib/Lex/Preprocessor.cpp` 中的 `Preprocessor::HandleIdentifier` 在遇到标识符时查找当前宏定义。`clang/lib/Lex/PPDirectives.cpp` 中的 `Preprocessor::HandleIncludeDirective` 和 `Preprocessor::HandleUndefDirective` 分别处理包含和取消定义。`clang/test/Preprocessor/macro_rescan.c` 展示了如何在上下文中重扫描替换列表。Tuzo 复用现有的 Rust 宏展开器，在每个 C 头文件指令处更新宏表，再展开后续源码。两个后端共用这条路径。

独立探针使用 Homebrew Clang 23.1.5（`arm64-apple-darwin27.3.0`），以 C17、C23 对照 Tuzo 的生成 C 和 LLVM 路径，覆盖宏可见性、重新定义、别名重扫描、`#undef` 诊断及 Darwin SDK 的 `R_OK` 和 `W_OK`。运行探针在 `-O0` 和 `-O2` 下均通过。未复制、翻译或改编上游源码或测试素材。参考文件采用 Apache-2.0 with LLVM exceptions。

在同一 LLVM 修订中，`clang/lib/Lex/PPMacroExpansion.cpp` 的 `Preprocessor::HandleMacroExpandedIdentifier` 处理重扫描中的函数式宏调用。Tuzo 的两条管线都将头文件中的函数式宏交给共用的 Rust 展开器，包括 Darwin SDK 中的 `TIOCGWINSZ` → `_IOR` → `_IOC`。对于 LLVM 原子调用，`clang/lib/Frontend/InitPreprocessor.cpp` 的 `InitializePredefinedMacros` 在进入头文件前提供目标的 `__ATOMIC_*` 常量。Tuzo 将从编译器查询到的对应值预先加入按源码顺序处理的宏表。这些变更复用 Tuzo 自身的实现，未复制、翻译或改编上游代码。

`<stdarg.h>` 展开后的调用复用 TUIR 现有的 `va_list` 操作。同一 LLVM 修订的 `clang/lib/Headers/__stdarg_va_arg.h` 和 `__stdarg_va_copy.h` 提供内建函数拼写，`clang/lib/Sema/SemaChecking.cpp` 的 `Sema::BuiltinVAStart` 区分参数数量，`clang/lib/CodeGen/CGBuiltin.cpp` 的 `CodeGenFunction::EmitBuiltinExpr` 使用相同的降级逻辑处理两个初始化内建函数。参考测试为 `clang/test/Sema/c23-varargs.c` 和 `clang/test/CodeGen/varargs.c`。ISO C17 和 C23 的 7.16.1.4 规定公开宏的语义，内建函数拼写属于 Clang 扩展。独立探针在 arm64 Darwin 上用 Clang 23.1.5 检查 C17/C23 的宏展开、内建函数参数数量及 `-O0` 和 `-O2` 下的 `llvm.va_*` 生成。未复制、翻译或改编采用 Apache-2.0 with LLVM exceptions 的上游材料。

## ARC 强实例字段赋值中的 C 空指针常量

参考 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中 `clang/lib/AST/Expr.cpp` 的 `Expr::isNullPointerConstant`，核对带括号的空指针常量及符合条件的整数零到 `void *` 的转换。TUIR 在判断强实例字段赋值右侧的所有权时复用自身的空指针常量判定；赋值仍遵循 Tuzo 现有的 ARC 替换规则，释放字段旧值。未复制、翻译或改编 Clang 源码。LLVM 运行时回归在 `-O0` 和 `-O2` 下验证了 `<stddef.h>` 的 `NULL` 和显式 `(void *)0`。

## 块作用域 C 复合字面量

参考 LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 中 `clang/lib/CodeGen/CGExpr.cpp` 的 `CodeGenFunction::EmitCompoundLiteralLValue`，核对 C17 §6.5.2.5 的存储与求值行为。TUIR 复用自身的局部初始化逻辑构造无名对象，并使用现有的加载与数组退化操作读取它。上游文件采用 Apache-2.0 WITH LLVM-exception 许可。未复制、翻译或改编上游源码。独立 C17 运行探针在 arm64 Darwin 上用 Homebrew Clang 23.1.5 的 `-O0` 和 `-O2` 验证。

## C 聚合初始化器的花括号省略

行为参考：C17 §6.7.9 第 17–21 段；LLVM 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Sema/SemaInit.cpp`（`InitListChecker::CheckSubElementType` 和 `CheckImplicitInitList`）及 `clang/test/Sema/array-init.c`（`q` 和 `r3`）。TUIR 独立实现了按显式花括号层级维护当前子对象路径的遍历，并复用该遍历推断未指定的数组长度。未复制、翻译或改编上游源码；参考文件采用 Apache-2.0 WITH LLVM-exception 许可。CLI 探针在 arm64 Darwin 上与 Homebrew Clang 23.1.5 的 C17 模式对照，验证了 `-O0` 和 `-O2` 下的运行结果。

## 迁移规则

新的前端工作以书面行为规范和黑盒差分测试为依据，用 Rust 独立实现。Clang 和 chibicc 可用于参考标准行为、算法和测试。要将其源码复制到 Tuzo 模块，须先独立审查各文件的来源。Tuzo 的 IR 由项目自行定义和实现。chibicc 的语法分析与类型结果必须适配到 Tuzo 的 AST/HIR，再经过独立的 TUIR builder 和验证器降级。

如果某个模块确实移植、改编或复制自第三方源码，合并前须记录准确的上游路径、修订版本、来源关系和许可证。混合多种来源的文件须标明每个来源的边界。

## 许可证

- LLVM/Clang 许可文本 [`LICENSE-LLVM`](LICENSE-LLVM)
- chibicc 许可文本 [`LICENSE-CHIBICC`](LICENSE-CHIBICC)
- Tuzo 项目许可文本 [`LICENSE`](LICENSE)

## LLVM 运行时对象指针

C17 §§6.5.2.2、6.5.16.1 和 6.8.6.4 规定调用实参与返回值的转换。C 兼容性对照为 LLVM/Clang 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/Sema/SemaExpr.cpp:9581`（`checkPointerTypesForAssignment`，`:9670` 检查所指类型兼容性）。Tuzo 的 `runtime.h` 为类元数据和对象指针提供 `NPClass`、`NPObject` 两个 C 结构标签，LLVM builder 接通两套运行时表示。Homebrew Clang 23.1.5 在 C17 模式确认 `NPObject *(NPClass *)` 声明，在 `arm64-apple-macosx27.2.0` 的 `-O0` 和 `-O2` 均发射 `ptr @tuzo_alloc(ptr)`。Clang 许可证保存在 [`LICENSE-CLANG`](LICENSE-CLANG)。没有复制、翻译或改编上游材料。

## 自动弱槽与 Block 按值弱捕获

参考 LLVM/Clang 修订 `8e8d8275f59dfb334be9b67d9929b92e09f4b1c1` 的 `clang/lib/CodeGen/CGDecl.cpp:2284`（`EmitAutoVarCleanups`）及 `clang/lib/CodeGen/CGBlocks.cpp:782`（`EmitBlockLiteral`）、`:1862`（`pushCaptureCleanup`）、`:1927`（`GenerateCopyHelperFunction`，`:1990` 复制弱字段），确认自动存储退出时的清理与 Block 副本独立管理弱字段的语义。Tuzo 使用自己的弱引用表和现有 Blocks ABI 降低。Clang 许可证保存在 `LICENSE-CLANG`。没有复制、翻译或改编上游材料。
