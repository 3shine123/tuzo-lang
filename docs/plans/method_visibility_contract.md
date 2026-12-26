# Tuzo 对象成员访问控制契约

状态：对象方法支持 `@private`、`@protected`、`@public`、`@internal` 和 `@package`；对象 ivar 支持本文规定的 `@internal` 检查。

本契约只增加编译期访问控制，不改变当前 Tuzo 的静态 vtable、owner TU、`.htu`/`.tuzo` 或跨 TU ABI 规则。

## 1. 适用范围

本契约适用于对象类的实例方法（`-`）和类方法（`+`）：

- `@interface` 中的对象方法声明；
- 与声明匹配的 `@implementation` 方法定义；
- 只存在于一个 `.tuzo` 中、没有共享声明的方法。

以下内容不由本契约改变：

- ivar 的 `@public`、`@protected`、`@private`、`@package` 语义；
- C 函数、全局变量和普通 struct 字段；
- 值语义 struct 方法；它们没有对象 vtable，后续另行设计；
- `@protocol` 方法；协议方法在本版始终是协议公开契约，不接受方法访问标签；
- 运行时反射、selector 字符串和生成 C 符号的可见性。

访问控制是**编译期规则**，不是运行时检查或安全边界。

## 2. 两条相互独立的轴

方法的访问权限与方法是否进入跨 TU ABI 必须分开处理：

```text
@private / @protected / @public / @internal / @package
    = 当前调用点是否有权使用该方法

共享 .htu 或显式导出的模块接口中是否有声明
    = 其他 TU 是否知道该方法的签名，以及是否拥有公共 vtable 槽位
```

访问标签不得改变 vtable 槽位、函数链接名、metadata、`__sig` 或 `__layout_sig`。

### 2.1 `.htu` 声明

`.htu` 中声明的方法属于共享方法表面。无论访问级别如何，它们都进入公共 vtable segment：

```tuzo
@interface Widget : NPObject
@private
- (void)rebuildCache;

@protected
- (void)resetState;

@public
- (void)draw;
@end
```

其他 TU 可以从 `.htu` 看到这三个签名和稳定槽位，但只有满足访问权限的调用点可以发消息。

因此：

- `@private` 不会把方法从 `.htu` 或公共 vtable 中删除；
- `@protected` 不会变成只在 owner TU 存在的私有槽；
- `@public` 不需要额外生成一套普通 C 函数调用 ABI。

### 2.2 只存在于 `.tuzo` 的方法

只在 owner `.tuzo` 中声明或定义、没有共享 `.htu` 声明的方法继续遵守现有规则：

- 方法进入该 TU 的 private vtable tail；
- 其他 TU 没有可靠的签名和槽位，不能跨 TU 静态派发；
- `@public` 只能表示“在当前 TU 内不受访问限制”，不能把方法导出到其他 TU；
- 未标注的方法保持现有的 TU-local 行为：owner TU 中可用，跨 TU 不可用；
- `@private` 或 `@protected` 仍可进一步限制 owner TU 内的调用点。

如果需要“类内可用、类外不可用、同时不进入跨 TU ABI”，可以在 owner `.tuzo` 的类声明区域声明 `@private` 方法，再在 `@implementation` 中定义它。

## 3. 语法

访问标签出现在方法区时，作用于其后的方法声明，直到下一个访问标签或当前 `@interface` / `@implementation` 结束：

```tuzo
@interface Widget : NPObject
@private
- (void)rebuildCache;

@protected
- (void)resetState;

@public
- (void)draw;
@end
```

方法定义可以匹配声明，不需要重复访问标签：

```tuzo
@implementation Widget
- (void)rebuildCache {
    // only Widget implementations may call this method
}
@end
```

如果访问标签直接出现在 `@interface` 的 ivar 区域，继续采用现有 ivar 语义，不解释为方法访问标签。上下文决定同一关键字属于 ivar 控制还是方法控制。

实现文件中的新方法也可以在方法区显式标记：

```tuzo
@implementation Widget
@private
- (void)rebuildCache {
}
@end
```

同一个方法在声明和定义处重复标记时，两个标签必须一致；不一致是编译期错误。实现匹配已有声明时，声明处的访问级别是权威来源。

方法区默认级别如下：

- 没有访问标签且没有匹配的既有方法声明时，访问级别为 `@public`，保持现有源码兼容；
- 只存在于 owner `.tuzo` 的方法仍然是 TU-local；这是声明可见范围，不是访问级别，也不等同于 `@private` 或 `@internal`；
- `@internal` 可用于对象 ivar 区和方法区，两段各自维护当前标签；值语义 struct 和协议不接受此标签。
- `@package` 可用于对象实例方法和类方法；作为 ivar 标签时继续沿用既有规则。

## 4. 调用权限

设方法声明于类 `Base`，调用点所属的类为 `Caller`：

| 方法级别 | `Base` 自身的实例/类方法 | `Base` 的 subclass 方法 | 无关类方法 | 自由函数 / 全局代码 |
| --- | --- | --- | --- | --- |
| `@private` | 允许 | 拒绝 | 拒绝 | 拒绝 |
| `@protected` | 允许 | 允许 | 拒绝 | 拒绝 |
| `@public` | 允许 | 允许 | 允许 | 允许 |

规则适用于：

- `self`、显式对象接收者和 `super` 发送；
- 实例方法和类方法；
- 调用点位于同一 TU 或其他 TU 的情况。

`@private` 的范围按名义类判断。同一类的 `@implementation` 和该类 category 视为该类方法；仅仅因为代码与 owner `.tuzo` 位于同一 TU，不会自动获得 `@private` 或 `@protected` 权限。

第一版不引入 C++ 风格的 receiver-expression 特殊限制：`@protected` 只检查调用点所属类是否为声明类或其 subclass，不再额外区分接收者表达式的静态路径。

### 4.1 模块与包边界

`@internal` 使用同一次分析中的定义单元 `UnitId`。解析到的成员声明与调用点必须属于同一单元。同模块的普通函数和无关类可以访问，其他模块中的子类和 category 按其实际定义单元判断。未命名主源文件拥有独立的单元，两个未命名文件各有自己的访问域。

`@import` 提供目标单元的导出声明，并保留声明的原始归属。`#import` 只做文本内联。内联文本上的 `@internal` 声明应在标签处诊断，内联文本中的调用点没有主源文件的模块权限。实现匹配已有方法声明时，权限取声明的归属。继承的 ivar 取原始字段声明的归属。

| 调用点（假定声明可见） | `@internal` ivar 和方法 | `@package` 方法 |
| --- | --- | --- |
| 同一定义单元，双方有显式包身份 | 允许 | 允许 |
| 同一定义单元，未声明包身份 | 允许 | 声明报错 |
| 不同单元，显式包名完全一致 | 拒绝 | 允许 |
| 不同单元，包名不同或缺失 | 拒绝 | 拒绝 |

对 `@internal` ivar 的读取、写入、取地址均检查，包括隐式 `self`、显式对象接收者和继承字段。控制发生在解析字段后，字段布局和偏移仍遵守对象布局规则。对 `@internal` 方法，实例和类消息使用相同规则。如果接收者类型被擦除（如 `id`），且可见的同名实例方法中存在调用点无权使用的 `@internal` 或 `@package` 声明，需改用静态类型明确的接收者。LSP 按前端解析出的成员及调用点归属筛选候选。

## 5. 默认级别与跨 TU 组合

以下组合是契约中的明确结果：

| 方法位置 | 标签 | 同一 TU 内 | 其他 TU | ABI 行为 |
| --- | --- | --- | --- | --- |
| 共享 `.htu` | 无标签 | 允许 | 允许 | 公共 vtable segment |
| 共享 `.htu` | `@public` | 允许 | 允许 | 公共 vtable segment |
| 共享 `.htu` | `@protected` | 类自身和 subclass 允许 | 只有类自身和 subclass 允许 | 公共 vtable segment |
| 共享 `.htu` | `@private` | 只有声明类允许 | 只有声明类允许 | 公共 vtable segment |
| owner `.tuzo` | 无标签 | 当前 TU 可用 | 不可用 | owner TU private tail |
| owner `.tuzo` | `@public` | 当前 TU 可用 | 不可用 | owner TU private tail |
| owner `.tuzo` | `@protected` | 声明类和当前 TU 内可见的 subclass 可用 | 不可用 | owner TU private tail |
| owner `.tuzo` | `@private` | 只有声明类可用 | 不可用 | owner TU private tail |

`@public` 的含义永远不等于“跨 TU 导出”。跨 TU 可用性仍然要求共享 `.htu` 声明。

反过来，`.htu` 中的 `@private` 方法虽然对客户端源码可见，但调用会在编译期拒绝。若不希望客户端看到方法签名，应将声明留在 owner `.tuzo`，接受它成为 TU-local 方法；不能用 `@private` 同时实现“隐藏声明文本”和“类内访问检查”。

## 6. 继承、覆盖和 vtable

访问标签只控制调用，不删除方法契约：

- `@private` 方法仍占据公共 vtable 槽位（如果它声明在 `.htu`）；
- `@protected` 方法仍是跨 TU 可复现的公共槽位；
- 访问级别不改变方法排序、selector 槽位、owner metadata 或布局签名；
- 子类实现与基类方法的匹配继续遵循现有 selector 和签名规则；
- 子类可以提供同 selector 的实现，但调用点仍按当前解析到的声明检查访问权限；子类若有自己的声明，其访问标签以子类声明为准；
- `@private` 不是运行时隐藏，也不是 `final`，不阻止现有 vtable 覆盖机制；若需要禁止覆盖，另行设计 `final` 语义。

这采用“访问控制与 vtable ABI 分离”的模型，接近 C++ 中 private virtual 的布局处理，同时保留 Tuzo 的公共段 / 私有尾段规则。

## 7. 诊断与编辑器行为

非法调用是编译期诊断，不允许静默降级为普通 C 函数调用、selector 查找或运行时检查。诊断至少应指出：

- 被调用方法；
- 声明类；
- 方法访问级别；
- 当前调用点没有权限的原因。

LSP 应沿用同一次前端分析：

- hover 可以显示方法声明和访问级别；
- completion / signature help 不得把无权调用的方法当作可用候选；
- definition 仍可以跳转到声明；
- 访问错误应进入 diagnostics；
- 关闭或隐藏提示不影响访问检查。

## 8. 不在本版范围内

本契约不冻结以下扩展：

- 把现有 ivar `@package` 标签改为显式包身份检查；
- friend 或显式授权列表；
- protocol 私有方法；
- category 单独的访问域；
- runtime reflection 的访问限制；
- `final`、`sealed`、`open` 或禁止覆盖规则；
- 通过不透明 header 隐藏对象方法的 ABI 方案。

## 9. 验收要求

实现完成后必须覆盖：

1. `.htu` 中无标签、`@public`、`@protected`、`@private` 方法的跨 TU 调用矩阵；
2. owner `.tuzo` 中四种方法形态与 private vtable tail；
3. 类自身、subclass、无关类、自由函数四类调用点；
4. 实例方法、类方法、`self`、显式接收者和 `super`；
5. `@private` / `@protected` 不改变公共 vtable 槽位和 `__sig`；
6. 方法声明与实现访问标签不一致的诊断；
7. 旧代码中未标记 `.htu` 方法仍按 public 行为工作；
8. LSP hover、completion、signature help、definition 与 diagnostics 的一致性；
9. category、泛型类方法和多 TU owner 规则不出现静默误派发。
