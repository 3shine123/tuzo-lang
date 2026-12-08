# 对象、类型推导与泛型

[指南目录](../../language-guide-zh.md) · [English](README.md)

## 对象和消息

用 `@interface` 声明类，用 `@implementation` 定义方法。`-` 声明实例方法，`+` 声明类方法；参数标签参与组成选择子。`[counter add:2]` 这样的消息发送在编译期确定虚表槽位。`id` 引用也使用统一的虚表布局发送消息。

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
    Counter *counter = [[Counter alloc] init];
    NPPrintln(@"%d", [counter add:2]);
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

## 静态类型推导与泛型

`auto` 推导静态类型，可用于带初始化器的局部变量、`for` 声明、实例字段，以及符合条件的函数、实例方法和类方法返回值。方法需要有实现，且各返回表达式的类型必须一致。递归方法、虚方法、协议方法和只有声明的方法有额外限制，见[类型推导规则](../../plans/autotype_design.md)。

```tuzo
auto total = 42;
auto greeting = @"Hello";
NPArray<NPString *> *names = @[@"Ada", @"Tuzo"];
```

`NPArray<NPString *>` 等参数化类型在类型检查时保留元素类型。用户定义的泛型在编译期特化，`T : Protocol` 可添加协议约束。不写类型参数时仍可使用擦除类型的容器。需要让客户端生成新特化的库，应随归档分发模板源码和 `.templates` 清单；固定了选择子槽位的库应同时分发匹配的 `.slots` 文件。详见[跨翻译单元和泛型规则](../../plans/architecture.md)。
