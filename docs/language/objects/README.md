# Objects, type deduction, and generics

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Objects and messages

Declare a class with `@interface` and define its methods with `@implementation`. `-` introduces an instance method and `+` a class method. Each argument label contributes to the selector. A call such as `[counter add:2]` resolves to a vtable slot selected at compile time. An `id` reference can send messages through the same uniform vtable layout.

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

Save this as `counter.tuzo` and run `tuzoc run counter.tuzo` after building Foundation. It prints `2`. `self` is the current receiver, `super` starts method lookup at the superclass, and `instancetype` expresses a result of the receiver's class. Classes without an explicit superclass use `tuzo_root`. Inherit from `NPObject` to use Foundation's base object APIs.

- `@protocol` declares a contract. `@interface Shape : NPObject <Drawable>` declares conformance. `P & Q` expresses a protocol composition.
- `@property` declares an accessor interface. Use `readonly` for a getter-only property and `@synthesize` for explicitly synthesized accessors.
- A category adds methods using `@interface Class (Name)` and `@implementation Class (Name)`. Put declarations for cross-TU calls in the shared header.
- A method can declare `final` in its return-type parentheses, as in `- (final int)value;`. See the [final methods example](../../../tests/golden/66_final_methods/final_class.tuzo).
- `@selector(add:)` produces a `SEL`. `isKindOfClass:` and `respondsToSelector:` query Foundation objects.

Browse the [golden examples](../../../tests/golden) for inheritance, protocol conformance, categories, properties, and blocks.

## Static type deduction and generics

`auto` deduces a static type. Common uses include initialized locals, `for` declarations, initialized instance fields, and function, instance-method, and class-method results. An eligible method needs a body with consistent return types. Recursive, virtual, protocol methods, and declarations without an implementation, have additional restrictions. See the [deduction rules](../../plans/autotype_design.md).

```tuzo
auto total = 42;
auto greeting = @"Hello";
NPArray<NPString *> *names = @[@"Ada", @"Tuzo"];
```

Parameterized types such as `NPArray<NPString *>` carry the element type through checking. User-defined generics specialize at compile time, and `T : Protocol` adds a protocol bound. Bare container types remain available with erased types. Libraries that supply new specializations to clients ship template sources and a `.templates` manifest alongside the archive. Keep the matching `.slots` file with a library that pins selector slots. See the [multi-TU and generics rules](../../plans/architecture.md).
