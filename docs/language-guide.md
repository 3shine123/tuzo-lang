# Tuzo Language Guide

[简体中文](language-guide-zh.md) · [Project README](../README.md)

Tuzo combines C interoperability with Objective-C-style message syntax, its own object model, and automatic reference counting (ARC). For a class named `Foo`, `Foo` is an object reference and `Foo *` is a pointer to that reference; struct values, explicit C tags, ARC ownership, and `alloc` semantics are unchanged. This guide assumes familiarity with C. Start with a [source build](../README.md#quick-start), then try the examples below.

## Chapters

1. [Files, imports, and compilation](language/getting-started/README.md)
2. [Objects, type deduction, and generics](language/objects/README.md) · [Method modifiers](language/objects/README.md#method-modifiers) · [Read-only receivers](language/objects/README.md#read-only-receivers) · [Unified value and reference declarations](language/objects/README.md#object-references-and-value-types) · [Value semantics and class methods for values](language/objects/README.md#value-semantics-and-class-methods-for-values)
3. [Foundation and standard I/O](language/foundation/README.md) · [Output formatting](language/foundation/README.md#standard-io) · [NPScanf](language/foundation/README.md#reading-standard-input-with-npscanf) · [NPScanner](language/foundation/README.md#parsing-a-string-with-npscanner)
4. [Control flow](language/control-flow/README.md)
5. [ARC, exceptions, and async](language/runtime/README.md) · [Async functions and methods](language/runtime/README.md#async-functions-and-methods) · [Terminal observation and cancellation](language/runtime/README.md#terminal-observation-and-cancellation)
6. [Namespaces, modules, and C linkage](language/interop/README.md) · [C23 declarations and compatibility](language/interop/README.md#c23-declarations-and-compatibility)
7. [Tooling and further reading](language/tooling/README.md)
