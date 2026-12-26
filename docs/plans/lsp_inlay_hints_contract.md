# LSP 内嵌提示契约

状态为已确定并已实现的契约。实现和回归测试以本文为准。

## 1. 配置与默认值

以下为逻辑配置键。编辑器配置和服务器配置应映射到同一套规则，服务器负责分类与筛选。

| 逻辑配置键 | 可选值 | 默认值 | 控制范围 |
| --- | --- | --- | --- |
| `enabled` | `true / false` | `true` | 内嵌提示总开关 |
| `parameterNames` | `none / literals / all` | `literals` | 普通函数调用实参前的参数名 |
| `inferredTypes` | `true / false` | `true` | 省略显式类型的声明处的推断类型，包括已有 `auto` 指针星号提示 |
| `variableTypes` | `true / false` | `false` | 普通变量使用处的类型 |
| `memberTypes` | `true / false` | `false` | 成员访问表达式末尾的类型 |
| `postfixTypes` | `true / false` | `false` | 后缀增减表达式末尾的类型 |
| `designators` | `true / false` | `false` | 位置初始化器的字段名或数组索引 |
| `blockEnd` | `true / false` | `true` | `@end`、`@endns` 后的名称标签 |

`enabled = false` 时所有类别均不显示。现有 `-fno-inlay-hints` 与编辑器总开关保持这一语义。各类别相互独立，`parameterNames = all` 不会打开类型或块结束提示。

VS Code 设置通过 LSP 请求传递；项目也可在源码目录或其父目录放置 `tuzo.inlay.json`，例如：

```json
{
  "parameterNames": "literals",
  "inferredTypes": true,
  "variableTypes": false,
  "memberTypes": false,
  "postfixTypes": false,
  "designators": false,
  "blockEnd": true
}
```

服务器从文档所在目录向上查找，最近的有效 JSON 文件优先，并在 workspace root 停止。文件中的字段逐项覆盖 LSP 请求选项，未写字段保留请求选项或默认值；`enabled: false` 仍是不可由类别设置覆盖的总关闭。

保留现有提示生成能力，以颗粒度开关控制。不得通过删除原有生成逻辑实现默认收敛。关闭内嵌提示不得影响 hover、定义跳转、补全、签名帮助、语义着色或符号索引。

## 2. 示例记法

下文 `«…»` 表示编辑器叠加的内嵌提示，尖括号及其中的文字均不写入源文件。

用于参数提示示例的函数签名为 `int adjust(int count, int delta, bool enabled, const char *label)`。示例中的 `n`、`delta`、`enabled`、`label`、`obj` 等名称均假定已声明。

## 3. 函数参数名三档

| 实参形态 | 原始调用 | `none` | `literals` | `all` |
| --- | --- | --- | --- | --- |
| 整数字面量 | `take(3)` | `take(3)` | `take(«count:» 3)` | `take(«count:» 3)` |
| 浮点字面量 | `scale(0.5)` | `scale(0.5)` | `scale(«factor:» 0.5)` | `scale(«factor:» 0.5)` |
| 带正负号的数字字面量 | `move(-2)` | `move(-2)` | `move(«delta:» -2)` | `move(«delta:» -2)` |
| 字符字面量 | `put('x')` | `put('x')` | `put(«character:» 'x')` | `put(«character:» 'x')` |
| 字符串字面量 | `open("data")` | `open("data")` | `open(«path:» "data")` | `open(«path:» "data")` |
| 对象字符串字面量 | `warn(@"bad")` | `warn(@"bad")` | `warn(«message:» @"bad")` | `warn(«message:» @"bad")` |
| 布尔字面量 | `enable(true)` | `enable(true)` | `enable(«enabled:» true)` | `enable(«enabled:» true)` |
| 普通变量 | `take(n)` | `take(n)` | `take(n)` | `take(«count:» n)` |
| 同名变量 | `take(count)` | `take(count)` | `take(count)` | `take(«count:» count)` |
| 成员访问 | `take(obj.count)` | `take(obj.count)` | `take(obj.count)` | `take(«count:» obj.count)` |
| 计算表达式 | `take(n + 1)` | `take(n + 1)` | `take(n + 1)` | `take(«count:» n + 1)` |
| 嵌套函数调用 | `take(next())` | `take(next())` | `take(next())` | `take(«count:» next())` |
| 强制转换 | `take((int)n)` | `take((int)n)` | `take((int)n)` | `take(«count:» (int)n)` |
| 消息发送实参 | `[obj setValue:n]` | `[obj setValue:n]` | `[obj setValue:n]` | `[obj setValue:n]` |

表中普通函数分别假定具有示例展示的形参名。`all` 的第一版不附加同名变量或函数名相似度等启发式抑制，以保证三档语义可预测。

`literals` 的分类规则如下。

- 包含整数、浮点、字符、普通字符串、对象字符串和布尔字面量。
- 括号不改变分类，例如 `take((3))` 显示 `count:`。
- 对数字字面量直接应用一元 `+` 或 `-` 仍属于字面量。
- 变量、枚举常量、成员访问、运算表达式、调用和强制转换不属于字面量。例如 `(int)3` 不属于本模式的字面量。
- `nil`、`NULL` 和其他宏或具名常量不作为本版额外识别的字面量。分类依据源代码实际书写的表达式，不能因为宏展开为 `0` 就把具名常量算成字面量。

参数标签位于整个实参之前。对象字符串的标签必须位于 `@` 之前，带符号数字的标签位于符号之前。嵌套调用按各自实参独立判断。

仅在可解析到可靠签名和可用形参名时显示。保留现有标准 C 函数参数名表作为已知命名来源。无可靠名称时省略，不能用类型代替参数名。变参尾部没有对应形参名时不显示标签。

消息发送的 selector 已经表达参数角色，三个模式均不额外添加消息参数名。

### 同一段调用的三档显示

原始代码为 `adjust(n + 1, n, true, "fast")`。

| 模式 | 编辑器显示 |
| --- | --- |
| `none` | `adjust(n + 1, n, true, "fast")` |
| `literals` | `adjust(n + 1, n, «enabled:» true, «label:» "fast")` |
| `all` | `adjust(«count:» n + 1, «delta:» n, «enabled:» true, «label:» "fast")` |

## 4. 类型、初始化器与块结束提示

下表分别展示关闭和开启对应类别的效果。开启一个类别不会开启其他类别。

| 位置 | 对应类别 | 关闭时 | 开启时 | 默认 |
| --- | --- | --- | --- | --- |
| 推断类型声明 | `inferredTypes` | `auto n = compute();` | `auto n« -> int» = compute();` | 开 |
| 已写明类型的声明 | 无 | `int n = 3;` | `int n = 3;` | 无提示 |
| 已有 auto 指针星号 | `inferredTypes` | `auto p = pointer();` | `auto «*»p = pointer();` | 开 |
| 普通变量使用 | `variableTypes` | `return n;` | `return n« -> int»;` | 关 |
| 赋值两侧变量 | `variableTypes` | `x = y;` | `x« -> int» = y« -> int»;` | 关 |
| if 条件变量 | `variableTypes` | `if (ready) work();` | `if (ready« -> bool») work();` | 关 |
| if 代码块中的变量 | `variableTypes` | `if (ready) { x = y; }` | `if (ready« -> bool») { x« -> int» = y« -> int»; }` | 关 |
| 普通函数的变量实参类型 | `variableTypes` | `take(n);` | `take(n« -> int»);` | 关 |
| 消息发送的变量实参类型 | `variableTypes` | `[obj setValue:n];` | `[obj« -> Thing» setValue:n« -> int»];` | 关 |
| 成员访问末尾 | `memberTypes` | `return point.x;` | `return point.x« -> int»;` | 关 |
| 后缀增减末尾 | `postfixTypes` | `num++;` | `num++« -> int»;` | 关 |
| 结构位置初始化 | `designators` | `Point p = {1, 2};` | `Point p = {«.x=»1, «.y=»2};` | 关 |
| 数组位置初始化 | `designators` | `int a[] = {1, 2};` | `int a[] = {«[0]=»1, «[1]=»2};` | 关 |
| 类声明或实现结束 | `blockEnd` | `@end` | `@end «Thing»` | 开 |
| 命名空间结束 | `blockEnd` | `@endns` | `@endns «Game»` | 开 |

推断类型示例规定目标呈现语义，实现时须覆盖源码使用 `auto`、`__auto_type` 等受支持推断声明的情况，不能只依赖已经被前端替换的类型标记。指针星号沿用现有语义，同一声明避免生成重复或冲突的类型文本。

`variableTypes` 为普通使用位置的统一开关，覆盖赋值、条件、普通函数实参、消息接收者和消息实参等位置。第一版不增加逐个语法位置的额外开关。

已有紧凑位置抑制规则继续生效。数组下标内部不插入提示，循环头部不插入类型提示，成员链中间不插入类型提示，运算符和操作数之间不插入提示。`all` 表示参数形态全覆盖，仍受这些位置规则约束。已经显式书写初始化 designator 的元素不重复提示。

## 5. 验收要求

- 默认配置下，普通变量使用、赋值、条件、消息实参、成员访问及 `num++` 后均无类型提示。
- 默认配置下保留推断声明的提示和普通函数字面量实参的参数名提示。
- 覆盖参数名三档切换、各类别独立开关和总开关，验证关闭后再次开启能恢复对应能力。
- 覆盖有名字与无名字的形参、变参尾部、嵌套调用、带符号字面量、括号、具名常量和宏。
- 覆盖 UTF-16 坐标、对象字符串 `@` 的锚点、循环头部与下标等已有位置抑制规则。
- 沿用编译器分析结果及共享 SourceSpan/SourceMap。不得为提示另起解析或类型推断流程。
- 验证 hover、补全、签名帮助与定义跳转仍能使用被关闭提示对应的索引信息。

## 6. 属性编辑器行为

LSP 对完整限定名 `[[tuzo::arc_cleanup]]` 提供 hover 说明和 completion。Completion 只在 Tuzo 模式提供该属性；hover 说明属性位置、无参数要求、清理时机、继承规则，以及 TUIR LLVM 与 ARC 的构建要求。对其他名称空间或未限定的 `arc_cleanup` 不提供这项专属帮助。该功能复用当前文档的前端分析结果，不改变内嵌提示开关。

## 7. 参考

- [VS Code TypeScript inlay hints](https://code.visualstudio.com/docs/typescript/typescript-editing#_inlay-hints)
- [clangd InlayHints configuration](https://clangd.llvm.org/config#inlayhints)
- [rust-analyzer configuration](https://rust-analyzer.github.io/book/configuration.html)
