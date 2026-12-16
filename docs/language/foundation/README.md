# Foundation and standard I/O

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Foundation and standard I/O

Build the archive once with `./tools/build-foundation-lib.sh`, then import `<Foundation/Foundation.htu>` in client sources. The driver can find and link the built archive from the source tree. To specify it explicitly, use `-I include -L target/foundation -ltuzofoundation`. For a self-contained program, the legacy pipeline can inline `<Foundation/Foundation.tuzo>` instead.

- `@"text"` creates an `NPString`. `@(expr)` boxes a value. `@YES`, `@NO`, `@'c'`, `@[...]`, and `@{key: value}` are Foundation literals. Foundation collections also expose object subscripting where supported by the type and backend.
- `NPInteger` is a signed pointer-width C scalar. `NPBigInteger` is a Foundation object for exact integer arithmetic. `integerWithString:` parses decimal text directly and returns `nil` on malformed input. See the [big integer example](../../../tests/golden/13_foundation/40_big_integer/big_integer.tuzo).

Applications with multiple source files should declare each shared class in a `.htu` and implement it in one owner `.tuzo`. Keep the full ivar layout in the shared interface. Use the same compiler and Foundation build for all translation units.

## Standard I/O

Use `NPPrintln` for line output. The call can be empty or start with a checked `@"..."` format literal. `{}` selects a display format from the argument's static type. Zero-based fields such as `{1}` can reorder or repeat arguments, and each argument is evaluated once. Use either automatic or explicit indices in a call and reference every argument. `{{` and `}}` produce literal braces, and `%` is ordinary text.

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

- `NPPrintf` uses percent conversions and leaves line endings to the format string. In a literal format, `%?` infers the conversion, `%@` prints an object description, `%v` prints struct fields in declaration order like `NPPrintln`'s `{}`, and `%+v` includes field names. Runtime format strings use ordinary libc conversions.
- For an older call such as `NPPrintln(@"x=%d", x)`, use `NPPrintln(@"x={}", x)` or `NPPrintf(@"x=%d\n", x)`. The compiler reports the unused argument in the old call.
- Use `NPLog` for diagnostics and logging to standard error.

See the runnable [output example](../../../tests/golden/13_foundation/39_npstdio/npstdio_print.tuzo).

## Reading standard input with NPScanf

`NPScanf` uses `scanf` rules to read from `stdin`. Conversions specify the target types, and literal characters such as commas must match the input. Pass writable destinations by address:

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

Input `12,8` prints `width=12 height=8`. The return value counts successful assignments: `12,abc` returns `1` and has already assigned `width`. A matching failure before any assignment returns `0`; an input failure (such as EOF) before the first conversion completes returns `EOF`. This is stream scanning, not a whole-line check: conversions can cross line boundaries, and `12,8xyz` still assigns two integers, leaving `xyz` unread.

A literal format can use `%?` to infer a conversion from the destination's static type, such as `%d` for `int *` or `%lf` for `double *`. For a word buffer, specify an explicit width, such as `%15s` for `char word[16]`. A runtime format uses ordinary libc conversions. If older code calls `NPInput`, rename the call to `NPScanf` and rebuild it with the matching runtime. There is no separate `NPInput` line-reading API.

See the runnable [standard input example](../../../tests/golden/13_foundation/39_npstdio/npstdio_input.tuzo).

## Parsing a string with NPScanner

Use `NPScanner` when the text is already an `NPString`. Import `<Foundation/Foundation.htu>`, then choose typed methods such as `scanInt:`, `scanLongLong:`, or `scanDouble:` and match separators with `scanString:intoString:`. For known input, individual scans can be standalone statements:

```tuzo
NPScanner scanner = [NPScanner scannerWithString:@"12,8"];
int width = 0;
int height = 0;
[scanner scanInt:&width];
[scanner scanString:@"," intoString:NULL];
[scanner scanInt:&height];
NPPrintln(@"width={} height={}", width, height);
```

For untrusted text, check each method's result before proceeding: a failed integer scan does not assign its destination, and ignoring a failed separator match does not enforce the format. Scans skip spaces, tabs, and line breaks by default, even if the subsequent match fails. Pass `nil` to `setCharactersToBeSkipped:` to disable skipping. Use `isAtEnd` to check the current byte position against the end of the string; it does not skip trailing whitespace on its own. See the runnable [string-scanning example](../../../tests/golden/13_foundation/18_charset_scanner/charset_scanner.tuzo).
