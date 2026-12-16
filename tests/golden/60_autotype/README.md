# 60_autotype — `autotype` 静态类型推导

`autotype` 是声明类型位置的推导标记，不改变 C `auto` 存储类的含义。此 golden
有意混写显式类型和 `autotype`，验证两者进入同一静态类型、ARC、vtable 和 codegen
流程，而不是只验证语法能解析。

## 覆盖范围

- 块作用域局部与 `for` 初始化变量：标量、`const` 指针、数组退化、函数指示符、
  Block 字面量/捕获、字符串字面量、消息发送结果。
- `Counter` 的 ivar `autotype _value = 41;`：检查 `alloc` 后默认值确实执行；初始化方法
  再覆盖字段。接口和实现均用 `autotype` 返回，`rawValue` 还混合 ivar 与文件级
  `static autotype` 表达式。
- 泛型 `Box<T>` 保留显式类型参数 `T`；在具体化的 `Box<NPString *>` 实例上，局部
  `autotype` 从 initializer 和方法消息结果取得对象类型，并继续调用 Foundation 方法。
- `instancetype` 初始化结果按静态已知接收者推导为 `Counter *`；擦除的对象表达式
  不反向猜测运行时类，保持 `id`。
- 函数指示符按 C17 6.7.6.3p7 调整形状：`int sum3(int a[3])` 推导为
  `int (*)(int *)`。生成的 C 不应残留 `autotype`。
- 与 `NPPrintf`/`%?` 的衔接：推导出的局部标量、`_Bool`、枚举、`size_t`、对象指针
  和 autotype 方法返回类型都参与转换选择（`%d %g %s %c %zu`），`%b` 也拿到收窄后
  的无符号宽度。若某处类型没落到表达式上，这组输出会暴露成 `%p`/指针地址。

## 设计边界

推导是静态且局部的：字段必须有 initializer，方法返回依据实现体里的所有有值 `return`
表达式，不能靠构造函数的后续赋值反推字段类型。递归、虚/协议方法、类方法、多个
declarator、缺少 initializer 的字段和无定义的接口方法都要求显式类型或诊断；这不是
动态类型推断，也不会替换 ARC/Block 已有规则。

规范与负例见 `docs/plans/autotype_design.md` 和 `crates/tuzoc/tests/autotype.rs`；更广的
ARC、泛型和作用域集成见 `tests/standalone/autotype_test.tuzo`。
