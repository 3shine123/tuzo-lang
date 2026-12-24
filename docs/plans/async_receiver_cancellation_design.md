# 异步接收者、取消与任务终态

> 状态：首版语言设计基线，不是已实现功能清单。下文区分现有行为、已确认的写法、尚未实现的设计规则及仍需验证的实现细节。
> 范围：后续设计、探针和验收仅针对 TUIR → LLVM。已有 C 管线与 legacy EH 结果仅作历史对照；C ABI 互操作仍属设计范围，不要求支持旧编译管线。

## 第一阶段验收状态

**第一阶段已在 macOS arm64 范围内验收。** 默认 hosted TUIR → LLVM 路径覆盖同 TU 自动局部值/表达式临时值、成功/失败/取消终态、原异常身份、直接与共享观察、挂起/唤醒取消、清理与嵌套清理、ARC payload 生命周期和公开访问器。当前异步套件 `cargo test -q -p tuzoc --test async_main` 为 71/71；`cargo test --workspace -q` 退出 0；`./test_all.sh -j8` 为 285/292、0 失败、7 项预期失败；LLVM multi-TU 为 19/19；EH 差分为 8/8；ARC intern ASan 使用同版 Homebrew LLVM 通过且无报告；`git diff --check` 无诊断。Outcome 仍不承诺跨 TU 值 ABI；Linux hosted 运行、真实非栈式宿主、跨 TU Outcome ABI、`immutable` 和新方法修饰符均在本阶段之外。

**历史回归基线（新增嵌套清理用例之前）。** 加入函数内 typedef 支持及枚举回归后，macOS arm64 上 `cargo test --workspace --quiet` 退出 0；另跑异步全套 68/68、无跳过。`./test_all.sh -j8`、LLVM multi-TU、EH 差分、ARC intern ASan 及 `git diff --check` 均通过。ASan 使用同一 Homebrew LLVM 的 `OPT` 和 `CLANG`；单独指定 `OPT` 时，系统 Clang 无法解析该版本生成的 IR。集成 285/292 通过、7 项预期失败、0 项意外失败，其中 35 项 ARC→MRC 重试不计作 ARC 证据；multi-TU 19/19，EH 差分 8/8，ARC intern ASan 实际运行且无报告，但只覆盖 intern 生命周期。

**同步工厂与取消（区分返回约定）。** 同步对照 `synchronous_factory_return_balances_arc` 在 macOS arm64 的 `-O0` 和 `-O2` 覆盖直接分配、显式 `np_returns_retained` 工厂和未标注 `static` 工厂；三者都验证对象在 autorelease pool 内使用期间存活，并在池排空后恰好析构一次。TUIR Builder 仅对函数体为单一顶层 `return` 且直接返回已知 +1 消息的本 TU `static` 同步工厂推导 `Retained`；其他未标注调用约定仍保持 `Unspecified`，不改变外部/公开 ABI。`task_outcome_discards_object_return_cancelled_during_finally` 也同时运行直接分配、显式 retained 与未标注工厂；两档优化下外层 defer 在取消清理中观察载荷仍存活，取消时恰好析构一次且任务计数恢复。完整 async_main 71/71、Rust workspace（所有套件通过）、`./test_all.sh -j8` 285/292（7 项预期失败、0 失败）、LLVM multi-TU 19/19、EH 差分 8/8、ARC intern ASan（无 sanitizer 报告）及 `git diff --check` 均通过。

**未标注函数边界。** 一般未标注同步函数仍在 TUIR 中保持 `ResultOwnership::Unspecified`；它不等同于显式 `np_returns_not_retained`。仅本 TU `static`、同步、ARC 模式下且函数体可精确证明为单一顶层直接返回 +1 消息的工厂，在 Builder 生成 TUIR 前被归一为 `Retained`。此局部推导不改变外部/公开符号 ABI，不通过 Outcome 单独发明另一套同步调用约定；复杂控制流或非直接消息表达式不推导。

**Hosted M2 同步 checked EH（已验证）。** Darwin arm64 上，默认 TUIR 编译的同步 `@throw` 对象在链接 `-D__TUZO_ASYNC_M2` 构建的 `runtime.c` 时原先缺少 `__tuzo_eh_set_origin`（`nm -u` 确认引用）。来源存储和访问器移出栈式调度条件后，`synchronous_checked_eh_links_against_m2_runtime` 直接用运行时源码链接，不经过 `libtuzo.a`，在 `-O0` 和 `-O2` 下均捕获指针相等的原异常。该修复不为 M2 启用 Outcome。`-ffreestanding` 在编译器中关闭取消及来源插桩（`Pipeline::supports_task_cancellation` 和 checked EH 的 source-map 参数），因此独立的 `runtime_freestanding.c` 不需为这条路径增加来源符号；这项源码核对不是裸机运行验证。Darwin M2 用例也不能代替真实非栈式宿主测试。

**平台范围。** 本轮收尾仅覆盖 macOS arm64 默认 hosted TUIR → LLVM。Ubuntu arm64 的 legacy 和 freestanding 探针均验证了直接和共享观察的前端拒绝；默认 hosted 路径临时绕过 glibc 头文件索引错误后仍被 LLVM 后端的 Darwin LP64 限制拒绝，未生成可运行二进制。Linux 和真实非栈式宿主运行验收延期。

**历史验证：异常来源。** `cargo test -q -p tuzoc --test async_main` 为 64 项通过、无跳过，`git diff --check` 通过。原始来源探针已解除忽略：`cancelled_task_reports_original_throw_locations` 在 `-O0`、`-O2` 分别验证直接传播和经 `await` 传播都报告导入文件中的原始 `@throw`（第 2、5 行，按顺序），且终态仍为取消、任务计数恢复。同对象双次抛出的探针继续要求恰好析构一次；无来源的 C 运行时探针仍要求不附加来源。扩展后的同一用例在 `-O0`、`-O2` 验证：内层 `@finally` 捕获另一对象后，取消报告仍指向原始第 4 行，经 `await` 的报告指向第 15 行；非取消对照捕获的对象与原始对象指针相等。来源实现所在工作树的 `cargo test --workspace`、`./test_all.sh -j8`、LLVM multi-TU（19/19）和 EH 差分（8/8）均退出 0；随后只扩展测试夹具，重跑 async 全套 64/64、无跳过，`git diff --check` 通过。全量集成 285 项通过、7 项预期失败，其中 35 项 ARC→MRC 重试不作为 ARC 证据。仍须核对其他异常状态恢复边及本表列出的局部值和 ARC 边界，不能据此判定验收完成。下方保留历史复现；其中数组衰变问题已修复，不再是当前失败。

| 要求 | 当前证据与边界 |
|---|---|
| 成功、失败及异常身份 | `task_outcome_observes_without_rethrowing` 覆盖直接成功、直接失败及共享失败的重复观察；失败观察不隐式重抛，并保留原异常身份。共享成功由 `task_outcome_owns_active_payload_until_last_copy_exits` 中的共享 `void` 重复观察以及 `task_outcome_cancel_shared_observer_after_wake` 的存活 waiter 收到 `37` 覆盖；`task_outcome_checks_accessor_state_independently_of_nil_payload` 覆盖成功 `nil` 与错误分支访问。 |
| ARC 与对象生命周期 | `task_outcome_owns_active_payload_until_last_copy_exits` 覆盖缓存、复制、自赋值、替换、异常载荷、显式重抛身份及表达式临时值析构；`task_outcome_releases_payload_on_scope_jumps` 覆盖 break/continue/goto 退出。`task_outcome_discards_object_return_cancelled_during_finally`、`task_outcome_discards_object_return_cancelled_during_terminal_defer` 覆盖取消时暂存的对象返回；同 TU 静态同步工厂另由 `synchronous_factory_return_balances_arc` 对直接分配、显式 retained 和未标注工厂做独立池排空对照。尚未覆盖跳转与挂起清理组合的所有路径。 |
| 取消、清理及任务计数 | `task_outcome_observes_generated_task_cancelled_before_entry`、`task_outcome_cancellation_skips_direct_operand`、`task_outcome_cancel_parked_direct_observer`、`task_outcome_cancel_parked_shared_observer`、`task_outcome_cancel_shared_observer_after_wake` 覆盖入体前、求值前/期间、挂起和唤醒后取消；共享 waiter 取消不取消目标，并有 survivor 正常完成控制。`task_outcome_masks_pending_cancellation_during_finally_wait`、`task_outcome_masks_cancellation_during_defer_wait`、`ordinary_await_runs_nested_defer_on_cleanup_cancellation` 覆盖清理屏蔽和嵌套清理；`task_outcome_restores_pending_exit_after_nested_cleanup_catch` 验证内层异常捕获后恢复原异常身份或取消终态。具体用例各自断言的清理顺序、payload 析构和 `tuzo_task_live_count()` 以测试断言为准，不能推广为每个取消夹具都核对三者。 |
| 清理异常报告 | `cancelled_task_reports_cleanup_failure_without_waiters` 检查无 waiter 时的诊断、来源行、恰好报告一次，以及报告对象在任务之外的调度器上下文中释放；`failed_await_in_defer_replaces_or_preserves_pending_exit` 和 `ordinary_failed_await_preserves_cleanup_exit_priority` 覆盖未捕获、内部捕获、显式观察的失败交付与优先级。不是所有跨循环/标签跳转及每种多异常交错均已覆盖。 |
| 公开访问器与载荷类型 | `task_outcome_accessor_type_contract` 覆盖 `void`、访问器类型和非法 `void value`；`task_outcome_preserves_integer_and_pointer_payload_types`、`task_outcome_matches_ordinary_await_for_scalar_payloads`、`task_outcome_value_preserves_enum_type_for_switch` 覆盖类型和值。 |
| 自动局部值与后端边界 | `task_outcome_rejects_source_signatures`、`task_outcome_rejects_nonlocal_storage`、`task_outcome_cannot_escape_through_block_capture`、`task_outcome_rejects_variadic_argument`、`task_outcome_rejects_address_and_raw_byte_operations`、`task_outcome_rejects_arrays_but_allows_local_copies` 及 typedef/typeof 回归覆盖已列拒绝和合法局部复制；legacy/freestanding 的所测观察形式被拒绝。此处不等于任意未测语法形态均已覆盖。 |

**函数内 Outcome typedef（已验证）。** 修复前，合法的 `typedef NPTaskOutcome<int> Local; Local copy = result;` 在 typedef 声明处报 `unsupported local scalar typedef type`；别名数组则已收到 Outcome 专用诊断。TUIR 现复用块级别名绑定，仅额外接受已降级的 Outcome 类型。`task_outcome_block_typedef_preserves_local_storage_rules` 在 `-O0`、`-O2` 验证两层别名的局部复制和访问器，并要求别名数组、静态存储和取址收到各自的专用诊断。对象载荷回归在两档优化下验证别名复制、原异常身份和析构计数。完整异步套件 67/67，`git diff --check` 通过；顶部的全工作区及集成基线早于此次 TUIR 变更。

**Outcome 指针转换（已验证）。** 在 `async main` 以 `unsigned char bytes[64] = {0};` 准备缓冲区，默认 LLVM 的 `-c` 曾接受 `(void)*(NPTaskOutcome<int> *)bytes;`，绕过只在初始化和赋值时执行的限制；未运行该表达式，也未据此断言发生了字节读取。`task_outcome_rejects_address_and_raw_byte_operations` 现在要求在指针转换处拒绝，无论读取结果被丢弃还是赋给 Outcome；合法局部复制仍在 `-O0` 和 `-O2` 通过。

**初始化列表和显式转换（已验证）。** 同一 `async main` 中，`struct Box { int n; } box = {result};`、`(int)result` 和 `(void *)result` 原先由 TUIR 的聚合转换诊断拒绝。`task_outcome_rejects_address_and_raw_byte_operations` 现要求普通、非首项、指定、嵌套初始化及丢弃复合字面量中的 Outcome 元素收到专用诊断；显式转整数和指针同样由检查器拒绝。合法局部复制后用 `[copy value]` 初始化普通结构体，在 `-O0` 与 `-O2` 都读取到 42。异步套件 64/64，`git diff --check` 通过。`__typeof__(result) copy = result` 现在在 `-O0` 和 `-O2` 都能通过 `[copy kind]`、`[copy value]` 访问器读取；TUIR 使用局部已解析的 Outcome 结构类型，避免误入普通对象消息分派。对象载荷别名也在析构计数回归中通过，证明别名复制仍保持 ARC 所有权交接。

**`__typeof__` 非自动存储（已验证）。** 同一 `async main` 中，默认 TUIR 的 `-c` 曾接受 `static __typeof__(result) slot;`，违反自动局部存储限制；这是编译结果，未断言运行时行为。检查器现先检查 `typeof` 操作数，再判定存储期。`task_outcome_typeof_rejects_nonautomatic_storage` 确认 `static` 和 `extern` 声明均报专用诊断，普通标量的静态 `typeof` 对照在 `-O0`、`-O2` 运行通过。独立探针中，数组和指针声明收到 Outcome 专用诊断，结构体成员仍由 TUIR C5 的 `typeof` 限制拒绝。局部别名访问与 ARC 回归通过后，默认后端的完整异步套件为 66/66，`git diff --check` 通过。支持成员 `typeof` 时仍需验证专用拒绝不被绕过；这些结果不代替最终工作区及集成基线。

**目标平台门控（前端已验证，跨平台运行未验收）。** `Pipeline::supports_task_cancellation` 现在还检查目标 C 环境的 `__APPLE__` 或 `__linux__`，与 `runtime.c` 栈式分支的平台条件一致；缺少目标宏时不启用取消。`task_outcome_rejects_unsupported_pipeline_modes` 注入 Apple、Linux 和 FreeBSD 的目标预定义宏，验证两种观察写法在前两者通过前端、在 FreeBSD 收到 Outcome 专用诊断。门控修改后，macOS arm64 的 `cargo test --workspace --quiet` 退出 0（包括异步套件 66/66，未跳过），`git diff --check` 通过。模拟目标不证明实际链接行为。下一步在真实 Linux 目标运行带异步取消清理的探针；在非栈式目标分别验证普通同步 `@throw` 能链接并保留原对象、两种 Outcome 观察在生成运行时调用前被拒绝。

**复合字面量与实例字段（已验证）。** 修复前，在 `async main` 中构造 `(void)(NPTaskOutcome<int>){0}` 或 `(void)(NPTaskOutcome<int>[1]){result}`，以及在 `@interface Box : NPObject` 中声明 `@public NPTaskOutcome<int> member;`，均能编译。现在 `task_outcome_rejects_address_and_raw_byte_operations` 确认两种字面量（包括外层 `void` 转换）都会收到构造诊断；`task_outcome_rejects_nonlocal_storage` 确认实际实例字段收到聚合成员诊断。普通 `int` 实例字段读写和合法 Outcome 局部复制在 `-O0`、`-O2` 均通过。原有 `llvm_block_scope_compound_literals` 对照亦在两档通过；异步函数内直接对 `(int[1]){42}` 取下标另报 `expression is outside the TUIR minimum slice`，未将该写法计为通过。当前异步套件 63/63，`git diff --check` 通过；之前完成的全工作区运行早于这两处检查器修复。
| TU 和后端边界 | `task_outcome_stays_local_across_translation_units` 验证跨 TU 只传普通任务结果、Outcome 在本 TU 内构造；`task_outcome_rejects_unsupported_pipeline_modes` 验证已覆盖写法在 legacy 和 freestanding 上拒绝。 |

**历史复现（已修复）：Outcome 数组及其原始字节逃逸。** 默认 `target/debug/tuzoc` 在 `-O0` 和 `-O2` 都接受 `NPTaskOutcome<int> items[1] = {result};`，也接受 `unsigned char buf[sizeof(items)]; memcpy(buf, items, sizeof(items));`。数组隐式衰变绕过了局部 Outcome 的显式取地址限制，因此目前不满足局部值契约。对照：合法 `NPTaskOutcome<int> copy = result; return [copy value] != 42;` 在 `-O0` 编译并退出 0；直接 `memcpy(buf, &result, sizeof(result))` 或 `memset(&result, 0, sizeof(result))` 因取地址而拒绝。函数内 typedef 数组声明报 `unsupported local scalar typedef type`，不是 Outcome 存储诊断，不能算别名数组已正确拒绝。复现时包含 `<tuzo/runtime.h>` 和 `<string.h>`，用 `async int leaf(void) { return 42; }` 和 `async int main(void)`，在主函数内先以 `NPTaskOutcome<int> result = await [NPTask outcomeOf:leaf()];` 初始化，再接上述各用例。恢复后先在解析别名及多维数组后按元素类型拒绝 Outcome 数组，以显式数组、文件级类型别名数组和隐式衰变为负例、同类型局部复制为正例，验证在声明处诊断；当前只证明确实能编译，未断言非法数组的运行时行为。

**历史收口记录（已被后续修复与测试取代）。** 本段记录的 46/292/8/19 及早期 ASan 尝试均为历史快照，不代表当前工作树验证结果；对应的最新汇总见本节开头。本轮重新运行 `cargo test -q -p tuzoc --test async_main`，macOS arm64 结果为 71/71，0 忽略；运行时打印的两条取消清理异常诊断是预期夹具输出。其他总套件数字仍是此前基线，不在本轮重新宣称已复跑。

**当前审计结论。** 本节证据表列出当前已覆盖的主要 Outcome、取消、清理、异常身份和 ARC 行为；局部存储、类型、访问器、作用域跳转及后端拒绝也有对应回归。现有测试未建立“每种跳转与挂起清理组合”、所有表达式位置的临时值所有权、任意多异常交错或 Linux/非栈式运行时覆盖。检查设计与测试后，本轮未发现一个已复现且属于 macOS arm64 默认 hosted TUIR → LLVM 范围、同时缺少回归的失败，因此未添加测试。不要把未覆盖边界写成已实现缺陷或已验收行为；若之后出现具体复现，再增加最小对照。

**源码 `@defer` 的失败等待：默认 LLVM 已验证。** `failed_await_in_defer_replaces_or_preserves_pending_exit` 修复前在清理内 `@try` 上收到 legacy `jmp_buf` 跨挂起诊断；checked EH 原先跳过 defer 体。现在 EH 只对启用任务取消的异步函数、方法和 block 展开源码 defer 内的异常路径，defer 降级再将其放进清理屏蔽，直接 `@throw` 仍留给原验证器拒绝。用例在 `-O0`、`-O2` 覆盖正常 return、已有异常、已接受取消的三个入口及未捕获、内部捕获、显式观察三种交付。未捕获时跳过当前清理尾部、执行下一个 defer，在非取消路径交付原样的替换异常，在取消路径保留取消且恰好报告一次；另外两种交付不报告，已有异常仍是原对象。`defer_failure_at_block_and_void_function_fallthrough` 另证实块尾跳过后续主体、外层 defer 照常执行，以及无显式 return 的 `void` 任务仍发布原失败。此处尚未覆盖跨循环及标签的跳转、清理临时值 ARC、诊断来源位置或延迟消费。

**`@finally` 内失败等待的退出优先级：默认 LLVM 已验证。** `ordinary_failed_await_preserves_cleanup_exit_priority` 在 `-O0`、`-O2` 覆盖正常贯穿、已有异常、已接受取消三个入口，以及未捕获、内部捕获、显式观察三种失败交付。修复前内部捕获覆盖了已有异常的对象，两档均退出 `4`；其余组合通过了终态、轨迹和任务计数断言。修复后 checked EH 的清理作用域同时保存标志和原对象，无异常逃出时恢复原对象，有异常逃出时保留新对象。未捕获分支跳过清理余下语句但执行外层 defer（`1235`），非取消入口返回原样的清理异常对象，已接受取消仍公布取消；内部捕获与显式观察都完成清理（`12345`），已有异常入口保持原对象。异步套件 43 项通过，无忽略项。此用例未断言诊断输出；报告的正反向断言见 §6.2，源码 defer 的同类矩阵见上文。

**清理体内登记的嵌套 `@defer`：普通等待取消已验证。** `ordinary_await_runs_nested_defer_on_cleanup_cancellation` 修复前在 `-O0` 退出 `2`：清理局部取消边只释放 ARC 局部值，直接跳过源码 defer。现在 defer 展开按等待点快照保留当前清理体内已经登记的清理，TUIR 在释放局部对象前执行该列表，不运行等待后尚未登记的清理，也不会重复运行外围清理。该用例在 `@defer` 与 `@finally` 两种外层清理体、`-O0` 与 `-O2` 均验证轨迹 `12345`、局部对象在嵌套清理中可用且在外围清理前恰好析构一次、父任务取消及任务计数恢复。这里只验证该嵌套 defer 场景，不证明等待跨越内层 try/finally 的 EH 恢复、所有逃逸异常交错或跳转边组合。其他组合属于明确的覆盖边界，需在出现具体复现或扩展契约时另加探针。

**`@defer` 专项：终末返回与正常块尾已验证。** 去掉空 `@finally` 后，终末对象用例原先在 `-O0` 退出 `2`；异步 defer 展开现在在清理前按返回类型保存结果。`task_outcome_discards_object_return_cancelled_during_terminal_defer` 在 `-O0` 和 `-O2` 均验证构造、清理时存活、取消交付前恰好析构一次及任务计数恢复。块尾用例原先同样退出 `2`：父任务最终取消，但继续执行了块后用户代码。普通块在本块所有 defer 完成后检查挂起的清理取消，仍经已有退出路径执行外层 defer。`ordinary_await_cancels_at_defer_block_exit` 在两个优化级别得到 `12345` 和 `NPTaskCancelled`，未恢复用户主体，任务计数恢复。当前异步套件 41 项通过、无忽略项。上一轮 Rust 工作区基线退出 `0`，早于本轮 defer 变更。块内 `break`/`continue`/`goto` 边、清理体内部登记的嵌套清理、尚未覆盖的对象所有权及逃逸异常报告未由本轮证明；下一步用嵌套清理和跳转边探针分别验证，不能用正常块尾结果替代。

**历史验证记录（对象返回已由后续回归覆盖）。** 早期探针曾把同步工厂返回的析构差异误留为未决；当前 `synchronous_factory_return_balances_arc` 已在 `-O0`、`-O2` 对直接分配、显式 retained 与未标注 static 工厂做池排空对照，且 `task_outcome_discards_object_return_cancelled_during_finally` 覆盖取消清理中的待返回对象生命周期。早期 40 项计数不代表当前套件。

**历史复现：同步对象工厂 ARC（已修复）。** 旧探针曾发现未标注 static 工厂返回对象在池排空后未析构；当前 `synchronous_factory_return_balances_arc` 已确认并回归直接分配、显式 `np_returns_retained` 和可证明的未标注 static 工厂，两个优化级别下均要求池排空后恰好析构一次。一般未标注或公开/外部函数仍保持 `Unspecified`，不从该局部推导扩大所有权承诺。取消时暂存对象另由当前矩阵所列用例覆盖。

**历史复现：显式 `return` 的 `@finally`（修复前）。** `cargo test -q -p tuzoc --test async_main child_cancellation_during_finally` 在 `-O0`、`-O2` 均复现：普通等待退出码 `3`（顺序与终态断言均失败），显式 Outcome 观察退出码 `1`（顺序失败，返回值断言未执行）；原三个入口无失败。夹具要求先且仅一次求值 `return mark_return()`，随后运行 `@finally` 和外层 defer；普通等待须取消待返回结果，显式观察则须保留 `27`。目前 EH 把 `@finally` 的副本插在整条 return 之前，并且这条边绕过 try 后的取消检查。修复时须先捕获待返回值及其所有权，再运行清理，并在离开清理后、公布结果前处理子任务取消，不覆盖在途异常或已接受的取消。复测上述命令，并补终末 defer、清理内部已登记的嵌套清理以及对象返回值的析构计数。此处的失败证据不等于验收通过。

**历史验证快照（已被后续回归取代）。** 本段记录的 38 项计数及待验证清理边属于早期阶段；当前异步套件为 71/71，具体覆盖和边界见上方矩阵及各用例记录。

**历史验证快照（已被后续回归取代）。** 本段记载的 37/1 计数、忽略用例和早期工作区基线均不代表当前状态；被忽略的清理内普通等待探针现已纳入常规回归，当前结果见本节顶部和矩阵。

本轮在当前工作树运行 `cargo test --workspace -q`，命令最终以退出码 101 结束。`tuir_cli` 套件 280 项通过、1 项失败、无忽略项；失败的是 `builtin_unreachable_matches_clang`，断言位于 `crates/tuzoc/tests/tuir_cli.rs:19865`，对应 `return (__builtin_unreachable(), 0);`。已确认此回归来自共享接收者所需的逗号表达式降级：有值逗号表达式的前项复用副作用降级时，误放行了仅限独立语句的 `__builtin_unreachable()`。现已在该路径保留上下文限制，普通 `void` 前项仍可求值。`cargo test -q -p tuzoc --test tuir_cli builtin_unreachable_matches_clang -- --exact` 通过；`cargo test -q -p tuzoc --test async_main` 仍为 32 项通过、1 项已知失败暂时忽略，`git diff --check` 通过。修复后 `cargo test --workspace -q` 退出 0，`tuir_cli` 281 项全部通过；普通 `await` 取消探针仍被忽略，不能据此认定第一阶段验收通过。

- **公开检查点与清理：独立语句已部分验证。** 在 hosted TUIR → LLVM 中，公开检查点在 EH 与 defer 展开前生成取消退出。`task_outcome_observes_cancellation_after_source_cleanup_exit` 改用公开语法后，在 `-O0` 和 `-O2` 验证正常、try 退出和 catch 退出分别产生轨迹 `1234`、`134`、`1934`。`task_outcome_checkpoint_runs_defer_without_eh_syntax` 在同两个优化级别验证 `NPTaskOutcome<void>` 的成功和取消；任务体没有 EH 语法，正常轨迹 `123`，取消轨迹 `13`。`task_outcome_checkpoint_respects_local_receiver` 在两个优化级别验证：同名局部对象仍调用自己的方法，离开块后内建检查点才接受取消，执行 defer 后轨迹为 `1234`。修复前，局部绑定泄漏到块外，导致第二个检查点报 `unknown TUIR value`；复合语句现在进入并退出独立的 elaborator 作用域。此探针不覆盖其他遮蔽位置。`task_outcome_checkpoint_in_nested_async_block` 在 `-O0` 和 `-O2` 验证嵌套异步 block 接受自身取消并执行 defer（轨迹 `12`），外层共享观察得到 `NPTaskCancelled` 后仍能通过自身检查点并继续执行。此用例不覆盖嵌套同步 block。表达式位置、同步 helper、动态清理屏蔽和清理异常独立报告仍未验收；需补充绑定、求值顺序与清理顺序回归。
- **动态清理屏蔽：`@finally` 的成功等待已验证。** `task_outcome_masks_pending_cancellation_during_finally_wait` 在 `-O0` 和 `-O2` 验证：在正常 `@finally` 内提出取消时，检查点继续执行，普通 `await` 等到新子任务返回 `37`，离开清理后才接受取消（轨迹 `123456`）；在进入 `@finally` 前已接受取消时，同样等待新子任务，但不恢复主体（轨迹 `12346`）。两种情况都不进入 `@catch`，外层 defer 恰好运行一次，最终公布 `NPTaskCancelled`，任务计数回到基线。修复前第一种路径在 `-O0` 提前退出，轨迹断言失败。checked EH 为正常与复制到退出边的 `@finally` 生成相同的屏蔽作用域，复用 defer 展开解除屏蔽。清理等待交付失败或子任务取消、异常独立报告及 return 表达式顺序仍需独立验证。前一工作区回归 `b47w5nf5l` 已确认退出 0，但早于本修复。
- **动态清理屏蔽：源码 `@defer` 的成功等待已验证。** `task_outcome_masks_cancellation_during_defer_wait` 在 `-O0` 和 `-O2` 验证三条路径：块尾清理请求取消时，清理继续等待子任务，取消留到块外检查点（轨迹 `12345`）；终末清理请求取消时，成功值 `17` 不被迟到请求改写（轨迹 `1234`）；已接受取消后，清理继续等待子任务，完成后才交付 `NPTaskCancelled`（轨迹 `1234`）。三条路径结束后任务计数回到基线。修复前检查点生成的 return 被误判为源码 defer 中的显式 return；修复保留显式 return 限制，在 defer 体内消去不会接受取消的检查点分支，并屏蔽运行中的等待。`cargo test -q -p tuzoc --test async_main` 通过 35 项、无忽略项；尚未以此轮源码完成全套验收。
- **无 Foundation 导入的 Outcome：`void` 和 `int` 已验证。** 仅包含 `<tuzo/runtime.h>` 的用例原先因内部 `id` 依赖对象模型而报 `type is outside the TUIR minimum slice`；改用 `void *` 则被 ARC 校验拒绝。无对象模型时改用 TUIR 内部不透明 `class NPObject` 指针，保留 `exception` 和 `owner` 的 ARC 类型，不改变源码 `id` 的解析。`cargo test -q -p tuzoc --test async_main task_outcome` 通过 8 项；其中无 Foundation 用例在 `-O0` 和 `-O2` 验证 `void` 成功及取消路径的 defer 顺序，以及 `int` 的成功值。此用例不覆盖无 Foundation 时的异常载荷访问。
- **等待协议：未验收。** hosted 运行时已有内部 `__tuzo_task_observe_shared_interruptible` 入口：取消挂起的共享等待者会把它从目标等待链摘除并重新入队。等待者接受自身取消时返回 `TUZO_TASK_WAIT_CANCELLED`，不读取目标终态，也不写载荷槽；该返回值不是 Outcome 标签。独立 C 探针直接链接仓库运行时（Apple Clang 21.0.0、arm64、`-std=gnu99`），在 `-O0` 与 `-O2` 均验证重复取消请求、被取消者在目标结束前返回且哨兵载荷不变、另一等待者收到 `37`、被取消者发布 `NPTaskCancelled`，以及探针处置全部句柄后任务计数恢复。上面的取消探针保留了目标句柄。另一个已纳入 `runtime_observation_keeps_payload_after_task_disposal` 的调度回归在 `-O0` 和 `-O2` 均通过：目标完成后、共享观察者恢复前释放外部句柄，目标仍存活；交付时内部引用归零并销毁任务缓存，观察者仍拿到同一个对象，释放观察者持有的最后一个引用时恰好析构一次。该用例验证内部共享观察入口的对象交付，不替代源语言端到端验收。默认编译器已在 Outcome 观察中使用可中断入口，先执行取消分支再决定是否构造 Outcome；挂起期间的共享摘除和直接转发见下方源码回归。源码已覆盖直接观察和带副作用共享接收者的求值前取消，也覆盖唤醒后、交付前取消与外部句柄释放的组合（成功对象及失败异常），详见下文。独占 Outcome 在操作数求值后、子任务启动提交前接受取消的路径也已有源码回归：参数触发取消后子任务体未执行，父任务公布 `NPTaskCancelled`，全部观察结束后任务计数回到基线。普通 `await` 已接入同一取消状态协议，仍走独立的普通结果及 checked-EH 异常交付路径。`cargo test -q -p tuzoc --test async_main task_outcome_cancel_parked_shared_observer -- --exact` 已在 `-O0` 和 `-O2` 验证 Outcome 和普通 `await` 两种共享等待：被取消者在目标完成前执行 defer，不交付结果并公布 `NPTaskCancelled`；另一等待者仍收到 `37`。
- **普通 `await` 收到子任务取消：清理外已验证。** `ordinary_await_propagates_child_cancellation_outside_cleanup` 验证直接与共享等待不交付值、不进入 `@catch`、各执行一次外层 defer，并发布 `NPTaskCancelled`；显式观察共享目标仍返回 `NPTaskCancelled`，全部句柄处置后任务计数回到基线。清理内部的子任务取消由 `ordinary_await_handles_child_cancellation_during_finally` 覆盖正常、已有异常及已接受取消三种入口，并与 Outcome 观察对照；清理内其他复杂跳转组合仍不据此推定已覆盖。
- **`@finally` 内收到子任务取消（历史失败，已修复）。** 同一源码夹具现由 `task_outcome_observes_child_cancellation_during_finally` 与 `ordinary_await_handles_child_cancellation_during_finally` 覆盖正常退出、主体已有异常和主体已接受取消三个入口，并在 `-O0`、`-O2` 验证：显式观察交付取消 Outcome，普通等待退出当前清理体并继续外层清理；父任务各自保留原成功值、异常身份或取消终态，任务计数回到基线。早期 ignored 探针六组失败的记录仅为历史复现，不描述当前状态。
- **Outcome 静态范围与边界。** `task_outcome_checks_accessor_state_independently_of_nil_payload` 在 `-O0` 和 `-O2` 验证 `nil` 是合法成功值，错误分支载荷访问触发运行时终止；静态可证明错误访问另由 `task_outcome_rejects_provably_wrong_case_access`、`task_outcome_rejects_provably_wrong_if_access` 及控制流正对照覆盖。访问器精确类型、终态缺失警告、局部值限制、普通作用域跳转和所测不支持模式均有单独回归。仍未由现有证据覆盖任意完整表达式临时值交接和每种跳转与挂起清理组合；Linux hosted、真实非栈式运行及跨 TU Outcome ABI 明确不属于本阶段。

**等候期间取消的源码验证。** 默认 hosted TUIR 将任务取消能力与本 TU 是否生成 checked EH 分开；没有 EH 语法时也支持 `[task cancel]`。`task_outcome_cancel_parked_shared_observer` 已移除 ignore，在 `-O0` 和 `-O2` 验证：被取消者不执行等待后的代码，先于目标完成执行自己的 defer，并对外公布 `NPTaskCancelled`；另一观察者仍收到 `37`。`task_outcome_cancel_parked_direct_observer` 在两个优化级别验证：父任务独占等待时把取消转发给仍未完成的子任务，父子均不执行等待后的代码，按子先父后的 defer 顺序留下 `1234`，父任务公布 `NPTaskCancelled`。直接用例让子任务等待的目标再挂起一次，避免目标已完成且子任务排在父任务之前恢复；较短的对照在 `-O0` 退出 `4`，父任务取消但子任务仍收到结果，这不证明转发失败。两项均纳入常规异步回归。`task_outcome_cancellation_skips_direct_operand` 在 `-O0` 和 `-O2` 验证求值前取消：正常路径求值一次并执行子任务，结果为 `37`、轨迹为 `1234`；取消路径不求值参数也不进入子任务，执行父任务 defer 后轨迹为 `14`，结果为 `NPTaskCancelled`。

**共享观察唤醒后、交付前的取消。** `task_outcome_cancel_shared_observer_after_wake` 在 `-O0` 和 `-O2` 验证：目标先完成，观察者尚未恢复；请求者释放目标外部句柄后取消观察者。观察者不交付载荷，恰好执行一次 defer，最终公布 `NPTaskCancelled`。该源码回归现使用成功态 `Payload` 对象：处置目标外部句柄后、观察者恢复前析构计数仍为零；取消观察者、收回其余句柄后对象恰好析构一次，任务存活计数回到基线。两个优化级别均通过。`task_outcome_cancel_shared_failure_after_wake` 用 `spawn` 和 `return await fail()` 构造失败目标，在 `-O0` 和 `-O2` 验证相同时序：释放外部句柄后原异常对象仍存活；取消观察者后不交付 Outcome、不进入观察者的 `@catch`，只执行一次 defer，并公布 `NPTaskCancelled`；异常对象恰好析构一次，任务存活计数恢复到基线。初版直接把 `fail()` 赋给任务句柄，在编译时报告 `call to an async function must be awaited`，未运行。更新后完整异步集成套件 32 项通过、无忽略项，`git diff --check` 通过；这不代表普通 `await` 已接入等待取消。

**共享接收者求值。** `task_outcome_cancellation_skips_shared_receiver` 在 `-O0` 和 `-O2` 验证 `await [(mark(), target) outcome]`：正常路径恰好求值一次并收到 `37`；预先取消路径不执行 `mark()`，只执行一次 defer，并公布 `NPTaskCancelled`。异步降级通过逗号表达式末项识别任务类型，保留完整接收者；TUIR 对前项只执行副作用，允许无返回值的 `mark()`。`task_outcome_cancellation_skips_direct_operand` 的扩展路径现在也在参数求值期间请求父任务取消，验证操作数确已求值、子任务入口未执行、父任务公布取消且 defer 轨迹为 `124`；原来的求值前取消路径保留为 `14`，正常路径仍为 `1234`；三条路径运行后任务计数回到基线。该用例在 `-O0` 和 `-O2` 下均通过，async_main 当前 32 项通过、1 项（普通 await 独占取消）忽略。此源码回归不代替普通 await 的独占/共享等待取消验收。

**普通 `await` 的取消和异常交付。** `ordinary_await_cancels_parked_exclusive_child` 曾在 `-O0` 返回 `2`（父任务未发布取消）；接入后在 `-O0` 和 `-O2` 验证源码清理轨迹 `12`、无交付、父任务发布 `NPTaskCancelled`，且任务计数恢复。`task_outcome_cancel_shared_failure_after_wake` 的普通等待对照也在两个优化级别通过：取消时跳过结果和 `@catch`，不取消时进入 `@catch` 一次。后者最初在 `-O0` 返回 `2`；checked EH 必须在异步降级前保守地视 `await` 为可能抛出，因为读句柄本身不抛出并不代表等待也不抛出。上述测试均可用 `cargo test -q -p tuzoc --test async_main TEST_NAME -- --exact` 单独运行，不再使用 `--ignored`。

**独立的泛型任务形参问题。** 最初的独占探针用 `async int child(NPTask<int> gate)` 共享等待外部目标，默认 `-O0` 在该函数入口报 `conversion is outside the TUIR scalar/pointer slice`，未运行。无形参的直接等待版本只验证取消协议，不证明支持泛型任务形参。后续用相同签名及同步形参对照缩小复现，核对 async 参数帧存取和 TUIR 转换，再在两个优化级别恢复带形参的观察验证。

**独占观察的运行时验证。** `__tuzo_task_observe_direct_interruptible` 已区分目标结果与等待者自身取消。`runtime_observation_keeps_payload_after_task_disposal` 的独占用例在 macOS arm64 的 `-O0`、`-O2` 均通过：启动提交前接受取消时销毁未启动子任务，不执行任务体；父子都挂起后向父任务重复提出取消，子任务接受取消并再等待一个任务完成，父任务直到子任务结束才返回。两个分支均保持哨兵载荷不变，回收任务后计数回到基线。该运行时探针不独立计数转发调用，也不覆盖源码操作数求值前检查、动态清理屏蔽或 `@finally` 退出；源码 `@defer` 顺序单独由上面的挂起用例验证。

## 1. 方法修饰符布局（设计已更新，待实现）

`-` / `+` 首先区分实例方法与类方法；新布局把已存在的 `final`（仅声明适用）和 `async` 放在返回类型之前，返回类型之后写选择子及参数，签名结束后写接收者限定 `const` 与异常契约 `throws`。`const` 适用于对象实例方法和显式值语义实例方法；类方法不接受接收者 `const`。本轮不新增 `virtual` 或 `override`。异常契约继续接受裸 `throws` 和 `throws(ErrorType *)`；普通函数的 `async` 写法不在此次变更范围内。

```tuzo
void refresh(void);
- (void)refresh;
- (void)inspect const;
- async (void)loadData;
- final async (void)refresh;
- async (void)refresh throws;
- async (void)loadWithCount:(int)count const throws(ErrorType *);
- async (void)configureWithWidth:(double)width height:(double)height depth:(double)depth const throws(ErrorType *);
```

以上是独立示例，不是同一类中的重载。设计保留 Objective-C 的符号、括号返回类型和多段选择子：返回类型前只有 `async`，完整签名之后是接收者与异常契约。`throws` 留在后置区，不采用前置 `async throws`。新布局本身不改变选择子、槽位或 ARC 约定。

**现状与迁移。** 方法声明与定义需同时识别新布局；实现须保留普通同步方法和已有尾置 `throws`/`throws(T)` 行为，并在新位置支持裸 `throws` 与 `throws(T)`，不支持空 `throws()`。旧异步位置暂时兼容；不扩展普通函数 `async` 语法，不实现 `virtual` 或 `override`。对象与值语义实例方法均支持接收者 `const`。验收覆盖声明/定义、多段选择子、类型化异常及 `const throws` 的尾部组合。
- 已选定的终态观察写法是 `[task outcome]` 与 `[NPTask outcomeOf:operation]`，都和现有 `await` 搭配。默认 hosted TUIR → LLVM 路径已有这两个选择子的实现和同 TU 回归；完整取消协议和局部值边界仍按上面的验收状态追踪。不引入 `await?`；不采用早先讨论的 `tuzo_task_outcome(...)` 或 `asOutcome(...)`。

## 2. 拟定语义：值方法直接借用

`await [ring read]` 借用原来的 `ring`，不复制或装箱接收者。第一版拟开放前置 `async` 与尾置 `const` 的组合，可再接 `throws`；可变异步值方法所需的别名规则另议。

- 只接受语法上直接等待的新值方法调用，包括不改变表达式含义的括号，以及第 5 节的 `outcomeOf:` 形式。编译器可以生成内部任务，但源码不能取出句柄、保存、返回或交给 `spawn`。接收者只求值一次。
- 首版接收者限于可取地址且可证明存活的局部结构体变量或按值形参。延续 `register`、`volatile` 的限制；暂不接受临时值、解引用得到的外部存储、借来的 `self` 或尚未定义规则的字段投影。
- 从取得接收者地址起，到子任务和清理代码都不再访问它为止，原存储必须有效。禁止 `self` 或内嵌字段地址经返回值、异常、全局、逃逸回调或后台任务越过此边界；不能证明不逃逸时拒绝。`const` 不冻结其他别名，不承诺跨挂起读取到同一状态。
- 成功、失败、取消一律先完成子任务清理，再结束借用、交付终态或退出父任务。暂停等待不是退出，超时也不能让借用提前结束。

## 3. 拟定语义：对象 `const` 与派发

对象实例方法的尾置 `const` 是接收者类型契约，不是选择子的一部分。可写引用可调用两类方法；只读引用只可调用声明为 `const` 的方法。`const self` 可读 ivar、调只读方法，不可写 ivar、调 setter，或经隐式转换交给要求可写引用的接口。取得内嵌字段地址不丢失限定。浅只读不是深度不可变、线程安全或快照：其他可写别名以及通过指针引用的其他对象不因此被冻结。

**核心规则：** `const` 方法限制通过 `self` 修改当前接收者的直接状态，但不递归限定从成员字段读出的对象引用；字段类型声明的 `immutable` 保证仍然有效。

例如，假设 `child` 是当前接收者的实例字段，而 `setValue:` 不是 `const` 方法。以下是两种独立的字段声明：

```tuzo
// Case 1: child is declared as immutable Widget child;
- (void)someMethod const {
    [child setValue:100]; // Rejected: child refers to an immutable object.
}

// Case 2: child is declared as Widget child;
- (void)someMethod const {
    [child setValue:100]; // Allowed: child is a writable reference.
}
```

两种情况下都不能在该方法中给 `child` 字段重新赋值，因为那是在写 `self` 的直接状态。调用 `setValue:` 则是通过字段读出的引用修改其所指对象；即使可写引用恰好指回 `self`，也不因对象身份相同而禁止调用。

同样，方法签名中的返回引用和接收者可以分别限定。以下是三种备选签名，不是同一选择子的重载：

```tuzo
- (immutable Widget)child;       // Immutable result only.
- (Widget)child const;          // Readonly receiver only.
- (immutable Widget)child const; // Immutable result and const receiver.
```

- 调用点根据静态类或协议声明检查；编译期确定原槽位，运行时取实际接收者的实现。不做按名查找，也不为 `const` 增设槽位或同选择子重载。
- 首版要求声明与定义、父类与覆写、协议要求与实现、category 替换的接收者限定一致。共享一个实现的契约发生冲突时报错。`super` 沿用 `self` 的限定；协议转换不擦掉只读限定；无法核实签名的只读 `id` 不允许发送消息。
- 跨编译单元除了保持布局不变，还须验证公开方法的接收者契约。过期头与新库对同槽位的 `const` 看法不同必须能检测；不假定现有槽位布局签名已经覆盖该语义。

### 3.1 `immutable` 对象引用与 C 桥接（待实现）

`immutable Widget` 替代原 `readonly Widget` 提案，不再单独引入 `readonly` 对象引用限定符。这不是同义改名：`immutable` 表达对象级不可变保证，不能由普通可写引用转换取得。方法尾置 `const` 仍是浅层接收者限定，不冻结对象。既有 C `const` 与属性 `(readonly)` 不变。

```tuzo
immutable Widget child;
immutable Widget findWidget(void);
void inspectWidget(immutable Widget widget);
typedef immutable Widget FrozenWidget;
- (immutable Widget)child const;
@property (readonly) Widget child;
@property (readonly) immutable Widget frozenChild;
```

属性 `(readonly)` 只表示不生成 setter，返回对象是否不可变由其类型决定。引用重绑、经 C 指针写引用槽位、指针重绑是不同的权限；首版不引入引用槽指针协变。

C 的 `const struct Widget *` 只限制当前访问路径，不能证明没有可写别名，也不能凭它取得 `immutable Widget`。不可变对象不能直接交给可写的 C 接口；跨 C 边界如何保留不可变保证须独立设计和验收。

### 3.1.1 对象不可变性（待设计与实现）

尾置 `const` 限制通过 `self` 修改接收者的直接状态；其他合法可写别名仍可修改可变对象。`immutable` 则要填补对象级保证的缺口：构造完成并发布后，保证范围内的数据不能再通过任何合法路径修改。引用能否重新绑定、指针能否写入引用槽位、指针自身能否重新指向，均是独立的问题。`Widget *` 指向引用槽位，不是对象地址；不能把对象访问限定解释成槽位写入限定。

| 方案 | 能保证什么 | 适用场景与代价 |
|---|---|---|
| 浅层 `immutable` | 根对象的直接字段与内嵌值固定；引用字段不能换绑，但其他可写别名可以修改它指向的子对象。 | 适合固定配置持有可变日志器；须封住根对象的可写别名、构造期 `self` 逃逸与可写字段地址。不是对象图的稳定快照。 |
| 传递式 `immutable` | 保证范围内的可达数据也固定；若外部仍持有同一子对象的可写别名，该图不能作为不可变图发布。 | 适合配置树、语法树和跨任务消息数据；必须约束整个保证范围的别名及 `id`、泛型、闭包与 C 桥接。现有浅层 `const` 方法可以修改子对象，不能自动当作传递式只读方法。 |

**实施方向。** 尾置 `const` 的浅只读可以独立实现；不要把 `immutable` 先定义成浅层、以后再加强语义。未来优先从可证明传递式不可变的叶子类型、或仅含值及已不可变引用的类型开始。采用构造后发布，不提供把任意可变对象原地冻结的转换；不得泄漏构造期的可写 `self` 或字段地址。禁止通过转换恢复写权限，也不把路径只读当作对象不可变的证据。独立浅层冻结机制和复杂泛型暂不定案。须明确裸 C 指针、外部资源及运行时内部状态是否在保证范围内。

**后续验收。** 用值字段和已不可变子对象作正例；用泄漏构造期可写别名、保留可写子对象别名、桥接擦除限定后写回作负例。ARC 管寿命，不证明无可写别名；即使图内不可变，跨任务仍须独立保证安全发布和寿命，方法也可能修改图外状态。

### 3.2 公开接收者契约的跨 TU 校验（拟定，未实现）

- 保留现有 `__sig`、`__layout_sig` 和冻结槽位前缀的职责。另建带版本的公开接收者契约记录，不在 vtable 中插字段、不修改 `.slots` 的选择子分配，也不依赖实现地址区分只读和可写。
- 按声明归属类或协议、方法种类和完整选择子匹配公开条目，比较归一化的接收者限定和公开签名中各对象引用位置的 `immutable` 限定，包括参数、返回值及属性生成的 getter/setter；属性无 setter 与引用限定分别记录。公开普通函数也核对参数及返回值的限定，匹配键采用其链接实体，不使用方法选择子。共享声明、实现、覆写、协议要求和 category 替换的相关限定首版必须一致；不允许在任一侧凭裸指针表示或同名符号补齐缺失的签名。类记录覆盖公开实例方法（包括共享头公开的扩展），协议记录覆盖公开要求；不纳入 owner 私有尾部。继承用声明来源校验，覆写和 category 替换仍须满足原契约。完整选择子用来诊断和核对契约，不改变现行派发键。
- 客户端记录编译时看到的共享声明；owner 的记录由已校验的声明和实现生成。多个 TU 仅有声明时比较同一公开声明的预期，不凭空要求纯数据类必须有 owner；有实现时，声明侧弱记录不得替代 owner 的权威实现契约。对新格式参与者，在用户代码首次可派发前发现不一致即拒绝，诊断列出实体、选择子、两侧限定和声明来源。TUIR → LLVM 不依赖旧 C 后端的构造器输出。
- 格式缺失不等同于可写或匹配。首版启用只读派发的跨 TU 边界要求有关客户端、实现库、协议和可替换实现按同一契约版本重建；不能证明边界完整时拒绝启用，不承诺未改造旧客户端自身能检查新库。拟采用下节的托管链接校验。

#### 3.2.1 校验时机与旧库迁移（拟定，未实现）

- **以最终链接为准。** `-c` 只生成本 TU 的契约记录，不要求当场找到实现。由 `tuzoc` 托管的最终链接在产物可交付前统一校验，判定覆盖 TUIR → LLVM 的受支持链接入口。纯启动期检查不足以覆盖启动顺序不受控的初始化代码；首版不以启动构造器或首次调用时的检查替代链接校验。
- **核对实际参与的实现。** 对象文件、静态归档和自动链接库以本次链接采用的对象及归档成员为准；预编译库的记录必须能绑定到具体成员和架构，不能用路径旁的同名清单替代证据。校验范围包括可安装到相关派发槽的覆写及 category，即使该实现并非调用点静态可见；不能只查基类或当前胜出的符号。不得为了检查而强制加载本来不会被链接的归档成员。具体如何取得所选成员及实现归属由链接入口适配；取不到可靠证据时，该链接模式暂不支持跨 TU 只读派发。
- **未知不当作匹配。** 对涉及只读契约的边界，缺少记录、版本不受支持、限定不一致分别诊断。缺记录时定位缺失的一侧及可识别的库、成员或 TU，并提示用同版 `tuzoc` 重编实现库、调用方和相关扩展；改公共 `.htu` 或升级运行时并不能补齐旧产物。不涉及此类边界的普通旧库不用仅为这项特性重建，但若无法证明某个旧产物无关，不能按无关放行。首版不宣称绕过此入口的外部链接、运行时加载的新实现或未改造的旧工具链能提供同样保证。
- **链接器探针（现状证据）。** 在 macOS arm64 上用 `xcrun clang` 驱动 Apple 链接器，链接一个含 `used.o` 和 `unselected.o` 的静态归档，同时启用 `-dead_strip` 和 `-map`。链接成功且程序退出码为 `0`；映射的 `Object files` 列出 `probe.a(used.o)`，未列出未抽取的 `unselected.o`；同一 `used.o` 内被裁剪的 `_discarded` 则列在 `Dead Stripped Symbols` 下。这说明该配置的映射可作为区分成员抽取与符号裁剪的输入，不能单凭它证明契约记录与成员的绑定、覆写或 category 的归属，其他平台的等价证据尚未验证。
- **TUIR → LLVM 原生链接对照（现状证据）。** macOS arm64 上以 `tuzoc -native-link` 将只调用 `used()` 的 Tuzo 主程序和同一归档链接。默认配置和 `-fno-dead-strip` 对照均运行成功。`nm` 显示默认产物仅有 `_used`；关闭裁剪后增加 `_discarded`，两者均无 `_unselected`。这与上一探针区分成员抽取和符号裁剪的结果一致，但最终符号表不能提供完整的成员归属。实测当前 TUIR CLI 拒绝 `-Wl,-map,...`，因此本次未从托管原生链接入口取得映射，不能据此验证归档契约绑定、覆写或 category 归属。
- **TUIR 对象直连 Apple `ld`（现状证据）。** 以默认 TUIR → LLVM 编译 `-O2 -c` 的 arm64 主程序对象，再用 `xcrun --sdk macosx ld` 直接链接同一归档，启用 `-dead_strip -map` 并链接 `-lSystem`。SDK 27.3、链接部署版本 13.0；链接器报告输入对象的部署版本为 27.3，链接仍成功且程序退出码为 `0`。同一次链接的映射在 `Object files` 中把 `probe.a(used.o)` 编为 `[2]`，存活的 `_used` 和被裁剪的 `_discarded` 均指向 `[2]`，未抽取的 `unselected.o` 未列出。这验证了当前原生入口所调用的链接器可对 TUIR 生成的对象提供成员级证据，不等于 `tuzoc` 已采集映射或能绑定契约。映射只显示归档路径和成员名，不能把名称直接当作唯一身份；还须验证同名成员、架构切片及覆写和 category 记录的实际归属，无法唯一绑定时不得据此放行。
- **同名归档成员对照（现状证据）。** 将上述两个对象分别复制为不同目录下的 `member.o`，用 `ar qc` 写入同一个 `twins.a`，再用 `ranlib` 建索引；`ar t` 确认有两个同名成员。用 SDK 和部署版本均为 27.3 的 arm64 Apple `ld` 链接同一个 TUIR 主程序对象，保留 `-dead_strip -map`，分别不加和加 `-u _unselected`。两次链接和运行均成功。不加时映射只列一个 `twins.a(member.o)`，`_used` 和已裁剪的 `_discarded` 均指向编号 `[2]`；加后列出两个完全同名的条目，`_used` 指向 `[2]`，`_unselected` 指向 `[3]`。映射编号能区分同次链接的两个输入条目，但这两个条目都没有归档内偏移，不能仅凭路径、成员名或映射编号把记录绑定到归档中的具体对象。本例可用不同的符号佐证归属。
- **同名且同符号的反例（现状证据）。** 用 TUIR → LLVM `-O2 -c` 编译两个同名 `member.o`，均定义 `int used(void)`，分别返回 `7` 和 `8`。将两个对象以相反顺序写入两个归档并建索引，保留上面的 Apple `ld` 配置，另开 `-why_load`。两次链接均成功；主程序以 `used() != 7` 为退出值，两次分别退出 `0`、`1`，证实选中了不同实现。仅归一化归档名和输出路径后，两份 `-map` 完全相同；两份 `-why_load` 都报告 `_used` 触发 `archive.a[2](member.o)`，没有额外的可区分字段。这不证明 `[2]` 在所有情况下的含义，也不证明按归档顺序就可通用重建选择。首版拟要求能将所选成员唯一绑定到实际对象及其契约记录；这些输出在本对照中不能单独作为充分证据。若没有进一步证据，须拒绝涉及该成员的契约并指出歧义，不根据同名符号或显示顺序猜测，也不强制抽取其他成员。
- **首版支持边界（拟定，亦适用于 §5.2 的 Outcome 接口）。** 首版只允许由 `tuzoc` 托管、能在交付产物前核对相关契约的 TUIR → LLVM 最终链接。此为支持条件，不表示已有任何入口通过验收。直接传入的对象须能确定参与的实现；静态归档（含自动链接库）还须把实际选中的相关成员唯一绑定到对象及目标架构。只有参与方完整、契约记录受支持且内容一致才通过。能够证明未抽取或与相关边界无关的成员，不要求具有新记录；不能证明无关的已选成员不得按无关放行。外部链接与运行时动态加载不在首版保证内；这不禁止用既有 C ABI 交换不暴露新契约的具体值或指针。
- **两类契约的核对范围不同。** 只读派发必须覆盖可安装到相关槽位的实现，包括覆写和 category，不能只验证静态声明或最终存活的同名符号。Outcome 则核对实际跨 TU 接口的调用预期和实现，包括约定的载荷布局与所有权；本地观察以及普通 `await` 的原载荷交接不触发 Outcome 接口校验。歧义与缺记录、版本不支持、契约不匹配分别诊断；同名归档成员本身不是错误，只有相关成员无法唯一确定时才以归属歧义拒绝。
- **迁移验收。** 同版重建的客户端和库通过；分别换入旧客户端、旧 owner 或旧 category 时拒绝相关边界；旧产物与边界无关时正常链接。再覆盖归档未抽取成员、自动链接库和开启 dead stripping 的情况，确认校验不因对象是否来自归档或记录未保留到最终映像而失效。
- 验收：同头不同 TU 槽位与行为不变；只改一侧接收者 `const`、参数或返回值 `immutable`、不改槽位或符号时被拒绝（覆盖属性 getter、普通函数和等价 typedef 的通过对照）；协议限定不一致、category 替换不一致或缺失版本不能静默通过；私有尾部差异及无 owner 的纯数据声明仍合法。C 桥接另测只读方向、布局和 ARC 引用交接。

## 4. 拟定语义：对象任务保活与协作取消

对象任务强持有原接收者，不借用调用者的引用变量。强引用在发布句柄或入队前取得，而不是等方法体开始。任务可保存、返回或派生执行；`const`、覆写与 `super` 不改变保活规则。正常返回、失败或接受取消后，先完成任务的 `defer` / `@finally` 并停止仍会访问接收者的回调，再取得结果或异常自身的所有权、释放任务对 `self` 的持有、公布终态并唤醒等待者。缓存结果不要求继续保活 `self`，除非结果自身持有它。注意对象强持有自己任务时可能成环。

- 请求取消是幂等的协作请求，不强制终止、不回滚，也不等于已经取消。已经公布的终态不被迟到的请求改写。未启动任务可在接受请求后不进入方法体；明确丢弃未启动任务可释放接收者，不运行未进入的清理。已启动任务不能通过丢弃句柄提前释放 `self`。
- 直接 `await` 的子任务由该等待独占。父任务在此接受取消后，将请求转发给子任务，仍等待子任务清理结束，再传播自身取消。子任务可能仍成功或失败；这不改变父任务已接受的取消。非协作的子任务可能延迟父任务退出。
- 对已有共享句柄，首版设计允许取消当前等待：只解除该等待者，不取消原任务，不影响其他等待者。要向原任务发出取消请求，须显式调用第 6 节的 `[task cancel]`。
- 首版拟不让 `@catch` 捕获取消：取消不是 `@throw`，不要求声明 `throws`。任务主体中的普通 `await` 遇到子任务取消时按取消退出；清理中的优先级按 §6.1。业务异常仍由 `@catch` 处理。暂停本身不触发 `@finally`；接受取消后，`defer` 和 `@finally` 仍运行。清理不能用 `return` 或未处理异常把已接受的取消改成成功或普通失败，清理异常保留供诊断。

**对象接收者验收（拟定，未实现）。** 用带身份标记与析构计数的对象，把任务引用、调用方引用与结果引用分开验证。每组排空临时自动释放池，并避免测试夹具额外持有原接收者。

- **创建时捕获。** 先取任务句柄但不启动，再把调用方变量改指另一对象并释放原引用。首次启动后，方法体和清理都应访问原对象；另以丢弃未启动句柄作对照，原对象应恰好析构一次，方法体和未注册的清理均不执行。
- **运行期间保活。** 启动后释放最后一个外部句柄，由调度器继续推进。分别覆盖成功、失败和接受取消；让清理直接等待另一个任务，挂起前后都读取原接收者。清理结束前原对象不得析构；不经终态载荷或诊断保活的对照中，终态公布前释放任务对原对象的持有。以不持有任务的测试观测点核对顺序，不能用仍存活的外部句柄代替运行引用的验证。
- **终态载荷独立持有。** 保留终态句柄，比较返回无关值、返回 `self` 和失败异常分别不持有或持有 `self` 的情况。只有载荷持有的对照应继续保活接收者。再取得独立的观察结果，释放句柄并确认缓存已经销毁；结果仍保活其载荷，最后一份载荷所有权释放后原对象才恰好析构一次。取消且无诊断引用的对照不应由终态缓存保活接收者；若诊断强持有的异常又持有接收者，按 §6.2 消费记录后再核对析构，不把该引用算作任务对 `self` 的持有。
- **派发一致性。** 用同一组身份和析构断言覆盖静态类调用、覆写、`super`，以及只读接收者契约实现后的 `const` 调用。普通 `await` 的对象返回探针只验证结果交接，不能代替本组接收者验收。

## 5. 已选写法，拟定语义：显式观察终态

```tuzo
int count = await [ring read];
auto valueOutcome = await [NPTask outcomeOf:[ring read]];

auto task = [obj refresh];
auto objectOutcome = await [task outcome];
```

- `outcomeOf:` 接收直接等待的操作。对借用型值方法，由编译器识别直接 `await` 形状，不按普通任务参数先求出可逃逸句柄。脱离该等待形状使用借用型调用应报错。
- `[task outcome]` 观察已有任务，不消耗共享句柄。两种形式都观察原任务，不另启包装任务，也不改变任务归属或取消转发规则。
- 终态为成功（携带值，`void` 无载荷）、失败（携带原异常）或取消（无载荷，且清理已结束）。合法的 `nil` 仍可为成功值。观察失败不触发 `@catch`，不要求当前方法声明 `throws`；可显式重新抛出。交付的值或异常不依赖任务帧，不能携出接收者借用。
- 只能把子任务的取消变成分支，不能吞掉当前等待者自己的取消。当前任务在交付前接受取消时，按其取消规则退出，不产出结果；交付后到来的请求留到下一个可接受取消的检查点。已经进入取消清理后，新发起的等待按第 6.1 节处理，不改变当前任务的退出原因。

### 5.1 结果类型、访问器与分支检查

`NPTaskOutcome<T>` 是已选定的拟公开类型名：按值持有的带标签结果，不是任务句柄，也不要求继承 `NPObject`。状态枚举名已选为 `NPTaskOutcomeKind`，三个值为 `NPTaskSucceeded`、`NPTaskFailed`、`NPTaskCancelled`。首版保留成功类型 `T`，不把 `throws(E)` 的 `E` 变成第二个类型参数；失败保有原异常对象的身份和实际类型，通过统一的异常对象类型读取。结果不提供修改标签或载荷的接口，但结果变量可以重新赋值；返回的对象也不因此变成只读对象。具体 ABI 和布局仍未定，且尚未实现。

已确认的同步、只读、非消耗访问器如下：

| 访问器 | 契约 |
|---|---|
| `[outcome kind]` | 判别成功、失败或取消；枚举项为 `NPTaskSucceeded`、`NPTaskFailed`、`NPTaskCancelled`。没有未完成状态。 |
| `[outcome value]` | 仅在成功时读取 `T`；`NPTaskOutcome<void>` 不提供该访问器。 |
| `[outcome exception]` | 仅在失败时读取原异常，不会重新抛出；首版返回 `id`。 |

**失败载荷的静态类型（拟定，未实现）。** 选择 `id` 是为了与现有通用 `@catch (id e)` 的对象表示一致，不是把终态观察变成异常捕获。无论操作声明 `throws` 还是 `throws(E)`，读取失败载荷均返回同一个原异常对象，不包装、不复制，也不要求异常继承新的基类。`id` 只擦除访问器返回值的静态具体类型，不改变对象身份或动态类型。调用者如果需要具体类型，沿用现有类型检查与转换；显式 `@throw` 仍按调用者所在上下文的现有 `throws` 规则检查，访问器不自动恢复原操作的静态 `E`。验收用不同异常类验证同一访问器的静态类型、读取后不进入 `@catch`、对象身份不变，以及显式重新抛出与普通 `@throw` 遵循同一检查。

能证明访问的是同一结果且分支错误时，编译器报错；重新赋值或 `case` 落入使状态不再确定时，不能只凭标签判定。不确定时执行运行时检查；取错载荷报告访问错误并终止，不返回替代值，也不产生可捕获的任务异常。`switch ([outcome kind])` 缺少终态分支且无 `default` 时提示遗漏，不改变 C 风格 `switch` 的语义，也不要求用 `switch` 才能访问结果。

### 5.2 Outcome 的所有权与 ABI 边界（本地值已验证；跨 TU ABI 未承诺）

**源码探针进度（macOS arm64）。** `cargo test -q -p tuzoc --test async_main task_outcome_observes_without_rethrowing -- --nocapture` 已通过；集成用例自身分别运行 `-O0` 与 `-O2`。它验证整数成功值、共享任务失败的重复观察、销毁任务后仍与原异常对象同一，以及失败观察不进入 `@catch`。探针显式包含 `tuzo/runtime.h`，所以不证明枚举项在未导入该头时可见。异常的另一份源码引用仍存活，因此该用例不证明 Outcome 持有权或最终析构。此前 `type is outside the TUIR minimum slice` 的局部声明阻塞已由 Outcome 私有表示及观察 lowering 越过；此记录不把它当作 ARC 生命周期或取消验收。

**局部 ARC 探针（macOS arm64）。** `cargo test -q -p tuzoc --test async_main task_outcome_ -- --nocapture` 通过两个用例，分别覆盖 `-O0` 与 `-O2`。新增用例销毁共享任务并检查活任务数回到基线，验证成功对象仍可调用方法；对副本自赋值，再从失败局部值替换原 Outcome，验证成功对象只在最后一份副本退出时析构。失败用例只以整数记录原异常地址，核对原异常身份；异常副本经 `@throw` 退出，排空内层池后异常仍被外层 Outcome 持有，外层退出后总计恰好两次析构。后端将交付的强引用转入局部 ARC 槽，副本独立持有，替换使用现有的先保留再释放操作。

**直接替换和部分临时值（macOS arm64）。** `first = await [NPTask outcomeOf:fail()];` 原先进入 checker 的克隆检查分支，跳过了赋值右侧观察节点的类型标注，导致 TUIR 报 `missing type is outside the TUIR minimum slice`。该分支现在按任务的静态类型标注观察。生命周期探针恢复了直接替换，验证旧成功载荷与新失败载荷的析构时机；还验证单独丢弃失败观察、仅访问临时值的 `kind` 后，原异常各析构一次且任务活跃数回到基线。`cargo test -q -p tuzoc --test async_main` 通过 15 项，生命周期用例同时运行 `-O0`、`-O2`。直接观察产生的临时值现已验证两个 ARC 交接形态：`value` 作为消息接收者，`exception` 作为普通函数实参。用例核对对象方法结果、异常身份、调用后的析构计数和活任务数。checked EH 在 async lowering 前运行，因此须识别原始直接观察语法，避免把访问器提前移入没有调用级清理的临时声明。一般表达式仍未覆盖：例如把临时对象 `value` 直接与 `nil` 比较时，当前 lowering 没有载荷清理位置，会要求先绑定局部值。共享观察的 checked EH 提升、后续实参抛出时的释放、嵌套调用以及其他完整表达式仍需独立测试；调用自身的清理不能证明外层完整表达式的生命周期。

**运行时探针与端到端证据的区别。** hosted 运行时的内部 `__tuzo_task_observe` 复用普通等待的调度路径，但不写入 checked EH 槽。macOS arm64 的 C 探针验证直接观察标量成功值、直接及重复共享失败观察的异常身份和载荷寿命；它本身不验证源码访问器或局部值复制。上述语言层行为由本节引用的 TUIR 回归覆盖。freestanding 不在 Outcome 支持范围内，除非未来新增对应运行时入口和独立验收。

**TUIR → LLVM 现状（macOS arm64）。** 在默认 checked EH 下，分别以 `-O0` 和 `-O2` 运行普通 `await` 探针：`void` 子任务的写入可见，`int` 返回值正确，C 指针和 `NPObject` 引用保持身份，两个优化级别均退出 `0`。独立的 `double` 和按值 `struct Pair`（`long` 加 `double`）探针在两个优化级别均退出 `1`，在异步函数声明处报 `async result must be void, a word-sized integer, or a pointer`，未执行到等待点。对象引用正例在原始引用仍存活时比较身份，不验证独立保活，也不验证 Outcome 或缓存交付。

**对象结果生命周期对照（现状证据）。** 在同一 TUIR → LLVM 配置下，用带 `dealloc` 计数的对象比较普通 `await` 与同步构造。`saved = await task` 在 `-O0` 和 `-O2` 均被拒绝：已有拥有型局部变量的替换要求消息结果、对象变量或空指针常量。改为先用 `await task` 初始化新局部变量，再赋给外层引用，两个优化级别均能重复等待同一任务并取得同一对象；将局部任务变量置 `nil`、退出内层作用域和 `@autoreleasepool` 后，仍能通过外层引用读到预期值。但退出外层结果作用域时，异步版观测到零次析构（退出码 `10`），同步构造对照恰好一次（退出码 `0`）。这不是 Outcome 的实现结果。`-O0` LLVM IR 进一步显示：两个 `await task` 都调用非消费的 `tuzo_task_await`；`saved = first` 调用 `tuzo_retain`，但 `task = nil` 仅向句柄槽写入空指针，未调用 `tuzo_task_dispose`。同一探针中的直接 `await make_payload()` 则调用 `tuzo_task_await_consume`。现有运行时在缓存对象结果时取得强引用，在非消费等待交付时另取临时引用并交给 autorelease pool；消费等待在此交付步骤后显式调用 `tuzo_task_dispose`。因此共享探针的置空操作没有验证缓存销毁，零次析构也不能单凭此探针归因于结果交接时的某个具体引用。

**消费式直接等待对照（现状证据）。** 去掉 `spawn` 和任务变量，在内层 `@autoreleasepool` 用 `Payload first = await make_payload()` 初始化结果，再把它赋给外层拥有型变量。默认 TUIR → LLVM 下，`-O0` 和 `-O2` 均退出 `0`：等待返回时对象有效、池排空后外层引用仍可调用方法、外层结果作用域退出时恰好析构一次。与共享探针相比，此对照不依赖把任务变量置空；它验证了普通直接等待的对象生命周期，不验证共享缓存销毁、Outcome 的独立载荷或取消路径。

**对象结果验收。** 对直接及共享观察分别核对任务缓存和每份交付结果的所有权：释放最后一个任务持有后，结果仍可用；释放最后一份有效载荷所有权后，对象恰好析构一次。重复观察须保持对象身份且不重新执行任务。测试应另行确认任务缓存确已销毁，不能只用局部句柄置空推断，也不能只以对象仍可访问作为通过条件。

**首版载荷范围（设计规则，未实现）。** `T` 来自被观察操作声明的异步返回类型，不从运行时值、缓存槽或 LLVM 位表示推断。首版仅允许下表所列类别与该目标已支持的普通 TUIR → LLVM 异步返回类型的交集。未支持的载荷在编译期拒绝；不能因为后端能把两种类型存入同样大小的槽位，就让终态观察接纳普通 `await` 不支持的类型。

| `T` | 成功分支 |
|---|---|
| `void` | 无载荷，无 `value` 访问器；仍可区分成功、失败和取消。 |
| 不超过目标机器字宽的整数 | 保留声明类型、位宽及有符号性；不做统一字宽的源码类型提升。 |
| C 指针 | 保留声明的指针类型及限定；空指针是合法的成功值，不取得所指存储的所有权。 |
| ARC 对象引用 | 保留声明的对象引用类型和已有类型限定；结果独立持有对象，`nil` 是合法的成功值，不等于失败或取消。 |

浮点、按值聚合和超过目标机器字宽的整数不在首版范围；不隐式装箱，也不让终态观察成为绕过普通异步返回限制的入口。是否支持具体指针子类或其他未探测的类型形态，以各目标已有异步返回支持和验收为准，不从某个指针或整数正例推广。此范围不推导出固定标签、布局或 C ABI。

**载荷验收。** 在每个拟支持目标上分别验证普通异步交付基线和 Outcome；普通 `await` 通过只建立基线。两种观察形式都须验证 `void` 成功、同宽有符号和无符号边界值、C 指针身份与空指针、ARC 对象身份与 `nil`、失败和取消。用编译期类型对照验证访问器返回声明类型，而不是同宽替代类型；`void` 的 `value` 访问和不在范围内的载荷应在编译期被拒绝。若源操作已先被异步返回限制拒绝，只记录该层诊断，不视为已独立验证 Outcome 的类型检查。跨 TU 交付和 ARC 销毁另按下列验收核对。

**默认 LLVM 的整数与 C 指针 Outcome（macOS arm64，已验证）。** `task_outcome_preserves_integer_and_pointer_payload_types` 在 `-O0`、`-O2` 验证直接和共享观察均完整交付 `long long` 最小值与 `unsigned long long` 最大值、保留 `const int *` 指针身份，并将空指针交付为成功。`_Generic` 对照确认访问器的静态有符号性及指针所指类型的 `const`。共享探针使用文件作用域指针 typedef：直接写 `async ^const int *` 在解析阶段失败，局部指针 typedef 在 TUIR 被拒绝，均先于 Outcome 交付。后续可去掉观察，分别用普通 `await` 验证这两种 block 写法；它们不影响文件作用域别名的已测路径。

**整数边界补充（现状证据）。** macOS arm64 上，普通 `await` 在 `-O0` 和 `-O2` 下均完整返回 `long long` 最小值（−2⁶³）和 `unsigned long long` 最大值（2⁶⁴−1），退出码均为 `0`。同步 `unsigned __int128` 返回对照在两个优化级别均因 typedef 超出 TUIR C5 能力范围而被拒绝（退出码 `1`）；这不是异步返回宽度检查的证据，不能据此断言更宽整数在异步路径上如何处理。这些探针也不验证 Outcome 编码或其他目标平台。

- **终态缓存。** 在释放任务帧、接收者和其他执行期捕获前，终态缓存必须取得有效载荷的所有权。成功缓存持有 `T`，失败缓存强持有原异常，成功 `void` 和取消均无载荷。发布终态后，缓存的标签和载荷不再改写。
- **交付。** 每次观察在释放等待者对任务的内部引用之前，先构造独立的结果值。共享观察不消费缓存；直接观察也不要求任务帧或句柄随结果存活。对 ARC 载荷取得独立的所有权，不复制对象本身；对标量和 C 值类型按其类型复制。观察失败不走普通 `await` 的异常交付路径，不设置等待者的异常标志。
- **复制、赋值与销毁。** 只对当前有效分支执行该类型已有的复制和销毁操作。赋值先取得新载荷再释放旧载荷，涵盖自赋值与同一对象别名；销毁只处理有效分支。访问器不消费结果，返回值沿用 `T` 或异常对象引用的现有规则。普通 C 指针仍只复制指针，不保活其所指存储；可证明指向将退出的帧或借用接收者的值，不得通过 outcome 逃逸。
- **表示与 C 边界。** 首版拟采用按 `T` 专门化的标签加类型化载荷；这是逻辑表示，不承诺标签宽度、对齐、字段偏移或底层传参方式。现有 `NPTask` 的 `void *result` 不是 outcome 的布局契约。第一阶段不跨 TU 交换 Outcome，也不在 C 接口暴露其表示。C 桥接通过显式适配，返回标签和适合该接口的具体值或对象引用，并按桥接接口的既有所有权约定交接。

**清理中断时的 Outcome 所有权（已验证）。** `ordinary_await_runs_nested_defer_on_cleanup_cancellation` 扩展了普通对象对照：在 `@finally` 或 `@defer` 中创建持有对象的局部 Outcome，随后等待会取消的子任务。默认 LLVM 的 `-O0`、`-O2` 均得到轨迹 `12345`：已登记的内层清理能读到载荷，外层清理开始前载荷恰好析构一次，观察到的终态为取消，活任务数量恢复基线。直接写 `[[held value] digit]` 曾被 TUIR 拒绝；当前回归以显式局部 `LocalPayload payload = [held value];` 验证该载荷访问路径。直接嵌套消息形态仍不在此用例的证明范围。

**当前回归状态。** `cargo test --workspace -q` 通过，含 `async_main` 55/55、无忽略项；`./tests/multi_tu/run_multi_tu.sh` 在 LLVM 路径通过 19/19；`./test_all.sh -j8` 报告 285/292 通过、7 个预期失败、0 个意外失败，另有 35 次 ARC → MRC 回退，不计作 ARC 通过证据。

**访问器类型与显式重抛（已验证）。** `task_outcome_accessor_type_contract` 在默认 LLVM 的 `-O0` 和 `-O2` 验证直接观察 `void` 成功，且 `_Generic` 匹配 `exception` 的静态类型 `id`；同一探针增加 `[result value]` 后收到 `NPTaskOutcome<void> has no 'value' accessor`。`task_outcome_owns_active_payload_until_last_copy_exits` 另证对失败值显式 `@throw [copy exception]` 可由 `@catch (id caught)` 捕获，并保留原对象身份。同一用例也验证共享 `NPTask<void>` 的两次观察均交付成功，销毁任务后活任务数恢复基线。

**错误终态访问（已验证的静态范围）。** `task_outcome_rejects_provably_wrong_case_access` 验证普通命名 `case` 内，同一局部结果的 `value` 与 `exception` 在所有已知入边都不匹配时会报错；覆盖直接返回（含 lowering 生成的返回值初始化式）、相邻标签及前一分支 `break`，另以不同接收者作为编译通过对照。`task_outcome_checks_accessor_state_independently_of_nil_payload` 验证重新赋值、允许成功路径贯穿的访问以及不确定时的运行时终止；均含 `-O0` 和 `-O2`。当前分析不跨任意分支和表达式求值推断状态，也不推断 `default` 的补集；这些路径保留运行时检查，不能算作静态验收。扩展时应使用控制流和绑定身份，并成对增加错误以及重赋值、跳入、遮蔽等无误报对照。异步套件 54/54 通过。

**终态检查的控制流对照。** `task_outcome_switch_access_respects_incoming_edges_and_bindings` 在 `-O0`、`-O2` 上验证三种路径均读取成功值 `42`：`goto` 从 switch 外跳入失败分支的标签、失败分支使用同名局部接收者、失败分支将原接收者赋值为成功结果。后两例复制 switch 外已经取得的结果，以单独验证状态检查。

**switch 内等待的降级（已验证）。** 原先 `lower_awaits_m2` 未遍历 `Switch`、`Case` 或 `Default`，导致 case 内的合法观察被当作普通消息派发。现在遍历 switch 条件和分支体，不改写 case 常量表达式。`task_outcome_lowers_awaits_inside_switch` 在 `-O0`、`-O2` 验证条件中的普通 await、case 内的独占观察、default 内的共享观察，按顺序得到 `123`，并恢复任务计数。`task_outcome_cancel_parked_direct_observer` 在 case 内取消挂起的独占观察，确认未交付载荷、父任务得到取消终态，子清理先于父清理（轨迹 `1234`）。全套 `async_main` 59/59 通过；这不扩展静态终态分析的范围。

**后端边界（已验证）。** `task_outcome_rejects_unsupported_pipeline_modes` 分别验证直接和共享观察：默认 hosted TUIR LLVM 可以编译链接；legacy C 和 `-ffreestanding` 在 checker 阶段报 `task outcome observation requires hosted TUIR LLVM with checked exceptions`，不再落到生成 C 的未声明标识符或链接期缺符号。用同步入口避免普通 `async main` 的宿主限制掩盖 Outcome 诊断。`-eh legacy` 在默认 TUIR 中由选项检查拒绝，不计作 Outcome 专属测试。若后续启用其他后端，须先提供对应观察入口和终态所有权，再以同一探针转成可执行正例。异步套件 55/55 通过。

**取地址限制（已验证一条路径）。** `cargo test -q -p tuzoc --test async_main task_outcome_rejects_taking_a_local_address` 通过：默认 TUIR → LLVM 对观察初始化后的局部 `&result` 发出 `cannot take the address of an NPTaskOutcome value`。该检查在 TUIR 构建左值地址时执行，不证明前端、其他后端或下列其他存储限制已经拒绝非法用法。

**入体前取消（仅 hosted stackful 运行时原语）。** `tuzo_task_request_cancel` 只记录请求，调度器入体时检查并跳过任务体，释放运行时持有的接收者，随后走现有完成及唤醒路径。请求标记放在私有协程状态，不改变 `NPTask` 布局；当前对未入队目标的请求也会初始化协程栈。macOS arm64 的 `async_main` 内 C 探针以 `-O0`、`-O2` 验证入队前及入队后但未入体的两种请求顺序：结果槽未被任务体写入，观察交付无载荷 `NPTaskCancelled`，EH 槽不被设置，重复观察及迟到请求不改写终态，接收者仅析构一次，消费后任务计数回到基线。此原语尚未接到源码取消 API，也不处理运行中请求；普通 `await` 尚未沿取消清理退出。生成任务的捕获释放见下文。下一步接入静态类型为 `NPTask<T>` 的 `[task cancel]`，并验证同名普通方法不受影响；随后验证挂起等待者自取消、未提交初始化不析构，以及交付提交后取消不追溯。

**生成任务交付与捕获阻塞。** `task_outcome_observes_generated_task_cancelled_before_entry` 在默认 TUIR → LLVM 的 `-O0`、`-O2` 下验证：带标量捕获的 `spawn` 正常对照运行一次并交付 `42`；另一个生成任务经内部原语请求取消后，不执行任务体，两个连续的源码 `await [task outcome]` 均得到取消标签，不进入 `@catch`，处置后活任务数恢复。仍不验证源码 `[task cancel]`。独立将标量替换为 `Capture object = [[Capture alloc] init]`、让 block 返回 `[object read]`，并在 `spawn` 后将外部 `object` 置 `nil`：正常对照在未请求取消时即于 `tuzo_async_state_tuzo_async_block_0` 的对象方法派发触发 `EXC_BAD_ACCESS`（macOS arm64，`-O0`）。这是捕获存活基线失败，不是取消路径泄漏的证据。另一个将 `spawn` 结果赋给已声明句柄的试写先被 TUIR 以 `conversion is outside the TUIR scalar/pointer slice` 拒绝；保留声明确切初始化的测试以隔离该限制。后续先让对象捕获正常对照在清除外部引用后成功调用且只析构一次，再验证入体前取消同样只析构一次、却不调用方法。

**对象捕获修复与验证。** 上述对象捕获对照不再崩溃：生成的 lazy driver 为写入任务帧的 ARC 对象参数（含 block 捕获）登记独立强引用。运行时在入口结束或因入体前取消跳过入口后释放这些引用；任务销毁还有兜底清理。捕获列表在 `NPTask` 末尾增加内部指针，既有字段未重排，但需要与新运行时一起重建，未验证混用旧产物。默认 TUIR → LLVM 下 `task_outcome_observes_generated_task_cancelled_before_entry` 在 `-O0` 和 `-O2` 验证去掉外部强引用后，正常分支仍能调用对象方法并交付 42，取消分支不调用该方法；两者均在观察后、处置句柄前恰好析构一次，处置后活任务计数回到基线。`async_main` 17/17 和 `git diff --check` 通过。仍未验证 freestanding 捕获行为、运行中取消、挂起等待者自取消和交付提交。

**源码取消分派（入体前已验证）。** 默认 hosted TUIR → LLVM 按接收者静态类型把 `NPTask<T>` 的零参数 `[task cancel]` 绑定到 `tuzo_task_request_cancel`，不按选择器名称全局替换。`task_outcome_observes_generated_task_cancelled_before_entry` 在 macOS arm64 的 `-O0`、`-O2` 验证函数调用接收者只求值一次、普通对象的同名方法照常分派，以及两个观察均得到相同取消终态。上面两段的源码未接入表述是当时探针的历史状态。仍需验证不支持配置的诊断，并接入 `[NPTask checkCancellation]`、运行中与挂起取消、普通 `await` 的清理退出和交付提交边界。

**请求与终态分离。** hosted stackful 运行时分别记录 `cancel_requested` 和 `cancelled`。前者可在任务运行时置位；目前只在入体前接受并置位后者，Outcome 根据已接受的取消而非请求标记交付。`runtime_observation_keeps_payload_after_task_disposal` 的 `-O0`、`-O2` C 对照在任务体内向自身请求取消，随后正常返回 42；观察仍交付成功、EH 槽保持清空，消费后任务计数恢复基线。**运行中接受取消（仅运行时原语，已验证）。** `__tuzo_task_accept_cancel` 仅在当前任务有未接受请求时返回真，并锁定取消原因，不提前公布完成，也不触碰 EH 槽。macOS arm64 的 `runtime_observation_keeps_payload_after_task_disposal` 在 `-O0`、`-O2` 验证无请求、无当前任务和重复检查均不接受，首次接受后任务尚未完成，退出后两次观察均得到无载荷的取消终态。此 C 探针手动走退出路径，不验证语言清理。运行中接受取消和入体前取消现在共用接收者释放路径：任务入口返回（或被跳过）后、终态发布前释放。探针在 `-O0`、`-O2` 验证接受取消后入口返回前接收者仍存活，首次观察返回时已析构一次，消费句柄不再析构。更新后 `async_main` 17/17 与 `git diff --check` 通过。EH 和 defer 的清理改写目前早于 async 入口生成，不能在 async 降级末尾插入裸 `return` 来代表取消，否则会跳过已注册的清理。下一步接入独立于异常的结构化清理退出，并验证 `@defer` / `@finally` 各运行一次、`@catch` 不进入；正常清理期间推迟新请求也需单独验证。

**第一阶段的合法值与存储（部分验证）。** Outcome 只作为自动存储期的局部值或表达式临时值使用。声明必须用同一 `T` 的有效 Outcome 初始化（从终态观察取得或从有效值复制）；显式类型和 `auto` 均可。没有未初始化、默认或零初始化形式，不开放聚合/数组成员、静态或全局存储、取地址、逃逸捕获、作为普通函数或方法的参数或返回值、可变参数或通过原始字节构造、复制、清零。仅允许编译器生成的内部交接，不因两端在同一 TU 就开放源码级按值调用接口。初始化只在交付已提交后建立有效值；取消或异常未完成初始化时不销毁不存在的值。有效局部值在所有作用域退出路径按有效分支销毁；同类型赋值先取得新载荷再释放旧载荷。验收覆盖观察初始化、同类型复制、自赋值、分支替换、初始化前取消和每种退出路径；其余上述形态须在编译期拒绝。

**局部初始化与推断（部分验证）。** `task_outcome_requires_valid_local_initialization_and_assignment` 检查无初始化、`{0}`、同宽但不同载荷类型的初始化和赋值、线程存储期均收到专用诊断，并对照验证同类型赋值和 `auto inferred = result`。早期推断复用异步返回签名的任务句柄规范化，只更新检查器签名表，不提前改写原 AST。`task_outcome_observes_without_rethrowing` 验证独占观察的 `auto` 初始化和整数访问器；`task_outcome_owns_active_payload_until_last_copy_exits` 验证带括号的共享观察可推断为 `NPTaskOutcome<Payload>`，释放任务句柄后仍可复制有效载荷并通过静态类型派发，最后一份所有权退出时恰好析构一次。两项均在 `-O0`、`-O2` 执行，`async_main` 57/57 通过。`task_outcome_rejects_unsupported_pipeline_modes` 另验证：两种 `auto` 观察在 hosted TUIR 的 `analyze_document` 中均无诊断，显式与推断形式在 legacy 和 freestanding 均报告专用的后端限制诊断。此结果不覆盖所有异步操作表达式形式。文件作用域 Outcome 别名曾先在检查器报 `no visible method 'value'`，只修正检查器后又在 TUIR 报 `receiver static class is required to dispatch in the O1 slice`。两处接收者分类都解析别名后，`task_outcome_accesses_file_scope_aliases` 在默认 hosted TUIR → LLVM 的 `-O0`、`-O2` 下验证两级别名的 `kind`、`value` 及别名与显式类型之间的双向初始化复制；`async_main` 62/62 通过，含原有别名签名和存储负例。函数内声明的 Outcome typedef 不在该正例范围内：此前 TUIR 在访问器之前即拒绝局部 typedef。后续用相同程序将别名移至 `main`，并以普通局部标量 typedef 作对照，区分局部声明降级与 Outcome 接收者分类。`sizeof(result)` 和 `sizeof(NPTaskOutcome<int>)` 均可用；这只证明能查询大小，不证明能按字节读写或复制，也不承诺布局。

**取地址与原始字节操作（已验证的 TUIR 范围）。** `task_outcome_rejects_address_and_raw_byte_operations` 在默认 TUIR → LLVM 下验证：直接取址、通过 `unsigned char *` 读字节、向或从字节缓冲区 `memcpy`、对 Outcome 执行 `memset` 均在取址处拒绝；从 `NPTaskOutcome<int> *` 字节缓冲区读入及零值强转赋值分别报 Outcome 初始化/赋值来源诊断。正例通过同类型局部复制及 `sizeof`，在 `-O0`、`-O2` 读取 42。先前单条取地址测试现由该组合测试替代。此证据只覆盖 TUIR 构建路径和这些具体形态，不证明 legacy C、freestanding 或所有库封装都拒绝非法字节操作。

**标量载荷对照（已验证）。** `task_outcome_matches_ordinary_await_for_scalar_payloads` 在默认 hosted TUIR → LLVM 的 `-O0`、`-O2` 对比普通 `await` 和独占 Outcome 观察。两者均交付 `signed char` 的 -128、`_Bool` 的真值、`unsigned long long` 别名的最大值及枚举 `ModeOn`；Outcome 均为成功终态。前三类通过 `_Generic` 验证访问器类型。枚举值由两档优化下的运行测试验证；静态类型由独立的 `task_outcome_value_preserves_enum_type_for_switch` 验证：`[result value]`、普通 `await` 得到的 `Mode` 局部值及同步 `Mode` 调用均诊断缺少 `ModeOff`，相同分支的 `int` 对照编译成功。两项专项测试均通过。用 `Mode` 作 `_Generic` 关联类型时，普通 `await` 得到的 `Mode` 局部值也会被 TUIR 以 `unsupported association type` 拒绝，这是独立的关联类型限制。待该限制解除后，再用普通 `await` 和 Outcome 访问器补充 `_Generic` 对照。

**嵌套签名限制（已验证）。** 修复前，`async NPTaskOutcome<int> gives(void);`、返回 Outcome 的回调参数和同类型的函数指针变量均能通过 `tuzoc -c`。检查器现在遍历归一化后的任务业务类型及间接签名。`task_outcome_rejects_source_signatures` 验证直接及 typedef 形式的 async 返回、回调返回和回调后续形参仍报专用诊断；普通 `async int` 声明和可执行的普通函数指针调用作通过对照。`task_outcome_rejects_callable_variable_type` 验证函数指针变量被拒绝。`async_main` 60/60 通过；这不证明所有 block、聚合或原始字节路径均被拒绝。

**直接条件比较的编译期诊断（已验证）。** 修复前，checked EH 将 `if ([result kind] == NPTaskFailed)` 的访问器提升至临时变量，分支中的 `return [result value];` 因而未报错。TUIR 的 checked EH 现在保留不需要异常排序的直接比较；检查器确认接收者的 Outcome 类型、排除被局部声明遮蔽的状态常量，并用比较结果分别检查两个分支，不依赖生成的临时变量名称。`task_outcome_rejects_provably_wrong_if_access` 已解除跳过，验证 `==`、反向 `!=`、`else` 及 `exception` 误读的专用诊断，正确访问和状态常量被遮蔽的正例在 `-O0`、`-O2` 均返回 42。`task_outcome_branch_access_respects_incoming_edges_and_bindings` 在两种优化级别验证重赋值、同名局部绑定和跳入标签不会误报。`cargo test -q -p tuzoc --test async_main` 通过 63 项、无跳过。分析不追踪复合谓词、经其他变量保存的状态或任意控制流，不能证明的访问仍按实际终态检查；若扩展静态分析，需分别验证复合条件、赋值失效和分支外跳入。

**可变参数与逃逸捕获。** 默认 TUIR → LLVM 现在在可变参数提升前拒绝 Outcome，避免按普通聚合值传递；`task_outcome_rejects_variadic_argument` 在直接调用和经 `int (*)(int, ...)` 的间接调用两条路径核对同一专用诊断。`task_outcome_cannot_escape_through_block_capture` 分别核对 `spawn` 的聚合成员诊断，以及普通同步 block 的通用结构体捕获诊断。后者当前依赖 TUIR 对结构体捕获的限制；若开放普通结构体捕获，仍须保持 Outcome 捕获拒绝。两组测试均用实际读取 Outcome 后得到的整数作通过对照，默认 LLVM 下 `-O0`、`-O2` 均返回 42。捕获测试另验证 `async main` 内 `__block NPTaskOutcome<int> shared = result` 被 TUIR 拒绝；把该声明换成可由 block 修改的 `__block int`，也会出现 `__block requires an ordinary automatic arithmetic scalar` 诊断（诊断中的 `__block` 带反引号）。这是 TUIR 禁止异步状态函数使用 `__block` 的通用限制，不是 Outcome 专属检查。若开放异步 `__block`，应验证标量修改能写回，同时仍在 Outcome 声明处拒绝按引用捕获。聚焦运行 `cargo test -q -p tuzoc --test async_main task_outcome_cannot_escape_through_block_capture -- --exact` 通过；不据此推断其他间接调用形态。`cargo test -q -p tuzoc --test async_main` 通过 26 项，`git diff --check` 通过。`task_outcome_rejects_arrays_but_allows_local_copies` 在默认 LLVM 的 `-O0`、`-O2` 上验证：直接声明、二维数组、局部元素别名、局部数组别名和文件作用域数组别名，均在变量声明行报告 `NPTaskOutcome cannot be an array element`。此前可借数组衰变调用 `memcpy`，现已在数组声明处拒绝；同类型局部值复制仍能运行并读取 `42`。`task_outcome_rejects_nonlocal_storage` 还验证了通过别名声明的二维聚合字段会收到聚合成员诊断。这不代表所有原始字节操作或其他捕获形式均已验收。

**Outcome 终态分支提示与访问器状态（已验证的有限范围）。** `task_outcome_switch_warns_only_for_missing_terminal_cases` 验证缺少失败和取消分支时给出警告、`default` 或相邻终态标签覆盖时不提示；仍保持保守处理，未识别的常量表达式标签不推断覆盖范围。`task_outcome_checks_accessor_state_independently_of_nil_payload` 验证运行时按实际标签检查；静态可证明错误访问诊断另由 `task_outcome_rejects_provably_wrong_case_access` 及 `task_outcome_rejects_provably_wrong_if_access` 覆盖，分析范围与正向控制见这些测试。

**Outcome 局部值的跳转销毁。** `task_outcome_releases_payload_on_scope_jumps` 在默认 LLVM 的 `-O0`、`-O2` 验证：`break`、`continue`、`goto` 离开循环体时，Outcome 持有的成功对象均恰好析构一次，活任务数回到基线。这不覆盖跳转过程中清理体里的等待被取消。

**后续跨 TU 契约（未实现，第一阶段关闭）。** 首先验证同一目标、兼容编译器与运行时且使用一致共享声明的直接按值接口。类型按通常的类型等价规则归一化：同义 typedef 不产生另一套 ABI，同宽或同 LLVM 表示的不同 `T` 不互换。双方须同意标签编码、存储大小与对齐、参数和返回值交接及有效载荷的复制与销毁。寄存器或间接传递方式留给降级设计；现有 LLVM 聚合返回机制不等于 Outcome 的 ARC 交接机制。

- **校验哪些边界。** 只有第 3.2.1 节的托管最终链接入口通过验收后，才开放经共享声明的直接按值参数和返回值。聚合内嵌、间接调用、共享存储及指针形态不随这一阶段开放，不能借这些形态绕过布局与所有权校验。普通跨 TU `await` 只交接 `T`，不属于 Outcome 接口。
- **如何拒绝。** 对支持的接口，比较调用侧预期与实际参与链接的定义：声明中归一化的 `T` 一致只是必要条件，目标及 Outcome 的布局、调用和所有权契约也须被证明兼容。不把同名符号、相同 LLVM 类型或同版本字符串当作充分证据。缺少记录、使用不支持的记录版本、记录有效但契约不匹配分别诊断，定位接口及可识别的调用、定义或归档成员。有相关接口却无法确定实际实现时拒绝，不默认兼容；能证明无关的旧产物不因 Outcome 被拒绝。诊断提示重编相关调用方和实现方，不以改头文件代替重编。
- **验收补充。** 保持导出符号不变，分别替换为缺记录、记录版本未知、`T` 同宽但不同、`T` 相同但所有权契约不同的定义，均须在托管链接阶段拒绝；用同义 typedef 和无关旧对象作通过对照。验证仅本地消费 Outcome 的 TU 不被误判为在普通 `await` 接口上传递 Outcome。契约记录的编码、间接调用的可校验范围，以及链接器选中成员的取证方式仍待设计和验证。

**第一阶段跨 TU 对照（已验证）。** `task_outcome_stays_local_across_translation_units` 分开编译普通 `async int` 生产端和本地消费 Outcome 的调用端，不启用 LTO，交换 `-O0` / `-O2` 后均读到成功标签与 `42`。共享 `.htu` 增加 Outcome 按值形参或返回声明时，两端独立编译均在头文件声明行被拒绝。这不验证后续跨 TU Outcome ABI，也不推断跨 TU 的其他载荷已通过。

**分阶段跨 TU 验收。** 第一阶段拒绝在共享声明中以 Outcome 按值传参或返回，即使双方使用同一编译器。正例是跨 TU 调用返回普通 `T` 的异步函数，调用侧在本 TU 内构造并消费 Outcome。后续开放直接按值接口时，用共享声明分别编译生产者和消费者，不启用 LTO；交换 `-O0` / `-O2` 的编译侧，分别验证结果按值返回与传参，并核对双方 LLVM 调用签名。覆盖成功 `void`、目标字宽整数、C 指针、非空与 `nil` 对象、原异常及取消。对象和异常须在生产侧清理完任务、排空临时池后仍可由消费侧读取，离开最后一个有效结果后恰好析构一次；按成功、失败、取消的顺序反复替换同一结果变量，检查只处理有效分支。另测共享声明中的同义 typedef、位宽相同但类型不同的载荷、旧版或不一致的契约记录，以及 C 适配层只交换具体类型和所有权而不是 Outcome 的原始布局。

**历史探针：清理范围内推迟接受取消。** `runtime_observation_keeps_payload_after_task_disposal` 曾以运行时探针验证两层清理深度；其早期套件计数不代表当前状态。源码层的正常 `@finally`、`@defer` 等待屏蔽现由 `task_outcome_masks_pending_cancellation_during_finally_wait` 和 `task_outcome_masks_cancellation_during_defer_wait` 验证，并覆盖请求取消与已接受取消两类入口。

## 6. 已选写法，拟定语义：取消 API 与检查点

- `[task cancel]` 向句柄所指的任务发出取消请求，同步返回 `void`。重复请求无额外效果；已经公布的终态不受影响。返回不表示目标任务已接受请求或已停止，也不保证它最终是取消态。请求与启动竞争时按第 7 节处理。
- `[NPTask checkCancellation]` 检查当前执行的任务，不检查其他任务。它不挂起、不让出调度权、不抛异常；未接受取消时正常返回 `void`，接受取消时不返回调用点，而是沿取消路径退出。

首版在进入任务体前、`await` 边界和显式检查点接受取消；不自动在每条语句或循环迭代插入检查。没有再到达检查点的任务可以正常结束；未被接受的请求不事后改写终态。

- 进入任务体前接受取消时，不执行方法体或未注册的清理。
- 开始 `await` 时先检查取消，再求值操作数；这一检查若接受取消，不求值接收者和实参，也不创建子任务。等待中的检查和结果交付按第 8 节处理，包括不实际挂起的等待。
- 已注册的 `@defer` 和退出路径上的 `@finally` 仍执行，不重复运行已经开始的清理。清理的取消检查和退出原因优先级见 §6.1；当前后端能力限制不因这些规则自动解除。

### 6.1 清理入口、退出原因与 `await`（拟定，未实现）

清理指执行 `@defer` 或 `@finally` 的动态范围，包括它们同步调用的代码，不包括新启动的子任务主体。当前任务在清理中不接受针对自身的新取消请求；显式检查正常返回，等待仍求值、启动及挂起。若清理后继续用户代码，挂起的取消请求留到清理范围外的下一个检查点；若不再有检查点，不事后改写终态。下面的“子任务取消”是普通 `await` 已提交的子任务终态，不是父任务接受自己的请求。

| 进入当前清理时的退出原因 | 清理正常完成或捕获了失败 | 异常逃出清理 | 普通 `await` 交付子任务取消 |
|---|---|---|---|
| 正常离开（包括待执行的 `return`） | 继续原控制流 | 以清理异常替换原控制流；剩余清理按异常入口处理 | 中止当前清理体，改走取消退出；剩余清理按取消入口处理 |
| 主体已有待传播异常 | 保留原异常 | 以清理异常替换原异常；剩余清理按异常入口处理 | 中止当前清理体，保留原异常，继续剩余清理 |
| 已因取消退出 | 保留取消 | 中止当前清理体，保留取消并按 §6.2 记录该异常 | 中止当前清理体，保留取消，不记录诊断，也不重启已执行的清理 |

表中异常逃出指走完当前清理内部自己的捕获机会后离开清理边界；父级仍有其他已登记清理时继续执行。首版不新增显式 `return`、`break` 或 `goto` 跳出清理的能力；已有合法语法不得覆盖已接受的取消。Outcome 观察子任务失败或取消只产生对应值，不触发表中“异常逃出”或“普通 `await` 交付子任务取消”两列。

**验收。** 三种入口分别测成功、内部捕获、逃出失败与子任务取消，并以 Outcome 观察作对照；正常 `@finally` 后继续执行的用例，核对请求留到下一个清理外检查点；终末清理的用例，核对迟到请求不改写退出原因。历史探针只记录当前行为，不是此表的通过证据。

接受取消后，退出原因锁定为取消，清理可以执行该配置本来允许的 `await`。清理里的 `[NPTask checkCancellation]` 正常返回；清理里的 `await` 不因当前任务已经取消而跳过操作数求值、取消本次等待，或给这次新发起的直接子任务自动转发取消。第 8 节仍适用于**接受取消的那次等待**：若它要取消并等待原直接子任务收尾，必须先完成这一步，再进入父任务的清理。

| 清理中的等待结果 | 普通 `await` | `await [task outcome]` / `await [NPTask outcomeOf:operation]` |
|---|---|---|
| 子任务成功 | 返回成功值，继续清理 | 交付成功终态 |
| 子任务失败 | 按异常路径处理，可被清理内部的 `@catch` 捕获；未处理时退出当前清理体，继续执行剩余的外层清理 | 交付失败终态，不隐式记录诊断 |
| 子任务取消 | 不产生值，不进入 `@catch`；退出当前清理体，继续执行剩余的外层清理，不重启父任务的取消流程 | 交付子任务取消终态，不会把父任务自身的取消变成值 |

直到清理、清理内的直接子任务及其接收者借用都结束，才可释放执行期捕获并公布父任务的取消终态。清理等待可能延长取消完成时间；不提供隐式超时，也不把这种仅限清理期间的行为做成可在普通代码中使用的取消屏蔽 API。

### 6.2 取消清理中的异常诊断（宿主 `@finally` 路径部分实现）

只记录逃出清理体的异常，保留原异常对象及可用的 Tuzo 来源，按逃出顺序交给运行时的诊断渠道。清理内部捕获的异常、被终态观察显式交付的失败，以及清理所等待的子任务取消，不自动记作清理异常。诊断不得替换取消终态、通过外层 `@catch` 重抛、成为 `NPTaskOutcome<T>` 的载荷，或让每个等待者重复报告。

每次异常逃出清理体时，在清除该次异常状态、继续外层清理前，先为诊断记录取得原异常对象的独立强引用，并保留可独立存活的来源信息。记录不借用任务帧或线程局部异常槽，也不持有任务句柄；异常对象自身持有的引用仍按原有 ARC 规则存活。运行时在公布取消终态前将记录按逃出顺序移交诊断渠道，接收方在报告完成后释放记录及其引用。一次逃出只产生一条记录；同一异常对象在不同清理中分别逃出时可各记一次。终态发布不等待报告完成，多个等待者不参与诊断交付。首版不新增面向用户的诊断访问器，具体输出格式不属于语言契约。

**宿主 `@finally` 实测。** `cancelled_task_reports_escaping_finally_failures_once_in_order` 在 `-O0`、`-O2` 验证两个嵌套 `@finally` 各逃出一个失败，`stderr` 恰有两行且依次为 `FirstFailure`、`SecondFailure`；轨迹 `12345` 证明继续外围清理、不进入外层 catch，内部捕获、显式观察和普通等待子任务取消没有额外报告。重复观察同一共享任务不会重复输出，四个异常对象恰好析构四次，其中报告持有的两个在没有当前任务的调度器侧析构，任务计数回到基线。异步套件 44 项通过、无忽略项。运行时在清除 EH 槽前为记录取强引用，在发布终态前把批次交给调度器，再在协程切回后输出和释放；分配失败时只能保留取消终态并丢弃该条诊断。源码 `@defer` 的失败等待也已接入同一报告路径（见文件开头的矩阵）。当前没有记录源码位置，双等待者对照在第一个 `@finally` 开始时确认两个观察者均已进入共享等待且尚未交付；随后两者都只收到 `NPTaskCancelled`，再读一次仍为取消，报告条数、顺序、析构位置和任务计数不变（`-O0`、`-O2`）。同一对象重复逃出由独立用例 `cancelled_task_reports_each_escape_of_the_same_exception` 验证：两个嵌套 `@finally` 抛出同一个局部对象，在 `-O0`、`-O2` 各输出两条 `RepeatedFailure`，对象仅析构一次，直接观察仍只得到 `NPTaskCancelled`，活任务数恢复基线。输出失败由下方独立对照覆盖。

**任务销毁后的诊断消费（运行时探针已验证）。** `runtime_observation_keeps_payload_after_task_disposal` 在 Clang `-O0`、`-O2` 下使用真实宿主运行时队列，测试中只推迟自动排空。消费式读取返回无载荷的 `NPTaskCancelled`，活任务数先回到基线，队列仍独立持有同一个原异常对象。随后排空队列恰好输出一行，异常对象只析构一次，队首和队尾均清空。该探针不增加生产 API，不验证源码位置传递；默认调度器的即时排空由源码用例覆盖。异步套件 53/53 通过，`git diff --check` 通过。

**宿主无等待者排空（已验证）。** `cancelled_task_reports_cleanup_failure_without_waiters` 用同步 `main` 驱动调度器，不 `await`、不 `join` 被取消的任务。唯一的顶层任务在 `@finally` 中等待一个失败的直接子任务，随后是调度泵返回前最后结束的任务。默认 TUIR → LLVM 在 `-O0` 和 `-O2` 均只输出一条 `UnobservedFailure`，且异常在第一次调度泵返回前、没有当前任务时恰好析构一次；处置句柄后再次运行调度泵不会重复报告，活任务数恢复基线。Unix 对照将子进程的 `stderr` 接到只读 `/dev/null`；`-O0` 和 `-O2` 下第一次调度泵返回时 `ferror(stderr)` 确认写入失败，但异常仍在调度器侧恰好析构一次。清除错误标志后再次调度不产生新错误；非消费读取已完成任务仍得到无载荷的 `NPTaskCancelled`，处置句柄后活任务数恢复基线。正常输出对照从不观察结果；输出失败对照只在调度泵返回后读取终态，不登记挂起等待者。两个对照均在排空后才处置句柄，不证明任务销毁后才消费诊断。

**报告位置（历史复现；直接传播与等待传播已验证）。** 新增 `cancelled_task_reports_original_throw_locations`：初始夹具从导入的 `cleanup_failures.tuzo` 两次抛出同一对象，第一次经同步调用，第二次经子任务 `await`，要求两条报告依次指向第 2、5 行。扩展夹具在同步调用的 `@finally` 中捕获另一对象；现在两条报告依次指向第 4、15 行，非取消对照还验证捕获对象与原对象指针相等。修复前 `-O0` 下程序退出 0（终态仍为取消、活任务计数恢复），输出两条报告，但第一条位置断言失败：实际只输出 `Tuzo: exception escaped cancellation cleanup: NPObject`。修复前该用例曾被标记为忽略。现已移除忽略标记；运行 `cargo test -q -p tuzoc --test async_main cancelled_task_reports_original_throw_locations -- --exact` 可在 `-O0`、`-O2` 验证。checked EH 降低 `@throw` 时保留 AST 源跨度，但运行时只收到异常标志与对象；普通 `await` 重新交付失败时，任务缓存也只有原异常对象而无抛出位置。协程切换及清理隔离只保存标志和对象，清理报告队列只持有对象。因此修复前 stderr 只有异常类名，不能定位原始抛出点。现在 hosted TUIR lowering 从共享 SourceMap 解析位置，运行时在协程切换、清理隔离和失败缓存交付时随异常状态传递来源。清理边界和等待点不替代原始抛出点。用导入源文件中的直接抛出及子任务失败重新交付做对照，在 `-O0`、`-O2` 核对文件与行号，同时验证嵌套清理不会串用位置、同一异常对象两次抛出可区分、无来源时不伪造，并保持取消终态、报告顺序及析构次数。

**源码 `@defer` 的抛出位置（已验证）。** 扩展 `cancelled_task_reports_original_throw_locations`，让函数体的 `@defer` 在两层 `@finally` 之后调用第三个抛出点。`-O0`、`-O2` 均只报告三次，按序指向 `cleanup_failures.tuzo` 第 4、15、18 行。内层捕获另一对象不产生报告，也不覆盖先前抛出位置；非取消对照仍捕获原对象，取消终态及活任务计数断言不变。

**首版接收机制设计。** 对有宿主的 TUIR → LLVM 运行时，由调度器持有待报告记录，在任务切换后的调度边界或正常退出前排空；默认向 `stderr` 输出非致命诊断。移交整批记录与公布取消终态按上述顺序执行，但不在任务清理体、等待交付或调度临界区内做 I/O，也不另起报告任务。输出只使用运行时可直接读取的异常类型与已有源码位置，不调用用户可覆写的异常描述方法；没有位置时不伪造位置。打印失败不改写任务终态，也不向等待者交付异常；释放诊断持有的引用时不能借用被取消任务的帧或异常槽。此路径不复用现有会终止进程的 `tuzo_eh_uncaught`；不承诺进程异常退出时完成报告。

**接收机制验收。** 用可延迟消费的运行时测试接收端（不是公开 API），先确认任务终态已交付并销毁任务，再读取记录并释放载荷。两层清理可分别抛出同一对象，验证按逃出顺序各记录一次；再加清理内已捕获、显式观察的失败和子任务取消三个无记录对照。多个等待者都只收到取消终态；宿主默认输出及正常退出排空单独验收。

**无宿主配置的最低保证（设计规则，未实现）。** 无宿主配置不承诺 `stderr` 或可见输出，但与有宿主配置一样，必须移交并消费诊断记录，且在调度泵正常返回空闲前释放记录持有的异常引用。消费不依赖等待者、下一任务或输出端就绪，也不改变已公布的取消终态。

**无宿主接收机制建议（未实现）。** 现有裸机运行时的 `tuzo_console_write` 可由平台覆盖，默认弱实现丢弃字节；未捕获异常入口调用它后会 trap。这只说明有可复用的输出通道，不代表已有取消清理诊断。建议同样在公布取消终态前移交记录，在调度泵的安全边界由平台接收端消费；有控制台时可复用这一输出通道，但不得调用终止入口。无控制台时可以不输出，仍须消费记录并释放它拥有的异常引用，不得无限滞留等候控制台。无宿主配置不承诺 `stderr`、可见输出或进程退出排空。

**消费进度与空闲边界（拟定，未实现）。** 有无输出端只影响记录是否可见，不影响运行时对记录的所有权和释放义务。调度器正常推进到可消费记录的安全边界时即处理待报告批次，不以有等待者、下一任务入队或控制台恢复为前提。尤其是最后一个任务公布取消后，若调度泵正常返回空闲，返回前须消费这批记录；无输出端或输出失败时丢弃记录并释放其引用，不为重试保留异常。释放引用也应在任务帧、异常槽和调度临界区之外执行。此规则不要求取消终态的交付等待诊断完成，也不保证调度泵不再推进或进程异常退出时的报告。

**空闲验收。** 分别以宿主输出、无宿主且有控制台、无宿主且无控制台运行同一对照：最后一个任务在取消清理中留下异常记录，随后正常排空调度泵，不再启动新任务。通过独立计数核对记录只消费一次；测试释放其余强引用后，原异常恰好析构一次。注入输出失败，对照不重试、不滞留引用，且不改写已公布的取消终态。

## 7. 拟定语义：任务句柄的三个阶段

| 阶段 | 所有权与最后一个外部句柄释放时的行为 |
|---|---|
| 未启动 | 句柄保活任务与捕获的参数和 `self`；创建任务不执行方法体。无人再持有且没有等待者时直接销毁、释放捕获，不运行方法体或清理，也不必公布取消终态。 |
| 已启动、尚未结束 | `spawn` 或首次 `await` 只启动一次；运行时在入队前取得所有权，持有到排队、运行、挂起和清理全部结束。即使最后一个外部句柄释放，任务也继续执行，不隐式取消。 |
| 已结束 | 任务执行资源已经收尾；仍存活的句柄只保留已公布终态及其载荷。最后一个外部句柄释放后，若没有内部等待者再需要它，释放缓存。已交付的 `NPTaskOutcome<T>` 独立保有载荷。 |

显式取消若先于启动取得任务，先释放捕获，再公布取消终态；后续等待不启动方法体。若启动先取得任务，走协作取消路径，即使任务体尚未实际运行。共享等待者在可能挂起前取得内部引用，直到完成交付或解除登记才释放；重复等待观察同一终态，不重新运行，也不消耗缓存载荷。

**启动与取消的顺序（拟定，未实现）。** 显式启动和会启动目标的首次等待共用一次启动判定，不能各自入队。目标若已公布取消终态，后续等待只按 §8 交付，不启动它。启动先提交但任务体尚未执行时，由运行方在进入任务体前检查目标自己的取消请求；若接受，跳过任务体及从未注册的清理，但仍释放启动时取得的运行引用和执行期捕获。等待者自身的取消不是目标的取消请求：若在求值前接受，按 §6 不创建直接子任务，也不因本次等待启动共享目标；若已进入等待，则按 §8 区分直接等待的转发与共享等待的解除登记。

**首次等待的启动提交。** 操作数成功求值后，等待者先持有目标，再在同一调度步骤检查自身是否能接受取消，并决定是否因本次等待首次启动目标。若取消先被接受，这次等待不得启动未启动的共享目标；对新建且未启动的直接子任务，释放捕获、销毁未发布的任务、结束借用，不执行任务体或未注册清理。已发生的实参副作用不回滚；求值抛出异常时没有目标可供提交，本等待不执行第二次检查。若启动已提交或目标已由另一操作启动，适用 §8 的转发或解除登记；已完成目标不再启动。在清理范围内，自身请求不拦截这一提交（§6.1）。

**启动提交验收。** 分别在操作数求值前、求值期间以及启动提交后请求取消。检查求值次数、目标是否入队、直接子任务是否释放捕获及借用、共享目标能否由另一等待独立启动，以及清理中的请求是否被推迟。另测求值期间发出请求后求值抛出：不提交启动、不执行第二次检查，按当前入口的异常规则处理；若随后还有清理外检查点，待处理请求仍可在该处被接受。

**启动顺序验收。** 对同一对象任务分别控制取消先于启动、启动已提交但尚未入体时请求取消、已入体后在检查点接受取消。前两组均要求任务体副作用和未注册的清理为零，第三组要求已注册清理恰好执行一次；三组都核对执行期捕获只释放一次，重复等待不重新启动。另测显式启动与首次等待先后到达但均无取消时只执行一次，以及等待者在操作数求值前接受取消时，带副作用的实参不求值、已有但未启动的共享目标不被该等待启动。

借用型值方法不暴露可持有句柄；直接等待持有该操作直到清理和借用结束。已独立启动的对象任务即使无人再持有外部句柄，也可能无限期占用资源；释放句柄不是停止请求。

## 8. 拟定语义：取消唤醒与终态交付

运行时协调检查子任务终态、检查等待者自身取消请求和登记等待，不能丢失在登记前后到达的通知。完成或取消可合并唤醒，不重复入队，也不从通知回调重入等待者。**唤醒只要求重新检查，不提交交付，也不表示用户代码可以继续。**

- 直接等待（包括 `outcomeOf:`）接受等待者自身取消后，向尚未结束的子任务转发一次请求，并继续等子任务清理完；已结束则不转发。借用型值方法必须在此结束借用，之后才能退出父任务。
- 共享等待（包括 `[task outcome]`）接受等待者自身取消后，只解除这次等待并释放其内部引用，不取消原任务，也不影响其他等待者。解除登记和完成通知必须协调：不能再访问已解除的记录，也不能重复交付。
- 每次等待在一个不可分割的判定点，只提交一次决定：交付子任务终态，或接受等待者自身取消。请求先于交付决定生效，则不产生结果、不传播子任务异常；已提交交付时，迟到请求留到下一个取消检查点。普通 `await` 按原规则交付，终态观察把子任务终态作为值交付。两者都不改变子任务已经公布的终态。

例：子任务成功并唤醒父任务，但父任务尚未提交交付便收到取消，则父任务按取消退出，子任务仍为成功；若交付已提交，即使下一条用户语句还未执行，也不撤回已经决定的交付。执行清理的任务不接受新的自身取消，包括正常完成后还会继续主体的 `@finally`。清理中发起的等待按第 6.1 节处理，不进入自身取消转发路径。

**交付子任务取消与接受自身请求是两条路径（拟定，未实现）。** 在任务主体中，若交付判定已选中子任务的取消终态，普通 `await` 不返回值、不进入 `@catch`：先解除本次等待、释放目标引用；直接借用型调用同时结束借用。随后当前任务以取消为退出原因运行自己的清理，即使它从未收到 `[task cancel]`。目标已经完成清理并公布终态，不再向它转发取消，也不再次等待它。这个规则同样适用于普通 `await` 等待共享句柄；它不改变目标或其他等待者。若用终态观察交付同一个取消终态，则得到子任务的取消分支，当前任务继续执行。若交付之前优先接受了等待者自己的取消，两种写法都不交付子任务的终态；在任意清理入口发起的等待均按 §6.1 处理。

**交付对照验收。** 用已取消目标和挂起后才取消的目标各跑一次：普通直接等待与普通共享等待均跳过等待后的语句和 `@catch`，当前任务的清理只跑一次；对应的两种显式观察均交付子任务的取消分支，且可以继续执行。直接借用对照核对目标先完成清理、借用结束后父任务才进入清理；共享对照让其他等待者继续观察同一终态。再让等待者在目标已经发布取消、但交付尚未提交时接受自己的取消，验证两种观察形式都不会返回 Outcome，且不转发给已经结束的目标。

### 8.1 等待登记与引用交接（拟定，未实现）

现状边界（TUIR → LLVM hosted stackful runtime）：`tuzo_task_await` 先调用 `tuzo_task_start` 入队目标，再检查 `finished`；未完成且当前在任务中的等待者被挂到子任务协程的单链表，随后才 `swapcontext` 让出。因 `start` 只入队、不会同步运行目标，普通单调度器路径没有“子任务在登记前运行完”的窗口。`coro_finish` 先置 `finished`、摘下整条等待链、逐项清掉等待链接并重新入队等待者，然后切回调度器。此处未看到独立的等待记录或目标引用计数；这描述的是当前机制，不足以证明拟定的取消、并发通知或已提交交付竞态安全。

**共享等待对照（现状证据）。** 默认 TUIR → LLVM 下，以两个 `spawn` 出来的等待者分别普通 `await` 同一任务；该任务直接等待一个返回 `37`、在 `@defer` 中增加清理计数的子任务。`-O0` 和 `-O2` 均退出 `0`：两个等待者均先到达等待点，子任务主体和清理各执行一次，两个等待者均在清理后收到 `37`，随后第三次等待仍取得 `37`。探针显式等待两名等待者结束才销毁共享任务；不验证提前释放句柄或取消交错。两次运行都先恢复后登记者，这只是当前等待链的观察，不作为语言的唤醒顺序保证。

1. **登记与挂起。** 每次等待最多一个当前登记。等待者先持有目标任务，再按 §7 在同一调度步骤检查自身可接受的取消并处理首次启动。若未接受取消，且目标尚无可交付终态，才把登记挂到目标等待链并提交挂起；首次启动不得在登记提交前同步重入等待者。已经终止的目标走同样的交付判定，但不挂链。同步驱动也须维持这个判定顺序，不必使用协程等待链。
2. **摘链与唤醒。** 目标发布终态后可以先摘链再请求唤醒；等待者此时仍持有目标。调度队列保活的是等待任务，而不是其可能已解除的登记；一次等待至多有一个待处理的唤醒。取消和完成通知只请求重查，不构造载荷，不直接恢复用户代码，也不得把旧登记的通知用于后续等待。只有登记已从链表移除且通知路径不再引用它，才可回收或复用记录。
3. **成功提交交付。** 重查时先处理允许接受的自身取消；否则选择已经公布的子任务终态。提交交付后，等待者在释放目标引用前先取得成功值、原异常或 outcome 自己所需的所有权；不能先释放任务再从终态缓存取值。释放登记和目标引用不影响已交付的载荷。
4. **共享等待接受取消。** 若仍挂链则摘除，只终结当前等待，随后释放这次等待持有的目标引用，不读取终态载荷。若已由完成通知摘链，也走同一取消提交，不再摘一次。目标运行引用和其他等待者的引用不变。
5. **直接等待接受取消。** 将等待转换为只等子任务收尾的阶段，保留目标引用和接收者借用；若子任务尚未终止，只转发一次取消。此阶段可再次挂起，但不再竞争交付，也不因重复取消提早恢复；观察到目标终态后，释放等待引用、结束借用，再进入父任务清理。即使子任务成功或失败也不交付它的载荷。

拟定机制仍由同一调度域串行排序登记、提交挂起、发布终态、记录取消请求和提交交付；不要求每一步都是机器原子指令，也不承诺任意线程可以直接操作任务。若未来支持跨线程通知，通知方须提交持有有效引用的事件，不得直接修改等待链。

至少验证这些交错：终态先于登记（不挂起）；挂起后先取消再完成（共享目标继续完成，其他等待者不受影响）；先完成并摘链、后取消且尚未提交交付（只取消该等待）；提交交付后才取消（不撤回载荷）；最后一个外部句柄先释放（缓存由仍在进行的等待保活）；直接等待取消后子任务仍须运行清理（父任务及借用不提前退出）。各场景检查不丢唤醒、不重复入队或交付，也不在解除登记后访问已释放的记录。

## 9. 参考模型与 Tuzo 的取舍

以下是语言或库的行为参考，不表示照搬其实现、ABI、命名或全部取消语义。

| 设计 | 参考来源 | Tuzo 的取舍 |
|---|---|---|
| 签名后缀与只读接收者 | [C++ 成员函数声明](https://eel.is/c++draft/dcl.fct) 的尾置 `const`；[Swift 并发指南](https://docs.swift.org/swift-book/LanguageGuide/Concurrency.html) 的 `async throws`。 | 将 `async` 前置、`const throws` 后置，保持 C/Objective-C 风格签名与现有槽位；同选择子限定一致、协议和跨 TU 校验是 Tuzo 的规则，不采用 C++ 的 `const` 重载。 |
| 值借用、父子收尾 | [Rust Reference：异步函数](https://doc.rust-lang.org/reference/items/functions.html#async-functions) 的 future 可携带参数借用；Swift 结构化任务组及 [C++ `<execution>` 草案](https://eel.is/c++draft/exec#async.ops) 提供父作用域结束前等待子操作的先例。 | Tuzo 首版只验证直接 `await` 的窄借用，不引入 Rust 通用生命周期系统；借用必须跨过子任务清理，但不暴露句柄或隐式复制原值。 |
| 消息式 API、对象保活 | Objective-C 消息语法与 [Clang Objective-C ARC 规范](https://clang.llvm.org/docs/AutomaticReferenceCounting.html) 的强引用模型；Cocoa [Operation](https://developer.apple.com/documentation/foundation/operation) 将取消请求与结束区分。 | `outcome`、`outcomeOf:` 是 Tuzo 选择子，不是 Cocoa API。任务创建即强持有 `self`、清理后释放是 Tuzo 的所有权契约。 |
| 三态与具名观察 | C++ `<execution>` 草案的 `set_value` / `set_error` / `set_stopped`；[Swift `Task.result`](https://developer.apple.com/documentation/swift/task/result) 的具名结果入口；[Boost.Asio 协程](https://www.boost.org/doc/libs/latest/doc/html/boost_asio/overview/composition/cpp20_coroutines.html) 的 `as_tuple` / `redirect_error` 用具名适配改变错误交付。 | 保留一个 `await`，让两种消息观察原任务、不创建包装任务。Swift 的 `Result` 没有独立取消态；Tuzo 不把取消折成普通异常或空值。 |
| 访问器与分支 | [Java `Future`](https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/util/concurrent/Future.html) 的先判状态再取载荷；[C++ `expected` 访问器](https://eel.is/c++draft/expected.object.obs) 和 [Rust `match`](https://doc.rust-lang.org/book/ch06-02-match.html) 是另外两种参照。 | 不将实时状态或等待逻辑放进 `outcome`，不照搬 Java/C++ 的访问异常，也不引入 Rust 式模式语法或强制穷尽。 |
| 任务启动、脱离与清理 | C++ `<execution>` 草案区分创建与启动；[Rust / Tokio `JoinHandle`](https://docs.rs/tokio/latest/tokio/task/struct.JoinHandle.html) 丢弃句柄后已启动任务继续、且可观察完成前任务析构已结束。 | Tokio `spawn` 已安排运行，不是 Tuzo 的惰性创建；Tuzo 另规定未启动丢弃、运行时所有权、多个等待者和可重复读取的终态缓存，不照搬 Tokio 的 `abort`。 |
| 协作取消与共享等待 | Cocoa [`Operation`](https://developer.apple.com/documentation/foundation/operation) 的 `cancel()` 是请求而非强制终止；Swift [结构化并发提案](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0304-structured-concurrency.md) 的 `Task.checkCancellation()` 提供显式检查点；[Python `asyncio.shield`](https://docs.python.org/3/library/asyncio-task.html#shielding-from-cancellation) 分离等待者取消与底层任务取消。 | Tuzo 的 `[task cancel]` 发出请求；`[NPTask checkCancellation]` 不像 Swift 那样抛出 `CancellationError`。共享等待默认只取消等待者，不引入 `shield` API，也不继承 Python 的异常传播或任务保活方式。检查点位置、不丢失唤醒和提交交付的竞态规则，是 Tuzo 自己的契约。 |
| 取消后的异步清理 | Swift 结构化任务组提供等待子操作收尾的参考；C++ `<execution>` 的三路终态提供将停止与失败分开的参考。 | 清理期间继续允许已有的 `await`、锁定父任务取消终态、把逃出的清理异常单独交给诊断渠道，均是 Tuzo 自己的拟定规则，不是上述模型的行为保证。 |

## 10. 待决问题

1. 取消清理与诊断所有权的拟定契约见第 6.1–6.2 节。有宿主配置的首版接收机制与输出验收建议见第 6.2 节；无宿主配置不保证可见输出，但按 §6.2 须在调度泵正常返回空闲前消费记录并释放异常引用；平台接收端的具体实现仍待验证。实现时把以下场景列入回归：接受取消的直接等待先收完原子任务；清理中发起的新等待可挂起且不接收父任务已有取消；子任务失败可在清理内部捕获，未捕获时只报告一次并继续外层清理；诊断可在任务帧和句柄销毁后处理；子任务取消不重启清理；多个等待者始终只观察父任务的取消终态。第 10.1–10.4 节的探针是现状基线，不是取消路径测试。
2. Outcome 的逻辑表示、ARC 所有权和 C 桥接边界见第 5.2 节。公开类型和枚举项见第 5.1 节；首版 `T` 的范围见第 5.2 节。具体布局及 Tuzo 跨 TU ABI 仍留待实现设计与验收。等待登记、引用交接与交错验收见第 8.1 节；具体记录布局和队列实现不属于语言契约。Outcome 验收覆盖多次观察同一缓存、释放任务后仍可读取结果、含 ARC 载荷的复制和跨分支赋值，以及 C 桥接中的引用交接。
3. `immutable` 对象引用与 C 桥接见第 3.1 节，跨 TU 校验和迁移见第 3.2 节。验收覆盖 typedef、形参、返回类型、协议及限定擦除，拒绝从可写引用或裸 C 只读指针取得不可变保证；既有属性 `(readonly)` 和纯 C 限定不变。链接入口仍须可靠绑定所选对象、归档成员与可替换实现。

### 定稿检查点

- **已有基线。** §10.1–10.4 记录清理 `await` 和异常对照，包括主体已有异常时三个配置的运行结果或编译诊断；旧管线只作历史对照。§5.2 的对象保活和 §8.1 的多等待者探针只覆盖普通等待，不验证取消、Outcome 或提前释放任务。
- **已有设计，尚未实现。** §6.1–6.2 区分清理内捕获、异常逃出与诊断交接；§5.2 和 §8.1 分别定义载荷所有权与等待交付；§3.1–3.2 定义只读接收者契约和旧产物拒绝原则；§9 记录参考模型与 Tuzo 自定规则。现有链接探针表明，映射与装载原因不足以单独证明同名同符号归档成员的身份。
- **首版边界。** Outcome 的公开名称与载荷限制见 §5.1–5.2；Outcome 第一阶段只开放局部值；后续跨 TU 与公开只读签名实行 §3.2.1 的证据完整才放行规则；无宿主诊断的最低保证见 §6.2。证据不能唯一绑定相关实现时拒绝该边界，不将链接器探针当作校验已实现的证明。
- **中英文指南。** [English runtime guide](../language/runtime/README.md) 与[中文运行时指南](../language/runtime/README.zh.md)在独立的未实现设计小节介绍这套规则。可运行示例不依赖新设计；普通 `await` 的现状不能作为取消或 Outcome 已实现的证据。
- **实现时验证，不作指南承诺。** 具体 LLVM 布局和调用降级、归档成员证据的采集方式、诊断输出格式和接收端实现，均须保留为实现与验证事项。跨 `await` 的内层捕获、共享缓存销毁、取消交付交错和跨 TU 拒绝仍须在实现后按各节验收，不以现有普通等待探针代替。

**实现边界。** §10.4 的历史对照、§10.5 的普通等待、§3.2.1 的归档探针分别记录现有行为，不代替新规则的实现验收。后续实现不属于本次设计交付。

### 10.1 清理中 `await` 的现有行为

两个独立的最小探针分别在 `@defer` 和 `@finally` 中执行 `int value = await [self child];`，其中 `child` 是返回 `1` 的异步方法。通过的配置均观察到：任务主体走完 → 进入清理 → 执行子任务 → 清理读到返回值 `1` → 外层等待者恢复。

| 编译配置 | `@defer` | `@finally` |
|---|---|---|
| 默认 TUIR → LLVM | 编译及运行通过 | 编译及运行通过 |
| `-pipeline legacy -eh checked` | 编译及运行通过 | 编译及运行通过 |
| `-pipeline legacy -eh legacy` | 编译及运行通过 | 编译拒绝：`@try spanning an await is not supported yet` |

上表覆盖正常退出。异常退出探针改为在任务主体抛出预先创建的 `ProbeError`，并在外层等待者的 `@catch` 中比较对象身份。默认 TUIR → LLVM 和 `-pipeline legacy -eh checked` 下，两种清理均先等待子任务并读到返回值 `1`，然后外层才捕获异常，且 `caught == original` 为真。

`-pipeline legacy -eh legacy` 下两个异常退出探针均未通过编译：`@defer` 探针的源码方法已声明 `throws(ProbeError)`，但类型检查报告生成的异步状态函数缺少 `throws`；`@finally` 探针仍被 `@try spanning an await is not supported yet` 拒绝。前者是本探针观察到的诊断，不表示 legacy EH 一律不支持 `@defer` 中的 `await`。

### 10.2 清理代码直接抛出异常

本轮探针在清理中等待一个返回 `1` 的子任务，随后直接执行 `@throw cleanup;`。任务主体分别正常结束或先抛出另一个异常对象 `original`；外层 `@catch` 比较捕获对象的身份。

| 编译配置 | `@defer` 直接 `@throw` | `@finally` 在 `await` 后直接 `@throw` |
|---|---|---|
| 默认 TUIR → LLVM | 编译拒绝：`'@throw' inside an '@defer' body is not supported (M1)` | 两种主体退出方式都先完成 `await`，外层只捕获清理异常（`original=0 cleanup=1`） |
| `-pipeline legacy -eh checked` | 同样拒绝 | 同上 |
| `-pipeline legacy -eh legacy` | 同样拒绝 | 编译拒绝：`@try spanning an await is not supported yet` |

在通过的配置中，`@finally` 的异常会取代主体原有的异常，成为外层可捕获的异常。这只验证了直接写 `@throw` 的情况，也不说明各配置采用相同的挂起机制。兼容性底线仍是不能通过全局禁止清理中的 `await` 来实现取消；普通异常退出的结果不改变草案中已接受的取消不能被清理异常替换的规则。

### 10.3 `@defer` 调用可抛函数

探针令 `@defer` 调用声明为 `throws(ProbeError *)` 的普通函数，分别测试函数正常返回和抛出预先创建的异常对象。正常返回时清理后续语句执行，外层调用正常返回。函数抛出时，三种配置的外层 `@catch` 均捕获到原异常对象（`caught-original=1`）；但清理中调用之后的语句在默认 TUIR → LLVM 与 checked EH 下继续执行，在 legacy EH 下不执行，直接传播至外层处理。

| 编译配置 | 探针结果 |
|---|---|
| 默认 TUIR → LLVM | 编译及运行通过；被调函数抛出后仍执行 `cleanup-after`，外层捕获原异常 |
| `-pipeline legacy -eh checked` | 同上 |
| `-pipeline legacy -eh legacy` | 编译及运行通过；被调函数抛出后跳过 `cleanup-after`，外层捕获原异常 |

这说明 `@defer` 不允许清理体直接写 `@throw`，但可以调用可抛函数；异常在不同后端下对清理体剩余语句的控制流行为不同。本探针覆盖主体正常结束、清理调用抛出，不覆盖主体已有异常、等待失败子任务或取消路径。

### 10.4 `@defer` 等待失败的子任务

探针在主体正常结束后执行 `@defer`，其中 `await` 的子任务成功时返回 `7`，失败时抛出预先创建的异常对象。对照组只把相同的 `await` 移出 `@defer`，放进普通块。

| 编译配置 | `@defer` 内 `await` | 普通块内 `await` |
|---|---|---|
| 默认 TUIR → LLVM | 成功时打印 `cleanup-after=7`；失败时仍执行后续语句，打印 `cleanup-after=0`，外层正常返回，未进入 `@catch` | 成功时同左；失败时跳过后续语句，外层捕获原异常（`caught-original=1`） |
| `-pipeline legacy -eh checked` | 同上 | 同上 |
| `-pipeline legacy -eh legacy` | 编译拒绝：生成的子任务状态函数缺少 `throws`，尽管源码方法已有声明 | 同样拒绝，未取得运行时结果 |

主体正常结束时，可运行的两种配置都未把 `@defer` 内失败的 `await` 传播给外层，与第 10.3 节中普通可抛调用的结果不同。

补充对照：主体固定抛出异常，子任务可返回 `7` 或抛出另一个异常对象。默认 TUIR → LLVM 与 `-pipeline legacy -eh checked` 的结果一致：子任务成功时，清理打印 `cleanup-after=7`，外层捕获主体异常（`caught-body=1 caught-child=0`）；子任务失败时，清理仍继续并打印 `cleanup-after=0`，外层改为捕获子任务异常（`caught-body=0 caught-child=1`）。`-pipeline legacy -eh legacy` 在两个源码方法都声明了 `throws` 的情况下，仍报告两个生成的异步状态函数缺少 `throws`，未取得运行时结果。

**复跑说明。** 临时探针为 `/tmp/tuzo_probe_defer_dual_failure.tuzo`，未纳入仓库。重建时用两个不同的 `ProbeError` 实例：主体固定 `@throw body`，`@defer` 中直接等待子方法；子方法按参数返回 `7` 或 `@throw child`。外层 `@catch` 按对象身份分别比较 `body` 和 `child`，并打印清理中等待之后的值。两个对象方法都声明 `async throws(ProbeError *)`。在仓库根目录以该探针路径作为 `<probe>`，已复跑：

```sh
LC_ALL=C target/debug/tuzoc run <probe>
LC_ALL=C target/debug/tuzoc -pipeline legacy run -eh checked <probe>
LC_ALL=C target/debug/tuzoc -pipeline legacy run -eh legacy <probe>
```

其中 `<probe>` 是占位符，执行时换成实际文件路径。三次退出码依次为 `0`、`0`、`1`；前两次复现上文的身份比较与清理输出，第三次在运行前拒绝两个生成的状态函数。旧管线命令仅用于复核历史基线。

清理内层捕获对照（仅 TUIR → LLVM）：在 `@defer` 中用 `@try/@catch` 包住 `await`，分别令主体和子任务正常返回或抛出不同异常对象。默认 checked EH 下，`-O0` 和 `-O2` 均在编译期退出 `1`，报告 `@try spanning an await is not supported yet`，四种组合均未运行。诊断提到 `jmp_buf`，但诊断文字本身不证明本次编译选择了 legacy EH，也不解释限制的具体来源。第 6.1 节拟允许清理内部捕获子任务失败；实现和验收该规则前，须先支持这个跨等待的清理内层捕获形态，不能把它记成现有能力。

以上是当前实现的观察，不是语言契约。不能把失败 `await` 是否传播异常写成取决于主体是否已抛出异常的规则；探针也未覆盖取消路径。

### 10.5 普通 `await` 的跨 TU 对象交接

macOS arm64，默认 TUIR → LLVM，使用 `-native-link` 链接可执行文件。生产者与消费者导入同一个 `.htu`，其中声明 `async NPObject cross_make(void);` 和 `int cross_destroyed(void);`（按当前语法记录）。生产者返回一个私有类实例，并在其 `dealloc` 中递增计数。消费者在内层自动释放池中直接等待，把结果存到外层强引用；内层池排空后用 `isKindOfClass:` 检查对象，离开外层作用域后要求析构计数恰好为 1。

| 生产者 | 消费者 | 编译、链接及运行 |
|---|---|---|
| `-O0` | `-O0` | 通过；一次驱动调用传入两个源码 TU |
| `-O2` | `-O2` | 通过；一次驱动调用传入两个源码 TU |
| `-O0` | `-O2` | 通过；先单独编译生产者 `.o` |
| `-O2` | `-O0` | 通过；先单独编译生产者 `.o` |

**混合优化复跑。** `producer.tuzo`、`consumer.tuzo` 和 `async_cross.htu` 代表重建后的三个探针文件。交换两个优化级别再执行一次；`-native-link` 用于生成可执行文件，不用于 `-c`。

```sh
LC_ALL=C target/debug/tuzoc -O0 -c producer.tuzo -o producer.o &&
LC_ALL=C target/debug/tuzoc -O2 -native-link consumer.tuzo producer.o -o cross-await &&
./cross-await
```

这验证了当前工具链中普通直接等待的跨 TU ARC 交接。不证明 Outcome 按值 ABI、失败载荷或取消终态的跨 TU 交付，也不证明混用工具链版本或托管链接的契约校验可用。

暂不设计结果轮询、超时、取消屏蔽或可恢复的 `@catch(cancelled)`。不要把本稿中标为未实现的示例当作已支持能力。
