# Foundation 与标准输入输出

[指南目录](../../language-guide-zh.md) · [English](README.md)

## Foundation 与标准输入输出

运行一次 `./tools/build-foundation-lib.sh` 构建归档，然后在客户端导入 `<Foundation/Foundation.htu>`。编译器可从源码树找到并链接该归档，也可显式传入 `-I include -L target/foundation -ltuzofoundation`。单文件自包含程序可走 legacy 路径，内联 `<Foundation/Foundation.tuzo>`。

- `@"text"` 创建 `NPString`，`@(expr)` 对值装箱。Foundation 还提供 `@YES`、`@NO`、`@'c'`、`@[...]` 和 `@{key: value}` 等字面量。集合能否使用对象下标取决于类型和后端。
- `NPInteger` 是指针宽度的有符号 C 标量；`NPBigInteger` 是用于精确整数运算的 Foundation 对象。`integerWithString:` 直接解析十进制文本，输入无效时返回 `nil`。参见[大整数示例](../../../tests/golden/13_foundation/40_big_integer/big_integer.tuzo)。

多文件项目应在 `.htu` 中声明共享类，并只在一个 `.tuzo` 主文件里实现。共享接口须保留完整的实例变量布局。所有翻译单元应使用同一版本编译器和同一份 Foundation 构建产物。

## 标准输入输出

普通逐行输出使用 `NPPrintln`。可以直接调用 `NPPrintln()` 输出空行，也可以传入编译期检查的 `@"..."` 格式字面量。`{}` 按实参的静态类型选择显示格式。`{1}` 等从零开始的索引可以重排或重复引用实参，每个实参只求值一次。同一次调用只能使用一种编号方式，并且必须用到每个实参。`{{` 和 `}}` 输出字面花括号，`%` 是普通字符。

```tuzo
#import <tuzo/runtime.h>

struct Point { int x; int y; };

int main(void) {
    struct Point point = {42, 7};
    NPPrintln(@"point={} pi={:.2f}", point, 3.14159);
    NPPrintln(@"{{}} 100% {1}/{0}/{1}", 42, 7);
    NPPrintln(@"right=[{:>5d}]", 7);
    NPPrintln();
    NPPrintf(@"named=%+v\n", point);
    return 0;
}
```

```text
point={42 7} pi=3.14
{} 100% 7/42/7
right=[    7]

named={x:42 y:7}
```

- `NPPrintf` 使用百分号转换，换行由格式串指定。字面量格式串支持 `%?` 按静态类型推导、`%@` 输出对象描述、`%v` 像 `NPPrintln` 的 `{}` 一样按声明顺序输出结构体字段，以及 `%+v` 同时输出字段名。运行时格式串使用 libc 的常规转换。
- 旧写法 `NPPrintln(@"x=%d", x)` 可以迁成 `NPPrintln(@"x={}", x)`，也可以写成 `NPPrintf(@"x=%d\n", x)`。编译器会报告旧调用中的未使用实参。
- 诊断和日志使用 `NPLog`，写入标准错误。

参见可运行的 [输出示例](../../../tests/golden/13_foundation/39_npstdio/npstdio_print.tuzo)。

## 用 NPScanf 读取标准输入

`NPScanf` 按 `scanf` 的规则读取 `stdin`。用转换说明指定目标类型，格式串中的逗号等字面字符必须与输入匹配。传入可写目标的地址：

```tuzo
#import <Foundation/Foundation.htu>

int main(void) {
    int width = 0;
    int height = 0;
    if (NPScanf(@"%d,%d", &width, &height) != 2) {
        NPLog(@"Expected two integers separated by a comma");
        return 1;
    }
    NPPrintln(@"width={} height={}", width, height);
    return 0;
}
```

输入 `12,8` 会输出 `width=12 height=8`。返回值是成功赋值的项数：输入 `12,abc` 时返回 `1`，且 `width` 已赋值。第一次赋值前匹配失败返回 `0`；首次转换完成前发生输入失败（如遇到文件尾）返回 `EOF`。它扫描的是输入流，不是整行：转换可跨行；输入 `12,8xyz` 也会成功赋值两项，留下 `xyz` 未读。

字面量格式串可用 `%?` 按目标的静态类型推导转换，例如 `int *` 对应 `%d`、`double *` 对应 `%lf`。读单词到 C 字符缓冲区时显式限制宽度，例如 `char word[16]` 配 `%15s`。运行时格式串使用 libc 的常规转换。旧代码中的 `NPInput` 调用改为 `NPScanf`，并使用配套运行时重新构建；不另设名为 `NPInput` 的整行读取接口。

参见可运行的 [标准输入示例](../../../tests/golden/13_foundation/39_npstdio/npstdio_input.tuzo)。

## 用 NPScanner 解析字符串

手上已有 `NPString` 时，用 `NPScanner`，它不读标准输入。导入 `<Foundation/Foundation.htu>` 后，可用 `scanInt:`、`scanLongLong:`、`scanDouble:` 指定类型，用 `scanString:intoString:` 匹配分隔符。输入已知时，每次扫描都可以单独写成一条语句：

```tuzo
NPScanner scanner = [NPScanner scannerWithString:@"12,8"];
int width = 0;
int height = 0;
[scanner scanInt:&width];
[scanner scanString:@"," intoString:NULL];
[scanner scanInt:&height];
NPPrintln(@"width={} height={}", width, height);
```

解析不受信任的文本时，应检查每步返回值再继续：整数扫描失败不会写入目标，忽略分隔符匹配失败则不能保证格式正确。扫描默认跳过空格、制表符和换行；即使接下来匹配失败，已经跳过的空白也不会回退。向 `setCharactersToBeSkipped:` 传 `nil` 可关闭跳过。`isAtEnd` 检查当前字节位置是否已到串尾，不会自行跳过末尾空白。参见可运行的 [字符串扫描示例](../../../tests/golden/13_foundation/18_charset_scanner/charset_scanner.tuzo)。
