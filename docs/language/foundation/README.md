# Foundation and standard I/O

[Guide index](../../language-guide.md) · [简体中文](README.zh.md)

## Foundation and standard I/O

Build the archive once with `./tools/build-foundation-lib.sh`, then import `<Foundation/Foundation.htu>` in client sources. The driver can find and link the built archive from the source tree. To specify it explicitly, use `-I include -L target/foundation -ltuzofoundation`. For a self-contained program, the legacy pipeline can inline `<Foundation/Foundation.tuzo>` instead.

- `@"text"` creates an `NPString`. `@(expr)` boxes a value. `@YES`, `@NO`, `@'c'`, `@[...]`, and `@{key: value}` are Foundation literals. Foundation collections also expose object subscripting where supported by the type and backend.
- `NPPrint`, `NPPrintln`, `NPInput`, and `NPLog` take an `NPString *` format. For `NPPrint` and `NPPrintln`, `%@` prints an object description and `%?` selects an output format from the argument's static type. `NPInput(@"%d", &count)` returns the number of assignments made.
- `NPInteger` is a signed pointer-width C scalar. `NPBigInteger` is a Foundation object for exact integer arithmetic. `integerWithString:` parses decimal text directly and returns `nil` on malformed input. See the [big integer example](../../../tests/golden/13_foundation/40_big_integer/big_integer.tuzo).

Applications with multiple source files should declare each shared class in a `.htu` and implement it in one owner `.tuzo`. Keep the full ivar layout in the shared interface. Use the same compiler and Foundation build for all translation units.
