# Tuzo Async Semantics v1（冻结稿）

> 2026-10-14 定稿。决策来源：`Claude、GPT建议.txt` 两轮评审 + 实现接地核查。
> 本文件是 async 后续所有改动的**规则依据**：先冻结语义，再改编译器。
> 与本文件冲突的旧决策（见 §3 反转记录）以本文件为准。

## 1. 三个必须永远有明确答案的问题

1. 调用一个 async 方法时，到底发生什么？
2. 什么时候开始执行，什么时候让出控制权？
3. 任务失败、取消或被丢弃时，运行时究竟承诺什么？

语法、降级、调度器都服从这三问，不得各自长出规则。

## 2. 六条冻结规则（Swift 模型）

1. **`async` 是签名的一部分，语义是"允许挂起"（capability），不是"必须挂起"。**
   async 方法体没有 `await` 完全合法（缓存命中、协议实现碰巧同步都是正常形态），
   不警告。反向检查保持硬错误：非 async 上下文里出现 `await` → error（§5.3-1）。
2. **调用 async 方法只有一种形态：`await [f x]`。** 不带 `await` 的 async 调用
   是编译错误，不再悄悄创建任务句柄。语句位自动驱动、同步调用方的自动
   blocking wrapper 全部废除。
3. **同步 → 异步只有一座显式的桥：`+[NPTask blockOn:<async 块>]`**，用在程序
   边缘（main）。同步方法里调 async 方法 → 硬错误并指向 blockOn。
4. **并发是显式的：`+[NPTask spawn:<async 块>]` 是任务句柄（`NPTask<T> *`）
   唯一的诞生地。** await 一个句柄得到 T；同一句柄可重复 await（结果缓存，
   与现状一致）。
5. **消息发送内的 `await` 必须加小括号**（2026-10-13 禁令延续）：
   实参 `[a m:(await [b n])]`、接收者 `[(await [b n]) m]`。选择子位
   （`[task await]`）、C 标识符 `await`、cast/分组括号不受影响。
6. **错误：签名 `throws`（裸拼写，B′ 定案延续）+ `@try/@catch` 包住 `await`。**
   失败的 await 置 flag 由 EH call-site guard 传播；单纯挂起不触发 `@finally`。
   `await` 一个非 async 表达式 → **warning**（不阻断）。未来可加
   `-Wunhandled-throws`（第二阶段）。

**签名拼写**：函数用 `async T f(...)`，方法用 `- async (T)f` 或 `+ async (T)f`，有 `final` 时写在 `async` 前。声明和定义都不接受尾置 `async`；方法的接收者 `const` 和函数/方法的 `throws` 仍在签名末尾。

**语法锚点（2026-10-15 定案，勿被历史评审稿带偏）**：async 块字面量是
`async ^ …` —— `async` 修饰符在 `^` **之前**，块内布局与普通块完全一致
（返回类型在 `^` **之后**，可省略走推导）：`async ^{ … }`、
`async ^int (int x) { … }`、`async ^(int x) { … }`（返回推导）。
显式标注返回类型时，示例统一写 `async ^int`，`^` 与类型之间不留空格；
`async ^ int` 仍然合法，语义相同。
`async` 仍是软关键字（标识符用法不受影响）；Tuzo 扩展语法豁免：
`async` 后随 `^` 恒为 async 块起点，无 XOR 回退——变量名 `async` 与
`^` 运算组合不受支持。用户 typedef 名叫 `async` 时，`^async(int v)`
仍是普通块（返回类型为该 typedef），与 async 块永不共享语法槽。

**反转记录（本文件第 2 次）**：2026-10-13 定案 `async int ^{…}`（返回类型
夹在 `async` 与 `^` 之间）；2026-10-15 曾改为 `^async`（修饰符在 `^` 后），
同日因与"async 作块返回类型"争用同一语法槽而撤销；**终局 `async ^`**——
修饰符在块结构之外，`^` 后仍是纯块声明符，不发明第二套推导机制。

spawn/blockOn 的块实参写法（spawn 语法属阶段3，此处仅示块拼法）：

```objc
NPTask<int> *t = [NPTask spawn:async ^int (void) {
    return await [f compute:1];
}];
return [NPTask blockOn:async ^void {
    await [Demo run];
}];
```

**省略返回类型的推导规则（§8-① 已落地）**：
A. 无带值 `return` → `void`；B. 有带值 `return` → 按其结果类型推导
（声明方法/函数结果、cast、字符串/整型字面量、`await` 解包后的业务类型
均可分类）；C. 多个带值 `return` 类型不兼容（对象与标量混回）→ **硬错误**
——推导绝不"挑一个"；静态不可分类（如纯算术表达式）→ 警告 + 标量兜底
（`-Werror` 升级）。块**参数**类型必须显式（沿用 ObjC 块规则，不推导）。
调用点纪律：`async ^{…}(args)` IIFE 产生任务句柄，必须
`await (async ^{…})(args)`；blockOn/IIFE 块体内嵌套的 async 块在降级期
递归成 thunk（内层 await 真正挂起）。

### 2.1 `async main`（入口特例）

规则 3 的 blockOn 桥是普通同步代码进入异步世界的通道；`main` 本身也可以直接声明为 async，编译器负责入口驱动，不需要用户写 blockOn：

- **签名**：`async int main(void)` 或 hosted 的 `async int main(int argc, char **argv)`（`char *argv[]` 等价）。返回类型必须 `int`；参数必须具名且只有这两种形状，变参与 `throws` 拒绝。
- **入口仍是同步 C ABI**：生成代码保留 `int main(void)` / `int main(int argc, char **argv)`；根任务由宿主调度器驱动到完成后，其 `int` 结果直接作为进程退出码（desugar 把生成驱动的尾部 `return __tuzo_task;` 改写为 `tuzo_task_await_consume`）。没有第二套启动协议。
- **argc/argv**：启动前按值写入根任务帧；任务体内形参是普通局部值。宿主的 argv 存储活到进程结束，无需深拷贝。
- **已验证路径**：TUIR LLVM（`-O0`/`-O2`）验证 await 链、`argc`、`argv` 内容、`argv[argc] == NULL`、退出码；legacy 生成 C 路径同样支持；同步 `main` 行为不变。
- **freestanding**：`async main` 明确拒绝——裸机泵归用户，保留"同步 `main` 显式驱动任务"的契约。
- **重复入口**：前端在任何状态函数合成前报两条源位置诊断（后一个 duplicate、前一个 previous），不再泄漏 `tuzo_async_state___function_main` 级别的合成符号冲突；跨 TU 重复仍由链接器拒绝。

## 3. 反转记录（供未来会话查证，勿拿旧决策当依据）

| 旧决策（2026-10-13 前） | v1 处置 |
|---|---|
| 裸 async 调用 = 创建任务句柄（C# Task 模型） | **废除**（规则 2） |
| 语句位裸调用 = async 入口、就地驱动 | **废除**（规则 2） |
| 同步调 async void 自动生成 blocking wrapper | **废除**（规则 3；full_syntax 5.7 的入口形态随之退役） |
| 惰性启动（冷启动）作为模型卖点 | **蒸发**：纯 await 模型下启动时机仅 spawn 一处可观察，不再是文档负担 |
| async 体内无 await → 硬错误 | **废除**（规则 1） |
| NPTask 入对象体系（hosted=ARC 对象） | **保留** |
| B′：裸 `throws` 统一注解、runtime failed 通道 | **保留** |
| M2 状态机降级（frame/state/驱动） | **保留**，await 的 async 调用作为子协程链接进去 |
| "C# 语义（除显式 task）"的自我描述 | **修正**：启动时机、签名进 async、async void 均与 C# 不同，文档按 Swift/Kotlin 系描述 |

## 4. 前置缺口（主切换会话开工前必须解决，按挡路程度排序）

1. ~~**async 帧内 `self->ivar` 访问编译不过**~~ **已修（阶段2 会话）**：类名穿进
   `desugar_method_m2`（AsyncCtx 挂 `self_cls`），`self` 重写为
   `((struct Cls *)__tuzo_task->self_obj)` Cast 包裹，块 thunk 路径同样穿透。
2. ~~**`parent` 字段被调度队列复用**（`sched_enqueue` 当链表 next）~~ **已修**：
   就绪队列改用独立 `qnext`，`parent` 只表示 await 关系。
3. ~~**await 一次泄漏 task+frame ~80B**（所有权未决）~~ **已修**：新鲜句柄的 await
   走 `tuzo_task_await_consume`（join + free）；持有句柄保留非消费 await，由持有者
   `tuzo_task_dispose` 释放。
4. legacy 后端下 `throws` 注解不随降级传入 `tuzo_async_state_*`（checker 误报
   escapes）——诊断措辞问题；`@try` 跨 await 仅 checked 支持（jmp_buf 语义），
   该报错本身正确，保留。
5. `typedef async void (^ClickHandler)(int);` 的 typedef 位拼法未验证——spawn
   会话验证；本文件不承诺。
6. 用户变量/typedef 叫 `await` 时与降级/EH 包裹的外围缺口（非语法问题，低优）。

## 5. 分阶段路线（GPT 顺序 + 前置）

- **阶段 0（速赢，本次）**：规则 1 落地（无 await 合法）+ 规则 6 的
  await-on-sync warning + 软关键字矩阵 golden（49）。✅ 完成。
- **阶段 1（spec 即本文件）**：冻结规则，先写反例不动调度器。✅ 本文件。
- **阶段 2（最小闭环主切换）**：先修前置 1；然后"async 调用必须 await +
  删语句位驱动与自动 wrapper + blockOn 入口"；golden 34/37/47 与
  full_syntax 5.7/§5.10 重定基线；M2 状态机保留。✅ 完成（含前置 1 修复、
  golden 48 基线、负例 `tests/negative/async_call_must_await.tuzo`）。
- **阶段 3（显式并发）**：✅ 前置 2/3 已拆，所有权/丢弃规则已冻结（2026-11-14）：
  - `+[NPTask spawn:<async block>]` 只接受 `async ^` 块；plain 块是 rule 4 硬错误。
  - spawn 立即把任务置 READY 并入队；**真正执行**发生在下一次调度泵
    （`await` / `blockOn` / 显式 `tuzo_sched_run`），不会抢占当前位置。创建者任务记为
    `parent`（仅身份；取消传播另立 spec）。
  - **句柄归持有者**：持有句柄的 `await` 非消费、可重复（结果缓存），最后用
    `tuzo_task_dispose` 释放；直接 `await [NPTask spawn:…]` 是新鲜句柄，join + consume。
  - **未 await 的 spawn**：失败留在任务里，无人观察；作用域退出**不**隐式 join 或
    dispose（v1 是非结构化任务模型，等同 Swift `Task {}`）。失败的唯一浮出点是
    `await`（`@try` 可捕获）。
  - cancel / whenAll / 任务组不在本阶段——父任务关系与取消传播另立 spec。
  - **真正挂起（M3，2026-11-14）**：hosted + checked EH 构建中每个任务拥有自己的
    `ucontext` 栈（256 KiB，8 槽复用池），`await` 通过 `swapcontext` 挂起整条 C
    调用链，恢复点就是 `await` 表达式本身；局部变量留在协程栈上，不需要提升进帧。
    调度器在 `tuzo_task_resume` 保存 `sched_home`，任务切回后继续就绪队列。每个任务
    独立保存/恢复 `__tuzo_eh_flag`、`__tuzo_eh_val` 与 autorelease pool 栈顶；
    等待关系用 waiter 链表，任务完成时唤醒等待者；无就绪任务且被等待任务自身也在
    等待时直接 `fatal: async deadlock` 终止，不静默空转。失败语义不变：子任务失败由
    `tuzo_task_await` 置 EH flag，在等待着继续执行时浮出。
    **回退矩阵**：`-eh legacy` 下 `longjmp` 不能跨协程栈，`tuzoc` 传
    `-D__TUZO_ASYNC_M2` 并强制从源码编译 `runtime.c`（预编译 `libtuzo.a` 总是带栈式
    调度器，不能用于 legacy）；freestanding / 非 POSIX 平台同样走 M2 同步驱动。
    测试钉子：`tests/golden/61_async_spawn/` 与 ownership 测试在两种模式下输出一致。
- **阶段 4（EH/组合）**：`@try` 跨 await 的挂起恢复正确性独立测试目标；
  `-Wunhandled-throws`；后端能力边界对诊断精确化。

## 6. 测试钉子计划

- golden 49：软关键字矩阵（`async/await/throws/when/in/nullable/nonnull`
  ×变量名/字段名/方法名 + 关键字位仍生效 + 消歧优先级表进 README）。
- golden 48 增补：无 await 的 async 方法正例；await-on-sync 的 warning 断言。
- 阶段 2 时：golden 34/37/47 基线重写；负例"async 调用不带 await"。
- 阶段 3 时：`@catch` 内 await（重试循环形态）作为独立编译器测试目标。
  已落：`tests/golden/61_async_spawn/`（持有句柄重复 await、新鲜句柄 consume、
  失败在 await 浮出、`tuzo_task_live_count` 零泄漏、plain 块负例）。
