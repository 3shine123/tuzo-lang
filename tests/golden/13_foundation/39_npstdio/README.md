# 39 — 标准 I/O：NPPrintf / NPPrintln / NPScanf

`NPPrintln` 对字面量格式串使用受 C++ 启发的花括号语法，`NPPrintln()` 输出空行。`{}` 和 `{0}` 分别使用自动编号和显式索引，不能在同一次调用中混用。`{{`、`}}` 输出字面花括号，`%` 是普通字符。结构体默认按声明顺序输出字段，与 `NPPrintf` 的 `%v` 一致。

`NPPrintf` 和 `NPScanf` 保留百分号转换，并支持编译期格式推导：

- `%?` 按实参的**静态类型**选择转换（不查运行时类型）；
- `NPPrintf` 的 `%v` 按声明顺序输出结构体字段（`{42 7}`），`%+v` 同时输出字段名（`{x:42 y:7}`）；
- `%@` 与对象实参上的 `%?` 展开为
  `arg ? [[arg description] UTF8String] : "(null)"`；
- 普通转换（`%d`、`%15s`、`%*d`、`%%` …）原样保留；
- C23 的 `%b` / `%B` 降级为 `%s` + `tuzo_np_bin()`（见下方「二进制输出」）。

格式串类型是 `NPString *`。`@"..."` 字面量在编译期完成格式推导，直接传给运行时的字节串入口。通过变量传入的格式串使用 libc 的常规转换。

| 文件 | 期望 |
|------|------|
| `npstdio_print.tuzo` | 对照 `npstdio_print.out`：百分号输出，以及空行、花括号转义、索引重排与重复、浮点精度、整数宽度、结构体和对象输出 |
| `npstdio_input.tuzo` | 对照 `npstdio_input.out`：用 `NPScanf` 读取，再用 `NPPrintln` 输出 |

```bash
./target/debug/tuzoc run tests/golden/13_foundation/39_npstdio/npstdio_print.tuzo
./target/debug/tuzoc run tests/golden/13_foundation/39_npstdio/npstdio_input.tuzo
```

## 展开结果（`-rewrite-tuzo` 可见）

```c
__tuzo_NPPrintfBytes("int=%d d=%g bool=%s char=%c s=%s color=%d\n",
                      42, 2.5, ok ? "true" : "false", 'Z', "tuzo", c);
__tuzo_NPScanfBytes("%*s %d %hd %lf %c %15s %d", &n, &sh, &d, &ch, word, (int *)&c);
```

宽度、精度、动态宽度只替换转换字符：`[%5?] [%-8?] [%.3?] [%*?]` →
`[%5d] [%-8s] [%.3g] [%*d]`（`%*?` 的宽度实参排在值实参之前）。

### 二进制输出（`%b` / `%B`）

C23 给 `printf` 增加了 `%b`/`%B`，但 libc 实现并不齐：glibc 2.35+ 支持，
**macOS libc 不支持**（`printf("%b", 5u)` 会原样输出 `b`）。所以 Tuzo 不把
`%b` 直接交给 libc，而是在编译期降级：

```tuzo
NPPrintf(@"bin [%b] [%#B] [%08b] [%.*b]\n", 37u, 37u, 37u, 6, 5u);
```

```c
__tuzo_NPPrintfBytes("bin [%s] [%s] [%s] [%s]\n",
          tuzo_np_bin((unsigned long long)(unsigned int)37U, 0, -1, 0, 0),
          tuzo_np_bin((unsigned long long)(unsigned int)37U, 0, -1, 1, 1),
          tuzo_np_bin((unsigned long long)(unsigned int)37U, 8, -1, 4, 0),
          tuzo_np_bin((unsigned long long)(unsigned int)5U, 0, 6, 0, 0));
```

helper 按 C23 语义自行完成补零/补空格、`#` 前缀（仅非零值）、精度与负宽度
（左对齐）；参数位依次是值、宽度、精度（`-1` 表示未指定）、flag 位
（`#`=1、`-`=2、`0`=4）、大写标志。长度修饰符在调用点按 printf 规则收窄：
`%hhb` → `unsigned char`、`%hb` → `unsigned short`、`%b` → `unsigned int`、
`%lb` / `%llb` / `%zb` / `%tb` / `%jb` / `%qb` 各自对应本机宽度。
返回的字符串放在每线程的轮转缓冲区里，同一次调用中的多个 `%b` 互不覆盖。

`NPScanf` **不支持** `%b`（scanf 的二进制输入同样不可移植），checker 会报错。

## 覆盖

| 组 | 覆盖 |
|----|------|
| A1 | 输出：`int` / `double` / `bool`（打印 `true`/`false`）/ `char` / C 字符串 / 枚举 |
| A2 | 输出：`%@`、对象上的 `%?`、nil 对象 → `"(null)"` |
| A3 | 输出：宽度、左对齐、精度、动态宽度、`%%`、`NPPrintf` 不追加换行 |
| A4 | 输出：普通转换与 `size_t`（`%zu`）原样通过 |
| A4b | 输出：`%b`/`%B`（宽度、补零、`#` 前缀、精度、动态宽度/精度、长度修饰符） |
| A5 | 句子里的普通 `?` 是文本，不消耗实参；`%%?` 输出字面 `%?` |
| A6 | `autotype` 推导出的局部/ivar/方法返回类型同样参与 `%?` 选转换（端到端见 `60_autotype`） |
| B1 | 输入：`&int` / `&short` / `&double` / `&char` / `&enum` → `%d %hd %lf %c %d`（枚举带 `(int *)` 强转） |
| B2 | 输入：`%15s` 字符串缓冲、`%*s` 赋值抑制（不消耗实参） |
| B3 | 返回值：成功赋值的字段数 |
| B4 | 输入：格式串里的字面 `?`（`" value? %?"`）只匹配输入文本，不是占位符 |

## 为什么输入用例自己写文件再 `freopen`

`NPScanf` 读 `stdin`。若直接等终端输入，golden 会阻塞到超时，只能退化成
「编译链接通过」的 CANCELED 判定。用例先 `fopen`/`fprintf`/`fclose` 写一份
临时输入，再用 `freopen(path, "r", stdin)` 接上，程序始终非交互、输出确定。

## 边界

- 输入目标必须是可写的存储位置（`&x`），`const`、`_Bool`、指针目标和
  `%@`/`%n` 都会被 checker 拒绝。
- 字符串输入需要显式宽度（`%15s`）——`%?` 不会为缓冲猜宽度。
- `%?` 的转换来自 checker 打上的表达式的静态类型。`-fno-checker` 下只有字面量
  实参还能推导，标识符（包括 `autotype` 变量）会退回 `%p`；这是调试开关的既有
  边界，不是 autotype 的问题。
- `%?` 目前只识别带标签的枚举（`enum Color`）；`typedef enum {...} Color;`
  的别名拼写尚未接入推导。
