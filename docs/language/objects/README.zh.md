# 对象、类型推导与泛型

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 对象和消息

用 `@interface` 声明类，用 `@implementation` 定义方法。`-` 声明实例方法，向已有实例发送消息来调用，例如 `[counter add:2]`；`+` 声明类方法，通过类名调用，例如 `[Counter alloc]`，无需先创建实例。`+` 消息仍以类对象为接收者。参数标签参与组成选择子；`[counter add:2]` 这样的消息发送在编译期确定虚表槽位。`id` 引用也使用统一的虚表布局发送消息。

```tuzo
#import <Foundation/Foundation.htu>

@interface Counter : NPObject {
    int _value;
}
- (int)add:(int)amount;
@end

@implementation Counter
- (int)add:(int)amount {
    _value += amount;
    return _value;
}
@end

int main(void) {
    Counter counter = [[Counter alloc] init];
    NPPrintln(@"{}", [counter add:2]);
    return 0;
}
```

把示例保存为 `counter.tuzo`，构建 Foundation 后运行 `tuzoc run counter.tuzo`，输出 `2`。`self` 是当前接收者，`super` 从父类开始查找方法，`instancetype` 表示结果类型随接收者的类而定。未写明父类的类以 `tuzo_root` 为根；要使用 Foundation 的基础对象 API，则继承 `NPObject`。

- `@protocol` 声明协议。`@interface Shape : NPObject <Drawable>` 声明遵循 `Drawable`。`P & Q` 表示协议组合。
- `@property` 声明属性访问器。用 `readonly` 声明只读属性，用 `@synthesize` 显式合成访问器。
- 类别用 `@interface Class (Name)` 和 `@implementation Class (Name)` 添加方法。跨翻译单元调用的类别方法要写入共享头文件。
- `@selector(add:)` 生成 `SEL`。`isKindOfClass:` 和 `respondsToSelector:` 用于查询 Foundation 对象。

[Golden 测试示例](../../../tests/golden)包含继承、协议一致性、类别、属性和 Block 的用法。

### 类型化具名尾参

**Tuzo 的函数和方法都支持这两种写法。** 下面用同一组整数求和，比较声明、调用和函数体的区别。

**传统 C / Objective-C：`, ...` 加 `va_list`。** 本例由调用方显式传入个数；实现必须知道用什么类型调用 `va_arg`。尾部实参仍遵循 C 的默认实参提升。

```c
#include <stdarg.h>

int sum(int count, ...) {
    va_list args;
    va_start(args, count);
    int total = 0;
    for (int i = 0; i < count; i++) total += va_arg(args, int);
    va_end(args);
    return total;
}

// sum(3, 1, 2, 3) returns 6.
```

```objc
// Objective-C method declaration (inside @interface)
- (int)sumCount:(int)count, ...;

// [summer sumCount:3, 1, 2, 3] returns 6 with the same va_list loop.
```

**Tuzo 现代写法：类型化具名尾参 `values...`。** 函数体采用“初始化累加值，再遍历尾参并更新结果”的写法，借鉴了 Java 的 `for (int value : rest)` 循环。允许变参独立存在、不要求前面必须有固定的 `first` 参数这一设计，则借鉴了 Swift。Tuzo 把 `...` 放在参数名之后（`int values...`），并将尾参表示为带长度的序列；这里说的是设计借鉴，不表示与 Java 或 Swift 具有相同的类型或 ABI 语义。编译器会按声明的元素类型检查每个尾部实参，函数体或方法体直接用 `for-in` 遍历，不用单独传入个数、哨兵值或 `va_list`。

```java
static int sum(int first, int... rest) {
    int total = first;
    for (int value : rest) total += value;
    return total;
}
```

为了对应 Swift 中变参可以单独作为参数的形式，Tuzo 也允许 `int sum(int values...)`，不必声明固定的 `first` 参数。方法同样支持这种具名尾参形式。

```tuzo
int sum(int values...) {
    int total = 0;
    for (int value in values) total += value;
    return total;
}

// Tuzo method declaration (inside @interface)
- (int)sum:(int)values...;

// sum(1, 2, 3) and [summer sum:1, 2, 3] return 6.
```

具名尾参必须放在最后，可以接收零个、一个或多个值。`sum()` 和 `[summer sum:]` 都明确传入一个空的具名可变参数集合；`[summer sum:]` 中的冒号不是省略参数，而是 `sum:` 选择子段对应的调用位置，其尾参集合大小为零。Objective-C 的普通方法调用要求每个选择子冒号都有对应实参，因此不允许这种空尾参调用；Tuzo 将其定义为传入空集合。方法的选择子仍是 `sum:`。需要 C 变参 ABI 时保留 `, ...`；尾部实参应共享同一个声明类型时，用 `values...`。参见可运行的[函数示例](../../../tests/golden/68_typed_variadic/typed_tail.tuzo)和[方法示例](../../../tests/golden/68_typed_variadic/method_tail.tuzo)。

固定参数可以和尾参使用不同类型。在尾参前写逗号，表示它和前一个参数共用一个选择子段，调用时用逗号隔开。**只有声明中明确写出的选择子段，才会在消息发送时单独写出来。**

| 方法声明 | 消息发送 | 选择子 |
| --- | --- | --- |
| `- (int)print:(const char *)format, (int)values...;` | `[printer print:"%d %d", a, b]` | `print:` |
| `- (int)print:(const char *)format values:(int)items...;` | `[printer print:"%d %d" values:a, b]` | `print:values:` |

尾参为空时，第一种写成 `[printer print:"ready"]`，第二种仍须保留声明中的标签，写成 `[printer print:"ready" values:]`。两种写法都不能省略固定参数 `format`；尾参在方法体里的名字（`values` 或 `items`）不决定选择子。

[可运行的方法示例](../../../tests/golden/68_typed_variadic/method_tail.tuzo)覆盖空尾参、单值和多值。下面的调用取自该示例：`print:` 的尾参沿用原选择子，`sumFrom:values:` 则显式声明了 `values:` 段。

```tuzo
[worker print:"ready"];
[worker print:"%d", a];
[worker print:"%d %d", a, b];
[worker sumFrom:1 values:];
[worker sumFrom:1 values:a, b];
```

在仓库根目录用默认的 TUIR/LLVM 后端运行：

```sh
tuzoc run tests/golden/68_typed_variadic/method_tail.tuzo
```

### 对象成员的模块可见性

如果只想让定义模块里的代码访问某个对象实例字段（ivar）、实例方法（`-`）或类方法（`+`），就用 `@internal`。它不像 `@private` 那样限于声明类：同模块的无关类和普通函数也能访问；它也不像方法级 `@package` 那样开放给同包的其他模块。继承不授予模块访问权限。

例如，在项目根目录的 `module.tuzomodmap` 中声明归属：

```text
package Acme {
    module Cache {
        header "Engine/Cache.htu"
        source "Engine/Cache.tuzo"
    }
    module Tools {
        source "Tools/Inspect.tuzo"
        use Cache
    }
}
```

共享的 `Engine/Cache.htu` 中写接口：

```tuzo
#import <Foundation/Foundation.htu>

@interface Cache : NPObject {
    @internal
    int count;
}
@internal
- (void)reset;
+ (int)defaultCapacity;
@package
- (void)flush;
@public
- (int)size;
@end
```

`Engine.Cache` 中的普通函数拿到 `Cache cache` 引用后，可以读取 `cache->count`，发送 `[cache reset]` 和 `[Cache defaultCapacity]`。同一 `Acme` 包中的另一个模块导入 `Engine.Cache` 后，可以发送 `[cache flush]` 和 `[cache size]`，但不能进行上述三种 `@internal` 访问。包外消费者只能发送 `[cache size]`。导入让声明可见，不授予访问权限。

访问标签持续到下一个标签或所在区段结束；ivar 区和方法区独立。未被 `.tuzomodmap` 分配的源文件自成一个访问域，`#import` 内联的文本不能声明或借用这个域。映射中的实现源从清单获得模块和包身份；编译其中一个 source 时，也会编译清单列出的该模块其他实现源，但不会混入兄弟模块。`@internal` 不会从对象布局中隐藏字段，也不会改变方法的虚表槽位。现有 ivar 的 `@package` 语义不变。参见[对象成员访问契约](../../plans/method_visibility_contract.md#41-模块与包边界)。

### 方法修饰符

从左到右读方法签名：`-` 或 `+` → 可选的 `final`、`async`（按此顺序）→ `(Result)` → 完整选择子及参数 → 可选的接收者 `const` → 可选的 `throws` 或 `throws(Type)`。下列是独立声明，不是重载：

```tuzo
- (void)refresh;
- (int)size const;
- final async (int)load:(int)count withLimit:(int)limit const throws(LoadError);
+ async (void)prepare throws;
```

`final` 只用于非类别的 `@interface` 中的实例或类方法声明，禁止子类覆写或类别替换同种类、同选择子的方法，不另增派发语法。定义中不再写 `final`，但须保留适用的 `async` 和接收者 `const`。`const` 只限定实例接收者，不用于 `+` 方法或普通函数。结构体值**实例**方法目前接受接收者 `const`，不接受 `async` 或 `throws`。参见 [`final` 方法示例](../../../tests/golden/66_final_methods/final_class.tuzo)和[异步与异常规则](../runtime/README.zh.md#异步函数和方法)。

**兼容性与设计依据。** `-` 或 `+` 先亮明方法种类。`final` 和 `async` 修饰方法，不修饰返回类型，因而移出括号；括号里只描述 C 风格的类型，仍可用名为 `async` 或 `final` 的 `typedef`，例如 `(async)` 和 `(final *)`。旧修饰符写法 `- (async int)read;`、`- (final int)read;` 会报错，不是类型的另一种写法。分别改为 `- async (int)read;`、`- final (int)read;`。更早的 `(async NPTask<T>)` 还须把返回类型改为 `(T)`：声明写等待交付的值，不写任务容器。

整个 Objective-C 风格选择子保持连贯，多段选择子也不例外。借鉴 C++ 的尾置 `const` 表明限定的是 `self`；异常契约放最后，与普通函数一致。不把 `async throws` 一起搬到返回类型前。不接受尾置 `async`。将它移到返回类型括号之前（有 `final` 时放在其后），保留 `const` 和 `throws` 的位置，例如 `- async (int)read const throws;`。`throws` 在其他位置仍可作名称，例如 `- (int)throws;` 和 `throws:` 选择子段。布局本身不改变选择子、虚表槽位或 ARC 约定。本轮不新增 `virtual` 或 `override` 修饰符。

### 只读接收者

可写对象引用可以发送两种实例消息；通过 `const Widget` 或 `const` 方法中的 `self`，只能调用声明了接收者 `const` 的方法。`super` 沿用同一接收者限定。方法中可以读取直接状态，但不能写实例字段、内嵌字段或数组元素，不能调用修改型 setter，也不能在传递接收者时隐式丢掉限定。内嵌字段取址保留限定。`@property (readonly)` 只省略 setter，不保证 getter 的结果不可变，也不表示接收者有 `const`。`Widget * const` 固定的是指向引用槽的指针，不是通过槽访问的对象。

浅只读是刻意选择：`const` 方法不能给 `Widget child` 实例字段重新赋值，但能读取该可写引用并发送 `[child setValue:100]`。指针字段同理：保护的是字段里的指针，所指数据是否可写看它本身的类型。即使某个可写别名恰好又指回 `self`，该路径也仍然可写。这不是深度冻结、稳定快照或线程安全保证。值接收者也一样：`const Struct *self` 保护内嵌存储，不冻结经独立可写引用访问的数据或对象。下面的[快照示例](#值实例方法原地修改与只读快照)靠复制结构体获得独立的内嵌状态，不是靠限定接收者。

`const` 不属于选择子，不新增 C++ 式重载或第二个虚表槽。对象发送消息时检查可见声明，派发仍从原槽位取得实际对象的实现。声明与定义的限定应一致；当前也会拒绝用非 `const` 方法覆写父类的 `const` 方法。下述更全面的契约尚不是现有保证。

### 后续对象限定与链接设计

**尚未实现。** 对象级不可变保证拟用 `immutable Widget`，不采用早先的 `readonly Widget`。`- (immutable Widget)child const` 将表达两个独立的契约：不可变结果和浅只读接收者。既有 C `const` 与属性 `(readonly)` 不变。可写别名和 C 的 `const struct Widget *` 都不能证明不可变；引用重绑、经指针写引用槽和指针重绑是不同权限。设计不引入引用槽指针协变，也不允许经 C 桥接重新取得写权限。

浅冻结可以固定根对象直接字段，却不阻止修改它引用的子对象；传递式不可变还保证范围内的可达数据不变。设计倾向从可证明传递式不可变的类型开始（如只含值和已不可变引用），在构造完成后发布，不泄漏可写 `self`、字段地址或子对象别名。不提供对任意对象的原地冻结，也不先发布浅语义再暗中增强。裸指针、外部资源及运行时状态的保证范围待定。ARC 只负责寿命，安全发布是另一回事；对象不可变也不能保证对其他状态的副作用安全。

拟议的派发契约还要求覆写、协议要求与类别替换的限定匹配，协议转换保留限定，只读 `id` 无法核对声明时禁止发送消息。限定可以在槽位不变时变化，布局签名本身发现不了这种差异。拟另加有版本的公开契约记录，不改虚表或槽位，由 `tuzoc` 托管最终链接，在用户代码能派发前核对。按所属类或协议、方法种类和完整选择子匹配，普通函数用链接实体匹配，核对接收者、参数、结果及生成的属性访问器。检查实际 owner 和相关可替换实现，包括实际选中的归档成员与目标架构；不为检查强制抽取未参与的成员。相关证据缺失、版本不支持、内容不符或归属有歧义时，须用兼容工具重编参与方，不是只改头文件；符号名或链接映射未必能唯一标识成员。无关旧代码和私有槽不在校验范围内；外部链接和动态加载也不在首版保证内。

## 对象引用与值类型

旧版 Tuzo 用 `Point p` 声明结构体值，用 `Counter *counter` 声明对象引用。读陌生代码时，`*` 既可能是对象引用写法的一部分，也可能表示指向值的 C 指针，单凭星号很难判断背后的类型是对象还是值。要给一个陌生类型写普通变量声明，又得先弄清它是哪一类，才能决定要不要加星号。

因此，Tuzo 把两种普通声明统一为 `类型名 变量名`，和 Swift、C# 一样。每写一个 `*` 都多一层指针。编译器根据类型定义判断赋值是复制结构体值，还是复制指向同一对象的引用。读代码时，如果需要确认两个变量是否共享对象状态，就看类型定义。

```tuzo
struct Point { int x; int y; };
struct Point p = {10, 20};
struct Point q = p;
q.x = 99;
struct Point *pointPtr = &p;

Counter counter = [[Counter alloc] init];
Counter alias = counter;
[alias add:2];
[counter add:1];
```

改动 `q.x` 后，`p.x` 仍是 `10`。两次 `add:` 则作用于同一个计数器，所以最后一次返回 `3`。结构体如果含有指针或引用字段，复制时也会复制这些字段，两个结构体中的相应字段仍指向同一份数据或同一个对象。省略 `struct` 写成 `Point p` 时，只要 `Point` 指的是这个结构体，`p` 仍是值。显式写 `struct Point` 则按 C 的规则引用结构体标签。

`Counter counter` 声明了存放引用的变量。示例中的 `[Counter alloc]` 分配对象，`init` 初始化对象。ARC 继续按强引用和弱引用的规则管理对象引用。

### 自定义 `dealloc` 之后的 ARC 清理

在启用 ARC 的 TUIR → LLVM 管线中，把 `[[tuzo::arc_cleanup]]` 写在类的主 `@interface` 前，可以让 ARC 在现有 `dealloc` 调用链返回后，自动释放该类声明的强引用字段。跨翻译单元使用的类应把属性写在共享 `.htu` 的主接口上。C 后端和关闭 ARC 的构建会拒绝此属性。

例如，SQLite statement 可以强持有 `SQLiteDatabase` 包装对象。假设数据库包装对象在自己的 `dealloc` 中关闭连接，statement 就可以先释放原始句柄，再由 ARC 放掉数据库引用：

```tuzo
#import <Foundation/Foundation.htu>
#include <sqlite3.h>
@class SQLiteDatabase;

[[tuzo::arc_cleanup]]
@interface SQLiteStatement : NPObject {
    @private
    SQLiteDatabase _database;
    sqlite3_stmt *_stmt;
}
- (void)dealloc;
@end

@implementation SQLiteStatement
- (void)dealloc {
    if (_stmt) sqlite3_finalize(_stmt);
    [super dealloc];
}
@end
```

属性不会继承：每个类只决定自己声明的字段如何清理。未标注的类如果自行实现了 `dealloc`，仍负责清理本类的强引用字段；没有自定义 `dealloc` 则沿用原有的自动清理。ARC 从基类到派生类处理需要自动清理的字段，同一个类中按声明的逆序释放。`[super dealloc]` 的含义不变，不会提前触发这一步字段清理。

不要对由此属性管理的强引用字段手动调用 `release`。若需要提前释放，给字段赋 `nil`，ARC 会在赋值时释放旧引用。`sqlite3_stmt *` 这类裸 C 句柄仍由包装类负责。关闭资源可能失败且调用方需要处理错误时，应提供独立的 `close` 方法。

### 指向引用槽的指针

每写一个 `*` 就多一层指针。`struct Point *` 指向结构体值，`Counter *` 指向存放 `Counter` 引用的槽。要通过槽给对象发消息，先解引用：

```tuzo
int addThroughSlot(Counter counter) {
    @noarc {
        Counter *slot = &counter;
        return [*slot add:1];
    }
}
```

这里在 `@noarc` 中对参数取地址。目前 TUIR → LLVM 管线禁止对 ARC 管理的强引用局部变量取地址，因为通过普通指针写入可能绕过 ARC 的保留和释放操作。

### 从旧版 Tuzo 迁移

| 旧版写法 | 现在的写法 | 含义 |
| --- | --- | --- |
| `Counter *counter` | `Counter counter` | 引用一个 `Counter` 对象 |
| `Counter **slot` | `Counter *slot` | 指向存放引用的槽 |
| `(Counter *)value` | `(Counter)value` | 转换为 `Counter` 引用 |
| `struct Point *p` | `struct Point *p` | 指向结构体值的 C 指针 |

字段、参数、返回类型和 `typedef` 中的对象引用也按同一规则迁移。旧式的单星号写法现在表示槽指针，即使声明没有初始化表达式，也要按用途修改。普通对象消息仍写 `[counter add:1]`，通过槽指针则写 `[*slot add:1]`。原生 C 头文件和 C ABI 声明中的指针按原有 C 类型保留。

## 值语义与值类方法

先用 `struct Type` 定义按值复制的数据，再用 `@implementation struct Type` 定义 `-` 值实例方法和 `+` 工厂方法。`+` 方法通过类型名调用，例如 `[EventRing emptyRing]`；`-` 方法则通过已有且可取地址的值调用，例如 `[ring pushEvent:42]`。`+` 工厂可以直接返回结构体值，不必分配对象。需要跨编译单元调用时，把结构体布局和 `@interface struct Type` 的公开方法声明放在共享 `.htu` 中，由 `.tuzo` 实现文件导入头文件并定义方法。仅在实现中出现的方法只供当前编译单元调用。所有方法都只在当前编译单元使用时，可以省略接口，但编译器在实现之前没看到对应接口时会发出警告。对象类也遵循同样的警告规则。值方法的两个指令都要写 `struct`，并使用已声明的结构体名。

迁移旧代码时，在值类型的 `@interface` 和 `@implementation` 后加上 `struct`。如果旧写法带有 `for` 子句，删去该子句，并在指令中直接使用结构体名。

### 值实例方法：原地修改与只读快照

```tuzo
#import <tuzo/runtime.h>

struct EventRing {
    unsigned slots[4];
    unsigned head;
    unsigned count;
};

@interface struct EventRing
+ (EventRing)emptyRing;
- (unsigned)size const;
- (bool)pushEvent:(unsigned)event;
@end

@implementation struct EventRing
+ (EventRing)emptyRing {
    EventRing ring = {0};
    return ring;
}

- (unsigned)size const {
    return self->count;
}

- (bool)pushEvent:(unsigned)event {
    if (self->count == 4) return false;
    unsigned tail = (self->head + self->count) % 4;
    self->slots[tail] = event;
    ++self->count;
    return true;
}
@end

int main(void) {
    EventRing ring = [EventRing emptyRing];
    if (![ring pushEvent:42]) return 1;
    const EventRing snapshot = ring;
    if (![ring pushEvent:99]) return 1;
    NPPrintln(@"ring: {}, snapshot: {}", [ring size], [snapshot size]);
    return 0;
}
```

保存为 `ring.tuzo`，运行 `tuzoc run ring.tuzo`，输出 `ring: 2, snapshot: 1`。`snapshot` 复制了 `count`、`head` 和整个内嵌数组，之后修改 `ring` 不会改变这个快照。需要完整的入队和出队示例时，参见 [EventRing golden 测试](../../../tests/golden/67_value_methods/value_receiver.tuzo)。

- `[EventRing emptyRing]` 调用普通的 `+` 类方法，结果是 `EventRing` 值。
- `[ring pushEvent:99]` 原地更新 `ring`。方法体里的 `self` 是指向原存储的 `EventRing *`，所以用 `self->count` 访问字段。
- `size` 后面的 `const` 修饰接收者。此时 `self` 是 `const EventRing *`，所以 `[snapshot size]` 合法，而 `[snapshot pushEvent:99]` 会报错。两种值方法都需要可取地址的接收者，例如先把工厂返回的值存入局部变量。

如果 `p` 是指向有效 `EventRing` 的指针，用 `[*p size]` 读取它，或用 `[*p pushEvent:99]` 修改它指向的结构体。`*p` 是显式解引用，遵循 C 指针规则。写成 `[p size]` 时，编译器会提示解引用。

### 从接收者类型读懂消息

| `ring` 的声明 | `[ring size]` 的含义 | `auto copy = ring` 的含义 |
|---|---|---|
| `EventRing ring` | 调用绑定到 `EventRing` 的值方法 | 复制结构体 |
| `RingObject ring` | 调用 `RingObject` 的实例方法 | 两个引用指向同一个对象 |

两种写法都用方括号。Tuzo LSP 悬停会显示 `value-method` 和所属结构体，或显示 `instance-method` 和所属类。值方法签名会显示接收者的 `const`，补全也会据此过滤可变方法。

### 构造值，返回修改后的副本

```tuzo
#import <tuzo/runtime.h>

struct Person {
    const char *name;
    int age;
};

@interface struct Person
+ (Person)personWithName:(const char *)name age:(int)age;
+ (Person)person:(Person)person settingAge:(int)age;
@end

@implementation struct Person
+ (Person)personWithName:(const char *)name age:(int)age {
    Person result;
    result.name = name;
    result.age = age;
    return result;
}

+ (Person)person:(Person)person settingAge:(int)age {
    Person result;
    result.name = person.name;
    result.age = age;
    return result;
}
@end

int main(void) {
    Person alice = [Person personWithName:"Alice" age:20];
    Person olderAlice = [Person person:alice settingAge:30];
    NPPrintln(@"{} {}", alice.name, alice.age);
    NPPrintln(@"{} {}", olderAlice.name, olderAlice.age);
    return 0;
}
```

保存为 `person.tuzo`，以默认的 TUIR → LLVM 路径运行 `tuzoc run person.tuzo`。不需要构建 Foundation；这里的 `NPPrintln` 只用于显示结果。输出为：

```text
Alice 20
Alice 30
```

- `struct Person { ... };` 定义结构体；这里用简写 `Person` 作为类型名，不另写 `typedef`。`Person alice` 存的是结构体值；`Person *p` 才是指向结构体的指针。上面的 `Counter counter` 则是对象引用，和这两者不同。
- `@interface struct Person` 声明两个工厂方法，`@implementation struct Person` 提供实现。向类型名 `Person` 发送 `+` 消息来构造值。
- `[Person person:alice settingAge:30]` 以类型名 `Person` 为接收者，完整选择子是 `person:settingAge:`。`alice` 作为显式参数按值传入，`+ (Person)` 表示按值返回 `Person`。要给值本身发送消息（`[alice ...]`），需定义对应的 `-` 方法。
- 结构体赋值、按值传参和按值返回都复制结构体的值。`settingAge:` 构造一个新结果，所以 `alice.age` 仍为 `20`；这不是语言强制的不可变性，仍可直接写 `alice.age = 25;`。如果字段是指针，复制的只是地址，不是地址指向的数据。
- `const char *name` 里的 `*` 属于字段类型，不属于 `Person alice`。`"Alice"` 是具有静态存储期的 C 字符串字面量，不是 `@"Alice"` 字符串对象；`20` 也是普通整数，不是装箱值 `@(20)`。若改为借用其他缓冲区，调用者必须保证缓冲区在每次通过任一副本访问时都有效；复制结构体不会延长缓冲区寿命，也不会隔离对共享数据的修改。

### 完全不需要 `*` 的例子

```tuzo
struct Point {
    int x;
    int y;
};

@implementation struct Point
+ (Point)pointWithX:(int)x y:(int)y {
    Point result;
    result.x = x;
    result.y = y;
    return result;
}
@end

int main(void) {
    Point original = [Point pointWithX:2 y:3];
    Point copy;
    copy = original;
    copy.x = 9;
    return (original.x == 2 && copy.x == 9 && copy.y == 3) ? 0 : 1;
}
```

保存为 `value_point.tuzo`，运行 `tuzoc run value_point.tuzo`。程序不打印内容；退出码 `0` 表示复制后修改 `copy.x` 没有改变 `original.x`。

### 何时用值，何时用对象

小型状态、坐标、固定容量缓冲区适合用值。需要多处共享同一份可变状态、对象身份或弱引用时，用对象。结构体含指针时，副本仍可指向同一份数据。若结构体拥有外部资源，设计清楚谁负责释放，以及复制时是共享资源还是显式克隆。公开字段也允许调用方绕过 `pushEvent:` 直接修改 `count`，API 设计需要考虑这种访问。

值实例消息由编译器解析为直接函数调用，把接收者地址和显式实参传进去。对这里的普通 C 字段，复制和调用值方法本身无需装箱、对象分配或 ARC。普通 `+` 工厂则仍是类方法，使用类接收者和选择子。两种方法的实现都可以自行分配对象。

小聚合的字段有机会留在寄存器里，方法也有机会被内联。较大的聚合按值传递可能增加内存复制，实际成本取决于布局、目标 ABI 和优化。用自己的热点验证这些成本。仓库中的[计数桶基准](../../../benchmarks/cross_language/value.tuzo)展示了一个合适的场景：每批用独立的小型 `Scorer` 值推进状态。它也提供了同算法的 [Objective-C 对象版](../../../benchmarks/cross_language/value.m)和[复现脚本](../../../benchmarks/cross_language/run.py)。

**编译路径：** 本节示例在默认 TUIR → LLVM 路径验证，使用 Tuzo 的结构体类型名简写。与 C 共享声明时，使用标准 C 的 `struct Tag` 拼写或显式 `typedef`。

## 静态类型推导与泛型

`auto` 推导静态类型，可用于带初始化器的局部变量、`for` 声明、实例字段，以及符合条件的函数、实例方法和类方法返回值。方法需要有实现，且各返回表达式的类型必须一致。递归方法、虚方法、协议方法和只有声明的方法有额外限制，见[类型推导规则](../../plans/autotype_design.md)。

```tuzo
auto total = 42;
auto greeting = @"Hello";
NPArray<NPString> names = @[@"Ada", @"Tuzo"];
```

`NPArray<NPString>` 等参数化类型在类型检查时保留元素类型。用户定义的泛型在编译期特化，`T : Protocol` 可添加协议约束。不写类型参数时仍可使用擦除类型的容器。需要让客户端生成新特化的库，应随归档分发模板源码和 `.templates` 清单；固定了选择子槽位的库应同时分发匹配的 `.slots` 文件。详见[跨翻译单元和泛型规则](../../plans/architecture.md)。
