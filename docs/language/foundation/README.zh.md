# Foundation 与标准输入输出

[指南目录](../../language-guide-zh.md) · [English](README.md)

## Foundation 与标准输入输出

运行一次 `./tools/build-foundation-lib.sh` 构建归档，然后在客户端导入 `<Foundation/Foundation.htu>`。编译器可从源码树找到并链接该归档，也可显式传入 `-I include -L target/foundation -ltuzofoundation`。单文件自包含程序可走 legacy 路径，内联 `<Foundation/Foundation.tuzo>`。

- `@"text"` 创建 `NPString`，`@(expr)` 对值装箱。Foundation 还提供 `@YES`、`@NO`、`@'c'`、`@[...]` 和 `@{key: value}` 等字面量。集合能否使用对象下标取决于类型和后端。
- `NPPrint`、`NPPrintln`、`NPInput`、`NPLog` 都接收 `NPString *` 格式串。`NPPrint` 和 `NPPrintln` 的 `%@` 输出对象描述，`%?` 根据实参静态类型选格式。`NPInput(@"%d", &count)` 返回成功写入的变量数。
- `NPInteger` 是指针宽度的有符号 C 标量；`NPBigInteger` 是用于精确整数运算的 Foundation 对象。`integerWithString:` 直接解析十进制文本，输入无效时返回 `nil`。参见[大整数示例](../../../tests/golden/13_foundation/40_big_integer/big_integer.tuzo)。

多文件项目应在 `.htu` 中声明共享类，并只在一个 `.tuzo` 主文件里实现。共享接口须保留完整的实例变量布局。所有翻译单元应使用同一版本编译器和同一份 Foundation 构建产物。
