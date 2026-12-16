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
- 方法可以在返回类型的括号内声明 `final`，例如 `- (final int)value;`。参见 [`final` 方法示例](../../../tests/golden/66_final_methods/final_class.tuzo)。
- `@selector(add:)` 生成 `SEL`。`isKindOfClass:` 和 `respondsToSelector:` 用于查询 Foundation 对象。

[Golden 测试示例](../../../tests/golden)包含继承、协议一致性、类别、属性和 Block 的用法。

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
